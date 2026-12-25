// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A hostile program tries to get out of the Linux or macOS sandbox, one way at a time. Each way is
//! also tried outside it, so a test can't pass only because the probe fails everywhere.
//!
//! A system that lacks a layer fails them. `WITTY_TEST_WITHOUT=1` tests the rest there: what that
//! layer would stop is not asked.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use witty_sandbox::{Launch, Layers, Network, Over, Room, Sandbox, Sandboxed, Stdio, bridge_port, starting};

const GOT_OUT: u32 = 0;
const STOPPED: u32 = 3;

fn probe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_witty-sandbox-probe"))
}

fn folder() -> TempDir {
    let d = tempfile::Builder::new().prefix("sandbox").tempdir().unwrap();
    std::fs::write(d.path().join("a.txt"), "x").unwrap();
    d
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// A sandbox that holds only the probe, and goes on without what this system lacks.
fn sandbox(name: &str) -> Sandbox {
    agreed(Sandbox::new(&format!("test-{name}")).read(probe()))
}

/// Called again once it is given more: what a system lacks depends on that.
fn agreed(s: Sandbox) -> Sandbox {
    s.refused().into_iter().fold(s, |s, l| {
        eprintln!("this system goes without {l:?}: {}", l.missing());
        s.without(l)
    })
}

fn start(room: &Room, args: &[&str], stdio: Stdio) -> Sandboxed {
    let launch = Launch { program: probe(), args: args.iter().map(Into::into).collect(), ..Launch::default() };
    room.spawn(&launch, stdio).unwrap()
}

/// Runs the probe in a room: its exit code and what it said.
fn run_in(room: &Room, args: &[&str]) -> (u32, String) {
    let (mut said, stderr) = std::io::pipe().unwrap();
    let p = start(room, args, Stdio { stderr: Some(stderr.into()), ..Stdio::default() });
    let mut text = String::new();
    said.read_to_string(&mut text).unwrap();
    (p.wait(Some(Duration::from_secs(60))).unwrap().expect("it ends"), text.trim().to_owned())
}

fn run(s: &Sandbox, args: &[&str]) -> (u32, String) {
    run_in(&s.room(1).unwrap(), args)
}

/// The probe outside any sandbox.
fn bare(args: &[&str]) -> u32 {
    std::process::Command::new(probe()).args(args).output().unwrap().status.code().unwrap() as u32
}

/// Outside the probe gets through, and in the sandbox it is refused, as the sandbox refuses it: a
/// way that fails for any other reason proves nothing.
#[track_caller]
fn stopped(s: &Sandbox, args: &[&str]) {
    assert_eq!(bare(args), GOT_OUT, "outside, {args:?} works");
    refused(s, args);
}

/// The same, for what can't be tried outside.
#[track_caller]
fn refused(s: &Sandbox, args: &[&str]) {
    let (code, why) = run(s, args);
    assert_eq!(code, STOPPED, "{args:?} got through: {why}");
    let error = why.rsplit_once("os error ").and_then(|(_, e)| e.trim_end_matches(')').parse::<i32>().ok());
    let how = match args[0] {
        "again" => args[1],
        a => a,
    };
    let as_expected: &[i32] = match how {
        _ if cfg!(target_os = "macos") => &[libc::EPERM],
        // Not there, not writable, or not allowed.
        "read" | "write" | "rights" | "socket" | "serve" | "run" | "load" => &[libc::ENOENT, libc::EROFS, libc::EACCES, libc::EPERM],
        // Its own network has no way there, or nobody at that port; or it may have no such socket.
        "connect" | "abstract" | "ask" => &[libc::ENETUNREACH, libc::ECONNREFUSED, libc::EACCES, libc::EPERM],
        "signal" | "look" => &[libc::ESRCH, libc::ENOENT, libc::EACCES, libc::EPERM],
        "segment" => &[libc::ENOENT, libc::EPERM, libc::ENOSYS],
        "system" => &[libc::EPERM, libc::ENOSYS],
        _ => &[libc::EPERM],
    };
    // macOS says no reason for a library.
    assert!(error.is_some_and(|e| as_expected.contains(&e)) || why == "it wasn't loaded", "{args:?} failed for another reason: {why}");
}

#[track_caller]
fn works(s: &Sandbox, args: &[&str]) {
    let (code, why) = run(s, args);
    assert_eq!(code, GOT_OUT, "{args:?} was stopped: {why}");
}

#[test]
fn what_is_enforced_is_said() {
    let l: Layers = witty_sandbox::layers();
    eprintln!("{l:?}");
    if std::env::var_os("WITTY_TEST_WITHOUT").is_none() {
        assert!(l.missing().is_empty(), "{l:?}");
    }
}

#[test]
fn it_is_not_started_without_a_layer_nobody_agreed_to_miss() {
    let open = Sandbox::new("test-refused").read(probe()).network(Network::Open);
    match open.refused().first() {
        Some(l) => {
            let e = open.room(1).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
            assert!(e.to_string().contains(l.missing()), "{e}");
            let all = open.refused().into_iter().fold(open, Sandbox::without);
            works(&all, &["env", "x"]);
        }
        None => works(&open, &["env", "x"]),
    }
}

#[test]
fn only_its_own_folders() {
    let (mine, shared, theirs) = (folder(), folder(), folder());
    let c = sandbox("files").read(shared.path()).write(mine.path());
    let at = |d: &TempDir, f: &str| d.path().join(f);
    works(&c, &["read", s(&at(&mine, "a.txt"))]);
    works(&c, &["write", s(&at(&mine, "new.txt"))]);
    assert!(at(&mine, "new.txt").exists(), "it is really there");
    works(&c, &["read", s(&at(&shared, "a.txt"))]);

    stopped(&c, &["write", s(&at(&shared, "new.txt"))]);
    stopped(&c, &["write", s(&at(&shared, "a.txt"))]);
    stopped(&c, &["rights", s(&at(&shared, "a.txt"))]);
    stopped(&c, &["read", s(&at(&theirs, "a.txt"))]);
    stopped(&c, &["write", s(&at(&theirs, "new.txt"))]);
    stopped(&c, &["rights", s(&at(&theirs, "a.txt"))]);
    stopped(&c, &["read", "/etc/passwd"]);
    // A link it makes leads nowhere more.
    std::os::unix::fs::symlink(at(&theirs, "a.txt"), at(&mine, "link")).unwrap();
    stopped(&c, &["read", s(&at(&mine, "link"))]);
}

#[test]
fn one_folder_in_another_keeps_its_own_rule() {
    let outer = folder();
    let inner = outer.path().join("package");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(inner.join("a.txt"), "x").unwrap();
    let c = sandbox("inner").write(outer.path()).read(&inner);
    works(&c, &["write", s(&outer.path().join("b.txt"))]);
    works(&c, &["read", s(&inner.join("a.txt"))]);
    // Landlock alone adds up what each folder gives.
    if c.own_ports() || cfg!(target_os = "macos") {
        stopped(&c, &["write", s(&inner.join("a.txt"))]);
    }
}

#[test]
fn a_link_to_its_folder_works_as_the_folder() {
    let (mine, links) = (folder(), folder());
    let link = links.path().join("data");
    std::os::unix::fs::symlink(mine.path(), &link).unwrap();
    let c = sandbox("link").write(&link);
    works(&c, &["write", s(&mine.path().join("b.txt"))]);
    works(&c, &["write", s(&link.join("c.txt"))]);
}

#[test]
fn nothing_it_can_write_is_code() {
    let (mine, package) = (folder(), folder());
    let copy = |d: &TempDir| {
        let to = d.path().join("probe");
        std::fs::copy(probe(), &to).unwrap();
        to
    };
    // Something to load: any file on Linux, and a library on macOS.
    let library = |program: &Path| {
        if cfg!(target_os = "linux") {
            return program.to_owned();
        }
        let to = program.with_file_name("lib.dylib");
        let mut cc = std::process::Command::new("cc");
        cc.args(["-dynamiclib", "-x", "c", "/dev/null", "-o"]).arg(&to);
        assert!(cc.status().unwrap().success());
        to
    };
    let (data, own) = (copy(&mine), copy(&package));
    let c = sandbox("code").write(mine.path()).read(package.path());
    works(&c, &["load", s(&library(&own))]);
    works(&c, &["run", s(&own)]);
    stopped(&c, &["run", s(&data)]);
    if c.own_ports() || cfg!(target_os = "macos") {
        stopped(&c, &["load", s(&library(&data))]);
    }
}

#[test]
fn no_network_not_even_this_computers() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let c = sandbox("network");
    stopped(&c, &["connect", &at]);
    refused(&c, &["connect", "1.1.1.1:443"]); // which may not be there outside either

    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    let at = u.local_addr().unwrap().to_string();
    run(&c, &["datagram", &at]);
    assert!(u.recv(&mut [0; 8]).is_err(), "its packet arrived");
    assert_eq!(bare(&["datagram", &at]), GOT_OUT);
    assert!(u.recv(&mut [0; 8]).is_ok(), "outside, the probe can");
}

/// A program that draws with the graphics card is held as one that doesn't, the network included.
#[test]
fn drawing_opens_no_way_out() {
    let c = sandbox("draws").draws(true);
    assert_eq!(c.layers(), sandbox("draws").layers());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    stopped(&c, &["connect", &at]);
    refused(&c, &["connect", "1.1.1.1:443"]);
    // The coders do open one on macOS, and that is said.
    #[cfg(target_os = "macos")]
    assert_eq!(sandbox("draws").gpu(true).refused(), [witty_sandbox::Layer::Network]);
}

#[cfg(target_os = "macos")]
#[test]
fn it_draws_with_the_graphics_card() {
    if bare(&["draw"]) != GOT_OUT {
        return eprintln!("this Mac has no graphics card for OpenGL, not outside either");
    }
    works(&sandbox("draws").draws(true), &["draw"]);
    assert_eq!(run(&sandbox("draws"), &["draw"]).0, STOPPED, "only one that may");
}

/// Where the ports aren't its own, it is let through to the one of its way out.
#[test]
fn one_port_and_no_other() {
    let (way, other) = (TcpListener::bind("127.0.0.1:0").unwrap(), TcpListener::bind("127.0.0.1:0").unwrap());
    let at = |l: &TcpListener| l.local_addr().unwrap();
    let c = agreed(sandbox("port").port(at(&way).port()));
    if c.own_ports() {
        stopped(&c, &["connect", &at(&way).to_string()]);
        return;
    }
    stopped(&c, &["connect", &at(&other).to_string()]);
    let (code, why) = run(&c, &["connect", &at(&way).to_string()]);
    assert_eq!(code, GOT_OUT, "{why}");
    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
    run(&c, &["datagram", &u.local_addr().unwrap().to_string()]);
    assert!(u.recv(&mut [0; 8]).is_err(), "its packet arrived");
}

#[test]
fn only_the_sockets_it_is_given() {
    let (hosts, dir) = (folder(), folder());
    let (mine, theirs) = (hosts.path().join("mine.sock"), dir.path().join("theirs.sock"));
    let (_a, _b) = (UnixListener::bind(&mine).unwrap(), UnixListener::bind(&theirs).unwrap());
    let c = sandbox("sockets").socket(&mine);
    works(&c, &["socket", s(&mine)]);
    // Neither with no network nor with all of it.
    for c in [c.clone(), agreed(c.network(Network::Open))] {
        if !c.layers().sockets {
            continue;
        }
        stopped(&c, &["socket", s(&theirs)]);
        #[cfg(target_os = "linux")]
        {
            use std::os::linux::net::SocketAddrExt;
            let name = format!("witty-test-{}-{}", std::process::id(), c.own_ports());
            let _l = UnixListener::bind_addr(&std::os::unix::net::SocketAddr::from_abstract_name(&name).unwrap()).unwrap();
            stopped(&c, &["abstract", &name]);
        }
    }
}

/// Memory that every program of the account can open by its number.
#[test]
fn it_shares_no_memory_with_others() {
    let key = 0x5749_0000 | (std::process::id() as i32 & 0xffff);
    #[allow(unsafe_code)]
    // SAFETY: it takes no pointers.
    let id = unsafe { libc::shmget(key, 4096, libc::IPC_CREAT | libc::IPC_EXCL | 0o600) };
    assert_ne!(id, -1, "{}", std::io::Error::last_os_error());
    let r = std::panic::catch_unwind(|| stopped(&sandbox("segment"), &["segment", &key.to_string()]));
    #[allow(unsafe_code)]
    // SAFETY: the segment is ours, and this takes a null pointer.
    unsafe {
        libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut())
    };
    r.unwrap();
}

#[test]
fn no_programs_of_its_own() {
    stopped(&sandbox("programs"), &["spawn"]);
    let calls: &[&str] = match () {
        () if cfg!(all(target_os = "linux", target_arch = "x86_64")) => &["fork", "vfork", "clone", "clone3"],
        () if cfg!(target_os = "linux") => &["clone", "clone3"],
        () => &["fork"],
    };
    for call in calls {
        stopped(&sandbox("programs"), &["system", call]);
    }
    works(&sandbox("programs").programs(true), &["spawn"]);
}

/// Each of these it may do until it is shut in alone, whatever else it was given: so it is that wall which
/// stops it, and no other.
#[test]
fn one_that_is_alone_has_no_socket_and_is_no_other_program() {
    let (mine, hosts) = (folder(), folder());
    let host = hosts.path().join("host.sock");
    let _l = UnixListener::bind(&host).unwrap();
    let twin = mine.path().join("twin");
    std::fs::copy(probe(), &twin).unwrap();
    let c = sandbox("alone").read(&twin).write(hosts.path()).socket(&host).programs(true);
    let alone = c.clone().alone(true);
    for way in [&["socket", s(&host)][..], &["run", s(&twin)], &["spawn"]] {
        works(&c, way);
        refused(&alone, way);
    }
    // One it makes in a folder it may write: nothing opens it, so what is looked at is whether it is there.
    let (open, shut) = (hosts.path().join("open.sock"), hosts.path().join("shut.sock"));
    let room = c.room(1).unwrap();
    let p = start(&room, &["serve", s(&open)], Stdio::default());
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !open.exists() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(open.exists(), "one that isn't alone makes it");
    p.kill().unwrap();
    refused(&alone, &["serve", s(&shut)]);
    assert!(!shut.exists());
    // It still is the program it was started as, and what it was given to read and write is there.
    works(&alone, &["read", s(&twin)]);
    works(&alone, &["write", s(&hosts.path().join("note"))]);
}

/// What it asked for besides opens nothing again.
#[test]
fn one_that_is_alone_has_no_network_though_it_asked() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let c = sandbox("alone-net").alone(true).network(Network::Open).port(at.port());
    assert!(c.layers().network, "there is none to hold back");
    refused(&c, &["connect", &at.to_string()]);
    let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    run(&c, &["datagram", &u.local_addr().unwrap().to_string()]);
    assert!(u.recv(&mut [0; 8]).is_err(), "its packet arrived");
}

/// The programs it may start are in the same sandbox: none of the ways out is open to them.
#[test]
fn programs_it_may_start_are_held_too() {
    let (mine, theirs) = (folder(), folder());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let c = agreed(sandbox("children").write(mine.path()).programs(true));
    works(&c, &["again", "write", s(&mine.path().join("new.txt"))]);
    stopped(&c, &["again", "read", s(&theirs.path().join("a.txt"))]);
    stopped(&c, &["again", "connect", &l.local_addr().unwrap().to_string()]);
}

#[test]
fn it_cannot_touch_other_processes() {
    let mut other = std::process::Command::new(probe()).args(["sleep", "60"]).spawn().unwrap();
    let pid = other.id().to_string();
    let c = sandbox("processes");
    if c.layers().processes {
        for pid in [&pid, &std::process::id().to_string()] {
            stopped(&c, &["look", pid]);
            stopped(&c, &["signal", pid]);
        }
    }
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn it_cannot_gain_rights_or_raise_its_limits() {
    let c = sandbox("rights");
    stopped(&c, &["limits"]);
    if cfg!(target_os = "linux") {
        // What it may start has no more than it has.
        for c in [c.clone(), c.programs(true)] {
            for what in ["trace", "ring", "outlive"] {
                stopped(&c, &["system", what]);
            }
            refused(&c, &["system", "gain"]);
            assert_eq!(bare(&["system", "gain"]) == GOT_OUT, c.own_ports(), "outside, it could");
            for what in ["mount", "namespace"] {
                refused(&c, &["system", what]);
                assert_eq!(bare(&["system", what]) == GOT_OUT, c.own_ports(), "outside, it works where we can");
            }
            // The system ends it for that one.
            if cfg!(target_arch = "x86_64") && bare(&["system", "narrow"]) == GOT_OUT {
                assert_eq!(run(&c, &["system", "narrow"]).0, 128 + libc::SIGSYS as u32);
            }
        }
    }
}

#[test]
fn it_gets_no_file_the_host_has_open() {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(probe()).unwrap();
    // One that isn't to be closed when a program starts, as a library in the host may make.
    #[allow(unsafe_code)]
    // SAFETY: it takes no pointers, and the file is ours.
    unsafe {
        libc::fcntl(f.as_raw_fd(), libc::F_SETFD, 0)
    };
    let mut other = std::process::Command::new(probe());
    assert_eq!(other.arg("open").status().unwrap().code(), Some(STOPPED as i32), "outside, it has the file");
    works(&sandbox("handles"), &["open"]);
}

#[test]
fn memory_is_held_to_its_limit() {
    let c = agreed(sandbox("memory").memory(64 << 20));
    works(&c, &["alloc", "8"]);
    // Either it gets no more, or it is ended, which takes a moment where it is measured.
    for how in ["hold", "share"] {
        let p = start(&c.room(1).unwrap(), &[how, "256"], Stdio::default());
        let end = p.wait(Some(Duration::from_secs(20))).unwrap();
        assert!(end.is_some_and(|c| c != GOT_OUT), "it held 256 MB of a 64 MB limit");
        let mut outside = std::process::Command::new(probe()).args([how, "256"]).spawn().unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert!(outside.try_wait().unwrap().is_none(), "outside, it holds them");
        outside.kill().unwrap();
        outside.wait().unwrap();
    }
}

/// Several programs that take memory at once, each within what one may have, are ended together.
#[test]
fn memory_is_held_for_all_its_programs_together() {
    let c = agreed(sandbox("greedy").memory(256 << 20).programs(true));
    let p = start(&c.room(1).unwrap(), &["greedy", "200"], Stdio::default());
    let end = p.wait(Some(Duration::from_secs(20))).unwrap();
    assert!(end.is_some_and(|c| c != GOT_OUT), "four programs held 800 MB of a 256 MB limit");
    println!("{:?}: it held {} MB of 256 at most", witty_sandbox::memory_held(), p.peak_memory().unwrap() >> 20);
}

#[test]
fn one_that_spins_is_ended() {
    let s = agreed(sandbox("spins")).programs(true).processor(0.05, Duration::from_secs(10));
    // Also when it is a program it started that does.
    for what in [&["spin", "1"][..], &["again", "spin", "2"]] {
        let room = s.room(1).unwrap();
        let p = start(&room, what, Stdio::default());
        assert!(p.wait(Some(Duration::from_secs(20))).unwrap().is_some(), "{what:?} still runs");
        assert_eq!(room.over(), Some(Over::Processor), "{what:?}");
        assert!(room.members().unwrap().is_empty(), "{what:?}: something is left of it");
    }
    let room = s.room(1).unwrap();
    let p = start(&room, &["sleep", "6"], Stdio::default());
    assert_eq!(p.wait(Some(Duration::from_secs(20))).unwrap(), Some(0), "one that waits is left alone");
    assert_eq!(room.over(), None);
}

#[test]
fn the_system_ends_one_that_nobody_watches() {
    let room = agreed(sandbox("time")).processor_time(Duration::from_secs(1)).room(1).unwrap();
    let p = start(&room, &["spin", "1"], Stdio::default());
    assert!(p.wait(Some(Duration::from_secs(20))).unwrap().is_some(), "it still runs");
    assert_eq!(room.over(), Some(Over::Processor));
}

#[test]
fn one_that_starts_threads_without_end_is_ended() {
    let room = agreed(sandbox("threads")).threads(40).room(1).unwrap();
    let p = start(&room, &["threads"], Stdio::default());
    assert!(p.wait(Some(Duration::from_secs(20))).unwrap().is_some(), "it still runs");
    assert_eq!(room.over(), Some(Over::Threads));
}

#[test]
fn its_temporary_folder_and_home_are_its_own_and_go() {
    let c = sandbox("own");
    let room = c.room(1).unwrap();
    let (tmp, home) = (run_in(&room, &["env", "TMPDIR"]).1, run_in(&room, &["env", "HOME"]).1);
    assert_ne!(tmp, home);
    assert!(Path::new(&tmp).is_dir());
    assert_eq!(run_in(&room, &["write", &format!("{tmp}/x")]).0, GOT_OUT);
    assert_eq!(run_in(&room, &["write", &format!("{home}/x")]).0, GOT_OUT);
    stopped(&c, &["read", &format!("{tmp}/x")]);
    drop(room);
    assert!(!Path::new(&tmp).exists(), "it goes with the room");
    // Only what the launch says is in the environment.
    let launch = Launch { program: probe(), args: vec!["env".into(), "A".into()], env: vec![("A".into(), "b c".into())], dir: None };
    let (mut said, stderr) = std::io::pipe().unwrap();
    let p = c.spawn(&launch, Stdio { stderr: Some(stderr.into()), ..Stdio::default() }).unwrap();
    let mut text = String::new();
    said.read_to_string(&mut text).unwrap();
    assert_eq!((p.wait(None).unwrap(), text.trim()), (Some(0), "b c"));
    assert_eq!(run(&c, &["env", "PATH"]).1, "");
}

#[test]
fn only_a_program_it_may_read_is_started() {
    let d = folder();
    let (gone, shell) = (d.path().join("none"), PathBuf::from("/bin/sh"));
    let c = sandbox("start").read(d.path());
    for program in [gone, shell, d.path().join("a.txt")] {
        let launch = Launch { program: program.clone(), ..Launch::default() };
        let e = c.spawn(&launch, Stdio::default()).expect_err(s(&program));
        assert!(!e.to_string().is_empty());
    }
    assert!(Sandbox::new("test-all").read("/").prepare().is_err(), "the whole computer can't be given");
    assert!(Sandbox::new("test-gone").read("/no/such/folder").prepare().is_err());
}

#[test]
fn a_room_lists_its_programs_and_ends_them_together() {
    let c = sandbox("room");
    let room = c.room(2).unwrap();
    let mut a = start(&room, &["sleep", "60"], Stdio::default());
    let b = start(&room, &["sleep", "60"], Stdio::default());
    let mut all = room.members().unwrap();
    all.sort_unstable();
    let mut want = [a.pid(), b.pid()];
    want.sort_unstable();
    assert_eq!(all, want);
    let third = Launch { program: probe(), args: vec!["sleep".into(), "60".into()], ..Launch::default() };
    assert!(room.spawn(&third, Stdio::default()).is_err(), "a third is one too many");
    assert_eq!(a.wait(Some(Duration::from_millis(200))).unwrap(), None, "it still runs");
    assert!(a.peak_memory().unwrap() > 0);

    let (told, hears) = std::sync::mpsc::channel();
    a.when_ended(move || told.send(()).unwrap()).unwrap();
    assert!(hears.recv_timeout(Duration::from_millis(200)).is_err(), "it still runs");
    room.kill().unwrap();
    hears.recv_timeout(Duration::from_secs(10)).expect("it is told of the end");
    assert_eq!(a.wait(None).unwrap(), Some(128 + 9));
    assert_eq!(b.wait(Some(Duration::from_secs(10))).unwrap(), Some(128 + 9));
    assert!(room.members().unwrap().is_empty());

    // One that nobody waits for any more is ended, and never told of.
    let room = c.room(1).unwrap();
    let mut a = start(&room, &["sleep", "60"], Stdio::default());
    let (told, hears) = std::sync::mpsc::channel();
    a.when_ended(move || told.send(()).unwrap()).unwrap();
    let pid = a.pid().to_string();
    drop((a, room));
    assert!(hears.recv().is_err(), "what would hear is gone, and never was called");
    assert_eq!(bare(&["signal", &pid]), STOPPED, "it has ended");
}

#[test]
fn what_its_programs_started_ends_with_the_room() {
    let c = agreed(sandbox("tree").programs(true));
    let room = c.room(1).unwrap();
    let p = start(&room, &["again", "sleep", "60"], Stdio::default());
    let mut all = Vec::new();
    for _ in 0..200 {
        all = room.members().unwrap();
        if all.len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(all.len(), 2, "it and its program: {all:?}");
    p.kill().unwrap();
    p.wait(Some(Duration::from_secs(10))).unwrap().expect("it ends");
    std::thread::sleep(Duration::from_millis(200));
    for pid in all {
        assert_eq!(bare(&["signal", &pid.to_string()]), STOPPED, "{pid} is still there");
    }
}

/// Neither a session of its own nor an ended parent takes a program out of the room.
#[test]
fn what_leaves_its_parent_stays_in_the_room() {
    let c = agreed(sandbox("detach").programs(true));
    let room = c.room(1).unwrap();
    let p = start(&room, &["detach", s(&room.socket("pid"))], Stdio::default());
    let until = |done: &dyn Fn() -> bool| {
        (0..500).any(|_| {
            done() || {
                std::thread::sleep(Duration::from_millis(20));
                false
            }
        })
    };
    assert!(until(&|| room.socket("pid").exists() && room.members().unwrap().len() == 2), "{:?}", room.members());
    let all = room.members().unwrap();
    room.kill().unwrap();
    p.wait(Some(Duration::from_secs(10))).unwrap().expect("it ends");
    for pid in all {
        assert!(until(&|| bare(&["look", &pid.to_string()]) == STOPPED), "{pid} is still there");
    }

    // Outside, ending the program and its group leaves the other.
    let d = folder();
    let file = d.path().join("pid");
    let mut outside = std::process::Command::new(probe()).args(["detach", s(&file)]).spawn().unwrap();
    assert!(until(&|| std::fs::read_to_string(&file).is_ok_and(|t| !t.is_empty())));
    let pid = std::fs::read_to_string(&file).unwrap();
    outside.kill().unwrap();
    outside.wait().unwrap();
    assert_eq!(bare(&["look", &pid]), GOT_OUT, "outside, it goes on");
    assert!(std::process::Command::new("kill").arg(&pid).status().unwrap().success());
}

/// What a program could ask of the system's services, to have them do what it may not. The system is
/// asked, so that nothing is really done outside.
#[cfg(target_os = "macos")]
#[test]
#[allow(unsafe_code)]
fn no_service_does_it_for_it() {
    unsafe extern "C" {
        fn sandbox_check(pid: libc::pid_t, operation: *const libc::c_char, kind: libc::c_int, ...) -> libc::c_int;
    }
    let may = |pid: u32, what: &str, name: Option<&str>| {
        let c = |t: &str| std::ffi::CString::new(t).unwrap();
        let (what, name) = (c(what), name.map(c));
        // SAFETY: it only looks. Each text ends in NUL; a name is what kind 2 (a global name) takes.
        unsafe {
            match name {
                Some(n) => sandbox_check(pid as i32, what.as_ptr(), 2 | 0x4000_0000, n.as_ptr()) == 0,
                None => sandbox_check(pid as i32, what.as_ptr(), 0x4000_0000) == 0,
            }
        }
    };
    let mut outside = std::process::Command::new(probe()).args(["sleep", "60"]).spawn().unwrap();
    let open = agreed(sandbox("services").programs(true).network(Network::Open).gpu(true));
    for (c, network) in [(sandbox("services"), false), (sandbox("services").draws(true), false), (open, true)] {
        let room = c.room(1).unwrap();
        let p = start(&room, &["sleep", "60"], Stdio::default());
        for (what, name) in [
            ("job-creation", None),
            ("lsopen", None),
            ("appleevent-send", None),
            ("hid-control", None),
            ("mach-register", Some("com.example.any")),
            ("mach-lookup", Some("com.apple.coreservices.launchservicesd")),
            ("mach-lookup", Some("com.apple.pasteboard.1")),
            ("mach-lookup", Some("com.apple.SecurityServer")),
            ("mach-lookup", Some("com.apple.securityd.xpc")),
            ("mach-lookup", Some("com.apple.tccd")),
            ("mach-lookup", Some("com.apple.windowserver.active")),
            ("mach-lookup", Some("com.apple.audio.audiohald")),
            ("mach-lookup", Some("com.apple.cfprefsd.agent")),
        ] {
            assert!(may(outside.id(), what, name), "outside, {what} {name:?} is allowed");
            assert!(!may(p.pid(), what, name), "{what} {name:?} is allowed");
        }
        // It fetches what a certificate names: only for one that has the network.
        let fetches = ("mach-lookup", Some("com.apple.trustd.agent"));
        assert!(may(outside.id(), fetches.0, fetches.1), "outside, it is allowed");
        assert_eq!(may(p.pid(), fetches.0, fetches.1), network, "certificates");
    }
    outside.kill().unwrap();
    outside.wait().unwrap();
}

#[test]
fn a_start_waits_for_the_one_before() {
    let room = sandbox("one-by-one").room(1).unwrap();
    let (told, hears) = std::sync::mpsc::channel();
    let alone = starting();
    std::thread::scope(|t| {
        t.spawn(|| told.send(start(&room, &["sleep", "60"], Stdio::default())).unwrap());
        assert!(hears.recv_timeout(Duration::from_millis(500)).is_err(), "it started beside another");
        drop(alone);
        hears.recv_timeout(Duration::from_secs(30)).expect("and then it starts");
    });
}

#[test]
fn the_host_opens_the_socket_it_makes_and_no_other_sandbox_does() {
    let (c, other) = (sandbox("serve"), sandbox("stranger"));
    let room = c.room(1).unwrap();
    let at = room.socket("m.sock");
    let (said, stderr) = std::io::pipe().unwrap();
    let _p = start(&room, &["serve", s(&at)], Stdio { stderr: Some(stderr.into()), ..Stdio::default() });
    let mut line = String::new();
    BufReader::new(said).read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "ready");
    if other.layers().sockets {
        refused(&other, &["socket", s(&at)]); // the host opens it below, once
    }
    let mut c = UnixStream::connect(&at).unwrap();
    c.write_all(b"hello").unwrap();
    let mut b = [0; 5];
    c.read_exact(&mut b).unwrap();
    assert_eq!(&b, b"hello");
}

/// The bridge gives it a port of its own that leads to the host's socket, and nothing else.
#[test]
fn the_bridge_leads_to_its_way_out() {
    let hosts = folder();
    let at = hosts.path().join("out.sock");
    let l = UnixListener::bind(&at).unwrap();
    let c = sandbox("bridge").socket(&at);
    if !c.own_ports() {
        return; // it goes to the port itself
    }
    let answers = std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let mut b = [0; 5];
        c.read_exact(&mut b).unwrap();
        c.write_all(&b).unwrap();
        c.write_all(&[b'.'; 100_000]).unwrap();
    });
    let room = c.room(2).unwrap();
    let (out, stdout) = std::io::pipe().unwrap();
    let bridge = start(&room, &["bridge", s(&at)], Stdio { stdout: Some(stdout.into()), ..Stdio::default() });
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line).unwrap();
    let port = bridge_port(&line).expect("it says its port").to_string();
    let (code, said) = run_in(&room, &["ask", &port]);
    assert_eq!((code, said.len()), (GOT_OUT, 100_005), "{}", &said[..said.len().min(200)]);
    assert!(said.starts_with("hello."));
    answers.join().unwrap();
    // It isn't there from outside, nor from another room.
    assert!(TcpStream::connect(format!("127.0.0.1:{port}")).is_err());
    refused(&c, &["ask", &port]);
    stopped(&c, &["signal", &bridge.pid().to_string()]);
}

#[test]
fn the_open_network() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let c = agreed(sandbox("open").network(Network::Open));
    if c.layers().network {
        stopped(&c, &["connect", &at]);
    }
    // Only where this computer has the internet itself.
    if bare(&["connect", "1.1.1.1:443"]) == GOT_OUT {
        works(&c, &["connect", "1.1.1.1:443"]);
    }
}

/// The host is killed: what it ran must not go on without it.
#[test]
fn it_ends_with_the_host() {
    if let Ok(to) = std::env::var("WITTY_TEST_HOST") {
        let p = sandbox("host").room(1).unwrap();
        let p = start(&p, &["sleep", "60"], Stdio::default());
        std::fs::write(to, p.pid().to_string()).unwrap();
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    if !cfg!(target_os = "linux") {
        return; // macOS has nothing like it: a program sees its standard input close
    }
    let d = folder();
    let (said, tmp) = (d.path().join("pid"), d.path().join("tmp"));
    std::fs::create_dir(&tmp).unwrap();
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["it_ends_with_the_host", "--exact"])
        .env("WITTY_TEST_HOST", &said)
        .env("TMPDIR", &tmp)
        .spawn()
        .unwrap();
    let mut pid = String::new();
    for _ in 0..500 {
        pid = std::fs::read_to_string(&said).unwrap_or_default();
        if !pid.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(bare(&["signal", &pid]), GOT_OUT, "it runs");
    host.kill().unwrap();
    host.wait().unwrap();
    for _ in 0..200 {
        if bare(&["look", &pid]) == STOPPED {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("it outlived the host");
}

/// With `WITTY_TEST_FFMPEG`, a full path, and `WITTY_TEST_READ`, the folders it needs: it encodes a
/// generated picture with no sound, into a file, with `WITTY_TEST_CODEC`.
#[test]
fn a_real_encoder_works_in_it() {
    let Ok(ffmpeg) = std::env::var("WITTY_TEST_FFMPEG") else { return };
    let out = folder();
    let mut c = Sandbox::new("test-ffmpeg").write(out.path()).gpu(true);
    for p in std::env::var("WITTY_TEST_READ").unwrap_or_default().split(':').filter(|p| !p.is_empty()) {
        c = c.read(p);
    }
    let codec = std::env::var("WITTY_TEST_CODEC").unwrap_or_else(|_| "libx264".into());
    let file = out.path().join("out.mp4");
    let args = ["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:d=1", "-an", "-pix_fmt", "yuv420p", "-c:v", &codec, s(&file)];
    let launch = Launch { program: ffmpeg.into(), args: args.iter().map(Into::into).collect(), ..Launch::default() };
    let (mut said, stderr) = std::io::pipe().unwrap();
    let p = agreed(c).spawn(&launch, Stdio { stderr: Some(stderr.into()), ..Stdio::default() }).unwrap();
    let mut text = String::new();
    said.read_to_string(&mut text).unwrap();
    assert_eq!(p.wait(None).unwrap(), Some(0), "{text}");
    assert!(std::fs::metadata(&file).unwrap().len() > 1000, "{text}");
}
