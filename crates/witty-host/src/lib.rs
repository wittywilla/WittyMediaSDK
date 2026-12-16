// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small host that runs one module, for making it and testing it. It answers the whole Host API
//! from a few made-up people and items, starts and limits the module's processes as
//! WittyMediaServer does, and keeps a record of every call, event and log line.

mod host;
mod record;

pub use record::{Entry, Kind, Record};

use axum::{
    body::Body,
    http::{Request, Response, request::Parts},
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};
use witty_api::{
    Operation, Problem, host as api,
    module::{self, Person, RequestContext},
    socket,
};
use witty_diag::Code;
use witty_hostkit::{
    process::{Asked, Config, Policy, Process},
    routes::{self, Routes},
    token::{self, Claims, Signer},
};
use witty_manifest::Manifest;

/// What WittyHost can report.
pub const CODES: &[Code] = &[Code {
    code: "WM5010",
    title: "WittyHost couldn't start",
    explain: "The host that runs the module on this computer couldn't open its folder or its sockets.",
    fix: "Read the message for what it couldn't open. witty doctor checks this computer.",
}];

/// What to run.
#[derive(Debug, Clone)]
pub struct Options {
    /// The module's folder, with its `witty.json`.
    pub dir: PathBuf,
    /// The module's manifest.
    pub manifest: Manifest,
    /// Its routes, when it has any.
    pub routes: Option<witty_gen::Doc>,
    /// The program of each process, and its arguments.
    pub commands: BTreeMap<String, Vec<String>>,
    /// Where the host keeps the module's data, store and settings between runs. Without one they
    /// go when the host does.
    pub keep: Option<PathBuf>,
    /// Optional capabilities that are refused, to see the module do without.
    pub refuse: Vec<String>,
    /// How processes are treated, in place of what the manifest and the defaults say.
    pub adjust: fn(&mut Policy),
}

impl Options {
    /// Runs the module in a folder as its manifest says, and forgets everything afterwards.
    pub fn new(dir: &Path, manifest: Manifest, routes: Option<witty_gen::Doc>, commands: BTreeMap<String, Vec<String>>) -> Self {
        Self { dir: dir.into(), manifest, routes, commands, keep: None, refuse: vec![], adjust: |_| {} }
    }
}

/// The people every WittyHost has.
pub fn people() -> [Person; 3] {
    let one = |id, name: &str, admin| Person { id, name: name.into(), admin, ..Default::default() };
    [one(1, "Alex (admin)", true), one(2, "Sam", false), one(3, "Robin", false)]
}

/// A running host. Clones are the same one. [`stop`](Self::stop) it when done.
#[derive(Clone)]
pub struct WittyHost(Arc<Inner>);

struct Inner {
    o: Options,
    processes: BTreeMap<String, Process>,
    routes: Option<Routes>,
    signer: Arc<Signer>,
    record: Record,
    state: Mutex<host::State>,
    data: PathBuf,
    events: mpsc::UnboundedSender<module::Event>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    _run: tempfile::TempDir,
}

impl std::fmt::Debug for WittyHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WittyHost").field("module", &self.0.o.manifest.id).finish_non_exhaustive()
    }
}

fn failed(what: &str, e: impl std::fmt::Display) -> Problem {
    Problem::new(500, "WM5010", "WittyHost couldn't start", format!("{what}: {e}"))
}

impl WittyHost {
    /// Starts the host, and the processes that are always on.
    pub fn start(o: Options) -> Result<Self, Problem> {
        // Socket addresses must be short, and the system's folder for temporary files may not be.
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let run = tempfile::Builder::new().prefix("witty-").tempdir_in(base).map_err(|e| failed("a folder for its sockets", e))?;
        let data = o.keep.clone().unwrap_or_else(|| run.path().join("keep")).join("data");
        std::fs::create_dir_all(&data).map_err(|e| failed("the data folder", e))?;
        let state = host::State::load(&o)?;

        let signer = Arc::new(Signer::default());
        let record = Record::default();
        let at = socket::address(run.path(), "host");
        let has_data = o.manifest.permission("data").is_some();
        let mut processes = BTreeMap::new();
        for (name, p) in &o.manifest.processes {
            let mut policy = Policy::of(p);
            (o.adjust)(&mut policy);
            let mut env = vec![];
            if has_data && o.manifest.capabilities(name).iter().any(|c| c == "data") {
                env.push((witty::env::DATA.to_owned(), data.to_string_lossy().into_owned()));
            }
            let claims = Claims { module: o.manifest.id.clone(), process: name.clone(), person: None, capabilities: granted(&o, name) };
            let (s, log, changed) = (signer.clone(), (record.clone(), name.clone()), (record.clone(), name.clone()));
            let c = Config {
                module: o.manifest.id.clone(),
                name: name.clone(),
                command: o.commands.get(name).cloned().unwrap_or_default(),
                dir: o.dir.clone(),
                env,
                socket: socket::address(run.path(), name),
                host: at.clone(),
                always: p.run == "always",
                policy,
                token: Arc::new(move || s.mint(claims.clone(), token::PROCESS)),
                log: Arc::new(move |line| log.0.log(&log.1, &line)),
                changed: Arc::new(move |(state, why)| changed.0.add(Kind::State, &changed.1, json!({"state": state, "why": why}))),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        let (events, queue) = mpsc::unbounded_channel();
        let routes = o.routes.clone().map(Routes::new);
        let h = Self(Arc::new(Inner {
            o,
            processes,
            routes,
            signer: signer.clone(),
            record,
            state: Mutex::new(state),
            data,
            events,
            tasks: Mutex::default(),
            _run: run,
        }));
        let l = socket::Listener::bind(&at).map_err(|e| failed(&at, e))?;
        let guard = {
            let (signer, record) = (signer, h.0.record.clone());
            move |op: &'static Operation, p: &Parts| {
                let claims = signer.guard(op, p);
                let who = claims.as_ref().ok().and_then(|c| c.person.as_ref()).map(|p| p.name.clone());
                let refused = claims.as_ref().err().map(|p| p.to_string());
                let process = claims.as_ref().map(|c| c.process.clone()).unwrap_or_default();
                record.add(Kind::HostCall, &process, json!({"operation": op.id, "path": p.uri.path(), "for": who, "refused": refused}));
                claims
            }
        };
        let serving = axum::serve(l, api::router(Arc::new(host::Api(h.weak())), guard)).into_future();
        let delivering = deliver(h.weak(), queue);
        let mut tasks = vec![tokio::spawn(async move { drop(serving.await) }), tokio::spawn(delivering)];
        for j in h.0.o.manifest.extends.jobs.iter().filter(|j| j.at_start) {
            let (h, id) = (h.weak(), j.id.clone());
            tasks.push(tokio::spawn(async move {
                if let Some(h) = h.get() {
                    drop(h.run_job(&id, module::JobRunWhy::Start).await);
                }
            }));
        }
        *h.0.tasks.lock().expect("never held over a panic") = tasks;
        h.0.processes.values().for_each(Process::start);
        Ok(h)
    }

    fn weak(&self) -> Weak {
        Weak(Arc::downgrade(&self.0))
    }

    /// Stops the module and the host.
    pub async fn stop(&self) {
        for p in self.0.processes.values() {
            p.stop().await;
        }
        for t in self.0.tasks.lock().expect("never held over a panic").drain(..) {
            t.abort();
        }
    }

    /// The module's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.0.o.manifest
    }

    /// Its routes.
    pub fn routes(&self) -> Option<&Routes> {
        self.0.routes.as_ref()
    }

    /// Its processes.
    pub fn processes(&self) -> &BTreeMap<String, Process> {
        &self.0.processes
    }

    /// What has happened.
    pub fn record(&self) -> &Record {
        &self.0.record
    }

    /// The module's data folder.
    pub fn data(&self) -> &Path {
        &self.0.data
    }

    /// The process for something, by its name, or the module's main one for an empty name.
    pub fn process(&self, name: &str) -> Result<&Process, Problem> {
        let m = &self.0.o.manifest;
        let name = if name.is_empty() { m.main().unwrap_or("main") } else { name };
        self.0.processes.get(name).ok_or_else(|| Problem::not_answered(&format!("the process {name}")))
    }

    /// What a call for someone says to the module, with a token to act for them.
    pub fn asked(&self, person: Option<&Person>, process: &str, within: Duration) -> Asked {
        let context = RequestContext {
            request: witty_hostkit::secret()[..12].to_owned(),
            person: person.cloned(),
            deadline: Some(Timestamp::now() + within),
            locale: Some("en".into()),
        };
        let token = person.map(|p| {
            let mut capabilities = granted(&self.0.o, process);
            // What both the module and the person may do.
            capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
            let claims = Claims { module: self.0.o.manifest.id.clone(), process: process.into(), person: Some(p.clone()), capabilities };
            self.0.signer.mint(claims, token::DELEGATED).0
        });
        Asked { context, token }
    }

    /// Calls one of the module's routes as a person, as an app would: `/hello`, not `/http/hello`.
    pub async fn request(&self, person: Option<&Person>, r: Request<Body>) -> Result<Response<Body>, Problem> {
        let start = Instant::now();
        let (method, path) = (r.method().to_string(), r.uri().path().to_owned());
        let answer = self.route(person, r).await;
        let status = answer.as_ref().map_or_else(|p| p.status, |a| a.status().as_u16());
        let d = json!({"method": method, "path": path, "for": person.map(|p| &p.name), "status": status,
            "ms": start.elapsed().as_millis() as u64, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::RouteCall, "", d);
        answer
    }

    async fn route(&self, person: Option<&Person>, r: Request<Body>) -> Result<Response<Body>, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let ticket = r.uri().query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("ticket=")).map(str::to_owned);
        let good = |op: &witty_gen::Op| {
            let claims = ticket.as_deref().and_then(|t| self.0.signer.verify(t).ok());
            claims.is_some_and(|c| c.capabilities == [format!("ticket:{}", op.id)])
        };
        routes.allow(r.method().as_str(), r.uri().path(), person, good)?;
        let p = self.process("")?;
        let name = self.0.o.manifest.main().unwrap_or("main");
        routes::forward(p.acquire().await?, &self.asked(person, name, Duration::from_secs(30)), r).await
    }

    /// Makes a ticket for a route that takes one.
    pub fn ticket(&self, operation: &str) -> String {
        let claims = Claims {
            module: self.0.o.manifest.id.clone(),
            process: String::new(),
            person: None,
            capabilities: vec![format!("ticket:{operation}")],
        };
        self.0.signer.mint(claims, token::DELEGATED).0
    }

    /// Runs one of the module's jobs, and waits for it.
    pub async fn run_job(&self, id: &str, why: module::JobRunWhy) -> Result<module::JobResult, Problem> {
        let job = self.0.o.manifest.extends.jobs.iter().find(|j| j.id == id);
        let job = job.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("the job {id}")))?;
        let within = witty_manifest::duration(&job.timeout).unwrap_or(Duration::from_secs(3600));
        let start = Instant::now();
        let run = module::JobRun { run: format!("{id}-{}", &witty_hostkit::secret()[..8]), why, deadline: Some(Timestamp::now() + within) };
        self.0.record.add(Kind::Job, &job.process, json!({"job": id, "run": run.run, "state": "started"}));
        let answer = async {
            let l = self.process(&job.process)?.acquire().await?;
            let c = module::ModuleClient(l.client(&self.asked(None, &job.process, within))?.0.within(within));
            c.run_job(id, &run).await
        }
        .await;
        let d = json!({"job": id, "run": run.run, "state": if answer.is_ok() { "done" } else { "failed" },
            "ms": start.elapsed().as_millis() as u64, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::Job, &job.process, d);
        answer
    }

    /// Asks the module for a page of one of its SDUI sources, as a person.
    pub async fn source(&self, person: Option<&Person>, id: &str, r: &module::SourceRequest) -> Result<module::SourceAnswer, Problem> {
        let name = self.0.o.manifest.main().unwrap_or("main");
        let l = self.process("")?.acquire().await?;
        l.client(&self.asked(person, name, Duration::from_secs(30)))?.ui_source(id, r).await
    }

    /// Sends an event to the module, if it subscribes to it. It is delivered soon, and again later
    /// if that fails.
    pub fn send(&self, kind: &str, data: Value) -> module::Event {
        let id = witty_hostkit::secret()[..16].to_owned();
        let e = module::Event { id, r#type: kind.into(), time: Timestamp::now(), source: "host".into(), data };
        let _ = self.0.events.send(e.clone());
        e
    }

    /// Delivers an event once, now.
    pub async fn deliver(&self, e: &module::Event) -> Result<(), Problem> {
        let s = self.0.o.manifest.events.subscribe.iter().find(|s| s.r#type == e.r#type);
        let s = s.ok_or_else(|| Problem::not_answered(&format!("the event {}: the manifest doesn't subscribe to it", e.r#type)))?;
        let answer = async {
            let l = self.process(&s.process)?.acquire().await?;
            l.client(&self.asked(None, &s.process, Duration::from_secs(30)))?.deliver_event(e).await
        }
        .await;
        let d = json!({"type": e.r#type, "id": e.id, "data": e.data, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::Event, &s.process, d);
        answer
    }

    /// The module's settings, with their defaults.
    pub fn settings(&self) -> BTreeMap<String, Value> {
        self.state().settings.clone()
    }

    /// Changes settings, as an administrator would, and tells the module.
    pub fn set_settings(&self, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let keys: Vec<&String> = changed.keys().collect();
        let data = json!({ "keys": keys });
        self.state().set_settings(changed)?;
        self.send(api::events::SETTINGS_CHANGED, data);
        Ok(())
    }

    /// Sets a secret, as an administrator would.
    pub fn set_secret(&self, name: &str, value: &str) -> Result<(), Problem> {
        let mut s = self.state();
        s.secrets.insert(name.into(), value.into());
        s.save()
    }

    /// Removes a person, and tells the module.
    pub fn delete_person(&self, id: i64) {
        self.state().people.retain(|p| p.id != id);
        self.send(api::events::USER_DELETED, json!({ "user": id }));
    }

    /// How many things the module keeps in the host's store.
    pub fn stored(&self) -> Vec<String> {
        self.state().store.keys().cloned().collect()
    }

    fn state(&self) -> MutexGuard<'_, host::State> {
        self.0.state.lock().expect("never held over a panic")
    }
}

/// What a process was granted: everything it asks for, but what is refused.
fn granted(o: &Options, process: &str) -> Vec<String> {
    let refused = |c: &String| o.refuse.contains(c) && o.manifest.permission(c).is_some_and(|p| p.optional);
    o.manifest.capabilities(process).into_iter().filter(|c| !refused(c)).collect()
}

/// A host that is kept only as long as someone else wants it.
#[derive(Clone)]
struct Weak(std::sync::Weak<Inner>);

impl Weak {
    fn get(&self) -> Option<WittyHost> {
        self.0.upgrade().map(WittyHost)
    }
}

/// Delivers events in their order, one at a time, each up to five times.
async fn deliver(h: Weak, mut queue: mpsc::UnboundedReceiver<module::Event>) {
    while let Some(e) = queue.recv().await {
        let mut pause = Duration::from_millis(200);
        for _ in 0..5 {
            let Some(h) = h.get() else { return };
            if !h.0.o.manifest.events.subscribe.iter().any(|s| s.r#type == e.r#type) || h.deliver(&e).await.is_ok() {
                break;
            }
            drop(h);
            tokio::time::sleep(pause).await;
            pause *= 2;
        }
    }
}
