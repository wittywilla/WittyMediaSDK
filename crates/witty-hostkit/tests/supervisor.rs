// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The supervisor, with real processes: this test program, started again as a module.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use witty::{Module, Problem, Timestamp, module::JobRun};
use witty_hostkit::process::{Asked, Config, Helper, Policy, Process, Program, State};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    let Ok(how) = std::env::var("TEST_CHILD") else { return };
    match how.as_str() {
        "exit" => std::process::exit(3),
        // A program the module starts: it takes memory until it is ended.
        "eat" => {
            let mut kept = vec![];
            loop {
                kept.push(vec![1_u8; 8 << 20]);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        "silent" => std::future::pending::<()>().await,
        // Never ready, and takes a moment to end once it is asked to.
        "late" => {
            #[cfg(unix)]
            let _term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
            std::fs::write("begun", "").unwrap();
            tokio::task::spawn_blocking(|| std::io::copy(&mut std::io::stdin(), &mut std::io::sink())).await.unwrap().unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            std::fs::write("ended", "").unwrap();
        }
        #[cfg(unix)]
        "stubborn" => {
            // Ignores everything asked of it, and starts a program of its own.
            let _ = std::process::Command::new("sleep").arg("60").spawn();
            tokio::spawn(async {
                let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
                while term.recv().await.is_some() {}
            });
            let boot = std::io::stdin().lines().next().unwrap().unwrap();
            let boot: witty::Boot = serde_json::from_str(&boot).unwrap();
            let (b, booted) = tokio::sync::oneshot::channel();
            let (_never, end) = tokio::sync::oneshot::channel();
            b.send(boot).unwrap();
            let (h, at) = (std::env::var("WITTY_HOST_SOCKET").unwrap(), std::env::var("WITTY_MODULE_SOCKET").unwrap());
            let m = Module::new().stop(|_| async { std::future::pending().await });
            drop(tokio::spawn(async move { m.serve(&h, &at, (booted, end)).await }));
            std::future::pending::<()>().await;
        }
        _ => {
            let m = Module::new()
                .job("crash", |_, _| async { std::process::exit(4) })
                .job("env", |_, _| async {
                    let names: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
                    Err(Problem::new(400, "X1", "env", names.join(" ")))
                })
                .job("helper-env", |_, _| async {
                    let get = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
                    let said = [witty::env::BUNDLED, "LD_LIBRARY_PATH", witty::env::USER_LIBRARY].map(get).join("|");
                    Err(Problem::new(400, "X1", "env", said))
                })
                .job("grow", |_, _| async {
                    let mut kept = vec![];
                    loop {
                        kept.push(vec![1_u8; 8 << 20]);
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .job("program", |_, _| async {
                    // The same test program, under the name of the module's program.
                    let me = std::env::current_exe().unwrap();
                    let dir = tempfile::tempdir().unwrap();
                    let program = dir.path().join(format!("game-runner{}", std::env::consts::EXE_SUFFIX));
                    std::fs::copy(me, &program).unwrap();
                    let mut c = tokio::process::Command::new(&program);
                    let how = c.args(["child", "--exact", "--nocapture"]).env("TEST_CHILD", "eat").status().await.unwrap();
                    Err(Problem::new(400, "X1", "ended", format!("success {}", how.success())))
                })
                .job("slow", |_, _| async {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    Ok(())
                });
            let _ = m.run().await;
        }
    }
}

struct Run {
    p: Process,
    log: Arc<Mutex<Vec<String>>>,
    states: Arc<Mutex<Vec<State>>>,
    _dir: tempfile::TempDir,
}

fn run(how: &str, always: bool, change: impl FnOnce(&mut Policy)) -> Run {
    run_as(how, always, change, None)
}

fn run_as(how: &str, always: bool, change: impl FnOnce(&mut Policy), helper: Option<Helper>) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let (log, states) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
    let mut policy = Policy { pause: Duration::from_millis(50), stop: Duration::from_millis(500), ..Default::default() };
    change(&mut policy);
    let (l, s) = (log.clone(), states.clone());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let p = Process::new(Config {
        module: "test".into(),
        name: "main".into(),
        command: [&exe, "--exact", "child", "--nocapture"].map(Into::into).into(),
        dir: dir.path().into(),
        env: vec![("TEST_CHILD".into(), how.into())],
        socket: witty::socket::address(dir.path(), "main"),
        host: witty::socket::address(dir.path(), "host"),
        always,
        unless: None,
        policy,
        helper,
        token: Arc::new(|| ("t".into(), Timestamp::now() + Duration::from_secs(900))),
        log: Arc::new(move |line| l.lock().unwrap().push(line)),
        changed: Arc::new(move |(state, _)| s.lock().unwrap().push(state)),
    });
    Run { p, log, states, _dir: dir }
}

async fn job(p: &Process, id: &str) -> Result<(), Problem> {
    let l = p.acquire().await?;
    l.client(&Asked::default())?.run_job(id, &JobRun::default()).await.map(drop)
}

async fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_call_starts_it_once_for_everyone() {
    let r = run("module", false, |_| {});
    r.p.start();
    assert_eq!((r.p.state(), r.p.pid()), (State::Stopped, None), "only an always-on one starts by itself");
    let calls: Vec<_> = (0..10)
        .map(|_| {
            let p = r.p.clone();
            tokio::spawn(async move { p.acquire().await.map(drop) })
        })
        .collect();
    for c in calls {
        c.await.unwrap().unwrap();
    }
    assert_eq!(*r.states.lock().unwrap(), [State::Starting, State::Running]);
    r.p.stop().await;
    assert_eq!(r.p.state(), State::Stopped);
    assert_eq!(r.p.acquire().await.unwrap_err().code, "WM5004");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_gets_little_of_the_hosts_environment() {
    let r = run("module", false, |_| {});
    let e = job(&r.p, "env").await.unwrap_err();
    assert!(e.detail.contains("WITTY_PROCESS") && e.detail.contains("PATH"), "{e}");
    assert!(!e.detail.contains("CARGO"), "{e}");
    r.p.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_gets_its_bundled_folder_and_the_users_library_and_no_other() {
    let d = tempfile::tempdir().unwrap();
    let lib = d.path().join(if cfg!(windows) { "mine.dll" } else { "libmine.so" });
    std::fs::write(&lib, b"a library").unwrap();
    let bundled = d.path().join("bundled").join(witty_hostkit::process::platform());
    let env = async |user_library: Option<std::path::PathBuf>| {
        let r = run_as("module", false, |_| {}, Some(Helper { dir: bundled.clone(), user_library }));
        let e = job(&r.p, "env").await.unwrap_err();
        assert!(!e.detail.contains("CARGO"), "{e}");
        let said = job(&r.p, "helper-env").await.unwrap_err().detail;
        let log = r.log.lock().unwrap().join("\n");
        r.p.stop().await;
        (said.split('|').map(str::to_owned).collect::<Vec<_>>(), log)
    };
    let dir = bundled.to_string_lossy().into_owned();
    let ld = if cfg!(target_os = "linux") { dir.clone() } else { "-".into() };
    let (said, _) = env(Some(lib.clone())).await;
    assert_eq!(said, [dir.clone(), ld.clone(), lib.to_string_lossy().into_owned()]);
    let (said, _) = env(None).await;
    assert_eq!(said, [dir.clone(), ld.clone(), "-".to_owned()]);
    // A library that isn't there, a folder, or a path that isn't absolute is never given, and
    // the log says why.
    for wrong in [d.path().join("gone.so"), d.path().to_path_buf(), std::path::PathBuf::from("libmine.so")] {
        let (said, log) = env(Some(wrong.clone())).await;
        assert_eq!(said, [dir.clone(), ld.clone(), "-".to_owned()], "{}", wrong.display());
        assert!(log.contains("The library an administrator supplied isn't given"), "{log}");
    }
    // Any other process gets none of it.
    let r = run("module", false, |_| {});
    assert_eq!(job(&r.p, "helper-env").await.unwrap_err().detail, "-|-|-");
    r.p.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_is_followed_by_a_new_start() {
    let r = run("module", false, |_| {});
    let first = { r.p.acquire().await.unwrap() };
    let pid = r.p.pid();
    drop(first);
    assert_eq!(job(&r.p, "crash").await.unwrap_err().code, "WM3005");
    until("it is noticed", || r.p.state() != State::Running).await;
    job(&r.p, "slow").await.unwrap();
    assert_ne!(r.p.pid(), pid);
    r.p.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_keeps_crashing_is_turned_off() {
    let r = run("exit", true, |p| (p.pause, p.crashes) = (Duration::from_millis(5), 3));
    r.p.start();
    until("it is turned off", || r.p.state() == State::Disabled).await;
    let e = r.p.acquire().await.unwrap_err();
    assert_eq!(e.code, "WM5003");
    assert!(e.detail.contains("3 times"), "{e}");
    assert_eq!(r.states.lock().unwrap().iter().filter(|s| **s == State::Starting).count(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_never_answers_is_ended() {
    let r = run("silent", false, |p| p.start = Duration::from_millis(400));
    let e = r.p.acquire().await.unwrap_err();
    assert_eq!(e.code, "WM5001");
    assert!(e.detail.contains("wasn't ready"), "{e}");
    r.p.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_one_that_is_starting_waits_for_its_end_and_not_for_its_start() {
    let r = run("late", false, |p| (p.start, p.stop) = (Duration::from_secs(60), Duration::from_secs(30)));
    let p = r.p.clone();
    let call = tokio::spawn(async move { p.acquire().await.map(drop) });
    until("it runs", || r._dir.path().join("begun").exists()).await;
    let start = Instant::now();
    let other = r.p.clone();
    tokio::join!(r.p.stop(), async {
        other.stop().await;
        assert!(r._dir.path().join("ended").exists(), "everyone who stops it waits");
    });
    assert!(r._dir.path().join("ended").exists(), "it has ended when stop returns");
    assert!(start.elapsed() < Duration::from_secs(20), "it didn't wait for the start to give up");
    assert_eq!(r.p.state(), State::Stopped);
    assert_eq!(call.await.unwrap().unwrap_err().code, "WM5004");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_one_stops_and_a_busy_one_does_not() {
    let r = run("module", false, |p| p.idle = Some(Duration::from_millis(200)));
    job(&r.p, "slow").await.expect("it lasts longer than the idle time");
    until("it stops", || r.p.state() == State::Stopped).await;
    job(&r.p, "slow").await.expect("and it starts again");
    r.p.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_stubborn_one_is_killed_with_what_it_started() {
    let r = run("stubborn", false, |_| {});
    drop(r.p.acquire().await.unwrap());
    let group = r.p.pid().unwrap();
    r.p.stop().await;
    assert!(r.log.lock().unwrap().iter().any(|l| l.contains("still running")), "{:?}", r.log.lock().unwrap());
    let left = std::process::Command::new("pgrep").args(["-g", &group.to_string()]).output().unwrap();
    assert!(left.stdout.is_empty(), "left running: {}", String::from_utf8_lossy(&left.stdout));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_with_limits_of_its_own_is_ended_alone() {
    let r = run("module", false, |p| {
        (p.memory, p.measure) = (Some(100 << 20), Duration::from_millis(100));
        p.programs = vec![Program { name: "game-runner".into(), memory: Some(300 << 20), cpu: None }];
    });
    drop(r.p.acquire().await.unwrap());
    let first = r.p.pid();
    // The program goes past what the module itself may hold, and then past its own limit.
    let ended = job(&r.p, "program").await.unwrap_err();
    assert_eq!(ended.detail, "success false", "{}", r.log.lock().unwrap().join("\n"));
    assert_eq!((r.p.state(), r.p.pid()), (State::Running, first), "the module goes on");
    let log = r.log.lock().unwrap().join("\n");
    assert!(log.contains("game-runner") && log.contains("WM5012") && !log.contains("WM5005"), "{log}");
    assert!(r.p.programs().is_empty());
    r.p.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_over_its_memory_budget_is_ended() {
    let r = run("module", false, |p| (p.memory, p.measure) = (Some(100 << 20), Duration::from_millis(100)));
    drop(r.p.acquire().await.unwrap());
    let u = r.p.usage().unwrap();
    assert!(u.memory > 0 && u.memory < 100 << 20, "{u:?}");
    job(&r.p, "grow").await.unwrap_err();
    until("it is noticed", || r.p.state() != State::Running).await;
    assert!(r.p.why().contains("WM5005"), "{}", r.p.why());
    r.p.stop().await;
}
