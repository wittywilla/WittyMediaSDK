// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::{Boot, Cx, HostToken, Problem, env, module::*, parental, socket, sockets};
use axum::{
    Router,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    io::BufRead,
    pin::Pin,
    process::ExitCode,
    sync::{Arc, Mutex},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot};
use witty_api::{
    module::{self, ModuleApi},
    rt::Http,
};
pub use witty_screens::Answer;

type Reply<T> = Pin<Box<dyn Future<Output = Result<T, Problem>> + Send>>;
type Handler<Q, A> = Arc<dyn Fn(Cx, Q) -> Reply<A> + Send + Sync>;

/// Makes one kind of function out of every handler's own.
pub fn boxed<Q, A, F, R>(f: F) -> Arc<dyn Fn(Cx, Q) -> Reply<A> + Send + Sync>
where
    F: Fn(Cx, Q) -> R + Send + Sync + 'static,
    R: Future<Output = Result<A, Problem>> + Send + 'static,
{
    Arc::new(move |cx, q| Box::pin(f(cx, q)))
}

/// What a module's process answers. Every part is optional, and what isn't there is answered
/// as the contract says: a lifecycle call with "done", anything else with "nothing answers this".
#[derive(Default)]
#[must_use = "a module does nothing until run"]
pub struct Module {
    routes: Router,
    start: Option<Handler<(), ()>>,
    stop: Option<Handler<(), ()>>,
    busy: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    jobs: HashMap<String, Handler<JobRun, ()>>,
    checks: HashMap<String, Handler<(), CheckResult>>,
    sources: HashMap<String, Handler<SourceRequest, SourceAnswer>>,
    commands: HashMap<String, Handler<CommandRequest, Answer>>,
    events: HashMap<String, Handler<Event, ()>>,
    features: HashMap<String, Handler<Value, Value>>,
    identify: Option<Handler<Identify, Identified>>,
    identify_batch: Option<Handler<IdentifyBatch, IdentifiedBatch>>,
    diagnose: Option<Handler<DiagnoseRequest, crate::host::DiagnoseReport>>,
    describe: Option<Handler<Describe, Described>>,
    install: Option<Handler<Install, ()>>,
    upgrade: Option<Handler<Upgrade, ()>>,
    migrate: Option<Handler<Migrate, ()>>,
    enable: Option<Handler<(), ()>>,
    disable: Option<Handler<(), ()>>,
    quiesce: Option<Handler<(), ()>>,
    backup: Option<Handler<(), BackupPrepared>>,
    doctor: Option<Handler<(), DoctorAnswer>>,
    backed_up: Option<Handler<BackedUp, ()>>,
    restoring: Option<Handler<(), ()>>,
    restore: Option<Handler<(), ()>>,
    play: Option<Handler<PlayOpen, Playing>>,
    uninstall: Option<Handler<Uninstall, ()>>,
    export: Option<Handler<(), Body>>,
    sockets: HashMap<String, sockets::Handler>,
    package: Option<std::path::PathBuf>,
}

impl std::fmt::Debug for Module {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Module").finish_non_exhaustive()
    }
}

macro_rules! one {
    ($($(#[$doc:meta])* $name:ident: $q:ty => $a:ty;)*) => { $(
        $(#[$doc])*
        pub fn $name<F, R>(mut self, f: F) -> Self
        where F: Fn(Cx, $q) -> R + Send + Sync + 'static, R: Future<Output = Result<$a, Problem>> + Send + 'static {
            self.$name = Some(boxed(f));
            self
        }
    )* };
}

macro_rules! none {
    ($($(#[$doc:meta])* $name:ident => $a:ty;)*) => { $(
        $(#[$doc])*
        pub fn $name<F, R>(mut self, f: F) -> Self
        where F: Fn(Cx) -> R + Send + Sync + 'static, R: Future<Output = Result<$a, Problem>> + Send + 'static {
            self.$name = Some(boxed(move |cx, ()| f(cx)));
            self
        }
    )* };
}

macro_rules! named {
    ($($(#[$doc:meta])* $name:ident in $map:ident: $q:ty => $a:ty;)*) => { $(
        $(#[$doc])*
        pub fn $name<F, R>(mut self, name: &str, f: F) -> Self
        where F: Fn(Cx, $q) -> R + Send + Sync + 'static, R: Future<Output = Result<$a, Problem>> + Send + 'static {
            self.$map.insert(name.into(), boxed(f));
            self
        }
    )* };
}

impl Module {
    /// Starts with nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the module's own routes: those of its routes document, at the same paths.
    pub fn routes(mut self, r: Router) -> Self {
        self.routes = self.routes.merge(r);
        self
    }

    /// Where the module's package is, when it isn't the folder the process runs in, which is what
    /// a host makes it. What the parental switches guard is read from `witty.json` there.
    pub fn package(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.package = Some(dir.into());
        self
    }

    /// Says whether work is going on that nobody is waiting for, so the process isn't stopped
    /// for being idle.
    pub fn busy(mut self, f: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.busy = Some(Arc::new(f));
        self
    }

    named! {
        /// Runs one of the manifest's jobs.
        job in jobs: JobRun => ();
        /// Gives an SDUI source its data. It is named without the module's prefix, as a command is:
        /// `stations` for the screens' `wittyradio.stations`.
        source in sources: SourceRequest => SourceAnswer;
        /// Runs an app's page command, named without the module's prefix, and answers what the app
        /// shows next, as an [`Answer`]: `Answer::refresh()` for nothing more. A form's wrong fields
        /// are `Answer::errors(..)`, which keeps the form open; a failure is a `Problem`.
        command in commands: CommandRequest => Answer;
        /// Handles an event. One that fails is sent again later, so it may come more than once.
        event in events: Event => ();
    }

    /// Answers a socket: a route of the routes document that says `"x-witty-socket": true`. A view
    /// opens it with the bridge's `socket`, and the handler gets the messages it sends and a way
    /// to send its own. The socket closes when the handler returns, and a handler that fails
    /// closes it with an error. A message is at most 1 MB.
    pub fn socket<F, R>(mut self, operation: &str, f: F) -> Self
    where
        F: Fn(Cx, sockets::Socket) -> R + Send + Sync + 'static,
        R: Future<Output = Result<(), Problem>> + Send + 'static,
    {
        self.sockets.insert(operation.into(), Arc::new(move |cx, s| Box::pin(f(cx, s))));
        self
    }

    /// Answers one of the manifest's checks: a question an administrator's diagnostics ask. A check
    /// that finds something wrong answers with `ok` false, and says what to do in `fix`.
    pub fn check<F, R>(mut self, id: &str, f: F) -> Self
    where
        F: Fn(Cx) -> R + Send + Sync + 'static,
        R: Future<Output = Result<CheckResult, Problem>> + Send + 'static,
    {
        self.checks.insert(id.into(), boxed(move |cx, ()| f(cx)));
        self
    }

    /// Answers a call of a shared feature the module provides.
    pub fn feature<F, R, A>(mut self, name: &str, call: &str, f: F) -> Self
    where
        F: Fn(Cx, Value) -> R + Send + Sync + 'static,
        R: Future<Output = Result<A, Problem>> + Send + 'static,
        A: Serialize + 'static,
    {
        let h = boxed(move |cx, q| {
            let answer = f(cx, q);
            async move {
                answer
                    .await
                    .and_then(|a| serde_json::to_value(a).map_err(|e| Problem::new(500, "WM3004", "The module failed", e.to_string())))
            }
        });
        self.features.insert(format!("{name}/{call}"), h);
        self
    }

    none! {
        /// Runs once, before the process says it is ready.
        start => ();
        /// Runs last, with a few seconds to finish in.
        stop => ();
        /// The module was turned on.
        enable => ();
        /// The module is being turned off.
        disable => ();
        /// Finish writing, and take no more until the process stops.
        quiesce => ();
        /// A backup is about to copy the data folder: finish writing, and name what else of it to keep. An
        /// error stops the backup.
        backup => BackupPrepared;
        /// Answers what an administrator's diagnostics ask of a module whose manifest says
        /// `extends.doctor`: what the module finds when it looks at itself and its surroundings, as at most
        /// 32 checks that pass, warn or fail, each with what to do. The host waits 5 seconds; a module that
        /// is slower shows as one failed check.
        doctor => DoctorAnswer;
        /// The data folder is about to be replaced from a backup: close its files. An error keeps the data.
        restoring => ();
        /// The data folder was restored from a backup, and the process started on it. An error puts back
        /// the data that was there.
        restore => ();
        /// Gives the module's data as a zip.
        export => Body;
    }

    one! {
        /// Says whether a file belongs to the module, and what it is.
        identify: Identify => Identified;
        /// Describes an item the module claimed.
        describe: Describe => Described;
        /// The module was installed. An error undoes the install.
        install: Install => ();
        /// This version takes over from another.
        upgrade: Upgrade => ();
        /// Moves the data folder to this version's format. An error puts the old one back.
        migrate: Migrate => ();
        /// The backup is over, whether it worked or not: write again.
        backed_up: BackedUp => ();
        /// The module is being removed. An error keeps it.
        uninstall: Uninstall => ();
        /// Says what the app's own player plays for an item or a key of the module's: the answer of an
        /// `extends.players` entry with `open: true`. No view is needed. To say later what plays now, as a
        /// station's next song, use the Host API's changeSession with the session it is given.
        play: PlayOpen => Playing;
    }

    /// Says, for the files of one folder at once, whether each belongs to the module and what it is: the
    /// answer of `extends.scan.batch`, which the host asks in place of [`identify`](Self::identify).
    /// The answer has one [`Identified`] for each file sent, in the same order.
    pub fn scan_identify_batch<F, R>(mut self, f: F) -> Self
    where
        F: Fn(Cx, IdentifyBatch) -> R + Send + Sync + 'static,
        R: Future<Output = Result<IdentifiedBatch, Problem>> + Send + 'static,
    {
        self.identify_batch = Some(boxed(f));
        self
    }

    /// Diagnoses a folder or file an administrator picked, as one of the kinds of the manifest's
    /// `extends.diagnose`, and answers what it found. The host has made a task for it on its Tasks
    /// page (`DiagnoseRequest::task`): the runtime answers the host at once, runs this after, and
    /// ends the task with the report (`state: done`), or as failed with the problem. Report how far
    /// it has got with [`Cx::task_progress`] at least every minute, or the host fails the task
    /// (WM4060). When the administrator cancels, the runtime stops this and ends the task as
    /// cancelled; the manifest subscribes to `task.cancelled` for that.
    pub fn diagnose<F, R>(mut self, f: F) -> Self
    where
        F: Fn(Cx, DiagnoseRequest) -> R + Send + Sync + 'static,
        R: Future<Output = Result<crate::host::DiagnoseReport, Problem>> + Send + 'static,
    {
        self.diagnose = Some(boxed(f));
        self
    }

    /// Answers the host until it says stop. Its result is the program's.
    pub async fn run(self) -> ExitCode {
        let (Ok(host), Ok(at)) = (std::env::var(env::HOST_SOCKET), std::env::var(env::MODULE_SOCKET)) else {
            eprintln!("This is a WittyMediaServer module, and a host starts it. To run it here, use: witty dev");
            return ExitCode::from(2);
        };
        match self.serve(&host, &at, input()).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                // One JSON line on stderr, which is where the host reads a module's log.
                eprintln!("{}", serde_json::json!({"level": "ERROR", "message": format!("the module stopped: {e}")}));
                ExitCode::FAILURE
            }
        }
    }

    /// [`run`](Self::run) for a program that has the addresses and the host's first line itself.
    /// The second of `input` are the tokens the host gives it later, and the third ends when the process should.
    pub async fn serve(self, host: &str, at: &str, input: Input) -> Result<(), Problem> {
        let boot = input.0.await.map_err(|_| Problem::unreachable("the host didn't say how to start"))?;
        crate::set_topics(boot.log_topics.clone());
        crate::trace::to_log();
        let http = Http::new(host);
        let token = HostToken::new(http.clone(), boot.token, boot.expires);
        let cx = Cx { module: token.clone().client(), http, request: Arc::default(), delegated: None };
        // Dropped, and so ended, with this process's work.
        let mut kept = tokio::task::JoinSet::new();
        kept.spawn(token.keep(input.1));
        if let Some(f) = &self.start {
            f(cx.clone(), ()).await?;
        }
        let stop = self.stop.clone();
        let (ending, ended) = tokio::sync::watch::channel(false);
        let app = self.router(cx.clone(), boot.secret, ended.clone());
        let l = socket::Listener::bind(at).map_err(|e| Problem::unreachable(format!("listening at {at}: {e}")))?;

        let mut gone = ended.clone();
        let serving = axum::serve(l, app).with_graceful_shutdown(async move { drop(gone.wait_for(|e| *e).await) }).into_future();
        let mut serving = tokio::spawn(serving);
        tokio::select! {
            r = &mut serving => return r.map_err(Problem::unreachable)?.map_err(Problem::unreachable),
            _ = input.2 => {}
            () = told_to_stop() => {}
        }
        let _ = ending.send(true);
        if tokio::time::timeout(Duration::from_secs(6), &mut serving).await.is_err() {
            serving.abort();
        }
        match stop {
            Some(f) => {
                tokio::time::timeout(Duration::from_secs(3), f(cx, ())).await.map_err(|_| Problem::unreachable("stopping took too long"))?
            }
            None => Ok(()),
        }
    }

    /// Everything the process answers, behind the check that it is the host asking.
    fn router(mut self, cx: Cx, secret: String, ended: tokio::sync::watch::Receiver<bool>) -> Router {
        let routes = std::mem::take(&mut self.routes);
        let handlers = std::mem::take(&mut self.sockets);
        let shut = Arc::new(parental::Shut::load(&self.package.take().unwrap_or_else(|| ".".into())));
        let routes = routes.layer(middleware::from_fn_with_state(shut.clone(), parental::guard));
        let sockets = Arc::new(sockets::Sockets { handlers, ended, shut: shut.clone() });
        let api = module::router(Arc::new(Answers { m: self, seen: Mutex::default(), diagnosing: Arc::default(), shut }), |_, p| {
            Ok(p.extensions.get::<Cx>().cloned().expect("added for every request below"))
        });
        api.nest("/http", routes)
            .route(sockets::PATH, axum::routing::get(sockets::open).with_state(sockets))
            .layer(tower_http::catch_panic::CatchPanicLayer::custom(panicked))
            .layer(middleware::from_fn_with_state(Arc::new((cx, format!("Bearer {secret}"))), admit))
    }
}

fn panicked(_: Box<dyn std::any::Any + Send>) -> Response {
    // The panic itself is on standard error already, with its place.
    Problem::new(500, "WM3004", "Something went wrong", "").into_response()
}

async fn admit(State(s): State<Arc<(Cx, String)>>, mut r: Request, next: Next) -> Response {
    let given = r.headers().get(header::AUTHORIZATION).map_or(&b""[..], |v| v.as_bytes());
    if !bool::from(given.ct_eq(s.1.as_bytes())) {
        return Problem::new(401, "WM2001", "Only the host may call a module", "the call doesn't carry the host's secret").into_response();
    }
    match s.0.of(r.headers()) {
        Err(p) => p.into_response(),
        Ok(cx) => {
            let h = r.headers_mut();
            h.remove(header::AUTHORIZATION);
            h.remove(crate::headers::TOKEN);
            r.extensions_mut().insert(cx);
            next.run(r).await
        }
    }
}

/// What a process hears from the host that started it: how to start, its later tokens, and the end.
pub type Input = (oneshot::Receiver<Boot>, mpsc::Receiver<crate::host::Token>, oneshot::Receiver<()>);

/// Reads standard input: the host's first line, then its tokens until it closes. It has a
/// thread of its own, as a read that never ends would hold up the runtime's end.
fn input() -> Input {
    let (boot, booted) = oneshot::channel();
    let (give, given) = mpsc::channel(4);
    let (end, ended) = oneshot::channel::<()>();
    std::thread::spawn(move || {
        let _end = end;
        let mut lines = std::io::stdin().lock().lines().map_while(Result::ok);
        if let Some(b) = lines.next().and_then(|l| serde_json::from_str(&l).ok()) {
            let _ = boot.send(b);
            for t in lines.filter_map(|l| serde_json::from_str(&l).ok()) {
                // Nobody takes it once the work ended; the input is read to its end all the same.
                let _ = give.blocking_send(t);
            }
        }
    });
    (booted, given, ended)
}

async fn told_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            },
            Err(_) => drop(tokio::signal::ctrl_c().await),
        }
    }
    #[cfg(not(unix))]
    drop(tokio::signal::ctrl_c().await);
}

/// The last events handled, as each may come more than once.
#[derive(Default)]
struct Seen {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

struct Answers {
    m: Module,
    seen: Mutex<Seen>,
    /// The diagnoses going on, by task, to stop when one is cancelled.
    diagnosing: Arc<Mutex<HashMap<String, tokio::task::AbortHandle>>>,
    shut: Arc<parental::Shut>,
}

/// The most checks a diagnose report may have.
const MOST_CHECKS: usize = 500;

/// Ends a diagnose's task with what came of it.
async fn end_diagnose(cx: &Cx, task: &str, found: Result<crate::host::DiagnoseReport, Problem>) {
    use crate::host::{TaskPatch, TaskPatchState};
    let line = |s: String| s.chars().take(200).collect::<String>();
    let patch = match found {
        Ok(r) if r.checks.len() > MOST_CHECKS => TaskPatch {
            state: Some(TaskPatchState::Failed),
            result: Some(line(format!("the report has {} checks, and holds at most {MOST_CHECKS}", r.checks.len()))),
            ..Default::default()
        },
        Ok(r) => {
            TaskPatch { state: Some(TaskPatchState::Done), result: Some(line(r.summary.clone())), report: Some(r), ..Default::default() }
        }
        Err(p) => TaskPatch { state: Some(TaskPatchState::Failed), result: Some(line(p.to_string())), ..Default::default() },
    };
    if let Err(p) = cx.host_as_module().patch_task(task, &patch).await {
        eprintln!("{}", serde_json::json!({"level": "ERROR", "message": format!("the diagnose {task} couldn't be ended: {p}")}));
    }
}

async fn optional<Q>(h: &Option<Handler<Q, ()>>, cx: Cx, q: Q) -> Result<(), Problem> {
    match h {
        Some(f) => f(cx, q).await,
        None => Ok(()),
    }
}

async fn needed<Q, A>(h: Option<&Handler<Q, A>>, what: &str, cx: Cx, q: Q) -> Result<A, Problem> {
    h.ok_or_else(|| Problem::not_answered(what))?(cx, q).await
}

impl ModuleApi for Answers {
    type Ctx = Cx;

    async fn ready(&self, cx: Cx) -> Result<Health, Problem> {
        self.health(cx).await
    }
    async fn health(&self, _: Cx) -> Result<Health, Problem> {
        let diagnosing = !self.diagnosing.lock().expect("never held over a panic").is_empty();
        Ok(Health { status: HealthStatus::Ok, busy: Some(diagnosing || self.m.busy.as_ref().is_some_and(|f| f())), note: None })
    }
    async fn diagnose(&self, cx: Cx, body: DiagnoseRequest) -> Result<(), Problem> {
        let f = self.m.diagnose.clone().ok_or_else(|| Problem::not_answered("diagnose"))?;
        let (task, running) = (body.task.clone(), self.diagnosing.clone());
        // Held until the handle is in the map, so a quick diagnose can't end before it is there.
        let mut all = self.diagnosing.lock().expect("never held over a panic");
        let work = tokio::spawn({
            let task = task.clone();
            async move {
                let found = f(cx.clone(), body).await;
                if running.lock().expect("never held over a panic").remove(&task).is_some() {
                    end_diagnose(&cx, &task, found).await;
                }
            }
        });
        all.insert(task, work.abort_handle());
        Ok(())
    }
    async fn run_job(&self, cx: Cx, id: String, body: JobRun) -> Result<JobResult, Problem> {
        needed(self.m.jobs.get(&id), &format!("the job {id}"), cx, body).await.map(|()| JobResult::default())
    }
    async fn run_check(&self, cx: Cx, check: String) -> Result<CheckResult, Problem> {
        needed(self.m.checks.get(&check), &format!("the check {check}"), cx, ()).await
    }
    async fn ui_command(&self, cx: Cx, command: String, body: CommandRequest) -> Result<CommandAnswer, Problem> {
        // Off for this person: the same answer as for one that isn't there.
        let h = self
            .m
            .commands
            .get(&command)
            .filter(|_| !self.shut.command(cx.person(), &command))
            .ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("this module has no command {command:?}")))?;
        let answer = h(cx, body).await?;
        match serde_json::to_value(&answer) {
            Ok(Value::Object(m)) => Ok(m.into_iter().collect()),
            _ => Err(Problem::new(500, "WM3004", "The module failed", format!("the command {command:?} answered what can't be sent"))),
        }
    }
    async fn ui_source(&self, cx: Cx, source: String, body: SourceRequest) -> Result<SourceAnswer, Problem> {
        let found = self.m.sources.get(&source).filter(|_| !self.shut.source(cx.person(), &source));
        needed(found, &format!("the source {source}"), cx, body).await
    }
    async fn answer_feature(&self, cx: Cx, name: String, call: String, body: FeatureCall) -> Result<FeatureAnswer, Problem> {
        let id = format!("{name}/{call}");
        needed(self.m.features.get(&id), &format!("the feature call {id}"), cx, body).await
    }
    async fn deliver_event(&self, cx: Cx, body: Event) -> Result<(), Problem> {
        if body.r#type == crate::events::TASK_CANCELLED {
            // A diagnose the administrator cancelled is stopped here, and its task ended as cancelled.
            let id = body.data["id"].as_str().unwrap_or_default();
            let stopped = self.diagnosing.lock().expect("never held over a panic").remove(id);
            if let Some(work) = stopped {
                work.abort();
                let patch = crate::host::TaskPatch {
                    state: Some(crate::host::TaskPatchState::Cancelled),
                    result: Some("Cancelled".into()),
                    ..Default::default()
                };
                cx.host_as_module().patch_task(id, &patch).await?;
            }
            // One that ended already needs nothing more, unless the module hears these itself.
            if self.m.diagnose.is_some() && !self.m.events.contains_key(&body.r#type) {
                return Ok(());
            }
        }
        let f = self.m.events.get(&body.r#type).ok_or_else(|| Problem::not_answered(&format!("the event {}", body.r#type)))?;
        let id = body.id.clone();
        if self.seen.lock().expect("never held over a panic").ids.contains(&id) {
            return Ok(());
        }
        f(cx, body).await?;
        let mut seen = self.seen.lock().expect("never held over a panic");
        if seen.ids.insert(id.clone()) {
            seen.order.push_back(id);
        }
        if seen.order.len() > 1024 {
            let oldest = seen.order.pop_front().expect("it has a thousand");
            seen.ids.remove(&oldest);
        }
        Ok(())
    }
    async fn scan_identify(&self, cx: Cx, body: Identify) -> Result<Identified, Problem> {
        needed(self.m.identify.as_ref(), "scan.identify", cx, body).await
    }
    async fn scan_identify_batch(&self, cx: Cx, body: IdentifyBatch) -> Result<IdentifiedBatch, Problem> {
        needed(self.m.identify_batch.as_ref(), "scan.identify-batch", cx, body).await
    }
    async fn scan_describe(&self, cx: Cx, body: Describe) -> Result<Described, Problem> {
        needed(self.m.describe.as_ref(), "scan.describe", cx, body).await
    }
    async fn lifecycle_install(&self, cx: Cx, body: Install) -> Result<(), Problem> {
        optional(&self.m.install, cx, body).await
    }
    async fn lifecycle_upgrade(&self, cx: Cx, body: Upgrade) -> Result<(), Problem> {
        optional(&self.m.upgrade, cx, body).await
    }
    async fn lifecycle_migrate(&self, cx: Cx, body: Migrate) -> Result<(), Problem> {
        // Silence would leave old data looking new.
        needed(self.m.migrate.as_ref(), "a data migration", cx, body).await
    }
    async fn lifecycle_enable(&self, cx: Cx) -> Result<(), Problem> {
        optional(&self.m.enable, cx, ()).await
    }
    async fn lifecycle_disable(&self, cx: Cx) -> Result<(), Problem> {
        optional(&self.m.disable, cx, ()).await
    }
    async fn lifecycle_quiesce(&self, cx: Cx) -> Result<(), Problem> {
        optional(&self.m.quiesce, cx, ()).await
    }
    async fn set_log_topics(&self, _: Cx, body: LogTopics) -> Result<(), Problem> {
        crate::set_topics(body.on);
        Ok(())
    }
    async fn lifecycle_backed_up(&self, cx: Cx, body: BackedUp) -> Result<(), Problem> {
        optional(&self.m.backed_up, cx, body).await
    }
    async fn lifecycle_restoring(&self, cx: Cx) -> Result<(), Problem> {
        optional(&self.m.restoring, cx, ()).await
    }
    async fn play_open(&self, cx: Cx, body: PlayOpen) -> Result<Playing, Problem> {
        let play = self.m.play.as_ref().filter(|_| !self.shut.play(cx.person()));
        needed(play, "playing this", cx, body).await
    }
    async fn lifecycle_restore(&self, cx: Cx) -> Result<(), Problem> {
        optional(&self.m.restore, cx, ()).await
    }
    async fn lifecycle_uninstall(&self, cx: Cx, body: Uninstall) -> Result<(), Problem> {
        optional(&self.m.uninstall, cx, body).await
    }
    async fn doctor(&self, cx: Cx) -> Result<DoctorAnswer, Problem> {
        needed(self.m.doctor.as_ref(), "doctor", cx, ()).await
    }
    async fn lifecycle_backup(&self, cx: Cx) -> Result<BackupPrepared, Problem> {
        match &self.m.backup {
            Some(f) => f(cx, ()).await,
            None => Ok(BackupPrepared::default()),
        }
    }
    async fn lifecycle_export(&self, cx: Cx, _: HeaderMap) -> Result<Response, Problem> {
        let b = needed(self.m.export.as_ref(), "an export", cx, ()).await?;
        Ok(([(header::CONTENT_TYPE, "application/zip")], b).into_response())
    }
}
