// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The macOS sandbox: Seatbelt, with a profile written for each program, and rlimits.
//!
//! `/usr/bin/sandbox-exec`, a part of every macOS, puts the profile on itself with `sandbox_init`
//! and then becomes the program. Calling `sandbox_init` here instead would have to be between fork
//! and exec, where only a few system calls are allowed and compiling a profile isn't one; and Apple
//! calls both deprecated alike. It never runs the program when it can't put the profile on, and
//! [`start`] asks the system besides whether the program is in a sandbox.
//!
//! macOS has no limit on what a program and its children hold together, and none on one that isn't
//! root: so the room is measured, and ended when it is over ([`Place::watches`]).

#![allow(unsafe_code)]

use crate::{
    Layers, Network, Sandbox,
    unix::{FILES, Start, close_rest, invalid, limit, limit_time, saying, usual_signals},
    uses::Used,
};
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fmt::Write,
    hash::{BuildHasher, Hasher, RandomState},
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const LAUNCHER: &str = "/usr/bin/sandbox-exec";

pub(crate) fn layers(s: &Sandbox) -> Layers {
    let on = Path::new(LAUNCHER).exists();
    // The system's coders need the service that checks certificates, and that fetches what a
    // certificate names: a way for a module to reach an address, if a poor one.
    let network = on && !(s.coders && s.network == Network::None);
    Layers { files: on, network, sockets: on, programs: on || s.programs, processes: on, memory: on, rights: on }
}

unsafe extern "C" {
    /// Whether a process is in a sandbox, when `operation` is null. In libSystem, without a header.
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, kind: c_int, ...) -> c_int;
}

/// The system has no limit for a program's memory, so the host looks.
pub(crate) fn measured() -> bool {
    true
}

/// The memory a process holds, and the most it held.
pub(crate) fn memory(pid: u32) -> (u64, u64) {
    // SAFETY: an all-zero rusage_info_v4 is valid, for the call to fill in.
    let mut u: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: u is what RUSAGE_INFO_V4 says it is.
    let r = unsafe { libc::proc_pid_rusage(pid as c_int, libc::RUSAGE_INFO_V4, (&raw mut u).cast()) };
    if r == 0 { (u.ri_phys_footprint, u.ri_lifetime_max_phys_footprint) } else { (0, 0) }
}

/// What a process uses now. `None` when it has ended.
#[allow(deprecated, reason = "the crate that is to take its place has no more than this call")]
pub(crate) fn used(pid: u32) -> Option<Used> {
    // SAFETY: an all-zero proc_taskinfo is valid, for the call to fill in.
    let mut t: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = size_of_val(&t) as c_int;
    // SAFETY: t has the size said.
    let n = unsafe { libc::proc_pidinfo(pid as c_int, libc::PROC_PIDTASKINFO, 0, (&raw mut t).cast(), size) };
    if n != size {
        return None;
    }
    // It is counted in the ticks of the system's clock.
    let mut tick = libc::mach_timebase_info { numer: 0, denom: 0 };
    // SAFETY: tick is ours to write.
    unsafe {
        libc::mach_timebase_info(&mut tick);
    }
    let ticks = u128::from(t.pti_total_user) + u128::from(t.pti_total_system);
    let ns = ticks * u128::from(tick.numer.max(1)) / u128::from(tick.denom.max(1));
    Some(Used { processor: Duration::from_nanos(ns as u64), threads: t.pti_threadnum.max(0) as u32 })
}

/// What a room has besides its folder: a mark on its programs. A program can leave its group and its
/// parent, but never its sandbox, so whatever has the mark is of this room.
#[derive(Debug)]
pub(crate) struct Place {
    /// The name of a service that nobody offers and that only this room's profile lets one ask for.
    /// `None` for a sandbox that starts no programs, where there is nothing to look for.
    pub(crate) mark: Option<String>,
}

/// Whether a sandboxed process may ask for a service of this name.
fn may_ask(pid: i32, name: &CStr) -> bool {
    const GLOBAL_NAME: c_int = 2;
    const NO_REPORT: c_int = 0x4000_0000;
    // SAFETY: it only looks. Both strings end in NUL, and the last is what this kind takes.
    unsafe { sandbox_check(pid, c"mach-lookup".as_ptr(), GLOBAL_NAME | NO_REPORT, name.as_ptr()) == 0 }
}

/// The walls of one that is [`alone`](Sandbox::alone) that the system says aren't there. It is asked
/// of the running program itself, so it doesn't rest on what its profile was meant to say. Only a
/// plain "no, it may not" counts as a wall. Each place asked about is there on every Mac: of one that
/// isn't, the system says no to every program.
fn open_walls(pid: i32) -> Vec<&'static str> {
    const NO_REPORT: c_int = 0x4000_0000;
    const NOTHING: c_int = 0;
    const PATH: c_int = 1;
    const GLOBAL_NAME: c_int = 2;
    const WALLS: [(&CStr, c_int, &CStr, &str); 9] = [
        (c"network-outbound", NOTHING, c"", "it can reach out"),
        (c"network-inbound", NOTHING, c"", "it can be reached"),
        (c"network-bind", NOTHING, c"", "it can open a port or a socket"),
        (c"process-fork", NOTHING, c"", "it can start a process"),
        (c"process-exec*", PATH, c"/bin/sh", "it can become another program"),
        (c"file-read-data", PATH, c"/private/etc/passwd", "it can read what it wasn't given"),
        (c"file-write-data", PATH, c"/private/tmp", "it can write where it wasn't let"),
        (c"mach-lookup", GLOBAL_NAME, c"witty.room.none", "it can ask any service"),
        (c"process-info-pidinfo", NOTHING, c"", "it can look at other programs"),
    ];
    let shut = |op: &CStr, kind: c_int, of: &CStr| {
        // SAFETY: it only looks. The strings end in NUL, and the last is what the kind takes; without
        // one it isn't read.
        unsafe { sandbox_check(pid, op.as_ptr(), kind | NO_REPORT, of.as_ptr()) == 1 }
    };
    WALLS.iter().filter(|(op, kind, of, _)| !shut(op, *kind, of)).map(|w| w.3).collect()
}

impl Place {
    pub(crate) fn new(s: &Sandbox) -> io::Result<Self> {
        let mut h = RandomState::new().build_hasher();
        h.write_u32(std::process::id());
        let (a, b) = (h.finish(), RandomState::new().build_hasher().finish());
        Ok(Self { mark: s.programs.then(|| format!("witty.room.{a:016x}{b:016x}")) })
    }

    /// Every process with this room's mark.
    fn marked(&self) -> Vec<u32> {
        let Some(mark) = &self.mark else { return Vec::new() };
        let (Ok(ours), Ok(nobodys)) = (CString::new(mark.as_str()), CString::new(format!("{mark}.none"))) else { return Vec::new() };
        const ACCOUNT: u32 = 4; // PROC_UID_ONLY
        // SAFETY: it takes no pointers and always succeeds.
        let me = unsafe { libc::geteuid() };
        // One that isn't in a sandbox, or in one that asks for anything, may ask for the other too.
        list(ACCOUNT, me).into_iter().filter(|p| may_ask(*p as i32, &ours) && !may_ask(*p as i32, &nobodys)).collect()
    }

    /// The system doesn't hold it to its memory, so the host does.
    pub(crate) fn watches(&self) -> bool {
        true
    }

    /// These processes and all they started: each one's children, and all in its group, where those
    /// are whose parent has ended, and all with the room's mark.
    pub(crate) fn members(&self, roots: &[i32]) -> io::Result<Vec<u32>> {
        let mut all: Vec<u32> = roots.iter().map(|p| *p as u32).collect();
        const GROUP: u32 = 2; // PROC_PGRP_ONLY
        const CHILDREN: u32 = 6; // PROC_PPID_ONLY
        let mut i = 0;
        while let Some(p) = all.get(i).copied() {
            i += 1;
            for q in list(CHILDREN, p).into_iter().chain(list(GROUP, p)) {
                if !all.contains(&q) {
                    all.push(q);
                }
            }
        }
        for q in self.marked() {
            if !all.contains(&q) {
                all.push(q);
            }
        }
        Ok(all)
    }

    /// Ends what its programs started, also what left their group. One that starts others all the
    /// while is looked for again until there is none.
    pub(crate) fn kill(&self, roots: &[i32]) {
        for _ in 0..100 {
            let others: Vec<i32> =
                self.members(roots).unwrap_or_default().into_iter().map(|p| p as i32).filter(|p| !roots.contains(p)).collect();
            for p in roots.iter().filter(|_| self.mark.is_some()).chain(&others) {
                // SAFETY: it takes no pointers. Each was a program of this room just now, and the
                // host's own haven't been waited for.
                unsafe { libc::kill(*p, libc::SIGKILL) };
            }
            if others.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn peak(&self) -> Option<u64> {
        None
    }

    /// Whether the system ended something in it for its memory: here only the host does.
    pub(crate) fn over(&self) -> bool {
        false
    }
}

/// The processes the system lists for this.
fn list(kind: u32, of: u32) -> Vec<u32> {
    let mut pids = vec![0_i32; 4096];
    // SAFETY: pids has the size said, which the call doesn't write past.
    let n = unsafe { libc::proc_listpids(kind, of, pids.as_mut_ptr().cast::<c_void>(), size_of_val(&pids[..]) as c_int) };
    pids.truncate(usize::try_from(n).unwrap_or(0) / size_of::<i32>());
    pids.into_iter().filter_map(|p| u32::try_from(p).ok().filter(|p| *p != 0)).collect()
}

/// A path as a profile's string.
fn quoted(p: &Path) -> io::Result<String> {
    let s =
        p.to_str().filter(|s| !s.contains(char::is_control)).ok_or_else(|| invalid(format!("{} can't be in a profile", p.display())))?;
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// What names a folder with all in it, or one file.
fn at(p: &Path) -> io::Result<String> {
    Ok(format!("({} {})", if p.is_dir() { "subpath" } else { "literal" }, quoted(p)?))
}

/// What every program has: what it takes to start, and what anyone may know of this computer. Each
/// thing is named; there is no service of the system's among them. The second rule is for what the
/// system lets through in spite of the first.
const USUAL: &str = r#"(version 1)
(deny default)
(deny process-info* process-codesigning* nvram* iokit-get-properties file-map-executable
  file-write-mount file-write-unmount)
(deny mach-lookup (xpc-service-name-prefix ""))
(allow file-read* (literal "/"))
(allow file-read* file-map-executable
  (literal "/usr/lib/dyld")
  (literal "/usr/lib/libobjc-trampolines.dylib")
  (literal "/usr/lib/libffi-trampolines.dylib")
  (subpath "/System/Library/dyld")
  (subpath "/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld"))
(allow file-read*
  (literal "/System/Library/CoreServices/SystemVersion.plist")
  (subpath "/usr/share/zoneinfo.default")
  (subpath "/usr/share/icu")
  (subpath "/private/var/db/timezone")
  (literal "/private/etc/localtime")
  (literal "/private/etc/ssl/cert.pem")
  (literal "/private/etc/ssl/openssl.cnf")
  (literal "/dev/random")
  (literal "/dev/urandom"))
(allow file-read* file-write-data
  (literal "/dev/null")
  (literal "/dev/zero"))
(allow file-read* file-write-data (subpath "/dev/fd"))
(allow signal process-info-pidinfo (target self))
(allow sysctl-read
  (sysctl-name-prefix "hw.optional.")
  (sysctl-name-prefix "hw.perflevel")
  (sysctl-name
    "hw.activecpu" "hw.byteorder" "hw.cacheconfig" "hw.cachelinesize" "hw.cpufamily" "hw.cpusubtype"
    "hw.cputype" "hw.l1dcachesize" "hw.l1icachesize" "hw.l2cachesize" "hw.logicalcpu"
    "hw.logicalcpu_max" "hw.machine" "hw.memsize" "hw.model" "hw.ncpu" "hw.nperflevels" "hw.packages"
    "hw.pagesize" "hw.pagesize_compat" "hw.physicalcpu" "hw.physicalcpu_max" "hw.targettype"
    "hw.tbfrequency" "hw.vectorunit" "kern.argmax" "kern.hv_vmm_present" "kern.maxfilesperproc"
    "kern.osproductversion" "kern.osrelease" "kern.ostype" "kern.osversion" "kern.secure_kernel"
    "kern.usrstack64" "kern.version" "machdep.cpu.brand_string" "sysctl.proc_cputype"
    "sysctl.proc_native"))
"#;

/// The network but for this computer, and what it takes to look up names and check certificates the
/// system's way. Only addresses: `network*` alone would be every local socket too.
const OPEN: &str = r#"(allow network-outbound network-inbound network-bind (remote ip "*:*") (local ip "*:*"))
(deny network-outbound (remote ip "localhost:*"))
(allow network-outbound (literal "/private/var/run/mDNSResponder"))
(allow file-read*
  (literal "/private/etc/hosts")
  (literal "/private/etc/resolv.conf")
  (literal "/private/var/run/resolv.conf")
  (literal "/private/etc/services"))
(allow mach-lookup
  (global-name "com.apple.trustd.agent")
  (global-name "com.apple.SystemConfiguration.configd"))
"#;

/// What it takes to draw with the graphics card, with Metal and OpenGL, and no more: each was found
/// by leaving it out. OpenGL finds the card by its properties and loads the system's own drivers for
/// it. It asks for the window server too and does without: that would show it the person's screen.
const DRAW: &str = r#"(allow iokit-get-properties (iokit-property
  "IOGLBundleName" "MetalPluginName" "MetalPluginClassName" "vendor-id" "model" "gpu-core-count"))
(allow iokit-open (iokit-user-client-class "IOSurfaceRootUserClient" "AGXDeviceUserClient"))
(allow file-read* file-map-executable
  (subpath "/System/Library/Frameworks/OpenGL.framework")
  (regex #"^/System/Library/Extensions/(AGX|AppleMetalOpenGLRenderer)[^/]*[.]bundle(/|$)")
  (subpath "/System/Library/PrivateFrameworks/AGXCompilerCore.framework"))
(allow mach-lookup (global-name "com.apple.MTLCompilerService"))
"#;

/// What it takes besides to encode, decode and scale with it. The coders run in services of the
/// system's, which check certificates for the one that asks (see [`layers`]). Of the hardware's
/// properties it reads what the coders can do, never its serial number.
const CODERS: &str = r#"(allow iokit-get-properties (iokit-property
  "AVCEncoderChromaFormat" "AVCEncoderMaxPixelRate" "HEVCEncoderChromaFormat" "HEVCEncoderMaxPixelRate"
  "HEVCCanDecodeTileToCanvas" "H264DecoderCanDo422" "H264DecoderCanDo444" "H264DecoderSupportsTileDecode"
  "IOAVDAV1DecodeCapabilities" "IOAVDH264DecodeCapabilities" "IOAVDHEVCDecodeCapabilities"
  "IOAVEAVCEncoderCapabilities" "IOAVEHEVCEncoderCapabilities" "IOProResHWDecode" "IOProResHWEncode"))
(allow file-read* file-map-executable (subpath "/System/Library/Video/Plug-Ins"))
(allow mach-lookup
  (global-name "com.apple.coremedia.videodecoder")
  (global-name "com.apple.coremedia.videoencoder")
  (global-name "com.apple.trustd.agent"))
"#;

/// The profile for a program.
fn profile(s: &Start<'_>) -> io::Result<String> {
    let mut p = USUAL.to_owned();
    let mut say = |line: std::fmt::Arguments<'_>| p.write_fmt(line).map_err(io::Error::other);
    let g = &s.granted;
    // One that is alone is only the program it was started as, whatever else it may read.
    let run = if s.sandbox.alone { "" } else { "process-exec*" };
    // Of rules that both fit, the last holds. So the folders come first, those it may only read
    // before those it may write; one it may only read inside one it may write is taken out again.
    for r in &g.read {
        say(format_args!("(allow file-read* file-map-executable {run} {})\n", at(r)?))?;
    }
    for w in g.write.iter().map(PathBuf::as_path).chain([s.own]) {
        let at = at(w)?;
        say(format_args!("(allow file-read* file-write* {at})\n(deny file-map-executable process-exec* {at})\n"))?;
        for r in g.read.iter().filter(|r| r.starts_with(w) && *r != w) {
            let r = self::at(r)?;
            say(format_args!("(deny file-write* {r})\n(allow file-map-executable {run} {r})\n"))?;
        }
    }
    if s.sandbox.alone {
        say(format_args!("(allow process-exec* (literal {}))\n", quoted(s.program)?))?;
    }
    // Links to devices and rights that count when run are nothing it makes.
    say(format_args!("(deny file-write-setugid file-mknod)\n"))?;
    // The folders on the way to what it has: that they are there, and not what is in them.
    let asked = [&s.sandbox.read, &s.sandbox.write, &s.sandbox.sockets, &s.sandbox.devices].into_iter().flatten().map(PathBuf::as_path);
    let given = [&g.read, &g.write, &g.sockets, &g.devices].into_iter().flatten().map(PathBuf::as_path).chain([s.own, s.program, s.dir]);
    let mut way: Vec<&Path> = asked.chain(given).flat_map(Path::ancestors).collect();
    // A link on the way is read itself, under the path it really has.
    let links: Vec<PathBuf> = way.iter().filter_map(|w| Some(w.parent()?.canonicalize().ok()?.join(w.file_name()?))).collect();
    way.extend(links.iter().map(PathBuf::as_path));
    way.extend([Path::new("/var"), Path::new("/tmp"), Path::new("/etc")]);
    way.sort();
    way.dedup();
    for w in way {
        say(format_args!("(allow file-read-metadata (literal {}))\n", quoted(w)?))?;
    }
    // Local sockets: those it makes in its own folders, and those it is given.
    for w in g.write.iter().map(PathBuf::as_path).chain([s.own]).filter(|_| !s.sandbox.alone) {
        say(format_args!("(allow network-bind network-inbound network-outbound {})\n", at(w)?))?;
    }
    for f in &g.sockets {
        say(format_args!("(allow network-outbound (literal {}))\n", quoted(f)?))?;
    }
    for d in &g.devices {
        say(format_args!("(allow file-read* file-write* file-ioctl (literal {}))\n", quoted(d)?))?;
    }
    if s.sandbox.programs {
        say(format_args!("(allow process-fork)\n(allow signal process-info-pidinfo (target children))\n"))?;
    }
    if let Some(m) = &s.place.mark {
        say(format_args!("(allow mach-lookup (global-name \"{m}\"))\n"))?;
    }
    say(format_args!("({} dynamic-code-generation)\n", if s.sandbox.makes_code { "allow" } else { "deny" }))?;
    if s.sandbox.gpu {
        say(format_args!("{DRAW}"))?;
    }
    if s.sandbox.coders {
        say(format_args!("{CODERS}"))?;
    }
    if s.sandbox.network == Network::Open {
        say(format_args!("{OPEN}"))?;
    }
    if let Some(port) = s.sandbox.port {
        say(format_args!("(allow network-outbound (remote ip \"localhost:{port}\"))\n"))?;
    }
    Ok(p)
}

/// Starts a program: its number, once it runs.
pub(crate) fn start(mut s: Start<'_>) -> io::Result<i32> {
    let mut command = Command::new(LAUNCHER);
    command.arg("-p").arg(profile(&s)?).arg(s.program).args(s.args).current_dir(s.dir);
    s.dress(&mut command);
    let time = s.sandbox.processor_time.map(|t| t.as_secs().max(1));
    let enter = move || {
        close_rest();
        usual_signals();
        // SAFETY: it takes no pointers.
        if unsafe { libc::setsid() } == -1 {
            return Err(io::Error::last_os_error());
        }
        limit(libc::RLIMIT_CORE, 0)?;
        if let Some(t) = time {
            limit_time(t)?;
        }
        limit(libc::RLIMIT_NOFILE, FILES)
    };
    // SAFETY: `enter` makes only system calls, and takes no memory and no lock.
    unsafe { command.pre_exec(enter) };
    let pid = command.spawn().map_err(|e| saying(LAUNCHER, &e))?.id() as i32;
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        // SAFETY: an all-zero siginfo_t is valid, for waitid to fill in.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let how = libc::WEXITED | libc::WNOWAIT | libc::WNOHANG;
        // SAFETY: info is ours to write; WNOWAIT leaves the process as it is.
        let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, how) };
        // SAFETY: waitid succeeded, so both are set: the number is 0 while it runs.
        let ended = (r == 0 && unsafe { info.si_pid() } != 0).then(|| unsafe { info.si_status() });
        if let Some(code) = ended {
            // It ended before it was seen to run. sandbox-exec ends with one of these when it
            // couldn't start the program (sysexits.h), and says why on the standard error.
            if info.si_code == libc::CLD_EXITED && [64, 65, 66, 69, 71].contains(&code) {
                reap(pid);
                return Err(io::Error::other(format!("its sandbox or the program didn't start: {LAUNCHER} ended with {code}")));
            }
            return Ok(pid);
        }
        if runs(pid).is_some_and(|p| p != Path::new(LAUNCHER)) {
            // SAFETY: it only looks, and the operation is null.
            if unsafe { sandbox_check(pid, std::ptr::null(), 0) } == 1 {
                let open = if s.sandbox.alone { open_walls(pid) } else { Vec::new() };
                // One that has ended by itself has no walls to ask for: the next turn sees it.
                if open.is_empty() {
                    return Ok(pid);
                }
                if runs(pid).is_some() {
                    end(pid);
                    let e = format!("the program was ended, as its sandbox isn't whole: {}", open.join(", "));
                    return Err(io::Error::other(e));
                }
            }
            // It may have ended just now, which the next turn sees.
            if runs(pid).is_some() {
                end(pid);
                return Err(io::Error::other("the program was started without its sandbox, and ended for it"));
            }
        }
        if Instant::now() > until {
            end(pid);
            return Err(io::Error::new(io::ErrorKind::TimedOut, "its sandbox didn't start"));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn end(pid: i32) {
    // SAFETY: it takes no pointers, and this is our child, which nobody has waited for.
    unsafe { libc::kill(pid, libc::SIGKILL) };
    reap(pid);
}

fn reap(pid: i32) {
    // SAFETY: a null status is allowed.
    unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
}

/// The program a process runs.
fn runs(pid: i32) -> Option<PathBuf> {
    let mut b = [0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: b has the size said.
    let n = unsafe { libc::proc_pidpath(pid, b.as_mut_ptr().cast(), b.len() as u32) };
    let s = CStr::from_bytes_until_nul(&b).ok().filter(|_| n > 0)?;
    Some(s.to_str().ok()?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The question tells a wall from none: this program has no sandbox, so each wall is open here.
    #[test]
    fn a_program_without_a_sandbox_has_no_walls() {
        let open = open_walls(std::process::id() as i32);
        assert_eq!(open.len(), 9, "{open:?}");
    }
}
