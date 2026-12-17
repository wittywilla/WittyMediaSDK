// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small host that runs one module, for making it and testing it. It answers the whole Host API
//! from a few made-up people and items, starts and limits the module's processes as
//! WittyMediaServer does, and keeps a record of every call, event and log line.

mod browse;
mod host;
mod picture;
mod record;
mod stats;

pub use record::{Entry, Kind, Record};
pub use stats::Viewers;
pub use witty_hostkit::socket::{Limits as SocketLimits, Wanted as SocketWanted};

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
use tokio::task::JoinHandle;
use witty_api::{
    Operation, Problem, host as api,
    module::{self, Person, RequestContext},
    socket,
};
use witty_diag::Code;
use witty_hostkit::{
    egress::{Allowed, Egress},
    outbox::{Outbox, Sent},
    process::{Asked, Config, Policy, Process, State},
    routes::{self, Routes},
    socket::{self as sockets, Sockets, Wanted},
    token::{self, Claims, Signer},
};
use witty_manifest::Manifest;

/// What WittyHost can report.
pub const CODES: &[Code] = &[
    Code {
        code: "WM5010",
        title: "WittyHost couldn't start",
        explain: "The host that runs the module on this computer couldn't open its folder or its sockets.",
        fix: "Read the message for what it couldn't open. witty doctor checks this computer.",
    },
    Code {
        code: "WM4004",
        title: "Only for administrators",
        explain: "listPlaces and listFolder show the server's own folders, and getStatsHistory and getStatsDrives show the whole machine, so they are only answered for a call made on behalf of an administrator. A person who isn't one, or a job or event that acts for nobody, is refused with 403.",
        fix: "Make the call from a route marked x-witty-auth admin, so it carries an administrator's token.",
    },
    Code {
        code: "WM4005",
        title: "A network path",
        explain: "listFolder lists folders of the computer the server runs on. A path that starts with two slashes or backslashes, or with \\\\?\\UNC\\, is on the network, and the server doesn't reach out to those.",
        fix: "Mount the share on the server's computer and give the path it has there.",
    },
    Code {
        code: "WM4006",
        title: "Not a folder",
        explain: "listFolder lists a folder, and the path names something else, such as a file.",
        fix: "List the folder that holds it: the path without its last name.",
    },
    Code {
        code: "WM4007",
        title: "Statistics aren't for this call",
        explain: "The statistics calls (stats.read) answer for a person, and only one the server's owner lets see statistics (the setting statsViewers: administrators, adults or everyone; administrators always may). A call that acts for nobody, such as a job or an event, or for a person who may not, is refused with 403.",
        fix: "Call it from a route a person called, and ask the owner to let that person see statistics.",
    },
    Code {
        code: "WM4008",
        title: "The item has no motion clip",
        explain: "A view asked the bridge's image for kind motion, the short video of a live photo, and the item has none. The host answers with this instead of an address that would fail when the view used it.",
        fix: "Ask only for items that have a clip (a live photo's item says so), and show the still picture when the answer is this error.",
    },
];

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
    /// What its sockets are held to. The defaults are a real host's; tests shorten them.
    pub sockets: SocketLimits,
}

impl Options {
    /// Runs the module in a folder as its manifest says, and forgets everything afterwards.
    pub fn new(dir: &Path, manifest: Manifest, routes: Option<witty_gen::Doc>, commands: BTreeMap<String, Vec<String>>) -> Self {
        Self { dir: dir.into(), manifest, routes, commands, keep: None, refuse: vec![], adjust: |_| {}, sockets: SocketLimits::default() }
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
    sockets: Sockets,
    data: PathBuf,
    /// What waits for each process that subscribes to an event.
    events: BTreeMap<String, Outbox>,
    /// The way out to the network, when the module has one.
    _egress: Option<Egress>,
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
        let mut events = BTreeMap::new();
        for s in &o.manifest.events.subscribe {
            let name = if s.process.is_empty() { o.manifest.main().unwrap_or("main") } else { &s.process };
            if !events.contains_key(name) {
                let file = o.keep.as_ref().map(|k| k.join("events").join(format!("{name}.jsonl")));
                if let Some(d) = file.as_ref().and_then(|f| f.parent()) {
                    std::fs::create_dir_all(d).map_err(|e| failed("the waiting events", e))?;
                }
                let b = Outbox::open(file.as_deref(), Default::default()).map_err(|e| failed("the waiting events", e))?;
                events.insert(name.to_owned(), b);
            }
        }
        let out = o.manifest.permission("network").filter(|_| !o.refuse.iter().any(|c| c == "network"));
        let egress = out.map(|p| {
            let record = record.clone();
            let allowed = if p.any { Allowed::Any } else { Allowed::Hosts(p.hosts.clone()) };
            Egress::start(allowed, move |a| record.add(Kind::Network, "", json!({"host": a.host, "port": a.port, "refused": a.refused})))
        });
        let egress = egress.transpose().map_err(|e| failed("the way out to the network", e))?;
        for (name, p) in &o.manifest.processes {
            let mut policy = Policy::of(p);
            (o.adjust)(&mut policy);
            let mut env = vec![];
            if has_data && o.manifest.capabilities(name).iter().any(|c| c == "data") {
                env.push((witty::env::DATA.to_owned(), data.to_string_lossy().into_owned()));
            }
            let capabilities = granted(&o, name);
            if let Some(e) = egress.as_ref().filter(|_| capabilities.iter().any(|c| c == "network")) {
                env.extend(e.env());
            }
            let claims = Claims { module: o.manifest.id.clone(), process: name.clone(), person: None, capabilities };
            let events: Option<Outbox> = events.get(name).cloned();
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
                changed: Arc::new(move |(state, why)| {
                    changed.0.add(Kind::State, &changed.1, json!({"state": state, "why": why}));
                    // What waited for it to run can go now.
                    if let Some(e) = events.as_ref().filter(|_| state == State::Running) {
                        e.nudge();
                    }
                }),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        let routes = o.routes.clone().map(Routes::new);
        let sockets_limits = o.sockets.clone();
        let h = Self(Arc::new(Inner {
            o,
            processes,
            routes,
            signer: signer.clone(),
            record,
            state: Mutex::new(state),
            sockets: Sockets::new(sockets_limits),
            data,
            events,
            _egress: egress,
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
        let mut tasks = vec![tokio::spawn(async move { drop(serving.await) })];
        for (name, events) in &h.0.events {
            tasks.push(tokio::spawn(deliver(h.weak(), name.clone(), events.clone())));
        }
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

    /// The address a view opens a socket at, for the bridge's `socket`: a signed address on
    /// `base` (such as `http://127.0.0.1:1234`, which becomes `ws://`) for this person, view and
    /// route, good for a minute to connect. The route has to say `x-witty-socket`.
    pub fn socket_url(&self, base: &str, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        if !self.0.o.manifest.views.contains_key(&w.view) {
            return Err(Problem::mismatch(format!("there is no view {:?}", w.view)));
        }
        let ticket = self.0.sockets.ticket(&self.0.signer, &self.0.o.manifest.id, routes, person, w)?;
        let rest = base.trim_end_matches('/');
        let rest = rest
            .strip_prefix("https://")
            .map(|r| format!("wss://{r}"))
            .or_else(|| rest.strip_prefix("http://").map(|r| format!("ws://{r}")));
        let rest = rest.ok_or_else(|| Problem::mismatch("the base address is http or https"))?;
        Ok(format!("{rest}/api/socket/{}?ticket={ticket}", witty_api::rt::escape(&w.operation)))
    }

    /// Opens the module's side of a socket for a ticket from [`socket_url`](Self::socket_url).
    /// `from` is the person the connection is known to be from, when the host knows: a ticket
    /// made for another is refused. Join it to the view's with [`sockets::Opened::relay`].
    pub async fn open_socket(&self, ticket: &str, operation: &str, from: Option<i64>) -> Result<sockets::Opened, Problem> {
        let id = &self.0.o.manifest.id;
        let (person, w) = self.0.sockets.read(&self.0.signer, id, ticket, operation, from)?;
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = routes.named(operation).filter(|o| sockets::is_socket(o)).ok_or_else(|| Problem::not_answered(operation))?;
        let slot = self.0.sockets.slot()?;
        let name = self.0.o.manifest.main().unwrap_or("main");
        let lease = self.process("")?.acquire().await?;
        let mut asked = self.asked(Some(&person), name, Duration::from_secs(30));
        asked.context.deadline = None; // it lasts as long as the person keeps it open
        let d = json!({"method": "GET", "path": sockets::Sockets::address(op, &w)?, "socket": true, "for": person.name});
        let opened = sockets::open(lease, slot, &asked, op, &w, self.0.sockets.limits()).await;
        let mut d = d;
        d["problem"] = json!(opened.as_ref().err().map(ToString::to_string));
        self.0.record.add(Kind::RouteCall, "", d);
        opened
    }

    /// Answers a browser's request to open a socket, as a host's route for it does: a signed
    /// address's ticket, the route it was made for, and the person it is known to be from (when it
    /// is). The caller serves it at `/api/socket/{operation}`.
    pub async fn accept_socket(
        &self,
        ws: axum::extract::ws::WebSocketUpgrade,
        operation: &str,
        ticket: &str,
        from: Option<i64>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        match self.open_socket(ticket, operation, from).await {
            Ok(opened) => sockets::hold(ws, self.0.sockets.limits()).on_upgrade(|view| opened.relay(view)),
            Err(p) => p.into_response(),
        }
    }

    /// How many sockets the module has open.
    pub fn open_sockets(&self) -> usize {
        self.0.sockets.count()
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

    /// Runs one of the module's checks, and waits for its answer.
    pub async fn run_check(&self, id: &str) -> Result<module::CheckResult, Problem> {
        let check = self.0.o.manifest.extends.checks.iter().find(|c| c.id == id);
        let check = check.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("the check {id}")))?;
        let within = Duration::from_secs(60);
        let start = Instant::now();
        self.0.record.add(Kind::Check, &check.process, json!({"check": id, "state": "started"}));
        let answer = async {
            let l = self.process(&check.process)?.acquire().await?;
            let c = module::ModuleClient(l.client(&self.asked(None, &check.process, within))?.0.within(within));
            c.run_check(id).await
        }
        .await;
        let state = match &answer {
            Ok(r) if r.ok => "ok",
            Ok(_) => "not ok",
            Err(_) => "failed",
        };
        let d = json!({"check": id, "state": state, "ms": start.elapsed().as_millis() as u64,
            "detail": answer.as_ref().ok().and_then(|r| r.detail.clone()),
            "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::Check, &check.process, d);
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
        self.queue(e.clone());
        e
    }

    fn queue(&self, e: module::Event) {
        let Some(s) = self.0.o.manifest.events.subscribe.iter().find(|s| s.r#type == e.r#type) else { return };
        let name = if s.process.is_empty() { self.0.o.manifest.main().unwrap_or("main") } else { &s.process };
        match self.0.events.get(name).map(|b| b.push(e)) {
            Some(Ok(n @ 1..)) => self.0.record.log(name, &format!("too much waits for this process, so {n} old events were dropped")),
            Some(Err(e)) => self.0.record.log(name, &format!("the waiting events can't be written: {e}")),
            _ => {}
        }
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

    /// The module's settings, with their defaults: the server's, and the defaults of the ones
    /// each person sets.
    pub fn settings(&self) -> BTreeMap<String, Value> {
        self.state().values()
    }

    /// What one person has set for themselves, with the defaults.
    pub fn person_settings(&self, person: i64) -> BTreeMap<String, Value> {
        self.state().person_values(person)
    }

    /// The names of the settings each person sets for themselves.
    pub fn person_setting_names(&self) -> Vec<String> {
        self.state().person_names()
    }

    /// Changes what a person has set for themselves, as they would, and tells the module.
    pub fn set_person_settings(&self, person: i64, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let keys: Vec<&String> = changed.keys().collect();
        let data = json!({ "keys": keys });
        self.state().set_person_settings(person, changed)?;
        self.send(api::events::SETTINGS_CHANGED, data);
        Ok(())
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
        let mut s = self.state();
        s.people.retain(|p| p.id != id);
        if s.mine.remove(&id).is_some() {
            let _ = s.save();
        }
        drop(s);
        self.send(api::events::USER_DELETED, json!({ "user": id }));
    }

    /// Chooses who may see statistics besides administrators, as the owner's setting does.
    pub fn set_stats_viewers(&self, who: Viewers) {
        self.state().stats.viewers = who;
    }

    /// Removes a library as an administrator would, and tells the module.
    pub fn remove_library(&self, id: &str) -> Result<(), Problem> {
        let kind = self.state().remove_library(id)?;
        self.send(api::events::LIBRARY_REMOVED, json!({ "library": id, "kind": kind }));
        Ok(())
    }

    /// The address of a picture of an item, for a view to show to a person: good for ten minutes,
    /// and only for this item. `kind` is primary, backdrop or thumb.
    pub fn image_url(&self, base: &str, person: &Person, item: &str, kind: &str, width: Option<i64>) -> Result<String, Problem> {
        self.image_url_lasting(base, person, item, kind, width, picture::LASTS)
    }

    /// Like [`image_url`](Self::image_url), for a time of its own, which tests shorten.
    pub fn image_url_lasting(
        &self,
        base: &str,
        person: &Person,
        item: &str,
        kind: &str,
        width: Option<i64>,
        lasts: Duration,
    ) -> Result<String, Problem> {
        if !["primary", "backdrop", "thumb"].contains(&kind) || width.is_some_and(|w| !(1..=picture::MAX_WIDTH).contains(&w)) {
            return Err(Problem::mismatch("kind is primary, backdrop or thumb, and width is 1 to 4096"));
        }
        if self.state().item(item).is_none() {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")));
        }
        let what = format!("image:{item}:{kind}:{}", width.unwrap_or(0));
        let claims =
            Claims { module: self.0.o.manifest.id.clone(), process: String::new(), person: Some(person.clone()), capabilities: vec![what] };
        let ticket = self.0.signer.mint(claims, lasts).0;
        Ok(format!("{}/api/items/{}/image?ticket={ticket}", base.trim_end_matches('/'), witty_api::rt::escape(item)))
    }

    /// The address of an item's motion clip, the video of a live photo, for a view to play for a
    /// person: good for ten minutes, and only for this item. An item with no clip gets WM4008.
    pub fn motion_url(&self, base: &str, person: &Person, item: &str) -> Result<String, Problem> {
        self.motion_url_lasting(base, person, item, picture::LASTS)
    }

    /// Like [`motion_url`](Self::motion_url), for a time of its own, which tests shorten.
    pub fn motion_url_lasting(&self, base: &str, person: &Person, item: &str, lasts: Duration) -> Result<String, Problem> {
        let s = self.state();
        let i = s.item(item).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")))?;
        if !picture::has_motion(&i.kind) {
            return Err(Problem::new(404, "WM4008", "The item has no motion clip", format!("item {item:?} has no motion clip")));
        }
        drop(s);
        let claims = Claims {
            module: self.0.o.manifest.id.clone(),
            process: String::new(),
            person: Some(person.clone()),
            capabilities: vec![format!("motion:{item}")],
        };
        let ticket = self.0.signer.mint(claims, lasts).0;
        Ok(format!("{}/api/items/{}/motion?ticket={ticket}", base.trim_end_matches('/'), witty_api::rt::escape(item)))
    }

    /// The clip an address made by [`motion_url`](Self::motion_url) serves: its type and bytes.
    /// An address that ran out, or was made for another item or for a picture, gets nothing.
    pub fn motion(&self, item: &str, ticket: &str) -> Result<(&'static str, Vec<u8>), Problem> {
        let c = self.0.signer.verify(ticket)?;
        let wrong = || Problem::new(403, "WM2003", "Not for this item", "the address was made for another item");
        let id = c.capabilities.first().and_then(|w| w.strip_prefix("motion:")).ok_or_else(wrong)?;
        if id != item || c.module != self.0.o.manifest.id {
            return Err(wrong());
        }
        let s = self.state();
        let i = s.item(item).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")))?;
        if !picture::has_motion(&i.kind) {
            return Err(Problem::new(404, "WM4008", "The item has no motion clip", format!("item {item:?} has no motion clip")));
        }
        Ok(("video/mp4", picture::CLIP.to_vec()))
    }

    /// The picture an address made by [`image_url`](Self::image_url) serves: its type and bytes.
    /// An address that ran out, or was made for another item, gets nothing.
    pub fn picture(&self, item: &str, ticket: &str) -> Result<(&'static str, Vec<u8>), Problem> {
        let c = self.0.signer.verify(ticket)?;
        let wrong = || Problem::new(403, "WM2003", "Not for this item", "the address was made for another picture");
        let what = c.capabilities.first().and_then(|w| w.strip_prefix("image:")).ok_or_else(wrong)?;
        let mut parts = what.rsplitn(3, ':');
        let (width, kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        if id != item || c.module != self.0.o.manifest.id {
            return Err(wrong());
        }
        let width = width.parse::<i64>().ok().filter(|w| *w > 0);
        let s = self.state();
        let i = s.item(item).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")))?;
        let who = c.person.map(|p| p.name).unwrap_or_default();
        Ok(("image/svg+xml", picture::svg(&i.title, &i.id, kind, width, &who).into_bytes()))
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

/// Delivers what waits for a process.
async fn deliver(h: Weak, name: String, events: Outbox) {
    let one = |e: module::Event| {
        let (h, name) = (h.clone(), name.clone());
        async move {
            let Some(h) = h.get() else { return Sent::Asleep };
            let wakes = h.0.o.manifest.events.subscribe.iter().any(|s| s.r#type == e.r#type && s.wake);
            if !wakes && h.0.processes.get(&name).is_none_or(|p| p.state() != State::Running) {
                return Sent::Asleep;
            }
            match h.deliver(&e).await {
                Ok(()) => Sent::Yes,
                // The supervisor's problems and no answer at all are about the process, not the event.
                Err(p) if p.code.starts_with("WM5") || p.code == "WM3005" => Sent::Unreachable,
                Err(_) => Sent::Refused,
            }
        }
    };
    let (h, n) = (h.clone(), name.clone());
    let log = move |l: String| {
        if let Some(h) = h.get() {
            h.0.record.log(&n, &l);
        }
    };
    events.run(one, log).await;
}
