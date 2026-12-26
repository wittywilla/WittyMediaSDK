// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The supervisor, with real processes: this test program, started again as a module.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use witty::{
    Module, Problem, Timestamp,
    host::{HostApi, HostInfo, Token},
    module::JobRun,
};
use witty_hostkit::{
    process::{Asked, Config, Helper, Policy, Process, Program, State},
    token::{Claims, Signer},
};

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
            let (_none, given) = tokio::sync::mpsc::channel(1);
            b.send(boot).unwrap();
            let (h, at) = (std::env::var("WITTY_HOST_SOCKET").unwrap(), std::env::var("WITTY_MODULE_SOCKET").unwrap());
            let m = Module::new().stop(|_| async { std::future::pending().await });
            drop(tokio::spawn(async move { m.serve(&h, &at, (booted, given, end)).await }));
            std::future::pending::<()>().await;
        }
        _ => {
            let m = Module::new()
                .job("crash", |_, _| async { std::process::exit(4) })
                .job("ask-as-itself", |cx, _| async move { cx.host().hello().await.map(drop) })
                .job("env", |_, _| async {
                    let names: Vec<String> = std::env::vars().map(|(k, _)| k).collect();
                    Err(Problem::new(400, "X1", "env", names.join(" ")))
                })
                .job("helper-env", |_, _| async {
                    let get = |k: &str| std::env::var(k).unwrap_or_else(|_| "-".into());
                    let said = [witty::env::BUNDLED, "LD_LIBRARY_PATH", witty::env::USER_LIBRARY].map(get).join("|");
                    Err(Problem::new(400, "X1", "env", said))
                })
                .job("raw-env", |_, _| async {
                    Err(Problem::new(400, "X1", "env", format!("{:?}", std::env::var_os(witty::env::BUNDLED))))
                })
                .job("grow", |_, _| async {
                    let mut kept = vec![];
                    loop {
                        kept.push(vec![1_u8; 8 << 20]);
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .job("program", |_, _| async {
                    // The same test program, under the name of the module's program. A sandbox may let
                    // it run only what came with the module.
                    let dir = tempfile::tempdir().unwrap();
                    let program = std::env::var_os("TEST_RUNNER").map_or_else(
                        || {
                            let program = dir.path().join(format!("game-runner{}", std::env::consts::EXE_SUFFIX));
                            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
                            program
                        },
                        Into::into,
                    );
                    let mut c = tokio::process::Command::new(&program);
                    let how = c.args(["child", "--exact", "--nocapture"]).env("TEST_CHILD", "eat").status().await.unwrap();
                    Err(Problem::new(400, "X1", "ended", format!("success {}", how.success())))
                })
                .job("ask-host", |_, _| async {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut c = witty::socket::connect(&std::env::var(witty::env::HOST_SOCKET).unwrap()).await.unwrap();
                    c.write_all(b"hello").await.unwrap();
                    let mut b = [0; 5];
                    c.read_exact(&mut b).await.unwrap();
                    Err(Problem::new(400, "X1", "said", String::from_utf8_lossy(&b)))
                })
                .job("way-out", |_, _| async {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let proxy = std::env::var("HTTPS_PROXY").unwrap();
                    let (who, at) = proxy.strip_prefix("http://").unwrap().split_once('@').unwrap();
                    let mut c = tokio::net::TcpStream::connect(at).await.unwrap();
                    let auth = base64(who.as_bytes());
                    let ask = format!("CONNECT 127.0.0.1:80 HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n");
                    c.write_all(ask.as_bytes()).await.unwrap();
                    let mut said = String::new();
                    c.read_to_string(&mut said).await.unwrap();
                    Err(Problem::new(400, "X1", "said", said.lines().next().unwrap_or_default()))
                })
                .job("slow", |_, _| async {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    Ok(())
                });
            let _ = m.run().await;
        }
    }
}

fn base64(b: &[u8]) -> String {
    const ALL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = c.iter().chain([0, 0].iter()).take(3).fold(0, |n, b| n << 8 | usize::from(*b));
            [18, 12, 6, 0].iter().enumerate().map(|(i, s)| if i > c.len() { '=' } else { ALL[n >> s & 63].into() }).collect::<Vec<char>>()
        })
        .collect()
}

struct Run {
    p: Process,
    log: Arc<Mutex<Vec<String>>>,
    states: Arc<Mutex<Vec<State>>>,
    _dir: tempfile::TempDir,
}

fn run(how: &str, always: bool, change: impl FnOnce(&mut Policy)) -> Run {
    run_as(how, always, change, None, |_| {})
}

fn run_as(how: &str, always: bool, change: impl FnOnce(&mut Policy), helper: Option<Helper>, also: impl FnOnce(&mut Config)) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let (log, states) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
    let mut policy = Policy { pause: Duration::from_millis(50), stop: Duration::from_millis(500), ..Default::default() };
    change(&mut policy);
    let (l, s) = (log.clone(), states.clone());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let mut c = Config {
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
        sandbox: None,
        before: None,
        token: Arc::new(|| ("t".into(), Timestamp::now() + Duration::from_secs(900))),
        log_topics: Arc::new(Vec::new),
        log: Arc::new(move |line| l.lock().unwrap().push(line)),
        changed: Arc::new(move |(state, _)| s.lock().unwrap().push(state)),
    };
    also(&mut c);
    Run { p: Process::new(c), log, states, _dir: dir }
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

/// A host that checks and makes tokens as a server does. How often a process renewed its own is counted.
struct Checks(Arc<Signer>, Arc<AtomicUsize>);

/// How long a token lasts here.
const SHORT: Duration = Duration::from_secs(2);

impl HostApi for Checks {
    type Ctx = Claims;
    async fn hello(&self, _: Claims) -> Result<HostInfo, Problem> {
        Ok(HostInfo::default())
    }
    async fn renew_token(&self, c: Claims) -> Result<Token, Problem> {
        self.1.fetch_add(1, Ordering::SeqCst);
        let (token, expires) = self.0.mint(c, SHORT);
        Ok(Token { token, expires })
    }
}

/// A module whose tokens last two seconds, under a host that checks them.
fn checked() -> (Run, Arc<AtomicUsize>) {
    let (signer, renewals) = (Arc::new(Signer::default()), Arc::new(AtomicUsize::new(0)));
    let r = run_as(
        "module",
        false,
        |_| {},
        None,
        |c| {
            let claims = Claims { module: "test".into(), process: "main".into(), person: None, capabilities: vec![] };
            let s = signer.clone();
            c.token = Arc::new(move || s.mint(claims.clone(), SHORT));
            let s = signer.clone();
            let guard = move |op: &'static witty_api::Operation, p: &axum::http::request::Parts| s.guard(op, p);
            let router = witty_api::host::router(Arc::new(Checks(signer.clone(), renewals.clone())), guard);
            tokio::spawn(axum::serve(witty::socket::Listener::bind(&c.host).unwrap(), router).into_future());
        },
    );
    (r, renewals)
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_was_idle_for_longer_than_its_token_lasts_still_asks_the_host() {
    let (r, renewals) = checked();
    job(&r.p, "ask-as-itself").await.unwrap();
    tokio::time::sleep(SHORT * 3).await;
    job(&r.p, "ask-as-itself").await.unwrap();
    assert!(renewals.load(Ordering::SeqCst) > 0, "it renewed it while it was idle");
    r.p.stop().await;
}

/// As when the computer sleeps: nothing of it runs while its token runs out.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn one_that_stood_still_for_longer_than_its_token_lasts_still_asks_the_host() {
    let (r, _) = checked();
    job(&r.p, "ask-as-itself").await.unwrap();
    let pid = r.p.pid().unwrap().to_string();
    let tell = |what: &str| assert!(std::process::Command::new("kill").args([what, &pid]).status().unwrap().success());
    tell("-STOP");
    tokio::time::sleep(SHORT * 2).await;
    tell("-CONT");
    job(&r.p, "ask-as-itself").await.unwrap();
    assert_eq!(r.p.pid().unwrap().to_string(), pid, "the same process, not a new one");
    r.p.stop().await;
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
        let r = run_as("module", false, |_| {}, Some(Helper { dir: bundled.clone(), user_library }), |_| {});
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

/// On Unix a path is bytes, and needn't be UTF-8.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_of_any_name_is_passed_on_as_it_is() {
    use std::os::unix::ffi::OsStrExt;
    let dir = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/caf\xe9")).to_owned();
    let r = run_as("module", false, |_| {}, Some(Helper { dir, user_library: None }), |_| {});
    let said = job(&r.p, "raw-env").await.unwrap_err().detail;
    assert!(said.contains(r"/caf\xE9"), "{said}");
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

#[tokio::test(flavor = "multi_thread")]
async fn it_is_looked_at_before_each_start() {
    let (fine, looks) = (Arc::new(std::sync::atomic::AtomicBool::new(true)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    let (f, l) = (fine.clone(), looks.clone());
    let r = run_as(
        "module",
        false,
        |_| {},
        None,
        |c| {
            c.before = Some(Arc::new(move || {
                l.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if f.load(std::sync::atomic::Ordering::SeqCst) { Ok(()) } else { Err("its files changed".into()) }
            }));
        },
    );
    drop(r.p.acquire().await.unwrap());
    assert_eq!(looks.load(std::sync::atomic::Ordering::SeqCst), 1);
    fine.store(false, std::sync::atomic::Ordering::SeqCst);
    job(&r.p, "crash").await.unwrap_err();
    until("the crash is noticed", || r.p.state() != State::Running).await;
    job(&r.p, "slow").await.unwrap_err();
    until("it isn't started again", || r.p.why().contains("its files changed")).await;
    assert_eq!(r.p.pid(), None);
    r.p.stop().await;
}

/// The same supervisor, with the module in a sandbox put round it.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod contained {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use witty_hostkit::{
        contained::{Bridge, Contained, Sandbox, bridge_if_asked, listen},
        egress::{Allowed, Egress},
    };

    /// Not a test: the bridge. Without its variable it does nothing.
    #[test]
    fn bridge() {
        println!(); // the test's name is on this line
        bridge_if_asked();
    }

    /// Not a test: a bridge that ends soon.
    #[test]
    fn short_bridge() {
        println!();
        // Only as a bridge: here it would end every other test, and call that a success.
        if std::env::var_os("WITTY_BRIDGE").is_some() {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(2));
                std::process::exit(0);
            });
        }
        bridge_if_asked();
    }

    /// Not a test: a bridge that takes memory until it is ended.
    #[test]
    fn greedy_bridge() {
        println!();
        if std::env::var_os("WITTY_BRIDGE").is_some() {
            std::thread::spawn(|| {
                let mut kept = vec![];
                loop {
                    kept.push(vec![1_u8; 8 << 20]);
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
        bridge_if_asked();
    }

    /// A sandbox, and the folder its program is in. Its permissions go with it.
    struct Case {
        sandbox: Sandbox,
        program: String,
        dir: tempfile::TempDir,
    }

    impl Case {
        fn new(name: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join(format!("module{}", std::env::consts::EXE_SUFFIX));
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
            let sandbox = Sandbox::new(&format!("test-{}-{name}", std::process::id())).read(dir.path());
            // A system may lack a layer, and these tests are of the supervisor.
            let sandbox = sandbox.refused().into_iter().fold(sandbox, Sandbox::without);
            Self { sandbox, program: program.to_string_lossy().into_owned(), dir }
        }

        /// Runs the module in it, in a folder of its own.
        fn run(&self, change: impl FnOnce(&mut Policy), bridge: Option<Bridge>, also: impl FnOnce(&mut Config)) -> Run {
            run_as("module", false, change, None, |c| {
                let sandbox = self.sandbox.clone().write(&c.dir);
                sandbox.prepare().unwrap();
                c.command[0] = self.program.clone();
                c.sandbox = Some(Contained { sandbox, bridge });
                also(c);
            })
        }
    }

    impl Drop for Case {
        fn drop(&mut self) {
            let _ = witty_sandbox::remove(self.sandbox.name(), &[self.dir.path()]);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_answers_stops_and_starts_again() {
        let c = Case::new("answers");
        let r = c.run(|_| {}, None, |_| {});
        if let Err(e) = job(&r.p, "slow").await {
            panic!("{e}: {}", r.log.lock().unwrap().join("\n"));
        }
        let first = r.p.pid();
        job(&r.p, "crash").await.unwrap_err();
        until("the crash is noticed, and how it ended", || r.p.why().contains("exit code: 4")).await;
        job(&r.p, "slow").await.unwrap();
        assert_ne!(r.p.pid(), first, "it was started again");
        r.p.stop().await;
        assert_eq!((r.p.state(), r.p.pid()), (State::Stopped, None));
    }

    /// The host's pipe, for a module's sandbox: it answers with what it hears.
    #[tokio::test(flavor = "multi_thread")]
    async fn it_reaches_the_host_and_its_way_out_and_no_other_does() {
        let (c, other) = (Case::new("reaches"), Case::new("other"));
        let at = witty::socket::address(c.dir.path(), "api");
        c.sandbox.prepare().unwrap();
        let mut l = listen(&c.sandbox, &at).unwrap();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = axum::serve::Listener::accept(&mut l).await;
                tokio::spawn(async move {
                    let mut b = [0; 5];
                    s.read_exact(&mut b).await.unwrap();
                    s.write_all(&b).await.unwrap();
                    let _ = s.read(&mut b).await;
                });
            }
        });

        let asked = Arc::new(Mutex::new(vec![]));
        let a = asked.clone();
        let out = Egress::start(Allowed::Hosts(vec!["example.com".into()]), move |x| a.lock().unwrap().push((x.host, x.port))).unwrap();
        let pipe = witty::socket::address(c.dir.path(), "out");
        out.serve(listen(&c.sandbox, &pipe).unwrap());
        let command = [&c.program, "contained::bridge", "--exact", "--nocapture"].map(Into::into).into();
        let r = c.run(
            |_| {},
            Some(Bridge { command, pipe, port: out.port() }),
            |c| {
                c.host = at.clone();
                c.env.extend(out.env());
            },
        );
        // Twice, as each connection has a new instance of the pipe.
        for _ in 0..2 {
            let said = job(&r.p, "ask-host").await.unwrap_err().detail;
            assert_eq!(said, "hello", "{}", r.log.lock().unwrap().join("\n"));
            let said = job(&r.p, "way-out").await.unwrap_err().detail;
            assert!(said.starts_with("HTTP/1.1 403"), "the proxy answers, and refuses this computer: {said}");
        }
        assert_eq!(*asked.lock().unwrap(), [("127.0.0.1".to_owned(), 80), ("127.0.0.1".to_owned(), 80)]);
        assert!(r.p.programs().is_empty(), "the bridge isn't one of the module's programs");
        r.p.stop().await;

        if !cfg!(windows) {
            return; // there a sandbox reaches the sockets it is given, and this would give it one
        }
        let r = other.run(|_| {}, None, |c| c.host = at.clone());
        job(&r.p, "ask-host").await.unwrap_err();
        assert!(r.log.lock().unwrap().join("\n").contains("PermissionDenied"), "{:?}", r.log.lock().unwrap());
        r.p.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_whose_bridge_ends_starts_again() {
        let c = Case::new("bridge-ends");
        if !c.sandbox.own_ports() {
            return; // there is no bridge
        }
        let way = witty::socket::address(c.dir.path(), "way");
        let _way = listen(&c.sandbox, &way).unwrap(); // a sandbox isn't given a socket that isn't there
        let bridge = |test: &str| {
            let command = [&c.program, test, "--exact", "--nocapture"].map(Into::into).into();
            Some(Bridge { command, pipe: way.clone(), port: 1 })
        };
        let r = c.run(|_| {}, bridge("contained::short_bridge"), |_| {});
        drop(r.p.acquire().await.unwrap());
        let first = r.p.pid();
        until("it ends with its bridge", || r.p.state() == State::Waiting).await;
        assert!(r.p.why().contains("bridge"), "{}", r.p.why());
        assert!(r.log.lock().unwrap().iter().any(|l| l.contains("its bridge to its way out ended")), "{:?}", r.log.lock().unwrap());
        drop(r.p.acquire().await.unwrap());
        assert_ne!(r.p.pid(), first);
        r.log.lock().unwrap().clear();
        r.p.stop().await;
        assert!(
            !r.log.lock().unwrap().iter().any(|l| l.contains("bridge")),
            "one the host stops isn't told of: {:?}",
            r.log.lock().unwrap()
        );

        let r = c.run(|p| p.start = Duration::from_secs(3), bridge("no_such_test"), |_| {});
        assert!(r.p.acquire().await.is_err(), "it isn't started without its way out");
        assert!(r.p.why().contains("bridge"), "{}", r.p.why());
        r.p.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_its_bridge_uses_is_in_its_budget() {
        let c = Case::new("bridge-budget");
        if !c.sandbox.own_ports() {
            return; // there is no bridge
        }
        let command = [&c.program, "contained::greedy_bridge", "--exact", "--nocapture"].map(Into::into).into();
        let way = witty::socket::address(c.dir.path(), "way");
        let _way = listen(&c.sandbox, &way).unwrap();
        let bridge = Bridge { command, pipe: way, port: 1 };
        let r = c.run(|p| (p.memory, p.measure) = (Some(200 << 20), Duration::from_millis(100)), Some(bridge), |_| {});
        drop(r.p.acquire().await.unwrap());
        until("it is over its budget", || r.p.state() == State::Waiting).await;
        assert!(r.p.why().contains("WM5005"), "{}", r.p.why());
        r.p.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_it_starts_has_limits_of_its_own() {
        let mut c = Case::new("limits");
        c.sandbox = c.sandbox.clone().programs(true);
        let runner = c.dir.path().join(format!("game-runner{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(&c.program, &runner).unwrap();
        let r = c.run(
            |p| {
                (p.memory, p.measure) = (Some(100 << 20), Duration::from_millis(100));
                p.programs = vec![Program { name: "game-runner".into(), memory: Some(300 << 20), cpu: None }];
            },
            None,
            |c| c.env.push(("TEST_RUNNER".into(), runner.to_string_lossy().into_owned())),
        );
        drop(r.p.acquire().await.unwrap());
        let first = r.p.pid();
        let ended = job(&r.p, "program").await.unwrap_err();
        assert_eq!(ended.detail, "success false", "{}", r.log.lock().unwrap().join("\n"));
        assert_eq!((r.p.state(), r.p.pid()), (State::Running, first), "the module goes on");
        let log = r.log.lock().unwrap().join("\n");
        assert!(log.contains("game-runner") && log.contains("WM5012") && !log.contains("WM5005"), "{log}");
        r.p.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_without_its_folders_is_not_started() {
        let r = run_as(
            "module",
            false,
            |_| {},
            None,
            |c| {
                c.sandbox = Some(Contained { sandbox: Sandbox::new(&format!("test-{}-unprepared", std::process::id())), bridge: None });
            },
        );
        assert!(r.p.acquire().await.is_err(), "it isn't started without its sandbox");
        r.p.stop().await;
    }
}
