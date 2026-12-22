// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The app's own page, and what it asks for. It listens on this computer only, and answers only a
//! window or a browser that was given a one-time address: nothing else on the computer, and no site
//! open in a browser on it, can ask it anything.

use crate::{
    act,
    core::{App, Core},
    draw::{Look, Seen},
    lock::{self, Ask, Door as Told},
    own,
    visit::{Visit, What},
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::{runtime::Handle, sync::watch};
use tokio_stream::wrappers::BroadcastStream;
use witty_api::Problem;
use witty_screens::{Action, Answer, PropsExt, scene::Towards};
use witty_viewhost::ViewHost;

/// How long a one-time address is good for.
const KEY_LASTS: Duration = Duration::from_secs(600);
/// The largest file a page of the module can be given.
const MAX_UPLOAD: usize = 512 * 1024 * 1024;

const PAGE: &str = include_str!("../web/index.html");
const SCRIPT: &str = include_str!("../web/app.js");
const BRIDGE: &str = include_str!("../web/bridge.js");
const STYLE: &str = include_str!("../web/style.css");

/// The page's own policy: everything of this server's, pictures also of the web, and no script but its
/// own. A view's files have the view host's.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; connect-src 'self'; \
    img-src 'self' https: data: blob:; media-src 'self' blob: http: https:; frame-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

struct Shared {
    core: Arc<Core>,
    /// `127.0.0.1:1234`
    host: String,
    /// The one-time keys that are out, and when each was made.
    keys: Mutex<Vec<(String, Instant)>>,
    /// In the cookie a browser gets for one.
    cookie: String,
    /// What another start of the app says to hand over what it was asked to open.
    secret: String,
    /// Asked when another start of the app hands over: the window comes to the front.
    show: Box<dyn Fn() + Send + Sync>,
    views: ViewHost,
    /// How many pages listen.
    pages: watch::Sender<usize>,
}

type Doored = State<Arc<Shared>>;

/// The open door of the app: its own page, at an address of this computer.
#[derive(Clone)]
pub struct Door(Arc<Shared>);

impl std::fmt::Debug for Door {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Door").field("host", &self.0.host).finish_non_exhaustive()
    }
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

impl Door {
    /// Opens it on a free port of this computer. `show` is called when the app is started again while
    /// this one runs.
    pub async fn open(app: &App, show: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        // Never another address than the computer's own, whatever is asked for.
        let l = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let door = Self::at(app, l.local_addr()?.to_string(), show);
        let routes = door.router();
        tokio::spawn(async move { drop(axum::serve(l, routes).await) });
        Ok(door)
    }

    fn at(app: &App, host: String, show: impl Fn() + Send + Sync + 'static) -> Self {
        let core = app.0.clone();
        let _ = core.base.set(format!("http://{host}"));
        let o = witty_viewhost::Options { host: host.clone(), key: witty_hostkit::secret() };
        let views = ViewHost::kept(Arc::new(core.host.clone()), o, core.setup.data.join("views.json"));
        let (cookie, secret) = (witty_hostkit::secret(), witty_hostkit::secret());
        Self(Arc::new(Shared {
            core,
            host,
            keys: Mutex::default(),
            cookie,
            secret,
            show: Box::new(show),
            views,
            pages: watch::channel(0).0,
        }))
    }

    /// An address that opens the app once, for its window or for a browser. It is good for ten minutes
    /// and for one use, and isn't for anyone else.
    pub fn address(&self) -> String {
        let key = witty_hostkit::secret();
        let mut keys = self.0.keys.lock().unwrap_or_else(PoisonError::into_inner);
        keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
        keys.push((key.clone(), Instant::now()));
        format!("http://{}/?key={key}", self.0.host)
    }

    /// Whether an address is one of the app's own, which its window may go to.
    pub fn is_own(&self, url: &str) -> bool {
        url.strip_prefix("http://")
            .and_then(|u| u.strip_prefix(self.0.host.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
    }

    /// Where another start of the app hands over what it was asked to open.
    pub fn told(&self) -> Told {
        Told { at: self.0.host.clone(), secret: self.0.secret.clone() }
    }

    /// How many pages of the app are open.
    pub fn pages(&self) -> watch::Receiver<usize> {
        self.0.pages.subscribe()
    }

    fn router(&self) -> Router {
        let d = &self.0;
        let own = Router::new()
            .route("/", get(page))
            .route("/app/state", get(state))
            .route("/app/news", get(news))
            .route("/app/open", post(open))
            .route("/app/draw", post(draw))
            .route("/app/again", post(again))
            .route("/app/move", post(step))
            .route("/app/pick", post(pick))
            .route("/app/act", post(act))
            .route("/app/set", post(set))
            .route("/app/param", post(param))
            .route("/app/more", post(more))
            .route("/app/jump", post(jump))
            .route("/app/external", post(external))
            .route("/app/upload", post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD)))
            .route("/api/app/picture/{item}/{kind}", get(picture))
            .route("/api/v2/modules/{module}/{*path}", get(modules))
            .with_state(d.clone())
            // The page relays what its views ask: the view host's bridge, behind the page's cookie.
            .merge(d.views.bridge())
            .layer(middleware::from_fn_with_state(d.clone(), admit));
        let open = Router::new()
            .route("/app/ask", post(asked))
            .route("/app/app.js", get(|| async { file("text/javascript; charset=utf-8", SCRIPT.as_bytes()) }))
            .route("/app/bridge.js", get(|| async { file("text/javascript; charset=utf-8", BRIDGE.as_bytes()) }))
            .route("/app/style.css", get(|| async { file("text/css; charset=utf-8", STYLE.as_bytes()) }))
            .route("/app/fonts/{name}", get(font))
            .with_state(d.clone());
        // A view has no cookie, so the addresses it opens hold a ticket that is good for that one only.
        d.views.here(own.merge(open).merge(d.views.open()))
    }
}

fn file(kind: &'static str, bytes: &'static [u8]) -> Response {
    ([(header::CONTENT_TYPE, kind), (header::X_CONTENT_TYPE_OPTIONS, "nosniff"), (header::CACHE_CONTROL, "no-cache")], bytes)
        .into_response()
}

async fn font(Path(name): Path<String>) -> Response {
    let guide = witty_screens_assets::GUIDE_WOFF2;
    let bytes = match name.as_str() {
        "inter.woff2" => witty_screens_assets::INTER_WOFF2,
        "narrow.woff2" => guide[0].2,
        "narrow-bold.woff2" => guide[1].2,
        "mono.woff2" => guide[2].2,
        "serif.woff2" => guide[3].2,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    ([(header::CONTENT_TYPE, "font/woff2"), (header::CACHE_CONTROL, "max-age=86400")], bytes).into_response()
}

/// Lets in the app's own page only: a one-time address becomes a cookie, everything else needs the
/// cookie, and what changes something also the page's origin.
async fn admit(State(d): Doored, r: Request, next: Next) -> Response {
    let name = format!("witty-app-{}", d.host.rsplit(':').next().unwrap_or_default());
    if r.uri().path() == "/"
        && let Some(key) = r.uri().query().and_then(|q| q.strip_prefix("key="))
    {
        let mut keys = d.keys.lock().unwrap_or_else(PoisonError::into_inner);
        keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
        if let Some(i) = keys.iter().position(|(k, _)| same(k, key)) {
            keys.remove(i);
            let cookie = format!("{name}={}; Path=/; HttpOnly; SameSite=Strict", d.cookie);
            return (StatusCode::SEE_OTHER, [(header::LOCATION, "/".to_owned()), (header::SET_COOKIE, cookie)]).into_response();
        }
    }
    let cookies = r.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split("; "));
    let known = cookies.filter_map(|c| c.split_once('=')).any(|(n, v)| n == name && same(v, &d.cookie));
    let origin = r.headers().get(header::ORIGIN).map(|o| *o == *format!("http://{}", d.host));
    // Another site's page says so with its origin, even when it only reads.
    let ours = origin.unwrap_or(matches!(*r.method(), Method::GET | Method::HEAD));
    if !known || !ours {
        let said = format!("This is {}, which answers only its own window. Start it again to open it here.", d.core.name);
        return (StatusCode::UNAUTHORIZED, said).into_response();
    }
    next.run(r).await
}

/// Another start of the app hands over what it was asked to open. It has no cookie: it read the secret
/// from a file only the person can read.
async fn asked(State(d): Doored, h: HeaderMap, Json(a): Json<Ask>) -> StatusCode {
    if h.contains_key(header::ORIGIN) || !h.get(lock::HEADER).and_then(|v| v.to_str().ok()).is_some_and(|s| same(s, &d.secret)) {
        return StatusCode::UNAUTHORIZED;
    }
    (d.show)();
    App(d.core.clone()).open(&a.open);
    StatusCode::NO_CONTENT
}

async fn page() -> Response {
    let mut r = file("text/html; charset=utf-8", PAGE.as_bytes());
    let h = r.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    r
}

async fn state(State(d): Doored) -> Json<Value> {
    let m = &d.core.setup.manifest;
    let views: serde_json::Map<String, Value> = m
        .views
        .iter()
        .map(|(n, v)| (n.clone(), json!({"title": v.title, "display": v.display, "gives": v.gives, "features": v.features})))
        .collect();
    Json(json!({
        "name": d.core.name,
        "module": m.id,
        "person": d.core.me,
        "views": views,
        "viewsAt": d.views.views(),
        "look": d.core.config().look,
        "platform": if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" },
        "scanning": d.core.scanning(),
        "notes": d.core.take_notes(),
    }))
}

/// Counts a page while it listens.
struct Listening(Arc<Shared>);

impl Drop for Listening {
    fn drop(&mut self) {
        self.0.pages.send_modify(|n| *n = n.saturating_sub(1));
    }
}

/// What happens, as it does. It is the only thing an open page has going while nothing happens.
async fn news(State(d): Doored) -> Response {
    let (waited, now) = d.core.news();
    let news = futures_util::stream::iter(waited.into_iter().map(Ok)).chain(BroadcastStream::new(now));
    d.pages.send_modify(|n| *n += 1);
    let here = Listening(d);
    let s = news.filter_map(move |e| {
        let _ = &here;
        let e = e.ok().and_then(|v| Event::default().json_data(v).ok()).map(Ok::<_, std::convert::Infallible>);
        std::future::ready(e)
    });
    Sse::new(s).keep_alive(KeepAlive::new().interval(Duration::from_secs(120))).into_response()
}

/// Does what waits for the host away from the runtime's own threads.
async fn aside<T: Send + 'static>(f: impl FnOnce(&Handle) -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let rt = Handle::current();
    tokio::task::spawn_blocking(move || f(&rt)).await.map_err(|e| Problem::new(500, "WM3004", "The app made a mistake", e.to_string()))?
}

/// What every call about an open place says.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct At {
    visit: u64,
    look: Look,
    seen: Seen,
    /// It lies over another place, with no frame of its own.
    layer: bool,
}

fn closed() -> Problem {
    Problem::new(410, "WM4001", "It was closed", "this place in the app isn't open any more".to_owned())
}

/// Does something with an open place, away from the runtime's own threads.
async fn with<T: Send + 'static>(
    d: &Arc<Shared>,
    id: u64,
    f: impl FnOnce(&mut Visit, &Arc<Core>, &Handle) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let held = d.core.visits.get(id).ok_or_else(closed)?;
    let core = d.core.clone();
    aside(move |rt| f(&mut held.lock().unwrap_or_else(PoisonError::into_inner), &core, rt)).await
}

/// An open place as the window paints it.
fn shown(core: &Core, v: &Visit, at: &At) -> Value {
    let mut seen = at.seen.clone();
    seen.frame.current.clone_from(&v.current);
    seen.frame.route.clone_from(&v.route);
    let mut text = core.text.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = v.drawing(&at.look, &seen, at.layer).draw(core, &mut text);
    drop(text);
    out["visit"] = at.visit.into();
    out["route"] = v.route.clone().into();
    out["title"] = v.title.clone().into();
    match &v.what {
        What::Page { doc, .. } => {
            out["refresh"] = doc.meta.refresh_sec.into();
            out["language"] = doc.meta.language.clone().into();
        }
        What::View(s) => out["view"] = json!({"name": s.name, "params": s.params, "reads": s.reads, "whole": s.whole}),
    }
    out
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Open {
    route: String,
    #[serde(flatten)]
    at: At,
}

async fn open(State(d): Doored, Json(o): Json<Open>) -> Result<Json<Value>, Problem> {
    let Open { route, mut at } = o;
    let core = d.core.clone();
    let opened = aside(move |rt| {
        let v = core.visit(rt, &route, &at.look, BTreeMap::new())?;
        at.visit = core.visits.add(v.clone());
        Ok(shown(&core, &v, &at))
    });
    opened.await.map(Json)
}

async fn draw(State(d): Doored, Json(at): Json<At>) -> Result<Json<Value>, Problem> {
    let drawn = with(&d, at.visit, move |v, core, rt| {
        // A page is laid out for a kind of window, and is another page in one of another kind.
        let kind = |l: &Look| (l.form(), witty_screens::breakpoint(l.width as i64), l.locale.clone(), l.touch);
        if kind(&v.look) != kind(&at.look) {
            v.again(core, rt, &at.look, true)?;
        }
        Ok(shown(core, v, &at))
    });
    drawn.await.map(Json)
}

/// The page again, as something in the app changed. What someone is typing stays.
async fn again(State(d): Doored, Json(at): Json<At>) -> Result<Json<Value>, Problem> {
    let drawn = with(&d, at.visit, move |v, core, rt| {
        v.again(core, rt, &at.look, true)?;
        Ok(shown(core, v, &at))
    });
    drawn.await.map(Json)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Step {
    #[serde(flatten)]
    at: At,
    area: String,
    node: String,
    part: String,
    towards: String,
}

async fn step(State(d): Doored, Json(s): Json<Step>) -> Result<Json<Value>, Problem> {
    let towards = match s.towards.as_str() {
        "left" => Towards::Left,
        "right" => Towards::Right,
        "up" => Towards::Up,
        _ => Towards::Down,
    };
    let moved = with(&d, s.at.visit, move |v, core, _| {
        let mut seen = s.at.seen.clone();
        seen.frame.current.clone_from(&v.current);
        let mut text = core.text.lock().unwrap_or_else(PoisonError::into_inner);
        let to = v.drawing(&s.at.look, &seen, s.at.layer).step(core, (&s.area, &s.node, &s.part), towards, &mut text);
        Ok(serde_json::to_value(to).unwrap_or_default())
    });
    moved.await.map(Json)
}

async fn pick(State(d): Doored, Json(s): Json<Step>) -> Result<Json<Value>, Problem> {
    let picked = with(&d, s.at.visit, move |v, core, _| {
        let mut seen = s.at.seen.clone();
        seen.frame.current.clone_from(&v.current);
        let mut text = core.text.lock().unwrap_or_else(PoisonError::into_inner);
        let p = v.drawing(&s.at.look, &seen, s.at.layer).pick(core, &s.node, &s.part, &mut text);
        Ok(serde_json::to_value(p).unwrap_or_default())
    });
    picked.await.map(Json)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Act {
    #[serde(flatten)]
    at: At,
    /// The place under it, when it lies over one: what a picker answers is for that one.
    under: Option<u64>,
    node: String,
    part: String,
    action: Action,
}

/// What a problem is to the page: a note, never a failed call, as the page goes on.
fn told(p: &Problem) -> Value {
    json!({ "note": act::trouble(p) })
}

/// Does what an answer says of the places that are open, and tells the page the rest.
async fn answered(d: &Arc<Shared>, at: &At, under: Option<u64>, a: Answer) -> Value {
    let (look, answer, closes) = (at.look.clone(), a.clone(), a.close || a.go.is_some());
    let ask = with(d, at.visit, move |v, core, rt| {
        let ask = v.answered(&answer);
        if ask && !answer.close {
            v.again(core, rt, &look, false)?;
        }
        if under.is_none() {
            v.fill(&answer.set);
        }
        Ok(ask)
    });
    let mut problem = None;
    let ask = ask.await.unwrap_or_else(|p| {
        // A page whose thing was just removed isn't there to be asked for again.
        problem = Some(p).filter(|p| p.status != 404 || !closes);
        false
    });
    if let Some(u) = under {
        let (look, set) = (at.look.clone(), a.set.clone());
        let done = with(d, u, move |v, core, rt| {
            if ask {
                let look = Look { width: v.look.width, height: v.look.height, ..look };
                v.again(core, rt, &look, true)?;
            }
            v.fill(&set);
            Ok(())
        });
        problem = done.await.err().filter(|p| p.status != 410).or(problem);
    }
    let mut out = json!({"close": a.close, "go": a.go});
    if !a.message.is_empty() {
        out["note"] = json!({"text": a.message, "tone": a.tone});
    } else if let Some(p) = problem {
        out["note"] = act::trouble(&p);
    }
    out
}

async fn act(State(d): Doored, Json(a): Json<Act>) -> Result<Json<Value>, Problem> {
    let Act { at, under, node, part, mut action } = a;
    let look = at.look.clone();
    if part == "submit" {
        let form = node.clone();
        match with(&d, at.visit, move |v, _, _| Ok(v.send(&form))).await? {
            Ok(a) => action = a,
            Err(wrong) => return Ok(Json(json!({ "wrong": wrong }))),
        }
    }
    let kind = action.kind.clone();
    let done = match kind.as_str() {
        "navigate" => match action.to.strip_prefix("/run/") {
            Some(entry) => {
                let a = Action::command("wittyapp:run", "").with("entry", entry);
                run(&d, &at, under, &a, &node).await
            }
            None => json!({ "go": action }),
        },
        "play" if !action.url.is_empty() => {
            json!({"stream": {"url": action.url, "title": action.params.text("title"), "muted": action.params.flag("muted", false)}})
        }
        "play" => {
            let resume = if action.params.flag("resume", true) { "" } else { "false" };
            let to = own::address(&format!("/play/{}", witty_api::rt::escape(&action.item)), &[("resume", resume)]);
            json!({"go": Action::navigate(to)})
        }
        "native" if action.to == "settings" => json!({"go": Action::navigate("/settings")}),
        "native" => json!({"note": {"title": "This needs a server", "text": "It is about a server's people and devices.", "tone": "info"}}),
        "external" => web(&action.url).map_or_else(|p| told(&p), |()| json!({})),
        "back" => json!({"back": true}),
        "copy" => json!({"copy": action.params.text("text")}),
        "download" => json!({"download": {"url": action.url, "name": action.params.text("filename")}}),
        "overview" => {
            let to = action.to.clone();
            with(&d, at.visit, move |v, _, _| Ok(v.overview(&to))).await?;
            json!({})
        }
        "command" | "upload" => match action.op.as_str() {
            "selectTab" => {
                let tab = BTreeMap::from([("tab".to_owned(), action.params.id("tab"))]);
                with(&d, at.visit, move |v, core, rt| v.param(core, rt, &look, &tab)).await.map_or_else(|p| told(&p), |()| json!({}))
            }
            "section.retry" => {
                let (id, url) = (action.params.id("node"), action.params.id("url"));
                with(&d, at.visit, move |v, core, rt| v.more(core, rt, &id, &url)).await.map_or_else(|p| told(&p), |()| json!({}))
            }
            "control.open" => {
                let (what, target) = (action.params.id("control"), action.params.id("target"));
                match what.as_str() {
                    "jump" => json!({ "letters": target }),
                    "sort" | "filter" => {
                        let all = with(&d, at.visit, move |v, _, _| Ok(v.choices(what == "sort", &target))).await?;
                        json!({ "choices": all })
                    }
                    _ => json!({"note": {"text": "This page has one way to be shown here.", "tone": "info"}}),
                }
            }
            _ => run(&d, &at, under, &action, &node).await,
        },
        _ => json!({}),
    };
    Ok(Json(done))
}

/// Runs a command, and does what it answers.
async fn run(d: &Arc<Shared>, at: &At, under: Option<u64>, a: &Action, node: &str) -> Value {
    let screen = with(d, at.visit, |v, _, _| Ok(v.screen())).await.unwrap_or_default();
    match act::command(&d.core, a, &screen, node).await {
        Ok(answer) => answered(d, at, under, answer).await,
        Err(p) => told(&p),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Set {
    #[serde(flatten)]
    at: At,
    under: Option<u64>,
    node: String,
    value: Value,
}

/// Changes a control. One that is kept at once runs its command, and goes back to what it was when
/// that fails.
async fn set(State(d): Doored, Json(s): Json<Set>) -> Result<Json<Value>, Problem> {
    let (node, value) = (s.node.clone(), s.value.clone());
    let Some((save, was)) = with(&d, s.at.visit, move |v, _, _| Ok(v.set(&node, &value))).await? else { return Ok(Json(json!({}))) };
    let screen = with(&d, s.at.visit, |v, _, _| Ok(v.screen())).await?;
    let node = s.node.clone();
    let back = |was: Value| with(&d, s.at.visit, move |v, _, _| Ok(v.put_back(&node, was)));
    match act::command(&d.core, &save, &screen, &s.node).await {
        Ok(a) => {
            if !a.errors.is_empty() {
                back(was).await?;
            }
            Ok(Json(answered(&d, &s.at, s.under, a).await))
        }
        Err(p) => {
            back(was).await?;
            Ok(Json(told(&p)))
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Params {
    #[serde(flatten)]
    at: At,
    set: BTreeMap<String, String>,
}

async fn param(State(d): Doored, Json(p): Json<Params>) -> Result<Json<Value>, Problem> {
    let drawn = with(&d, p.at.visit, move |v, core, rt| {
        v.param(core, rt, &p.at.look, &p.set)?;
        Ok(shown(core, v, &p.at))
    });
    drawn.await.map(Json)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct More {
    #[serde(flatten)]
    at: At,
    wanted: Vec<Want>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Want {
    node: String,
    url: String,
}

async fn more(State(d): Doored, Json(m): Json<More>) -> Result<Json<Value>, Problem> {
    let drawn = with(&d, m.at.visit, move |v, core, rt| {
        let failed = m.wanted.iter().find_map(|w| v.more(core, rt, &w.node, &w.url).err());
        let mut out = shown(core, v, &m.at);
        if let Some(p) = failed {
            out["note"] = act::trouble(&p);
        }
        Ok(out)
    });
    drawn.await.map(Json)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Jump {
    #[serde(flatten)]
    at: At,
    list: String,
    letter: String,
}

async fn jump(State(d): Doored, Json(j): Json<Jump>) -> Result<Json<Value>, Problem> {
    let to = with(&d, j.at.visit, move |v, core, rt| {
        let mut to = BTreeMap::from([("sort".to_owned(), "title".to_owned()), ("desc".to_owned(), "0".to_owned())]);
        // Letters are in order only when the list is by title.
        v.param(core, rt, &j.at.look, &std::mem::take(&mut to))?;
        v.jump(core, rt, &j.list, &j.letter)
    });
    to.await.map(|n| Json(json!({ "node": n })))
}

/// Opens an address of the web in the person's own browser.
pub(crate) fn web(url: &str) -> Result<(), Problem> {
    let known = ["https://", "http://", "mailto:"].iter().any(|p| url.starts_with(p));
    if !known || url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Problem::mismatch("only an address of the web, or one to write to, can be opened"));
    }
    open::that_detached(url).map_err(|e| Problem::new(500, "WM3004", "The browser couldn't be opened", e.to_string()))
}

#[derive(Deserialize)]
struct Web {
    url: String,
}

async fn external(Json(w): Json<Web>) -> Result<Json<Value>, Problem> {
    web(&w.url).map(|()| Json(json!({"opened": true})))
}

#[derive(Deserialize)]
struct Uploaded {
    name: String,
}

async fn upload(State(d): Doored, Query(u): Query<Uploaded>, h: HeaderMap, b: Bytes) -> Json<Value> {
    let kind = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream");
    Json(json!({"upload": d.core.host.upload(b.to_vec(), &u.name, kind)}))
}

/// Sends on to an item's picture, at an address made for it that lasts longer than this answer is kept.
async fn picture(
    State(d): Doored,
    Path((item, kind)): Path<(String, String)>,
    Query(q): Query<BTreeMap<String, String>>,
) -> Result<Response, Problem> {
    let width = q.get("w").or_else(|| q.get("width")).and_then(|w| w.parse().ok());
    let url = d.core.host.image_url(&format!("http://{}", d.host), &d.core.me, &item, &kind, width)?;
    Ok((StatusCode::FOUND, [(header::LOCATION, url), (header::CACHE_CONTROL, "private, max-age=300".to_owned())]).into_response())
}

/// What the module serves itself: its pictures, streams and files, read as the person.
async fn modules(State(d): Doored, Path((module, _)): Path<(String, String)>, r: Request) -> Result<Response, Problem> {
    if module != d.core.setup.manifest.id {
        return Err(Problem::new(404, "WM4001", "It isn't there", "only this module is in the app".to_owned()));
    }
    let whole = r.uri().path_and_query().map_or("/", |p| p.as_str());
    let path = whole.strip_prefix(&format!("/api/v2/modules/{module}")).unwrap_or("/").to_owned();
    let mut ask = axum::http::Request::get(path);
    // Never the app's own cookie: the module has nothing to do with it.
    for k in [header::RANGE, header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE, header::ACCEPT] {
        if let Some(v) = r.headers().get(&k) {
            ask = ask.header(k, v);
        }
    }
    let ask = ask.body(axum::body::Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?;
    let mut a = d.core.host.request(Some(&d.core.me), ask).await?;
    let h = a.headers_mut();
    h.remove(header::SET_COOKIE);
    // It is at the app's own address, so a page in it must not run as the app's.
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(a.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Setup;
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    /// An app of a module that has one page and no program, with its door at a made-up port.
    fn door() -> (tempfile::TempDir, Door, Arc<Mutex<u32>>) {
        let t = tempfile::tempdir().unwrap();
        let (dir, data) = (t.path().join("module"), t.path().join("data"));
        std::fs::create_dir_all(&dir).unwrap();
        let m = json!({"$schema": "https://witty.example/manifest.json", "id": "sample", "name": "Sample", "version": "1.0.0", "publisher": "Someone", "license": "MIT"});
        let manifest = serde_json::from_value(m).unwrap();
        let setup = Setup::with(dir, manifest, None, BTreeMap::new(), BTreeMap::new(), Some(data)).unwrap();
        let shown = Arc::new(Mutex::new(0));
        let n = shown.clone();
        let app = App::start(setup).unwrap();
        (t, Door::at(&app, "127.0.0.1:1".into(), move || *n.lock().unwrap() += 1), shown)
    }

    async fn ask(d: &Door, method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Response {
        let mut r = axum::http::Request::builder().method(method).uri(uri).header("content-type", "application/json");
        if !headers.iter().any(|(k, _)| *k == "host") {
            r = r.header("host", "127.0.0.1:1");
        }
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        d.router().oneshot(r.body(Body::from(body.to_owned())).unwrap()).await.unwrap()
    }

    /// The cookie a one-time address gives.
    async fn cookie(d: &Door) -> String {
        let url = d.address();
        let r = ask(d, "GET", url.strip_prefix("http://127.0.0.1:1").unwrap(), &[], "").await;
        assert_eq!(r.status(), 303);
        let set = r.headers()[header::SET_COOKIE].to_str().unwrap().to_owned();
        assert!(set.contains("HttpOnly") && set.contains("SameSite=Strict"));
        set.split(';').next().unwrap().to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_one_time_address_is_good_once() {
        let (_t, d, _) = door();
        let url = d.address();
        let at = url.strip_prefix("http://127.0.0.1:1").unwrap();
        assert_eq!(ask(&d, "GET", at, &[], "").await.status(), 303);
        assert_eq!(ask(&d, "GET", at, &[], "").await.status(), 401, "a second use opens nothing");
        assert_eq!(ask(&d, "GET", "/?key=", &[], "").await.status(), 401);
        assert_eq!(ask(&d, "GET", "/?key=guess", &[], "").await.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_app_s_own_page_is_answered() {
        let (_t, d, _) = door();
        let c = cookie(&d).await;
        let (ours, theirs) = (("origin", "http://127.0.0.1:1"), ("origin", "https://evil.example.com"));
        let c = ("cookie", c.as_str());
        for (method, uri, h, want) in [
            ("GET", "/", vec![], 401),
            ("GET", "/", vec![c], 200),
            ("GET", "/app/state", vec![], 401),
            ("GET", "/app/state", vec![("cookie", "witty-app-1=guess")], 401),
            ("GET", "/app/state", vec![c, theirs], 401),
            ("GET", "/app/state", vec![c, ("host", "evil.example.com")], 421),
            ("GET", "/app/news", vec![], 401),
            ("POST", "/app/open", vec![c], 401),
            ("POST", "/app/open", vec![c, theirs], 401),
            ("POST", "/app/open", vec![ours], 401),
            ("POST", "/app/open", vec![c, ours, ("host", "localhost:1")], 421),
            // The bridge of the views has the same guard.
            ("POST", "/api/view/storage", vec![ours], 401),
            ("POST", "/api/view/storage", vec![c], 401),
            ("POST", "/api/view/storage", vec![c, theirs], 401),
            ("GET", "/api/save?operation=x", vec![], 401),
            ("GET", "/api/v2/modules/sample/x", vec![], 401),
            ("GET", "/api/v2/modules/other/x", vec![c], 404),
        ] {
            assert_eq!(ask(&d, method, uri, &h, "{}").await.status(), want, "{method} {uri} {h:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn another_start_hands_over_only_with_the_secret() {
        let (_t, d, shown) = door();
        let secret = d.told().secret;
        let c = cookie(&d).await;
        for h in [
            vec![],
            vec![(lock::HEADER, "guess")],
            vec![("cookie", c.as_str())],
            vec![(lock::HEADER, secret.as_str()), ("origin", "https://evil.example.com")],
        ] {
            assert_eq!(ask(&d, "POST", "/app/ask", &h, r#"{"open":[]}"#).await.status(), 401, "{h:?}");
        }
        assert_eq!(*shown.lock().unwrap(), 0);
        assert_eq!(ask(&d, "POST", "/app/ask", &[(lock::HEADER, &secret)], r#"{"open":[]}"#).await.status(), 204);
        assert_eq!(*shown.lock().unwrap(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_listens_on_this_computer_only() {
        let (_t, d, _) = door();
        let real = Door::open(&App(d.0.core.clone()), || ()).await.unwrap();
        let at: std::net::SocketAddr = real.told().at.parse().unwrap();
        assert!(at.ip().is_loopback() && at.port() != 0);
        assert!(real.is_own(&format!("http://{at}/x")) && !real.is_own(&format!("http://{at}.example.com/")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn no_address_but_the_web_s_is_opened() {
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "calculator:", "https://a b", "/usr/bin/true", ""] {
            assert!(web(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_page_runs_no_script_but_its_own() {
        let (_t, d, _) = door();
        let c = cookie(&d).await;
        let r = ask(&d, "GET", "/", &[("cookie", &c)], "").await;
        let policy = r.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        assert!(policy.contains("script-src 'self';") && policy.contains("default-src 'none'"));
        let page = to_bytes(r.into_body(), 1 << 20).await.unwrap();
        assert!(!String::from_utf8_lossy(&page).contains("<script>"));
    }
}
