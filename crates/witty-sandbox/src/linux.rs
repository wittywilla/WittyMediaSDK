// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Linux sandbox. In the order they are put on:
//!
//! 1. **A cgroup** for the room, when the system hands the host its own (systemd's `Delegate=yes`,
//!    or a container with a writable one): its memory and its number of tasks, all together.
//! 2. **Namespaces**, where the system lets an ordinary account make them. A room has a user and a
//!    network namespace; each program a mount, process, IPC, host name and cgroup namespace too. Its
//!    file system is new and empty, and holds what the sandbox was given, the C library and a few
//!    public files. Folders it may write are `noexec`, which also stops loading a library from them.
//! 3. **rlimits**, and no rights: every capability is dropped, and `no_new_privs` is set.
//! 4. **Landlock**: the same files once more. Without namespaces it is all that holds them.
//! 5. **seccomp** ([`filters`]): a list of the system calls it may make, and of what it may not ask
//!    of those: other kinds of sockets, and processes of its own unless it may start programs.
//! 6. Without a cgroup, what the room holds is **measured** ten times a second, and it is ended when
//!    that is too much, as on macOS.
//!
//! Everything is worked out before the fork. Between fork and exec there are only system calls, on
//! what is ready ([`Plan::enter`]).

#![allow(unsafe_code)]

#[path = "linux/filters.rs"]
mod filters;

use crate::{
    Layers, Network, Sandbox,
    unix::{FILES, Granted, Resource, Start, close_rest, invalid, limit, limit_time, saying, usual_signals},
    uses::Used,
};
use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, NetPort, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, Scope,
};
use seccompiler::BpfProgram;
use std::{
    collections::BTreeMap,
    ffi::{CStr, CString, OsStr},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, process::CommandExt},
    },
    path::{Component, Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock, PoisonError},
    time::Duration,
};

/// The most tasks (programs and their threads) of a room.
const TASKS: u64 = 1024;

/// What this system can do, found out once.
struct Able {
    /// Why it has no namespaces for us, when it hasn't.
    names: Result<(), String>,
    landlock: ABI,
    seccomp: bool,
    cgroup: Option<PathBuf>,
}

fn able() -> &'static Able {
    static ABLE: OnceLock<Able> = OnceLock::new();
    ABLE.get_or_init(|| Able {
        names: Names::new(true, true).map(drop).map_err(|e| e.to_string()),
        landlock: landlock_abi(),
        // Both are asked of the system without changing anything.
        seccomp: filters::known() && {
            let kill: u32 = 0x8000_0000; // SECCOMP_RET_KILL_PROCESS
            // SAFETY: SECCOMP_GET_ACTION_AVAIL (2) reads the one number it is pointed to.
            unsafe { libc::syscall(libc::SYS_seccomp, 2, 0, &raw const kill) == 0 }
        },
        cgroup: cgroup::handed_over(),
    })
}

fn landlock_abi() -> ABI {
    const VERSION: libc::c_uint = 1; // LANDLOCK_CREATE_RULESET_VERSION
    // SAFETY: with this flag it takes no rules, makes nothing, and gives the version.
    let v = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, null::<u8>(), 0, VERSION) };
    ABI::from(i32::try_from(v).unwrap_or(0).max(0))
}

/// Whether it has namespaces, and with them a file system and processes of its own.
fn named() -> bool {
    able().names.is_ok()
}

/// Shared memory with a name is in a file system of its own only where it has one.
pub(crate) fn own_shared_memory() -> bool {
    named()
}

pub(crate) fn own_ports(s: &Sandbox) -> bool {
    s.network == Network::None && named()
}

pub(crate) fn layers(s: &Sandbox) -> Layers {
    layers_on(able(), s)
}

fn layers_on(a: &Able, s: &Sandbox) -> Layers {
    let (named, l) = (a.names.is_ok(), a.landlock);
    Layers {
        // Before version 3 a file it wasn't given can be emptied.
        files: named || (l >= ABI::V3 && a.seccomp),
        network: match s.network {
            // seccomp leaves it no socket but local ones. With a port to reach, Landlock holds it to
            // that number, but on every computer.
            Network::None => named || (a.seccomp && s.port.is_none()),
            Network::Open => false,
        },
        // Named ones are files; the others are part of the network namespace.
        sockets: (named || l >= ABI::V9) && ((named && s.network == Network::None) || l >= ABI::V6),
        // Only Landlock keeps a program from becoming another file it may read.
        programs: s.programs || (a.seccomp && (!s.alone || l != ABI::Unsupported)),
        processes: named || (l >= ABI::V6 && a.seccomp),
        memory: true, // by a cgroup, or measured
        rights: a.seccomp,
    }
}

/// Whether only the host holds a sandbox to its memory here.
pub(crate) fn measured() -> bool {
    able().cgroup.is_none()
}

/// The memory a process holds, and the most it held.
pub(crate) fn memory(pid: u32) -> (u64, u64) {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let of = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    };
    // Its own and what it shares, but not the files it reads by mapping them.
    let now = ["RssAnon:", "RssShmem:", "VmSwap:"].iter().filter_map(|n| of(n)).sum();
    (now, of("VmHWM:").unwrap_or(0).max(now))
}

/// What a process uses now. `None` when it has ended.
pub(crate) fn used(pid: u32) -> Option<Used> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the name, which may hold brackets: its state, and what follows it.
    let all: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let number = |i: usize| all.get(i)?.parse::<u64>().ok();
    // SAFETY: it takes no pointers.
    let second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|n| *n > 0).unwrap_or(100);
    let ticks = number(11)? + number(12)?;
    Some(Used { processor: Duration::from_millis(ticks * 1000 / second), threads: number(17)? as u32 })
}

/// What a room has besides its folder.
#[derive(Debug)]
pub(crate) struct Place {
    names: Option<Names>,
    cgroup: Option<cgroup::Group>,
}

impl Place {
    pub(crate) fn new(s: &Sandbox) -> io::Result<Self> {
        let a = able();
        let names = if named() { Some(Names::new(s.network == Network::None, false)?) } else { None };
        let cgroup = a.cgroup.as_deref().map(|at| cgroup::Group::new(at, s.memory)).transpose()?;
        Ok(Self { names, cgroup })
    }

    /// Whether nothing but the host holds it to its memory.
    pub(crate) fn watches(&self) -> bool {
        self.cgroup.is_none()
    }

    /// These processes and all they started.
    pub(crate) fn members(&self, roots: &[i32]) -> io::Result<Vec<u32>> {
        if let Some(g) = &self.cgroup {
            return g.members();
        }
        let roots: Vec<u32> = roots.iter().map(|p| *p as u32).collect();
        if self.names.is_some() {
            // The first process of a process namespace inherits every orphan in it.
            let mut all = roots;
            let mut i = 0;
            while let Some(p) = all.get(i).copied() {
                i += 1;
                all.extend(children(p));
            }
            return Ok(all);
        }
        // Without one they can't leave the session they are in (see `filters`).
        let mut all = Vec::new();
        for e in std::fs::read_dir("/proc")?.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
            // After the name, which may hold brackets: the state, the parent, the group, the session.
            let session = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(3)?.parse::<u32>().ok());
            if session.is_some_and(|s| roots.contains(&s)) {
                all.push(pid);
            }
        }
        Ok(all)
    }

    /// Ends what its programs started, also what outlived the one that did.
    pub(crate) fn kill(&self, roots: &[i32]) {
        if let Some(g) = &self.cgroup {
            g.kill();
        } else if self.names.is_none() {
            // They can't leave the session. One that starts others all the while is looked for again.
            for _ in 0..100 {
                let others: Vec<i32> =
                    self.members(roots).unwrap_or_default().into_iter().map(|p| p as i32).filter(|p| !roots.contains(p)).collect();
                if others.is_empty() {
                    return;
                }
                for p in others {
                    // SAFETY: it takes no pointers. It was in a session of ours just now.
                    unsafe { libc::kill(p, libc::SIGKILL) };
                }
            }
        }
        // With namespaces, all of them end with the first process.
    }

    pub(crate) fn peak(&self) -> Option<u64> {
        self.cgroup.as_ref()?.peak()
    }

    /// Whether the system ended something in it for its memory.
    pub(crate) fn over(&self) -> bool {
        self.cgroup.as_ref().is_some_and(cgroup::Group::over)
    }
}

fn children(pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
    let text = tasks.flatten().filter_map(|t| std::fs::read_to_string(t.path().join("children")).ok());
    text.flat_map(|t| t.split_whitespace().filter_map(|c| c.parse().ok()).collect::<Vec<u32>>()).collect()
}

/// The user namespace of a room, and its network namespace unless it has the network itself.
#[derive(Debug)]
struct Names {
    user: OwnedFd,
    net: Option<OwnedFd>,
}

impl Names {
    /// Makes them, in a process that lives no longer than this call. With `all` it also tries what a
    /// program's start needs besides, and leaves nothing of it.
    fn new(own_net: bool, all: bool) -> io::Result<Self> {
        // SAFETY: they take no pointers and always succeed.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        // It keeps the account it has, and no other is there.
        let (uids, gids) = (format!("{uid} {uid} 1"), format!("{gid} {gid} 1"));
        // One at a time: a copy made meanwhile would hold the pipe's other end open.
        static ONE: Mutex<()> = Mutex::new(());
        let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut from, to) = io::pipe()?;
        let to_fd = to.as_raw_fd();
        // SAFETY: the child is a copy of this one thread. It makes only system calls, on what was
        // made before, and leaves with _exit.
        let pid = unsafe { libc::fork() };
        if pid == -1 {
            return Err(io::Error::last_os_error());
        }
        if pid == 0 {
            // SAFETY: as above.
            unsafe {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0); // it never outlives the host
                let r = apart(own_net, uids.as_bytes(), gids.as_bytes()).and_then(|()| if all { try_mounts() } else { Ok(()) });
                let said = match r {
                    Ok(()) => 0,
                    Err(e) => e.raw_os_error().unwrap_or(-1),
                }
                .to_ne_bytes();
                libc::write(to_fd, said.as_ptr().cast(), said.len());
                loop {
                    libc::pause(); // until the host has what it wants, and ends it
                }
            }
        }
        drop(to);
        let mut said = [0; 4];
        let r = from.read_exact(&mut said).and_then(|()| match i32::from_ne_bytes(said) {
            0 => {
                let of = |n: &str| std::fs::File::open(format!("/proc/{pid}/ns/{n}")).map(OwnedFd::from);
                Ok(Self { user: of("user")?, net: if own_net { Some(of("net")?) } else { None } })
            }
            e => Err(io::Error::from_raw_os_error(e)),
        });
        // SAFETY: it is our child, and nobody else waits for it, so the number is still its own.
        unsafe { libc::kill(pid, libc::SIGKILL) };
        // SAFETY: as above, and a null status is allowed.
        while unsafe { libc::waitpid(pid, null_mut(), 0) } == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {}
        r.map_err(|e| saying("making its namespaces", &e))
    }
}

/// What a system call that gives -1 for an error did.
fn done(r: impl Into<i64>) -> io::Result<()> {
    if r.into() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Puts this process in a user namespace, and a network namespace with only a loopback. Only system
/// calls.
fn apart(own_net: bool, uids: &[u8], gids: &[u8]) -> io::Result<()> {
    // SAFETY: none takes a pointer but to what is on this stack, of the size said.
    unsafe {
        done(libc::unshare(libc::CLONE_NEWUSER | if own_net { libc::CLONE_NEWNET } else { 0 }))?;
        // The host opens our namespaces through /proc, which a process that changed its rights hides.
        done(libc::prctl(libc::PR_SET_DUMPABLE, 1, 0, 0, 0))?;
        match write_to(c"/proc/self/setgroups", b"deny") {
            Err(e) if e.raw_os_error() != Some(libc::ENOENT) => return Err(e),
            _ => {}
        }
        write_to(c"/proc/self/gid_map", gids)?;
        write_to(c"/proc/self/uid_map", uids)?;
        if own_net {
            let s = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
            done(s)?;
            let mut r: libc::ifreq = std::mem::zeroed();
            r.ifr_name[0] = b'l' as libc::c_char;
            r.ifr_name[1] = b'o' as libc::c_char;
            r.ifr_ifru.ifru_flags = (libc::IFF_UP | libc::IFF_RUNNING) as libc::c_short;
            let up = done(libc::ioctl(s, libc::SIOCSIFFLAGS as _, &r));
            libc::close(s);
            up?;
        }
    }
    Ok(())
}

/// Writes to a file in one call. Only system calls.
fn write_to(path: &CStr, what: &[u8]) -> io::Result<()> {
    // SAFETY: path ends in NUL, and what has the length said.
    unsafe {
        let f = libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        done(f)?;
        let r = done(libc::write(f, what.as_ptr().cast(), what.len()) as i64);
        libc::close(f);
        r
    }
}

/// Everything a program's start asks of the system for its file system, in a mount namespace that
/// is gone with this process. A system may let us make namespaces and then nothing in them.
fn try_mounts() -> io::Result<()> {
    // SAFETY: it takes no pointers.
    done(unsafe { libc::unshare(APART) })?;
    new_root()?;
    set_mount(c"/", libc::MOUNT_ATTR_RDONLY, 0)
}

/// The namespaces each program has of its own.
const APART: libc::c_int = libc::CLONE_NEWNS | libc::CLONE_NEWPID | libc::CLONE_NEWIPC | libc::CLONE_NEWUTS | libc::CLONE_NEWCGROUP;

fn mount(what: Option<&CStr>, at: &CStr, kind: Option<&CStr>, flags: libc::c_ulong, more: Option<&CStr>) -> io::Result<()> {
    let p = |s: Option<&CStr>| s.map_or(null(), CStr::as_ptr);
    // SAFETY: each is null or ends in NUL, as mount(2) takes them.
    done(unsafe { libc::mount(p(what), at.as_ptr(), p(kind), flags, p(more).cast()) })
}

/// Adds restrictions to a mount, and with `AT_RECURSIVE` to all under it. It never lifts one.
fn set_mount(at: &CStr, set: u64, flags: libc::c_int) -> io::Result<()> {
    let attr = libc::mount_attr { attr_set: set, attr_clr: 0, propagation: 0, userns_fd: 0 };
    let size = size_of::<libc::mount_attr>();
    // SAFETY: at ends in NUL, and attr has the size said.
    done(unsafe { libc::syscall(libc::SYS_mount_setattr, libc::AT_FDCWD, at.as_ptr(), flags, &raw const attr, size) })
}

/// Makes an empty file system the root. The old one is at `/old`, and the one to come at `/new`.
fn new_root() -> io::Result<()> {
    // Nothing mounted here is seen outside.
    mount(None, c"/", None, libc::MS_REC | libc::MS_PRIVATE, None)?;
    // Any folder that is there will do, as it comes back when the old root moves away.
    let at = c"/proc";
    mount(Some(c"tmpfs"), at, Some(c"tmpfs"), libc::MS_NOSUID | libc::MS_NODEV, Some(c"size=1m,mode=0755"))?;
    // SAFETY: each path ends in NUL.
    unsafe {
        done(libc::chdir(at.as_ptr()))?;
        done(libc::mkdir(c"old".as_ptr(), 0o755))?;
        done(libc::mkdir(c"new".as_ptr(), 0o755))?;
        done(libc::syscall(libc::SYS_pivot_root, c".".as_ptr(), c"old".as_ptr()))?;
        done(libc::chdir(c"/".as_ptr()))?;
    }
    mount(Some(c"tmpfs"), c"/new", Some(c"tmpfs"), libc::MS_NOSUID | libc::MS_NODEV, Some(c"size=4m,mode=0755"))
}

/// One step in making a program's file system.
#[derive(Debug)]
enum Step {
    /// A folder to mount in.
    Dir(CString),
    /// An empty file to mount on.
    File(CString),
    /// A link, first where it leads.
    Link(CString, CString),
    /// What the old root has at the first path, at the second, with these restrictions.
    Bind(CString, CString, u64),
    /// The same, only while the first path is that very file and no link leads there.
    BindExactly(CString, CString, u64, (u64, u64)),
}

impl Step {
    fn take(&self) -> io::Result<()> {
        // SAFETY: each path ends in NUL.
        unsafe {
            match self {
                Self::Dir(at) => match done(libc::mkdir(at.as_ptr(), 0o755)) {
                    Err(e) if e.raw_os_error() == Some(libc::EEXIST) => Ok(()),
                    r => r,
                },
                Self::File(at) => {
                    let f = libc::open(at.as_ptr(), libc::O_CREAT | libc::O_WRONLY | libc::O_CLOEXEC, 0o644);
                    done(f)?;
                    done(libc::close(f))
                }
                Self::Link(to, at) => done(libc::symlink(to.as_ptr(), at.as_ptr())),
                Self::Bind(from, at, set) => {
                    mount(Some(from), at, None, libc::MS_BIND | libc::MS_REC, None)?;
                    set_mount(at, *set, libc::AT_RECURSIVE)
                }
                Self::BindExactly(from, at, set, is) => {
                    const EMPTY_PATH: libc::c_uint = 4; // MOVE_MOUNT_F_EMPTY_PATH
                    const CLONE: libc::c_uint = 1; // OPEN_TREE_CLONE
                    let f = open_exactly(from, *is)?;
                    let how = CLONE | (libc::O_CLOEXEC | libc::AT_EMPTY_PATH | libc::AT_RECURSIVE) as libc::c_uint;
                    let tree = libc::syscall(libc::SYS_open_tree, f, c"".as_ptr(), how);
                    done(tree)?;
                    done(libc::syscall(libc::SYS_move_mount, tree, c"".as_ptr(), libc::AT_FDCWD, at.as_ptr(), EMPTY_PATH))?;
                    // Both close when the program starts, too.
                    libc::close(tree as libc::c_int);
                    libc::close(f);
                    set_mount(at, *set, libc::AT_RECURSIVE)
                }
            }
        }
    }
}

/// Opens a path no part of which is a link, and only the very file it is said to be. System calls only.
fn open_exactly(path: &CStr, is: (u64, u64)) -> io::Result<libc::c_int> {
    // SAFETY: an all-zero open_how and stat are valid; path ends in NUL, and both live past the calls.
    unsafe {
        let mut how: libc::open_how = std::mem::zeroed();
        how.flags = (libc::O_PATH | libc::O_CLOEXEC) as u64;
        how.resolve = libc::RESOLVE_NO_SYMLINKS;
        let f = libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, path.as_ptr(), &raw const how, size_of::<libc::open_how>());
        done(f)?;
        let f = f as libc::c_int;
        let mut found: libc::stat64 = std::mem::zeroed();
        let r = done(libc::fstat64(f, &mut found));
        if r.is_ok() && (found.st_dev, found.st_ino) == is {
            return Ok(f);
        }
        libc::close(f);
        r?;
        Err(io::Error::from_raw_os_error(libc::ESTALE))
    }
}

/// What a program may do with something it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum May {
    Read,
    Write,
    Connect,
    Device,
    /// Read and write, and nothing else that a device can be asked.
    Null,
}

impl May {
    fn mount(self) -> u64 {
        const ALL: u64 = libc::MOUNT_ATTR_NOSUID;
        match self {
            Self::Read => ALL | libc::MOUNT_ATTR_NODEV | libc::MOUNT_ATTR_RDONLY,
            Self::Write | Self::Connect => ALL | libc::MOUNT_ATTR_NODEV | libc::MOUNT_ATTR_NOEXEC,
            Self::Device | Self::Null => ALL | libc::MOUNT_ATTR_NOEXEC,
        }
    }

    fn landlock(self, abi: ABI) -> BitFlags<AccessFs> {
        // Each by its name, so that a right a later version adds is refused until it is thought of.
        let may = match self {
            Self::Read => AccessFs::Execute | AccessFs::ReadFile | AccessFs::ReadDir,
            Self::Write => {
                AccessFs::ReadFile
                    | AccessFs::ReadDir
                    | AccessFs::WriteFile
                    | AccessFs::Truncate
                    | AccessFs::Refer
                    | AccessFs::RemoveDir
                    | AccessFs::RemoveFile
                    | AccessFs::MakeDir
                    | AccessFs::MakeReg
                    | AccessFs::MakeSock
                    | AccessFs::MakeFifo
                    | AccessFs::MakeSym
                    | AccessFs::ResolveUnix
            }
            Self::Connect => AccessFs::ResolveUnix.into(),
            Self::Null => AccessFs::ReadFile | AccessFs::WriteFile,
            Self::Device => AccessFs::ReadFile | AccessFs::WriteFile | AccessFs::ReadDir | AccessFs::IoctlDev,
        };
        may & AccessFs::from_all(abi)
    }
}

/// What every program is given besides: what it takes to start, and what anyone may know.
fn usual(s: &Sandbox) -> BTreeMap<PathBuf, May> {
    let mut all = BTreeMap::new();
    let mut add = |p: &str, may: May| {
        if Path::new(p).exists() {
            all.insert(PathBuf::from(p), may);
        }
    };
    for d in ["null", "zero", "full", "random", "urandom"] {
        add(&format!("/dev/{d}"), May::Null);
    }
    let mut read = vec![
        "/etc/ld.so.cache",
        "/etc/localtime",
        // Public certificates only, each folder by its name: private keys lie beside them, which a
        // server that runs as root could read.
        "/etc/ssl/certs",
        "/etc/ssl/cert.pem",
        "/etc/ssl/openssl.cnf",
        "/etc/pki/tls/certs",
        "/etc/pki/tls/cert.pem",
        "/etc/pki/ca-trust/extracted",
        "/etc/ca-certificates/extracted",
        "/usr/share/ca-certificates",
        "/usr/local/share/ca-certificates",
        "/usr/share/zoneinfo",
        "/sys/devices/system/cpu",
    ];
    if s.network == Network::Open {
        read.extend(["/etc/resolv.conf", "/etc/hosts", "/etc/nsswitch.conf", "/etc/services", "/etc/gai.conf"]);
    }
    if s.gpu {
        // The card's drivers are the system's own, and may be anywhere among its libraries.
        read.extend(LIBRARIES);
        read.extend(["/opt/amdgpu", "/usr/share/libdrm", "/usr/share/glvnd", "/usr/share/vulkan", "/etc/vulkan", "/etc/OpenCL"]);
        // What the system says of each card, and of nothing else that is plugged in.
        for e in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
            if !e.file_name().as_bytes().starts_with(b"renderD") {
                continue;
            }
            if let Ok(number) = std::fs::read_to_string(e.path().join("dev")) {
                add(&format!("/sys/dev/char/{}", number.trim()), May::Read);
            }
            if let Ok(card) = e.path().join("device").canonicalize() {
                add(&card.to_string_lossy(), May::Read);
            }
        }
        for d in cards() {
            add(&d, May::Device);
        }
    }
    for p in read {
        add(p, May::Read);
    }
    for dir in LIBRARIES {
        let multi = format!("{dir}/{}-linux-gnu", std::env::consts::ARCH);
        for d in [dir, &multi] {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.file_name().to_str().is_some_and(is_c_library) {
                    add(&e.path().to_string_lossy(), May::Read);
                }
            }
        }
    }
    all
}

/// Where a system keeps its libraries.
const LIBRARIES: [&str; 4] = ["/lib", "/lib64", "/usr/lib", "/usr/lib64"];

/// Whether this is the system's program loader, which starts every other program.
fn is_loader(p: &Path) -> bool {
    p.is_file() && p.file_name().and_then(OsStr::to_str).is_some_and(|n| ["ld-", "libc.musl-", "ld.so"].iter().any(|l| n.starts_with(l)))
}

/// Whether this is a part of the system's C library, or what compilers count on beside it. No other
/// library of the system is given.
fn is_c_library(name: &str) -> bool {
    const PARTS: [&str; 13] = [
        "libc.so.6",
        "libm.so.6",
        "libmvec.so.1",
        "libdl.so.2",
        "libpthread.so.0",
        "librt.so.1",
        "libutil.so.1",
        "libresolv.so.2",
        "libnss_dns.so.2",
        "libnss_files.so.2",
        "libgcc_s.so.1",
        "libstdc++.so.6",
        "libatomic.so.1",
    ];
    PARTS.contains(&name) || ["ld-linux", "ld-musl-", "libc.musl-"].iter().any(|p| name.starts_with(p))
}

/// The devices of graphics cards: only the parts that draw and code, never a screen.
fn cards() -> Vec<String> {
    let numbered = |dir: &str, starts: &str| -> Vec<String> {
        let all = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
        let is = |n: &String| n.strip_prefix(starts).is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()));
        all.filter(is).map(|n| format!("{dir}/{n}")).collect()
    };
    let mut all = numbered("/dev/dri", "renderD");
    all.extend(numbered("/dev", "nvidia"));
    // NVIDIA's, AMD's for computing, the one of a Linux in Windows, and the coders of small boards.
    let named = ["nvidiactl", "nvidia-uvm", "kfd", "dxg", "mpp_service", "rga", "dma_heap/system"];
    all.extend(named.map(|n| format!("/dev/{n}")));
    all
}

fn c(p: impl AsRef<OsStr>) -> io::Result<CString> {
    CString::new(p.as_ref().as_bytes()).map_err(|_| invalid("a path holds a NUL".into()))
}

/// The steps that put these in the new root. Each is at the path it really has, and `also` says
/// under which other names it was asked for.
fn steps(all: &BTreeMap<PathBuf, May>, also: &[(PathBuf, PathBuf)], exact: &[(PathBuf, (u64, u64))]) -> io::Result<Vec<Step>> {
    let mut steps = Vec::new();
    let new = |p: &Path| c(Path::new("/new").join(p.strip_prefix("/").unwrap_or(p)));
    let mut made = std::collections::BTreeSet::new();
    let mut folders = |p: &Path, steps: &mut Vec<Step>| -> io::Result<()> {
        let mut at = PathBuf::from("/");
        for part in p.components().filter(|c| matches!(c, Component::Normal(_))) {
            at.push(part);
            if made.insert(at.clone()) {
                steps.push(Step::Dir(new(&at)?));
            }
        }
        Ok(())
    };
    // A program finds its loader at /lib64, which most systems make a link to /usr/lib64.
    for l in ["/bin", "/sbin", "/lib", "/lib64"] {
        if let Ok(to) = std::fs::read_link(l) {
            let to = to.strip_prefix("/").map(Path::to_owned).unwrap_or(to);
            folders(&Path::new("/").join(&to), &mut steps)?;
            steps.push(Step::Link(c(&to)?, new(Path::new(l))?));
        }
    }
    // A folder comes before what is in it, as a path sorts before those it starts.
    let mut in_old: Vec<&Path> = Vec::new();
    for (p, may) in all {
        let old = Path::new("/old").join(p.strip_prefix("/").unwrap_or(p));
        // Within something given already it is there; making it would make it outside too.
        if !in_old.iter().any(|o| p.starts_with(o)) {
            if p.is_dir() {
                folders(p, &mut steps)?;
            } else {
                folders(p.parent().unwrap_or(p), &mut steps)?;
                steps.push(Step::File(new(p)?));
            }
        }
        steps.push(match exact.iter().find(|(e, _)| e == p) {
            Some((_, is)) => Step::BindExactly(c(old)?, new(p)?, may.mount(), *is),
            None => Step::Bind(c(old)?, new(p)?, may.mount()),
        });
        in_old.push(p);
    }
    for (name, is) in also {
        let there = name.components().take(2).collect::<PathBuf>();
        if name == is
            || in_old.iter().any(|o| name.starts_with(o))
            || std::fs::read_link(&there).is_ok() && LIBRARIES.iter().any(|l| there == Path::new(l))
        {
            continue; // it is there by itself, or through the links above
        }
        folders(name.parent().unwrap_or(name), &mut steps)?;
        steps.push(Step::Link(c(is)?, new(name)?));
        in_old.push(name);
    }
    for (to, at) in [
        ("/proc/self/fd", "/dev/fd"),
        ("/proc/self/fd/0", "/dev/stdin"),
        ("/proc/self/fd/1", "/dev/stdout"),
        ("/proc/self/fd/2", "/dev/stderr"),
    ] {
        steps.push(Step::Link(c(to)?, new(Path::new(at))?));
    }
    steps.push(Step::Dir(c("/new/proc")?));
    Ok(steps)
}

/// All a program's start needs between fork and exec.
struct Plan {
    /// The room's cgroup, to join.
    cgroup: Option<OwnedFd>,
    names: Option<Fresh>,
    dir: CString,
    limits: Vec<(Resource, u64)>,
    /// The seconds of the processor's time it may have.
    time: Option<u64>,
    landlock: Option<OwnedFd>,
    filters: Vec<BpfProgram>,
    /// Where it says its number, and what went wrong.
    tell: OwnedFd,
}

/// The part of a [`Plan`] that is for namespaces.
struct Fresh {
    user: OwnedFd,
    net: Option<OwnedFd>,
    steps: Vec<Step>,
}

/// What the start was doing when it failed, for the host's error.
const DOING: [&str; 9] = [
    "starting it",
    "joining its cgroup",
    "joining its namespaces",
    "making its processes its own",
    "making its file system",
    "going to its folder",
    "setting its limits",
    "giving up its rights",
    "closing its sandbox",
];

/// What it tells first: its number follows.
const PID: i32 = -1;

impl Plan {
    fn say(&self, what: i32, value: i32) {
        let b = [what, value];
        // SAFETY: b has the size said, which a pipe takes whole.
        unsafe { libc::write(self.tell.as_raw_fd(), b.as_ptr().cast(), size_of_val(&b)) };
    }

    /// Goes into the sandbox. Runs between fork and exec in a copy of a program with many threads:
    /// system calls only, on what is ready, and nothing that takes memory or a lock.
    fn enter(&self) -> io::Result<()> {
        let mut at = 0;
        let r = self.steps(&mut at);
        if let Err(e) = &r {
            self.say(at, e.raw_os_error().unwrap_or(0));
        }
        r
    }

    fn steps(&self, at: &mut i32) -> io::Result<()> {
        close_rest();
        usual_signals();
        *at = 1;
        if let Some(g) = &self.cgroup {
            // SAFETY: two bytes, of a constant. "0" is whoever writes it.
            done(unsafe { libc::write(g.as_raw_fd(), c"0".as_ptr().cast(), 1) } as i64)?;
        }
        // When the computer is out of memory, the system ends this before anything else, and it can't take
        // that back. A system that hides the file ends what it likes.
        let _ = write_to(c"/proc/self/oom_score_adj", b"1000");
        if let Some(n) = &self.names {
            *at = 2;
            // SAFETY: the files are namespaces that we hold open.
            unsafe {
                done(libc::setns(n.user.as_raw_fd(), libc::CLONE_NEWUSER))?;
                if let Some(net) = &n.net {
                    done(libc::setns(net.as_raw_fd(), libc::CLONE_NEWNET))?;
                }
            }
            *at = 3;
            // SAFETY: neither takes a pointer. Without CLONE_VM this is a fork: the copy goes on
            // from here with memory of its own. As its parent is ours, the host can wait for it.
            let pid = unsafe {
                done(libc::unshare(APART))?;
                libc::syscall(libc::SYS_clone, (libc::CLONE_PARENT | libc::SIGCHLD) as libc::c_ulong, 0_usize, 0_usize, 0_usize, 0_usize)
            };
            done(pid)?;
            if pid != 0 {
                self.say(PID, pid as i32);
                // SAFETY: it ends this process at once, and runs nothing of the host's.
                unsafe { libc::_exit(0) };
            }
        } else {
            // SAFETY: it can't fail.
            self.say(PID, unsafe { libc::getpid() });
        }
        *at = 4;
        // SAFETY: it takes no pointers.
        done(unsafe { libc::setsid() })?;
        if let Some(n) = &self.names {
            self.root(n)?;
        }
        *at = 5;
        // SAFETY: dir ends in NUL.
        done(unsafe { libc::chdir(self.dir.as_ptr()) })?;
        *at = 6;
        for (what, most) in &self.limits {
            limit(*what, *most)?;
        }
        if let Some(t) = self.time {
            limit_time(t)?;
        }
        *at = 7;
        drop_rights()?;
        // It ends when the thread of the host that started it does.
        // SAFETY: it takes no pointers.
        done(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) })?;
        *at = 8;
        if let Some(l) = &self.landlock {
            // SAFETY: the file is a Landlock ruleset that we hold open.
            done(unsafe { libc::syscall(libc::SYS_landlock_restrict_self, l.as_raw_fd(), 0) })?;
        }
        for f in &self.filters {
            // It makes two system calls and takes no memory.
            seccompiler::apply_filter(f).map_err(|_| io::Error::last_os_error())?;
        }
        Ok(())
    }

    fn root(&self, n: &Fresh) -> io::Result<()> {
        // What this computer is called is often a person's name.
        // SAFETY: the name has the five bytes said.
        done(unsafe { libc::sethostname(c"witty".as_ptr(), 5) })?;
        new_root()?;
        for s in &n.steps {
            s.take()?;
        }
        // Its own processes only. A system that hides parts of its /proc gives us no new one, and
        // then there is none.
        let flags = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC | libc::MS_RDONLY;
        if mount(Some(c"proc"), c"/new/proc", Some(c"proc"), flags, None).is_ok()
            && let Some(l) = &self.landlock
        {
            allow(l, c"/new/proc", (AccessFs::ReadFile | AccessFs::ReadDir).bits())?;
        }
        // SAFETY: each path ends in NUL.
        unsafe {
            done(libc::umount2(c"/old".as_ptr(), libc::MNT_DETACH))?;
            done(libc::chdir(c"/new".as_ptr()))?;
            // The old root ends up on top of the new one, and goes.
            done(libc::syscall(libc::SYS_pivot_root, c".".as_ptr(), c".".as_ptr()))?;
            done(libc::umount2(c".".as_ptr(), libc::MNT_DETACH))?;
            done(libc::chdir(c"/".as_ptr()))?;
        }
        set_mount(c"/", libc::MOUNT_ATTR_RDONLY, 0)
    }
}

/// Adds a rule to a Landlock ruleset, with system calls only.
fn allow(ruleset: &OwnedFd, path: &CStr, may: u64) -> io::Result<()> {
    #[repr(C, packed)]
    struct Beneath {
        allowed: u64,
        parent: i32,
    }
    // SAFETY: path ends in NUL; the rule is laid out as `landlock_path_beneath_attr`, and lives past
    // the call.
    unsafe {
        let f = libc::open(path.as_ptr(), libc::O_PATH | libc::O_CLOEXEC);
        done(f)?;
        let rule = Beneath { allowed: may, parent: f };
        let r = done(libc::syscall(libc::SYS_landlock_add_rule, ruleset.as_raw_fd(), 1, &raw const rule, 0));
        libc::close(f);
        r
    }
}

/// Gives up every right a process can have, and the way to any. System calls only.
fn drop_rights() -> io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: i32,
    }
    let header = Header { version: 0x2008_0522, pid: 0 }; // _LINUX_CAPABILITY_VERSION_3
    let none = [0_u32; 6];
    // SAFETY: header and none are laid out as capset(2) takes them; the rest takes no pointers.
    unsafe {
        // What a program could get back by starting as root. An account that isn't root has none to
        // give up, and root without the right to do so is held by no_new_privs.
        for cap in 0..64 {
            libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0);
        }
        libc::prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_CLEAR_ALL, 0, 0, 0);
        done(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0))?;
        done(libc::syscall(libc::SYS_capset, &raw const header, none.as_ptr()))
    }
}

/// The Landlock rules for all it is given, or `None` on a system without Landlock.
fn ruleset(
    s: &Sandbox,
    all: &BTreeMap<PathBuf, May>,
    exact: &[(PathBuf, (u64, u64))],
    program: &Path,
    abi: ABI,
) -> Result<Option<OwnedFd>, Box<dyn std::error::Error>> {
    if abi == ABI::Unsupported {
        return Ok(None);
    }
    // The version is the system's own, so whatever it doesn't take is an error and not passed over.
    let mut r = Ruleset::default().set_compatibility(CompatLevel::HardRequirement).handle_access(AccessFs::from_all(abi))?;
    if abi >= ABI::V6 {
        r = r.scope(Scope::from_all(abi))?;
    }
    // Where the ports aren't its own, Landlock holds it to the one it is given.
    let ports = s.network == Network::None && !named() && abi >= ABI::V4;
    if ports {
        r = r.handle_access(AccessNet::from_all(abi))?;
    }
    let mut r = r.create()?;
    for (p, may) in all {
        let mut may = may.landlock(abi);
        if s.alone && !(p == program || is_loader(p)) {
            may &= !AccessFs::Execute;
        }
        if !p.is_dir() {
            may &= AccessFs::from_file(abi) | (AccessFs::from_all(abi) & AccessFs::ResolveUnix);
        }
        if !may.is_empty() {
            r = match exact.iter().find(|(e, _)| e == p) {
                // SAFETY: open_exactly gives a new file, ours.
                Some((_, is)) => r.add_rule(PathBeneath::new(unsafe { OwnedFd::from_raw_fd(open_exactly(&c(p)?, *is)?) }, may))?,
                None => r.add_rule(PathBeneath::new(PathFd::new(p)?, may))?,
            };
        }
    }
    if s.alone && !all.contains_key(program) {
        let may = AccessFs::Execute | AccessFs::ReadFile;
        r = r.add_rule(PathBeneath::new(PathFd::new(program)?, may))?;
    }
    if let Some(port) = s.port.filter(|_| ports) {
        r = r.add_rule(NetPort::new(port, AccessNet::ConnectTcp))?;
    }
    Ok(r.into())
}

/// Starts a program: its number, once it runs.
pub(crate) fn start(mut s: Start<'_>) -> io::Result<i32> {
    let a = able();
    let mut also = Vec::new();
    let mut all = BTreeMap::new();
    for (p, may) in usual(s.sandbox) {
        let is = p.canonicalize()?;
        also.push((p, is.clone()));
        all.insert(is, may);
    }
    // What the host gives counts for more.
    let Granted { read, write, sockets, devices, exact: _ } = &s.granted;
    let own = [s.own.to_owned()];
    for (list, may) in [
        (&read[..], May::Read),
        (&devices[..], May::Device),
        (&sockets[..], May::Connect),
        (&write[..], May::Write),
        (&own[..], May::Write),
    ] {
        all.extend(list.iter().map(|p| (p.clone(), may)));
    }
    let asked = [&s.sandbox.read, &s.sandbox.write, &s.sandbox.sockets, &s.sandbox.devices].into_iter().flatten();
    also.extend(asked.zip([read, write, sockets, devices].into_iter().flatten()).map(|(a, b)| (a.clone(), b.clone())));
    also.sort();
    also.dedup();

    let mut limits = vec![(libc::RLIMIT_CORE, 0), (libc::RLIMIT_NOFILE, FILES)];
    if s.place.names.is_some() {
        limits.push((libc::RLIMIT_NPROC, TASKS)); // counted in its own user namespace
    }
    if let Some(m) = s.sandbox.memory.filter(|_| s.place.cgroup.is_none()) {
        limits.push((libc::RLIMIT_DATA, m));
    }
    let names = match &s.place.names {
        None => None,
        Some(n) => {
            let mut steps = steps(&all, &also, &s.granted.exact)?;
            steps.push(Step::Link(c(s.own.join("shm"))?, c("/new/dev/shm")?));
            let net = n.net.as_ref().map(OwnedFd::try_clone).transpose()?;
            Some(Fresh { user: n.user.try_clone()?, net, steps })
        }
    };
    let landlock = ruleset(s.sandbox, &all, &s.granted.exact, s.program, a.landlock)
        .map_err(|e| io::Error::other(format!("its Landlock rules: {e}")))?;
    let (mut told, tell) = io::pipe()?;
    let plan = Plan {
        cgroup: s.place.cgroup.as_ref().map(cgroup::Group::door).transpose()?,
        names,
        dir: c(s.dir)?,
        limits,
        time: s.sandbox.processor_time.map(|t| t.as_secs().max(1)),
        landlock,
        filters: if a.seccomp { filters::of(s.sandbox, named(), s.place.cgroup.is_some()).map_err(io::Error::other)? } else { Vec::new() },
        tell: tell.into(),
    };

    let mut command = Command::new(s.program);
    command.args(s.args);
    s.dress(&mut command);
    // SAFETY: `enter` keeps to what may be done between fork and exec: see there.
    unsafe { command.pre_exec(move || plan.enter()) };
    let begun = command.spawn();
    drop(command); // the last end of `tell` here
    let mut said = Vec::new();
    told.read_to_end(&mut said)?;
    let mut said = said.chunks_exact(8).map(|b| {
        let n = |i: usize| i32::from_ne_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        (n(0), n(4))
    });
    let (mut pid, mut wrong) = (None, None);
    for (what, value) in &mut said {
        if what == PID { pid = Some(value) } else { wrong = usize::try_from(what).ok().and_then(|w| DOING.get(w)) }
    }
    let started = match begun {
        Ok(mut first) => {
            if s.place.names.is_some() {
                first.wait()?; // it only made way for the program
            }
            pid.ok_or_else(|| io::Error::other("it didn't say its number"))
        }
        Err(e) => {
            // The program's own process was the host's child too, unless the command waited for it.
            if let Some(p) = pid.filter(|_| s.place.names.is_some()) {
                // SAFETY: it is our child, which failed to start and ends by itself.
                unsafe { libc::waitpid(p, null_mut(), 0) };
            }
            Err(saying(wrong.copied().unwrap_or("running it"), &e))
        }
    };
    started
}

/// Cgroups v2: only one the system hands over is used, and only the host's own processes are moved.
mod cgroup {
    use std::{
        fs, io,
        os::{fd::OwnedFd, unix::ffi::OsStrExt},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    /// The host's own cgroup, when it may divide it: systemd marks one it delegates, and a container
    /// that has one of its own sees it as the root. `None` in every other case, also when somebody
    /// else's process is in it.
    pub(super) fn handed_over() -> Option<PathBuf> {
        let text = fs::read_to_string("/proc/self/cgroup").ok()?;
        let path = text.lines().find_map(|l| l.strip_prefix("0::"))?.trim_start_matches('/');
        let at = Path::new("/sys/fs/cgroup").join(path);
        // Set by an earlier life of this process: the host sits in its own part.
        let at = if at.ends_with(HOST) { at.parent()?.to_owned() } else { at };
        if !(path.is_empty() || delegated(&at)) || !may_write(&at.join("cgroup.subtree_control")) || !may_write(&at.join("cgroup.procs")) {
            return None;
        }
        let has = |file: &str| {
            fs::read_to_string(at.join(file)).is_ok_and(|t| ["memory", "pids"].iter().all(|c| t.split_whitespace().any(|w| w == *c)))
        };
        if !has("cgroup.controllers") {
            return None;
        }
        if !has("cgroup.subtree_control") {
            // One with processes can't hand its controllers on, so they move to a part of it.
            let mine = std::process::id();
            let all = fs::read_to_string(at.join("cgroup.procs")).ok()?;
            if all.lines().any(|p| p.parse() != Ok(mine)) {
                return None;
            }
            let host = at.join(HOST);
            match fs::create_dir(&host) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return None,
                _ => {}
            }
            fs::write(host.join("cgroup.procs"), "0").ok()?;
            if fs::write(at.join("cgroup.subtree_control"), "+memory +pids").is_err() {
                let _ = fs::write(at.join("cgroup.procs"), "0"); // as it was
                let _ = fs::remove_dir(&host);
                return None;
            }
        }
        Some(at)
    }

    const HOST: &str = "witty-host";

    fn may_write(p: &Path) -> bool {
        fs::OpenOptions::new().write(true).open(p).is_ok()
    }

    /// Whether systemd says that this cgroup is its owner's to divide.
    fn delegated(at: &Path) -> bool {
        let Ok(p) = std::ffi::CString::new(at.as_os_str().as_bytes()) else { return false };
        [c"user.delegate", c"trusted.delegate"].iter().any(|n| {
            let mut b = [0_u8; 4];
            // SAFETY: both names end in NUL, and b has the size said.
            let r = unsafe { libc::getxattr(p.as_ptr(), n.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
            r == 1 && b[0] == b'1'
        })
    }

    /// A room's cgroup.
    #[derive(Debug)]
    pub(super) struct Group(PathBuf);

    impl Group {
        pub(super) fn new(at: &Path, memory: Option<u64>) -> io::Result<Self> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let at = at.join(format!("witty-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            fs::create_dir(&at)?;
            let g = Self(at);
            g.set("pids.max", &super::TASKS.to_string())?;
            if let Some(m) = memory {
                g.set("memory.max", &m.to_string())?;
                g.set("memory.oom.group", "1")?;
                let _ = g.set("memory.swap.max", "0"); // a system without swap has no such file
            }
            Ok(g)
        }

        fn set(&self, file: &str, to: &str) -> io::Result<()> {
            fs::write(self.0.join(file), to)
        }

        /// The file through which a process joins it.
        pub(super) fn door(&self) -> io::Result<OwnedFd> {
            fs::OpenOptions::new().write(true).open(self.0.join("cgroup.procs")).map(Into::into)
        }

        pub(super) fn members(&self) -> io::Result<Vec<u32>> {
            Ok(fs::read_to_string(self.0.join("cgroup.procs"))?.lines().filter_map(|p| p.parse().ok()).collect())
        }

        pub(super) fn kill(&self) {
            let _ = self.set("cgroup.kill", "1"); // each program is also ended by its number
        }

        pub(super) fn peak(&self) -> Option<u64> {
            fs::read_to_string(self.0.join("memory.peak")).ok()?.trim().parse().ok()
        }

        pub(super) fn over(&self) -> bool {
            let events = fs::read_to_string(self.0.join("memory.events")).unwrap_or_default();
            events.lines().filter_map(|l| l.strip_prefix("oom_kill ")).any(|n| n.trim() != "0")
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            let _ = fs::remove_dir(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Layer;

    /// A system with all of it, or without one part.
    fn system(names: bool, landlock: ABI, seccomp: bool, cgroup: bool) -> Able {
        let names = if names { Ok(()) } else { Err("refused".into()) };
        Able { names, landlock, seccomp, cgroup: cgroup.then(|| "/x".into()) }
    }

    fn missing(a: &Able, s: &Sandbox) -> Vec<Layer> {
        layers_on(a, s).missing()
    }

    /// What each lesser system lacks is said, so that nothing is started there by itself.
    #[test]
    fn what_a_system_lacks_is_said() {
        use Layer::{Files, Network as Net, Processes, Programs, Rights, Sockets};
        let plain = Sandbox::new("a");
        let (port, open, programs) = (plain.clone().port(1), plain.clone().network(Network::Open), plain.clone().programs(true));
        let full = system(true, ABI::V10, true, true);
        assert!([&plain, &port, &programs].iter().all(|s| missing(&full, s).is_empty()));
        assert_eq!(missing(&full, &open), [Net]);

        // Namespaces alone hold files, network and processes, but not what the network's shares.
        let old = system(true, ABI::Unsupported, true, false);
        assert_eq!(missing(&old, &plain), []);
        assert_eq!(missing(&old, &open), [Net, Sockets]);
        assert_eq!(missing(&old, &programs), []);

        // A container of the usual kind, by the age of its system.
        assert_eq!(missing(&system(false, ABI::V10, true, false), &plain), []);
        assert_eq!(missing(&system(false, ABI::V10, true, false), &port), [Net]);
        assert_eq!(missing(&system(false, ABI::V7, true, false), &plain), [Sockets]);
        assert_eq!(missing(&system(false, ABI::V5, true, false), &plain), [Sockets, Processes]);
        assert_eq!(missing(&system(false, ABI::V2, true, false), &plain), [Files, Sockets, Processes]);
        assert_eq!(missing(&system(false, ABI::Unsupported, true, false), &plain), [Files, Sockets, Processes]);

        // Without filters nothing is whole, with namespaces or without.
        assert_eq!(missing(&system(true, ABI::V10, false, true), &plain), [Programs, Rights]);
        assert_eq!(missing(&system(false, ABI::V10, false, true), &plain), [Files, Net, Programs, Processes, Rights]);
        assert_eq!(missing(&system(false, ABI::Unsupported, false, false), &plain).len(), 6);
    }

    /// Of the system's own files it has only those anyone may know, and never a folder that holds
    /// keys: a server that runs as root could read those.
    #[test]
    fn no_folder_with_keys_is_given() {
        for s in [Sandbox::new("a"), Sandbox::new("a").network(Network::Open).gpu(true)] {
            let all = usual(&s);
            for keys in ["/etc/ssl/private", "/etc/pki/tls/private", "/etc/pki/CA/private", "/etc/shadow", "/root", "/home", "/run", "/var"]
            {
                let over = all.keys().find(|p| Path::new(keys).starts_with(p));
                assert_eq!(over, None, "{keys} is in it");
            }
            assert!(all.keys().all(|p| !p.to_string_lossy().contains("modeset")));
        }
    }

    /// A version of Landlock this wasn't written for gives nothing more.
    #[test]
    fn it_is_given_only_rights_with_a_name_here() {
        for abi in [ABI::V1, ABI::V3, ABI::V10] {
            for may in [May::Read, May::Write, May::Connect, May::Device, May::Null] {
                let has = may.landlock(abi);
                assert!(!has.intersects(AccessFs::MakeChar | AccessFs::MakeBlock), "{may:?} makes devices");
                assert_eq!(has.contains(AccessFs::Execute), may == May::Read, "{may:?} runs");
                assert!(may == May::Device || !has.contains(AccessFs::IoctlDev), "{may:?} asks devices");
            }
        }
    }
}
