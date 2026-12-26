// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The supervisor of one program.

use crate::{
    contained::{Contained, Vars},
    usage::{self, Usage},
};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use jiff::Timestamp;
use std::{
    collections::HashMap,
    ffi::OsString,
    fmt,
    path::PathBuf,
    pin::Pin,
    process::Stdio,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    process::Command,
    sync::watch,
};
use witty_api::{
    Caller, Problem,
    host::Token,
    module::{HealthStatus, ModuleClient, RequestContext},
    rt::{self, Http},
};

#[cfg(windows)]
use std::os::windows::process::ExitStatusExt;

/// What a process is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// It isn't running. The next call starts it.
    Stopped,
    /// It was started, and isn't ready yet.
    Starting,
    /// It answers.
    Running,
    /// It crashed, and starts again after a pause.
    Waiting,
    /// It crashed too often.
    Disabled,
}

/// How the supervisor treats a process.
#[derive(Debug, Clone)]
pub struct Policy {
    /// How long it may take to be ready.
    pub start: Duration,
    /// How long without a call before it is stopped. `None` is never.
    pub idle: Option<Duration>,
    /// From being asked to stop to being killed.
    pub stop: Duration,
    /// How often it is asked how it is.
    pub health: Duration,
    /// The pause after the first crash. It doubles.
    pub pause: Duration,
    /// The longest pause.
    pub longest: Duration,
    /// How many crashes within `window` turn it off.
    pub crashes: usize,
    /// See `crashes`.
    pub window: Duration,
    /// The most memory it may hold, in bytes, with what it started.
    pub memory: Option<u64>,
    /// The share of one core it may use for a minute or longer.
    pub cpu: Option<f64>,
    /// The programs it starts that have limits of their own (`programLimits`), and so aren't
    /// counted in its own.
    pub programs: Vec<Program>,
    /// How often that is measured.
    pub measure: Duration,
}

/// What one run of a program the process starts may use.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Its file's name, with no folder and no `.exe`.
    pub name: String,
    /// The most memory a run may hold, in bytes, with what it started.
    pub memory: Option<u64>,
    /// The share of one core a run may use for a minute or longer.
    pub cpu: Option<f64>,
}

impl Default for Policy {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self {
            start: s(10),
            idle: Some(s(300)),
            stop: s(10),
            health: s(30),
            pause: s(1),
            longest: s(300),
            crashes: 5,
            window: s(600),
            memory: None,
            cpu: None,
            programs: Vec::new(),
            measure: s(5),
        }
    }
}

impl Policy {
    /// What a manifest says of one of its processes, and of the programs that process may start.
    pub fn of(m: &witty_manifest::Manifest, name: &str) -> Self {
        let or = Self::default();
        let Some(p) = m.processes.get(name) else { return or };
        let may = m.capabilities(name).iter().any(|c| c == "programs");
        let programs = m.permission("programs").filter(|_| may).map(|q| {
            let one = |(n, l): (&String, &witty_manifest::Limits)| {
                let file = n.strip_prefix("tool:").unwrap_or(n);
                Program { name: file.rsplit('/').next().unwrap_or(file).to_owned(), memory: witty_manifest::size(&l.memory), cpu: l.cpu }
            };
            q.program_limits.iter().map(one).collect()
        });
        Self {
            start: witty_manifest::duration(&p.start_timeout).unwrap_or(or.start),
            idle: witty_manifest::duration(&p.idle_stop).or(or.idle),
            memory: witty_manifest::size(&p.limits.memory),
            cpu: p.limits.cpu,
            programs: programs.unwrap_or_default(),
            ..or
        }
    }
}

type Told<T> = Arc<dyn Fn(T) + Send + Sync>;

/// One program to run.
#[derive(Clone)]
pub struct Config {
    /// The module's id.
    pub module: String,
    /// Which of its processes.
    pub name: String,
    /// The program and its arguments.
    pub command: Vec<String>,
    /// Where it runs.
    pub dir: PathBuf,
    /// Added to the little of the environment a process is given.
    pub env: Vec<(String, String)>,
    /// The address it listens at.
    pub socket: String,
    /// The address of the Host API.
    pub host: String,
    /// It is kept running, not started by the first call.
    pub always: bool,
    /// The optional permission it runs only with (`optIn`), when an administrator refused it. The
    /// process is never started: every call to it answers 403.
    pub unless: Option<String>,
    /// How it is treated.
    pub policy: Policy,
    /// What a helper process (`helper: true`) gets besides; `None` for any other process.
    pub helper: Option<Helper>,
    /// The sandbox it is started in, on Windows, Linux and macOS. `None` starts it as `command` says,
    /// with nothing round it. A process that has one is never started without it.
    pub sandbox: Option<Contained>,
    /// Looked at before each start, such as whether the program's files are the ones that were
    /// installed. What it says instead of `Ok` is why the process isn't started.
    pub before: Option<Before>,
    /// Makes its first token.
    pub token: Arc<dyn Fn() -> (String, Timestamp) + Send + Sync>,
    /// Says which of the module's log topics are on, as it starts.
    pub log_topics: Arc<dyn Fn() -> Vec<String> + Send + Sync>,
    /// Gets each line it prints.
    pub log: Told<String>,
    /// Hears each change, and why.
    pub changed: Told<(State, String)>,
}

/// See [`Config::before`]. It may read a lot, so it is called where that holds nothing up.
pub type Before = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("module", &self.module)
            .field("name", &self.name)
            .field("command", &self.command)
            .finish_non_exhaustive()
    }
}

/// What a helper process is given: its bundled folder and, with `native.userLibrary`, the
/// library an administrator supplied. No system library folder is ever added.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Helper {
    /// The package's `bundled/<platform>/`: `WITTY_BUNDLED`, and on Linux all of
    /// `LD_LIBRARY_PATH`.
    pub dir: PathBuf,
    /// The library an administrator set, when the process has `native.userLibrary`. It is given
    /// as `WITTY_USER_LIBRARY` only when it is an absolute path to a file that is there, checked
    /// at each start; otherwise the process gets nothing, and its log says why.
    pub user_library: Option<PathBuf>,
}

/// The platform this host runs on, as a package names it: `linux-x64`, `linux-armv7`,
/// `macos-arm64`, `windows-x64`…
pub fn platform() -> String {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "arm" => "armv7",
        "x86" => "x86",
        _ => "x64",
    };
    format!("{}-{arch}", std::env::consts::OS)
}

/// The folder of a package's bundled native files for this platform: `<package>/bundled/<platform>`.
pub fn bundled_dir(package: &std::path::Path) -> PathBuf {
    package.join(witty_manifest::BUNDLED).join(platform())
}

/// Replaces the exact tokens `$WITTY_BUNDLED` and `$WITTY_DATA` in a helper's argument with the
/// folders they stand for. A token ends where a name would go on (`$WITTY_DATAX` isn't one), and
/// nothing else is expanded. `data` is `None` when the process has no data folder, and its token
/// stays as it was written.
pub fn expand_arg(arg: &str, bundled: &std::path::Path, data: Option<&std::path::Path>) -> String {
    let (bundled, data) = (bundled.to_string_lossy(), data.map(|d| d.to_string_lossy()));
    let mut out = String::with_capacity(arg.len());
    let mut rest = arg;
    while let Some(at) = rest.find('$') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name = rest[1..].find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(rest.len(), |n| n + 1);
        let by = match &rest[..name] {
            "$WITTY_BUNDLED" => Some(&bundled),
            "$WITTY_DATA" => data.as_ref(),
            _ => None,
        };
        out.push_str(by.map_or(&rest[..name], |b| b.as_ref()));
        rest = &rest[name..];
    }
    out.push_str(rest);
    out
}

/// Checks the library an administrator supplied: an absolute path to a regular file that is
/// there. Gives it, or why not.
pub fn user_library(path: &std::path::Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("{} isn't an absolute path", path.display()));
    }
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => Ok(path.to_path_buf()),
        Ok(_) => Err(format!("{} isn't a file", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Who a call to a module is for.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    /// Who asked, and when the host stops waiting.
    pub context: RequestContext,
    /// The token to act for them.
    pub token: Option<String>,
}

/// Runs one program, and starts it again when it fails. Clones are the same process.
#[derive(Clone)]
pub struct Process(Arc<Inner>);

struct Inner {
    c: Config,
    now: Mutex<Now>,
    state: watch::Sender<State>,
    /// Tells a start under way that the module is being stopped.
    stopping: tokio::sync::Notify,
}

struct Now {
    run: Option<Arc<Life>>,
    crashes: Vec<Instant>,
    fails: u32,
    retry: Instant,
    why: String,
    closed: bool,
    calls: usize,
    used: Instant,
}

/// One life of the program.
struct Life {
    pid: u32,
    /// Where it hears from the host: how to start, and its later tokens. Closed, it ends.
    stdin: tokio::sync::Mutex<Option<Input>>,
    /// When the last token it was given runs out.
    until: Mutex<Timestamp>,
    http: Http,
    secret: String,
    started: Instant,
    /// Why the host ended it, when it did.
    killed: Arc<Mutex<Option<String>>>,
    /// How it ended, once it has.
    ended: watch::Receiver<Option<String>>,
    /// It was told to end. Until its end is noticed it is still the running one, but no call is
    /// sent to it.
    ending: Arc<AtomicBool>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    held: Mutex<Option<Held>>,
}

/// What holds a program, with what it started.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
enum Held {
    /// A job, which ends them when it is closed.
    #[cfg(windows)]
    Job(win32job::Job),
    /// The room of its sandbox, and its bridge there, which is told of as long as it is kept.
    Room { room: witty_sandbox::Room, _bridge: Option<witty_sandbox::Sandboxed> },
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
impl Drop for Held {
    fn drop(&mut self) {
        // A job ends what is in it when it is closed. The room is also held by what waits for the
        // program's end, so it is told to.
        #[cfg_attr(not(windows), allow(irrefutable_let_patterns))]
        if let Self::Room { room, .. } = self {
            let _ = room.kill(); // it may be empty already
        }
    }
}

/// A program that was started, before it is told anything.
struct Begun {
    pid: u32,
    /// Where the host reaches its socket.
    socket: String,
    stdin: Input,
    says: Vec<Output>,
    killed: Arc<Mutex<Option<String>>>,
    ending: Arc<AtomicBool>,
    /// How it ended, once it has. Dropped, it ends the program.
    end: Pin<Box<dyn Future<Output = String> + Send>>,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    held: Option<Held>,
}

impl fmt::Debug for Process {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Process").field(&self.0.c).field(&self.state()).finish()
    }
}

/// The use of a running process for one call. It isn't stopped for being idle until this is
/// dropped, so keep it as long as an answer is still being read.
pub struct Lease {
    process: Process,
    life: Arc<Life>,
}

impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Lease").field(&self.process).finish()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut now = self.process.now();
        now.calls -= 1;
        now.used = Instant::now();
    }
}

impl Lease {
    /// The process it is a lease of.
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// The connection to the process.
    pub fn http(&self) -> &Http {
        &self.life.http
    }

    /// The headers of a call that is for someone.
    pub fn headers(&self, asked: &Asked) -> Result<axum::http::HeaderMap, Problem> {
        let mut h = self.life.bearer()?;
        let value = |s: &str| s.parse().map_err(|_| Problem::mismatch("a header can't hold it"));
        let context = serde_json::to_vec(&asked.context).map_err(|e| Problem::mismatch(e.to_string()))?;
        h.insert(witty_api::wire::headers::CONTEXT, value(&BASE64_URL_SAFE_NO_PAD.encode(context))?);
        if let Some(t) = &asked.token {
            h.insert(witty_api::wire::headers::TOKEN, value(t)?);
        } else if asked.context.person.is_some() {
            // The module would act with its own rights, which may be more than the person's.
            return Err(Problem::mismatch("a call for a person needs the person's token"));
        }
        Ok(h)
    }

    /// The Module API of the process, for calls that are for someone.
    pub fn client(&self, asked: &Asked) -> Result<ModuleClient, Problem> {
        Ok(ModuleClient(Caller::new(self.life.http.clone(), self.headers(asked)?)))
    }
}

/// How long before the last token a process was given runs out it is given the next.
const NEXT: Duration = Duration::from_secs(5 * 60);

impl Life {
    /// Gives the process its next token when the last one nearly ran out, or did: while a computer sleeps, no process can
    /// renew its own. Only the process this host started reads it, on the way it was given the first.
    async fn refresh(&self, token: &(dyn Fn() -> (String, Timestamp) + Send + Sync)) {
        let due = || Timestamp::now() + NEXT >= *self.until.lock().expect("never held over a panic");
        if !due() {
            return;
        }
        let mut stdin = self.stdin.lock().await;
        // Whoever held the lock may have given it one.
        let Some(to) = stdin.as_mut().filter(|_| due()) else { return };
        let (token, expires) = token();
        let Ok(line) = serde_json::to_string(&Token { token, expires }) else { return };
        let given = async {
            to.write_all(format!("{line}\n").as_bytes()).await?;
            to.flush().await
        };
        // One that doesn't read is noticed by its health checks.
        if let Ok(Ok(())) = tokio::time::timeout(Duration::from_secs(2), given).await {
            *self.until.lock().expect("never held over a panic") = expires;
        }
    }

    fn bearer(&self) -> Result<axum::http::HeaderMap, Problem> {
        rt::bearer(&self.secret)
    }

    async fn ended(&self) -> String {
        let mut e = self.ended.clone();
        let s = e.wait_for(Option::is_some).await.map(|s| s.clone().unwrap_or_default());
        s.unwrap_or_else(|_| "it is gone".into())
    }
}

/// How long a call waits for a crashed process to start again, before it fails at once.
const PATIENCE: Duration = Duration::from_secs(5);

impl Process {
    /// Makes a process. Nothing runs until [`start`](Self::start) or the first call.
    pub fn new(c: Config) -> Self {
        let i = Instant::now();
        let now = Now { run: None, crashes: vec![], fails: 0, retry: i, why: String::new(), closed: false, calls: 0, used: i };
        Self(Arc::new(Inner { c, now: Mutex::new(now), state: watch::Sender::new(State::Stopped), stopping: tokio::sync::Notify::new() }))
    }

    /// What it is doing.
    pub fn state(&self) -> State {
        *self.0.state.borrow()
    }

    /// Why it is in its state, when something went wrong.
    pub fn why(&self) -> String {
        self.now().why.clone()
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().expect("never held over a panic")
    }

    /// Changes the state, with the lock held, so changes are seen in their order.
    fn set(&self, now: &mut Now, s: State, why: impl Into<String>) {
        now.why = why.into();
        self.0.state.send_replace(s);
        (self.0.c.changed)((s, now.why.clone()));
    }

    fn problem(&self, code: &str, title: &str, why: &str) -> Problem {
        let who = format!("{}/{}", self.0.c.module, self.0.c.name);
        Problem::new(503, code, title, if why.is_empty() { who } else { format!("{who}: {why}") })
    }

    /// Starts a process that is kept running. Any other starts on its first call.
    pub fn start(&self) {
        if self.0.c.always && self.0.c.unless.is_none() {
            let p = self.clone();
            tokio::spawn(async move { drop(p.acquire().await) });
        }
    }

    /// Makes sure the process runs. Callers that come while it starts wait together, and one that
    /// gives up doesn't stop the start.
    pub async fn acquire(&self) -> Result<Lease, Problem> {
        let lease = self.lease().await?;
        // Its answer may need the host, and the computer may just have woken.
        lease.life.refresh(&*self.0.c.token).await;
        Ok(lease)
    }

    async fn lease(&self) -> Result<Lease, Problem> {
        if let Some(c) = &self.0.c.unless {
            let who = format!("{}/{}", self.0.c.module, self.0.c.name);
            return Err(Problem::new(
                403,
                "WM2003",
                "Capability not granted",
                format!("{who} runs only with {c}, which an administrator refused"),
            ));
        }
        let mut state = self.0.state.subscribe();
        loop {
            let wait = {
                let mut now = self.now();
                let s = *state.borrow_and_update();
                let left = now.retry.saturating_duration_since(Instant::now());
                match s {
                    _ if now.closed => return Err(self.problem("WM5004", "The module is off", "")),
                    State::Disabled => return Err(self.problem("WM5003", "The module is turned off after crashing", &now.why)),
                    // One that was ended, or ended by itself, isn't given out in the moment before
                    // that is noticed: the call waits for the next one instead.
                    State::Running if now.run.as_ref().is_some_and(|l| l.gone()) => Some(GONE),
                    State::Running => {
                        now.calls += 1;
                        let life = now.run.clone().expect("a running process has one");
                        return Ok(Lease { process: self.clone(), life });
                    }
                    State::Starting => None,
                    State::Waiting if left > PATIENCE => {
                        let why = format!("{}; it starts again in {} s", now.why, left.as_secs());
                        return Err(self.problem("WM5002", "The module stopped by itself", &why));
                    }
                    State::Waiting if !left.is_zero() => Some(left),
                    State::Waiting | State::Stopped => {
                        self.set(&mut now, State::Starting, "");
                        tokio::spawn(self.clone().begin());
                        None
                    }
                }
            };
            match wait {
                Some(left) => tokio::time::sleep(left).await,
                None => {
                    let s = state.wait_for(|s| *s != State::Starting).await.map(|s| *s).unwrap_or(State::Stopped);
                    if matches!(s, State::Waiting | State::Disabled) {
                        return Err(self.problem("WM5001", "The module didn't start", &self.why()));
                    }
                }
            }
        }
    }

    async fn begin(self) {
        let life = self.launch().await;
        let failed = match &life {
            Err(e) => Some(e.clone()),
            Ok(l) => tokio::select! {
                r = self.ready(l) => r.err(),
                () = self.0.stopping.notified() => Some("it was stopped while starting".into()),
            },
        };
        if let Ok(l) = life {
            if failed.is_none() {
                let mut now = self.now();
                if !now.closed {
                    now.run = Some(l.clone());
                    now.used = Instant::now();
                    self.set(&mut now, State::Running, "");
                    tokio::spawn(self.clone().watch(l));
                    return;
                }
            }
            // The state changes once the program is gone: the next one uses the same address, and
            // whoever stops it may remove its files.
            self.end(&l).await;
        }
        self.crashed(&mut self.now(), &failed.unwrap_or_default());
    }

    async fn launch(&self) -> Result<Arc<Life>, String> {
        let c = &self.0.c;
        let given = c.env.iter().map(|(k, v)| (k.clone(), v.into()));
        let mut env: Vars = basics().map(|(k, v)| (k.to_owned(), v)).chain(given).collect();
        let mut set = |k: &str, v: OsString| env.push((k.to_owned(), v));
        set(witty_api::wire::env::HOST_SOCKET, c.host.clone().into());
        set(witty_api::wire::env::PROCESS, c.name.clone().into());
        set(witty_api::wire::env::MODULE, c.module.clone().into());
        if let Some(h) = &c.helper {
            set(witty_api::wire::env::BUNDLED, h.dir.clone().into());
            // Only the package's own folder: the system's are never added.
            #[cfg(target_os = "linux")]
            set("LD_LIBRARY_PATH", h.dir.clone().into());
            match h.user_library.as_deref().map(user_library) {
                Some(Ok(p)) => set(witty_api::wire::env::USER_LIBRARY, p.into()),
                Some(Err(why)) => (c.log)(format!("The library an administrator supplied isn't given to {}: {why}", c.name)),
                None => {}
            }
        }
        if let Some(before) = c.before.clone() {
            tokio::task::spawn_blocking(move || before()).await.map_err(|e| e.to_string())??;
        }
        let begun = match &c.sandbox {
            Some(b) => self.contain(b, env).await?,
            None => self.bare(env).await?,
        };
        let (pid, mut stdin, over) = (begun.pid, begun.stdin, begun.end);
        for out in begun.says {
            tokio::spawn(lines(out, c.log.clone()));
        }
        let (token, expires) = (c.token)();
        let secret = crate::secret();
        let boot = serde_json::to_string(&witty_api::wire::Boot { token, expires, secret: secret.clone(), log_topics: (c.log_topics)() })
            .map_err(|e| e.to_string())?;

        let (end, ended) = watch::channel(None);
        tokio::spawn(async move {
            let how = over.await;
            kill_group(pid); // what it started ends with it
            end.send_replace(Some(how));
        });
        // One that ended already has nobody to read this, and is noticed below.
        let _ = stdin.write_all(format!("{boot}\n").as_bytes()).await;
        let _ = stdin.flush().await;
        Ok(Arc::new(Life {
            pid,
            stdin: tokio::sync::Mutex::new(Some(stdin)),
            until: Mutex::new(expires),
            http: Http::new(&begun.socket),
            secret,
            started: Instant::now(),
            killed: begun.killed,
            ended,
            ending: begun.ending,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            held: Mutex::new(begun.held),
        }))
    }

    /// Starts the program as the command says.
    async fn bare(&self, env: Vars) -> Result<Begun, String> {
        let c = &self.0.c;
        let (program, args) = c.command.split_first().ok_or("there is no program to run")?;
        let mut cmd = Command::new(program);
        cmd.args(args).current_dir(&c.dir).env_clear().envs(env).env(witty_api::wire::env::MODULE_SOCKET, &c.socket);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        // Starting a program and putting it in a job can take a while on a busy computer, so
        // neither holds up the async runtime.
        let program = program.clone();
        #[cfg_attr(not(windows), allow(unused_variables))]
        let (mut child, job) = tokio::task::spawn_blocking(move || {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            let alone = witty_sandbox::starting();
            let child = cmd.spawn().map_err(|e| format!("{program}: {e}"))?;
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            drop(alone);
            #[cfg(windows)]
            let job = contain(&child);
            #[cfg(not(windows))]
            let job = ();
            Ok::<_, String>((child, job))
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(Begun {
            pid: child.id().ok_or("it ended at once")?,
            socket: c.socket.clone(),
            stdin: Box::new(child.stdin.take().expect("it is piped")),
            says: [child.stdout.take().map(boxed), child.stderr.take().map(boxed)].into_iter().flatten().collect(),
            killed: Arc::default(),
            ending: Arc::default(),
            end: Box::pin(async move { child.wait().await.map_or_else(|e| e.to_string(), |s| s.to_string()) }),
            #[cfg(windows)]
            held: job.map(Held::Job),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            held: None,
        })
    }

    /// Starts the program in its sandbox.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    async fn contain(&self, b: &Contained, env: Vars) -> Result<Begun, String> {
        let c = &self.0.c;
        // Said at each start, as somebody agreed to it once and others read the log.
        for l in b.sandbox.waived() {
            (c.log)(format!(
                "warning: this process runs with a weaker sandbox, as an administrator agreed: on this system {}",
                l.missing()
            ));
        }
        #[cfg(windows)]
        let (b, env, socket) = {
            let name = c.socket.strip_prefix(r"\\.\pipe\").ok_or("its socket isn't a pipe of this computer")?;
            let at = b.sandbox.pipe(name).map_err(|e| e.to_string())?;
            let mut env = env;
            env.push((witty_api::wire::env::MODULE_SOCKET.to_owned(), at.inside.into()));
            (b, env, at.outside)
        };
        // The one socket of the host's it may open. A host that doesn't answer there has none.
        #[cfg(unix)]
        let b = &{
            let mut b = b.clone();
            if std::path::Path::new(&c.host).exists() {
                b.sandbox = b.sandbox.socket(&c.host);
            }
            b
        };
        let (killed, ending) = (Arc::<Mutex<Option<String>>>::default(), Arc::<AtomicBool>::default());
        let alone = {
            let (killed, ending, log) = (killed.clone(), ending.clone(), c.log.clone());
            move || {
                // When the host ends the process, its bridge goes with it.
                if !ending.load(Ordering::Relaxed) {
                    ended_for(&killed, "its bridge to its way out ended", &log);
                }
            }
        };
        let mut s = crate::contained::start(b, &c.command, &c.dir, env, c.policy.start, alone).await?;
        let (over, ended) = tokio::sync::oneshot::channel();
        let tell = move || {
            let _ = over.send(()); // nobody hears it once the host has let go
        };
        s.process.when_ended(tell).map_err(|e| e.to_string())?;
        Ok(Begun {
            pid: s.process.pid(),
            #[cfg(windows)]
            socket,
            #[cfg(unix)]
            socket: s.room.socket(crate::contained::SOCKET).to_string_lossy().into_owned(),
            stdin: Box::new(s.stdin),
            says: s.says.into_iter().map(boxed).collect(),
            killed,
            ending,
            end: Box::pin(async move {
                let _ = ended.await;
                match s.process.wait(Some(Duration::ZERO)) {
                    #[cfg(windows)]
                    Ok(Some(code)) => std::process::ExitStatus::from_raw(code).to_string(),
                    #[cfg(unix)]
                    Ok(Some(code)) if code > 128 => format!("signal: {}", code - 128),
                    #[cfg(unix)]
                    Ok(Some(code)) => format!("exit code: {code}"),
                    Ok(None) => "it is gone".into(),
                    Err(e) => e.to_string(),
                }
            }),
            held: Some(Held::Room { room: s.room, _bridge: s.bridge }),
        })
    }

    /// This system has no sandbox. One that asks for it isn't started without.
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    async fn contain(&self, _: &Contained, _: Vars) -> Result<Begun, String> {
        Err("this system has no sandbox to start it in".into())
    }

    async fn ready(&self, l: &Life) -> Result<(), String> {
        let within = self.0.c.policy.start;
        let client = ModuleClient(Caller::new(l.http.clone(), l.bearer().map_err(|p| p.to_string())?).within(within));
        let mut last = String::new();
        let asking = async {
            loop {
                match client.ready().await {
                    Ok(h) if h.status != HealthStatus::Failing => return,
                    Ok(h) => last = format!("it says it is failing: {}", h.note.unwrap_or_default()),
                    Err(p) => last = p.to_string(),
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            () = asking => Ok(()),
            how = l.ended() => {
                let killed = l.killed.lock().expect("never held over a panic").take();
                Err(killed.unwrap_or_else(|| format!("it ended while starting ({how})")))
            }
            () = tokio::time::sleep(within) => Err(format!("it wasn't ready after {within:?}: {last}")),
        }
    }

    /// Looks after a running program until it ends.
    async fn watch(self, l: Arc<Life>) {
        let p = &self.0.c.policy;
        let idle = p.idle.filter(|_| !self.0.c.always);
        let every = idle.map_or(p.health, |i| i.min(p.health)).max(Duration::from_millis(1));
        let Ok(bearer) = l.bearer() else { return };
        let client = ModuleClient(Caller::new(l.http.clone(), bearer).within(Duration::from_secs(5)));
        let mut failed = 0;
        let mut meter = Meter::new(p);
        let mut measure = tokio::time::interval(p.measure);
        let mut health = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        loop {
            tokio::select! {
                how = l.ended() => {
                    l.kill();
                    let mut now = self.now();
                    if now.run.as_ref().is_some_and(|r| Arc::ptr_eq(r, &l)) {
                        now.run = None;
                        if l.started.elapsed() > p.window {
                            now.fails = 0;
                        }
                        let killed = l.killed.lock().expect("never held over a panic").take();
                        let why = if now.closed { String::new() } else { killed.unwrap_or_else(|| format!("it ended by itself ({how})")) };
                        self.crashed(&mut now, &why);
                    }
                    return;
                }
                _ = measure.tick(), if p.memory.is_some() || p.cpu.is_some() => {
                    meter.read(&l, &self.0.c.log).await;
                    continue;
                }
                _ = health.tick() => {}
            }
            l.refresh(&*self.0.c.token).await;
            let busy = match client.health().await {
                Ok(h) if h.status != HealthStatus::Failing => h.busy == Some(true),
                _ => {
                    failed += 1;
                    if failed >= 3 {
                        l.kill_for("it failed three health checks", &self.0.c.log);
                    }
                    continue;
                }
            };
            failed = 0;
            let is_idle = {
                let mut now = self.now();
                let is = !busy
                    && now.calls == 0
                    && idle.is_some_and(|i| now.used.elapsed() >= i)
                    && now.run.as_ref().is_some_and(|r| Arc::ptr_eq(r, &l));
                if is {
                    now.run = None;
                    // A call that comes now waits for the end below, as both use one address.
                    self.set(&mut now, State::Starting, "");
                }
                is
            };
            if is_idle {
                self.end(&l).await;
                let mut now = self.now();
                self.set(&mut now, State::Stopped, "idle");
                return;
            }
        }
    }

    /// Decides what comes after a failure.
    fn crashed(&self, now: &mut Now, why: &str) {
        let p = &self.0.c.policy;
        if now.closed {
            return self.set(now, State::Stopped, why);
        }
        now.crashes.retain(|t| t.elapsed() < p.window);
        now.crashes.push(Instant::now());
        if now.crashes.len() >= p.crashes {
            let why = format!("{why}; that was {} times in {:?}", now.crashes.len(), p.window);
            return self.set(now, State::Disabled, why);
        }
        let pause = p.pause.saturating_mul(1 << now.fails.min(20)).min(p.longest);
        // Up to a fifth more, so modules don't all start at once.
        let mut b = [0];
        let _ = getrandom::fill(&mut b);
        let pause = pause + pause.mul_f64(f64::from(b[0]) / 1280.0);
        now.fails += 1;
        now.retry = Instant::now() + pause;
        self.set(now, State::Waiting, why);
        if self.0.c.always {
            let p = self.clone();
            tokio::spawn(async move {
                tokio::time::sleep(pause).await;
                drop(p.acquire().await);
            });
        }
    }

    /// Asks a program to stop, and kills it and everything it started if it doesn't.
    async fn end(&self, l: &Life) {
        drop(l.stdin.lock().await.take());
        terminate(l.pid);
        if tokio::time::timeout(self.0.c.policy.stop, l.ended()).await.is_err() {
            (self.0.c.log)(format!(
                "the host ended this process: it was still running {:?} after being asked to stop",
                self.0.c.policy.stop
            ));
            l.kill();
            l.ended().await;
        }
        l.kill(); // anything it started and left behind
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.0.c.socket);
    }

    /// Ends the program, and doesn't start it again. It returns when the program has ended.
    pub async fn stop(&self) {
        let run = {
            let mut now = self.now();
            now.closed = true;
            // It stays the running one until it has ended, so another call to stop waits as well.
            now.run.clone()
        };
        match run {
            Some(l) => self.end(&l).await,
            None => {
                self.0.stopping.notify_one();
                let mut s = self.0.state.subscribe();
                let _ = s.wait_for(|s| *s != State::Starting).await;
            }
        }
        let mut now = self.now();
        now.run = None;
        if self.state() != State::Stopped {
            self.set(&mut now, State::Stopped, "");
        }
    }

    /// Lets a process that was [stopped](Self::stop) run again, as after its data folder was put
    /// back from a backup: an always-on one starts now, and another with the next call.
    pub async fn resume(&self) {
        // A stop with nothing starting leaves its word behind, which would end the next start.
        drop(tokio::time::timeout(Duration::ZERO, self.0.stopping.notified()).await);
        {
            let mut now = self.now();
            now.closed = false;
            now.retry = Instant::now();
        }
        self.start();
    }

    /// The id of the running program.
    pub fn pid(&self) -> Option<u32> {
        self.now().run.as_ref().map(|l| l.pid)
    }

    /// Ends the running program as a crash would, to see what happens then.
    pub fn crash(&self) {
        if let Some(l) = self.now().run.as_ref() {
            l.kill();
        }
    }

    /// What it uses now, with everything it started but the programs that have limits of their
    /// own ([`programs`](Self::programs)).
    pub fn usage(&self) -> Option<Usage> {
        let l = self.now().run.clone()?;
        Some(usage::of_these(&self.split(&l).0))
    }

    /// Each running program that has limits of its own, by name, and what it uses with everything
    /// it started.
    pub fn programs(&self) -> Vec<(String, Usage)> {
        let Some(l) = self.now().run.clone() else { return Vec::new() };
        let runs = self.split(&l).1;
        runs.iter().map(|r| (self.0.c.policy.programs[r.program].name.clone(), usage::of_these(&r.members))).collect()
    }

    fn split(&self, l: &Life) -> (Vec<u32>, Vec<usage::Run>) {
        let names: Vec<&str> = self.0.c.policy.programs.iter().map(|p| p.name.as_str()).collect();
        usage::split(l.pid, &l.members(), &names)
    }
}

/// How often a call that came while its program was ending looks again.
const GONE: Duration = Duration::from_millis(20);

impl Life {
    /// It was told to end, or has ended, though the host may not have noticed yet.
    fn gone(&self) -> bool {
        self.ending.load(Ordering::Relaxed) || self.ended.borrow().is_some()
    }
}

/// Holds a process, and each run of a program with limits of its own, to its budget.
struct Meter {
    own: Budget,
    programs: Vec<Program>,
    /// The runs there were the last time, by process.
    runs: HashMap<u32, Budget>,
}

/// What something may use, and how it has done.
struct Budget {
    memory: Option<u64>,
    cpu: Option<f64>,
    over: bool,
    since: (Instant, Duration),
    lowered: bool,
}

/// How long CPU use is averaged over.
const MINUTE: Duration = Duration::from_secs(60);

impl Budget {
    fn new(memory: Option<u64>, cpu: Option<f64>) -> Self {
        Self { memory, cpu, over: false, since: (Instant::now(), Duration::ZERO), lowered: false }
    }

    /// The memory it may hold, when it is over that and has to end. A short peak is let through,
    /// unless it is far over.
    fn too_much(&mut self, u: &Usage) -> Option<u64> {
        let most = self.memory.filter(|m| u.memory > *m);
        let before = std::mem::replace(&mut self.over, most.is_some());
        most.filter(|m| before || u.memory > m + m / 2)
    }

    /// The share of a core it used for a minute and the share it may, the first time it is over.
    fn too_busy(&mut self, u: &Usage) -> Option<(f64, f64)> {
        let (start, before) = self.since;
        if start.elapsed() < MINUTE {
            return None;
        }
        let share = u.cpu.saturating_sub(before).as_secs_f64() / start.elapsed().as_secs_f64();
        self.since = (Instant::now(), u.cpu);
        let most = self.cpu.filter(|c| share > *c && !self.lowered)?;
        self.lowered = true;
        Some((share, most))
    }
}

impl Meter {
    fn new(p: &Policy) -> Self {
        Self { own: Budget::new(p.memory, p.cpu), programs: p.programs.clone(), runs: HashMap::new() }
    }

    async fn read(&mut self, l: &Arc<Life>, log: &Told<String>) {
        let (life, programs) = (l.clone(), self.programs.clone());
        let measured = tokio::task::spawn_blocking(move || {
            let names: Vec<&str> = programs.iter().map(|p| p.name.as_str()).collect();
            let (own, runs) = usage::split(life.pid, &life.members(), &names);
            let runs: Vec<(usage::Run, Usage)> = runs.into_iter().map(|r| (usage::of_these(&r.members), r)).map(|(u, r)| (r, u)).collect();
            (usage::of_these(&own), runs)
        });
        let Ok((u, runs)) = measured.await else { return };
        if let Some(most) = self.own.too_much(&u) {
            l.kill_for(&format!("it held {} MB, over its budget of {} MB (WM5005)", u.memory >> 20, most >> 20), log);
        }
        if let Some((share, most)) = self.own.too_busy(&u) {
            log(format!(
                "this process used {share:.2} of a core for a minute, over its budget of {most} (WM5006): it now only gets what nothing else wants"
            ));
            lower(l.pid);
        }
        self.runs.retain(|pid, _| runs.iter().any(|(r, _)| r.pid == *pid));
        for (r, u) in runs {
            let p = &self.programs[r.program];
            let b = self.runs.entry(r.pid).or_insert_with(|| Budget::new(p.memory, p.cpu));
            if let Some(most) = b.too_much(&u) {
                log(format!(
                    "the host ended the program {}: it held {} MB, over its budget of {} MB (WM5012)",
                    p.name,
                    u.memory >> 20,
                    most >> 20
                ));
                r.members.iter().for_each(|m| usage::end(*m));
            } else if let Some((share, most)) = b.too_busy(&u) {
                log(format!(
                    "the program {} used {share:.2} of a core for a minute, over its budget of {most} (WM5006): it now only gets what nothing else wants",
                    p.name
                ));
                r.members.iter().for_each(|m| usage::lower(*m));
            }
        }
    }
}

impl Life {
    fn kill_for(&self, why: &str, log: &Told<String>) {
        ended_for(&self.killed, why, log);
        self.kill();
    }

    fn kill(&self) {
        self.ending.store(true, Ordering::Relaxed);
        kill_group(self.pid);
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        drop(self.held.lock().expect("never held over a panic").take()); // it ends all in it
    }
}

/// Says why the host ends a process, in its log and for its state.
fn ended_for(killed: &Mutex<Option<String>>, why: &str, log: &Told<String>) {
    log(format!("the host ended this process: {why}"));
    *killed.lock().expect("never held over a panic") = Some(format!("the host ended it, as {why}"));
}

type Output = Box<dyn AsyncRead + Send + Unpin>;
type Input = Box<dyn AsyncWrite + Send + Unpin>;

fn boxed(r: impl AsyncRead + Send + Unpin + 'static) -> Output {
    Box::new(r)
}

/// The longest line kept whole. A longer one comes in pieces, so it can't fill the memory.
const LINE: usize = 64 << 10;

async fn lines(r: Output, log: Told<String>) {
    let mut r = BufReader::with_capacity(LINE, r);
    let mut line = Vec::new();
    let say = |line: &mut Vec<u8>| {
        while line.last().is_some_and(|b| *b == b'\r') {
            line.pop();
        }
        if !line.is_empty() {
            log(String::from_utf8_lossy(line).into_owned());
            line.clear();
        }
    };
    loop {
        let n = match r.fill_buf().await {
            Ok(b) if !b.is_empty() => {
                let end = b.iter().position(|b| *b == b'\n');
                line.extend_from_slice(&b[..end.unwrap_or(b.len())]);
                if end.is_some() || line.len() >= LINE {
                    say(&mut line);
                }
                end.map_or(b.len(), |e| e + 1)
            }
            _ => return say(&mut line),
        };
        r.consume(n);
    }
}

/// All of the host's environment a process is given: enough to run, and none of the host's own
/// settings or secrets.
fn basics() -> impl Iterator<Item = (&'static str, std::ffi::OsString)> {
    BASICS.into_iter().filter_map(|k| std::env::var_os(k).map(|v| (k, v)))
}

const BASICS: [&str; 12] =
    ["PATH", "HOME", "TMPDIR", "TEMP", "TMP", "TZ", "LANG", "SystemRoot", "USERPROFILE", "LOCALAPPDATA", "COMSPEC", "PATHEXT"];

/// Whether an app may add this variable to a process's environment ([`Config::env`]). Those the host
/// sets itself, and those that say where programs, libraries and the way out to the network are, stay
/// the host's: `WITTY_*`, `LD_*`, `DYLD_*`, `*_PROXY`, and `PATH`, `HOME`, `TMPDIR` and the like. Capitals
/// make no difference, as on Windows.
///
/// # Errors
/// Why not, in words that begin with the name.
pub fn may_add(name: &str, value: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
        return Err(format!("{name:?} can't be a variable: its name is empty or has a = in it, or it holds a NUL"));
    }
    let n = name.to_ascii_uppercase();
    let hosts = ["WITTY_", "LD_", "DYLD_"].iter().any(|p| n.starts_with(p))
        || n.ends_with("_PROXY")
        || BASICS.iter().any(|b| b.eq_ignore_ascii_case(&n));
    if hosts { Err(format!("{name} is the host's own to set")) } else { Ok(()) }
}

#[cfg(test)]
#[test]
fn an_app_adds_its_own_variables_and_none_of_the_hosts() {
    assert_eq!(may_add("SAMPLE_COLOUR", "red"), Ok(()));
    assert_eq!(may_add("PATHS", ""), Ok(()));
    let hosts =
        ["WITTY_DATA", "PATH", "Path", "HOME", "TMPDIR", "systemroot", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "https_proxy", "NO_PROXY"];
    for name in hosts {
        assert!(may_add(name, "x").unwrap_err().starts_with(name), "{name}");
    }
    for (name, value) in [("", "x"), ("A=B", "x"), ("A\0", "x"), ("A", "x\0")] {
        assert!(may_add(name, value).is_err(), "{name:?} {value:?}");
    }
}

#[cfg(unix)]
fn signal(pid: u32, s: rustix::process::Signal) {
    if let Some(p) = i32::try_from(pid).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process_group(p, s); // it may be gone already
    }
}

/// Asks a program that leads a process group, and what it started, to stop.
#[cfg(unix)]
pub fn terminate(pid: u32) {
    signal(pid, rustix::process::Signal::TERM);
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    signal(pid, rustix::process::Signal::KILL);
}

/// Gives a program and what it started the lowest priority.
#[cfg(unix)]
fn lower(pid: u32) {
    if let Some(p) = i32::try_from(pid).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::setpriority_pgrp(Some(p), 19);
    }
}

#[cfg(windows)]
fn lower(_: u32) {}

/// Windows has nothing to send: the closed standard input is how a process hears.
#[cfg(windows)]
fn terminate(_: u32) {}

impl Life {
    /// The program's processes: those of its sandbox or, on Windows, its job, which the system keeps,
    /// so no other program is ever counted; elsewhere the program and what it started, as the system
    /// lists them.
    fn members(&self) -> Vec<u32> {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            let list = match self.held.lock().expect("never held over a panic").as_ref() {
                #[cfg(windows)]
                Some(Held::Job(j)) => {
                    j.query_process_id_list().map(|l| l.into_iter().filter_map(|p| u32::try_from(p).ok()).collect()).unwrap_or_default()
                }
                // With its bridge: only the module makes that work, and could run code of its own in it.
                Some(Held::Room { room, .. }) => room.members().unwrap_or_default(),
                None => Vec::new(),
            };
            if !list.is_empty() {
                return list;
            }
        }
        usage::tree(self.pid)
    }
}

/// On Windows the job ends with its [`Life`], and everything in it.
#[cfg(windows)]
fn kill_group(_: u32) {}

/// Puts a program in a job of its own, so what it starts ends with it.
#[cfg(windows)]
fn contain(child: &tokio::process::Child) -> Option<win32job::Job> {
    let mut info = win32job::ExtendedLimitInfo::new();
    info.limit_kill_on_job_close();
    let job = win32job::Job::create_with_limit_info(&info).ok()?;
    job.assign_process(child.raw_handle()? as isize).ok()?;
    Some(job)
}
