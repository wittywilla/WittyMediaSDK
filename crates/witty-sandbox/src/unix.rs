// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the Linux and macOS sandboxes share: rooms, the programs in them, and how they end. How a
//! program is started in its sandbox is each system's own (`system`).
//!
//! Each program has a small thread of its own that starts it and then waits for its end. It must be
//! one thread for both: on Linux a program is ended when the *thread* that started it is gone, which
//! is how it ends when the host is killed.

#![allow(unsafe_code)]

use crate::{
    Launch, Sandbox, system,
    uses::{LOOK, Most, Over, Watch},
};
use std::{
    ffi::{OsStr, OsString},
    hash::{BuildHasher, Hasher, RandomState},
    io,
    os::{
        fd::OwnedFd,
        unix::fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The handles a sandboxed program starts with. `None` is `/dev/null`. No other file the host has
/// open is passed on.
#[derive(Debug, Default)]
pub struct Stdio {
    /// Its standard input.
    pub stdin: Option<OwnedFd>,
    /// Its standard output.
    pub stdout: Option<OwnedFd>,
    /// Its standard error.
    pub stderr: Option<OwnedFd>,
}

/// Holds back every other start of a sandboxed program until it is dropped. A new pipe can be
/// inherited for a moment on macOS, so a host that starts programs itself holds this while it does.
pub fn starting() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    lock(&ONE)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nothing outlasts a program here: its policy is put on at each start. So there is nothing to undo,
/// and this is only for the same interface as on Windows.
pub fn remove(_name: &str, _paths: &[&Path]) -> io::Result<()> {
    Ok(())
}

/// Takes back what a sandbox may do with a folder: nothing, as the next start has only what its
/// [`Sandbox`] says then. End the program that runs first.
pub fn withdraw(_name: &str, _path: &Path) -> io::Result<()> {
    Ok(())
}

/// The same, of what was given [exactly](Sandbox::read_exactly).
pub fn withdraw_exactly(_name: &str, _path: &Path) -> io::Result<()> {
    Ok(())
}

impl Sandbox {
    /// Checks that what it is given is there and can be given. Nothing is kept: each start puts the
    /// policy on anew, from this [`Sandbox`] alone.
    pub fn prepare(&self) -> io::Result<()> {
        Granted::of(self).map(drop)
    }

    /// Starts a program alone in the sandbox: a [`room`](Self::room) for one, and the program in it.
    /// It is ended when the [`Sandboxed`] is dropped.
    pub fn spawn(&self, launch: &Launch, stdio: Stdio) -> io::Result<Sandboxed> {
        self.room(1)?.spawn(launch, stdio)
    }

    /// A place where up to `most` programs the host starts run together: they have one temporary
    /// folder, can reach each other's ports where the ports are [their own](Self::own_ports), and end
    /// together. None of them can start another, unless the sandbox may start
    /// [`programs`](Self::programs): then there is no such number.
    pub fn room(&self, most: u32) -> io::Result<Room> {
        let refused = self.refused();
        if !refused.is_empty() {
            let why: Vec<_> = refused.iter().map(|l| l.missing()).collect();
            let e = format!("{} isn't started, as this system can't hold it to its sandbox: {}", self.name, why.join("; "));
            return Err(io::Error::new(io::ErrorKind::Unsupported, e));
        }
        let own = Own::new()?;
        let sandbox = self.settled();
        let place = system::Place::new(&sandbox)?;
        let watch = Most::of(&sandbox).map(|m| Mutex::new(Watch::new(m, Instant::now())));
        let held = Held {
            sandbox,
            most,
            programs: Mutex::default(),
            seen: AtomicU64::new(0),
            over: OnceLock::new(),
            watch,
            unseen: AtomicU32::new(0),
            place,
            own,
        };
        Ok(Room(Arc::new(held)))
    }
}

/// What a sandbox is given, each as the path it really is.
#[derive(Debug, Default)]
pub(crate) struct Granted {
    pub(crate) read: Vec<PathBuf>,
    pub(crate) write: Vec<PathBuf>,
    pub(crate) sockets: Vec<PathBuf>,
    pub(crate) devices: Vec<PathBuf>,
    /// Which file system and which file some of them must be.
    #[cfg_attr(target_os = "macos", expect(dead_code, reason = "its profile goes by the real path, which has no link in it"))]
    pub(crate) exact: Vec<(PathBuf, (u64, u64))>,
}

impl Granted {
    pub(crate) fn of(s: &Sandbox) -> io::Result<Self> {
        let real = |all: &[PathBuf]| all.iter().map(|p| real_one(p)).collect::<io::Result<Vec<_>>>();
        let mut exact = Vec::new();
        for (p, open) in &s.exact {
            let is = |m: &std::fs::Metadata| (m.dev(), m.ino());
            let want = is(&open.metadata()?);
            if real_one(p)? != *p || is(&std::fs::symlink_metadata(p)?) != want {
                return Err(changed(p));
            }
            exact.push((p.clone(), want));
        }
        let g = Self { read: real(&s.read)?, write: real(&s.write)?, sockets: real(&s.sockets)?, devices: real(&s.devices)?, exact };
        for d in &g.devices {
            use std::os::unix::fs::FileTypeExt;
            let kind = std::fs::metadata(d)?.file_type();
            if !d.starts_with("/dev") || !(kind.is_char_device() || kind.is_block_device()) {
                return Err(invalid(format!("{} isn't a device", d.display())));
            }
        }
        Ok(g)
    }

    /// Whether it may run a program there.
    pub(crate) fn runs(&self, program: &Path) -> bool {
        self.read.iter().any(|r| program.starts_with(r))
    }
}

pub(crate) fn invalid(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why)
}

/// What an error was about.
pub(crate) fn saying(doing: &str, e: &io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{doing}: {e}"))
}

pub(crate) fn changed(p: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("{} isn't the file it was", p.display()))
}

fn real_one(p: &Path) -> io::Result<PathBuf> {
    if !p.is_absolute() {
        return Err(invalid(format!("{} isn't a full path", p.display())));
    }
    let r = p.canonicalize().map_err(|e| saying(&p.display().to_string(), &e))?;
    if r == Path::new("/") {
        return Err(invalid("a sandbox can't be given the whole computer".into()));
    }
    Ok(r)
}

/// A room's own folder, only for the programs in it: their temporary folder, their home and where
/// they make the socket the host opens. It goes with the room.
#[derive(Debug)]
pub(crate) struct Own(PathBuf);

impl Own {
    fn new() -> io::Result<Self> {
        let all = std::env::temp_dir().canonicalize()?;
        for _ in 0..16 {
            let mut h = RandomState::new().build_hasher();
            h.write_u32(std::process::id());
            let at = all.join(format!("witty-{:08x}", h.finish() as u32));
            match std::fs::DirBuilder::new().mode(0o700).create(&at) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(saying("making its temporary folder", &e)),
                Ok(()) => {
                    let own = Self(at);
                    for d in ["tmp", "home", "run", "shm"] {
                        std::fs::create_dir(own.0.join(d))?;
                    }
                    return Ok(own);
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "no name was free for its temporary folder"))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0); // the system clears its temporary folder too
    }
}

/// Where the programs of one sandbox run together. See [`Sandbox::room`]. When the last of the room
/// and its programs' [`Sandboxed`] is dropped, everything in it ends.
#[derive(Debug, Clone)]
pub struct Room(Arc<Held>);

// The fields are dropped in this order, once `drop` has ended the programs.
#[derive(Debug)]
struct Held {
    sandbox: Sandbox,
    most: u32,
    programs: Mutex<Vec<Arc<Program>>>,
    /// The most its programs were seen to hold together.
    seen: AtomicU64,
    /// What it was ended for by the one who watches it.
    over: OnceLock<Over>,
    /// `None` when nothing it uses is limited but its memory.
    watch: Option<Mutex<Watch>>,
    /// How many looks in a row the system didn't say what a program of it uses.
    unseen: AtomicU32,
    place: system::Place,
    own: Own,
}

/// Everything a system needs to start one program.
pub(crate) struct Start<'a> {
    pub(crate) sandbox: &'a Sandbox,
    pub(crate) granted: Granted,
    pub(crate) place: &'a system::Place,
    /// The room's own folder.
    pub(crate) own: &'a Path,
    pub(crate) program: &'a Path,
    pub(crate) args: &'a [OsString],
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) dir: &'a Path,
    pub(crate) stdio: Stdio,
}

impl Start<'_> {
    /// Gives a command its environment and its standard handles.
    pub(crate) fn dress(&mut self, c: &mut Command) {
        let null = |f: Option<OwnedFd>| f.map_or_else(std::process::Stdio::null, Into::into);
        let io = std::mem::take(&mut self.stdio);
        c.env_clear().envs(self.env.drain(..)).stdin(null(io.stdin)).stdout(null(io.stdout)).stderr(null(io.stderr));
    }
}

impl Room {
    /// Starts a program in the sandbox. It must be in a folder or be a file it may
    /// [read](Sandbox::read). It waits for [`starting`], so don't hold that here.
    ///
    /// `TMPDIR` and `HOME` are always the room's own, whatever the launch says.
    pub fn spawn(&self, launch: &Launch, stdio: Stdio) -> io::Result<Sandboxed> {
        let held = &self.0;
        let granted = Granted::of(&held.sandbox)?;
        let program = real_one(&launch.program)?;
        if !granted.runs(&program) {
            let e = format!("{} isn't in a folder its sandbox may run programs from", launch.program.display());
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, e));
        }
        let own = |d: &str| held.own.path().join(d).into_os_string();
        let ours = [("TMPDIR", "tmp"), ("TMP", "tmp"), ("TEMP", "tmp"), ("HOME", "home")];
        let mut env: Vec<_> = launch.env.iter().filter(|(k, _)| !ours.iter().any(|(o, _)| k == OsStr::new(o))).cloned().collect();
        env.extend(ours.map(|(k, d)| (k.into(), own(d))));
        if let (Some(h), Some(at)) = (&held.sandbox.home, env.iter_mut().find(|(k, _)| k == "HOME")) {
            at.1 = h.clone().into_os_string();
        }
        let (launch, dir) = (launch.clone(), launch.dir.clone().or_else(|| program.parent().map(Into::into)).unwrap_or_default());

        let _alone = starting();
        if !held.sandbox.programs && self.running().len() >= held.most as usize {
            return Err(io::Error::new(io::ErrorKind::QuotaExceeded, format!("there is room for {} programs", held.most)));
        }
        let (tell, told) = mpsc::sync_channel(1);
        let keep = self.0.clone();
        let life = move || {
            let start = Start {
                sandbox: &keep.sandbox,
                granted,
                place: &keep.place,
                own: keep.own.path(),
                program: &program,
                args: &launch.args,
                env,
                dir: &dir,
                stdio,
            };
            let begun = system::start(start).map(|pid| Arc::new(Program { pid, end: Mutex::default(), over: Condvar::new() }));
            let program = begun.as_ref().ok().cloned();
            if let Some(p) = &program {
                lock(&keep.programs).push(p.clone());
            }
            let room = Arc::downgrade(&keep);
            // Whoever asked still has the room, so it doesn't end here, on the thread it waits for.
            drop(keep);
            let _ = tell.send(begun);
            if let Some(p) = program {
                p.outlive(&room);
            }
        };
        std::thread::Builder::new().name("witty-sandbox".into()).stack_size(256 << 10).spawn(life)?;
        let program = told.recv().map_err(|_| io::Error::other("the thread that starts it is gone"))??;
        Ok(Sandboxed { program, held: self.0.clone() })
    }

    /// The path of a local socket called `name` that a program in this room makes and the host
    /// opens. It is the same for both, and no other sandbox can reach it.
    pub fn socket(&self, name: &str) -> PathBuf {
        self.0.own.path().join("run").join(name)
    }

    /// Whether it was ended for the memory it held, as far as that can be seen.
    pub fn over_memory(&self) -> bool {
        let Some(most) = self.0.sandbox.memory else { return false };
        self.0.place.over() || self.0.seen.load(Ordering::Relaxed) > most
    }

    /// Which limit it was ended for, as far as that can be seen.
    pub fn over(&self) -> Option<Over> {
        self.0.over.get().copied().or_else(|| self.over_memory().then_some(Over::Memory)).or_else(|| {
            // The system ended a program for all the time it had. Which signal it is ended with depends.
            let most = self.0.sandbox.processor_time?;
            let spent = |p: &Arc<Program>| {
                let end = lock(&p.end);
                end.status.is_some_and(|s| s > 128) && end.time >= most
            };
            lock(&self.0.programs).iter().any(spent).then_some(Over::Processor)
        })
    }

    /// Ends everything in it now.
    pub fn kill(&self) -> io::Result<()> {
        self.0.kill();
        Ok(())
    }

    /// The processes in it now: those the host started, and what they started.
    pub fn members(&self) -> io::Result<Vec<u32>> {
        self.0.members()
    }

    fn running(&self) -> Vec<i32> {
        self.0.running()
    }
}

impl Held {
    /// Those the host started that haven't ended.
    fn running(&self) -> Vec<i32> {
        lock(&self.programs).iter().filter(|p| lock(&p.end).status.is_none()).map(|p| p.pid).collect()
    }

    fn members(&self) -> io::Result<Vec<u32>> {
        self.place.members(&self.running())
    }

    /// Looks at what it uses, and ends it when that is too much. It is done by the thread of one of its
    /// programs, and by no other at that moment.
    fn look(&self) {
        let Some(mut watch) = self.watch.as_ref().and_then(|w| w.try_lock().ok()) else { return };
        // One that ends just now is no longer there to ask.
        let Ok(all) = self.members() else { return };
        let used: Vec<_> = all.into_iter().filter_map(|p| Some((p, system::used(p)?))).collect();
        // One that can't be measured can't be held to anything either, so it isn't left to run. One that
        // ends at this moment is measured no more and isn't meant.
        let seen = self.running().iter().all(|p| used.iter().any(|(q, _)| *q == *p as u32));
        if seen {
            self.unseen.store(0, Ordering::Relaxed);
        } else if self.unseen.fetch_add(1, Ordering::Relaxed) >= 8 {
            return self.kill();
        }
        if let Some(over) = watch.look(Instant::now(), &used) {
            let _ = self.over.set(over);
            drop(watch);
            self.kill();
        }
    }

    fn kill(&self) {
        let all: Vec<_> = lock(&self.programs).clone();
        self.place.kill(&self.running());
        for p in &all {
            p.kill();
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.kill();
        // Its folder can only go once nothing writes there. A killed program ends at once, unless
        // the system itself holds it up, and that is no reason to hold up the host.
        let until = Instant::now() + Duration::from_secs(2);
        for p in lock(&self.programs).iter() {
            p.wait(Some(until.saturating_duration_since(Instant::now())));
        }
    }
}

type Hears = Box<dyn FnOnce() + Send>;

/// A process the host started.
struct Program {
    pid: i32,
    end: Mutex<End>,
    over: Condvar,
}

#[derive(Default)]
struct End {
    status: Option<u32>,
    peak: u64,
    /// The processor time it had.
    time: Duration,
    hears: Option<Hears>,
}

impl std::fmt::Debug for Program {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Program").field("pid", &self.pid).finish_non_exhaustive()
    }
}

/// How often a sandbox is measured where the system itself doesn't hold it to its memory.
const MEASURE: Duration = Duration::from_millis(100);

impl Program {
    /// Waits until it has ended, and tells who asked. Its number stays its own until then: it is
    /// given back with `end` held, and nothing is sent to it without looking there first.
    fn outlive(&self, room: &Weak<Held>) {
        let (memory, uses) =
            room.upgrade().map_or((false, false), |h| (h.sandbox.memory.is_some() && h.place.watches(), h.watch.is_some()));
        let watched = memory || uses;
        let mut looked = Instant::now();
        loop {
            // SAFETY: an all-zero siginfo_t is valid, for waitid to fill in.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let how = libc::WEXITED | libc::WNOWAIT | if watched { libc::WNOHANG } else { 0 };
            // SAFETY: info is ours to write; WNOWAIT leaves the process to be waited for below.
            let r = unsafe { libc::waitid(libc::P_PID, self.pid as libc::id_t, &mut info, how) };
            if r == -1 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            // SAFETY: waitid succeeded, so the number is set: 0 when WNOHANG found it still running.
            if !watched || r == -1 || unsafe { info.si_pid() } != 0 {
                break;
            }
            if uses
                && looked.elapsed() >= LOOK
                && let Some(h) = room.upgrade()
            {
                looked = Instant::now();
                h.look();
            }
            if memory
                && let Some(h) = room.upgrade()
                && let (Some(most), Ok(all)) = (h.sandbox.memory, h.members())
            {
                let now = all.iter().map(|p| system::memory(*p).0).sum::<u64>();
                h.seen.fetch_max(now, Ordering::Relaxed);
                if now > most {
                    h.kill();
                }
            }
            std::thread::sleep(if memory { MEASURE } else { LOOK });
        }
        let mut end = lock(&self.end);
        // What it left running goes with it, while the number of its group is still its own.
        // SAFETY: it takes no pointers.
        unsafe { libc::kill(-self.pid, libc::SIGKILL) };
        let mut status = 0;
        // SAFETY: an all-zero rusage is valid, for wait4 to fill in.
        let mut used: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: both are ours to write. The process is our child and has ended, so this gives its
        // number back at once.
        let r = unsafe { libc::wait4(self.pid, &mut status, 0, &mut used) };
        end.status = Some(match r {
            -1 => 255, // something else in the host waited for it
            _ if libc::WIFEXITED(status) => libc::WEXITSTATUS(status) as u32,
            _ => 128 + libc::WTERMSIG(status) as u32,
        });
        let unit = if cfg!(target_os = "macos") { 1 } else { 1024 };
        end.peak = used.ru_maxrss.max(0) as u64 * unit;
        let time = |t: libc::timeval| Duration::from_micros(t.tv_sec.max(0) as u64 * 1_000_000 + t.tv_usec.max(0) as u64);
        end.time = time(used.ru_utime) + time(used.ru_stime);
        let hears = end.hears.take();
        drop(end);
        self.over.notify_all();
        if let Some(f) = hears {
            f();
        }
    }

    fn wait(&self, within: Option<Duration>) -> Option<u32> {
        let end = lock(&self.end);
        let going = |e: &mut End| e.status.is_none();
        match within {
            None => self.over.wait_while(end, going).unwrap_or_else(PoisonError::into_inner).status,
            Some(d) => self.over.wait_timeout_while(end, d, going).unwrap_or_else(PoisonError::into_inner).0.status,
        }
    }

    fn kill(&self) {
        let end = lock(&self.end);
        if end.status.is_none() {
            // SAFETY: they take no pointers. It hasn't been waited for, so the number is still its
            // own, and it leads the group of that number.
            unsafe {
                libc::kill(-self.pid, libc::SIGKILL);
                libc::kill(self.pid, libc::SIGKILL);
            }
        }
    }
}

/// A program running in a sandbox. When it is dropped, with the [`Room`] the program is in, the
/// program ends.
#[derive(Debug)]
pub struct Sandboxed {
    program: Arc<Program>,
    held: Arc<Held>,
}

impl Drop for Sandboxed {
    fn drop(&mut self) {
        // Nobody hears of it any more.
        drop(lock(&self.program.end).hears.take());
    }
}

impl Sandboxed {
    /// Its process id.
    pub fn pid(&self) -> u32 {
        self.program.pid as u32
    }

    /// Waits for it to end, for at most `within` (`None`: as long as it takes). Its exit code, 128
    /// and the signal's number when a signal ended it, or `None` if it's still running. Blocks, so
    /// call it from a blocking task.
    pub fn wait(&self, within: Option<Duration>) -> io::Result<Option<u32>> {
        Ok(self.program.wait(within))
    }

    /// Calls `f` once, when it has ended, from the thread that waited for it. `f` must be quick, and
    /// must not drop this.
    pub fn when_ended(&mut self, f: impl FnOnce() + Send + 'static) -> io::Result<()> {
        let mut end = lock(&self.program.end);
        if end.status.is_none() {
            end.hears = Some(Box::new(f));
            return Ok(());
        }
        drop(end);
        f();
        Ok(())
    }

    /// Ends it now, with everything in its room.
    pub fn kill(&self) -> io::Result<()> {
        self.held.kill();
        Ok(())
    }

    /// The most memory its room has held, in bytes. Without a cgroup this is the most each of its
    /// programs held, added up.
    pub fn peak_memory(&self) -> io::Result<u64> {
        if let Some(most) = self.held.place.peak() {
            return Ok(most);
        }
        let ended: u64 = lock(&self.held.programs).iter().map(|p| lock(&p.end).peak).sum();
        let each = ended + self.held.members()?.iter().map(|p| system::memory(*p).1).sum::<u64>();
        Ok(each.max(self.held.seen.load(Ordering::Relaxed)))
    }
}

/// Marks every file but the standard ones to be closed when the program starts. Only for between
/// fork and exec: it makes system calls and nothing else.
pub(crate) fn close_rest() {
    #[cfg(target_os = "linux")]
    {
        const CLOEXEC: libc::c_uint = 4; // CLOSE_RANGE_CLOEXEC
        // SAFETY: it takes no pointers, and closes nothing yet.
        if unsafe { libc::syscall(libc::SYS_close_range, 3 as libc::c_uint, libc::c_uint::MAX, CLOEXEC) } == 0 {
            return;
        }
    }
    let mut most = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: most is ours to write.
    unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut most) };
    // Nothing can be open past the limit. One without an end is taken as the most macOS gives.
    for fd in 3..most.rlim_cur.clamp(256, 1 << 20) as i32 {
        // SAFETY: it takes no pointers; a number that isn't open only gives an error.
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}

/// Gives every signal its usual meaning again. For between fork and exec.
pub(crate) fn usual_signals() {
    for s in 1..32 {
        // SAFETY: the usual handling is valid for each signal; those that can't be set give an error.
        unsafe { libc::signal(s, libc::SIG_DFL) };
    }
}

/// Sets a limit it can't raise again, no higher than it is. For between fork and exec.
pub(crate) fn limit(what: Resource, most: u64) -> io::Result<()> {
    let mut now = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: now is ours to write.
    if unsafe { libc::getrlimit(what, &mut now) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let most = now.rlim_max.min(most as libc::rlim_t);
    let new = libc::rlimit { rlim_cur: most, rlim_max: most };
    // SAFETY: new is a valid limit.
    if unsafe { libc::setrlimit(what, &new) } == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Sets how many seconds of the processor's time it may have. At the end it gets a signal that says so,
/// and is ended a little later if it didn't heed that. For between fork and exec.
pub(crate) fn limit_time(seconds: u64) -> io::Result<()> {
    limit(libc::RLIMIT_CPU, seconds + 5)?;
    let mut now = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: now is ours to write.
    if unsafe { libc::getrlimit(libc::RLIMIT_CPU, &mut now) } == -1 {
        return Err(io::Error::last_os_error());
    }
    now.rlim_cur = now.rlim_max.min(seconds as libc::rlim_t);
    // SAFETY: now is a valid limit.
    if unsafe { libc::setrlimit(libc::RLIMIT_CPU, &now) } == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub(crate) type Resource = libc::__rlimit_resource_t;
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub(crate) type Resource = libc::c_int;

/// How many files each program may have open.
pub(crate) const FILES: u64 = 8192;
