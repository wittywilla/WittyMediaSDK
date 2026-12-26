// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Windows sandbox: an AppContainer, folder permissions and a Job object.
//!
//! An AppContainer process is checked twice for everything it opens: once as the person it runs as,
//! and once as the AppContainer, which is let in only where its SID (or every AppContainer's) is
//! named. Its token has no capabilities unless [`Network::Open`] gives it the network's, so it has
//! no network, not even this computer's own ports. One that is [`alone`](Sandbox::alone) and doesn't
//! draw is a less privileged AppContainer besides: what Windows gives every AppContainer isn't given to
//! it, and the device behind all sockets refuses it, so it can't even make one. The Job object holds it alone (unless it may
//! start programs, which are then in the same AppContainer and job) and holds its memory.
//!
//! Setting a folder's permissions walks everything in it, so it is done once, by
//! [`Sandbox::prepare`], and not each time a program starts.

#![allow(unsafe_code)]

mod desk;

use crate::{
    Launch, Network, Sandbox,
    uses::{Most, Over, Used, Watch},
};
use std::{
    ffi::{OsStr, c_void},
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_MORE_DATA, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, LocalFree, SetHandleInformation,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{
        ACL, AccessCheck,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, EXPLICIT_ACCESS_W, GetNamedSecurityInfoW,
            GetSecurityInfo, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SDDL_REVISION_1, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW,
            SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
        },
        CONTAINER_INHERIT_ACE, CopySid, CreateWellKnownSid, DACL_SECURITY_INFORMATION, DuplicateToken, FreeSid, GENERIC_MAPPING,
        GetTokenInformation, InitializeSecurityDescriptor,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName},
        OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SECURITY_DESCRIPTOR,
        SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SecurityIdentification, SetKernelObjectSecurity, SetSecurityDescriptorDacl,
        TOKEN_DUPLICATE, TOKEN_QUERY, TokenCapabilities, TokenIsAppContainer, WinCapabilityInternetClientServerSid,
        WinCapabilityInternetClientSid, WinCapabilityPrivateNetworkClientServerSid,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_DATA, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFileInformationByHandle, READ_CONTROL, WRITE_DAC,
    },
    System::{
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
        JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
            JOB_OBJECT_LIMIT_JOB_TIME, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
            JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
            JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList, JobObjectBasicUIRestrictions,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS,
            SERVICE_RUNNING, SERVICE_STATUS,
        },
        Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
            DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
            LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION,
            RegisterWaitForSingleObject, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UnregisterWaitEx,
            UpdateProcThreadAttribute, WT_EXECUTEONLYONCE, WaitForSingleObject,
        },
    },
};

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`: it may not create a process, whatever its job says.
/// A console program can't start under it (STATUS_DLL_INIT_FAILED), as its console host would be
/// one; so programs are started with no console at all (`DETACHED_PROCESS`), and their standard
/// handles are the ones given in [`Stdio`]. One that may start programs gets a console without a
/// window (`CREATE_NO_WINDOW`), which those share: each would otherwise ask for one with a window,
/// and where nobody is signed in, as for a service, none can be made and the program never starts.
const CHILD_PROCESS_RESTRICTED: u32 = 0x1;

/// `PROCESS_CREATION_MITIGATION_POLICY_PROHIBIT_DYNAMIC_CODE_ALWAYS_ON`: it runs only code that comes from a file.
const NO_MADE_CODE: u64 = 1 << 36;

/// `PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT`: what is there for every AppContainer isn't there for this
/// one, only what names it or `ALL RESTRICTED APPLICATION PACKAGES`. Such a one is a less privileged AppContainer.
const FEWER_RIGHTS: u32 = 0x1;

/// What such a one may do besides, unless [`Sandbox::reads_settings`] says no: read what the system's settings say to
/// every program. Without it Windows loads no library that has a manifest, and nearly every one made with Microsoft's
/// tools has one.
const READS_SETTINGS: &str = "registryRead";

/// What it may do with a folder it may read: read and run.
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// And one it may write: read, run, write and remove.
const WRITE: u32 = READ | FILE_GENERIC_WRITE | DELETE;

/// The handles a sandboxed program starts with. `None` is none at all.
#[derive(Debug, Default)]
pub struct Stdio {
    /// Its standard input.
    pub stdin: Option<OwnedHandle>,
    /// Its standard output.
    pub stdout: Option<OwnedHandle>,
    /// Its standard error.
    pub stderr: Option<OwnedHandle>,
}

impl Sandbox {
    /// Makes the sandbox ready: its AppContainer, and the permissions on its folders. Slow for a
    /// big folder, so run it when a module is installed or its folders change, not at every start.
    ///
    /// What it says of a folder replaces what was said before, so one it could write and may now only
    /// read is no longer written. A folder it isn't told of keeps what it had: [`withdraw`] takes that
    /// back. A folder in another also has what the outer one gives.
    pub fn prepare(&self) -> io::Result<()> {
        if let Some(d) = self.devices.first() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, format!("{}: Windows can't give a sandbox one device", d.display())));
        }
        // Whoever opened them keeps them from being moved, so each stays what it is from here on.
        for (p, open) in &self.exact {
            let there = std::fs::OpenOptions::new()
                .access_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(p)
                .map_err(|e| saying(&p.display().to_string(), &e))?;
            if which(&there)? != which(open)? {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} isn't the file it was", p.display())));
            }
        }
        let sid = Sid::profile(&self.name)?;
        let exact = |p: &Path| self.exact.iter().any(|(e, _)| e == p);
        for (all, mask) in [(&self.read, READ), (&self.write, WRITE)] {
            for p in all {
                if exact(p) { grant_tree(p, &sid, mask, SET_ACCESS)? } else { grant(p, &sid, mask, SET_ACCESS)? }
            }
        }
        Ok(())
    }

    /// Starts a program alone in the sandbox: a [`room`](Self::room) for one, and the program in it.
    /// It is ended when the [`Sandboxed`] is dropped.
    pub fn spawn(&self, launch: &Launch, stdio: Stdio) -> io::Result<Sandboxed> {
        self.room(1)?.spawn(launch, stdio)
    }

    /// A place where up to `most` programs the host starts run together: they share the memory
    /// limit, can reach each other's ports, and end together. None of them can start another,
    /// unless the sandbox may start [`programs`](Self::programs): then there is no such number.
    pub fn room(&self, most: u32) -> io::Result<Room> {
        let refused = self.refused();
        if !refused.is_empty() {
            let why: Vec<_> = refused.iter().map(|l| l.missing()).collect();
            let e = format!("{} isn't started, as this system can't hold it to its sandbox: {}", self.name, why.join("; "));
            return Err(io::Error::new(io::ErrorKind::Unsupported, e));
        }
        let sandbox = self.settled();
        let desk = desk::Desk::needed(Sid::derive(&self.name)?, sandbox.has_fewer_rights())?.map(Arc::new);
        let job = Arc::new(sandbox.job(most)?);
        let over = Arc::new(OnceLock::new());
        let watching = match Most::of(&sandbox) {
            Some(m) => Some(watch(&job, &over, m)?),
            None => None,
        };
        Ok(Room { job, sandbox, desk, over, watching })
    }

    /// The addresses of a pipe called `name` that a program in this sandbox makes for the host to
    /// open. An AppContainer can make pipes only in a place of its own, which it calls `LOCAL`.
    pub fn pipe(&self, name: &str) -> io::Result<Pipe> {
        let mut session = 0;
        // SAFETY: session receives this process's session; a program it starts has the same.
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } == 0 {
            return Err(last("finding this session"));
        }
        let sid = Sid::derive(&self.name)?.string()?;
        Ok(Pipe {
            inside: format!(r"\\.\pipe\LOCAL\{name}"),
            outside: format!(r"\\.\pipe\Sessions\{session}\AppContainerNamedObjects\{sid}\{name}"),
        })
    }

    /// A security descriptor for a named pipe that this sandbox, and only it, may open to read and
    /// write: the way out it is handed, such as the egress proxy's pipe. Give
    /// [`PipeSecurity::as_ptr`] to the pipe's creation, such as Tokio's
    /// `ServerOptions::create_with_security_attributes_raw`.
    pub fn pipe_security(&self) -> io::Result<PipeSecurity> {
        let sid = Sid::derive(&self.name)?.string()?;
        // Protected (no inherited entries). The system and the pipe's owner have all of it; the
        // AppContainer may read and write. An AppContainer runs at low integrity, and a pipe is
        // labelled medium unless it says otherwise, which would stop it writing; so it says low.
        PipeSecurity::of(&format!("D:P(A;;GA;;;SY)(A;;GA;;;OW)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)"))
    }

    fn job(&self, most: u32) -> io::Result<OwnedHandle> {
        // SAFETY: no name and default security: a new, unnamed job.
        let h = unsafe { CreateJobObjectW(null(), null()) };
        if h.is_null() {
            return Err(last("making its job"));
        }
        // SAFETY: h is a new job handle, ours.
        let job = unsafe { OwnedHandle::from_raw_handle(h) };
        // SAFETY: all-zero is a valid limit information with nothing set.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        let b = &mut info.BasicLimitInformation;
        b.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        if !self.programs {
            b.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            b.ActiveProcessLimit = most;
        }
        if let Some(t) = self.processor_time {
            // In tenths of a microsecond. The job ends once its programs have had that much together.
            b.LimitFlags |= JOB_OBJECT_LIMIT_JOB_TIME;
            b.PerJobUserTimeLimit = i64::try_from(t.as_nanos() / 100).unwrap_or(i64::MAX);
        }
        if let Some(m) = self.memory {
            b.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
            info.JobMemoryLimit = usize::try_from(m).unwrap_or(usize::MAX);
        }
        set_job(&job, JobObjectExtendedLimitInformation, &info)?;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_EXITWINDOWS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
        };
        set_job(&job, JobObjectBasicUIRestrictions, &ui)?;
        Ok(job)
    }
}

/// The addresses of a pipe a sandboxed program makes. See [`Sandbox::pipe`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pipe {
    /// Where the program makes it.
    pub inside: String,
    /// Where the host finds it.
    pub outside: String,
}

/// Where the programs of one sandbox run together. See [`Sandbox::room`]. When the last of the room
/// and its programs' [`Sandboxed`] is dropped, everything in it ends.
#[derive(Debug, Clone)]
pub struct Room {
    job: Arc<OwnedHandle>,
    sandbox: Sandbox,
    /// Its desktop, where it has one of its own.
    desk: Option<Arc<desk::Desk>>,
    /// What it was ended for by the one who watches it.
    over: Arc<OnceLock<Over>>,
    /// The thread that watches it, which goes with the job.
    watching: Option<Arc<Watching>>,
}

/// Kept by a room and its programs: with the last of them the watch is over.
#[derive(Debug)]
struct Watching(#[expect(dead_code, reason = "it only has to go with this")] std::sync::mpsc::Sender<()>);

/// How often a job is looked at. To count its threads the system lists every process there is, so
/// this is less often than elsewhere.
const LOOK: Duration = Duration::from_millis(400);

/// Watches what a job uses, from a thread of its own that holds nothing of it between two looks, and
/// ends it when that is too much.
fn watch(job: &Arc<OwnedHandle>, over: &Arc<OnceLock<Over>>, most: Most) -> io::Result<Arc<Watching>> {
    let (keep, gone) = std::sync::mpsc::channel::<()>();
    let (job, over): (Weak<OwnedHandle>, _) = (Arc::downgrade(job), over.clone());
    let look = move || {
        let (mut watch, mut unseen) = (Watch::new(most, Instant::now()), 0);
        // The other end is never sent to: it only goes, and that ends the wait at once.
        while gone.recv_timeout(LOOK) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            let Some(job) = job.upgrade() else { return };
            let end = match used(&job) {
                Ok(u) => {
                    unseen = 0;
                    let found = watch.look(Instant::now(), &[(0, u)]);
                    if let Some(o) = found {
                        let _ = over.set(o);
                    }
                    found.is_some()
                }
                // One that can't be measured can't be held to anything either.
                Err(_) => {
                    unseen += 1;
                    unseen > 8
                }
            };
            if end {
                // SAFETY: the job handle is open while it is held here.
                unsafe { TerminateJobObject(job.as_raw_handle(), 1) };
                return;
            }
        }
    };
    std::thread::Builder::new().name("witty-sandbox".into()).stack_size(256 << 10).spawn(look)?;
    Ok(Arc::new(Watching(keep)))
}

/// What all the processes of a job use together, also those that have ended.
fn used(job: &OwnedHandle) -> io::Result<Used> {
    // SAFETY: all-zero is valid for the query to fill in.
    let mut a: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the job handle is open; a is the size given.
    let ok = unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectBasicAccountingInformation,
            (&raw mut a).cast(),
            size_of_val(&a) as u32,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last("reading what its job used"));
    }
    let tenths = u64::try_from(a.TotalUserTime).unwrap_or(0) + u64::try_from(a.TotalKernelTime).unwrap_or(0);
    let mut used = Used { processor: Duration::from_nanos(tenths.saturating_mul(100)), threads: 0 };
    let members = members(job)?;
    if members.is_empty() {
        return Ok(used);
    }
    // SAFETY: it takes no pointers.
    let h = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if h == INVALID_HANDLE_VALUE {
        return Err(last("listing the processes"));
    }
    // SAFETY: h is a new handle, ours.
    let list = unsafe { OwnedHandle::from_raw_handle(h) };
    // SAFETY: all-zero is valid but for its size, which is set next.
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = size_of_val(&e) as u32;
    // SAFETY: the list is open, and e says its own size.
    let mut more = unsafe { Process32FirstW(list.as_raw_handle(), &mut e) } != 0;
    if !more {
        return Err(last("reading the list of processes"));
    }
    while more {
        if members.contains(&e.th32ProcessID) {
            used.threads += e.cntThreads;
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(list.as_raw_handle(), &mut e) } != 0;
    }
    Ok(used)
}

/// Holds back every other start of a sandboxed program until it is dropped. While one starts, its
/// standard handles can be inherited, and a program started the usual way at that moment would get
/// them too. So a host that starts programs itself (`std::process::Command`) holds this while it does.
pub fn starting() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    /// Starts a program in the sandbox, which [`Sandbox::prepare`] made ready. The program must be in
    /// a folder or be a file it may read. It waits for [`starting`], so don't hold that here.
    pub fn spawn(&self, launch: &Launch, stdio: Stdio) -> io::Result<Sandboxed> {
        let sid = Sid::derive(&self.sandbox.name)?;
        let program: Vec<u16> = wide(launch.program.as_os_str());
        let mut line = Vec::new();
        quote(launch.program.as_os_str(), &mut line)?;
        for a in &launch.args {
            line.push(u16::from(b' '));
            quote(a, &mut line)?;
        }
        line.push(0);
        // Windows won't start an AppContainer without LOCALAPPDATA (error 203), and points it at the
        // AppContainer's own folder; so it is passed on if the launch has none.
        let mut vars = launch.env.clone();
        if !vars.iter().any(|(k, _)| k.eq_ignore_ascii_case("LOCALAPPDATA"))
            && let Some(v) = std::env::var_os("LOCALAPPDATA")
        {
            vars.push(("LOCALAPPDATA".into(), v));
        }
        let env = environment(&vars)?;
        let dir = launch.dir.as_ref().map(|d| wide(d.as_os_str()));

        let _alone = starting();
        let stdio = stdio; // closed before the next start may begin, also when this one fails
        let given = [&stdio.stdin, &stdio.stdout, &stdio.stderr];
        let mut inherit: Vec<HANDLE> = given.iter().filter_map(|h| h.as_ref()).map(|h| h.as_raw_handle()).collect();
        inherit.sort();
        inherit.dedup();
        for &h in &inherit {
            // SAFETY: h is a live handle the caller owns, in `stdio`, which outlives this call.
            if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
                return Err(last("letting it inherit its standard handles"));
            }
        }

        let less = self.sandbox.has_fewer_rights();
        let mut known = capabilities(self.sandbox.network)?;
        if less && self.sandbox.reads_settings {
            known.push(named_capability(READS_SETTINGS)?);
        }
        let mut held: Vec<SID_AND_ATTRIBUTES> =
            known.iter_mut().map(|s| SID_AND_ATTRIBUTES { Sid: s.as_mut_ptr().cast(), Attributes: SE_GROUP_ENABLED }).collect();
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid.0,
            Capabilities: if held.is_empty() { null_mut() } else { held.as_mut_ptr() },
            CapabilityCount: held.len() as u32,
            Reserved: 0,
        };
        let jobs = [self.job.as_raw_handle()];
        let policy = CHILD_PROCESS_RESTRICTED;
        let mitigation = NO_MADE_CODE;
        let fewer = FEWER_RIGHTS;
        let mut attrs = Attributes::new(6)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        if !self.sandbox.programs {
            attrs.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &policy)?;
        }
        if less {
            attrs.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &fewer)?;
        }
        if !self.sandbox.makes_code {
            attrs.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &mitigation)?;
        }
        if !inherit.is_empty() {
            attrs.set_slice(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherit)?;
        }

        // SAFETY: an all-zero STARTUPINFOEXW is valid: no flags, no handles, no attribute list.
        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        let mut desk = self.desk.as_ref().map(|d| d.name.clone()); // CreateProcessW asks for one it may write
        si.StartupInfo.lpDesktop = desk.as_mut().map_or(null_mut(), |d| d.as_mut_ptr());
        let raw = |h: &Option<OwnedHandle>| h.as_ref().map_or(null_mut(), |h| h.as_raw_handle());
        si.StartupInfo.hStdInput = raw(&stdio.stdin);
        si.StartupInfo.hStdOutput = raw(&stdio.stdout);
        si.StartupInfo.hStdError = raw(&stdio.stderr);
        si.lpAttributeList = attrs.list;
        // SAFETY: an all-zero PROCESS_INFORMATION is what CreateProcessW fills in.
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let console = if self.sandbox.programs { CREATE_NO_WINDOW } else { DETACHED_PROCESS };
        // SAFETY: every pointer is to a NUL-terminated wide string, the environment block, the
        // attribute list or a struct above, each of which lives until the call returns; `line` is
        // mutable as CreateProcessW asks. The attributes point at caps (and the SIDs in held and
        // known), jobs, policy and inherit, which also outlive it.
        let ok = unsafe {
            CreateProcessW(
                program.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                i32::from(!inherit.is_empty()),
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | console,
                env.as_ptr().cast(),
                dir.as_ref().map_or(null(), |d| d.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(last("starting the program"));
        }
        // SAFETY: CreateProcessW succeeded, so both handles are new and ours.
        let (process, thread) = unsafe { (OwnedHandle::from_raw_handle(pi.hProcess), OwnedHandle::from_raw_handle(pi.hThread)) };
        drop(stdio); // the program has its own copies
        // The system is asked what the program really has before it does anything.
        let whole = walls(&process, less, known.len()).and_then(|open| {
            if !open.is_empty() {
                return Err(io::Error::other(format!("the program was ended, as its sandbox isn't whole: {}", open.join(", "))));
            }
            // SAFETY: the thread's handle is ours and open.
            if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX { Err(last("letting it begin")) } else { Ok(()) }
        });
        if let Err(e) = whole {
            // SAFETY: the process handle is ours and open.
            unsafe { TerminateProcess(process.as_raw_handle(), 1) };
            return Err(e);
        }
        Ok(Sandboxed {
            told: None,
            process,
            job: self.job.clone(),
            _desk: self.desk.clone(),
            _watching: self.watching.clone(),
            pid: pi.dwProcessId,
        })
    }

    /// Whether it ran out of the memory it may have, as far as that can be seen: the system refuses what goes
    /// over and ends nothing, so this says that it came close.
    pub fn over_memory(&self) -> bool {
        let Some(most) = self.sandbox.memory else { return false };
        peak(&self.job).is_ok_and(|p| p >= most - most / 16)
    }

    /// Which limit it was ended for, as far as that can be seen.
    pub fn over(&self) -> Option<Over> {
        self.over.get().copied().or_else(|| self.over_memory().then_some(Over::Memory)).or_else(|| {
            let most = self.sandbox.processor_time?;
            used(&self.job).is_ok_and(|u| u.processor >= most).then_some(Over::Processor)
        })
    }

    /// Ends everything in it now.
    pub fn kill(&self) -> io::Result<()> {
        // SAFETY: the job handle is ours and open.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(last("ending its job"));
        }
        Ok(())
    }

    /// The processes in it now: those the host started, and what they started.
    pub fn members(&self) -> io::Result<Vec<u32>> {
        members(&self.job)
    }
}

/// The processes in a job now.
fn members(job: &OwnedHandle) -> io::Result<Vec<u32>> {
    let mut most = 32;
    loop {
        // The list's two counts take one usize-aligned place, then one usize for each process.
        let mut buf = vec![0_usize; most + size_of::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() / size_of::<usize>()];
        // SAFETY: the job handle is ours; buf is aligned for the list and has the size given.
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr().cast(),
                size_of_val(buf.as_slice()) as u32,
                null_mut(),
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error(); // before anything else can change it
            if e.raw_os_error() != Some(ERROR_MORE_DATA as i32) || most > 1 << 16 {
                return Err(saying("listing its job", &e));
            }
            most *= 4;
            continue;
        }
        let list: *const JOBOBJECT_BASIC_PROCESS_ID_LIST = buf.as_ptr().cast();
        // SAFETY: the call filled in the list, whose counts say how many numbers follow, all in buf.
        let ids = unsafe {
            std::slice::from_raw_parts((&raw const (*list).ProcessIdList).cast::<usize>(), (*list).NumberOfProcessIdsInList as usize)
        };
        return Ok(ids.iter().filter_map(|p| u32::try_from(*p).ok()).collect());
    }
}

/// `SE_GROUP_ENABLED`: the capability is on.
const SE_GROUP_ENABLED: u32 = 0x4;

/// Room for any SID, aligned as one must be.
type AnySid = [u32; SECURITY_MAX_SID_SIZE as usize / 4];

#[link(name = "api-ms-win-security-base-l1-2-2", kind = "raw-dylib")]
unsafe extern "system" {
    /// Windows' own library for it is loaded by this name alone.
    fn DeriveCapabilitySidsFromName(
        name: *const u16,
        groups: *mut *mut PSID,
        group_count: *mut u32,
        sids: *mut *mut PSID,
        count: *mut u32,
    ) -> i32;
}

/// The capabilities of a network, as SIDs.
fn capabilities(network: Network) -> io::Result<Vec<AnySid>> {
    let all: &[i32] = match network {
        Network::None => &[],
        Network::Open => {
            &[WinCapabilityInternetClientSid, WinCapabilityInternetClientServerSid, WinCapabilityPrivateNetworkClientServerSid]
        }
    };
    all.iter()
        .map(|kind| {
            let mut sid: AnySid = [0; SECURITY_MAX_SID_SIZE as usize / 4];
            let mut size = size_of_val(&sid) as u32;
            // SAFETY: sid is aligned, and has the size given.
            if unsafe { CreateWellKnownSid(*kind, null_mut(), sid.as_mut_ptr().cast(), &mut size) } == 0 {
                return Err(last("naming a capability"));
            }
            Ok(sid)
        })
        .collect()
}

/// A capability that Windows knows only by its name, as a SID.
fn named_capability(name: &str) -> io::Result<AnySid> {
    let n = wide(OsStr::new(name));
    let (mut groups, mut group_count, mut sids, mut count) = (null_mut(), 0, null_mut(), 0);
    // SAFETY: n is NUL-terminated; each list is LocalAlloc'd, as is each SID in it, and freed below.
    if unsafe { DeriveCapabilitySidsFromName(n.as_ptr(), &mut groups, &mut group_count, &mut sids, &mut count) } == 0 {
        return Err(last("naming a capability"));
    }
    let mut sid: AnySid = [0; SECURITY_MAX_SID_SIZE as usize / 4];
    // SAFETY: the lists hold as many SIDs as they say. sid is aligned, and has the size given.
    unsafe {
        let copied = count > 0 && CopySid(size_of_val(&sid) as u32, sid.as_mut_ptr().cast(), *sids) != 0;
        let e = last("naming a capability");
        for (list, n) in [(groups, group_count), (sids, count)] {
            for i in 0..n as usize {
                LocalFree(*list.add(i));
            }
            LocalFree(list.cast());
        }
        if copied { Ok(sid) } else { Err(e) }
    }
}

/// What a program that was just started lacks of its sandbox, as the system says of the program itself: so this
/// doesn't rest on what the start was meant to give it.
fn walls(process: &OwnedHandle, less: bool, capabilities: usize) -> io::Result<Vec<&'static str>> {
    let mut h = null_mut();
    // SAFETY: the process handle is ours and open; h receives a handle.
    if unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut h) } == 0 {
        return Err(last("asking what it may do"));
    }
    // SAFETY: h is a new handle, ours.
    let token = unsafe { OwnedHandle::from_raw_handle(h) };
    // Room for a list of capabilities with their SIDs, aligned as one must be.
    let ask = |what: i32| -> io::Result<Vec<u64>> {
        let (mut buf, mut n) = (vec![0_u64; 1 << 10], 0);
        // SAFETY: buf has the size said and is aligned for each kind asked for.
        let ok = unsafe { GetTokenInformation(token.as_raw_handle(), what, buf.as_mut_ptr().cast(), size_of_val(&buf[..]) as u32, &mut n) };
        if ok == 0 { Err(last("asking what it may do")) } else { Ok(buf) }
    };
    let number = |what: i32| ask(what).map(|b| b[0] as u32);
    let mut open = Vec::new();
    if number(TokenIsAppContainer)? == 0 {
        open.push("it is in no AppContainer");
    }
    if less && has_what_all_have(&token)? {
        open.push("it has what every AppContainer has");
    }
    if number(TokenCapabilities)? as usize != capabilities {
        open.push("it has other capabilities than it was given");
    }
    Ok(open)
}

/// Whether a program with this token may open what is there for everybody and for every AppContainer. The system
/// itself is asked, of a thing that is no more than its permissions.
fn has_what_all_have(token: &OwnedHandle) -> io::Result<bool> {
    let w = wide(OsStr::new("O:SYG:SYD:(A;;FA;;;WD)(A;;FA;;;AC)"));
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    let mut h = null_mut();
    // SAFETY: the token's handle is ours and open; h receives a handle.
    if unsafe { DuplicateToken(token.as_raw_handle(), SecurityIdentification, &mut h) } == 0 {
        return Err(last("asking what it may open"));
    }
    // SAFETY: h is a new handle, ours.
    let asks = unsafe { OwnedHandle::from_raw_handle(h) };
    // SAFETY: w is a NUL-terminated wide string; sd receives a LocalAlloc'd descriptor, freed below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
        return Err(last("asking what it may open"));
    }
    let means = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: WRITE,
    };
    let (mut used, mut size, mut given, mut may) = ([0_u64; 64], 512, 0, 0);
    // SAFETY: used has the size said; the rest are values above. The descriptor is freed once, after its last use.
    let e = unsafe {
        let ok = AccessCheck(sd, asks.as_raw_handle(), FILE_READ_DATA, &means, used.as_mut_ptr().cast(), &mut size, &mut given, &mut may);
        let e = if ok == 0 { Some(last("asking what it may open")) } else { None };
        LocalFree(sd);
        e
    };
    e.map_or(Ok(may != 0), Err)
}

/// Whether the service runs that keeps an AppContainer without the capability from the network: Windows Defender
/// Firewall, which other firewalls leave running. Where somebody turned it off, nothing says that it still holds.
pub(crate) fn network_is_kept() -> bool {
    let name = wide(OsStr::new("mpssvc"));
    // SAFETY: the name is NUL-terminated, the rest may be null; each handle is closed once, after its last use.
    unsafe {
        let all = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if all.is_null() {
            return false;
        }
        let one = OpenServiceW(all, name.as_ptr(), SERVICE_QUERY_STATUS);
        let mut runs = false;
        if !one.is_null() {
            let mut s: SERVICE_STATUS = std::mem::zeroed();
            runs = QueryServiceStatus(one, &mut s) != 0 && s.dwCurrentState == SERVICE_RUNNING;
            CloseServiceHandle(one);
        }
        CloseServiceHandle(all);
        runs
    }
}

/// Undoes [`Sandbox::prepare`]: takes the AppContainer's permissions off these folders, and
/// removes the AppContainer. For a module that is uninstalled. A folder that is gone is passed over,
/// and one that can't be changed doesn't keep the rest from being done: the first such error is given
/// at the end.
pub fn remove(name: &str, paths: &[&Path]) -> io::Result<()> {
    let mut done = Ok(());
    for p in paths {
        done = done.and(withdraw(name, p));
    }
    done.and(remove_container(name))
}

/// Takes back what a sandbox may do with one folder or file, and leaves it the rest. One that is gone
/// is fine. A program that runs keeps the files it has open, so end it first. What a folder around
/// this one gives it stays.
pub fn withdraw(name: &str, path: &Path) -> io::Result<()> {
    match grant(path, &Sid::derive(name)?, 0, REVOKE_ACCESS) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// The same, of what was given [exactly](Sandbox::read_exactly).
pub fn withdraw_exactly(name: &str, path: &Path) -> io::Result<()> {
    match grant_tree(path, &Sid::derive(name)?, 0, REVOKE_ACCESS) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

fn remove_container(name: &str) -> io::Result<()> {
    let n = wide(OsStr::new(&container_name(name)));
    // SAFETY: n is a NUL-terminated wide string.
    let hr = unsafe { DeleteAppContainerProfile(n.as_ptr()) };
    if hr < 0 { Err(code("removing its AppContainer", hr)) } else { Ok(()) }
}

/// A program running in a sandbox. When it is dropped, with the [`Room`] the program is in, the
/// program ends.
#[derive(Debug)]
pub struct Sandboxed {
    // Before the process, as it waits on that handle.
    told: Option<Told>,
    process: OwnedHandle,
    job: Arc<OwnedHandle>,
    _desk: Option<Arc<desk::Desk>>,
    _watching: Option<Arc<Watching>>,
    pid: u32,
}

type Hears = Mutex<Option<Box<dyn FnOnce() + Send>>>;

/// A wait for a process to end. Dropped, it is over: nothing is called any more.
struct Told {
    wait: HANDLE,
    hears: *mut Hears,
}

// SAFETY: a wait handle may be used from any thread, and what hears is behind a Mutex and is Send.
unsafe impl Send for Told {}
// SAFETY: nothing is done with it through a shared reference.
unsafe impl Sync for Told {}

impl std::fmt::Debug for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Told").finish_non_exhaustive()
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        // SAFETY: the wait is ours. INVALID_HANDLE_VALUE makes this return only when no call of
        // `over` is running or to come, so what it uses can be freed after it, once.
        unsafe {
            UnregisterWaitEx(self.wait, INVALID_HANDLE_VALUE);
            drop(Box::from_raw(self.hears));
        }
    }
}

/// What Windows calls, from a thread of its own, when the process has ended.
unsafe extern "system" fn over(hears: *mut c_void, _: u8) {
    // SAFETY: this is the Hears given with the wait, which Told keeps until no call can come.
    let hears = unsafe { &*hears.cast::<Hears>() };
    if let Some(f) = hears.lock().unwrap_or_else(PoisonError::into_inner).take() {
        f();
    }
}

impl Sandboxed {
    /// Its process id.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Waits for it to end, for at most `within` (`None`: as long as it takes). Its exit code, or
    /// `None` if it's still running. Blocks, so call it from a blocking task.
    pub fn wait(&self, within: Option<Duration>) -> io::Result<Option<u32>> {
        let ms = within.map_or(INFINITE, |d| u32::try_from(d.as_millis()).unwrap_or(INFINITE - 1));
        // SAFETY: the process handle is ours and open.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), ms) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: as above; code receives the exit code.
                if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
                    return Err(last("reading its exit code"));
                }
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(last("waiting for it")),
        }
    }

    /// Calls `f` once, when it has ended, from a thread of the system's: no thread waits for it. `f`
    /// must be quick, and must not drop this.
    pub fn when_ended(&mut self, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
        self.told = None;
        let hears: *mut Hears = Box::into_raw(Box::new(Mutex::new(Some(Box::new(f)))));
        let mut wait = null_mut();
        // SAFETY: the process handle outlives the wait, which Told ends first; hears lives until then.
        let ok = unsafe {
            RegisterWaitForSingleObject(&mut wait, self.process.as_raw_handle(), Some(over), hears.cast(), INFINITE, WT_EXECUTEONLYONCE)
        };
        if ok == 0 {
            let e = last("waiting for it");
            // SAFETY: nothing was registered, so this is the only pointer to it.
            drop(unsafe { Box::from_raw(hears) });
            return Err(e);
        }
        self.told = Some(Told { wait, hears });
        Ok(())
    }

    /// Ends it now, with everything in its room.
    pub fn kill(&self) -> io::Result<()> {
        // SAFETY: the job handle is ours and open.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(last("ending its job"));
        }
        Ok(())
    }

    /// The most memory its room has committed at once, in bytes.
    pub fn peak_memory(&self) -> io::Result<u64> {
        peak(&self.job)
    }
}

/// The most memory a job has held, in bytes.
fn peak(job: &OwnedHandle) -> io::Result<u64> {
    // SAFETY: all-zero is valid for the query to fill in.
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: the job handle is ours; info is the size given.
    let ok = unsafe {
        QueryInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw mut info).cast(),
            size_of_val(&info) as u32,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(last("reading its job's memory"));
    }
    Ok(info.PeakJobMemoryUsed as u64)
}

/// Which file system and which file an open one is. A link is none.
fn which(f: &std::fs::File) -> io::Result<(u32, u32, u32)> {
    // SAFETY: all-zero is valid for the call to fill in, and the handle is open.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
        return Err(last("looking at a file"));
    }
    if i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "a link can't be given"));
    }
    Ok((i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow))
}

/// Security attributes for a pipe only one sandbox may open. See [`Sandbox::pipe_security`].
pub struct PipeSecurity {
    attrs: Box<SECURITY_ATTRIBUTES>,
}

// SAFETY: the descriptor is plain memory that nothing else holds or changes.
unsafe impl Send for PipeSecurity {}
// SAFETY: as above; it is only read.
unsafe impl Sync for PipeSecurity {}

impl PipeSecurity {
    /// Only this account and the system may open the pipe. A pipe that says nothing can be read by every account of
    /// the computer.
    pub fn own_account() -> io::Result<Self> {
        Self::of("D:P(A;;GA;;;SY)(A;;GA;;;OW)")
    }

    fn of(sddl: &str) -> io::Result<Self> {
        let w = wide(OsStr::new(sddl));
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: w is a NUL-terminated wide string; sd receives a LocalAlloc'd descriptor.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
            return Err(last("making the pipe's security"));
        }
        let attrs =
            Box::new(SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 });
        Ok(Self { attrs })
    }

    /// A pointer to the `SECURITY_ATTRIBUTES`, valid as long as this lives.
    pub fn as_ptr(&self) -> *mut c_void {
        (&raw const *self.attrs).cast_mut().cast()
    }

    /// Makes one instance of a pipe with it.
    pub fn create(
        &self,
        options: &tokio::net::windows::named_pipe::ServerOptions,
        address: &str,
    ) -> io::Result<tokio::net::windows::named_pipe::NamedPipeServer> {
        // SAFETY: the pointer is to valid SECURITY_ATTRIBUTES, which live past this call.
        unsafe { options.create_with_security_attributes_raw(address, self.as_ptr()) }
    }
}

impl Drop for PipeSecurity {
    fn drop(&mut self) {
        // SAFETY: the descriptor came from ConvertStringSecurityDescriptorToSecurityDescriptorW,
        // which LocalAllocs it, and is freed once.
        unsafe { LocalFree(self.attrs.lpSecurityDescriptor) };
    }
}

/// An AppContainer's SID.
#[derive(Debug)]
struct Sid(PSID);

// SAFETY: a SID is plain memory of its own that nobody changes, and any thread may free it.
unsafe impl Send for Sid {}
// SAFETY: as above.
unsafe impl Sync for Sid {}

impl Sid {
    /// Makes the AppContainer if there is none, and gives its SID.
    fn profile(name: &str) -> io::Result<Self> {
        let n = wide(OsStr::new(&container_name(name)));
        let shown = wide(OsStr::new(&format!("WittyMediaServer: {name}")));
        let mut sid: PSID = null_mut();
        // SAFETY: the strings are NUL-terminated; no capabilities; sid receives a SID to FreeSid.
        let hr = unsafe { CreateAppContainerProfile(n.as_ptr(), shown.as_ptr(), shown.as_ptr(), null(), 0, &mut sid) };
        if hr == hresult(ERROR_ALREADY_EXISTS) {
            return Self::derive(name);
        }
        if hr < 0 {
            return Err(code("making its AppContainer", hr));
        }
        Ok(Self(sid))
    }

    /// The SID an AppContainer of this name has, whether or not it has been made.
    fn derive(name: &str) -> io::Result<Self> {
        let n = wide(OsStr::new(&container_name(name)));
        let mut sid: PSID = null_mut();
        // SAFETY: n is NUL-terminated; sid receives a SID to FreeSid.
        let hr = unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut sid) };
        if hr < 0 {
            return Err(code("finding its AppContainer", hr));
        }
        Ok(Self(sid))
    }

    fn string(&self) -> io::Result<String> {
        let mut s: *mut u16 = null_mut();
        // SAFETY: self.0 is a valid SID; s receives a LocalAlloc'd string.
        if unsafe { ConvertSidToStringSidW(self.0, &mut s) } == 0 {
            return Err(last("writing its SID"));
        }
        // SAFETY: s is NUL-terminated, from the call above.
        let len = (0..).take_while(|&i| unsafe { *s.add(i) } != 0).count();
        // SAFETY: s has len characters before its NUL.
        let out = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(s, len) });
        // SAFETY: s was LocalAlloc'd by ConvertSidToStringSidW, and is freed once.
        unsafe { LocalFree(s.cast()) };
        Ok(out)
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: both calls that make a Sid give one to free with FreeSid.
        unsafe { FreeSid(self.0) };
    }
}

/// The AppContainer's own name for a sandbox: up to 64 letters, digits, dots and dashes. A name
/// that had to change gets a hash of the original, so two names never become one.
fn container_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '-' }).collect();
    let mut out = format!("Witty.{clean}");
    if clean != name || out.len() > 64 {
        let h = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        out.truncate(64 - 17);
        out = format!("{out}.{h:016x}");
    }
    out
}

/// The entry of an AppContainer in a list of who may do what.
fn entry(sid: &Sid, mask: u32, mode: i32, folder: bool) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: mode,
        grfInheritance: if folder { CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE } else { 0 },
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
            ptstrName: sid.0.cast(),
        },
    }
}

/// One change of permissions at a time. Each reads the list, changes it and writes it back, so of two at once on
/// one file, such as the program every module's bridge is, one would be lost: what was given, or taken back.
fn permissions() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// As [`grant`], for a file or a folder with all in it that somebody else may write: each is opened
/// first, can't be moved while its permissions change, and is passed over when it is a link or has
/// another name elsewhere. What is made in it later has the folder's entry by itself.
fn grant_tree(path: &Path, sid: &Sid, mask: u32, mode: i32) -> io::Result<()> {
    let f = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|e| saying(&format!("the permissions of {}", path.display()), &e))?;
    // SAFETY: all-zero is valid for the call to fill in, and the handle is open.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } == 0 {
        return Err(last("looking at a file"));
    }
    let folder = i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    if i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !folder && i.nNumberOfLinks > 1 {
        return Ok(());
    }
    let turn = permissions();
    let mut old: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the handle is open for this; old points into sd, which is LocalAlloc'd and freed below.
    let e = unsafe {
        GetSecurityInfo(f.as_raw_handle(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut old, null_mut(), &mut sd)
    };
    if e != 0 {
        return Err(code(&format!("reading the permissions of {}", path.display()), e as i32));
    }
    let entry = entry(sid, mask, mode, folder);
    let mut new: *mut ACL = null_mut();
    // SAFETY: one entry; old is the file's list (or null); new receives a LocalAlloc'd list.
    let e = unsafe { SetEntriesInAclW(1, &entry, old, &mut new) };
    let result = if e != 0 {
        Err(code(&format!("changing the permissions of {}", path.display()), e as i32))
    } else {
        // SAFETY: all-zero is valid for the call that makes it a descriptor; new lives until it is freed below,
        // after the last use of the descriptor that points to it.
        let ok = unsafe {
            let mut d: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let d: PSECURITY_DESCRIPTOR = (&raw mut d).cast();
            InitializeSecurityDescriptor(d, 1) != 0
                && SetSecurityDescriptorDacl(d, 1, new, 0) != 0
                && SetKernelObjectSecurity(f.as_raw_handle(), DACL_SECURITY_INFORMATION, d) != 0
        };
        let r = if ok { Ok(()) } else { Err(last(&format!("setting the permissions of {}", path.display()))) };
        // SAFETY: new was LocalAlloc'd by SetEntriesInAclW, and is freed once.
        unsafe { LocalFree(new.cast()) };
        r
    };
    // SAFETY: sd was LocalAlloc'd by GetSecurityInfo, and is freed once, after old's last use.
    unsafe { LocalFree(sd) };
    drop(turn);
    result?;
    if folder {
        // It stays open meanwhile, so it is still the same folder.
        for e in std::fs::read_dir(path)? {
            grant_tree(&e?.path(), sid, mask, mode)?;
        }
    }
    Ok(())
}

/// Adds (or, with REVOKE_ACCESS, removes) the AppContainer's entry on a folder, which everything in
/// it inherits, or on a file.
fn grant(path: &Path, sid: &Sid, mask: u32, mode: i32) -> io::Result<()> {
    let p = wide(path.as_os_str());
    let _turn = permissions();
    let mut old: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: p is NUL-terminated; old points into sd, which is LocalAlloc'd and freed below.
    let e = unsafe {
        GetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut old, null_mut(), &mut sd)
    };
    if e != 0 {
        return Err(code(&format!("reading the permissions of {}", path.display()), e as i32));
    }
    let entry = entry(sid, mask, mode, path.is_dir());
    let mut new: *mut ACL = null_mut();
    // SAFETY: one entry; old is the folder's list (or null); new receives a LocalAlloc'd list.
    let e = unsafe { SetEntriesInAclW(1, &entry, old, &mut new) };
    let result = if e != 0 {
        Err(code(&format!("changing the permissions of {}", path.display()), e as i32))
    } else {
        // SAFETY: p is NUL-terminated and new a valid list; only the DACL is set.
        let e =
            unsafe { SetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), new, null()) };
        // SAFETY: new was LocalAlloc'd by SetEntriesInAclW, and is freed once.
        unsafe { LocalFree(new.cast()) };
        if e != 0 { Err(code(&format!("setting the permissions of {}", path.display()), e as i32)) } else { Ok(()) }
    };
    // SAFETY: sd was LocalAlloc'd by GetNamedSecurityInfoW, and is freed once, after old's last use.
    unsafe { LocalFree(sd) };
    result
}

fn set_job<T>(job: &OwnedHandle, class: i32, info: &T) -> io::Result<()> {
    // SAFETY: the job is ours; info is a T of the size given, which is what `class` takes.
    if unsafe { SetInformationJobObject(job.as_raw_handle(), class, (&raw const *info).cast(), size_of::<T>() as u32) } == 0 {
        return Err(last("limiting its job"));
    }
    Ok(())
}

/// A process's thread attribute list. Values set in it are pointed to, not copied: they must
/// outlive the CreateProcessW call it is used in.
struct Attributes {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _buf: Vec<u8>,
}

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: asking for the size only; it fails with ERROR_INSUFFICIENT_BUFFER by design.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut buf = vec![0u8; size];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = buf.as_mut_ptr().cast();
        // SAFETY: buf has the size asked for, and lives as long as list.
        if unsafe { InitializeProcThreadAttributeList(list, count, 0, &mut size) } == 0 {
            return Err(last("making its attribute list"));
        }
        Ok(Self { list, _buf: buf })
    }

    fn set<T>(&mut self, attr: u32, value: &T) -> io::Result<()> {
        // SAFETY: value lives as long as the caller keeps it, which spawn does past CreateProcessW.
        self.update(attr, (&raw const *value).cast(), size_of::<T>())
    }

    fn set_slice<T>(&mut self, attr: u32, value: &[T]) -> io::Result<()> {
        self.update(attr, value.as_ptr().cast(), size_of_val(value))
    }

    fn update(&mut self, attr: u32, value: *const c_void, size: usize) -> io::Result<()> {
        // SAFETY: the list is initialised; value points at `size` bytes the caller keeps alive.
        if unsafe { UpdateProcThreadAttribute(self.list, 0, attr as usize, value, size, null_mut(), null()) } == 0 {
            return Err(last("setting an attribute"));
        }
        Ok(())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialised in new, and is deleted once.
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

/// The last error, saying what was being done.
fn last(doing: &str) -> io::Error {
    saying(doing, &io::Error::last_os_error())
}

fn saying(doing: &str, e: &io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{doing}: {e}"))
}

/// An error code (a Win32 error or an HRESULT), saying what was being done.
fn code(doing: &str, c: i32) -> io::Error {
    let c = if c < 0 && (c as u32) & 0xFFFF_0000 == 0x8007_0000 { c & 0xFFFF } else { c };
    saying(doing, &io::Error::from_raw_os_error(c))
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn hresult(win32: u32) -> i32 {
    (0x8007_0000 | (win32 & 0xFFFF)) as i32
}

/// Adds one argument to a command line, quoted the way the C runtime and `CommandLineToArgvW`
/// split it back.
fn quote(arg: &OsStr, out: &mut Vec<u16>) -> io::Result<()> {
    let w: Vec<u16> = arg.encode_wide().collect();
    if w.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "an argument holds a NUL"));
    }
    let (bs, dq) = (u16::from(b'\\'), u16::from(b'"'));
    if !w.is_empty() && !w.iter().any(|&c| c == u16::from(b' ') || c == u16::from(b'\t') || c == dq) {
        out.extend(w);
        return Ok(());
    }
    out.push(dq);
    let mut slashes = 0;
    for c in w {
        if c == bs {
            slashes += 1;
            continue;
        }
        let n = if c == dq { slashes * 2 + 1 } else { slashes };
        out.extend(std::iter::repeat_n(bs, n));
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n(bs, slashes * 2));
    out.push(dq);
    Ok(())
}

/// A Unicode environment block: `name=value` each ending in NUL, sorted by name without case, and
/// one more NUL.
fn environment(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> io::Result<Vec<u16>> {
    let mut vars: Vec<(Vec<u16>, Vec<u16>)> = env.iter().map(|(k, v)| (k.encode_wide().collect(), v.encode_wide().collect())).collect();
    if vars.iter().any(|(k, v)| k.is_empty() || k.contains(&u16::from(b'=')) || k.contains(&0) || v.contains(&0)) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "an environment variable's name or value can't be passed on"));
    }
    let upper = |k: &[u16]| String::from_utf16_lossy(k).to_uppercase();
    // Of a name given twice, the last holds, as with `std::process::Command`.
    vars.reverse();
    vars.sort_by_cached_key(|(k, _)| upper(k));
    vars.dedup_by(|b, a| upper(&b.0) == upper(&a.0));
    let mut out = Vec::new();
    for (k, v) in vars {
        out.extend(k);
        out.push(u16::from(b'='));
        out.extend(v);
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    fn quoted(args: &[&str]) -> String {
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                out.push(u16::from(b' '));
            }
            quote(OsStr::new(a), &mut out).unwrap();
        }
        String::from_utf16(&out).unwrap()
    }

    #[test]
    fn arguments_come_back_as_they_were() {
        assert_eq!(quoted(&["a", "b c", ""]), r#"a "b c" """#);
        assert_eq!(quoted(&[r#"say "hi""#]), r#""say \"hi\"""#);
        assert_eq!(quoted(&[r"C:\a b\"]), r#""C:\a b\\""#);
        assert_eq!(quoted(&[r"C:\no\spaces\"]), r"C:\no\spaces\");
        assert!(quote(OsStr::new("a\0b"), &mut Vec::new()).is_err());
    }

    #[test]
    fn names_fit_and_never_meet() {
        assert_eq!(container_name("wittyplay"), "Witty.wittyplay");
        let (a, b) = (container_name("a/b"), container_name("a?b"));
        assert_ne!(a, b);
        assert!(a.starts_with("Witty.a-b."));
        let long = container_name(&"x".repeat(100));
        assert_eq!(long.len(), 64);
        assert!(long.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'));
    }

    fn asked(process: HANDLE) -> bool {
        let mut h = null_mut();
        // SAFETY: the process's handle is open, and h receives a handle.
        assert_ne!(unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut h) }, 0);
        // SAFETY: h is a new handle, ours.
        has_what_all_have(&unsafe { OwnedHandle::from_raw_handle(h) }).unwrap()
    }

    /// The question tells one with fewer rights from any other: this program, and one in an AppContainer.
    #[test]
    fn fewer_rights_are_seen() {
        // SAFETY: this process's own handle, which needs no closing.
        assert!(asked(unsafe { GetCurrentProcess() }));
        let name = format!("rights-{}", std::process::id());
        for alone in [false, true] {
            let sandbox = Sandbox::new(&name).alone(alone);
            sandbox.prepare().unwrap();
            let launch = Launch {
                program: std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\hostname.exe"),
                args: Vec::new(),
                env: vec![("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap())],
                dir: None,
            };
            let p = sandbox.room(1).unwrap().spawn(&launch, Stdio::default()).unwrap();
            assert_eq!(asked(p.process.as_raw_handle()), !alone);
        }
        remove(&name, &[]).unwrap();
        assert!(network_is_kept(), "the system's firewall runs");
    }

    #[test]
    fn the_environment_is_sorted_and_ends_twice() {
        let e = |k: &str, v: &str| (k.into(), v.into());
        let block = environment(&[e("b", "2"), e("A", "1")]).unwrap();
        assert_eq!(String::from_utf16_lossy(&block), "A=1\0b=2\0\0");
        let twice = environment(&[e("Path", "1"), e("b", "2"), e("PATH", "3")]).unwrap();
        assert_eq!(String::from_utf16_lossy(&twice), "b=2\0PATH=3\0\0", "the last holds");
        assert_eq!(environment(&[]).unwrap(), [0, 0]);
        assert!(environment(&[e("a=b", "c")]).is_err());
    }
}
