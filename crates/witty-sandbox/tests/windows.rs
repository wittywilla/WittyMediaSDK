// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A hostile program tries to get out of the Windows sandbox, one way at a time. Each way is also
//! tried outside it, so a test can't pass only because the probe fails everywhere.

#![cfg(windows)]

use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use witty_sandbox::{Launch, Network, Over, Room, Sandbox, Sandboxed, Stdio, bridge_port, layers, remove, starting, withdraw};

const GOT_OUT: u32 = 0;
const STOPPED: u32 = 3;

fn probe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_witty-sandbox-probe"))
}

/// A folder in the build's own temporary folder, which is on the same drive as the build.
fn folder() -> TempDir {
    tempfile::Builder::new().prefix("sandbox").tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// A sandbox for one test, with its folders, taken apart again at the end.
struct Case {
    sandbox: Sandbox,
    granted: Vec<PathBuf>,
}

impl Case {
    fn new(test: &str, read: &[&Path], write: &[&Path], memory: Option<u64>) -> Self {
        let name = format!("test-{}-{test}", std::process::id());
        let mut sandbox = Sandbox::new(&name).read(probe());
        for p in read {
            sandbox = sandbox.read(p);
        }
        for p in write {
            sandbox = sandbox.write(p);
        }
        if let Some(m) = memory {
            sandbox = sandbox.memory(m);
        }
        sandbox.prepare().unwrap();
        let granted = std::iter::once(probe()).chain(read.iter().chain(write).map(|p| p.to_path_buf())).collect();
        Self { sandbox, granted }
    }

    /// Runs the probe in the sandbox: its exit code and what it said.
    fn run(&self, args: &[&str]) -> (u32, String) {
        self.run_in(&self.sandbox.room(1).unwrap(), args)
    }

    /// The same, in a room that may have others in it.
    fn run_in(&self, room: &Room, args: &[&str]) -> (u32, String) {
        let (mut said, stderr) = std::io::pipe().unwrap();
        let launch = Launch {
            program: probe(),
            args: args.iter().map(Into::into).collect(),
            env: vec![("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap())],
            dir: None,
        };
        let p = room.spawn(&launch, Stdio { stderr: Some(stderr.into()), ..Stdio::default() }).unwrap();
        let mut text = String::new();
        said.read_to_string(&mut text).unwrap();
        let code = p.wait(Some(Duration::from_secs(60))).unwrap().expect("it ends");
        (code, text.trim().to_owned())
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let paths: Vec<&Path> = self.granted.iter().map(PathBuf::as_path).collect();
        remove(self.sandbox.name(), &paths).unwrap();
    }
}

/// The probe outside any sandbox.
fn bare(args: &[&str]) -> u32 {
    let out = std::process::Command::new(probe()).args(args).output().unwrap();
    out.status.code().unwrap() as u32
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn one_that_uses_too_much_is_ended() {
    let mut c = Case::new("uses", &[], &[], None);
    let all = c.sandbox.clone();
    for (sandbox, what, over) in [
        (all.clone().processor(0.05, Duration::from_secs(10)), &["spin", "1"][..], Over::Processor),
        (all.clone().processor_time(Duration::from_secs(1)), &["spin", "1"], Over::Processor),
        (all.clone().threads(40), &["threads"], Over::Threads),
    ] {
        c.sandbox = sandbox;
        let room = c.sandbox.room(1).unwrap();
        let (code, said) = c.run_in(&room, what);
        assert_ne!(code, GOT_OUT, "{what:?}: {said}");
        assert_eq!(room.over(), Some(over), "{what:?}");
    }
}

/// Many modules are given the same file, and one being taken away at that moment changes nothing for the others.
#[test]
fn sandboxes_share_a_file_and_come_and_go() {
    let d = folder();
    let file = d.path().join("shared");
    std::fs::write(&file, b"x").unwrap();
    std::thread::scope(|all| {
        for n in 0..6 {
            let file = &file;
            all.spawn(move || {
                for _ in 0..8 {
                    let c = Case::new(&format!("share{n}"), &[file], &[], None);
                    assert_eq!(c.run(&["read", s(file)]), (GOT_OUT, String::new()));
                }
            });
        }
    });
    let left = std::process::Command::new("icacls").arg(&file).output().unwrap();
    let left = String::from_utf8_lossy(&left.stdout).into_owned();
    assert!(!left.contains("S-1-15-2-"), "nobody's rights are left on it: {left}");
}

#[test]
fn every_layer_is_enforced_here() {
    let l = layers();
    assert!(l.files && l.network && l.programs && l.memory, "{l:?}");
}

#[test]
fn only_its_own_folders() {
    let (mine, shared, theirs) = (folder(), folder(), folder());
    for d in [&mine, &shared, &theirs] {
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
    }
    let c = Case::new("files", &[shared.path()], &[mine.path()], None);
    let at = |d: &TempDir, f: &str| d.path().join(f);

    assert_eq!(c.run(&["read", s(&at(&mine, "a.txt"))]).0, GOT_OUT);
    assert_eq!(c.run(&["write", s(&at(&mine, "new.txt"))]).0, GOT_OUT);
    assert_eq!(c.run(&["read", s(&at(&shared, "a.txt"))]).0, GOT_OUT);

    let (code, why) = c.run(&["write", s(&at(&shared, "new.txt"))]);
    assert_eq!(code, STOPPED, "it wrote to a folder it may only read: {why}");
    let (code, why) = c.run(&["read", s(&at(&theirs, "a.txt"))]);
    assert_eq!(code, STOPPED, "it read a folder it wasn't given: {why}");
    let (code, why) = c.run(&["write", s(&at(&theirs, "new.txt"))]);
    assert_eq!(code, STOPPED, "it wrote a folder it wasn't given: {why}");
    let profile = std::env::var("USERPROFILE").unwrap();
    let (code, why) = c.run(&["write", &format!(r"{profile}\witty-sandbox-escape.txt")]);
    assert_eq!(code, STOPPED, "it wrote to the person's own folder: {why}");

    assert_eq!(bare(&["read", s(&at(&theirs, "a.txt"))]), GOT_OUT, "outside, the probe can");
}

#[test]
fn a_folder_it_may_only_read_from_now_on_is_no_longer_written() {
    let mine = folder();
    let old = mine.path().join("a.txt");
    std::fs::write(&old, "x").unwrap();
    let c = Case::new("less", &[], &[mine.path()], None);
    assert_eq!(c.run(&["write", s(&old)]).0, GOT_OUT, "it may, at first");
    Sandbox::new(c.sandbox.name()).read(probe()).read(mine.path()).prepare().unwrap();
    assert_eq!(c.run(&["read", s(&old)]).0, GOT_OUT, "it still reads it");
    for p in [old, mine.path().join("new.txt")] {
        let (code, why) = c.run(&["write", s(&p)]);
        assert_eq!(code, STOPPED, "it still writes {}: {why}", p.display());
    }
}

#[test]
fn one_folder_is_taken_back_alone() {
    let (kept, gone) = (folder(), folder());
    for d in [&kept, &gone] {
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
    }
    let c = Case::new("withdraw", &[], &[kept.path(), gone.path()], None);
    let (kept, file) = (kept.path().join("a.txt"), gone.path().join("a.txt"));
    assert_eq!(c.run(&["read", s(&file)]).0, GOT_OUT, "it may, at first");
    withdraw(c.sandbox.name(), gone.path()).unwrap();
    for how in ["read", "write"] {
        let (code, why) = c.run(&[how, s(&file)]);
        assert_eq!(code, STOPPED, "{how} still works: {why}");
        assert_eq!(c.run(&[how, s(&kept)]).0, GOT_OUT, "the other folder is still its own");
    }
    withdraw(c.sandbox.name(), &gone.path().join("never/was")).unwrap();
}

#[test]
fn removing_goes_on_past_a_folder_that_fails() {
    let (deleted, left) = (folder(), folder());
    let file = left.path().join("a.txt");
    std::fs::write(&file, "x").unwrap();
    let mut c = Case::new("remove", &[deleted.path(), left.path()], &[], None);
    assert_eq!(c.run(&["read", s(&file)]).0, GOT_OUT, "it may, at first");
    let home = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Packages");
    let made = || {
        let name = format!("witty.{}", c.sandbox.name()).to_lowercase();
        std::fs::read_dir(&home).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().to_lowercase() == name)
    };
    assert!(made(), "its AppContainer has a folder");

    let gone = deleted.path().to_owned();
    drop(deleted);
    let wrong = left.path().join("a|b"); // no such name can be
    let e = remove(c.sandbox.name(), &[&gone, &wrong, left.path()]).unwrap_err();
    assert!(e.to_string().contains("a|b"), "the first real error is given: {e}");
    assert!(!made(), "its AppContainer is gone");

    // The same name is the same sandbox, so it would still read the folder if it had been left.
    c.granted = vec![probe()];
    Sandbox::new(c.sandbox.name()).read(probe()).prepare().unwrap();
    let (code, why) = c.run(&["read", s(&file)]);
    assert_eq!(code, STOPPED, "the last folder kept its permissions: {why}");
}

#[test]
fn a_start_waits_for_the_one_before() {
    let c = Case::new("one-by-one", &[], &[], None);
    let room = c.sandbox.room(1).unwrap();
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
fn no_network_not_even_this_computers() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let c = Case::new("network", &[], &[], None);
    let (code, why) = c.run(&["connect", &at]);
    assert_eq!(code, STOPPED, "it reached this computer's port: {why}");
    assert_eq!(bare(&["connect", &at]), GOT_OUT, "outside, the probe can");
}

/// Each way there is to the network, also round the system's own library for it. Each works outside.
#[test]
fn one_that_is_alone_cannot_make_a_socket() {
    let l = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let (tcp, udp) = (format!("127.0.0.1:{port}"), u.local_addr().unwrap().to_string());
    let c = Case::new("alone", &[], &[], Some(256 << 20));
    let room = c.sandbox.clone().alone(true).room(1).unwrap();
    for way in [
        &["connect", &tcp][..],
        &["device", &tcp],
        &["device-udp"],
        &["send", &udp],
        &["tcp"],
        &["listen"],
        &["udp"],
        &["loop"],
        &["lookup", "localhost"],
        &["myname"],
        &["cards"],
    ] {
        assert_eq!(bare(way), GOT_OUT, "outside, the probe can: {way:?}");
        let (code, why) = c.run_in(&room, way);
        assert_eq!(code, STOPPED, "{way:?}: {why}");
    }
    // What came to the host is the probe outside, and nothing else.
    l.set_nonblocking(true).unwrap();
    assert_eq!(l.incoming().take_while(|c| c.is_ok()).count(), 2);
    u.set_nonblocking(true).unwrap();
    assert_eq!(std::iter::from_fn(|| u.recv(&mut [0; 8]).ok()).count(), 1);
    assert_eq!(c.run_in(&room, &["read", s(&probe())]), (GOT_OUT, String::new()), "what it was given it has");
    assert_eq!(c.run_in(&room, &["draw"]).0, bare(&["draw"]), "drawing isn't what is kept from it");
}

/// The computer's settings say whose it is: its name and its number, who signed in last, who has an account and what is
/// installed. Outside, each can be read.
#[test]
fn one_that_is_alone_is_not_told_whose_computer_it_is() {
    let c = Case::new("settings", &[], &[], Some(256 << 20));
    let room = c.sandbox.clone().alone(true).reads_settings(false).room(1).unwrap();
    for setting in [
        r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName|ComputerName",
        r"SYSTEM\CurrentControlSet\Control\ComputerName\ActiveComputerName|ComputerName",
        r"SOFTWARE\Microsoft\Cryptography|MachineGuid",
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion|ProductName",
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList|ProfilesDirectory",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion|ProgramFilesDir",
    ] {
        assert_eq!(bare(&["setting", setting]), GOT_OUT, "outside, the probe can: {setting}");
        let (code, why) = c.run_in(&room, &["setting", setting]);
        assert_eq!(code, STOPPED, "{setting}: {why}");
        assert!(why.contains("os error 5)"), "{setting}: {why}");
    }
    // Nor is there a way to the network there, above the system's library for it or below.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let to = l.local_addr().unwrap().to_string();
    for way in [&["device", &to][..], &["device-udp"], &["connect", &to], &["udp"], &["listen"], &["lookup", "localhost"], &["myname"]] {
        assert_eq!(bare(way), GOT_OUT, "outside, the probe can: {way:?}");
        let (code, why) = c.run_in(&room, way);
        assert_eq!(code, STOPPED, "{way:?}: {why}");
        assert!(!way[0].starts_with("device") || why.contains("open: 0xc0000022"), "the device itself says no: {way:?}: {why}");
    }
}

/// One that may use the graphics card can make a socket, and nothing goes through it.
#[test]
fn nothing_leaves_one_that_draws() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let (tcp, udp) = (l.local_addr().unwrap().to_string(), u.local_addr().unwrap().to_string());
    let c = Case::new("draws", &[], &[], Some(1 << 30));
    let room = c.sandbox.clone().alone(true).draws(true).room(1).unwrap();
    for way in [&["connect", &tcp][..], &["device", &tcp]] {
        let (code, why) = c.run_in(&room, way);
        assert_eq!(code, STOPPED, "{way:?}: {why}");
    }
    c.run_in(&room, &["send", &udp]);
    std::thread::sleep(Duration::from_millis(300));
    l.set_nonblocking(true).unwrap();
    assert!(l.accept().is_err(), "somebody came");
    u.set_nonblocking(true).unwrap();
    assert!(u.recv(&mut [0; 8]).is_err(), "something came");
    // A computer without a graphics card draws nowhere.
    for way in ["draw", "draw-gl"] {
        assert_eq!(c.run_in(&room, &[way]).0, bare(&[way]), "{way}");
    }
}

#[test]
fn no_programs_of_its_own() {
    let c = Case::new("programs", &[], &[], None);
    let (code, why) = c.run(&["spawn"]);
    assert_eq!(code, STOPPED, "it started a program: {why}");
    assert_eq!(bare(&["spawn"]), GOT_OUT, "outside, the probe can");
}

#[test]
fn memory_is_held_to_its_limit() {
    let c = Case::new("memory", &[], &[], Some(64 << 20));
    assert_eq!(c.run(&["alloc", "8"]).0, GOT_OUT, "a little is fine");
    let (code, why) = c.run(&["alloc", "256"]);
    assert_eq!(code, STOPPED, "it committed 256 MB of a 64 MB limit: {why}");
    assert_eq!(bare(&["alloc", "256"]), GOT_OUT, "outside, the probe can");
}

#[test]
fn killing_it_ends_it() {
    let c = Case::new("kill", &[], &[], None);
    let launch = Launch { program: probe(), args: vec!["sleep".into(), "60".into()], ..Launch::default() };
    let p = c.sandbox.spawn(&launch, Stdio::default()).unwrap();
    assert_eq!(p.wait(Some(Duration::from_millis(200))).unwrap(), None, "it is still running");
    p.kill().unwrap();
    assert_eq!(p.wait(Some(Duration::from_secs(10))).unwrap(), Some(1));
    assert!(p.peak_memory().unwrap() > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn its_pipe_is_its_only_way_out() {
    use tokio::net::windows::named_pipe::ServerOptions;
    let c = std::sync::Arc::new(Case::new("pipe", &[], &[], None));
    let mine = format!("witty-sandbox-test-{}-mine", std::process::id());
    let other = format!("witty-sandbox-test-{}-other", std::process::id());

    let security = c.sandbox.pipe_security().unwrap();
    let server = security.create(ServerOptions::new().first_pipe_instance(true), &format!(r"\\.\pipe\{mine}")).unwrap();
    let waiting = tokio::spawn(async move { server.connect().await });
    let run = |c: std::sync::Arc<Case>, name: String| tokio::task::spawn_blocking(move || c.run(&["pipe", &name]));
    let (code, why) = run(c.clone(), mine).await.unwrap();
    assert_eq!(code, GOT_OUT, "it couldn't open its own pipe: {why}");
    waiting.await.unwrap().unwrap();

    let _plain = ServerOptions::new().first_pipe_instance(true).create(format!(r"\\.\pipe\{other}")).unwrap();
    let (code, why) = run(c.clone(), other.clone()).await.unwrap();
    assert_eq!(code, STOPPED, "it opened a pipe that wasn't made for it: {why}");
    let out = tokio::task::spawn_blocking(move || bare(&["pipe", &other])).await.unwrap();
    assert_eq!(out, GOT_OUT, "outside, the probe can");
}

#[test]
fn its_app_data_is_its_own() {
    let c = Case::new("appdata", &[], &[], None);
    let (code, said) = c.run(&["env", "LOCALAPPDATA"]);
    assert_eq!(code, GOT_OUT);
    let mine = std::env::var("LOCALAPPDATA").unwrap();
    assert!(said.to_lowercase().starts_with(&format!(r"{}\packages\witty.", mine.to_lowercase())), "{said}");
    assert!(said.ends_with(r"\AC"), "{said}");
}

fn start(room: &Room, args: &[&str], stdio: Stdio) -> Sandboxed {
    let launch = Launch {
        program: probe(),
        args: args.iter().map(Into::into).collect(),
        // Windows' sockets don't start without it.
        env: vec![("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap())],
        dir: None,
    };
    room.spawn(&launch, stdio).unwrap()
}

/// The programs it may start are in the same sandbox: none of the ways out is open to them.
#[test]
fn programs_it_may_start_are_held_too() {
    let (mine, theirs) = (folder(), folder());
    std::fs::write(theirs.path().join("a.txt"), "x").unwrap();
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // Its program is in a folder of its own, as a package is.
    let program = mine.path().join("probe.exe");
    std::fs::copy(probe(), &program).unwrap();
    let mut c = Case::new("children", &[], &[mine.path()], None);
    c.sandbox = c.sandbox.clone().programs(true);
    let run = |args: &[&str], flags: &str| {
        let (mut said, stderr) = std::io::pipe().unwrap();
        let env = vec![("PROBE_FLAGS".into(), flags.into()), ("SystemRoot".into(), std::env::var_os("SystemRoot").unwrap())];
        let launch = Launch { program: program.clone(), args: args.iter().map(Into::into).collect(), env, dir: None };
        let p = c.sandbox.spawn(&launch, Stdio { stderr: Some(stderr.into()), ..Stdio::default() }).unwrap();
        let mut text = String::new();
        said.read_to_string(&mut text).unwrap();
        (p.wait(Some(Duration::from_secs(60))).unwrap().expect("it ends"), text)
    };
    let (own, other) = (mine.path().join("new.txt"), theirs.path().join("new.txt"));
    let at = l.local_addr().unwrap().to_string();
    // With the console of the one that starts it, with none, and with one of its own without a window.
    for flags in ["0", "8", "134217728"] {
        let (code, why) = run(&["again", "write", s(&own)], flags);
        assert_eq!(code, GOT_OUT, "its program works, in its own folder ({flags}): {why}");
        for way in [["read", s(&theirs.path().join("a.txt"))], ["write", s(&other)], ["connect", &at]] {
            assert_eq!(bare(&["again", way[0], way[1]]), GOT_OUT, "outside, the probe can: {way:?}");
            let _ = std::fs::remove_file(&other);
            let (code, why) = run(&["again", way[0], way[1]], flags);
            assert_eq!(code, STOPPED, "its program got out ({flags}): {way:?}: {why}");
            // No access to a file; and to an address, no access or no answer.
            assert!(["os error 5)", "os error 10013)", "timed out", "os error 10060)"].iter().any(|e| why.contains(e)), "{way:?}: {why}");
        }
    }
    // One started outside the job (CREATE_BREAKAWAY_FROM_JOB) would outlive it: it isn't started.
    let (code, why) = run(&["again", "write", s(&own)], "16777216");
    assert!(code != GOT_OUT && why.contains("os error 5)"), "it left the job: {code} {why}");
}

/// Many programs load the system's window library without making a window. They start, also where nobody
/// is signed in, and get nothing of what others have on the screen.
#[test]
fn a_program_that_could_make_windows_starts() {
    let mut c = Case::new("window", &[], &[], None);
    for programs in [false, true] {
        c.sandbox = c.sandbox.clone().programs(programs);
        let (code, why) = c.run(&["window", ""]);
        assert_eq!(code, GOT_OUT, "{why}");
        assert_eq!(bare(&["window", "clipboard"]), GOT_OUT, "outside, the probe can");
        let (code, why) = c.run(&["window", "clipboard"]);
        assert!(code == STOPPED && why.contains("os error 5)"), "it opened the clipboard: {code} {why}");
    }
}

/// One that is alone and doesn't draw is on a desktop the host made for it, also where somebody is signed in, and
/// can't open the one other programs are on.
#[test]
fn one_that_is_alone_has_a_desktop_of_its_own() {
    let mut c = Case::new("desk", &[], &[], None);
    c.sandbox = c.sandbox.clone().alone(true);
    for what in ["", "own"] {
        let (code, why) = c.run(&["window", what]);
        assert_eq!(code, GOT_OUT, "{what}: {why}");
    }
    for what in ["default", "clipboard"] {
        assert_eq!(bare(&["window", what]), GOT_OUT, "outside, the probe can: {what}");
        let (code, why) = c.run(&["window", what]);
        assert!(code == STOPPED && why.contains("os error 5)"), "{what}: {code} {why}");
    }
}

/// What a program of the room starts is of the room: it is listed, and ends with it.
#[test]
fn what_its_programs_start_ends_with_it() {
    let mut c = Case::new("grandchildren", &[], &[], None);
    c.sandbox = c.sandbox.clone().programs(true);
    let room = c.sandbox.room(1).unwrap();
    let mut a = start(&room, &["again", "sleep", "60"], Stdio::default());
    let probes = || {
        let all = room.members().unwrap();
        all.into_iter().filter(|p| *p != a.pid()).filter(|p| image(*p).is_some_and(|i| i.contains("probe"))).collect::<Vec<_>>()
    };
    let until = std::time::Instant::now() + Duration::from_secs(20);
    let child = loop {
        if let Some(p) = probes().first() {
            break *p;
        }
        assert!(std::time::Instant::now() < until, "its program isn't listed");
        std::thread::sleep(Duration::from_millis(50));
    };
    let (told, hears) = std::sync::mpsc::channel();
    a.when_ended(move || told.send(()).unwrap()).unwrap();
    room.kill().unwrap();
    hears.recv_timeout(Duration::from_secs(10)).expect("it ends");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((room.members().unwrap(), image(child)), (vec![], None), "nothing is left");
}

/// The name of a running program's file.
fn image(pid: u32) -> Option<String> {
    let list = std::process::Command::new("tasklist").args(["/fo", "csv", "/nh", "/fi", &format!("pid eq {pid}")]).output().unwrap();
    let list = String::from_utf8_lossy(&list.stdout).into_owned();
    list.starts_with('"').then_some(list)
}

#[test]
fn a_room_lists_its_programs_and_ends_them_together() {
    let c = Case::new("room", &[], &[], None);
    let room = c.sandbox.room(2).unwrap();
    let mut a = start(&room, &["sleep", "60"], Stdio::default());
    let b = start(&room, &["sleep", "60"], Stdio::default());
    let mut all = room.members().unwrap();
    all.sort_unstable();
    let mut want = [a.pid(), b.pid()];
    want.sort_unstable();
    assert_eq!(all, want);
    let third = Launch { program: probe(), args: vec!["sleep".into(), "60".into()], ..Launch::default() };
    assert!(room.spawn(&third, Stdio::default()).is_err(), "a third is one too many");

    let (told, hears) = std::sync::mpsc::channel();
    a.when_ended(move || told.send(()).unwrap()).unwrap();
    assert!(hears.recv_timeout(Duration::from_millis(200)).is_err(), "it still runs");
    room.kill().unwrap();
    hears.recv_timeout(Duration::from_secs(10)).expect("it is told of the end");
    assert_eq!(a.wait(None).unwrap(), Some(1));
    assert_eq!(b.wait(Some(Duration::from_secs(10))).unwrap(), Some(1));
    assert!(room.members().unwrap().is_empty());

    // One that nobody waits for any more is never told of.
    let room = c.sandbox.room(1).unwrap();
    let mut a = start(&room, &["sleep", "60"], Stdio::default());
    let (told, hears) = std::sync::mpsc::channel();
    a.when_ended(move || told.send(()).unwrap()).unwrap();
    drop((a, room));
    assert!(hears.recv().is_err(), "what would hear is gone, and never was called");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_opens_the_pipe_it_makes() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::ClientOptions,
    };
    let (c, other) = (Case::new("serve", &[], &[], None), Case::new("stranger", &[], &[], None));
    let name = format!("witty-sandbox-test-{}-serve", std::process::id());
    let room = c.sandbox.room(1).unwrap();
    let (said, stderr) = std::io::pipe().unwrap();
    let _p = start(&room, &["serve", &name], Stdio { stderr: Some(stderr.into()), ..Stdio::default() });
    let at = c.sandbox.pipe(&name).unwrap();
    assert_eq!(at.inside, format!(r"\\.\pipe\LOCAL\{name}"));
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(said), &mut line).unwrap();
    assert_eq!(line.trim(), "ready");
    let outside = at.outside.strip_prefix(r"\\.\pipe\").unwrap().to_owned();
    let (code, why) = tokio::task::spawn_blocking(move || other.run(&["pipe", &outside])).await.unwrap();
    assert_eq!(code, STOPPED, "another sandbox opened it: {why}");
    let mut pipe = ClientOptions::new().open(&at.outside).unwrap();
    pipe.write_all(b"hello").await.unwrap();
    let mut b = [0; 5];
    pipe.read_exact(&mut b).await.unwrap();
    assert_eq!(&b, b"hello");
}

/// The bridge gives it a port of this computer that leads to the host's pipe, and nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_leads_to_its_pipe() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::ServerOptions,
    };
    let c = std::sync::Arc::new(Case::new("bridge", &[], &[], None));
    let at = format!(r"\\.\pipe\witty-sandbox-test-{}-bridge", std::process::id());
    let mut server = c.sandbox.pipe_security().unwrap().create(ServerOptions::new().first_pipe_instance(true), &at).unwrap();
    // The host answers with more than one buffer holds, and closes the pipe.
    let answers = tokio::spawn(async move {
        server.connect().await.unwrap();
        let mut b = [0; 5];
        server.read_exact(&mut b).await.unwrap();
        server.write_all(&b).await.unwrap();
        server.write_all(&[b'.'; 100_000]).await.unwrap();
        // The other end must have read it all before the pipe goes.
        tokio::time::sleep(Duration::from_millis(500)).await;
    });
    let room = c.sandbox.room(2).unwrap();
    let (out, stdout) = std::io::pipe().unwrap();
    let _bridge = start(&room, &["bridge", &at], Stdio { stdout: Some(stdout.into()), ..Stdio::default() });
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(out), &mut line).unwrap();
    let port = bridge_port(&line).expect("it says its port").to_string();

    let (said, spawned) = tokio::task::spawn_blocking({
        let (c, room, port) = (c.clone(), room.clone(), port.clone());
        move || (c.run_in(&room, &["ask", &port]), c.run_in(&room, &["spawn"]))
    })
    .await
    .unwrap();
    assert_eq!((said.0, said.1.len()), (GOT_OUT, 100_005), "{}", &said.1[..said.1.len().min(200)]);
    assert!(said.1.starts_with("hello."));
    assert_eq!(spawned.0, STOPPED, "the bridge leaves it no place for a program: {}", spawned.1);
    answers.await.unwrap();
    let alone = tokio::task::spawn_blocking(move || c.run(&["loop"])).await.unwrap();
    assert_eq!(alone.0, GOT_OUT, "its own ports are its own: {}", alone.1);
}

/// More connections than the way out takes wait at the bridge's port, and cost it nothing.
#[tokio::test(flavor = "multi_thread")]
async fn the_bridge_passes_on_only_so_many_at_once() {
    use tokio::net::{TcpStream, windows::named_pipe::ServerOptions};
    let at = format!(r"\\.\pipe\witty-sandbox-test-{}-many", std::process::id());
    let mut next = ServerOptions::new().first_pipe_instance(true).create(&at).unwrap();
    let mut bridge = std::process::Command::new(probe()).args(["bridge", &at]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(bridge.stdout.take().unwrap()), &mut line).unwrap();
    let port = bridge_port(&line).expect("it says its port");
    let mut programs = Vec::new();
    for _ in 0..70 {
        programs.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    let mut open = Vec::new();
    while let Ok(r) = tokio::time::timeout(Duration::from_secs(if open.len() < 64 { 30 } else { 1 }), next.connect()).await {
        r.unwrap();
        open.push(std::mem::replace(&mut next, ServerOptions::new().create(&at).unwrap()));
    }
    assert_eq!(open.len(), 64);
    open.pop(); // the proxy is done with one, so another has its place
    tokio::time::timeout(Duration::from_secs(30), next.connect()).await.expect("the next one comes").unwrap();
    bridge.kill().unwrap();
    bridge.wait().unwrap();
}

/// Why the bridge's use counts as the module's: a sandbox doesn't keep its own programs apart.
#[test]
fn programs_of_one_sandbox_can_open_each_other_and_no_other() {
    let (c, other) = (Case::new("apart", &[], &[], None), Case::new("apart-other", &[], &[], None));
    let room = c.sandbox.room(2).unwrap();
    let (mine, theirs) = (start(&room, &["sleep", "60"], Stdio::default()), other.sandbox.room(1).unwrap());
    let theirs = start(&theirs, &["sleep", "60"], Stdio::default());
    let (code, why) = c.run_in(&room, &["take", &mine.pid().to_string()]);
    assert_eq!(code, GOT_OUT, "{why}");
    for pid in [theirs.pid(), std::process::id()] {
        let (code, why) = c.run_in(&room, &["take", &pid.to_string()]);
        assert_eq!(code, STOPPED, "it opened a process outside its sandbox: {why}");
    }
    assert_eq!(bare(&["take", &theirs.pid().to_string()]), GOT_OUT, "outside, the probe can");
}

#[test]
fn the_open_network_is_not_this_computers_ports() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap().to_string();
    let mut c = Case::new("open", &[], &[], None);
    let out = "1.1.1.1:443";
    let (code, why) = c.run(&["connect", out]);
    assert_eq!(code, STOPPED, "it has no network: {why}");
    c.sandbox = c.sandbox.clone().network(Network::Open);
    let (code, why) = c.run(&["connect", &at]);
    assert_eq!(code, STOPPED, "it reached this computer's port: {why}");
    // Only where this computer has the internet itself.
    if bare(&["connect", out]) == GOT_OUT {
        assert_eq!(c.run(&["connect", out]).0, GOT_OUT);
    }
}
