// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What every host counts on, tried on a module that runs on WittyHost.

use crate::{WM8001, WM8002, project::Project};
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::{Duration, Instant},
};
use witty_api::{
    Problem,
    module::{JobRunWhy, Person},
};
use witty_diag::Diagnostic;
use witty_doc::{Kind, Op, Place};
use witty_host::WittyHost;
use witty_hostkit::{
    process::{Asked, State},
    routes::{Auth, Routes, auth},
};

/// The tests of what a module uses while it works. Over the low-end profile they warn and never
/// fail: a feature that needs more keeps it. Only `budget.idle` fails, since a module with nothing
/// to do must use next to nothing.
const BUSY: [&str; 2] = ["budget.start", "budget.memory"];

/// The low-end computer every module has to fit on: two slow cores and 2 GB of memory, with the
/// server and a film on it too.
pub mod low_end {
    use std::time::Duration;
    /// The most memory all of a module's processes may declare, without saying why it needs more.
    pub const MEMORY: u64 = 128 << 20;
    /// The most memory one run of a program with limits of its own (`programLimits`) may declare,
    /// without saying why it needs more.
    pub const PROGRAM: u64 = 512 << 20;
    /// The most CPU time a process may take to be ready.
    pub const START: Duration = Duration::from_millis(250);
    /// The largest share of a core a process may use with nothing to do.
    pub const IDLE: f64 = 0.01;
}

/// How a test went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// As it should be.
    Passed,
    /// Not as it should be.
    Failed,
    /// Busier than the low-end profile: worth knowing, never a failure. Only the idle test fails
    /// for resources; what a module needs while it works is its own to need.
    Warned,
    /// It isn't for this module, or can't be tried.
    Skipped,
}

/// One test.
#[derive(Debug, Clone, Serialize)]
pub struct Test {
    /// `routes.answer`.
    pub id: &'static str,
    /// What should be so.
    pub title: &'static str,
    /// How it went.
    pub outcome: Outcome,
    /// What was found.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<String>,
    /// How long it took, in milliseconds.
    pub ms: u64,
}

/// What a process used.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Used {
    /// Memory with nothing to do, in bytes.
    pub idle_memory: u64,
    /// The most memory seen, in bytes.
    pub peak_memory: u64,
    /// What witty.json says it needs, in bytes.
    pub budget: u64,
    /// It runs only when an administrator grants an optional permission (`optIn`), so the module's
    /// low-end budget doesn't count it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub opt_in: bool,
    /// The manifest says why it needs its memory (`limits.reason`), so the module's low-end total
    /// doesn't count it either. Its own limit still holds it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reasoned: bool,
    /// CPU time until it was ready, in milliseconds.
    pub start_cpu_ms: u64,
    /// The share of a core it used with nothing to do.
    pub idle_cpu: f64,
}

/// Everything that came out.
#[derive(Debug, Serialize)]
pub struct Results {
    /// The module.
    pub module: String,
    /// The module API it was held to.
    pub api: &'static str,
    /// Whether nothing failed.
    pub ok: bool,
    /// Each test.
    pub tests: Vec<Test>,
    /// What each process used.
    pub used: BTreeMap<String, Used>,
}

impl Results {
    /// The failed tests as diagnostics, for tools that show those.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let shown = self.tests.iter().filter(|t| matches!(t.outcome, Outcome::Failed | Outcome::Warned));
        shown
            .map(|t| {
                let d = Diagnostic::new(
                    if t.id.starts_with("budget.") { &WM8002 } else { &WM8001 },
                    format!("{}: {}", t.title, t.found.join("; ")),
                );
                if t.outcome == Outcome::Warned { d.warning() } else { d }
            })
            .collect()
    }

    /// The results as JUnit XML, which CI systems show.
    pub fn junit(&self) -> String {
        let safe = |s: &str| {
            s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace(|c: char| c.is_control(), " ")
        };
        let count = |o| self.tests.iter().filter(|t| t.outcome == o).count();
        let mut out = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuite name=\"witty test {}\" tests=\"{}\" failures=\"{}\" skipped=\"{}\">\n",
            self.module,
            self.tests.len(),
            count(Outcome::Failed),
            count(Outcome::Skipped)
        );
        for t in &self.tests {
            let inner = match t.outcome {
                Outcome::Passed => String::new(),
                Outcome::Failed => format!("<failure message=\"{}\"/>", safe(&t.found.join("; "))),
                Outcome::Skipped => format!("<skipped message=\"{}\"/>", safe(&t.found.join("; "))),
                Outcome::Warned => format!("<system-out>{}</system-out>", safe(&t.found.join("; "))),
            };
            out += &format!(
                "  <testcase classname=\"{}\" name=\"{}\" time=\"{:.3}\">{inner}</testcase>\n",
                t.id,
                safe(t.title),
                t.ms as f64 / 1000.0
            );
        }
        out + "</testsuite>\n"
    }
}

/// What a test found wrong, or that it doesn't apply, or that it passed with something to know.
enum Found {
    Wrong(Vec<String>),
    Skip(String),
    Noted(Vec<String>),
}

/// How a route did, tried with its example.
enum Tried {
    /// It answered as its document says.
    Right,
    /// It didn't.
    Wrong(String),
    /// It can't be tried, and why.
    Not(String),
    /// It said that it can't answer, after asking for a feature of another module that isn't here.
    Without(String),
}

type Checked = Result<(), Found>;

fn wrong(v: Vec<String>) -> Checked {
    if v.is_empty() { Ok(()) } else { Err(Found::Wrong(v)) }
}

fn skip(why: &str) -> Checked {
    Err(Found::Skip(why.into()))
}

impl From<Problem> for Found {
    fn from(p: Problem) -> Self {
        Self::Wrong(vec![p.to_string()])
    }
}

struct Run<'a> {
    p: &'a Project,
    h: WittyHost,
    doc: Value,
    programs: &'a BTreeMap<String, PathBuf>,
    used: BTreeMap<String, Used>,
}

/// The names of the [`test_people`], in their order: what a feature's example calls them.
const NAMES: [&str; 3] = ["admin", "adult", "kid"];

/// The id of the adult of the [`test_people`].
const ADULT: &str = "1002";

/// The people `witty test` tries a module as, each with settings and storage of their own: `admin`
/// (an administrator), `adult` (a grown-up with nothing limited) and `kid` (under 13, with games
/// and music turned off, and every parental feature of the module off). A feature's example says
/// `"as": "adult"` to run as one; routes run as `admin` and `adult`. Their ids are account numbers,
/// as a server's are: `1001`, `1002` and `1003`.
pub fn test_people() -> [witty_api::module::Person; 3] {
    use witty_api::module::PersonKindsOff;
    let one = |id: &str, name: &str, admin: bool, max_age: Option<i64>, kinds_off: Vec<PersonKindsOff>| {
        let limited = max_age.is_some() || !kinds_off.is_empty();
        Person { id: id.into(), name: name.into(), admin, max_age, kinds_off, limited, ..Default::default() }
    };
    [
        one("1001", "Admin", true, None, vec![]),
        one(ADULT, "Adult", false, None, vec![]),
        one("1003", "Kid", false, Some(12), vec![PersonKindsOff::Game, PersonKindsOff::Music]),
    ]
}

/// Tries a module, from programs built before. `told` hears of each test as it ends.
pub async fn test(p: &Project, programs: &BTreeMap<String, PathBuf>, told: &mut (dyn FnMut(&Test) + Send)) -> Result<Results, Problem> {
    // No idle stop, and no health visits of the host's own: the checks ask for health themselves,
    // and a visit inside the quiet window would be counted as the module's work.
    let h = p.run(programs, |o| {
        o.adjust = |policy| {
            policy.idle = None;
            policy.health = Duration::from_secs(24 * 60 * 60);
        };
        o.people = test_people().into();
    })?;
    let doc = std::fs::read_to_string(p.dir.join(&p.manifest.routes)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut r = Run { p, h, doc, programs, used: BTreeMap::new() };
    let mut tests = Vec::new();
    macro_rules! tests {
        ($($id:literal $title:literal $f:ident)*) => { $({
            let start = Instant::now();
            let found = if p.manifest.processes.is_empty() && $id != "views.load" { skip("the module runs nothing") } else { r.$f().await };
            let (outcome, found) = match found {
                Ok(()) => (Outcome::Passed, vec![]),
                Err(Found::Wrong(w)) if BUSY.contains(&$id) => (Outcome::Warned, w),
                Err(Found::Wrong(w)) => (Outcome::Failed, w),
                Err(Found::Skip(w)) => (Outcome::Skipped, vec![w]),
                Err(Found::Noted(w)) => (Outcome::Passed, w),
            };
            let t = Test { id: $id, title: $title, outcome, found, ms: start.elapsed().as_millis() as u64 };
            told(&t);
            tests.push(t);
        })* };
    }
    tests! {
        "process.start" "Every process starts, and says it is ready" start
        "budget.start" "Starting takes little of the CPU" start_budget
        "budget.idle" "A process with nothing to do uses next to nothing" idle_budget
        "security.host-only" "Only the host is answered" host_only
        "routes.answer" "Every route answers as the routes document says" routes_answer
        "routes.refuse" "A request that makes no sense is refused, not a failure" routes_refuse
        "jobs.run" "Every job runs" jobs
        "checks.run" "Every check answers, whether it finds something or not" checks
        "diagnose.report" "A diagnose of each kind ends done with a report within a minute" diagnose
        "diagnose.cancel" "A diagnose that is cancelled stops within 10 seconds" diagnose_cancel
        "scan.identify" "A module that identifies files answers for one with its endings" identify
        "scan.facets" "A module with facets fills in every one" facets
        "sources.answer" "Every data source of the screens is answered" sources
        "features.answer" "A module that provides a feature answers every call of its contract" features
        "views.load" "Every view comes up without an error or a request that fails" views
        "programs.start" "Every program of the module's own starts, and stops when asked" own_programs
        "events.once" "An event that comes twice is fine" events
        "lifecycle.switch" "It can be turned off and on" switch
        "lifecycle.backup" "It can be backed up and restored" backup
        "people.forget" "Nothing is kept about an account that was deleted" forget
        "budget.memory" "It stays within the memory it declares, with room to spare" memory
        "process.recover" "It works again after a crash" recover
        "process.stop" "It stops by itself when asked" stop
    }
    r.h.stop().await;
    Ok(Results {
        module: p.manifest.id.clone(),
        api: witty_schemas::API,
        ok: tests.iter().all(|t| t.outcome != Outcome::Failed),
        tests,
        used: r.used,
    })
}

/// How long the idle check watches. Windows counts processor time in ticks of about 15.6 ms, so
/// one tick here is 0.3%, well under the 1% a process may use.
const QUIET: Duration = Duration::from_secs(5);

impl Run<'_> {
    fn measure(&mut self) {
        for (name, p) in self.h.processes() {
            if let Some(u) = p.usage() {
                let used = self.used.entry(name.clone()).or_default();
                used.peak_memory = used.peak_memory.max(u.peak);
            }
        }
    }

    async fn start(&mut self) -> Checked {
        let mut bad = vec![];
        for (name, p) in self.h.processes() {
            match p.acquire().await {
                Err(e) => {
                    bad.push(e.to_string());
                    // What it printed says why, when it started at all.
                    let lines = self.h.record().since(0).into_iter().filter(|e| e.kind == witty_host::Kind::Log && e.process == *name);
                    bad.extend(lines.filter_map(|e| e.data["text"].as_str().map(str::to_owned)).take(10));
                }
                Ok(_) => {
                    let u = p.usage().unwrap_or_default();
                    let budget = witty_manifest::size(&self.p.manifest.processes[name].limits.memory).unwrap_or_default();
                    let opt_in = !self.p.manifest.processes[name].opt_in.is_empty();
                    let reasoned = !self.p.manifest.processes[name].limits.reason.is_empty();
                    let start_cpu_ms = u.cpu.as_millis() as u64;
                    self.used.insert(name.clone(), Used { start_cpu_ms, budget, opt_in, reasoned, ..Default::default() });
                }
            }
        }
        wrong(bad)
    }

    async fn start_budget(&mut self) -> Checked {
        let most = low_end::START.as_millis() as u64;
        let slow = self.used.iter().filter(|(_, u)| u.start_cpu_ms > most);
        wrong(slow.map(|(n, u)| format!("{n} took {} ms of CPU time to be ready, and may take {most}", u.start_cpu_ms)).collect())
    }

    async fn idle_budget(&mut self) -> Checked {
        let before: BTreeMap<String, _> = self.h.processes().iter().filter_map(|(n, p)| Some((n.clone(), p.usage()?))).collect();
        let start = Instant::now();
        tokio::time::sleep(QUIET).await;
        let mut bad = vec![];
        for (name, p) in self.h.processes() {
            let (Some(b), Some(u)) = (before.get(name), p.usage()) else { continue };
            let share = u.cpu.saturating_sub(b.cpu).as_secs_f64() / start.elapsed().as_secs_f64();
            let used = self.used.entry(name.clone()).or_default();
            (used.idle_cpu, used.idle_memory) = (share, u.memory);
            if share > low_end::IDLE {
                bad.push(format!(
                    "{name} used {:.1}% of a core with nothing to do, and may use {:.0}%",
                    share * 100.0,
                    low_end::IDLE * 100.0
                ));
            }
        }
        wrong(bad)
    }

    async fn host_only(&mut self) -> Checked {
        let mut bad = vec![];
        for (name, p) in self.h.processes() {
            let l = p.acquire().await?;
            for path in ["/.well-known/witty/health", "/v1/lifecycle/disable", "/http/"] {
                for secret in [None, Some("Bearer guess")] {
                    let mut r = Request::get(format!("http://m{path}"));
                    if let Some(s) = secret {
                        r = r.header("authorization", s);
                    }
                    let a = l.http().send(r.body(Body::empty()).expect("a request")).await?;
                    if a.status() != StatusCode::UNAUTHORIZED {
                        bad.push(format!("{name} answered {} to a stranger at {path}, and should answer 401", a.status()));
                    }
                }
            }
        }
        wrong(bad)
    }

    /// Makes a request for an operation from its document, or says what it would need.
    fn request(&self, op: &Op, body: Option<&str>) -> Result<Request<Body>, String> {
        let spec = &self.doc["paths"][&op.path][op.method.to_lowercase()];
        let example = |name: &str| {
            let p = spec["parameters"].as_array()?.iter().find(|p| p["name"] == name)?;
            let v = p["schema"]["examples"].get(0).or_else(|| p["schema"].get("default"))?;
            Some(v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        };
        let (mut path, mut query) = (op.path.clone(), vec![]);
        for p in op.params.iter().filter(|p| p.required) {
            let v = example(&p.name).ok_or_else(|| format!("{} needs an example of {} in the document to be tried", op.id, p.name))?;
            match p.place {
                Place::Path => path = path.replace(&format!("{{{}}}", p.name), &v),
                Place::Query => query.push(format!("{}={v}", p.name)),
                Place::Header => return Err(format!("{} needs a header", op.id)),
            }
        }
        if auth(op) == Auth::Ticket {
            query.push(format!("ticket={}", self.h.ticket(&path)));
        }
        if !query.is_empty() {
            path = format!("{path}?{}", query.join("&"));
        }
        let mut r = Request::builder().method(op.method.as_str()).uri(path);
        if body.is_some() {
            r = r.header("content-type", "application/json");
        }
        r.body(Body::from(body.unwrap_or_default().to_owned())).map_err(|e| e.to_string())
    }

    /// The request `witty test` tries a route with, from the examples in its document, and who
    /// asks. Or why it isn't tried.
    fn attempt(&self, op: &Op) -> Result<(Person, Request<Body>), String> {
        if let Some(why) = untried(op) {
            return Err(why);
        }
        let content = &self.doc["paths"][&op.path][op.method.to_lowercase()]["requestBody"]["content"];
        let r = if op.raw_body {
            let kind = op.upload.first().map_or("application/octet-stream", String::as_str);
            match content[kind]["example"].as_str() {
                Some(e) => {
                    let mut r = self.request(op, None)?;
                    r.headers_mut().insert("content-type", kind.parse().map_err(|_| format!("{kind} isn't a content type"))?);
                    *r.body_mut() = Body::from(example_bytes(e).ok_or_else(|| format!("{}: the example isn't base64", op.id))?);
                    r
                }
                None if op.body_required => {
                    return Err(format!("{} needs a file as its body, and the document has no example of one", op.id));
                }
                None => self.request(op, None)?,
            }
        } else {
            let example = &content["application/json"]["example"];
            if op.body.is_some() && example.is_null() {
                return Err(format!("{} needs an example body in the document to be tried", op.id));
            }
            self.request(op, op.body.is_some().then(|| example.to_string()).as_deref())?
        };
        let [admin, person, _] = test_people();
        Ok((if auth(op) == Auth::Admin { admin } else { person }, r))
    }

    /// Tries a route with its example, which should answer as its document says.
    async fn try_route(&self, op: &Op) -> Tried {
        let (who, r) = match self.attempt(op) {
            Ok(a) => a,
            Err(why) => return Tried::Not(why),
        };
        let before = self.h.record().since(0).last().map_or(0, |e| e.id);
        let a = match self.h.request(Some(&who), r).await {
            Err(p) => return Tried::Wrong(format!("{}: {p}", op.id)),
            Ok(a) => a,
        };
        let status = a.status().as_u16();
        let body = match to_bytes(a.into_body(), 64 << 20).await {
            Ok(b) => b,
            Err(e) => return Tried::Wrong(format!("{}: {e}", op.id)),
        };
        let Err(why) = self.answer(op, status, &body) else { return Tried::Right };
        // Another module's feature that isn't here: the host saw the route ask for it, so it isn't
        // the module's word alone. The error still has to be one the document lists.
        match absent(&self.p.manifest, &self.h.record().since(before)) {
            Some(f) if status != 500 && listed_problem(op, status, &body, &['4', '5']).is_ok() => {
                Tried::Without(format!("{} answered {status}: it asked for {f}, which another module provides", op.id))
            }
            _ => Tried::Wrong(format!("{}: {why}", op.id)),
        }
    }

    /// The routes that have nothing to give until another was called (`x-witty-test-setup`): each
    /// says so first, with an error its document lists, and then the calls that set them up are made.
    /// Gives what was wrong, and the setups that can't work without another module's feature.
    async fn set_up(&self, routes: &Routes) -> (Vec<String>, BTreeSet<String>) {
        let (mut bad, mut first, mut without) = (vec![], BTreeSet::new(), BTreeSet::new());
        for op in routes.all() {
            let Some(setup) = op.ext.get("x-witty-test-setup").and_then(Value::as_str) else { continue };
            let Ok((who, r)) = self.attempt(op) else { continue };
            first.insert(setup.to_owned());
            match self.h.request(Some(&who), r).await {
                Err(p) => bad.push(format!("{}, before {setup}: {p}", op.id)),
                Ok(a) => bad.extend(refusal(op, a).await.err().map(|e| format!("{}, before {setup}: {e}", op.id))),
            }
        }
        for name in first {
            let Some(op) = routes.named(&name) else {
                bad.push(format!("no route has the operationId {name}, which x-witty-test-setup names"));
                continue;
            };
            match self.try_route(op).await {
                Tried::Right => {}
                Tried::Wrong(why) => bad.push(why),
                Tried::Not(why) => bad.push(format!("a route is tried only after {name}, but {why}")),
                Tried::Without(_) => drop(without.insert(name)),
            }
        }
        (bad, without)
    }

    async fn routes_answer(&mut self) -> Checked {
        let Some(routes) = self.h.routes().cloned() else { return skip("the module has no routes") };
        let (mut not, mut without, mut tried) = (vec![], vec![], 0);
        let (mut bad, waiting) = self.set_up(&routes).await;
        for op in routes.all() {
            if let Some(s) = op.ext.get("x-witty-test-setup").and_then(Value::as_str).filter(|s| waiting.contains(*s)) {
                without.push(format!("{} is tried only after {s}, which needs another module", op.id));
                continue;
            }
            match self.try_route(op).await {
                Tried::Not(why) => not.push(why),
                Tried::Without(why) => without.push(why),
                Tried::Right => tried += 1,
                Tried::Wrong(why) => {
                    tried += 1;
                    bad.push(why);
                }
            }
            self.measure();
        }
        match (tried, bad.is_empty()) {
            (0, true) => Err(Found::Skip(without.into_iter().chain(not).collect::<Vec<_>>().join("; "))),
            (_, true) if !without.is_empty() => Err(Found::Noted(without)),
            _ => wrong(bad),
        }
    }

    fn answer(&self, op: &Op, status: u16, body: &[u8]) -> Result<(), String> {
        if !op.statuses.contains(&status) {
            let want = op.statuses.iter().map(u16::to_string).collect::<Vec<_>>().join(" or ");
            return Err(format!("it answered {status}, not {want}: {}", start_of(body)));
        }
        let Some(name) = &op.answer else { return Ok(()) };
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("the answer isn't JSON: {e}"))?;
        let schema = answer_schema(&self.doc, name);
        let m = witty_schemas::mismatches(&witty_schemas::compile(&schema)?, &v);
        m.first().map_or(Ok(()), |m| Err(format!("the answer isn't a {name}: {} {}", m.pointer, m.message)))
    }

    async fn routes_refuse(&mut self) -> Checked {
        let Some(routes) = self.h.routes().cloned() else { return skip("the module has no routes") };
        let admin = &test_people()[0];
        let mut bad = vec![];
        let mut tried = 0;
        for op in routes.all() {
            // A body that isn't JSON, and for a whole number in the path, a word.
            let word = op.params.iter().find(|p| p.place == Place::Path && matches!(p.kind, Kind::Integer));
            let r = match (&op.body, word) {
                (Some(_), _) => self.request(op, Some("{")),
                (None, Some(p)) => Request::builder()
                    .method(op.method.as_str())
                    .uri(op.path.replace(&format!("{{{}}}", p.name), "word").replace(['{', '}'], ""))
                    .body(Body::empty())
                    .map_err(|e| e.to_string()),
                _ => continue,
            };
            let Ok(r) = r else { continue };
            tried += 1;
            let status = self.h.request(Some(admin), r).await.map_or_else(|p| p.status, |a| a.status().as_u16());
            if !(400..500).contains(&status) {
                bad.push(format!("{} answered {status}, and should answer 400", op.id));
            }
        }
        if tried == 0 { skip("no route takes a body or a number") } else { wrong(bad) }
    }

    async fn jobs(&mut self) -> Checked {
        let jobs = self.p.manifest.extends.jobs.clone();
        if jobs.is_empty() {
            return skip("the module has no jobs");
        }
        let mut bad = vec![];
        for j in jobs {
            let within = Duration::from_secs(120);
            match tokio::time::timeout(within, self.h.run_job(&j.id, JobRunWhy::default())).await {
                Err(_) => bad.push(format!("{} wasn't done after {within:?}", j.id)),
                Ok(Err(p)) => bad.push(format!("{}: {p}", j.id)),
                Ok(Ok(_)) => {}
            }
            self.measure();
        }
        wrong(bad)
    }

    async fn checks(&mut self) -> Checked {
        let checks = self.p.manifest.extends.checks.clone();
        if checks.is_empty() {
            return skip("the module has no checks");
        }
        let mut bad = vec![];
        for c in checks {
            // The host gives a check a minute. An administrator is waiting for it.
            let within = Duration::from_secs(60);
            match tokio::time::timeout(within, self.h.run_check(&c.id)).await {
                Err(_) => bad.push(format!("{} wasn't answered after {within:?}", c.id)),
                Ok(Err(p)) => bad.push(format!("{}: {p}", c.id)),
                Ok(Ok(_)) => {}
            }
            self.measure();
        }
        wrong(bad)
    }

    /// A temporary folder or file of a diagnose kind: a folder with its markers in it, or a file with
    /// its first ending.
    fn diagnosed(k: &witty_manifest::DiagnoseKind) -> std::io::Result<(tempfile::TempDir, PathBuf)> {
        let d = tempfile::tempdir()?;
        let at = match (k.markers.is_empty(), k.extensions.first()) {
            (true, Some(ext)) => {
                let f = d.path().join(format!("test{ext}"));
                std::fs::write(&f, [0_u8; 2048])?;
                f
            }
            _ => {
                let folder = d.path().join("picked");
                for m in &k.markers {
                    std::fs::create_dir_all(folder.join(m))?;
                }
                std::fs::create_dir_all(&folder)?;
                folder
            }
        };
        Ok((d, at))
    }

    async fn diagnose(&mut self) -> Checked {
        let Some(d) = self.p.manifest.extends.diagnose.clone() else {
            return skip("the module diagnoses nothing");
        };
        let mut bad = vec![];
        for k in &d.kinds {
            let (_keep, at) = Self::diagnosed(k).map_err(|e| Found::Wrong(vec![format!("a folder for {}: {e}", k.name)]))?;
            // An administrator is waiting for it: a minute.
            let within = Duration::from_secs(60);
            let answer = async {
                let task = self.h.start_diagnose(&k.name, &at, json!({})).await?;
                self.h.wait_task(&task, within).await
            };
            match answer.await {
                Err(p) => bad.push(format!("{}: {p}", k.name)),
                Ok(t) if t.state != witty_host::TaskState::Done => {
                    bad.push(format!("{} ended {:?}: {}", k.name, t.state, t.result.unwrap_or_default()));
                }
                Ok(t) if t.report.is_none() => bad.push(format!("{} ended done with no report", k.name)),
                Ok(_) => {}
            }
            self.measure();
        }
        wrong(bad)
    }

    async fn diagnose_cancel(&mut self) -> Checked {
        let Some(k) = self.p.manifest.extends.diagnose.as_ref().and_then(|d| d.kinds.first()).cloned() else {
            return skip("the module diagnoses nothing");
        };
        let (_keep, at) = Self::diagnosed(&k).map_err(|e| Found::Wrong(vec![format!("a folder for {}: {e}", k.name)]))?;
        let task = self.h.start_diagnose(&k.name, &at, json!({})).await?;
        if self.h.cancel_task(&task).is_err() {
            // It ended before it could be cancelled: nothing to stop.
            return Ok(());
        }
        let t = self.h.wait_task(&task, Duration::from_secs(11)).await?;
        match t.state {
            witty_host::TaskState::Cancelled | witty_host::TaskState::Done => Ok(()),
            s => wrong(vec![format!("{} was cancelled and ended {s:?}: {}", k.name, t.result.unwrap_or_default())]),
        }
    }

    /// The client for the process of the scan hook.
    async fn scanner(&self, process: &str) -> Result<witty_api::module::ModuleClient, Found> {
        let p = self.h.process(process)?;
        Ok(p.acquire().await?.client(&Asked::default())?)
    }

    async fn identify(&mut self) -> Checked {
        let Some(scan) = self.p.manifest.extends.scan.clone().filter(|s| s.identify) else {
            return skip("the module doesn't identify files");
        };
        if scan.extensions.is_empty() {
            return skip("the module lists no file name endings to try");
        }
        let c = self.scanner(&scan.process).await?;
        let kind = scan.library_kinds.first().cloned().unwrap_or_default();
        let mut bad = vec![];
        if scan.batch {
            // The host asks scanIdentifyBatch in place of scanIdentify: all the endings in one folder.
            let files: Vec<_> = scan
                .extensions
                .iter()
                .map(|ext| witty_api::module::Identify {
                    library: "test".into(),
                    kind: kind.clone(),
                    path: format!("test{ext}"),
                    ..Default::default()
                })
                .collect();
            let batch = witty_api::module::IdentifyBatch { library: "test".into(), kind, folder: String::new(), files: files.clone() };
            let within = Duration::from_secs(30);
            match tokio::time::timeout(within, c.scan_identify_batch(&batch)).await {
                Err(_) => bad.push(format!("a batch of {} files wasn't answered after {within:?}", files.len())),
                Ok(Err(p)) => bad.push(format!("a batch of {} files: {p}", files.len())),
                Ok(Ok(a)) if a.results.len() != files.len() => {
                    bad.push(format!(
                        "a batch of {} files was answered with {} results: one for each file, in order",
                        files.len(),
                        a.results.len()
                    ));
                }
                Ok(Ok(a)) => {
                    for (file, r) in files.iter().zip(&a.results) {
                        if let Err(p) = witty_host::sibling_files(&file.path, &r.files) {
                            bad.push(format!("{} claims files that don't fit: {p}", file.path));
                        }
                    }
                }
            }
            self.measure();
            return wrong(bad);
        }
        for ext in &scan.extensions {
            let file = witty_api::module::Identify {
                library: "test".into(),
                kind: kind.clone(),
                path: format!("test{ext}"),
                ..Default::default()
            };
            let within = Duration::from_secs(30);
            match tokio::time::timeout(within, c.scan_identify(&file)).await {
                Err(_) => bad.push(format!("a file ending {ext} wasn't answered after {within:?}")),
                Ok(Err(p)) => bad.push(format!("a file ending {ext}: {p}")),
                Ok(Ok(a)) => {
                    // Files claimed for the item must stay in the folder of the file.
                    if let Err(p) = witty_host::sibling_files(&file.path, &a.files) {
                        bad.push(format!("a file ending {ext} claims files that don't fit: {p}"));
                    }
                }
            }
            self.measure();
        }
        wrong(bad)
    }

    async fn features(&mut self) -> Checked {
        if self.p.manifest.provides.is_empty() {
            return skip("the module provides no shared feature");
        }
        let mut bad = vec![];
        for f in self.p.manifest.provides.clone() {
            let contract = std::fs::read_to_string(self.p.dir.join(&f.contract)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
            let Some(contract) = contract else {
                bad.push(format!("{}: the contract can't be read", f.name));
                continue;
            };
            let l = match self.h.process(&f.process)?.acquire().await {
                Ok(l) => l,
                Err(e) => {
                    bad.push(format!("{}: {e}", f.name));
                    continue;
                }
            };
            for call in contract["calls"].as_array().into_iter().flatten() {
                let name = call["name"].as_str().unwrap_or_default();
                let Some(answer_schema) = witty_schemas::compile(&call["response"]).ok() else { continue };
                for (n, e) in call["examples"].as_array().into_iter().flatten().enumerate() {
                    let within = Duration::from_secs(30);
                    let at = format!("{}.{name} example {n}", f.name);
                    // With no "as" an example runs for nobody; with one, as that person.
                    let person = match e["as"].as_str() {
                        None => None,
                        Some(who) => match NAMES.into_iter().zip(test_people()).find(|(name, _)| *name == who) {
                            Some((_, p)) => Some(p),
                            None => {
                                bad.push(format!("{at}: as {who:?} isn't one of admin, adult and kid"));
                                continue;
                            }
                        },
                    };
                    let c = l.client(&self.h.asked(person.as_ref(), &f.process, within))?;
                    match tokio::time::timeout(within, c.answer_feature(&f.name, name, &e["request"])).await {
                        Err(_) => bad.push(format!("{at} wasn't answered after {within:?}")),
                        Ok(Err(p)) if e.get("problem").is_some() => {
                            let (status, code) = (e["problem"]["status"].as_u64(), e["problem"]["code"].as_str());
                            if status != Some(u64::from(p.status)) || code.is_some_and(|c| c != p.code) {
                                bad.push(format!("{at}: expected the problem {}, got {p}", e["problem"]));
                            }
                        }
                        Ok(Ok(_)) if e.get("problem").is_some() => {
                            bad.push(format!("{at}: expected the problem {}, got an answer", e["problem"]));
                        }
                        Ok(Err(p)) => bad.push(format!("{at}: {p}")),
                        Ok(Ok(a)) => {
                            if let Some(m) = witty_schemas::mismatches(&answer_schema, &a).first() {
                                bad.push(format!("{at}: the answer doesn't fit the contract at {}: {}", m.pointer, m.message));
                            }
                        }
                    }
                    // An example for a person that is answered is tried for nobody too: it has to refuse.
                    if person.is_some() && e.get("problem").is_none() {
                        let c = l.client(&self.h.asked(None, &f.process, within))?;
                        let who = e["as"].as_str().unwrap_or_default();
                        match tokio::time::timeout(within, c.answer_feature(&f.name, name, &e["request"])).await {
                            Err(_) => bad.push(format!("{at} wasn't answered for nobody after {within:?}")),
                            Ok(Err(p)) if matches!(p.status, 401 | 403) => {}
                            Ok(Err(p)) => {
                                bad.push(format!("{at}: for nobody it should refuse with 401 or 403 (it answers as {who}), got {p}"))
                            }
                            Ok(Ok(_)) => {
                                bad.push(format!("{at}: it answered for nobody, and should refuse with 401 or 403 (it answers as {who})"))
                            }
                        }
                    }
                    self.measure();
                }
            }
        }
        wrong(bad)
    }

    async fn facets(&mut self) -> Checked {
        let Some(scan) = self.p.manifest.extends.scan.clone().filter(|s| !s.facets.is_empty()) else {
            return skip("the module declares no facets");
        };
        let c = self.scanner(&scan.process).await?;
        let item = witty_api::module::Describe {
            item: "1".into(),
            library: "test".into(),
            kind: scan.library_kinds.first().cloned().unwrap_or_default(),
            module_kind: None,
            path: format!("test{}", scan.extensions.first().map_or("", String::as_str)),
        };
        let within = Duration::from_secs(30);
        let described = match tokio::time::timeout(within, c.scan_describe(&item)).await {
            Err(_) => return wrong(vec![format!("describing an item wasn't done after {within:?}")]),
            Ok(r) => r?,
        };
        self.measure();
        let missing = scan.facets.iter().filter(|f| !described.fields.contains_key(&f.id));
        wrong(missing.map(|f| format!("the answer of scanDescribe has no {:?} in fields", f.id)).collect())
    }

    /// Asks for every data source the screens files have, by its short name as a server does. What it answers, or
    /// refuses without an item, is its own business: only one that nothing answers is wrong.
    async fn sources(&mut self) -> Checked {
        let mut names = std::collections::BTreeSet::new();
        for file in self.p.screens() {
            let (Some(f), _) = witty_screens_kit::open(&self.p.dir, &file) else { continue };
            let witty_screens_kit::Content::Module(ui) = f.content else { continue };
            names.extend(ui.sources.into_iter().map(|s| s.kind));
        }
        if names.is_empty() {
            return skip("the screens have no data sources of the module's own");
        }
        let prefix = format!("{}.", self.p.manifest.id);
        let ask = witty_api::module::SourceRequest { limit: Some(1), ..Default::default() };
        let admin = &test_people()[0];
        let mut bad = vec![];
        for name in &names {
            let short = name.strip_prefix(&prefix).unwrap_or(name);
            let asked = self.h.source(Some(admin), short, &ask);
            // One that takes its time is answered by something.
            if let Ok(Err(p)) = tokio::time::timeout(Duration::from_secs(5), asked).await
                && p.code == "WM3001"
            {
                bad.push(format!("nothing answers {name:?}: the module registers it with source({short:?}, ...)"));
            }
        }
        self.measure();
        wrong(bad)
    }

    /// Made-up data for one of the host's events, as the Host API's document describes it. A person
    /// in it is one of [`test_people`], but for the account that was deleted.
    fn data(kind: &str) -> Value {
        match kind {
            "library.scan.finished" => json!({"library": "101", "scan": "scan-1", "added": 1}),
            "library.scan.started" => json!({"library": "101", "scan": "scan-1"}),
            "library.scan.progress" => json!({"library": "101", "scan": "scan-1", "done": 3, "found": 1}),
            "task.cancelled" => json!({"id": "task-1"}),
            "library.items.changed" => json!({"library": "101", "kind": "movie", "added": ["1"], "changed": [], "removed": []}),
            "library.removed" => json!({"library": "101", "kind": "movies"}),
            "user.deleted" => json!({"user": "999"}),
            "user.limits.changed" => json!({"user": ADULT}),
            "item.reaction.changed" => json!({"item": "1", "person": ADULT, "value": 1}),
            "settings.changed" => json!({"keys": []}),
            k if k.starts_with("playback.") => json!({"item": "1", "user": ADULT, "position": 1.0}),
            "session.stopped" => json!({"session": "session-1", "reason": "server"}),
            "transcode.ended" => json!({"session": "session-1", "reason": "done"}),
            "wake.due" => json!({"key": "test", "at": 1_760_000_000}),
            "room.ended" => json!({"id": "room-1", "why": "ended", "code": 0, "log": ""}),
            "activity.changed" => json!({"playing": 1}),
            _ => json!({"item": "1", "library": "101", "kind": "movie"}),
        }
    }

    async fn events(&mut self) -> Checked {
        let host: Vec<_> =
            self.p.manifest.events.subscribe.iter().filter(|s| witty_api::host::events::ALL.contains(&s.r#type.as_str())).collect();
        if host.is_empty() {
            return skip("the module subscribes to none of the host's events");
        }
        let mut bad = vec![];
        for s in host {
            let mut data = Self::data(&s.r#type);
            if let Some(k) = s.kinds.first() {
                data["kind"] = json!(k);
            }
            let e = witty_api::module::Event {
                id: format!("test-{}", s.r#type),
                r#type: s.r#type.clone(),
                source: "host".into(),
                data,
                ..Default::default()
            };
            for time in ["first", "second"] {
                if let Err(p) = self.h.deliver(&e).await {
                    bad.push(format!("{}, the {time} time: {p}", s.r#type));
                }
            }
        }
        wrong(bad)
    }

    /// Each view, opened once in a browser this computer has. It has no window and makes no sound.
    async fn views(&mut self) -> Checked {
        if self.p.manifest.views.is_empty() {
            return skip("the module has no views");
        }
        match crate::views::load(&self.h, &test_people()[0].id).await {
            crate::views::Loaded::NoBrowser(why) => skip(&why),
            crate::views::Loaded::Views(found) => wrong(found),
        }
    }

    /// The programs that are no process of it, which it starts itself (`programs` of the permission). Its
    /// arguments are the module's to know, so each is started without any: one that says how it is used and
    /// ends is fine, and so is one that runs until it is asked to stop.
    async fn own_programs(&mut self) -> Checked {
        let own: Vec<&str> = self.p.manifest.own_programs().collect();
        if own.is_empty() {
            return skip("the module starts no program of its own");
        }
        // Elsewhere a program could open a window, and nothing keeps it from that.
        if !cfg!(target_os = "linux") {
            return skip("they are tried on Linux, where they can't open a window");
        }
        let mut bad = vec![];
        for name in own {
            let Some(program) = self.programs.get(name) else {
                bad.push(format!("{name} wasn't built"));
                continue;
            };
            bad.extend(runs(program).await.err().map(|why| format!("{name} {why}")));
        }
        wrong(bad)
    }

    async fn switch(&mut self) -> Checked {
        for p in self.h.processes().values() {
            let c = p.acquire().await?.client(&Asked::default())?;
            c.lifecycle_disable().await?;
            c.lifecycle_enable().await?;
            c.health().await?;
        }
        Ok(())
    }

    async fn backup(&mut self) -> Checked {
        if self.p.manifest.data.is_none() {
            return skip("the module keeps no files");
        }
        let p = self.h.process("")?;
        let c = p.acquire().await?.client(&Asked::default())?;
        c.lifecycle_backup().await?;
        let copy = tempfile::tempdir().map_err(|e| Found::Wrong(vec![e.to_string()]))?;
        let copied = copy_all(self.h.data(), copy.path());
        c.lifecycle_backed_up(&witty_api::module::BackedUp { worked: copied.is_ok() }).await?;
        copied.map_err(|e| Found::Wrong(vec![format!("copying the data folder: {e}")]))?;
        c.lifecycle_restoring().await?;
        c.lifecycle_restore().await?;
        c.health().await?;
        Ok(())
    }

    async fn forget(&mut self) -> Checked {
        let about = |k: &String| k.split(|c: char| !c.is_ascii_alphanumeric()).any(|s| s == ADULT);
        if !self.h.stored().iter().any(about) {
            return skip("the store has no entry with an account's id in its key");
        }
        self.h.delete_person(ADULT);
        for _ in 0..100 {
            if !self.h.stored().iter().any(about) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        let left: Vec<String> = self.h.stored().into_iter().filter(about).collect();
        wrong(vec![format!("after user.deleted for the account adult, the store still has {}", left.join(", "))])
    }

    async fn memory(&mut self) -> Checked {
        self.measure();
        let limits = self.p.manifest.permission("programs").map(|p| p.program_limits.clone()).unwrap_or_default();
        wrong(over_budget(&self.used).into_iter().chain(big_programs(&limits)).collect())
    }

    async fn recover(&mut self) -> Checked {
        for (name, p) in self.h.processes() {
            let first = p.pid();
            p.crash();
            // Until the host notices the end, the old one is still the running one. A busy
            // computer can take seconds, so the wait is long, and running out of it is the failure.
            let within = Duration::from_secs(30);
            let since = Instant::now();
            while p.state() == State::Running && p.pid() == first {
                if since.elapsed() > within {
                    return wrong(vec![format!("{name} was still running {within:?} after it was ended")]);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            p.acquire().await?.client(&Asked::default())?.health().await?;
            if p.pid() == first {
                return wrong(vec![format!("{name} couldn't be ended")]);
            }
        }
        Ok(())
    }

    async fn stop(&mut self) -> Checked {
        let start = Instant::now();
        self.h.stop().await;
        let killed =
            self.h.record().since(0).iter().any(|e| e.data["text"].as_str().is_some_and(|t| t.contains("after being asked to stop")));
        wrong(if killed {
            vec![format!("it was still running {:?} after being asked to stop, and had to be ended", start.elapsed())]
        } else {
            vec![]
        })
    }
}

/// Starts a program with nothing to do, no window to open and a folder of its own, and has it stop.
#[cfg(target_os = "linux")]
async fn runs(program: &std::path::Path) -> Result<(), String> {
    use std::{os::unix::process::ExitStatusExt, process::Stdio};
    let said = |e: std::io::Error| format!("couldn't be started: {e}");
    let dir = tempfile::tempdir().map_err(said)?;
    let printed = dir.path().join("printed");
    let out = std::fs::File::create(&printed).map_err(said)?;
    let mut c = tokio::process::Command::new(program);
    c.env_clear().envs(std::env::var_os("PATH").map(|p| ("PATH", p))).env("HOME", dir.path()).current_dir(dir.path());
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(out).process_group(0).kill_on_drop(true);
    let mut child = c.spawn().map_err(said)?;
    let status = match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
        Ok(status) => status.map_err(said)?,
        Err(_) => {
            if let Some(pid) = child.id() {
                witty_hostkit::process::terminate(pid);
            }
            return match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
                Ok(_) => Ok(()),
                Err(_) => {
                    let _ = child.kill().await;
                    Err("was still running 5 s after being asked to stop, and had to be ended".into())
                }
            };
        }
    };
    let why = match (status.signal(), status.code()) {
        (Some(s), _) => format!("crashed as it started (signal {s})"),
        // A shell's words for a program that can't be run, and a panic of a Rust one.
        (_, Some(code @ (101 | 126 | 127))) => format!("failed as it started (exit code {code})"),
        _ => return Ok(()),
    };
    let text = std::fs::read(&printed).unwrap_or_default();
    Err(format!("{why}: {}", start_of(&text).trim()))
}

#[cfg(not(target_os = "linux"))]
async fn runs(_: &std::path::Path) -> Result<(), String> {
    Ok(())
}

/// The first of an answer, to show.
fn start_of(body: &[u8]) -> String {
    String::from_utf8_lossy(body).chars().take(200).collect()
}

/// An example of a body of bytes: a `data:` address with base64 for a file, or the text itself.
fn example_bytes(e: &str) -> Option<Vec<u8>> {
    match e.strip_prefix("data:").and_then(|d| d.split_once(";base64,")) {
        Some((_, b)) => BASE64_STANDARD.decode(b).ok(),
        None => Some(e.as_bytes().to_vec()),
    }
}

/// Whether an answer is an error the operation's document lists, with a problem as its body.
async fn refusal(op: &Op, a: axum::http::Response<Body>) -> Result<(), String> {
    let status = a.status().as_u16();
    let body = to_bytes(a.into_body(), 1 << 20).await.map_err(|e| e.to_string())?;
    listed_problem(op, status, &body, &['4'])
}

/// Whether an answer is a problem with a status the operation's document lists, of these classes.
fn listed_problem(op: &Op, status: u16, body: &[u8], classes: &[char]) -> Result<(), String> {
    let listed: Vec<&str> = op.codes.iter().map(String::as_str).filter(|c| c.starts_with(classes)).collect();
    if !listed.contains(&status.to_string().as_str()) {
        return Err(format!("it answered {status}, not an error its document lists ({}): {}", listed.join(", "), start_of(body)));
    }
    match serde_json::from_slice::<Problem>(body) {
        Ok(p) if p.status == status && !p.code.is_empty() => Ok(()),
        _ => Err(format!("its {status} has no problem as its body: {}", start_of(body))),
    }
}

/// The feature of another module that the module asked the host for and couldn't have, if it did:
/// one the manifest `uses`, that nothing provides here. The host wrote the call down itself. A call
/// it refused, for a permission that is missing, is the module's own fault and doesn't count.
fn absent(m: &witty_manifest::Manifest, record: &[witty_host::Entry]) -> Option<String> {
    let calls = record.iter().filter(|e| e.kind == witty_host::Kind::HostCall && e.data["refused"].is_null());
    let mut asked = calls.filter_map(|e| e.data["path"].as_str()?.strip_prefix("/v1/features/")?.split('/').next());
    let elsewhere = |f: &&str| m.uses.iter().any(|u| u.name == *f) && !m.provides.iter().any(|p| p.name == *f);
    asked.find(elsewhere).map(str::to_owned)
}

/// Why a route isn't tried by `routes.answer`, if it isn't.
fn untried(op: &Op) -> Option<String> {
    // A socket is opened with an upgrade, and answers 101 to one, not a plain request.
    if op.ext.get("x-witty-socket").is_some_and(|v| *v == true) {
        return Some(format!("{} is a socket route, so it isn't tried here", op.id));
    }
    // A route for the host only isn't mounted for anybody else: the host reads it itself.
    if auth(op) == Auth::Host {
        return Some(format!("{} is for the host only, so it isn't tried here", op.id));
    }
    None
}

/// What is wrong with the memory the processes held and declare. A process that runs only on an
/// administrator's opt-in is held to its own budget, but isn't counted in the module's total.
fn over_budget(used: &BTreeMap<String, Used>) -> Vec<String> {
    let mut bad = vec![];
    for (name, u) in used {
        if u.peak_memory > u.budget / 10 * 9 {
            bad.push(format!("{name} held {:.1} MB of the {} MB it declares", u.peak_memory as f64 / 1048576.0, u.budget >> 20));
        }
    }
    let all: u64 = used.values().filter(|u| !u.opt_in && !u.reasoned).map(|u| u.budget).sum();
    if all > low_end::MEMORY {
        bad.push(format!("the module declares {} MB in all, and a small computer can spare {}", all >> 20, low_end::MEMORY >> 20));
    }
    bad
}

/// The programs that may use a lot of memory, and don't say why.
fn big_programs(limits: &BTreeMap<String, witty_manifest::Limits>) -> Vec<String> {
    let big = |l: &witty_manifest::Limits| witty_manifest::size(&l.memory).filter(|m| *m > low_end::PROGRAM && l.reason.is_empty());
    let say = |(n, m): (&String, u64)| {
        format!("the program {n} may hold {} MB, over {} MB, and its programLimits give no reason", m >> 20, low_end::PROGRAM >> 20)
    };
    limits.iter().filter_map(|(n, l)| Some((n, big(l)?))).map(say).collect()
}

fn copy_all(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let there = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            std::fs::create_dir(&there)?;
            copy_all(&e.path(), &there)?;
        } else {
            std::fs::copy(e.path(), there)?;
        }
    }
    Ok(())
}

/// The JSON Schema of a named answer of a routes document: its schemas under `$defs`, each
/// `#/components/schemas/` reference pointed there, since a JSON Schema has no `components`.
fn answer_schema(doc: &Value, name: &str) -> Value {
    fn moved(v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, v) in o.iter_mut() {
                    match v {
                        Value::String(r) if k == "$ref" => {
                            if let Some(n) = r.strip_prefix("#/components/schemas/") {
                                *r = format!("#/$defs/{n}");
                            }
                        }
                        v => moved(v),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(moved),
            _ => {}
        }
    }
    let mut defs = doc["components"]["schemas"].clone();
    moved(&mut defs);
    json!({"$ref": format!("#/$defs/{name}"), "$defs": defs})
}

#[cfg(test)]
mod answer_tests {
    use super::*;

    #[test]
    fn a_named_answer_is_checked_with_the_schemas_it_refers_to() {
        let doc = json!({"components": {"schemas": {
            "Status": {"type": "object", "required": ["title"], "properties": {"title": {"$ref": "#/components/schemas/Title"}}},
            "Title": {"type": "object", "properties": {"index": {"type": "integer", "minimum": 1}}}
        }}});
        let v = witty_schemas::compile(&answer_schema(&doc, "Status")).unwrap();
        assert!(witty_schemas::mismatches(&v, &json!({"title": {"index": 2}})).is_empty());
        assert!(!witty_schemas::mismatches(&v, &json!({"title": {"index": 0}})).is_empty(), "the referred schema is checked too");
        assert!(!witty_schemas::mismatches(&v, &json!({})).is_empty());
    }
}

#[cfg(test)]
mod budget_tests {
    #[tokio::test]
    async fn a_route_with_nothing_to_give_yet_says_so_as_its_document_lists() {
        use super::*;
        let doc = r##"{"openapi":"3.1.0","info":{"title":"T","version":"1.0.0"},"paths":{"/a":{"get":{"operationId":"a","responses":{
            "204":{},"404":{"content":{"application/problem+json":{"schema":{"$ref":"#/components/schemas/P"}}}}}}}},
            "components":{"schemas":{"P":{"type":"object","properties":{"code":{"type":"string"}}}}}}"##;
        let op = &witty_doc::Doc::load(doc).unwrap().ops[0];
        let answer = |status: u16, body: &str| axum::http::Response::builder().status(status).body(Body::from(body.to_owned())).unwrap();
        let problem = |status| serde_json::to_string(&Problem::new(status, "X1", "None", "no picture yet")).unwrap();
        refusal(op, answer(404, &problem(404))).await.unwrap();
        assert!(refusal(op, answer(404, "no")).await.unwrap_err().contains("no problem"));
        assert!(refusal(op, answer(404, &problem(409))).await.unwrap_err().contains("no problem"));
        assert!(refusal(op, answer(409, &problem(409))).await.unwrap_err().contains("(404)"));
        assert!(refusal(op, answer(204, "")).await.unwrap_err().contains("204"), "it can't have it before it was set up");
        assert_eq!(example_bytes("data:image/png;base64,iVBORw==").unwrap(), [0x89, b'P', b'N', b'G']);
        assert_eq!(example_bytes("plain").unwrap(), b"plain");
        assert!(example_bytes("data:image/png;base64,***").is_none());
    }

    #[test]
    fn the_sample_of_each_event_is_as_the_host_api_describes_it() {
        let mut doc: Value = serde_json::from_str(witty_schemas::HOST_API).unwrap();
        // One that stands in the Module API's document isn't an event's.
        for s in doc["components"]["schemas"].as_object_mut().unwrap().values_mut() {
            if s["$ref"].as_str().is_some_and(|r| r.starts_with("https:")) {
                *s = json!({});
            }
        }
        for kind in witty_api::host::events::ALL {
            let hook = &doc["webhooks"][kind]["post"]["requestBody"]["content"]["application/json"]["schema"]["allOf"][1];
            let name = hook["properties"]["data"]["$ref"].as_str().unwrap().rsplit('/').next().unwrap();
            let schema = witty_schemas::compile(&answer_schema(&doc, name)).unwrap_or_else(|e| panic!("{kind}, {name}: {e}"));
            let data = Run::data(kind);
            assert!(witty_schemas::mismatches(&schema, &data).is_empty(), "{kind}: {data}");
            if let Some(who) = data["user"].as_str().or_else(|| data["person"].as_str()).filter(|_| *kind != "user.deleted") {
                assert!(test_people().iter().any(|p| p.id == who), "{kind} is about {who}, who isn't there");
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_program_starts_and_stops_or_says_why_not() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let program = |name: &str, body: &str| {
            let p = d.path().join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        runs(&program("usage", "echo usage >&2; exit 2")).await.unwrap();
        runs(&program("stays", "exec sleep 60")).await.unwrap();
        runs(&program("window", "test -z \"$DISPLAY$WAYLAND_DISPLAY\" || exit 127")).await.unwrap();
        let lacks = runs(&program("lacks", "echo no library >&2; exit 127")).await.unwrap_err();
        assert!(lacks.contains("127") && lacks.contains("no library"), "{lacks}");
        assert!(runs(&program("crash", "kill -SEGV $$")).await.unwrap_err().contains("signal 11"));
        assert!(runs(&program("deaf", "trap '' TERM; while :; do sleep 1; done")).await.unwrap_err().contains("had to be ended"));
        assert!(runs(&d.path().join("missing")).await.is_err());
    }

    #[test]
    fn a_program_that_may_hold_a_lot_says_why() {
        let limits = |memory: &str, reason: &str| {
            let l = witty_manifest::Limits { memory: memory.into(), reason: reason.into(), ..Default::default() };
            super::big_programs(&[("runner".to_owned(), l)].into())
        };
        assert!(limits("512MB", "").is_empty() && limits("4GB", "Runs large games.").is_empty());
        assert!(limits("4GB", "")[0].contains("the program runner may hold 4096 MB"));
    }

    use super::*;

    fn process(budget: u64, opt_in: bool) -> Used {
        Used { budget: budget << 20, opt_in, ..Default::default() }
    }

    #[test]
    fn a_process_that_runs_on_an_opt_in_is_not_counted_in_the_total() {
        let mut used = BTreeMap::from([("main".to_owned(), process(64, false)), ("bdj".to_owned(), process(400, true))]);
        assert!(over_budget(&used).is_empty());
        used.get_mut("bdj").unwrap().opt_in = false;
        assert!(over_budget(&used)[0].contains("464 MB in all"));
    }

    #[test]
    fn a_process_that_says_why_is_not_counted_in_the_total() {
        let mut used = BTreeMap::from([("main".to_owned(), process(64, false)), ("convert".to_owned(), process(512, false))]);
        assert!(over_budget(&used)[0].contains("576 MB in all"));
        used.get_mut("convert").unwrap().reasoned = true;
        assert!(over_budget(&used).is_empty(), "a reason takes it out of the total");
        used.get_mut("convert").unwrap().peak_memory = 500 << 20;
        assert!(over_budget(&used)[0].starts_with("convert held"), "its own limit still holds it");
    }

    #[test]
    fn an_opt_in_process_is_held_to_its_own_budget() {
        let mut used = BTreeMap::from([("bdj".to_owned(), process(400, true))]);
        used.get_mut("bdj").unwrap().peak_memory = 380 << 20;
        let bad = over_budget(&used);
        assert!(bad.len() == 1 && bad[0].starts_with("bdj held"), "{bad:?}");
    }

    #[test]
    fn socket_and_file_routes_are_not_tried_as_plain_requests() {
        let doc = |op: &str| {
            format!(
                r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1.0.0"}},"paths":{{"/a":{{"get":{{"operationId":"a","x-witty-auth":"user",{op}}}}}}}}}"#
            )
        };
        let tried = |op: &str| untried(&witty_doc::Doc::load(&doc(op)).unwrap().ops[0]);
        assert_eq!(tried(r#""responses":{"204":{}}"#), None);
        assert_eq!(
            tried(r#""x-witty-socket":true,"x-witty-process":"bdj","responses":{"101":{}}"#).as_deref(),
            Some("a is a socket route, so it isn't tried here")
        );
        assert_eq!(
            untried(
                &witty_doc::Doc::load(&doc(r#""responses":{"204":{}}"#).replace(r#""x-witty-auth":"user""#, r#""x-witty-auth":"host""#))
                    .unwrap()
                    .ops[0]
            )
            .as_deref(),
            Some("a is for the host only, so it isn't tried here")
        );
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    /// The module `cargo test` built from examples/test_module.rs.
    fn module_program() -> PathBuf {
        let name = format!("examples/test_module{}", std::env::consts::EXE_SUFFIX);
        let test = std::env::current_exe().unwrap();
        let exe = test.ancestors().skip(1).map(|d| d.join(&name)).find(|p| p.is_file());
        exe.expect("cargo test -p witty-engine builds it, or cargo build -p witty-engine --example test_module")
    }

    /// What was found, in words.
    fn said(c: &Checked) -> String {
        match c {
            Ok(()) => "right".into(),
            Err(Found::Wrong(w)) => format!("wrong: {w:?}"),
            Err(Found::Skip(w)) => format!("skipped: {w}"),
            Err(Found::Noted(w)) => format!("noted: {w:?}"),
        }
    }

    /// What `routes.answer` says of a module with these routes, each with more of its document.
    async fn tried(routes: &[(&str, Value)]) -> Checked {
        module(routes, &[]).await.0
    }

    /// What `routes.answer` and `events.once` say of a module with these routes, that subscribes to these events.
    async fn module(routes: &[(&str, Value)], events: &[&str]) -> (Checked, Checked) {
        let d = tempfile::tempdir().unwrap();
        let problem =
            json!({"description": "No.", "content": {"application/problem+json": {"schema": {"$ref": "#/components/schemas/P"}}}});
        let mut paths = serde_json::Map::new();
        for (how, more) in routes {
            let mut op = json!({"operationId": how, "x-witty-auth": "user", "responses": {
                "200": {"description": "Done.", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/A"}}}},
                "400": problem, "500": problem}});
            op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            paths.insert(format!("/{how}"), json!({"get": op}));
        }
        let doc = json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1.0.0"}, "paths": paths,
            "components": {"schemas": {"A": {"type": "object"}, "P": {"type": "object", "properties": {"code": {"type": "string"}}}}}});
        let manifest = json!({"id": "test", "name": "Test", "version": "1.0.0-alpha", "publisher": "someone", "license": "MIT",
            "status": "stable", "api": "7", "server": ">=0.10.0-alpha", "routes": "api.json",
            "processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}}},
            "permissions": [{"capability": "features.use", "features": ["weather.forecast", "weather.radar"], "why": "Shows the weather."}],
            "events": {"subscribe": events},
            "uses": [{"name": "weather.forecast", "range": "^1.0.0", "optional": true}]});
        std::fs::write(d.path().join("api.json"), doc.to_string()).unwrap();
        std::fs::write(d.path().join("witty.json"), manifest.to_string()).unwrap();
        let c = witty_manifest::check(d.path(), None);
        assert!(c.routes.is_some(), "routes that are fine");
        let p = Project { dir: d.path().into(), manifest: c.manifest.expect("a manifest that is fine"), routes: c.routes };
        let programs = BTreeMap::from([("main".to_owned(), module_program())]);
        let h = p.run(&programs, |o| o.people = test_people().into()).unwrap();
        let mut r = Run { p: &p, h, doc, programs: &programs, used: BTreeMap::new() };
        let found = (r.routes_answer().await, r.events().await);
        r.h.stop().await;
        found
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_route_that_needs_a_module_that_is_not_here_is_no_failure() {
        let after = json!({"x-witty-test-setup": "needs"});
        let found = tried(&[("needs", json!({})), ("without", json!({}))]).await;
        let Err(Found::Noted(why)) = found else { panic!("it is {}", said(&found)) };
        assert!(why.len() == 1 && why[0].contains("needs answered 400") && why[0].contains("weather.forecast"), "{why:?}");
        let Err(Found::Skip(why)) = tried(&[("needs", json!({}))]).await else { panic!("no route could be tried") };
        assert!(why.contains("weather.forecast"), "{why}");
        // Nor is one that is tried only after such a route.
        let Err(Found::Skip(why)) = tried(&[("needs", json!({})), ("blames", after)]).await else { panic!("no route could be tried") };
        assert!(why.contains("blames is tried only after needs"), "{why}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_route_that_fails_still_fails() {
        for (how, says) in [("blames", "400"), ("undeclared", "400"), ("unlisted", "409"), ("breaks", "500")] {
            let Err(Found::Wrong(why)) = tried(&[("needs", json!({})), (how, json!({}))]).await else { panic!("{how} is wrong") };
            assert!(why.len() == 1 && why[0].starts_with(&format!("{how}: it answered {says}")), "{why:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_people_and_events_are_such_as_a_server_has() {
        let route = |auth: &str| [("accounts", json!({"x-witty-auth": auth}))];
        let (routes, events) = module(&route("admin"), &["user.deleted", "playback.stopped"]).await;
        assert!(routes.is_ok() && events.is_ok());
        // One that asks for more than its document says is still wrong, and so is one that fails at an event.
        let (routes, events) = module(&route("user"), &["user.deleted", "activity.changed"]).await;
        let (Err(Found::Wrong(routes)), Err(Found::Wrong(events))) = (routes, events) else { panic!("both are wrong") };
        assert!(routes[0].starts_with("accounts: it answered 403"), "{routes:?}");
        assert!(events.len() == 2 && events[0].starts_with("activity.changed"), "{events:?}");
    }
}
