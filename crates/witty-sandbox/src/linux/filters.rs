// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The system calls a program may make. Two filters, and the stricter answer holds:
//!
//! - [`CALLS`] are those it may make at all. Any other isn't there for it (ENOSYS), which is what a
//!   C library or a runtime expects of an older system, so it takes its other way.
//! - [`refusals`] are what it may not ask of those it has (EPERM).
//!
//! Left out on purpose: anything about mounts, modules, keys, clocks and the system's settings;
//! looking into other processes (ptrace, process_vm_*, pidfd_getfd); bpf, perf_event_open,
//! userfaultfd and io_uring, which are big ways into the system and that no module needs; and
//! clone3, whose flags a filter can't see.

#![allow(clippy::useless_conversion, reason = "a C long is an i64 here, and an i32 on 32-bit Linux")]

use crate::{Network, Sandbox};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen::Dword, SeccompCmpArgLen::Qword, SeccompCmpOp, SeccompCmpOp::Eq, SeccompCmpOp::MaskedEq,
    SeccompCmpOp::Ne, SeccompCondition, SeccompFilter, SeccompRule, TargetArch,
};
use std::collections::BTreeMap;

/// Whether filters can be made for this computer's processor.
pub(super) fn known() -> bool {
    TargetArch::try_from(std::env::consts::ARCH).is_ok()
}

/// The filters for a sandbox, in the order they are put on. `held` says that a cgroup holds its
/// memory.
pub(super) fn of(s: &Sandbox, named: bool, held: bool) -> Result<Vec<BpfProgram>, seccompiler::Error> {
    let arch = TargetArch::try_from(std::env::consts::ARCH)?;
    let make = |rules, or, then| -> Result<BpfProgram, seccompiler::Error> { Ok(SeccompFilter::new(rules, or, then, arch)?.try_into()?) };
    let mut calls: BTreeMap<i64, Vec<SeccompRule>> = CALLS.iter().chain(OLD_CALLS).map(|c| (i64::from(*c), vec![])).collect();
    if s.memory.is_some() && !held {
        // Its memory can only be counted, so what no count of a process shows isn't there: memory
        // that is only a file, and what outlives the program that made it.
        for call in [libc::SYS_memfd_create, libc::SYS_shmget, libc::SYS_shmat] {
            calls.remove(&i64::from(call));
        }
    }
    let errno = |e: i32| SeccompAction::Errno(e as u32);
    Ok(vec![make(refusals(s, named)?, SeccompAction::Allow, errno(libc::EPERM))?, make(calls, errno(libc::ENOSYS), SeccompAction::Allow)?])
}

type Refusals = BTreeMap<i64, Vec<SeccompRule>>;

fn refusals(s: &Sandbox, named: bool) -> Result<Refusals, seccompiler::Error> {
    let mut all = Refusals::new();
    // Refuses a call when each of these is so of its arguments (all 32 bits wide but for clone's).
    let mut refuse = |call: libc::c_long, when: &[(u8, SeccompCmpOp, u64)]| -> Result<(), seccompiler::Error> {
        let len = |c| if c == libc::SYS_clone || c == libc::SYS_utimensat { Qword } else { Dword };
        let when = when.iter().map(|(arg, op, v)| SeccompCondition::new(*arg, len(call), op.clone(), *v)).collect::<Result<Vec<_>, _>>()?;
        all.entry(i64::from(call)).or_default().push(SeccompRule::new(when)?);
        Ok(())
    };
    let n = |v: libc::c_int| u64::from(v as u32);

    // Programs of its own: a new thread is fine, a new process isn't, by whichever call.
    if !s.programs {
        refuse(libc::SYS_clone, &[(0, MaskedEq(n(libc::CLONE_THREAD)), 0)])?;
        #[cfg(target_arch = "x86_64")]
        for call in [libc::SYS_fork, libc::SYS_vfork] {
            refuse(call, &[(0, MaskedEq(0), 0)])?;
        }
    }
    // Namespaces: none, also for its programs. In one of its own a program has every right over what
    // is in it, and gets at that much more of the system. What is to be confined further runs in a
    // room of its own, which the host makes. (`unshare` isn't there at all.)
    for f in [
        libc::CLONE_NEWNS,
        libc::CLONE_NEWUSER,
        libc::CLONE_NEWNET,
        libc::CLONE_NEWPID,
        libc::CLONE_NEWIPC,
        libc::CLONE_NEWUTS,
        libc::CLONE_NEWCGROUP,
    ] {
        refuse(libc::SYS_clone, &[(0, MaskedEq(n(f)), n(f))])?;
    }
    // What it may set about itself, each by its name. It can't be let live when the host is gone, nor
    // take in what its programs leave behind.
    let others: Vec<_> = ABOUT_ITSELF.iter().chain(&[libc::PR_SET_PDEATHSIG]).map(|o| (0, Ne, n(*o))).collect();
    refuse(libc::SYS_prctl, &others)?;
    refuse(libc::SYS_prctl, &[(0, Eq, n(libc::PR_SET_PDEATHSIG)), (1, Ne, n(libc::SIGKILL))])?;

    // Sockets: local ones, the internet's, and the one that lists addresses.
    let internet = named || s.network == Network::Open || s.port.is_some();
    // One that is alone has none: every call is refused.
    let mut families = if s.alone { vec![] } else { vec![libc::AF_UNIX] };
    if s.alone {
        refuse(libc::SYS_socket, &[(0, MaskedEq(0), 0)])?;
    } else if internet {
        families.extend([libc::AF_INET, libc::AF_INET6]);
    }
    if !s.alone && (named || s.network == Network::Open) {
        families.push(libc::AF_NETLINK);
        refuse(libc::SYS_socket, &[(0, Eq, n(libc::AF_NETLINK)), (2, Ne, n(libc::NETLINK_ROUTE))])?;
    }
    let others: Vec<_> = families.iter().map(|f| (0, Ne, n(*f))).collect();
    if !s.alone {
        refuse(libc::SYS_socket, &others)?;
    }
    if !named && s.network == Network::None && s.port.is_some() {
        // Landlock holds only plain TCP to a port, so there is nothing else, and no data is sent
        // before a connection is made.
        for f in [libc::AF_INET, libc::AF_INET6] {
            for kind in [libc::SOCK_DGRAM, libc::SOCK_RAW, libc::SOCK_RDM, libc::SOCK_SEQPACKET, 6, 10] {
                refuse(libc::SYS_socket, &[(0, Eq, n(f)), (1, MaskedEq(0xf), n(kind))])?;
            }
            refuse(libc::SYS_socket, &[(0, Eq, n(f)), (2, Ne, 0), (2, Ne, n(libc::IPPROTO_TCP))])?;
        }
        let fast = n(libc::MSG_FASTOPEN);
        refuse(libc::SYS_sendto, &[(3, MaskedEq(fast), fast)])?;
        refuse(libc::SYS_sendmsg, &[(2, MaskedEq(fast), fast)])?;
        refuse(libc::SYS_sendmmsg, &[(3, MaskedEq(fast), fast)])?;
    }

    // Memory it may write and run at once, which is how most programs make code. One that writes it first
    // and has it run later is held by what it may do elsewhere.
    if !s.makes_code {
        let both = n(libc::PROT_WRITE | libc::PROT_EXEC);
        for call in [libc::SYS_mmap, libc::SYS_mprotect, libc::SYS_pkey_mprotect] {
            refuse(call, &[(2, MaskedEq(both), both)])?;
        }
    }

    // Typing for another program on its terminal.
    for what in [libc::TIOCSTI, libc::TIOCLINUX] {
        refuse(libc::SYS_ioctl, &[(1, Eq, what as u64 & 0xffff_ffff)])?;
    }
    // Only the usual personality, or asking for it.
    refuse(libc::SYS_personality, &[(0, Ne, 0), (0, Ne, 0xffff_ffff)])?;

    if !named {
        // The room is known by its session, so nothing may leave it.
        refuse(libc::SYS_setsid, &[(0, MaskedEq(0), 0)])?;
        refuse(libc::SYS_setpgid, &[(0, MaskedEq(0), 0)])?;
        // Landlock doesn't hold changes to a file's rights, owner and times by its name. On a file it
        // has open they are fine.
        for call in PATHS {
            refuse(*call, &[(0, MaskedEq(0), 0)])?;
        }
        refuse(libc::SYS_utimensat, &[(1, Ne, 0)])?;
        // Memory, queues and locks that every program of this account shares.
        for call in [libc::SYS_shmget, libc::SYS_shmat, libc::SYS_msgget, libc::SYS_semget] {
            refuse(call, &[(0, MaskedEq(0), 0)])?;
        }
        // Another process's limits: it may ask for and set its own.
        refuse(libc::SYS_prlimit64, &[(0, Ne, 0)])?;
        // The priority of others.
        refuse(libc::SYS_setpriority, &[(1, Ne, 0)])?;
    }
    Ok(all)
}

/// What a program may ask of `prctl`: names, its own rights (which only shrink), its timers and
/// memory, and what its processor's code generators need.
const ABOUT_ITSELF: &[libc::c_int] = &[
    libc::PR_GET_PDEATHSIG,
    libc::PR_GET_DUMPABLE,
    libc::PR_SET_DUMPABLE,
    libc::PR_SET_NAME,
    libc::PR_GET_NAME,
    libc::PR_GET_SECCOMP,
    libc::PR_SET_SECCOMP,
    libc::PR_CAPBSET_READ,
    libc::PR_SET_TIMERSLACK,
    libc::PR_GET_TIMERSLACK,
    libc::PR_SET_NO_NEW_PRIVS,
    libc::PR_GET_NO_NEW_PRIVS,
    libc::PR_GET_TID_ADDRESS,
    libc::PR_SET_THP_DISABLE,
    libc::PR_GET_THP_DISABLE,
    52,          // PR_GET_SPECULATION_CTRL, which libc doesn't name for musl
    53,          // PR_SET_SPECULATION_CTRL
    50,          // PR_SVE_SET_VL
    51,          // PR_SVE_GET_VL
    54,          // PR_PAC_RESET_KEYS
    55,          // PR_SET_TAGGED_ADDR_CTRL
    56,          // PR_GET_TAGGED_ADDR_CTRL
    63,          // PR_SME_SET_VL
    64,          // PR_SME_GET_VL
    0x5356_4d41, // PR_SET_VMA: names for its memory
];

/// The calls that change a file by its name.
const PATHS: &[libc::c_long] = &[
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chmod,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_chown,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_lchown,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_utime,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_utimes,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_futimesat,
    libc::SYS_fchmodat,
    libc::SYS_fchmodat2,
    libc::SYS_fchownat,
    libc::SYS_setxattr,
    libc::SYS_lsetxattr,
    libc::SYS_removexattr,
    libc::SYS_lremovexattr,
];

/// What only the older processors' lists have.
#[cfg(target_arch = "x86_64")]
const OLD_CALLS: &[libc::c_long] = &[
    libc::SYS_access,
    libc::SYS_alarm,
    libc::SYS_arch_prctl,
    libc::SYS_chmod,
    libc::SYS_chown,
    libc::SYS_creat,
    libc::SYS_dup2,
    libc::SYS_epoll_create,
    libc::SYS_epoll_wait,
    libc::SYS_eventfd,
    libc::SYS_fork,
    libc::SYS_futimesat,
    libc::SYS_getdents,
    libc::SYS_getpgrp,
    libc::SYS_inotify_init,
    libc::SYS_lchown,
    libc::SYS_link,
    libc::SYS_lstat,
    libc::SYS_mkdir,
    libc::SYS_mknod,
    libc::SYS_open,
    libc::SYS_pause,
    libc::SYS_pipe,
    libc::SYS_poll,
    libc::SYS_readlink,
    libc::SYS_rename,
    libc::SYS_rmdir,
    libc::SYS_select,
    libc::SYS_signalfd,
    libc::SYS_stat,
    libc::SYS_symlink,
    libc::SYS_time,
    libc::SYS_unlink,
    libc::SYS_utime,
    libc::SYS_utimes,
    libc::SYS_vfork,
];
#[cfg(not(target_arch = "x86_64"))]
const OLD_CALLS: &[libc::c_long] = &[];

const CALLS: &[libc::c_long] = &[
    libc::SYS_accept,
    libc::SYS_accept4,
    libc::SYS_bind,
    libc::SYS_brk,
    libc::SYS_capget,
    libc::SYS_chdir,
    libc::SYS_clock_getres,
    libc::SYS_clock_gettime,
    libc::SYS_clock_nanosleep,
    libc::SYS_clone,
    libc::SYS_close,
    libc::SYS_close_range,
    libc::SYS_connect,
    libc::SYS_copy_file_range,
    libc::SYS_dup,
    libc::SYS_dup3,
    libc::SYS_epoll_create1,
    libc::SYS_epoll_ctl,
    libc::SYS_epoll_pwait,
    libc::SYS_epoll_pwait2,
    libc::SYS_eventfd2,
    libc::SYS_execve,
    libc::SYS_execveat,
    libc::SYS_exit,
    libc::SYS_exit_group,
    libc::SYS_faccessat,
    libc::SYS_faccessat2,
    libc::SYS_fadvise64,
    libc::SYS_fallocate,
    libc::SYS_fchdir,
    libc::SYS_fchmod,
    libc::SYS_fchmodat,
    libc::SYS_fchmodat2,
    libc::SYS_fchown,
    libc::SYS_fchownat,
    libc::SYS_fcntl,
    libc::SYS_fdatasync,
    libc::SYS_fgetxattr,
    libc::SYS_flistxattr,
    libc::SYS_flock,
    libc::SYS_fremovexattr,
    libc::SYS_fsetxattr,
    libc::SYS_fstat,
    libc::SYS_fstatfs,
    libc::SYS_fsync,
    libc::SYS_ftruncate,
    libc::SYS_futex,
    libc::SYS_futex_waitv,
    libc::SYS_get_mempolicy,
    libc::SYS_get_robust_list,
    libc::SYS_getcpu,
    libc::SYS_getcwd,
    libc::SYS_getdents64,
    libc::SYS_getegid,
    libc::SYS_geteuid,
    libc::SYS_getgid,
    libc::SYS_getgroups,
    libc::SYS_getitimer,
    libc::SYS_getpeername,
    libc::SYS_getpgid,
    libc::SYS_getpid,
    libc::SYS_getppid,
    libc::SYS_getpriority,
    libc::SYS_getrandom,
    libc::SYS_getresgid,
    libc::SYS_getresuid,
    libc::SYS_getrlimit,
    libc::SYS_getrusage,
    libc::SYS_getsid,
    libc::SYS_getsockname,
    libc::SYS_getsockopt,
    libc::SYS_gettid,
    libc::SYS_gettimeofday,
    libc::SYS_getuid,
    libc::SYS_getxattr,
    libc::SYS_inotify_add_watch,
    libc::SYS_inotify_init1,
    libc::SYS_inotify_rm_watch,
    libc::SYS_ioctl,
    libc::SYS_ioprio_get,
    libc::SYS_ioprio_set,
    libc::SYS_kill,
    libc::SYS_landlock_add_rule,
    libc::SYS_landlock_create_ruleset,
    libc::SYS_landlock_restrict_self,
    libc::SYS_lgetxattr,
    libc::SYS_linkat,
    libc::SYS_listen,
    libc::SYS_listxattr,
    libc::SYS_llistxattr,
    libc::SYS_lremovexattr,
    libc::SYS_lseek,
    libc::SYS_lsetxattr,
    libc::SYS_madvise,
    libc::SYS_membarrier,
    libc::SYS_memfd_create,
    libc::SYS_mincore,
    libc::SYS_mkdirat,
    libc::SYS_mknodat,
    libc::SYS_mlock,
    libc::SYS_mlock2,
    libc::SYS_mlockall,
    libc::SYS_mmap,
    libc::SYS_mprotect,
    libc::SYS_mremap,
    libc::SYS_msgctl,
    libc::SYS_msgget,
    libc::SYS_msgrcv,
    libc::SYS_msgsnd,
    libc::SYS_msync,
    libc::SYS_munlock,
    libc::SYS_munlockall,
    libc::SYS_munmap,
    libc::SYS_nanosleep,
    libc::SYS_newfstatat,
    libc::SYS_openat,
    libc::SYS_openat2,
    libc::SYS_personality,
    libc::SYS_pidfd_open,
    libc::SYS_pidfd_send_signal,
    libc::SYS_pipe2,
    libc::SYS_pkey_alloc,
    libc::SYS_pkey_free,
    libc::SYS_pkey_mprotect,
    libc::SYS_ppoll,
    libc::SYS_prctl,
    libc::SYS_pread64,
    libc::SYS_preadv,
    libc::SYS_preadv2,
    libc::SYS_prlimit64,
    libc::SYS_pselect6,
    libc::SYS_pwrite64,
    libc::SYS_pwritev,
    libc::SYS_pwritev2,
    libc::SYS_read,
    libc::SYS_readahead,
    libc::SYS_readlinkat,
    libc::SYS_readv,
    libc::SYS_recvfrom,
    libc::SYS_recvmmsg,
    libc::SYS_recvmsg,
    libc::SYS_removexattr,
    libc::SYS_renameat,
    libc::SYS_renameat2,
    libc::SYS_restart_syscall,
    libc::SYS_rseq,
    libc::SYS_rt_sigaction,
    libc::SYS_rt_sigpending,
    libc::SYS_rt_sigprocmask,
    libc::SYS_rt_sigqueueinfo,
    libc::SYS_rt_sigreturn,
    libc::SYS_rt_sigsuspend,
    libc::SYS_rt_sigtimedwait,
    libc::SYS_rt_tgsigqueueinfo,
    libc::SYS_sched_get_priority_max,
    libc::SYS_sched_get_priority_min,
    libc::SYS_sched_getaffinity,
    libc::SYS_sched_getattr,
    libc::SYS_sched_getparam,
    libc::SYS_sched_getscheduler,
    libc::SYS_sched_rr_get_interval,
    libc::SYS_sched_setaffinity,
    libc::SYS_sched_setattr,
    libc::SYS_sched_setparam,
    libc::SYS_sched_setscheduler,
    libc::SYS_sched_yield,
    libc::SYS_seccomp,
    libc::SYS_semctl,
    libc::SYS_semget,
    libc::SYS_semop,
    libc::SYS_semtimedop,
    libc::SYS_sendfile,
    libc::SYS_sendmmsg,
    libc::SYS_sendmsg,
    libc::SYS_sendto,
    libc::SYS_set_robust_list,
    libc::SYS_set_tid_address,
    libc::SYS_setitimer,
    libc::SYS_setpgid,
    libc::SYS_setpriority,
    libc::SYS_setrlimit,
    libc::SYS_setsid,
    libc::SYS_setsockopt,
    libc::SYS_setxattr,
    libc::SYS_shmat,
    libc::SYS_shmctl,
    libc::SYS_shmdt,
    libc::SYS_shmget,
    libc::SYS_shutdown,
    libc::SYS_sigaltstack,
    libc::SYS_signalfd4,
    libc::SYS_socket,
    libc::SYS_socketpair,
    libc::SYS_splice,
    libc::SYS_statfs,
    libc::SYS_statx,
    libc::SYS_symlinkat,
    libc::SYS_sync,
    libc::SYS_sync_file_range,
    libc::SYS_syncfs,
    libc::SYS_sysinfo,
    libc::SYS_tee,
    libc::SYS_tgkill,
    libc::SYS_timer_create,
    libc::SYS_timer_delete,
    libc::SYS_timer_getoverrun,
    libc::SYS_timer_gettime,
    libc::SYS_timer_settime,
    libc::SYS_timerfd_create,
    libc::SYS_timerfd_gettime,
    libc::SYS_timerfd_settime,
    libc::SYS_times,
    libc::SYS_tkill,
    libc::SYS_truncate,
    libc::SYS_umask,
    libc::SYS_uname,
    libc::SYS_unlinkat,
    libc::SYS_utimensat,
    libc::SYS_vmsplice,
    libc::SYS_wait4,
    libc::SYS_waitid,
    libc::SYS_write,
    libc::SYS_writev,
];
