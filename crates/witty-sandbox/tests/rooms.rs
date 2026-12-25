// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `witty_hostkit::rooms`, with the probe as the module's program: what a start gives it, and that
//! it gets nothing else. What the probe tries in a room works outside one.

#![cfg(any(windows, target_os = "linux", target_os = "macos"))]

use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    net::TcpListener,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
};
use witty_api::{
    Problem,
    host::{RoomEnded, RoomEndedWhy, RoomRead, RoomStart, RoomStarted, RoomWrite},
    socket::{Stream, connect},
};
use witty_hostkit::rooms::{Find, Owner, Rooms};
use witty_manifest::{Room, RoomProgram};

const PROBE: &str = env!("CARGO_BIN_EXE_witty-sandbox-probe");

struct Host {
    rooms: Rooms,
    owner: Owner,
    ended: mpsc::UnboundedReceiver<(String, RoomEnded)>,
    root: PathBuf,
    _d: tempfile::TempDir,
}

struct Library(PathBuf);

impl Find for Library {
    async fn item(&self, item: &str, file: i64) -> Result<PathBuf, Problem> {
        if item != "mine" {
            Err(Problem::new(404, "WM4001", "It isn't there", item))
        } else {
            Ok(self.0.join(format!("library/{file}.bin")))
        }
    }

    async fn native(&self, name: &str) -> Result<(PathBuf, [u8; 32]), Problem> {
        Ok((self.0.join("data/native").join(name), Sha256::digest(b"native").into()))
    }
}

fn program(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.into() }
}

/// A module with the probe in its package, and a host. `None` where the system can't close a room,
/// when the tests are told to go without.
fn host() -> Option<Host> {
    let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
    let d = tempfile::Builder::new().prefix("rooms-").tempdir_in(base).unwrap();
    let root = d.path().canonicalize().unwrap();
    let root = root.to_str().unwrap().trim_start_matches(r"\\?\").into();
    let bin = Path::new(&root).join("package/bin").join(witty_hostkit::process::platform());
    let root: PathBuf = root;
    for f in ["library", "data/native", "data/saves", "data/other", "package/tables"] {
        std::fs::create_dir_all(root.join(f)).unwrap();
    }
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(PROBE, bin.join(program("probe"))).unwrap();
    std::fs::copy(PROBE, root.join("package/tables/other")).unwrap();
    for (f, text) in [
        ("library/0.bin", "an item"),
        ("library/1.bin", "another file"),
        ("data/native/core", "native"),
        ("data/native/false", "changed"),
        ("data/save", "a save"),
        ("data/other/secret", "not given"),
        ("package/tables/a", "a table"),
        ("package/witty.json", "{}"),
    ] {
        std::fs::write(root.join(f), text).unwrap();
    }
    let (tell, ended) = mpsc::unbounded_channel();
    let rooms = Rooms::new(root.join("r"), Arc::new(move |m: &str, e| drop(tell.send((m.to_owned(), e))))).unwrap();
    let s = rooms.support();
    if !s.available && std::env::var_os("WITTY_TEST_WITHOUT").is_some() {
        eprintln!("no rooms here: {:?}", s.missing);
        return None;
    }
    assert!(s.available, "{:?}", s.missing);
    let room = |memory_mb, seconds, jit| Room {
        program: RoomProgram { package: "probe".into(), ..RoomProgram::default() },
        memory_mb,
        seconds,
        jit,
        ..Room::default()
    };
    let owner = Owner {
        module: "a.module".into(),
        rooms: BTreeMap::from([
            ("game".into(), room(256, 60, true)),
            ("short".into(), room(64, 2, false)),
            ("small".into(), Room { cpu: Some(0.05), threads: Some(24), ..room(64, 60, false) }),
        ]),
        package: root.join("package"),
        data: root.join("data"),
        sandbox: None,
    };
    Some(Host { rooms, owner, ended, root, _d: d })
}

fn talk(room: &str) -> RoomStart {
    RoomStart { room: room.into(), args: vec!["talk".into()], ..RoomStart::default() }
}

struct Channel(BufReader<Stream>);

impl Channel {
    async fn ask(&mut self, what: &str) -> String {
        self.0.write_all(format!("{what}\n").as_bytes()).await.unwrap();
        self.0.flush().await.unwrap();
        let mut said = String::new();
        tokio::time::timeout(Duration::from_secs(20), self.0.read_line(&mut said)).await.expect("it answers").unwrap();
        said.trim_end().to_owned()
    }

    #[track_caller]
    fn refused(said: &str, what: &str) {
        assert!(said.starts_with("no: "), "{what}: {said:?}");
    }
}

impl Host {
    async fn start(&self, s: RoomStart) -> Result<RoomStarted, Problem> {
        self.rooms.start(&self.owner, &Library(self.root.clone()), s).await
    }

    async fn open(&self, s: RoomStart) -> (RoomStarted, Channel) {
        let r = self.start(s).await.unwrap();
        let c = connect(&r.channel).await.unwrap();
        (r, Channel(BufReader::new(c)))
    }

    async fn end(&mut self, id: &str) -> RoomEnded {
        let (m, e) = tokio::time::timeout(Duration::from_secs(60), self.ended.recv()).await.expect("it ends").unwrap();
        assert_eq!((m.as_str(), e.id.as_str()), ("a.module", id));
        e
    }

    fn path(&self, p: &str) -> String {
        self.root.join(p).display().to_string()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_has_what_the_start_named_and_nothing_else() {
    let Some(mut h) = host() else { return };
    let read = vec![
        RoomRead { item: Some("mine".into()), file: Some(1), ..RoomRead::default() },
        RoomRead { native: Some("core".into()), ..RoomRead::default() },
        RoomRead { data: Some("save".into()), ..RoomRead::default() },
        RoomRead { package: Some("tables".into()), ..RoomRead::default() },
    ];
    let (r, mut c) = h.open(RoomStart { read, write: Some(RoomWrite { data: "saves".into() }), home: Some(true), ..talk("game") }).await;
    for (at, text) in r.read.iter().zip(["another file", "native", "a save"]) {
        assert_eq!(c.ask(&format!("text {at}")).await, text);
        Channel::refused(&c.ask(&format!("write {at}")).await, at);
    }
    assert_eq!(c.ask(&format!("text {}", Path::new(&r.read[3]).join("a").display())).await, "a table");
    let write = r.write.clone().unwrap();
    assert_eq!(c.ask(&format!("write {}", Path::new(&write).join("slot").display())).await, "out");
    assert_eq!(std::fs::read(h.root.join("data/saves/slot")).unwrap(), b"out", "it is the module's own folder");
    assert_eq!(c.ask("env HOME").await, write);

    // What it wasn't given: the rest of the module, of the library and of the computer.
    for p in ["data/other/secret", "data/native/false", "library/0.bin", "package/witty.json"] {
        assert!(std::fs::read(h.root.join(p)).is_ok());
        Channel::refused(&c.ask(&format!("read {}", h.path(p))).await, p);
    }
    for p in ["data/new", "data/saves/../new", "package/new"] {
        Channel::refused(&c.ask(&format!("write {}", h.path(p))).await, p);
    }
    let outside = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = outside.local_addr().unwrap();
    assert!(std::net::TcpStream::connect(at).is_ok());
    Channel::refused(&c.ask(&format!("connect {at}")).await, "the network");
    Channel::refused(&c.ask("code").await, "code of its own, which the start didn't ask for");
    #[cfg(unix)]
    {
        // Nothing but its channel, though it may write one folder and read another program.
        let own = Path::new(&write).join("way.sock").display().to_string();
        Channel::refused(&c.ask(&format!("serve {own}")).await, "a local socket of its own");
        assert!(!Path::new(&own).exists());
        let theirs = h.root.join("theirs.sock");
        let _l = std::os::unix::net::UnixListener::bind(&theirs).unwrap();
        Channel::refused(&c.ask(&format!("socket {}", theirs.display())).await, "another program's local socket");
        let other = Path::new(&r.read[3]).join("other").display().to_string();
        Channel::refused(&c.ask(&format!("run {other}")).await, "to become another program");
        Channel::refused(&c.ask(&format!("look {}", std::process::id())).await, "a look at the host");
        Channel::refused(&c.ask(&format!("signal {}", std::process::id())).await, "a signal to the host");
        Channel::refused(&c.ask(&format!("datagram {at}")).await, "a packet");
    }

    drop(c); // the channel closing ends the program's input
    let e = h.end(&r.id).await;
    assert_eq!((e.why, e.code, e.log.trim()), (RoomEndedWhy::Ended, Some(0), "its input ended"));
    assert!(h.rooms.list().is_empty());
    let left: Vec<_> =
        std::fs::read_dir(h.root.join("r")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("s-")).collect();
    assert!(left.is_empty(), "its stage is gone: {left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_reaches_out_is_refused() {
    let Some(h) = host() else { return };
    let data = |d: &str| RoomRead { data: Some(d.into()), ..RoomRead::default() };
    let mut bad = vec![
        data("../library/0.bin"),
        data("/etc/passwd"),
        data("none"),
        RoomRead { package: Some("../data/save".into()), ..RoomRead::default() },
        RoomRead { native: Some("false".into()), ..RoomRead::default() },
        RoomRead { data: Some("save".into()), package: Some("tables".into()), ..RoomRead::default() },
        RoomRead::default(),
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(h.root.join("library"), h.root.join("data/way")).unwrap();
        std::fs::hard_link(h.root.join("library/0.bin"), h.root.join("data/twin")).unwrap();
        bad.extend([data("way"), data("way/0.bin"), data("twin")]);
    }
    #[cfg(windows)]
    {
        let link = std::process::Command::new("cmd").args(["/c", "mklink", "/j", &h.path(r"data\way"), &h.path("library")]).output();
        assert!(link.unwrap().status.success());
        bad.extend([data("way"), data("way/0.bin"), data("save:stream"), data("save.")]);
    }
    for r in bad {
        let e = h.start(RoomStart { read: vec![r.clone()], ..talk("game") }).await.unwrap_err();
        assert_eq!(e.code, "WM4067", "{r:?}: {e}");
    }
    let e = h.start(RoomStart { write: Some(RoomWrite { data: "save".into() }), ..talk("game") }).await.unwrap_err();
    assert_eq!(e.code, "WM4067", "a file to write into");
    let e = h.start(RoomStart { read: vec![RoomRead { item: Some("other".into()), ..RoomRead::default() }], ..talk("game") }).await;
    assert_eq!(e.unwrap_err().status, 404, "an item the module may not have");
    assert_eq!(h.start(talk("none")).await.unwrap_err().code, "WM4068");
    assert_eq!(h.start(RoomStart { jit: Some(true), ..talk("short") }).await.unwrap_err().code, "WM4068");
    assert!(h.rooms.list().is_empty(), "none of them keeps a place");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_uses_too_much_ends_and_says_so() {
    let Some(mut h) = host() else { return };
    for (what, why) in [("spin 2\n", RoomEndedWhy::Processor), ("threads\n", RoomEndedWhy::Threads)] {
        let (r, mut c) = h.open(talk("small")).await;
        c.0.write_all(what.as_bytes()).await.unwrap();
        assert_eq!(h.end(&r.id).await.why, why, "{what}");
    }
    let e = h.start(RoomStart { cpu: Some(1.0), ..talk("small") }).await.unwrap_err();
    assert_eq!(e.code, "WM4068", "more than the manifest says");
}

#[tokio::test(flavor = "multi_thread")]
async fn rooms_end_as_they_are_told() {
    let Some(mut h) = host() else { return };
    // At most one of them at once, and only the module that has it may stop it.
    let (r, mut c) = h.open(talk("game")).await;
    let e = h.start(talk("game")).await.unwrap_err();
    assert_eq!((e.status, e.code.as_str()), (429, "WM4068"));
    assert_eq!(h.rooms.stop("another", &r.id).unwrap_err().status, 404);
    assert_eq!(c.ask("say hello").await, "hello");
    h.rooms.stop("a.module", &r.id).unwrap();
    assert_eq!(h.end(&r.id).await.why, RoomEndedWhy::Stopped);

    let (r, mut c) = h.open(talk("game")).await;
    c.0.write_all(b"exit 7\n").await.unwrap();
    let e = h.end(&r.id).await;
    assert_eq!((e.why, e.code), (RoomEndedWhy::Ended, Some(7)));

    let (r, mut c) = h.open(talk("game")).await;
    c.0.write_all(b"crash\n").await.unwrap();
    let e = h.end(&r.id).await;
    assert_eq!((e.why, e.code), (RoomEndedWhy::Crashed, None));

    let (r, _c) = h.open(talk("short")).await;
    assert_eq!(h.end(&r.id).await.why, RoomEndedWhy::Time);

    let (r, _c) = h.open(talk("game")).await;
    h.rooms.end("a.module");
    assert_eq!(h.end(&r.id).await.why, RoomEndedWhy::Module);

    // The program is let write code only when the start asks for it too.
    let (r, mut c) = h.open(RoomStart { jit: Some(true), ..talk("game") }).await;
    assert_eq!(c.ask("code").await, "out");
    // More memory than it may have: it is refused, or the room ends.
    c.0.write_all(b"alloc 2000\nsay still here\n").await.unwrap();
    let mut said = String::new();
    let n = tokio::time::timeout(Duration::from_secs(20), c.0.read_line(&mut said)).await.unwrap().unwrap_or(0);
    if n == 0 {
        assert_eq!(h.end(&r.id).await.why, RoomEndedWhy::Memory);
    } else {
        Channel::refused(&said, "too much memory");
    }
}
