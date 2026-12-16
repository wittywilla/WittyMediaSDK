// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Windows sandbox: an AppContainer, folder permissions and a Job object.
//!
//! An AppContainer process is checked twice for everything it opens: once as the person it runs as,
//! and once as the AppContainer, which is let in only where its SID (or every AppContainer's) is
//! named. Its token has no capabilities, so it has no network, not even this computer's own ports.
//! The Job object holds it alone (it can't start a program) and holds its memory.
//!
//! Setting a folder's permissions walks everything in it, so it is done once, by
//! [`Sandbox::prepare`], and not each time a program starts.

#![allow(unsafe_code)]

use crate::{Launch, Sandbox};
use std::{
    ffi::{OsStr, c_void},
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Security::{
        ACL,
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
            GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS, SDDL_REVISION_1, SE_FILE_OBJECT, SetEntriesInAclW,
            SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
        },
        CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, FreeSid,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName},
        OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
    },
    Storage::FileSystem::{DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE},
    System::{
        JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
            JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD,
            JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD, JOBOBJECT_BASIC_UI_RESTRICTIONS,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
            QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
            GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
            UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`: it may not create a process, whatever its job says.
/// A console program can't start under it (STATUS_DLL_INIT_FAILED), as its console host would be
/// one; so programs are started with no console at all (`DETACHED_PROCESS`), and their standard
/// handles are the ones given in [`Stdio`].
const CHILD_PROCESS_RESTRICTED: u32 = 0x1;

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
    pub fn prepare(&self) -> io::Result<()> {
        let sid = Sid::profile(&self.name)?;
        for p in &self.read {
            grant(p, &sid, READ, GRANT_ACCESS)?;
        }
        for p in &self.write {
            grant(p, &sid, WRITE, GRANT_ACCESS)?;
        }
        Ok(())
    }

    /// Starts a program in the sandbox, which [`prepare`](Self::prepare) made ready. The program
    /// must be in a folder or be a file it may read. It is ended when the [`Sandboxed`] is dropped.
    pub fn spawn(&self, launch: &Launch, stdio: Stdio) -> io::Result<Sandboxed> {
        let sid = Sid::derive(&self.name)?;
        let job = self.job()?;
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

        let caps = SECURITY_CAPABILITIES { AppContainerSid: sid.0, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0 };
        let jobs = [job.as_raw_handle()];
        let policy = CHILD_PROCESS_RESTRICTED;
        let mut attrs = Attributes::new(if inherit.is_empty() { 3 } else { 4 })?;
        attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &policy)?;
        if !inherit.is_empty() {
            attrs.set_slice(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherit)?;
        }

        // SAFETY: an all-zero STARTUPINFOEXW is valid: no flags, no handles, no attribute list.
        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        let raw = |h: &Option<OwnedHandle>| h.as_ref().map_or(null_mut(), |h| h.as_raw_handle());
        si.StartupInfo.hStdInput = raw(&stdio.stdin);
        si.StartupInfo.hStdOutput = raw(&stdio.stdout);
        si.StartupInfo.hStdError = raw(&stdio.stderr);
        si.lpAttributeList = attrs.list;
        // SAFETY: an all-zero PROCESS_INFORMATION is what CreateProcessW fills in.
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: every pointer is to a NUL-terminated wide string, the environment block, the
        // attribute list or a struct above, each of which lives until the call returns; `line` is
        // mutable as CreateProcessW asks. The attributes point at caps, jobs, policy and inherit,
        // which also outlive it.
        let ok = unsafe {
            CreateProcessW(
                program.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                i32::from(!inherit.is_empty()),
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS,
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
        let (process, _thread) = unsafe { (OwnedHandle::from_raw_handle(pi.hProcess), OwnedHandle::from_raw_handle(pi.hThread)) };
        drop(stdio); // the program has its own copies
        Ok(Sandboxed { process, job, pid: pi.dwProcessId })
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
        let sddl = format!("D:P(A;;GA;;;SY)(A;;GA;;;OW)(A;;GRGW;;;{sid})S:(ML;;NW;;;LW)");
        let w = wide(OsStr::new(&sddl));
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: w is a NUL-terminated wide string; sd receives a LocalAlloc'd descriptor.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
            return Err(last("making the pipe's security"));
        }
        let attrs =
            Box::new(SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 });
        Ok(PipeSecurity { attrs })
    }

    fn job(&self) -> io::Result<OwnedHandle> {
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
        b.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        b.ActiveProcessLimit = 1;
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

/// Undoes [`Sandbox::prepare`]: takes the AppContainer's permissions off these folders, and
/// removes the AppContainer. For a module that is uninstalled.
pub fn remove(name: &str, paths: &[&Path]) -> io::Result<()> {
    if let Ok(sid) = Sid::derive(name) {
        for p in paths {
            grant(p, &sid, 0, REVOKE_ACCESS)?;
        }
    }
    let n = wide(OsStr::new(&container_name(name)));
    // SAFETY: n is a NUL-terminated wide string.
    let hr = unsafe { DeleteAppContainerProfile(n.as_ptr()) };
    if hr < 0 { Err(code("removing its AppContainer", hr)) } else { Ok(()) }
}

/// A program running in a sandbox. Dropping it ends the program.
#[derive(Debug)]
pub struct Sandboxed {
    process: OwnedHandle,
    job: OwnedHandle,
    pid: u32,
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

    /// Ends it now.
    pub fn kill(&self) -> io::Result<()> {
        // SAFETY: the job handle is ours and open.
        if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
            return Err(last("ending its job"));
        }
        Ok(())
    }

    /// The most memory it has committed at once, in bytes.
    pub fn peak_memory(&self) -> io::Result<u64> {
        // SAFETY: all-zero is valid for the query to fill in.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the job handle is ours; info is the size given.
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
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
    /// A pointer to the `SECURITY_ATTRIBUTES`, valid as long as this lives.
    pub fn as_ptr(&self) -> *mut c_void {
        (&raw const *self.attrs).cast_mut().cast()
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
struct Sid(PSID);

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

/// Adds (or, with REVOKE_ACCESS, removes) the AppContainer's entry on a folder, which everything in
/// it inherits, or on a file.
fn grant(path: &Path, sid: &Sid, mask: u32, mode: i32) -> io::Result<()> {
    let p = wide(path.as_os_str());
    let inherit = if path.is_dir() { CONTAINER_INHERIT_ACE | OBJECT_INHERIT_ACE } else { 0 };
    let mut old: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: p is NUL-terminated; old points into sd, which is LocalAlloc'd and freed below.
    let e = unsafe {
        GetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut old, null_mut(), &mut sd)
    };
    if e != 0 {
        return Err(code(&format!("reading the permissions of {}", path.display()), e as i32));
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: mode,
        grfInheritance: inherit,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
            ptstrName: sid.0.cast(),
        },
    };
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
    let e = io::Error::last_os_error();
    io::Error::new(e.kind(), format!("{doing}: {e}"))
}

/// An error code (a Win32 error or an HRESULT), saying what was being done.
fn code(doing: &str, c: i32) -> io::Error {
    let c = if c < 0 && (c as u32) & 0xFFFF_0000 == 0x8007_0000 { c & 0xFFFF } else { c };
    let e = io::Error::from_raw_os_error(c);
    io::Error::new(e.kind(), format!("{doing}: {e}"))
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
    vars.sort_by_cached_key(|(k, _)| upper(k));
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

    #[test]
    fn the_environment_is_sorted_and_ends_twice() {
        let e = |k: &str, v: &str| (k.into(), v.into());
        let block = environment(&[e("b", "2"), e("A", "1")]).unwrap();
        assert_eq!(String::from_utf16_lossy(&block), "A=1\0b=2\0\0");
        assert_eq!(environment(&[]).unwrap(), [0, 0]);
        assert!(environment(&[e("a=b", "c")]).is_err());
    }
}
