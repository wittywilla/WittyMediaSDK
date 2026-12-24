// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module at an address of this computer: its views, for an app that shows one, and the whole app as
//! a page for a browser, which is what `witty app` opens for whoever makes the module.
//!
//! It listens on this computer only, and answers only a browser or a web view that was given a one-time
//! address: nothing else on the computer, and no site open in a browser on it, can ask it anything.

use crate::{
    Event, Note,
    core::{App, Core, locked},
    draw::{Drawn, Look, Seen},
    place::{Done, Place, aside, web},
    visit::What,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event as Sent, KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::watch;
use witty_api::Problem;
use witty_screens::{
    Action, Document, GuideMove, Node, PlayRef, Queued, Stream, catalogue,
    scene::{Colour, Paint, Scene, TextStyle, Towards},
};
use witty_screens_text::Text;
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
    /// Opens an address of the web in the person's browser.
    web: Box<dyn Fn(&str) + Send + Sync>,
    /// Measures the words of a page with the fonts it is shown in.
    text: Mutex<Text>,
    views: ViewHost,
    /// How many pages listen.
    pages: watch::Sender<usize>,
}

type Doored = State<Arc<Shared>>;

/// The module at an address of this computer. It is there until the program ends, and costs nothing
/// while nobody asks it anything. Clones are the same one.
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
    /// Opens it on a free port of this computer. `web` opens an address of the web in the person's own
    /// browser: it is always one that starts with `https:`, `http:` or `mailto:`.
    pub async fn open(app: &App, web: impl Fn(&str) + Send + Sync + 'static) -> std::io::Result<Self> {
        // Never another address than the computer's own, whatever is asked for.
        let l = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let door = Self::at(app, l.local_addr()?.to_string(), web);
        let routes = door.router();
        tokio::spawn(async move { drop(axum::serve(l, routes).await) });
        Ok(door)
    }

    fn at(app: &App, host: String, web: impl Fn(&str) + Send + Sync + 'static) -> Self {
        let core = app.0.clone();
        let o = witty_viewhost::Options { host: host.clone(), key: witty_hostkit::secret() };
        let views = ViewHost::kept(Arc::new(core.host.clone()), o, core.setup.data.join("views.json"));
        Self(Arc::new(Shared {
            core,
            host,
            keys: Mutex::default(),
            cookie: witty_hostkit::secret(),
            web: Box::new(web),
            text: Mutex::default(),
            views,
            pages: watch::channel(0).0,
        }))
    }

    /// An address for a web view that shows one place alone: a view of the module's at its
    /// [`route`](Place::route), with no menu and no bar. Where the view leads comes to the app as
    /// [`Event::Go`], and when it is done as [`Event::Closed`]. The address is good for ten minutes and for
    /// one use.
    pub fn view(&self, route: &str) -> String {
        format!("{}&only={}", self.address(), witty_api::rt::escape(route))
    }

    /// An address that opens the whole app once, in a browser. It is good for ten minutes and for one use,
    /// and isn't for anyone else.
    pub fn address(&self) -> String {
        let key = witty_hostkit::secret();
        let mut keys = locked(&self.0.keys);
        keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
        keys.push((key.clone(), Instant::now()));
        format!("http://{}/?key={key}", self.0.host)
    }

    /// Whether an address is one of the app's own, which a web view of it may go to.
    pub fn is_own(&self, url: &str) -> bool {
        url.strip_prefix("http://")
            .and_then(|u| u.strip_prefix(self.0.host.as_str()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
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
            .route("/app/tick", post(tick))
            .route("/app/key", post(key))
            .route("/app/guide", post(guide))
            .route("/app/play", post(play))
            .route("/app/closed", post(closed_place))
            .route("/app/queue", post(queue))
            .route("/app/played", post(played))
            .route("/app/move", post(step))
            .route("/app/pick", post(pick))
            .route("/app/act", post(act))
            .route("/app/set", post(set))
            .route("/app/param", post(param))
            .route("/app/more", post(more))
            .route("/app/jump", post(jump))
            .route("/app/external", post(external))
            .route("/app/leave", post(leave))
            .route("/app/upload", post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD)))
            .route("/api/app/picture/{item}/{kind}", get(gives))
            .route("/api/v2/modules/{module}/{*path}", get(gives))
            .route("/api/v2/playing/{*path}", get(gives))
            .with_state(d.clone())
            // The page relays what its views ask: the view host's bridge, behind the page's cookie.
            .merge(d.views.bridge())
            .layer(middleware::from_fn_with_state(d.clone(), admit));
        let open = Router::new()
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
        let (key, only) = key.split_once("&only=").unwrap_or((key, ""));
        // It goes back into an address, and only as what it was made of.
        let plain = only.bytes().all(|b| b.is_ascii_alphanumeric() || b"%-_.~".contains(&b));
        let to = if only.is_empty() || !plain { "/".to_owned() } else { format!("/?only={only}") };
        let mut keys = locked(&d.keys);
        keys.retain(|(_, made)| made.elapsed() < KEY_LASTS);
        if let Some(i) = keys.iter().position(|(k, _)| same(k, key)) {
            keys.remove(i);
            let cookie = format!("{name}={}; Path=/; HttpOnly; SameSite=Strict", d.cookie);
            return (StatusCode::SEE_OTHER, [(header::LOCATION, to), (header::SET_COOKIE, cookie)]).into_response();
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
        // These take every control until they say which.
        "players": m.extends.players.iter().map(|p| &p.view).filter(|v| !v.is_empty()).collect::<Vec<_>>(),
        "viewsAt": d.views.views(),
        "look": d.core.config().look,
        "platform": if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" },
        "scanning": d.core.scanning(),
        "queue": d.core.waiting_line().await,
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
    let events = d.core.news();
    d.pages.send_modify(|n| *n += 1);
    let here = Listening(d);
    let s = futures_util::stream::unfold((events, here), |(mut events, here)| async move {
        let e = events.next().await?;
        let sent = Sent::default().json_data(e).unwrap_or_default();
        Some((Ok::<_, std::convert::Infallible>(sent), (events, here)))
    });
    Sse::new(s).keep_alive(KeepAlive::new().interval(Duration::from_secs(120))).into_response()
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

/// The open place a call is about. `under` is the one a layer lies over.
fn placed(d: &Shared, at: &At, under: Option<u64>) -> Result<Place, Problem> {
    let held = d.core.visits.get(at.visit).ok_or_else(closed)?;
    Ok(Place { core: d.core.clone(), held, under: under.and_then(|u| d.core.visits.get(u)), layer: at.layer })
}

/// The squares of a QR code, as a path over a box as wide as it says.
fn code(value: &str) -> Option<(usize, String)> {
    let c = qrcode::QrCode::new(value).ok()?;
    let side = c.width();
    let mut d = String::new();
    for (i, _) in c.to_colors().iter().enumerate().filter(|(_, c)| **c == qrcode::Color::Dark) {
        d += &format!("M{} {}h1v1h-1z", i % side, i / side);
    }
    Some((side, d))
}

/// The nodes of a page, by ID.
fn nodes(doc: &Document) -> HashMap<&str, &Node> {
    fn walk<'d>(n: &'d Node, out: &mut HashMap<&'d str, &'d Node>) {
        out.entry(&n.id).or_insert(n);
        n.children.iter().for_each(|c| walk(c, out));
    }
    let mut out = HashMap::new();
    walk(&doc.root, &mut out);
    out
}

/// A scene as the page paints it: words come already broken into lines, and icons as their shapes. `base`
/// is where the app is, for what a phone scans.
fn painted(scene: &Scene<'_>, of: Option<&Drawn<'_>>, base: &str, text: &mut Text) -> Value {
    let found = of.and_then(|d| d.document).map(nodes).unwrap_or_default();
    let mut out = serde_json::to_value(scene).unwrap_or_default();
    let Some(o) = out.as_object_mut() else { return Value::Null };
    for (p, v) in scene.pieces.iter().zip(o.get_mut("pieces").and_then(Value::as_array_mut).into_iter().flatten()) {
        let paint = &mut v["paint"];
        match &p.paint {
            Paint::Text { text: words, style, lines, .. } => {
                let TextStyle { size, line, weight, family, italic } = *style;
                // One line is never broken for want of a hair's breadth: it was measured to fit.
                let laid = text.layout(words, style, p.rect.w.max(1.0) + 0.5, (*lines).max(1));
                paint["text"] = laid.lines().map(Value::from).collect();
                paint["style"] = json!({"size": size, "line": if line > 0.0 { line } else { size * 1.3 }, "weight": weight, "font": family.font(), "italic": italic});
            }
            Paint::Icon { name, .. } => paint["path"] = catalogue::icon(name).map(|i| i.path.clone()).unwrap_or_default().into(),
            Paint::Code { value, route } => {
                let whole = if *route { format!("{base}{value}") } else { (*value).to_owned() };
                if let Some((side, d)) = code(&whole) {
                    (paint["side"], paint["path"]) = (side.into(), d.into());
                }
            }
            Paint::View { .. } => {
                let own = found.get(p.node).map(|n| n.props.iter().filter(|(k, _)| !matches!(k.as_str(), "view" | "library")));
                paint["params"] = own.into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())).collect::<Map<_, _>>().into();
            }
            _ => {}
        }
    }
    for (s, v) in scene.stops.iter().zip(o.get_mut("stops").and_then(Value::as_array_mut).into_iter().flatten()) {
        if let Some(does) = of.and_then(|d| d.does(s)) {
            v["does"] = does;
        }
    }
    out
}

const COLOURS: [&str; 15] =
    ["bg", "bg2", "bg3", "fg", "fg2", "accent", "accentFg", "border", "controlLine", "danger", "focus", "hover", "scrim", "ok", "warn"];

/// An open place as the page paints it.
fn shown(d: &Shared, p: &Place, at: &At) -> Value {
    let base = format!("http://{}", d.host);
    let mut measure = locked(&d.text);
    // What is painted is broken into lines by the same letters, after everything was measured.
    let mut lines = Text::default();
    let mut out = p.draw(&at.look, &at.seen, &mut *measure, |l| {
        let hex = |c: Colour| Value::from(c.to_string());
        let colours: Map<String, Value> = COLOURS.iter().map(|n| ((*n).to_owned(), hex(l.theme.colour(n)))).collect();
        let corner = |n: &str| l.theme.shape.get(n).copied().unwrap_or_default();
        let corners: Map<String, Value> = ["card", "button", "field"].iter().map(|n| ((*n).to_owned(), corner(n).into())).collect();
        json!({
            "page": l.page.as_ref().map(|s| painted(s, Some(l), &base, &mut lines)),
            "frame": l.frame.as_ref().map(|s| painted(s, None, &base, &mut lines)),
            "dock": l.dock.as_ref().map(|(at, s)| json!({"at": at, "sheet": s.sheet, "scene": painted(&s.scene, Some(l), &base, &mut lines)})),
            "insets": l.window.insets,
            "next": l.next,
            "guide": l.document.is_some_and(Document::has_guide),
            "colours": colours,
            "corners": corners,
            "world": l.document.and_then(|d| d.theme.as_ref()?.world.as_ref()),
        })
    });
    drop(measure);
    let v = locked(&p.held);
    out["visit"] = at.visit.into();
    out["route"] = v.route.clone().into();
    out["title"] = v.title.clone().into();
    if let Some(a) = &v.plays {
        out["plays"] = json!(a);
    }
    match &v.what {
        What::Page { doc, .. } => {
            out["language"] = doc.meta.language.clone().into();
        }
        What::View(s) => out["view"] = json!(s),
    }
    out
}

/// The same, away from the runtime's own threads, as it takes a moment.
async fn painting(d: Arc<Shared>, p: Place, at: At) -> Result<Json<Value>, Problem> {
    aside(move |_| Ok(Json(shown(&d, &p, &at)))).await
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
    let mut p = App(d.core.clone()).visit(&route, &at.look).await?;
    p.layer = at.layer;
    at.visit = d.core.visits.add(p.held.clone());
    painting(d, p, at).await
}

async fn draw(State(d): Doored, Json(at): Json<At>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &at, None)?;
    // A page is laid out for a kind of window, and is another page in one of another kind.
    p.fit(&at.look).await?;
    painting(d, p, at).await
}

/// The page again, as something in the app changed. What someone is typing stays.
async fn again(State(d): Doored, Json(at): Json<At>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &at, None)?;
    p.again(&at.look).await?;
    painting(d, p, at).await
}

/// What is due of the page now, and what its countdowns that ran out ask for.
async fn tick(State(d): Doored, Json(at): Json<At>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &at, None)?;
    let t = p.tick(&at.look).await;
    let mut out = painting(d, p, at).await?;
    out["reread"] = t.reread.into();
    out["asks"] = t.asks.iter().map(|(node, action)| json!({"node": node, "action": action})).collect();
    Ok(out)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Pressed {
    #[serde(flatten)]
    at: At,
    node: String,
    key: String,
}

/// What one of the page's own keys does.
async fn key(State(d): Doored, Json(k): Json<Pressed>) -> Result<Json<Value>, Problem> {
    Ok(Json(json!(placed(&d, &k.at, None)?.key(&k.node, &k.key))))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct InGuide {
    #[serde(flatten)]
    at: At,
    node: String,
    key: String,
    shift: bool,
}

/// What a key does in the guide the focus is in.
async fn guide(State(d): Doored, Json(k): Json<InGuide>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &k.at, None)?;
    let Some(to) = GuideMove::of_key(&k.key, k.shift) else { return Ok(Json(Value::Null)) };
    let went = aside(move |_| Ok(p.guide(&k.at.look, &k.at.seen, &k.node, to, &mut *locked(&d.text))));
    Ok(Json(json!(went.await?)))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Wanted {
    #[serde(flatten)]
    what: PlayRef,
    at: Option<f64>,
    /// The queue it is in, as a play action has it, and where: then it is that one.
    queue: Value,
    start: usize,
}

/// A queue the page has, which came from the app.
fn queued(v: &Value) -> Result<Vec<Queued>, Problem> {
    Queued::list(v).ok_or_else(|| Problem::mismatch("the queue has something in it that can't be played"))
}

async fn play(State(d): Doored, Json(w): Json<Wanted>) -> Result<Json<Value>, Problem> {
    let app = App(d.core.clone());
    let done = if w.queue.is_null() { app.play(&w.what, w.at).await } else { app.play_in(queued(&w.queue)?, w.start, w.at).await };
    Ok(left(&d, done))
}

#[derive(Debug, Deserialize)]
struct ClosedPlace {
    route: String,
}

/// A view that played or read an item is closed: what comes after it.
async fn closed_place(State(d): Doored, Json(c): Json<ClosedPlace>) -> Json<Value> {
    let done = App(d.core.clone()).closed(&c.route).await;
    left(&d, done)
}

/// What becomes of the queue that waits.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum ToQueue {
    /// It goes on.
    Go,
    /// It is let go of.
    Forget,
    /// The page's player was closed before the end of this one.
    Keep { queue: Value, start: usize },
}

async fn queue(State(d): Doored, Json(q): Json<ToQueue>) -> Result<Json<Value>, Problem> {
    let app = App(d.core.clone());
    let done = match q {
        ToQueue::Go => app.go_on().await,
        ToQueue::Forget => {
            app.forget_queue().await;
            Done::default()
        }
        ToQueue::Keep { queue, start } => {
            app.keep_queue(queued(&queue)?, start).await;
            Done::default()
        }
    };
    Ok(left(&d, done))
}

/// How far the page's player is. `closed`: it let go of the stream.
#[derive(Debug, Deserialize)]
struct Played {
    stream: Stream,
    at: f64,
    #[serde(default)]
    ended: bool,
    #[serde(default)]
    closed: bool,
}

async fn played(State(d): Doored, Json(p): Json<Played>) -> Result<StatusCode, Problem> {
    let app = App(d.core.clone());
    let kept = app.played(&p.stream, p.at, p.ended).await;
    if p.closed {
        app.stopped(&p.stream);
    }
    kept.map(|()| StatusCode::NO_CONTENT)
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
    let p = placed(&d, &s.at, None)?;
    let to = aside(move |_| Ok(p.step(&s.at.look, &s.at.seen, (&s.area, &s.node, &s.part), towards, &mut *locked(&d.text))));
    Ok(Json(json!(to.await?)))
}

async fn pick(State(d): Doored, Json(s): Json<Step>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &s.at, None)?;
    let picked = aside(move |_| Ok(p.pick(&s.at.look, &s.at.seen, &s.node, &s.part, &mut *locked(&d.text))));
    Ok(Json(json!(picked.await?)))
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

/// What is left for the page to do. An address of the web isn't: this program opens it.
fn left(d: &Shared, mut a: Done) -> Json<Value> {
    if let Some(url) = a.web.take() {
        (d.web)(&url);
    }
    Json(json!(a))
}

async fn act(State(d): Doored, Json(a): Json<Act>) -> Result<Json<Value>, Problem> {
    let p = placed(&d, &a.at, a.under)?;
    let done = if a.part == "submit" { p.submit(&a.at.look, &a.node).await } else { p.act(&a.at.look, &a.action, &a.node).await };
    Ok(left(&d, done))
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

async fn set(State(d): Doored, Json(s): Json<Set>) -> Result<Json<Value>, Problem> {
    let done = placed(&d, &s.at, s.under)?.set(&s.at.look, &s.node, &s.value).await;
    Ok(left(&d, done))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Params {
    #[serde(flatten)]
    at: At,
    set: BTreeMap<String, String>,
}

async fn param(State(d): Doored, Json(p): Json<Params>) -> Result<Json<Value>, Problem> {
    let place = placed(&d, &p.at, None)?;
    place.param(&p.at.look, p.set).await?;
    painting(d, place, p.at).await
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
    let p = placed(&d, &m.at, None)?;
    let mut failed = None;
    for w in &m.wanted {
        failed = p.more(&w.node, &w.url).await.err().or(failed);
    }
    let mut out = painting(d, p, m.at).await?;
    if let Some(p) = failed {
        out["note"] = json!(Note::of(&p));
    }
    Ok(out)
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
    let to = placed(&d, &j.at, None)?.jump(&j.at.look, &j.list, &j.letter).await?;
    Ok(Json(json!({ "node": to })))
}

#[derive(Deserialize)]
struct Web {
    url: String,
}

async fn external(State(d): Doored, Json(w): Json<Web>) -> Result<Json<Value>, Problem> {
    (d.web)(&web(&w.url)?);
    Ok(Json(json!({"opened": true})))
}

/// Where a view that is shown alone leads, which is the app's to open.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Leave {
    /// The view's own place.
    route: String,
    /// Where it leads. Empty: it is done.
    to: String,
    #[serde(rename = "as")]
    present: String,
}

async fn leave(State(d): Doored, Json(l): Json<Leave>) -> StatusCode {
    d.core.say(if l.to.is_empty() { Event::Closed { route: l.route } } else { Event::Go { route: l.to, present: l.present } });
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct Uploaded {
    name: String,
}

async fn upload(State(d): Doored, Query(u): Query<Uploaded>, h: HeaderMap, b: Bytes) -> Json<Value> {
    let kind = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream");
    Json(json!({"upload": d.core.host.upload(b.to_vec(), &u.name, kind)}))
}

/// An item's picture, or what the module serves itself, read as the person.
async fn gives(State(d): Doored, r: Request) -> Result<Response, Problem> {
    let address = r.uri().path_and_query().map_or("/", |p| p.as_str()).to_owned();
    let mut a = App(d.core.clone()).get(&address, r.headers()).await?;
    if address.starts_with("/api/app/picture/") {
        let h = a.headers_mut();
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
        h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"));
    }
    Ok(a.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Setup;
    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    /// An app of a module that has one page and no program, with its door at a made-up port.
    fn door() -> (tempfile::TempDir, Door) {
        let t = tempfile::tempdir().unwrap();
        let (dir, data) = (t.path().join("module"), t.path().join("data"));
        std::fs::create_dir_all(&dir).unwrap();
        let m = json!({"$schema": "https://witty.example/manifest.json", "id": "sample", "name": "Sample", "version": "1.0.0", "publisher": "Someone", "license": "MIT"});
        let manifest = serde_json::from_value(m).unwrap();
        let setup = Setup::with(dir, manifest, None, BTreeMap::new(), BTreeMap::new(), Some(data)).unwrap();
        let app = App::start(setup).unwrap();
        (t, Door::at(&app, "127.0.0.1:1".into(), |_| ()))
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
        let (_t, d) = door();
        let url = d.address();
        let at = url.strip_prefix("http://127.0.0.1:1").unwrap();
        assert_eq!(ask(&d, "GET", at, &[], "").await.status(), 303);
        assert_eq!(ask(&d, "GET", at, &[], "").await.status(), 401, "a second use opens nothing");
        assert_eq!(ask(&d, "GET", "/?key=", &[], "").await.status(), 401);
        assert_eq!(ask(&d, "GET", "/?key=guess", &[], "").await.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_the_app_s_own_page_is_answered() {
        let (_t, d) = door();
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
            ("POST", "/app/leave", vec![c], 401),
            ("POST", "/app/play", vec![c, theirs], 401),
            ("POST", "/app/played", vec![ours], 401),
            ("GET", "/api/v2/playing/play-1", vec![], 401),
            ("GET", "/api/v2/playing/play-1", vec![c], 404),
            ("GET", "/api/app/picture/1/poster", vec![], 401),
            ("GET", "/api/v2/modules/sample/x", vec![], 401),
            ("GET", "/api/v2/modules/other/x", vec![c], 404),
        ] {
            assert_eq!(ask(&d, method, uri, &h, "{}").await.status(), want, "{method} {uri} {h:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_address_of_a_view_leads_nowhere_else() {
        let (_t, d) = door();
        let at = |u: &str| u.strip_prefix("http://127.0.0.1:1").unwrap().to_owned();
        let r = ask(&d, "GET", &at(&d.view("/view/read?item=a b")), &[], "").await;
        assert_eq!(r.headers()[header::LOCATION], "/?only=%2Fview%2Fread%3Fitem%3Da%20b");
        let r = ask(&d, "GET", &format!("{}&only=//evil.example.com", at(&d.address())), &[], "").await;
        assert_eq!(r.headers()[header::LOCATION], "/");
        assert_eq!(ask(&d, "GET", "/?key=guess&only=%2F", &[], "").await.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_listens_on_this_computer_only() {
        let (_t, d) = door();
        let real = Door::open(&App(d.0.core.clone()), |_| ()).await.unwrap();
        let at: std::net::SocketAddr = real.0.host.parse().unwrap();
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
        let (_t, d) = door();
        let c = cookie(&d).await;
        let r = ask(&d, "GET", "/", &[("cookie", &c)], "").await;
        let policy = r.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        assert!(policy.contains("script-src 'self';") && policy.contains("default-src 'none'"));
        let page = to_bytes(r.into_body(), 1 << 20).await.unwrap();
        assert!(!String::from_utf8_lossy(&page).contains("<script>"));
    }
}
