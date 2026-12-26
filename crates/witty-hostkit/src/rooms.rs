// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rooms: a module's own program, started by the host in a sandbox that is closed all round. The
//! program reads the files the start names, may write one folder of the module's data, and has one
//! two-way channel to the module, which is its standard input and output. It has no network, no local
//! sockets, no sound, no input devices and no token of the host's, and it can't start or become any
//! other program.
//!
//! A host has one [`Rooms`]. It answers `getRoomSupport` with [`Rooms::support`], `startRoom` with
//! [`Rooms::start`] and `stopRoom` with [`Rooms::stop`]; it calls [`Rooms::end`] when a module stops,
//! is updated or removed, or may no longer have rooms; and it hands on what it hears of as
//! `room.ended`. Whether the module may have rooms at all, and may read an item, is the host's to say.
//!
//! A room has no exceptions: where the system lacks a part of the sandbox, nothing starts.

use crate::{
    contained::{begin, listen, listen_own},
    process::{bundled_dir, platform},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, VecDeque},
    ffi::OsString,
    fmt,
    fs::File,
    future::Future,
    io::{self, Read, Seek},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    sync::{Notify, oneshot},
};
use witty_api::{
    Problem,
    host::{RoomEnded, RoomEndedWhy, RoomRead, RoomStart, RoomStarted, RoomSupport, RoomSupportMemory},
};
use witty_manifest::Room as Allowed;
use witty_sandbox::{MemoryHeld, Over, Room, Sandbox, memory_held};

/// How long the module has to open the channel.
const OPEN_WITHIN: Duration = Duration::from_secs(10);
/// How long a program has to end by itself once it is asked to.
const END_WITHIN: Duration = Duration::from_secs(5);
/// The threads and the cores of a room whose manifest says nothing of them.
const THREADS: u32 = 512;
const CORES: f64 = 8.0;
/// For how long it may keep its cores busy: a minute, so that no burst ends a room.
const BUSY: Duration = Duration::from_secs(60);
/// The share of this computer that even a room that may have all of it leaves for the rest.
const SHARE: f64 = 0.9;
/// How much of its error stream is kept.
const LOG: usize = 64 << 10;
const MOST_READ: usize = 64;
const MOST_ARGS: usize = 64;
const MOST_ARG: usize = 4 << 10;
/// Windows says who may open a file on the file itself, and a file of the owner's is only changed
/// that way when it is too big to copy.
#[cfg(windows)]
const COPIED: u64 = 1 << 30;

type Ended = Arc<dyn Fn(&str, RoomEnded) + Send + Sync>;

/// Whose room it is, and what the module itself has.
#[derive(Debug, Clone)]
pub struct Owner {
    /// The module's id.
    pub module: String,
    /// `rooms` of its witty.json.
    pub rooms: BTreeMap<String, Allowed>,
    /// The folder its package is in.
    pub package: PathBuf,
    /// Its data folder.
    pub data: PathBuf,
    /// The sandbox its process is in, which is let open the channel. `None` when it isn't in one.
    pub sandbox: Option<Sandbox>,
}

/// Where the host keeps what a start names. It answers only for what this module may have.
pub trait Find: Sync {
    /// The path of an item's file, when the module may read the item's media.
    fn item(&self, item: &str, file: i64) -> impl Future<Output = Result<PathBuf, Problem>> + Send;
    /// Where a file of native.json is that was accepted, and the SHA-256 the list says it has.
    fn native(&self, name: &str) -> impl Future<Output = Result<(PathBuf, [u8; 32]), Problem>> + Send;
}

/// Every room of a host.
#[derive(Clone)]
pub struct Rooms(Arc<All>);

struct All {
    dir: PathBuf,
    ended: Ended,
    live: Mutex<BTreeMap<String, Live>>,
}

/// A room that runs or is being made.
struct Live {
    is: Running,
    asked: Arc<Asked>,
}

/// A room, as an administrator may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// The id of the module it is of.
    pub module: String,
    /// Its name in witty.json.
    pub room: String,
    /// Its own id.
    pub id: String,
    /// When it was asked for.
    pub since: std::time::SystemTime,
    /// The most memory it may use, in bytes.
    pub memory: u64,
    /// How long it may run, in seconds.
    pub seconds: u64,
    /// Whether it has the graphics card.
    pub gpu: bool,
    /// Whether it may make code as it runs.
    pub jit: bool,
}

/// What was asked of a room from outside it.
#[derive(Default)]
struct Asked {
    why: Mutex<Option<RoomEndedWhy>>,
    now: Notify,
}

impl Asked {
    fn end(&self, why: RoomEndedWhy) {
        lock(&self.why).get_or_insert(why);
        self.now.notify_one();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl fmt::Debug for Rooms {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rooms").field("dir", &self.0.dir).field("live", &lock(&self.0.live).len()).finish_non_exhaustive()
    }
}

fn cannot(why: impl Into<String>) -> Problem {
    Problem::new(501, "WM4066", "This system can't close a room", why)
        .fix("Do without what the detail names, or run the server on a system that has it.")
}

fn refused(what: &str, why: impl fmt::Display) -> Problem {
    Problem::new(403, "WM4067", "A room can't have that file", format!("{what}: {why}"))
}

fn beyond(status: u16, why: impl Into<String>) -> Problem {
    Problem::new(status, "WM4068", "More than the manifest says", why).fix("Ask for no more than the manifest says, or stop a room first.")
}

fn broke(why: impl fmt::Display) -> Problem {
    Problem::new(500, "WM5001", "The process didn't start", why.to_string())
}

/// The sandbox of every room, before it is given anything.
fn closed(name: &str) -> Sandbox {
    Sandbox::new(name).alone(true).makes_code(false).reads_settings(false)
}

impl Rooms {
    /// The rooms of a host. `dir` is a folder of the host's own that no module may write; the
    /// channels are made in it, so keep its path short. `ended` hears of each room that ended, and
    /// whose it was.
    ///
    /// # Errors
    /// The folder can't be made, or what an earlier run left there can't be cleared away.
    #[allow(clippy::type_complexity)] // Said in full: the short name is private.
    pub fn new(dir: PathBuf, ended: Arc<dyn Fn(&str, RoomEnded) + Send + Sync>) -> io::Result<Self> {
        make_private(&dir)?;
        let dir = plain(dir.canonicalize()?);
        for e in std::fs::read_dir(&dir)?.flatten() {
            // Only what rooms make here: a stage each, and a folder of channels for each module.
            if e.file_name().to_string_lossy().starts_with("s-") {
                std::fs::remove_dir_all(e.path())?;
            }
        }
        Ok(Self(Arc::new(All { dir, ended, live: Mutex::default() })))
    }

    /// The folder a module's channels are in. It is there once this was called. On Linux and macOS
    /// the module's own sandbox has to be given it, to open what is in it; Windows needs nothing.
    ///
    /// # Errors
    /// The folder can't be made.
    pub fn folder(&self, module: &str) -> io::Result<PathBuf> {
        let h = Sha256::digest(module.as_bytes());
        let at = self.0.dir.join(format!("m-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}", h[0], h[1], h[2], h[3], h[4], h[5]));
        make_private(&at)?;
        Ok(at)
    }

    /// What this system can do for a room.
    pub fn support(&self) -> RoomSupport {
        let s = closed("any").memory(1 << 30);
        let missing: Vec<String> = s.refused().into_iter().map(|l| format!("On this system, {}.", l.missing())).collect();
        RoomSupport {
            available: missing.is_empty(),
            missing,
            memory: match memory_held() {
                MemoryHeld::Enforced => RoomSupportMemory::Enforced,
                MemoryHeld::Measured => RoomSupportMemory::Measured,
            },
            shared_memory: s.own_shared_memory(),
        }
    }

    /// Starts a program of the module's in a room.
    ///
    /// # Errors
    /// The system can't close a room (WM4066), a file is refused (WM4067), the start asks for more
    /// than the manifest says (WM4068), or the program doesn't start (WM5001).
    pub async fn start(&self, owner: &Owner, find: &impl Find, start: RoomStart) -> Result<RoomStarted, Problem> {
        let allowed = owner.rooms.get(&start.room).ok_or_else(|| {
            Problem::new(404, "WM4068", "More than the manifest says", format!("rooms of witty.json has no {:?}", start.room))
        })?;
        let (memory, seconds) = within(allowed, &start)?;
        let uses = uses(allowed, &start)?;
        let support = self.support();
        if !support.available {
            return Err(cannot(support.missing.join(" ")));
        }
        if start.shared_memory == Some(true) && !support.shared_memory {
            return Err(cannot("Shared memory can't be kept from other programs here."));
        }

        // Its place among the module's rooms is taken before anything slow is done.
        let id = random().map_err(broke)?;
        let asked = Arc::new(Asked::default());
        {
            let mut live = lock(&self.0.live);
            let run = live.values().filter(|l| l.is.module == owner.module && l.is.room == start.room).count();
            let most = allowed.at_once.unwrap_or(1) as usize;
            if run >= most {
                return Err(beyond(429, format!("{run} of the room {:?} run already, and at most {most} may", start.room)));
            }
            let is = Running {
                module: owner.module.clone(),
                room: start.room.clone(),
                id: id.clone(),
                since: std::time::SystemTime::now(),
                memory,
                seconds,
                gpu: start.gpu == Some(true),
                jit: start.jit == Some(true),
            };
            live.insert(id.clone(), Live { is, asked: asked.clone() });
        }
        let place = Place { rooms: self.clone(), id };

        let mut asks = Vec::new();
        for r in &start.read {
            asks.push(source(r, find).await?);
        }
        let program = match (&allowed.program.package, &allowed.program.native) {
            (p, n) if n.is_empty() => Source::Package(p.clone()),
            (_, n) => {
                let (at, sha) = find.native(n).await?;
                Source::Native(n.clone(), at, sha)
            }
        };
        let plan = Plan {
            owner: owner.clone(),
            program,
            asks,
            write: start.write.as_ref().map(|w| w.data.clone()),
            home: start.home == Some(true),
            memory,
            uses,
            seconds,
            gpu: start.gpu == Some(true),
            jit: start.jit == Some(true),
            stage: self.0.dir.join(format!("s-{}", place.id)),
            name: format!("room-{}", place.id),
        };
        let made = tokio::task::spawn_blocking(move || plan.make()).await.map_err(broke)??;

        let folder = self.folder(&owner.module).map_err(broke)?;
        let address = witty_api::socket::address(&folder, &place.id);
        let address = if cfg!(windows) { format!(r"\\.\pipe\witty-room-{}", place.id) } else { address };
        let listener = match &owner.sandbox {
            Some(s) => listen(s, &address),
            None => listen_own(&address),
        }
        .map_err(broke)?;

        let mut command = vec![made.program.to_string_lossy().into_owned()];
        command.extend(start.args.iter().cloned());
        let begun = begin(&made.room, &command, None, environment(&made)).await.map_err(broke)?;
        let answer = RoomStarted {
            id: place.id.clone(),
            channel: address.clone(),
            read: made.read.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            write: made.write.as_ref().map(|p| p.to_string_lossy().into_owned()),
        };
        tokio::spawn(run(place, made, begun, listener, address, asked, Duration::from_secs(seconds)));
        Ok(answer)
    }

    /// Ends a room of this module's: its input ends, and the program is ended five seconds later if
    /// it hasn't by then.
    ///
    /// # Errors
    /// The module has no such room.
    pub fn stop(&self, module: &str, id: &str) -> Result<(), Problem> {
        match lock(&self.0.live).get(id).filter(|l| l.is.module == module) {
            Some(l) => {
                l.asked.end(RoomEndedWhy::Stopped);
                Ok(())
            }
            None => Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no room {id:?}"))),
        }
    }

    /// Ends every room of a module's, at once.
    pub fn end(&self, module: &str) {
        for l in lock(&self.0.live).values().filter(|l| l.is.module == module) {
            l.asked.end(RoomEndedWhy::Module);
        }
    }

    /// Ends every room, at once: for when the host stops.
    pub fn end_all(&self) {
        for l in lock(&self.0.live).values() {
            l.asked.end(RoomEndedWhy::Module);
        }
    }

    /// The rooms there are now, for an administrator's view.
    pub fn list(&self) -> Vec<Running> {
        lock(&self.0.live).values().map(|l| l.is.clone()).collect()
    }
}

/// A room's place among those that run. It is free again when this is dropped.
struct Place {
    rooms: Rooms,
    id: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        lock(&self.rooms.0.live).remove(&self.id);
    }
}

/// Checks a start against the manifest: its memory in bytes, and its seconds.
fn within(a: &Allowed, s: &RoomStart) -> Result<(u64, u64), Problem> {
    let amount = |asked: Option<i64>, most: u64, what: &str| match asked {
        None => Ok(most),
        Some(n) => match u64::try_from(n) {
            Ok(n) if (1..=most).contains(&n) => Ok(n),
            _ => Err(beyond(400, format!("{what} is {n}, and may be 1 to {most}"))),
        },
    };
    let memory = amount(s.memory_mb, a.memory_mb, "memoryMb")? << 20;
    let seconds = amount(s.seconds, a.seconds, "seconds")?;
    for (asked, may, what) in [(s.gpu, a.gpu, "gpu"), (s.jit, a.jit, "jit"), (s.shared_memory, a.shared_memory, "sharedMemory")] {
        if asked == Some(true) && !may {
            return Err(beyond(400, format!("the manifest doesn't give this room {what}")));
        }
    }
    if s.home == Some(true) && s.write.is_none() {
        return Err(Problem::new(400, "WM4067", "A room can't have that file", "home needs write: it is that folder"));
    }
    if s.read.len() > MOST_READ {
        return Err(beyond(400, format!("read has {} entries, and may have {MOST_READ}", s.read.len())));
    }
    if s.args.len() > MOST_ARGS || s.args.iter().any(|a| a.len() > MOST_ARG || a.contains('\0')) {
        return Err(beyond(400, format!("args may be {MOST_ARGS}, each of {MOST_ARG} bytes and without a zero byte")));
    }
    Ok((memory, seconds))
}

/// How many cores a start may keep busy, and how many threads it may have.
fn uses(a: &Allowed, s: &RoomStart) -> Result<(f64, u32), Problem> {
    let (most, threads) = (a.cpu.unwrap_or(CORES), a.threads.unwrap_or(THREADS));
    let cpu = match s.cpu {
        Some(n) if !(n > 0.0 && n <= most) => return Err(beyond(400, format!("cpu is {n}, and may be up to {most}"))),
        n => n.unwrap_or(most),
    };
    let threads = match s.threads {
        None => threads,
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (1..=threads).contains(n))
            .ok_or_else(|| beyond(400, format!("threads is {n}, and may be 1 to {threads}")))?,
    };
    // Never all of the computer: one that spins on every core is over on any.
    let has = std::thread::available_parallelism().map_or(1, usize::from) as f64;
    Ok((cpu.min(has * SHARE), threads))
}

/// Something a room reads, before it is opened.
enum Source {
    /// What it was called, and its path.
    Item(String, PathBuf),
    Native(String, PathBuf, [u8; 32]),
    Data(String),
    Package(String),
}

async fn source(r: &RoomRead, find: &impl Find) -> Result<Source, Problem> {
    Ok(match (&r.item, &r.native, &r.data, &r.package) {
        (Some(i), None, None, None) => {
            let file = r.file.unwrap_or(0);
            Source::Item(format!("file {file} of item {i}"), find.item(i, file).await?)
        }
        _ if r.file.is_some() => return Err(refused("read", "file goes only with item")),
        (None, Some(n), None, None) => {
            let (at, sha) = find.native(n).await?;
            Source::Native(n.clone(), at, sha)
        }
        (None, None, Some(d), None) => Source::Data(d.clone()),
        (None, None, None, Some(p)) => Source::Package(p.clone()),
        _ => return Err(refused("read", "each entry has exactly one of item, native, data and package")),
    })
}

/// All that making a room takes, away from the runtime.
struct Plan {
    owner: Owner,
    program: Source,
    asks: Vec<Source>,
    write: Option<String>,
    home: bool,
    memory: u64,
    /// Its cores and its threads.
    uses: (f64, u32),
    seconds: u64,
    gpu: bool,
    jit: bool,
    stage: PathBuf,
    name: String,
}

/// A room that is ready for its program.
struct Made {
    room: Room,
    program: PathBuf,
    read: Vec<PathBuf>,
    write: Option<PathBuf>,
    home: bool,
    libraries: Option<PathBuf>,
    /// What to undo when it is over.
    _undo: Undo,
}

/// Takes back what a room was given, and removes the copies made for it.
struct Undo {
    #[cfg_attr(not(windows), allow(dead_code))]
    name: String,
    #[cfg_attr(not(windows), allow(dead_code))]
    given: Vec<PathBuf>,
    stage: PathBuf,
}

/// On Windows what a room may do is written on the files, by reading a list and writing it back: one
/// at a time.
static GRANTS: Mutex<()> = Mutex::new(());

impl Drop for Undo {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let _one = lock(&GRANTS);
            for p in &self.given {
                // The room's name is never used again, so what can't be taken back gives nobody anything.
                let _ = witty_sandbox::withdraw_exactly(&self.name, p);
            }
            let _ = witty_sandbox::remove(&self.name, &[]);
        }
        let _ = std::fs::remove_dir_all(&self.stage);
    }
}

impl Plan {
    fn make(self) -> Result<Made, Problem> {
        let data = plain(self.owner.data.canonicalize().map_err(broke)?);
        let package = plain(self.owner.package.canonicalize().map_err(broke)?);
        make_private(&self.stage).map_err(broke)?;
        let mut undo = Undo { name: self.name.clone(), given: Vec::new(), stage: self.stage.clone() };
        // Held open until the room has what it was given.
        let mut held: Vec<Opened> = Vec::new();
        let (cores, threads) = self.uses;
        // What it could have at most in all its time, for when nobody watches it any more.
        let in_all = Duration::from_secs_f64(cores * (self.seconds as f64 + BUSY.as_secs_f64())).max(Duration::from_secs(1));
        let mut sandbox = closed(&self.name)
            .memory(self.memory)
            .threads(threads)
            .processor(cores, BUSY)
            .processor_time(in_all)
            .draws(self.gpu)
            .makes_code(self.jit);

        let here = platform();
        let program = match &self.program {
            Source::Package(p) => {
                let exe = |p: String| if cfg!(windows) && !p.to_ascii_lowercase().ends_with(".exe") { p + ".exe" } else { p };
                let names = [p.clone(), format!("bin/{here}/{p}"), format!("bundled/{here}/{p}")];
                let found = names.into_iter().map(exe).find_map(|n| open_in(&package, &n).ok().filter(|o| !o.folder));
                found.ok_or_else(|| refused(p, format!("the package has no such program for {here}")))?
            }
            s => self.open(s, &data, &package)?,
        };
        let program = {
            let at = program.path.clone();
            sandbox = sandbox.read_exactly(&at, program.file.clone());
            held.push(program);
            at
        };
        let mut read = Vec::new();
        for s in &self.asks {
            let o = self.open(s, &data, &package)?;
            sandbox = sandbox.read_exactly(&o.path, o.file.clone());
            read.push(o.path.clone());
            held.push(o);
        }
        // The libraries the package brings for its programs.
        let libraries = bundled_dir(&package);
        let libraries = match open_in(&package, &format!("bundled/{here}")) {
            Ok(o) if o.folder => {
                sandbox = sandbox.read_exactly(&o.path, o.file.clone());
                held.push(o);
                Some(libraries)
            }
            _ => None,
        };
        let mut write = None;
        if let Some(w) = &self.write {
            let o = open_in(&data, w).map_err(|e| refused(w, e))?;
            if !o.folder {
                return Err(refused(w, "write is a folder"));
            }
            sandbox = sandbox.write_exactly(&o.path, o.file.clone());
            if self.home {
                sandbox = sandbox.home(&o.path);
            }
            write = Some(o.path.clone());
            held.push(o);
        }
        undo.given = held.iter().map(|o| o.path.clone()).collect();

        let lacks = sandbox.refused();
        if !lacks.is_empty() {
            let all: Vec<String> = lacks.into_iter().map(|l| format!("On this system, {}.", l.missing())).collect();
            return Err(cannot(all.join(" ")));
        }
        {
            let _one = lock(&GRANTS);
            sandbox.prepare().map_err(|e| refused("what it was given", e))?;
        }
        let room = sandbox.room(1).map_err(|e| if e.kind() == io::ErrorKind::Unsupported { cannot(e.to_string()) } else { broke(e) })?;
        Ok(Made { room, program, read, write, home: self.home, libraries, _undo: undo })
    }

    fn open(&self, s: &Source, data: &Path, package: &Path) -> Result<Opened, Problem> {
        match s {
            Source::Item(what, at) => {
                // The owner's own folders may be links.
                let real = plain(at.canonicalize().map_err(|_| refused(what, "it isn't there"))?);
                let o = open_way(&real).map_err(|_| refused(what, "it can't be opened"))?;
                self.item(what, o)
            }
            Source::Native(name, at, sha) => {
                let real = plain(at.canonicalize().map_err(|_| refused(name, "it isn't there"))?);
                let mut o = open_way(&real).map_err(|e| refused(name, e))?;
                if o.folder {
                    return Err(refused(name, "it isn't a file"));
                }
                if real.starts_with(data) {
                    // Where the module may write it could change after it was checked.
                    o = self.copy(&o, "native").map_err(|e| refused(name, e))?;
                }
                if hash(&o.file).map_err(|e| refused(name, e))? != *sha {
                    return Err(refused(name, "its bytes aren't those native.json lists"));
                }
                Ok(o)
            }
            Source::Data(d) => open_in(data, d).map_err(|e| refused(d, e)),
            Source::Package(p) => open_in(package, p).map_err(|e| refused(p, e)),
        }
    }

    /// A file of the owner's. Only Windows would write on it who may read it, so there it is copied.
    #[cfg(windows)]
    fn item(&self, what: &str, o: Opened) -> Result<Opened, Problem> {
        if o.folder || o.file.metadata().map_err(|e| refused(what, e))?.len() > COPIED {
            return Ok(o);
        }
        self.copy(&o, "items").map_err(|e| refused(what, e))
    }

    #[cfg(not(windows))]
    fn item(&self, _: &str, o: Opened) -> Result<Opened, Problem> {
        Ok(o)
    }

    /// A copy in the room's stage, which only the host writes. Files of one name keep it, so that
    /// those that name each other still find each other.
    fn copy(&self, o: &Opened, into: &str) -> io::Result<Opened> {
        let name = o.path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let mut folder = self.stage.join(into);
        for n in 0..MOST_READ {
            std::fs::create_dir_all(&folder)?;
            let at = folder.join(name);
            match File::create_new(&at) {
                Ok(mut to) => {
                    let mut from = &*o.file;
                    from.rewind()?;
                    io::copy(&mut from, &mut to)?;
                    drop(to);
                    #[cfg(unix)]
                    std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o500))?;
                    return open_way(&at);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => folder = self.stage.join(format!("{into}-{n}")),
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

/// A file or folder that was opened without following a link.
struct Opened {
    path: PathBuf,
    file: Arc<File>,
    folder: bool,
    /// The folders that lead there, which can't be moved on Windows while they are open.
    _way: Vec<File>,
}

/// Opens what a module calls by a path of its own: forward slashes, and nothing that leads out.
fn open_in(root: &Path, rel: &str) -> io::Result<Opened> {
    let odd = |c: char| c.is_control() || c == '\\' || cfg!(windows) && r#"<>:"|?*"#.contains(c);
    let part = |p: &str| !p.is_empty() && p != "." && p != ".." && !(cfg!(windows) && p.ends_with(['.', ' ']));
    if rel.contains(odd) || !rel.split('/').all(part) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it isn't a path inside the module's folder, with forward slashes"));
    }
    let path = rel.split('/').fold(root.to_owned(), |p, n| p.join(n));
    let o = open_way(&path)?;
    #[cfg(unix)]
    if !o.folder && std::os::unix::fs::MetadataExt::nlink(&o.file.metadata()?) > 1 {
        return Err(link());
    }
    Ok(o)
}

fn link() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "it is a link, or lies behind one")
}

/// Opens a full path, one step at a time, none of them a link.
#[cfg(unix)]
fn open_way(path: &Path) -> io::Result<Opened> {
    use rustix::fs::{CWD, Mode, OFlags, openat};
    use std::os::fd::OwnedFd;
    // Nothing waits here for a pipe that nobody writes to.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let mut at: OwnedFd = openat(CWD, "/", flags | OFlags::DIRECTORY, Mode::empty())?;
    let names: Vec<_> = path.components().filter_map(|c| if let Component::Normal(n) = c { Some(n) } else { None }).collect();
    let (last, way) = names.split_last().ok_or(io::ErrorKind::InvalidInput)?;
    let no_link = |e: rustix::io::Errno| if matches!(e, rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) { link() } else { e.into() };
    for n in way {
        // Of a folder on the way only that it is there may be known, which is all it takes.
        #[cfg(target_os = "linux")]
        let how = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::DIRECTORY;
        #[cfg(not(target_os = "linux"))]
        let how = flags | OFlags::DIRECTORY;
        at = openat(&at, *n, how, Mode::empty()).map_err(no_link)?;
    }
    let file = File::from(openat(&at, *last, flags, Mode::empty()).map_err(no_link)?);
    let m = file.metadata()?;
    if !m.is_dir() && !m.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "it is neither a file nor a folder"));
    }
    Ok(Opened { path: path.to_owned(), file: Arc::new(file), folder: m.is_dir(), _way: Vec::new() })
}

#[cfg(windows)]
fn open_way(path: &Path) -> io::Result<Opened> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const BACKUP_SEMANTICS: u32 = 0x0200_0000; // a folder opens only with it
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const REPARSE_POINT: u32 = 0x400;
    let open = |p: &Path, mine: bool| -> io::Result<File> {
        let mut o = std::fs::OpenOptions::new();
        // Shared to read and write and not to delete: it can't be moved or replaced meanwhile.
        o.share_mode(3).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT);
        if mine {
            o.read(true)
        } else {
            o.access_mode(0x80)
        }; // or only what it is (FILE_READ_ATTRIBUTES)
        let f = o.open(p)?;
        if f.metadata()?.file_attributes() & REPARSE_POINT != 0 { Err(link()) } else { Ok(f) }
    };
    let mut way: Vec<&Path> = path.ancestors().skip(1).filter(|p| p.components().any(|c| matches!(c, Component::Normal(_)))).collect();
    way.reverse();
    let way = way.into_iter().map(|p| open(p, false)).collect::<io::Result<Vec<_>>>()?;
    let file = open(path, true)?;
    let folder = file.metadata()?.is_dir();
    Ok(Opened { path: path.to_owned(), file: Arc::new(file), folder, _way: way })
}

fn hash(f: &File) -> io::Result<[u8; 32]> {
    let mut f = f;
    f.rewind()?;
    let (mut h, mut buf) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(h.finalize().into()),
            n => h.update(&buf[..n]),
        }
    }
}

/// Windows writes a real path as `\\?\C:\...`, which many programs don't take.
fn plain(p: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(s) = p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        return match s.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}").into(),
            None => s.into(),
        };
    }
    p
}

fn make_private(dir: &Path) -> io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

fn random() -> Result<String, String> {
    let mut b = [0_u8; 12];
    getrandom::fill(&mut b).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// Its whole environment: the same for every room, but for its folders.
#[allow(clippy::vec_init_then_push)] // What comes first depends on the system.
fn environment(m: &Made) -> Vec<(String, OsString)> {
    let mut env: Vec<(String, OsString)> = Vec::new();
    #[cfg(unix)]
    env.push(("LANG".into(), "C.UTF-8".into()));
    #[cfg(target_os = "linux")]
    if let Some(l) = &m.libraries {
        env.push(("LD_LIBRARY_PATH".into(), l.into()));
    }
    #[cfg(windows)]
    {
        for k in ["SystemRoot", "SystemDrive"] {
            env.extend(std::env::var_os(k).map(|v| (k.into(), v)));
        }
        // Never the host's own, which says whose account it is. Windows puts the AppContainer's in place of it.
        for k in ["TEMP", "TMP"] {
            env.extend(m.write.as_ref().map(|w| (k.into(), w.into())));
        }
        if let Some(l) = &m.libraries {
            env.push(("PATH".into(), l.into()));
        }
        if let Some(w) = m.write.as_ref().filter(|_| m.home) {
            env.extend(["HOME", "USERPROFILE", "APPDATA"].map(|k| (k.into(), w.into())));
        }
    }
    let _ = (&m.libraries, m.home);
    env
}

/// The end of a program's error stream.
async fn tail(mut from: impl AsyncRead + Unpin) -> String {
    let (mut kept, mut buf) = (VecDeque::with_capacity(LOG), vec![0; 8 << 10]);
    while let Ok(n @ 1..) = from.read(&mut buf).await {
        kept.extend(&buf[..n]);
        kept.drain(..kept.len().saturating_sub(LOG));
    }
    String::from_utf8_lossy(kept.make_contiguous()).into_owned()
}

type Begun = (witty_sandbox::Sandboxed, crate::contained::In, crate::contained::Out, crate::contained::Out);

/// Lives with a room until it has ended, and says how it did.
async fn run(
    place: Place,
    made: Made,
    (mut process, stdin, stdout, stderr): Begun,
    mut listener: witty_api::socket::Listener,
    address: String,
    asked: Arc<Asked>,
    most: Duration,
) {
    let (over, mut ends) = oneshot::channel();
    if process
        .when_ended(move || {
            let _ = over.send(());
        })
        .is_err()
    {
        asked.end(RoomEndedWhy::Crashed); // it can't be followed, so it isn't left alone either
    }
    let log = tokio::spawn(tail(stderr));

    // The channel. When it closes, the program's input ends; when the program's output ends, it closes.
    let closing = Arc::new(Notify::new());
    let (close, unopened) = (closing.clone(), asked.clone());
    let channel = tokio::spawn(async move {
        let opened = tokio::time::timeout(OPEN_WITHIN, axum::serve::Listener::accept(&mut listener)).await;
        drop(listener);
        if !cfg!(windows) {
            let _ = std::fs::remove_file(&address);
        }
        let Ok((stream, _)) = opened else { return unopened.end(RoomEndedWhy::Stopped) };
        let (mut hears, mut says) = tokio::io::split(stream);
        let (mut stdin, mut stdout) = (stdin, stdout);
        let inward = async {
            tokio::select! {
                _ = tokio::io::copy(&mut hears, &mut stdin) => {}
                () = close.notified() => {}
            }
            let _ = stdin.flush().await;
            drop(stdin);
        };
        let outward = async {
            let _ = tokio::io::copy(&mut stdout, &mut says).await;
            let _ = says.shutdown().await;
        };
        tokio::join!(inward, outward);
    });

    let mut gone = false;
    tokio::select! {
        _ = &mut ends => gone = true,
        () = tokio::time::sleep(most) => {
            lock(&asked.why).get_or_insert(RoomEndedWhy::Time);
        }
        () = asked.now.notified() => {
            if *lock(&asked.why) == Some(RoomEndedWhy::Stopped) {
                closing.notify_one();
                gone = tokio::time::timeout(END_WITHIN, &mut ends).await.is_ok();
            }
        }
    }
    // Also what it might have left behind.
    let _ = made.room.kill();
    closing.notify_one(); // nobody reads what the module still sends
    if !gone {
        let _ = tokio::time::timeout(END_WITHIN, &mut ends).await;
    }
    // Its last words are read to the end, unless something still holds the other end of the pipe.
    let log = tokio::time::timeout(Duration::from_secs(2), log).await.ok().and_then(Result::ok).unwrap_or_default();
    let mut channel = channel;
    if tokio::time::timeout(Duration::from_secs(2), &mut channel).await.is_err() {
        channel.abort();
    }
    let code = process.wait(Some(Duration::ZERO)).ok().flatten();
    let why = *lock(&asked.why);
    let ended = RoomEnded { id: place.id.clone(), why: how(why, code, made.room.over()), code: None, log };
    let ended = RoomEnded { code: (ended.why == RoomEndedWhy::Ended).then_some(code).flatten().map(i64::from), ..ended };
    let (module, tell) =
        (lock(&place.rooms.0.live).get(&place.id).map(|l| l.is.module.clone()).unwrap_or_default(), place.rooms.0.ended.clone());
    drop(process);
    let _ = tokio::task::spawn_blocking(move || drop(made)).await; // it waits for the system
    drop(place);
    tell(&module, ended);
}

/// Why a room ended: what was asked of it, or what its exit code says.
fn how(asked: Option<RoomEndedWhy>, code: Option<u32>, over: Option<Over>) -> RoomEndedWhy {
    let fault = match code {
        None => true,
        Some(c) if cfg!(windows) => c >= 0xC000_0000,
        Some(c) => c > 128,
    };
    match asked {
        Some(why) => why,
        None if over.is_some() && code != Some(0) => match over {
            Some(Over::Threads) => RoomEndedWhy::Threads,
            Some(Over::Processor) => RoomEndedWhy::Processor,
            _ => RoomEndedWhy::Memory,
        },
        None if fault => RoomEndedWhy::Crashed,
        None => RoomEndedWhy::Ended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed() -> Allowed {
        Allowed { memory_mb: 100, seconds: 60, jit: true, ..Allowed::default() }
    }

    #[test]
    fn a_start_asks_for_no_more_than_the_manifest_says() {
        let a = allowed();
        let s = |f: fn(&mut RoomStart)| {
            let mut s = RoomStart::default();
            f(&mut s);
            within(&a, &s).map_err(|p| p.code)
        };
        assert_eq!(s(|_| {}).unwrap(), (100 << 20, 60));
        assert_eq!(s(|s| (s.memory_mb, s.seconds, s.jit) = (Some(5), Some(7), Some(true))).unwrap(), (5 << 20, 7));
        for f in [
            (|s| s.memory_mb = Some(101)) as fn(&mut RoomStart),
            |s| s.memory_mb = Some(-1),
            |s| s.seconds = Some(0),
            |s| s.gpu = Some(true),
            |s| s.shared_memory = Some(true),
            |s| s.args = vec!["a\0b".into()],
            |s| s.read = vec![RoomRead::default(); MOST_READ + 1],
        ] {
            assert_eq!(s(f).unwrap_err(), "WM4068");
        }
        assert_eq!(s(|s| s.home = Some(true)).unwrap_err(), "WM4067");
    }

    #[test]
    fn it_uses_what_the_manifest_says_and_never_the_whole_computer() {
        let has = std::thread::available_parallelism().map_or(1, usize::from) as f64;
        let start = |cpu, threads| RoomStart { cpu, threads, ..RoomStart::default() };
        assert_eq!(uses(&allowed(), &start(None, None)).unwrap(), (CORES.min(has * SHARE), THREADS));
        let a = Allowed { cpu: Some(0.5), threads: Some(20), ..allowed() };
        assert_eq!(uses(&a, &start(None, None)).unwrap(), (0.5, 20));
        assert_eq!(uses(&a, &start(Some(0.2), Some(7))).unwrap(), (0.2, 7));
        for (cpu, threads) in [(Some(0.6), None), (Some(0.0), None), (Some(f64::NAN), None), (None, Some(21)), (None, Some(0))] {
            assert_eq!(uses(&a, &start(cpu, threads)).unwrap_err().code, "WM4068", "{cpu:?} {threads:?}");
        }
    }

    #[test]
    fn a_path_stays_in_its_folder() {
        let d = tempfile::tempdir().unwrap();
        let root = plain(d.path().canonicalize().unwrap());
        std::fs::create_dir(root.join("in")).unwrap();
        std::fs::write(root.join("in/a"), "x").unwrap();
        assert!(!open_in(&root, "in/a").unwrap().folder);
        assert!(open_in(&root, "in").unwrap().folder);
        for bad in ["", "/etc", "../x", "in/../in/a", "in//a", "in/./a", "in\\a", "in/a\0", "in/none"] {
            assert!(open_in(&root, bad).is_err(), "{bad:?}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("in"), root.join("way")).unwrap();
            std::os::unix::fs::symlink(root.join("in/a"), root.join("in/b")).unwrap();
            for bad in ["way", "way/a", "in/b"] {
                assert!(open_in(&root, bad).is_err(), "{bad:?}");
            }
            std::fs::hard_link(root.join("in/a"), root.join("in/c")).unwrap();
            assert!(open_in(&root, "in/c").is_err(), "a second name of a file");
        }
    }

    #[test]
    fn why_it_ended_is_said() {
        use RoomEndedWhy::*;
        let fault = if cfg!(windows) { 0xC000_0005 } else { 139 };
        assert_eq!(how(Some(Stopped), Some(0), None), Stopped);
        assert_eq!(how(None, Some(3), None), Ended);
        assert_eq!(how(None, Some(fault), None), Crashed);
        assert_eq!(how(None, Some(fault), Some(Over::Memory)), Memory);
        assert_eq!(how(None, Some(fault), Some(Over::Processor)), Processor);
        assert_eq!(how(None, Some(1), Some(Over::Threads)), Threads);
        assert_eq!(how(None, Some(0), Some(Over::Memory)), Ended);
    }
}
