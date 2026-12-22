// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The screen editor: a page in the browser with a file's sections, their properties, and live
//! previews of a phone, a tablet, a television and a desktop, drawn by the layout engine the
//! apps use. [`serve`] runs it alone for `witty screens edit`; WittyStudio mounts [`routes`]
//! behind its own door.

use crate::{
    draw::{FRAMES, Options, draw, frame, mock},
    file::{declared, read},
    lint_file, svg,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::watch;
use tokio_stream::{StreamExt, wrappers::WatchStream};
use witty_diag::Severity;
use witty_screens::{
    Stage, VERSION,
    catalogue::catalogue,
    scene::{Scene, Theme, Towards, View, Window},
    to_readable,
};

/// The running editor.
#[derive(Debug)]
pub struct Server {
    /// Where to open it. It holds a key, so it isn't for anyone else.
    pub url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Editor {
    dir: PathBuf,
    file: String,
    changes: watch::Receiver<u64>,
    _watcher: Option<notify::RecommendedWatcher>,
    /// The apps' own letters, so lines break where they do in the apps.
    text: std::sync::Mutex<crate::Measure>,
}

type Shared = State<Arc<Editor>>;

/// Starts the editor on a port of this computer, or any free one for 0. Only a browser that
/// opened the address it answers with gets in, so no other site or program can write the file.
pub async fn serve(dir: &Path, file: &str, port: u16) -> std::io::Result<Server> {
    let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let host = l.local_addr()?.to_string();
    let door = Arc::new(Door { host: host.clone(), key: witty_hostkit::secret(), cookie: witty_hostkit::secret() });
    let url = format!("http://{host}/?key={}", door.key);
    let app = routes(dir, file).layer(middleware::from_fn_with_state(door, admit));
    Ok(Server { url, task: tokio::spawn(async move { drop(axum::serve(l, app).await) }) })
}

struct Door {
    host: String,
    key: String,
    cookie: String,
}

async fn admit(State(d): State<Arc<Door>>, r: Request, next: Next) -> Response {
    // Another name means a site pointed its own at this computer.
    if r.headers().get(header::HOST).is_none_or(|h| h.as_bytes() != d.host.as_bytes()) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let name = format!("witty-screens-{}", d.host.rsplit(':').next().unwrap_or_default());
    if r.uri().path() == "/" && r.uri().query() == Some(&format!("key={}", d.key)) {
        let cookie = format!("{name}={}; Path=/; HttpOnly; SameSite=Strict", d.cookie);
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/".to_owned()), (header::SET_COOKIE, cookie)]).into_response();
    }
    let want = format!("{name}={}", d.cookie);
    let has =
        |h: &HeaderMap| h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split("; ")).any(|c| c == want);
    let ours = r.method() == Method::GET || r.headers().get(header::ORIGIN).is_some_and(|o| *o == *format!("http://{}", d.host));
    if !has(r.headers()) || !ours {
        return (StatusCode::UNAUTHORIZED, "Open the editor with the address that witty screens edit printed.").into_response();
    }
    next.run(r).await
}

/// The editor's page and what it asks for, with addresses relative to where it is mounted. It
/// reads and writes one file, so put it behind a door.
pub fn routes(dir: &Path, file: &str) -> Router {
    let (tell, changes) = watch::channel(0);
    let name = Path::new(file).file_name().map(ToOwned::to_owned);
    let heard = move |e: notify::Result<notify::Event>| {
        let about = |p: &PathBuf| p.file_name() == name.as_deref() || p.file_name().is_some_and(|n| n == crate::draw::MOCK);
        if e.is_ok_and(|e| !e.kind.is_access() && e.paths.iter().any(about)) {
            tell.send_modify(|n| *n += 1);
        }
    };
    // Without a watcher the editor works; it just doesn't hear of changes made elsewhere.
    let watcher = notify::recommended_watcher(heard).ok().and_then(|mut w| {
        let at = dir.join(file);
        notify::Watcher::watch(&mut w, at.parent()?, notify::RecursiveMode::NonRecursive).ok()?;
        Some(w)
    });
    let editor = Editor { dir: dir.to_owned(), file: file.to_owned(), changes, _watcher: watcher, text: std::sync::Mutex::default() };
    Router::new()
        .route("/", get(|| async { page("text/html; charset=utf-8", include_str!("../web/index.html")) }))
        .route("/app.js", get(|| async { page("text/javascript; charset=utf-8", include_str!("../web/app.js")) }))
        .route("/style.css", get(|| async { page("text/css; charset=utf-8", include_str!("../web/style.css")) }))
        .route("/fonts/{name}", get(font))
        .route("/api/open", get(open))
        .route("/api/lint", post(problems))
        .route("/api/draw", post(drawn))
        .route("/api/file", put(save))
        .route("/api/changes", get(changed))
        .layer(DefaultBodyLimit::max(4 << 20))
        .with_state(Arc::new(editor))
}

/// One of the apps' fonts, so the browser draws the letters the layout measured.
async fn font(axum::extract::Path(name): axum::extract::Path<String>) -> Response {
    #[cfg(feature = "text")]
    if let Some((_, bytes)) = witty_screens_text::FONTS.iter().find(|(n, _)| *n == name) {
        return ([(header::CONTENT_TYPE, "font/ttf"), (header::CACHE_CONTROL, "max-age=86400")], *bytes).into_response();
    }
    let _ = name;
    StatusCode::NOT_FOUND.into_response()
}

fn page(kind: &'static str, text: &'static str) -> Response {
    let csp = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, csp),
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    (h, text).into_response()
}

type Answer = Result<Json<Value>, (StatusCode, Json<Value>)>;

fn refuse(code: StatusCode, why: impl Into<String>) -> (StatusCode, Json<Value>) {
    (code, Json(json!({"message": why.into()})))
}

/// The file, and everything there is to edit it with.
async fn open(State(e): Shared) -> Answer {
    let text = match std::fs::read_to_string(e.dir.join(&e.file)) {
        Ok(t) => t,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(why) => return Err(refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{} can't be read: {why}.", e.file))),
    };
    let c = catalogue();
    let own = read(&e.file, &text, declared(&e.dir)).0.map(|f| f.modules().catalogue());
    let all = own.as_ref().unwrap_or(c);
    Ok(Json(json!({
        "file": e.file, "text": text, "sdui": VERSION, "frames": FRAMES,
        "looks": c.experiences.iter().map(|x| json!({"id": x.id, "label": x.name})).collect::<Vec<_>>(),
        "components": all.components.iter().filter(|c| c.authored).collect::<Vec<_>>(),
        "sources": all.sources,
        "pageKinds": c.page_kinds,
        "icons": c.icons.icons.iter().map(|i| &i.name).collect::<Vec<_>>(),
        "routes": c.routes,
    })))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

/// What is wrong with a text, and the pages in it.
async fn problems(State(e): Shared, Json(t): Json<Text>) -> Json<Value> {
    let (f, mut found) = read(&e.file, &t.text, declared(&e.dir));
    let m = mock(&e.dir, &e.file).unwrap_or_default();
    if let Some(f) = f.as_ref().filter(|_| found.iter().all(|d| d.severity != Severity::Error)) {
        found.extend(lint_file(f, m.as_ref()));
    }
    let pages: Vec<Value> = f.iter().flat_map(crate::File::pages).map(|p| json!({"id": p.id, "title": p.title})).collect();
    Json(json!({"problems": found, "pages": pages}))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ask {
    text: String,
    page: String,
    frame: String,
    options: Options,
    /// How far the page and its rows are scrolled.
    scroll: f32,
    rows: BTreeMap<String, f32>,
    large_text: bool,
    right_to_left: bool,
    bold_text: bool,
    high_contrast: bool,
    reduce_motion: bool,
}

#[derive(Serialize)]
struct Spot<'a> {
    node: &'a str,
    part: &'a str,
    rect: witty_screens::scene::Rect,
    row: &'a str,
    /// The stop that left, right, up and down lead to.
    next: [Option<usize>; 4],
    start: bool,
}

fn spots<'a>(s: &'a Scene<'_>, view: &View) -> Vec<Spot<'a>> {
    let to = [Towards::Left, Towards::Right, Towards::Up, Towards::Down];
    s.stops
        .iter()
        .enumerate()
        .map(|(i, p)| Spot {
            node: p.node,
            part: p.part,
            rect: p.rect,
            row: p.scroller.map_or("", |r| s.scrollers[r].node),
            next: to.map(|t| s.next(i, t, view)),
            start: p.focus.is_some_and(|f| f.default),
        })
        .collect()
}

/// A page on one device: pictures of what is near the window, and what a remote does there.
async fn drawn(State(e): Shared, Json(a): Json<Ask>) -> Answer {
    let Some(on) = frame(&a.frame) else { return Err(refuse(StatusCode::BAD_REQUEST, "There is no such device.")) };
    let f = read(&e.file, &a.text, declared(&e.dir))
        .0
        .ok_or_else(|| refuse(StatusCode::UNPROCESSABLE_ENTITY, "The file has mistakes that must be fixed before it can be drawn."))?;
    let m = mock(&e.dir, &e.file).unwrap_or_default();
    let p = f.page(&a.page).ok_or_else(|| refuse(StatusCode::NOT_FOUND, "The file has no such page."))?;
    let doc = draw(&f, &p, on, &a.options, m.as_ref())
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("The page can't be drawn: {e}.")))?;
    let window = Window {
        text_scale: if a.large_text { 2.0 } else { 1.0 },
        right_to_left: a.right_to_left,
        bold_text: a.bold_text,
        high_contrast: a.high_contrast,
        reduce_motion: a.reduce_motion,
        ..on.window()
    };
    let mut text = e.text.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let measure = &mut *text;
    let stage = Stage::new(&doc, &window, &Theme::sample(), measure);
    let view = View { page: a.scroll.clamp(0.0, (stage.height - window.height).max(0.0)), rows: a.rows, ..View::default() };
    let s = stage.scene(&view, measure);
    let (top, bottom) = (s.covers[0], (s.covers[1] + window.height).min(stage.height.max(window.height)));
    let picture = svg::svg(on.id, &s, &View { page: top, ..view.clone() }, window.width, bottom - top, a.right_to_left, measure);
    let mut dock_text = crate::Measure::default();
    let dock = stage.dock(&view, measure).map(|d| {
        json!({"sheet": d.sheet, "height": d.scene.height, "stops": spots(&d.scene, &view),
            "svg": svg::svg(&format!("{}-dock", on.id), &d.scene, &View::default(), window.width, d.scene.height, a.right_to_left, &mut dock_text)})
    });
    Ok(Json(json!({
        "svg": picture, "top": top, "bottom": bottom, "covers": s.covers, "height": stage.height.max(window.height),
        "rows": s.scrollers, "snaps": s.snaps, "stops": spots(&s, &view), "dock": dock, "bytes": serde_json::to_vec(&doc).map_or(0, |b| b.len()),
        "labels": s.access.iter().filter(|a| !a.label.is_empty()).map(|a| json!({"role": a.role, "label": a.label, "node": a.node})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct Save {
    text: String,
    /// What the file held when it was opened: another program's changes are never written over.
    was: String,
}

async fn save(State(e): Shared, Json(s): Json<Save>) -> Answer {
    let at = e.dir.join(&e.file);
    let now = std::fs::read_to_string(&at).unwrap_or_default();
    if now != s.was {
        return Err(refuse(StatusCode::CONFLICT, "The file was changed by another program since it was opened here."));
    }
    let v: Value = serde_json::from_str(&s.text).map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("This isn't JSON: {e}.")))?;
    let text = to_readable(&v);
    // Written beside it and moved over it, so a crash never leaves half a file.
    let beside = at.with_extension("json.new");
    let failed = |e: std::io::Error| refuse(StatusCode::INTERNAL_SERVER_ERROR, format!("The file can't be written: {e}."));
    std::fs::write(&beside, &text).map_err(failed)?;
    std::fs::rename(&beside, &at).map_err(failed)?;
    Ok(Json(json!({"text": text})))
}

async fn changed(State(e): Shared) -> impl IntoResponse {
    let all = WatchStream::from_changes(e.changes.clone());
    Sse::new(all.map(|n| Event::default().json_data(n))).keep_alive(KeepAlive::default())
}
