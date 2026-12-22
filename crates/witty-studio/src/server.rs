// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page, and what it asks for. It listens on this computer only, and answers only a browser
//! that was given the one-time address: other sites open in that browser can't reach it.

use crate::{News, Studio};
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{any, get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use tower::ServiceExt;
use witty_api::Problem;
use witty_diag::Diagnostic;
use witty_engine::{build::Platform, new, pack};

/// The running page.
#[derive(Debug)]
pub struct Server {
    /// Where to open it. It holds a key, so it isn't for anyone else.
    pub url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    /// Stops it.
    pub fn stop(&self) {
        self.task.abort();
    }
}

struct Door {
    /// `127.0.0.1:1234`
    host: String,
    /// In the address the browser is first given.
    key: String,
    /// In the cookie it gets for it.
    cookie: String,
    /// In the address of every view, which can't have the cookie.
    views: String,
    studio: Studio,
    /// The screen editor of each file opened so far, so each file is watched once.
    editors: Mutex<BTreeMap<PathBuf, Router>>,
    /// What views keep with `storage`, by person and module (every view of the module shares it).
    /// Studio keeps it in memory: it is gone when Studio stops.
    storage: Mutex<Kept>,
}

/// What views keep: by person and module, then by key.
type Kept = BTreeMap<(String, String), BTreeMap<String, Value>>;

/// The scripts of the host kit (`kit/view/`), embedded when Studio is built.
mod kit {
    include!(concat!(env!("OUT_DIR"), "/kit.rs"));
}

type Shared = State<Arc<Door>>;

/// Starts the page on a port of this computer, or any free one for 0.
pub async fn serve(studio: Studio, port: u16) -> std::io::Result<Server> {
    let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let host = l.local_addr()?.to_string();
    let [key, cookie, views] = [(); 3].map(|()| witty_hostkit::secret());
    let url = format!("http://{host}/?key={key}");
    let app = router(Arc::new(Door { host, key, cookie, views, studio, editors: Mutex::default(), storage: Mutex::default() }));
    let task = tokio::spawn(async move { drop(axum::serve(l, app).await) });
    Ok(Server { url, task })
}

fn router(door: Arc<Door>) -> Router {
    let own = Router::new()
        .route("/", get(|| async { page("text/html; charset=utf-8", include_str!("../web/index.html")) }))
        .route("/app.js", get(|| async { page("text/javascript; charset=utf-8", include_str!("../web/app.js")) }))
        .route("/style.css", get(|| async { page("text/css; charset=utf-8", include_str!("../web/style.css")) }))
        .route("/api/state", get(state))
        .route("/api/news", get(news))
        .route("/api/open", post(open))
        .route("/api/new", post(make))
        .route("/api/check", post(check))
        .route("/api/manifest", put(manifest))
        .route("/api/start", post(start))
        .route("/api/stop", post(stop))
        .route("/api/call", post(call))
        .route("/api/call/raw", post(call_raw))
        .route("/api/save", get(save))
        .route("/api/job", post(job))
        .route("/api/run-check", post(run_check))
        .route("/api/event", post(event))
        .route("/api/settings", put(settings))
        .route("/api/settings/me", put(my_settings))
        .route("/api/view/settings", post(view_settings))
        .route("/api/view/storage", post(view_storage))
        .route("/api/image", post(image))
        .route("/api/socket", post(socket_url))
        .route("/api/media", post(media_url))
        .route("/api/reader/open", post(reader_open))
        .route("/api/reader", post(reader))
        .route("/api/test", post(test))
        .route("/api/pack", post(package))
        .route("/screens/{file}/", any(screens))
        .route("/screens/{file}/{*rest}", any(screens))
        .layer(middleware::from_fn_with_state(door.clone(), admit));
    // A view has no cookie, so a picture's address holds a ticket that is good for that picture only.
    own.route("/api/items/{id}/image", get(picture))
        .route("/api/items/{id}/motion", get(motion))
        .route("/api/socket/{operation}", get(socket))
        .route("/api/media/{operation}", get(media))
        .route("/api/reader/{id}/file", get(reader_file))
        .route("/api/reader/{id}/page/{n}", get(reader_page))
        .route("/api/reader/{id}/chapter", get(reader_chapter))
        .route("/api/kit/{file}", get(kit_script))
        .route("/view/{key}/{name}/{*file}", get(view))
        .layer(middleware::from_fn_with_state(door.clone(), here))
        .with_state(door)
}

/// Refuses a request that was sent to another name, as one is when a site points its own name at
/// this computer.
async fn here(State(d): Shared, r: Request, next: Next) -> Response {
    if r.headers().get(header::HOST).is_none_or(|h| h.as_bytes() != d.host.as_bytes()) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    next.run(r).await
}

/// Lets in only the browser that opened the address with the key.
async fn admit(State(d): Shared, r: Request, next: Next) -> Response {
    let name = format!("witty-studio-{}", d.host.rsplit(':').next().unwrap_or_default());
    if r.uri().path() == "/" && r.uri().query() == Some(&format!("key={}", d.key)) {
        let cookie = format!("{name}={}; Path=/; HttpOnly; SameSite=Strict", d.cookie);
        return (StatusCode::SEE_OTHER, [(header::LOCATION, "/".to_owned()), (header::SET_COOKIE, cookie)]).into_response();
    }
    let want = format!("{name}={}", d.cookie);
    let known = r.headers().get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split("; ")).any(|c| c == want);
    let ours = r.method() == Method::GET || r.headers().get(header::ORIGIN).is_some_and(|o| *o == *format!("http://{}", d.host));
    if !known || !ours {
        let text = "Open WittyStudio with the address that witty dev or witty studio printed.";
        return (StatusCode::UNAUTHORIZED, text).into_response();
    }
    next.run(r).await
}

fn page(kind: &'static str, text: &'static str) -> Response {
    let csp = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, csp),
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    (h, text).into_response()
}

/// A failure the page shows: a problem, or what is wrong with the module.
enum Failed {
    Problem(Problem),
    Found(Vec<Diagnostic>),
}

impl From<Problem> for Failed {
    fn from(p: Problem) -> Self {
        Self::Problem(p)
    }
}
impl From<Vec<Diagnostic>> for Failed {
    fn from(d: Vec<Diagnostic>) -> Self {
        Self::Found(d)
    }
}
impl From<Diagnostic> for Failed {
    fn from(d: Diagnostic) -> Self {
        Self::Found(vec![d])
    }
}
impl From<std::io::Error> for Failed {
    fn from(e: std::io::Error) -> Self {
        Self::Problem(Problem::new(400, "WM6008", "The file can't be read or written", e.to_string()))
    }
}
impl IntoResponse for Failed {
    fn into_response(self) -> Response {
        match self {
            Self::Problem(p) => p.into_response(),
            Self::Found(d) => (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "problems": d }))).into_response(),
        }
    }
}

type Answer = Result<Json<Value>, Failed>;

fn running(d: &Door) -> Result<witty_host::WittyHost, Problem> {
    d.studio.host().ok_or_else(|| Problem::new(409, "WM5004", "The module is off", "start it first"))
}

async fn state(State(d): Shared) -> Json<Value> {
    let mut s = d.studio.state();
    s["views"] = json!(format!("/view/{}/", d.views));
    Json(s)
}

async fn news(State(d): Shared) -> impl IntoResponse {
    let live = d.studio.follow();
    let before: Vec<News> = d.studio.host().iter().flat_map(|h| h.record().since(0)).map(News::Entry).collect();
    let all = tokio_stream::iter(before).chain(BroadcastStream::new(live).filter_map(Result::ok));
    Sse::new(all.map(|n| Event::default().json_data(n))).keep_alive(KeepAlive::default())
}

#[derive(Deserialize)]
struct Folder {
    folder: PathBuf,
}

async fn open(State(d): Shared, Json(f): Json<Folder>) -> Answer {
    d.studio.open(&f.folder).await?;
    Ok(state(State(d)).await)
}

#[derive(Deserialize)]
struct Make {
    folder: PathBuf,
    template: String,
    name: String,
    publisher: String,
}

async fn make(State(d): Shared, Json(m): Json<Make>) -> Answer {
    if !m.folder.is_absolute() {
        return Err(Problem::mismatch("give the folder's whole path").into());
    }
    let sdk = std::env::var_os("WITTY_SDK").map(PathBuf::from);
    new::new(&new::New { dir: m.folder.clone(), template: m.template, name: m.name, publisher: m.publisher, sdk })?;
    open(State(d), Json(Folder { folder: m.folder })).await
}

#[derive(Deserialize)]
struct Text {
    text: String,
}

/// Checks a manifest as it is typed, against its schema.
async fn check(Json(t): Json<Text>) -> Json<Value> {
    Json(json!({"problems": witty_manifest::parse(&t.text).err().unwrap_or_default()}))
}

/// Saves the manifest. It may have mistakes, as work in progress does, but it must be JSON.
async fn manifest(State(d): Shared, Json(t): Json<Text>) -> Answer {
    serde_json::from_str::<Value>(&t.text).map_err(|e| Problem::mismatch(e.to_string()))?;
    let dir = d.studio.dir().ok_or_else(|| Problem::mismatch("no module is open"))?;
    let (file, new) = (dir.join(witty_manifest::FILE), dir.join(".witty.json.new"));
    std::fs::write(&new, t.text)?;
    std::fs::rename(new, file)?;
    Ok(state(State(d)).await)
}

async fn start(State(d): Shared) -> Answer {
    d.studio.start().await?;
    Ok(state(State(d)).await)
}

async fn stop(State(d): Shared) -> Json<Value> {
    d.studio.stop().await;
    state(State(d)).await
}

#[derive(Deserialize)]
#[serde(default)]
struct Call {
    person: String,
    /// An operationId, with what goes in its path and query; or a method and a path.
    operation: String,
    path: Value,
    query: BTreeMap<String, Value>,
    method: String,
    body: Value,
}

impl Default for Call {
    fn default() -> Self {
        Self {
            person: "1".into(),
            operation: String::new(),
            path: Value::Null,
            query: BTreeMap::new(),
            method: String::new(),
            body: Value::Null,
        }
    }
}

fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

async fn call(State(d): Shared, Json(c): Json<Call>) -> Result<Response, Failed> {
    let h = running(&d)?;
    let (method, uri) = address(&h, &c)?;
    let body = if c.body.is_null() { Body::empty() } else { Body::from(c.body.to_string()) };
    let r = axum::http::Request::builder().method(method.as_str()).uri(uri).header(header::CONTENT_TYPE, "application/json").body(body);
    answer(&h, &c.person, r.map_err(|e| Problem::mismatch(e.to_string()))?).await
}

/// What the bridge's `call` sends when its body is bytes: the body is the request's, streamed as
/// it comes, and the rest is in the address, as JSON.
async fn call_raw(State(d): Shared, Query(q): Query<BTreeMap<String, String>>, body: Body) -> Result<Response, Failed> {
    let h = running(&d)?;
    let json = |k: &str| q.get(k).map(|v| serde_json::from_str::<Value>(v)).transpose().map_err(|e| Problem::mismatch(format!("{k}: {e}")));
    let c = Call {
        person: q.get("person").cloned().unwrap_or_else(|| "1".into()),
        operation: q.get("operation").cloned().unwrap_or_default(),
        path: json("path")?.unwrap_or(Value::Null),
        query: serde_json::from_value(json("query")?.unwrap_or(Value::Null)).unwrap_or_default(),
        ..Call::default()
    };
    let (method, uri) = address(&h, &c)?;
    let r =
        axum::http::Request::builder().method(method.as_str()).uri(uri).header(header::CONTENT_TYPE, "application/octet-stream").body(body);
    answer(&h, &c.person, r.map_err(|e| Problem::mismatch(e.to_string()))?).await
}

/// The method and address of a call: of an operation, with its path and query filled in.
fn address(h: &witty_host::WittyHost, c: &Call) -> Result<(String, String), Problem> {
    let (method, mut uri) = if c.operation.is_empty() {
        (c.method.clone(), plain(&c.path))
    } else {
        let op = h.routes().and_then(|r| r.named(&c.operation));
        let op = op.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", c.operation.clone()))?;
        let mut path = op.path.clone();
        for p in &op.params {
            if let Some(v) = c.path.get(&p.name) {
                path = path.replace(&format!("{{{}}}", p.name), &witty_api::rt::escape(&plain(v)));
            }
        }
        (op.method.clone(), path)
    };
    for (i, (k, v)) in c.query.iter().enumerate() {
        uri += &format!("{}{}={}", if i == 0 { '?' } else { '&' }, witty_api::rt::escape(k), witty_api::rt::escape(&plain(v)));
    }
    Ok((method, uri))
}

/// Makes a call as a person, and tells what came of it: `{status, type, body}` as JSON, which is
/// read whole and capped at [`witty_api::rt::MAX_BODY`]. A route that answers bytes
/// (`witty_schemas::BINARY_TYPES`: images, audio, video, octet-stream) is passed on as it comes, in
/// constant memory and with no size cap, with its status, content type, length and range, so the
/// page gives the view an `ArrayBuffer`.
async fn answer(h: &witty_host::WittyHost, person: i64, r: axum::http::Request<Body>) -> Result<Response, Failed> {
    let person = witty_host::people().into_iter().find(|p| p.id == person);
    let a = h.request(person.as_ref(), r).await?;
    let status = a.status().as_u16();
    let kind = a.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    if status < 400 && witty_schemas::is_binary_type(&kind) {
        return Ok(streamed(a));
    }
    let b = to_bytes(a.into_body(), witty_api::rt::MAX_BODY).await.map_err(|e| Problem::unreachable(e.to_string()))?;
    let body = serde_json::from_slice(&b).unwrap_or_else(|_| match std::str::from_utf8(&b) {
        Ok("") => Value::Null,
        Ok(s) => s.into(),
        Err(_) => format!("{} bytes", b.len()).into(),
    });
    Ok(Json(json!({"status": status, "type": kind, "body": body})).into_response())
}

/// Makes a call as a person, and tells what came of it: `{status, type, body}` as JSON. A route
/// that answers bytes (`witty_schemas::BINARY_TYPES`: images, audio, video, octet-stream) is
/// passed on as they are, with their own content type, so the page gives the view an `ArrayBuffer`.
async fn answer(h: &witty_host::WittyHost, person: &str, r: axum::http::Request<Body>) -> Result<Response, Failed> {
    let person = witty_host::people().into_iter().find(|p| p.id == person);
    let a = h.request(person.as_ref(), r).await?;
    let status = a.status().as_u16();
    let kind = a.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    if status < 400 && witty_schemas::is_binary_type(&kind) {
        return Ok(streamed(a));
    }
    let b = to_bytes(a.into_body(), witty_api::rt::MAX_BODY).await.map_err(|e| Problem::unreachable(e.to_string()))?;
    let body = serde_json::from_slice(&b).unwrap_or_else(|_| match std::str::from_utf8(&b) {
        Ok("") => Value::Null,
        Ok(s) => s.into(),
        Err(_) => format!("{} bytes", b.len()).into(),
    });
    Ok(Json(json!({"status": status, "type": kind, "body": body})).into_response())
}

/// A route's answer passed on as it comes: its status, and its content type, length and range.
fn streamed(a: Response) -> Response {
    let (parts, body) = a.into_parts();
    let mut out = Response::new(body);
    *out.status_mut() = parts.status;
    for k in [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(v) = parts.headers.get(&k) {
            out.headers_mut().insert(k, v.clone());
        }
    }
    out
}

/// What the bridge's `save` with an operationId asks for: a GET route of the module's, for a
/// person, given to the browser to download as it comes, with no size cap.
#[derive(Deserialize)]
struct Save {
    person: i64,
    operation: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    query: Option<String>,
    name: String,
}

async fn save(State(d): Shared, Query(s): Query<Save>, h: HeaderMap) -> Result<Response, Failed> {
    let host = running(&d)?;
    let json = |v: &Option<String>, k: &str| {
        v.as_deref().map(serde_json::from_str::<Value>).transpose().map_err(|e| Problem::mismatch(format!("{k}: {e}")))
    };
    let c = Call {
        person: s.person,
        operation: s.operation,
        path: json(&s.path, "path")?.unwrap_or(Value::Null),
        query: serde_json::from_value(json(&s.query, "query")?.unwrap_or(Value::Null)).unwrap_or_default(),
        ..Call::default()
    };
    let (method, uri) = address(&host, &c)?;
    if method != "GET" {
        return Err(Problem::mismatch(format!("{} isn't a GET route", c.operation)).into());
    }
    let mut r = axum::http::Request::builder().method("GET").uri(uri);
    if let Some(range) = h.get(header::RANGE) {
        r = r.header(header::RANGE, range);
    }
    let person = witty_host::people().into_iter().find(|p| p.id == c.person);
    let a = host.request(person.as_ref(), r.body(Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?).await?;
    let name: String = s.name.chars().filter(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '/')).collect();
    let mut out = streamed(a);
    if let Ok(v) = header::HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        out.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(out)
}

#[derive(Deserialize)]
struct Job {
    id: String,
}

async fn job(State(d): Shared, Json(j): Json<Job>) -> Answer {
    let r = running(&d)?.run_job(&j.id, witty_api::module::JobRunWhy::default()).await?;
    Ok(Json(json!(r)))
}

async fn run_check(State(d): Shared, Json(j): Json<Job>) -> Answer {
    Ok(Json(json!(running(&d)?.run_check(&j.id).await?)))
}

#[derive(Deserialize)]
struct Sent {
    r#type: String,
    data: Value,
}

async fn event(State(d): Shared, Json(e): Json<Sent>) -> Answer {
    Ok(Json(json!(running(&d)?.send(&e.r#type, e.data))))
}

async fn settings(State(d): Shared, Json(s): Json<BTreeMap<String, Value>>) -> Answer {
    running(&d)?.set_settings(s)?;
    Ok(state(State(d)).await)
}

#[derive(Deserialize)]
struct Mine {
    person: String,
    values: BTreeMap<String, Value>,
}

/// What a made-up person sets for themselves: the same as the module's own call to putMySettings.
async fn my_settings(State(d): Shared, Json(m): Json<Mine>) -> Answer {
    if !witty_host::people().iter().any(|p| p.id == m.person) {
        Err(Problem::mismatch(format!("there is no person {}", m.person)))?;
    }
    running(&d)?.set_person_settings(&m.person, m.values)?;
    Ok(state(State(d)).await)
}

#[derive(Deserialize)]
struct Picture {
    person: String,
    item: String,
    kind: Option<String>,
    width: Option<i64>,
}

/// A script of the host kit: one of the files of `kit/view/`, by its name, for ever the same.
async fn kit_script(Path(file): Path<String>) -> Response {
    kit_file(kit::KIT, &file)
}

fn kit_file(files: &[(&str, &[u8])], name: &str) -> Response {
    let Some((_, bytes)) = files.iter().find(|(n, _)| *n == name) else { return StatusCode::NOT_FOUND.into_response() };
    let kind = match name.rsplit('.').next().unwrap_or_default() {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    };
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
    ];
    (h, bytes.to_vec()).into_response()
}

fn known_person(id: &str) -> Result<witty_api::module::Person, Problem> {
    witty_host::people().into_iter().find(|x| x.id == id).ok_or_else(|| Problem::mismatch(format!("there is no person {id}")))
}

#[derive(Deserialize)]
struct ViewSettings {
    person: String,
    values: Option<BTreeMap<String, Value>>,
}

/// A view's `settings.get` and `settings.save`: what a made-up person has set for themselves, and
/// saving it as the module's own putMySettings would, which refuses any key that isn't theirs.
async fn view_settings(State(d): Shared, Json(s): Json<ViewSettings>) -> Answer {
    let person = known_person(&s.person)?;
    let h = running(&d)?;
    if let Some(values) = s.values {
        h.set_person_settings(&person.id, values)?;
    }
    Ok(Json(json!({ "values": h.person_settings(&person.id) })))
}

#[derive(Deserialize)]
struct Keep {
    person: String,
    op: String,
    key: Option<String>,
    value: Option<Value>,
}

/// A view's `storage`, for a made-up person and this module, which all its views share.
async fn view_storage(State(d): Shared, Json(k): Json<Keep>) -> Answer {
    known_person(&k.person)?;
    let module = running(&d)?.manifest().id.clone();
    let key = || match k.key.as_deref() {
        Some(key) if (1..=128).contains(&key.chars().count()) => Ok(key.to_owned()),
        _ => Err(Problem::mismatch("key is 1 to 128 characters")),
    };
    let mut all = d.storage.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mine = all.entry((k.person.clone(), module)).or_default();
    Ok(Json(match k.op.as_str() {
        "get" => mine.get(&key()?).map_or_else(|| json!({}), |v| json!({ "value": v })),
        "set" => {
            let (key, value) = (key()?, k.value.unwrap_or(Value::Null));
            witty_schemas::storage_fits(mine, &key, &value).map_err(|why| {
                Problem::new(413, "WM4021", "The module's storage is full", why).fix("Remove what the module's views no longer need.")
            })?;
            mine.insert(key, value);
            json!({})
        }
        "remove" => {
            mine.remove(&key()?);
            json!({})
        }
        "keys" => json!({ "keys": mine.keys().collect::<Vec<_>>() }),
        op => return Err(Problem::mismatch(format!("there is no storage call {op:?}")).into()),
    }))
}

/// What a view's `image` asks for: an address that shows the item's picture, for that person.
async fn image(State(d): Shared, Json(p): Json<Picture>) -> Answer {
    let person = witty_host::people().into_iter().find(|x| x.id == p.person);
    let person = person.ok_or_else(|| Problem::mismatch(format!("there is no person {}", p.person)))?;
    let (host, base) = (running(&d)?, format!("http://{}", d.host));
    let url = match p.kind.as_deref() {
        // The clip has no width, so it is ignored.
        Some("motion") => host.motion_url(&base, &person, &p.item)?,
        kind => host.image_url(&base, &person, &p.item, kind.unwrap_or("poster"), p.width)?,
    };
    Ok(Json(json!({ "url": url })))
}

#[derive(Deserialize)]
struct Socket {
    person: String,
    view: String,
    #[serde(rename = "operationId")]
    operation: String,
    path: BTreeMap<String, Value>,
    query: BTreeMap<String, Value>,
}

/// What a view's `socket` asks for: an address to open a WebSocket to one of the module's routes.
async fn socket_url(State(d): Shared, Json(s): Json<Socket>) -> Answer {
    let person = witty_host::people().into_iter().find(|x| x.id == s.person);
    let person = person.ok_or_else(|| Problem::mismatch(format!("there is no person {}", s.person)))?;
    let text = |m: BTreeMap<String, Value>| m.into_iter().map(|(k, v)| (k, plain(&v))).collect();
    let w = witty_host::SocketWanted { view: s.view, operation: s.operation, path: text(s.path), query: text(s.query) };
    let url = running(&d)?.socket_url(&format!("http://{}", d.host), &person, &w)?;
    Ok(Json(json!({ "url": url })))
}

/// What a view's `media` asks for: an address to play a route of the module from.
async fn media_url(State(d): Shared, Json(s): Json<Socket>) -> Answer {
    let person = witty_host::people().into_iter().find(|x| x.id == s.person);
    let person = person.ok_or_else(|| Problem::mismatch(format!("there is no person {}", s.person)))?;
    let text = |m: BTreeMap<String, Value>| m.into_iter().map(|(k, v)| (k, plain(&v))).collect();
    let w = witty_host::SocketWanted { view: s.view, operation: s.operation, path: text(s.path), query: text(s.query) };
    let url = running(&d)?.media_url(&format!("http://{}", d.host), &person, &w)?;
    Ok(Json(json!({ "url": url })))
}

/// A view's media: the module's route, streamed with the request's Range. The address's ticket is
/// what lets a view in, as for its pictures.
async fn media(State(d): Shared, Path(operation): Path<String>, Query(q): Query<BTreeMap<String, String>>, h: HeaderMap) -> Response {
    let Some(host) = d.studio.host() else { return Problem::new(409, "WM5004", "The module is off", "start it first").into_response() };
    match host.serve_media(q.get("ticket").map_or("", String::as_str), &operation, None, &h).await {
        Ok(a) => a,
        Err(p) => p.into_response(),
    }
}

/// A view's WebSocket. A view has no cookie, so the address's ticket is what lets it in. A page of
/// another site may not open it: the browser says where the page came from, and a view says
/// `null`.
async fn socket(
    State(d): Shared,
    Path(operation): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
    h: HeaderMap,
    ws: Result<axum::extract::ws::WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    if origin.is_some_and(|o| o != "null" && o != format!("http://{}", d.host)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(ws) = ws else { return StatusCode::BAD_REQUEST.into_response() };
    let Some(host) = d.studio.host() else { return Problem::new(409, "WM5004", "The module is off", "start it first").into_response() };
    host.accept_socket(ws, &operation, q.get("ticket").map_or("", String::as_str), None).await
}

/// A picture, for whoever holds its ticket.
async fn picture(State(d): Shared, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let found = d.studio.host().and_then(|h| h.picture(&id, q.get("ticket").map_or("", String::as_str)).ok());
    let Some((kind, bytes)) = found else { return StatusCode::NOT_FOUND.into_response() };
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=60"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    ];
    (h, bytes).into_response()
}

/// An item's motion clip, for whoever holds its ticket.
async fn motion(State(d): Shared, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let found = d.studio.host().and_then(|h| h.motion(&id, q.get("ticket").map_or("", String::as_str)).ok());
    let Some((kind, bytes)) = found else { return StatusCode::NOT_FOUND.into_response() };
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=60"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
    ];
    (h, bytes).into_response()
}

fn person_of(id: &str) -> Result<witty_api::module::Person, Problem> {
    witty_host::people().into_iter().find(|x| x.id == id).ok_or_else(|| Problem::mismatch(format!("there is no person {id}")))
}

#[derive(Deserialize)]
struct OpenReader {
    person: String,
    view: String,
    item: String,
}

/// What a reader view is given when the page opens it for an item: the params of its `hello`.
async fn reader_open(State(d): Shared, Json(o): Json<OpenReader>) -> Answer {
    Ok(Json(running(&d)?.reader_open(&person_of(&o.person)?, &o.view, &o.item)?))
}

#[derive(Deserialize)]
struct ReaderCall {
    person: String,
    view: String,
    /// What the page opened the view for, if it did. The view can't say it.
    item: Option<String>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// A reader call of a view, answered for the person looking and the item the page opened it with.
async fn reader(State(d): Shared, Json(c): Json<ReaderCall>) -> Answer {
    let (host, base) = (running(&d)?, format!("http://{}", d.host));
    let params = if c.params.is_null() { json!({}) } else { c.params };
    Ok(Json(host.reader_ask(&base, &person_of(c.person)?, &c.view, c.item.as_deref(), &c.method, params).await?))
}

/// What a reader's asset is served with. A view has no origin, so it reads these as a stranger,
/// and may read how long they are and which part it got.
fn reader_headers(kind: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=60"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        (header::ACCESS_CONTROL_EXPOSE_HEADERS, "Content-Length, Content-Range, Accept-Ranges"),
        (header::ACCEPT_RANGES, "bytes"),
    ] {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(k, v);
        }
    }

    Ok(Json(host.reader_call(&base, &person_of(&c.person)?, &c.view, c.item.as_deref(), &c.method, params)?))
}

/// What a reader's asset is served with. A view has no origin, so it reads these as a stranger,
/// and may read how long they are and which part it got.
fn reader_headers(kind: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=60"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
        (header::ACCESS_CONTROL_EXPOSE_HEADERS, "Content-Length, Content-Range, Accept-Ranges"),
        (header::ACCEPT_RANGES, "bytes"),
    ] {
        if let Ok(v) = HeaderValue::from_str(v) {
            h.insert(k, v);
        }
    }
    h
}

/// The part of `len` bytes that a `Range` header asks for: `Some(Some((first, last)))` for one
/// range that is there, `Some(None)` for one that isn't, and `None` when the whole is to be sent
/// (no range, one that isn't of bytes, or several).
fn range(header: Option<&str>, len: usize) -> Option<Option<(usize, usize)>> {
    let spec = header?.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let found = match (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
        (Ok(a), Ok(b)) => (a <= b && a < len).then_some((a, b.min(len - 1))),
        (Ok(a), Err(_)) if b.trim().is_empty() => (a < len).then_some((a, len - 1)),
        (Err(_), Ok(n)) if a.trim().is_empty() && n > 0 => Some((len.saturating_sub(n), len - 1)),
        _ => return None,
    };
    Some(found)
}

/// The bytes of an asset, or the part of them that was asked for.
fn ranged(kind: &str, bytes: Vec<u8>, asked: &HeaderMap) -> Response {
    let mut h = reader_headers(kind);
    let len = bytes.len();
    match range(asked.get(header::RANGE).and_then(|v| v.to_str().ok()), len) {
        None => (h, bytes).into_response(),
        Some(None) => {
            h.insert(header::CONTENT_RANGE, HeaderValue::from_str(&format!("bytes */{len}")).expect("it is ASCII"));
            (StatusCode::RANGE_NOT_SATISFIABLE, h).into_response()
        }
        Some(Some((a, b))) => {
            h.insert(header::CONTENT_RANGE, HeaderValue::from_str(&format!("bytes {a}-{b}/{len}")).expect("it is ASCII"));
            (StatusCode::PARTIAL_CONTENT, h, bytes[a..=b].to_vec()).into_response()
        }
    }
}

fn ticket(q: &BTreeMap<String, String>) -> &str {
    q.get("ticket").map_or("", String::as_str)
}

/// A book's file, for whoever holds its ticket, in whole or in the parts it asks for.
async fn reader_file(State(d): Shared, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>, h: HeaderMap) -> Response {
    match d.studio.host().and_then(|host| host.reader_file(&id, ticket(&q)).ok()) {
        Some((kind, bytes)) => ranged(kind, bytes, &h),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A page of a comic, for whoever holds its ticket.
async fn reader_page(State(d): Shared, Path((id, n)): Path<(String, usize)>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let Some(host) = d.studio.host() else { return StatusCode::NOT_FOUND.into_response() };
    match host.reader_page(&id, n, ticket(&q)).await {
        Ok((kind, bytes)) => (reader_headers(&kind), bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A chapter of an EPUB, sanitised, for whoever holds its ticket.
async fn reader_chapter(State(d): Shared, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let path = q.get("path").map_or("", String::as_str);
    let Some(host) = d.studio.host() else { return StatusCode::NOT_FOUND.into_response() };
    match host.reader_chapter(&id, path, ticket(&q)).await {
        Ok((kind, bytes)) => (reader_headers(&kind), bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn test(State(d): Shared) -> Answer {
    Ok(Json(json!(d.studio.test().await?)))
}

async fn package(State(d): Shared) -> Answer {
    let dir = d.studio.dir().ok_or_else(|| Problem::mismatch("no module is open"))?;
    let made = tokio::task::spawn_blocking(move || {
        let p = witty_engine::project::open(&dir)?;
        pack::pack(&p, Platform::here(), &mut |_| {})
    });
    let file = made.await.map_err(|e| Problem::unreachable(e.to_string()))??;
    let size = std::fs::metadata(&file)?.len();
    Ok(Json(json!({"file": file, "size": size})))
}

/// The editor of one of the module's screens files: the same one `witty screens edit` opens. The
/// file's path is in the address, so an open editor keeps to its file when others come and go.
async fn screens(State(d): Shared, Path(at): Path<BTreeMap<String, String>>, mut r: Request) -> Response {
    let none = || StatusCode::NOT_FOUND.into_response();
    let Some(dir) = d.studio.dir() else { return none() };
    let Some(p) = witty_engine::project::check(&dir).0 else { return none() };
    let Some(file) = at.get("file").and_then(|f| p.screens().into_iter().find(|s| s == f)) else { return none() };
    let rest = format!("/{}", at.get("rest").map_or("", String::as_str));
    let Ok(uri) = rest.parse() else { return none() };
    *r.uri_mut() = uri;
    let editor = {
        let mut all = d.editors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|f, _| f.starts_with(&p.dir));
        all.entry(p.dir.join(&file)).or_insert_with(|| witty_screens_kit::editor::routes(&p.dir, &file)).clone()
    };
    editor.oneshot(r).await.into_response()
}

/// A file of a view. The view runs in a frame with no origin of its own, so it has no cookie: the
/// key in the address is what lets it in, and it can reach nothing but its own files.
async fn view(
    State(d): Shared,
    Path((key, name, file)): Path<(String, String, String)>,
    _: Query<BTreeMap<String, String>>,
    h: HeaderMap,
) -> Response {
    let none = || StatusCode::NOT_FOUND.into_response();
    let project = d.studio.dir().and_then(|dir| witty_engine::project::check(&dir).0);
    let Some(p) = project.filter(|_| key == d.views) else { return none() };
    let Some(root) = p.manifest.views.get(&name).and_then(|v| p.dir.join(&v.root).canonicalize().ok()) else { return none() };
    let Some(path) = root.join(&file).canonicalize().ok().filter(|f| f.starts_with(&root) && f.is_file()) else { return none() };
    let Ok(bytes) = std::fs::read(&path) else { return none() };
    let _ = h;
    let own = format!("http://{}/view/{key}/{name}/", d.host);
    // The pictures of the test library, and the outside hosts the view's manifest lists.
    let pictures = format!("http://{}/api/items/", d.host);
    let media = format!("http://{}/api/media/", d.host);
    // The vetted scripts every host serves to views.
    let kit = format!("http://{}/api/kit/", d.host);
    let outside: String = p.manifest.views[&name].images.iter().map(|h| format!(" {h}")).collect();
    // A reader view also gets the book: its pages as pictures, and its file and chapters to read.
    // The addresses can't be named one by one (a view is loaded before it opens a book), so it is
    // the folder of readers' addresses, which only a ticket made for one book and one page, chapter
    // or file opens.
    let reads = p.manifest.extends.readers.iter().any(|r| r.view == name);
    let readers = format!("http://{}/api/reader/", d.host);
    let (book_images, book_connect) = if reads { (format!(" {readers}"), format!(" {readers}")) } else { Default::default() };
    let csp = format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} {kit} 'wasm-unsafe-eval'; style-src {own} 'unsafe-inline'; img-src {own} {pictures} {media}{book_images}{outside} data: blob:; font-src {own}; media-src {own} {pictures} {media} blob:; connect-src ws://{}/api/socket/{book_connect}; worker-src {own} blob:; frame-ancestors http://{}",
        d.host, d.host
    );
    let kind = match path.extension().and_then(|e| e.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    };
    let mut r = (StatusCode::OK, bytes).into_response();
    let headers = r.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Scripts of a frame with no origin are fetched as from a stranger.
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    if let Ok(v) = csp.parse() {
        headers.insert(header::CONTENT_SECURITY_POLICY, v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    fn door() -> (tempfile::TempDir, Arc<Door>) {
        let d = tempfile::tempdir().unwrap();
        let made = d.path().join("hello");
        new::new(&new::New { dir: made.clone(), template: "view".into(), name: "A \"q\"".into(), publisher: "someone".into(), sdk: None })
            .unwrap();
        std::fs::write(made.join("secret.txt"), "s").unwrap();
        let studio = Studio::default();
        *studio.0.dir.lock().unwrap() = Some(made.canonicalize().unwrap());
        let s = |s: &str| s.to_owned();
        (
            d,
            Arc::new(Door {
                host: s("127.0.0.1:1"),
                key: s("k"),
                cookie: s("c"),
                views: s("v"),
                studio,
                editors: Mutex::default(),
                storage: Mutex::default(),
            }),
        )
    }

    async fn ask(d: &Arc<Door>, method: &str, uri: &str, h: &[(&str, &str)]) -> Response {
        let mut r = axum::http::Request::builder().method(method).uri(uri);
        if !h.iter().any(|(k, _)| *k == "host") {
            r = r.header("host", "127.0.0.1:1");
        }
        for (k, v) in h {
            r = r.header(*k, *v);
        }
        router(d.clone()).oneshot(r.body(Body::empty()).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn only_the_browser_with_the_key_gets_in() {
        let (_t, d) = door();
        let cookie = ("cookie", "a=b; witty-studio-1=c");
        for (method, uri, h, want) in [
            ("GET", "/", vec![], 401),
            ("GET", "/?key=x", vec![], 401),
            ("GET", "/?key=k", vec![], 303),
            ("GET", "/", vec![cookie], 200),
            ("GET", "/api/state", vec![], 401),
            ("GET", "/api/state", vec![cookie], 200),
            ("GET", "/api/state", vec![cookie, ("host", "evil.example.com")], 421),
            ("POST", "/api/stop", vec![cookie], 401),
            ("POST", "/api/stop", vec![cookie, ("origin", "https://evil.example.com")], 401),
            ("POST", "/api/stop", vec![cookie, ("origin", "http://127.0.0.1:1")], 200),
        ] {
            assert_eq!(ask(&d, method, uri, &h).await.status(), want, "{method} {uri} {h:?}");
        }
    }

    #[tokio::test]
    async fn a_view_gets_its_own_files_and_no_others() {
        let (_t, d) = door();
        let a = ask(&d, "GET", "/view/v/home/index.html", &[]).await;
        assert_eq!(a.status(), 200);
        assert!(a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox allow-scripts; default-src 'none'"));
        for uri in [
            "/view/x/home/index.html",
            "/view/v/other/index.html",
            "/view/v/home/..%2Fsecret.txt",
            "/view/v/home/%2Fetc%2Fhosts",
            "/view/v/home/",
        ] {
            assert!(ask(&d, "GET", uri, &[]).await.status().is_client_error(), "{uri}");
        }
    }

    /// A module with a view, a setting each person sets and a made-up library, on a running host.
    async fn live() -> (tempfile::TempDir, Arc<Door>) {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap();
        std::fs::create_dir(dir.join("web")).unwrap();
        std::fs::write(dir.join("web/index.html"), "<p>hi").unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"type":"object","properties":{"greeting":{"type":"string","default":"Hello"},"volume":{"type":"integer","minimum":0,"maximum":10,"default":5,"x-witty-scope":"person"}}}"#,
        )
        .unwrap();
        let manifest = json!({"id":"live","name":"Live","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
            "api":"7","server":">=0.10.0-alpha","settings":"settings.json",
            "views":{"home":{"root":"web","fallback":false,"images":["https://tiles.example.org","https://maps.example.net:8443"]},
                     "plain":{"root":"web","fallback":false},"read":{"root":"web","fallback":false}},
            "extends":{"readers":[{"formats":["cbz","pdf","epub"],"view":"read"}]},
            "permissions":[{"capability":"library.read","why":"Shows the pictures of items."}]});
        std::fs::write(dir.join("witty.json"), manifest.to_string()).unwrap();
        let c = witty_manifest::check(&dir, None);
        assert!(c.found.iter().all(|f| f.severity != witty_diag::Severity::Error), "{:?}", c.found);
        let studio = Studio::default();
        *studio.0.dir.lock().unwrap() = Some(dir.clone());
        let o = witty_host::Options::new(&dir, c.manifest.unwrap(), c.routes, BTreeMap::new());
        *studio.0.host.lock().unwrap() = Some(witty_host::WittyHost::start(o).unwrap());
        let s = |s: &str| s.to_owned();
        (
            d,
            Arc::new(Door {
                host: s("127.0.0.1:1"),
                key: s("k"),
                cookie: s("c"),
                views: s("v"),
                studio,
                editors: Mutex::default(),
                storage: Mutex::default(),
            }),
        )
    }

    /// A call from the page itself, with its cookie, and a body.
    async fn page_call(d: &Arc<Door>, method: &str, uri: &str, body: Value) -> (u16, Value) {
        let r = axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:1")
            .header("cookie", "witty-studio-1=c")
            .header("origin", "http://127.0.0.1:1")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let a = router(d.clone()).oneshot(r).await.unwrap();
        let status = a.status().as_u16();
        let b = to_bytes(a.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    fn ticket_of(url: &str) -> String {
        url.split("ticket=").nth(1).unwrap().to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_may_ask_for_the_picture_of_an_item() {
        let (_t, d) = live().await;
        let (status, v) = page_call(&d, "POST", "/api/image", json!({"person": "2", "item": "1", "kind": "backdrop", "width": 640})).await;
        assert_eq!(status, 200, "{v}");
        let url = v["url"].as_str().unwrap().to_owned();
        let path = url.strip_prefix("http://127.0.0.1:1").unwrap();
        assert!(path.starts_with("/api/items/1/image?ticket="), "{url}");

        // The view has no cookie and is no page: only the address lets it in.
        let a = ask(&d, "GET", path, &[]).await;
        assert_eq!(a.status(), 200);
        assert_eq!(a.headers()[header::CONTENT_TYPE], "image/svg+xml");
        let text = String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
        assert!(text.contains("for Sam") && text.contains("Sample film one") && text.contains("width=\"640\""), "{text}");

        // Not for another item, a ticket that was changed, none, nor a host with another name.
        let other = format!("/api/items/2/image?ticket={}", ticket_of(&url));
        for uri in [other.as_str(), &format!("{path}x"), "/api/items/1/image", "/api/items/nope/image?ticket=wtk_x.y"] {
            assert_eq!(ask(&d, "GET", uri, &[]).await.status(), 404, "{uri}");
        }
        assert_eq!(ask(&d, "GET", path, &[("host", "evil.example.com")]).await.status(), 421);

        // After it ran out.
        let h = d.studio.host().unwrap();
        let sam = witty_host::people()[1].clone();
        let old = h.image_url_lasting("http://127.0.0.1:1", &sam, "1", "poster", None, std::time::Duration::ZERO).unwrap();
        assert_eq!(ask(&d, "GET", old.strip_prefix("http://127.0.0.1:1").unwrap(), &[]).await.status(), 404);

        // What can't be asked for.
        for ask_for in [
            json!({"person": "2", "item": "nope"}),
            json!({"person": "9", "item": "1"}),
            json!({"person": "2", "item": "1", "kind": "huge"}),
            json!({"person": "2", "item": "1", "width": 5000}),
        ] {
            assert!(page_call(&d, "POST", "/api/image", ask_for.clone()).await.0 >= 400, "{ask_for}");
        }
        assert_eq!(ask(&d, "POST", "/api/image", &[]).await.status(), 401, "the page's own call needs the cookie");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_may_ask_for_the_motion_clip_of_an_item() {
        let (_t, d) = live().await;
        let (status, v) = page_call(&d, "POST", "/api/image", json!({"person": "2", "item": "5", "kind": "motion", "width": 99})).await;
        assert_eq!(status, 200, "{v}");
        let url = v["url"].as_str().unwrap().to_owned();
        let path = url.strip_prefix("http://127.0.0.1:1").unwrap();
        assert!(path.starts_with("/api/items/5/motion?ticket="), "{url}");

        // It serves for the person it was made for, to a view that has no cookie.
        let a = ask(&d, "GET", path, &[]).await;
        assert_eq!(a.status(), 200);
        assert_eq!(a.headers()[header::CONTENT_TYPE], "video/mp4");
        let bytes = to_bytes(a.into_body(), 1 << 20).await.unwrap();
        assert_eq!(&bytes[4..8], b"ftyp", "an MP4");
        let h = d.studio.host().unwrap();
        let sam = witty_host::people()[1].clone();
        assert_eq!(h.motion("5", &ticket_of(&url)).unwrap().1, bytes.to_vec(), "the clip made for Sam");

        // Not for another item, a changed ticket, none, a picture's address, nor another host name.
        let picture = page_call(&d, "POST", "/api/image", json!({"person": "2", "item": "5"})).await.1["url"].as_str().unwrap().to_owned();
        let other = format!("/api/items/1/motion?ticket={}", ticket_of(&url));
        let as_picture = format!("/api/items/5/motion?ticket={}", ticket_of(&picture));
        let as_clip = format!("/api/items/5/image?ticket={}", ticket_of(&url));
        for uri in [other.as_str(), &format!("{path}x"), "/api/items/5/motion", as_picture.as_str(), as_clip.as_str()] {
            assert_eq!(ask(&d, "GET", uri, &[]).await.status(), 404, "{uri}");
        }
        assert_eq!(ask(&d, "GET", path, &[("host", "evil.example.com")]).await.status(), 421);

        // After it ran out.
        let old = h.motion_url_lasting("http://127.0.0.1:1", &sam, "5", std::time::Duration::ZERO).unwrap();
        assert_eq!(ask(&d, "GET", old.strip_prefix("http://127.0.0.1:1").unwrap(), &[]).await.status(), 404);

        // An item with no clip gets the error, not an address; an unknown one, or another person, can't ask.
        let (status, v) = page_call(&d, "POST", "/api/image", json!({"person": "2", "item": "1", "kind": "motion"})).await;
        assert_eq!((status, v["code"].as_str()), (404, Some("WM4008")), "{v}");
        assert!(v.get("url").is_none(), "{v}");
        for ask_for in [json!({"person": "2", "item": "nope", "kind": "motion"}), json!({"person": "9", "item": "5", "kind": "motion"})] {
            assert!(page_call(&d, "POST", "/api/image", ask_for.clone()).await.0 >= 400, "{ask_for}");
        }
    }

    fn path_of(url: &str) -> String {
        url.strip_prefix("http://127.0.0.1:1").unwrap().to_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reader_view_is_given_its_book_and_asks_only_about_it() {
        let (_t, d) = live().await;
        let read = |item: Option<&str>, method: &str, params: Value| json!({"person": "2", "view": "read", "item": item, "method": method, "params": params});
        let (status, p) = page_call(&d, "POST", "/api/reader/open", json!({"person": "2", "view": "read", "item": "11"})).await;
        assert_eq!((status, &p["format"], &p["book"]["title"]), (200, &json!("epub"), &json!("Sample novel")), "{p}");
        assert_eq!(witty_schemas::check_reader_params(&p), []);

        let (status, v) = page_call(&d, "POST", "/api/reader", read(Some("11"), "reader.info", json!({}))).await;
        assert_eq!((status, v["spine"].as_array().map(Vec::len)), (200, Some(2)), "{v}");
        let (status, v) = page_call(&d, "POST", "/api/reader", read(Some("11"), "reader.search", json!({"q": "fog"}))).await;
        assert_eq!((status, v["hits"].as_array().map(Vec::len)), (200, Some(2)), "{v}");

        // Not in a view that is no reader, not without an item, not for what isn't a book, and no other call.
        for (view, item, want) in
            [("plain", Some("11"), "WM4015"), ("home", Some("11"), "WM4015"), ("read", None, "WM4015"), ("read", Some("6"), "WM4019")]
        {
            let ask_for = json!({"person": "2", "view": view, "item": item, "method": "reader.info", "params": {}});
            let (status, v) = page_call(&d, "POST", "/api/reader", ask_for).await;
            assert_eq!((v["code"].as_str(), status >= 400), (Some(want), true), "{view} {item:?}: {v}");
        }
        for (ask_for, why) in [
            (json!({"person": "9", "view": "read", "item": "11", "method": "reader.info"}), "nobody"),
            (json!({"person": "2", "view": "read", "item": "11", "method": "image", "params": {"item": "11"}}), "not a reader call"),
            (json!({"person": "2", "view": "read", "item": "11", "method": "reader.page", "params": {"n": "1"}}), "bad parameters"),
        ] {
            assert_eq!(page_call(&d, "POST", "/api/reader", ask_for).await.0, 400, "{why}");
        }
        assert_eq!(ask(&d, "POST", "/api/reader", &[]).await.status(), 401, "the page's own call needs the cookie");
        assert_eq!(ask(&d, "POST", "/api/reader/open", &[]).await.status(), 401);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_file_of_a_book_is_served_in_parts_for_one_ticket() {
        let (_t, d) = live().await;
        let read = |item: &str, method: &str| json!({"person": "2", "view": "read", "item": item, "method": method, "params": {}});
        let (status, v) = page_call(&d, "POST", "/api/reader", read("10", "reader.file")).await;
        assert_eq!((status, &v["size"]), (200, &json!(605)), "{v}");
        let url = v["url"].as_str().unwrap().to_owned();
        let path = path_of(&url);
        assert!(path.starts_with("/api/reader/10/file?ticket="), "{url}");

        // All of it, with what a viewer needs to ask for parts, and nothing that needs a cookie.
        let a = ask(&d, "GET", &path, &[]).await;
        assert_eq!(a.status(), 200);
        let h = a.headers().clone();
        assert_eq!((h[header::CONTENT_TYPE].to_str().unwrap(), h[header::ACCEPT_RANGES].to_str().unwrap()), ("application/pdf", "bytes"));
        assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*", "a view has no origin to name");
        assert!(h[header::ACCESS_CONTROL_EXPOSE_HEADERS].to_str().unwrap().contains("Content-Range"));
        let whole = to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec();
        assert!(whole.len() == 605 && whole.starts_with(b"%PDF-"));

        // Parts of it.
        for (range, status, content, want) in [
            ("bytes=0-4", 206, "bytes 0-4/605", &whole[0..5]),
            ("bytes=600-", 206, "bytes 600-604/605", &whole[600..]),
            ("bytes=-5", 206, "bytes 600-604/605", &whole[600..]),
            ("bytes=10-9999", 206, "bytes 10-604/605", &whole[10..]),
            ("bytes=604-604", 206, "bytes 604-604/605", &whole[604..]),
        ] {
            let a = ask(&d, "GET", &path, &[("range", range)]).await;
            assert_eq!(a.status().as_u16(), status, "{range}");
            assert_eq!(a.headers()[header::CONTENT_RANGE], content, "{range}");
            assert_eq!(a.headers()[header::CONTENT_TYPE], "application/pdf");
            assert_eq!(to_bytes(a.into_body(), 1 << 20).await.unwrap().as_ref(), want, "{range}");
        }
        for range in ["bytes=605-", "bytes=700-800", "bytes=5-2"] {
            let a = ask(&d, "GET", &path, &[("range", range)]).await;
            assert_eq!(a.status().as_u16(), 416, "{range}");
            assert_eq!(a.headers()[header::CONTENT_RANGE], "bytes */605", "{range}");
        }
        // What isn't one range of bytes is the whole.
        for range in ["items=0-4", "bytes=0-1,3-4", "bytes=a-b", "bytes=", "bytes=-0"] {
            let a = ask(&d, "GET", &path, &[("range", range)]).await;
            assert_eq!(a.status().as_u16(), 200, "{range}");
            assert_eq!(to_bytes(a.into_body(), 1 << 20).await.unwrap().len(), 605, "{range}");
        }
        // Parts need the ticket just the same.
        let range = [("range", "bytes=0-4")];
        assert_eq!(ask(&d, "GET", "/api/reader/10/file", &range).await.status(), 404);
        assert_eq!(ask(&d, "GET", &format!("{path}x"), &range).await.status(), 404, "a ticket that was changed");
        assert_eq!(ask(&d, "GET", &path, &[("host", "evil.example.com")]).await.status(), 421);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_reader_address_is_for_one_book_one_page_or_chapter_and_a_while() {
        let (_t, d) = live().await;
        let host = d.studio.host().unwrap();
        let sam = witty_host::people()[1].clone();
        let ask_for = |item: &str, method: &str, params: Value| {
            let item = item.to_owned();
            let (d, method) = (d.clone(), method.to_owned());
            async move {
                let v = page_call(
                    &d,
                    "POST",
                    "/api/reader",
                    json!({"person": "2", "view": "read", "item": item, "method": method, "params": params}),
                )
                .await
                .1;
                path_of(v["url"].as_str().unwrap_or_else(|| panic!("{v}")))
            }
        };
        let page = ask_for("9", "reader.page", json!({"n": 1})).await;
        let chapter = ask_for("11", "reader.chapter", json!({"path": "text/two.xhtml"})).await;
        let file = ask_for("10", "reader.file", json!({})).await;
        assert!(page.starts_with("/api/reader/9/page/1?ticket="), "{page}");
        assert!(chapter.starts_with("/api/reader/11/chapter?path=text%2Ftwo.xhtml&ticket="), "{chapter}");

        let a = ask(&d, "GET", &page, &[]).await;
        assert_eq!((a.status().as_u16(), a.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/svg+xml"));
        let svg = String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
        assert!(svg.contains("<title>Page 2</title>"), "{svg}");
        let a = ask(&d, "GET", &chapter, &[]).await;
        assert_eq!(a.status(), 200);
        assert_eq!(a.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(a.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*", "a view reads a chapter with fetch");
        assert!(String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap().contains("long way home"));

        // Another item, page or chapter, another kind of address, none, or one that ran out: nothing.
        let (t_page, t_chapter, t_file) = (ticket_of(&page), ticket_of(&chapter), ticket_of(&file));
        let ran_out = host.reader_url_lasting("http://127.0.0.1:1", &sam, "9", &witty_host::Asset::Page(1), std::time::Duration::ZERO);
        for uri in [
            format!("/api/reader/10/page/1?ticket={t_page}"),
            format!("/api/reader/9/page/2?ticket={t_page}"),
            format!("/api/reader/9/page/1?ticket={t_chapter}"),
            format!("/api/reader/9/file?ticket={t_page}"),
            format!("/api/reader/10/file?ticket={t_chapter}"),
            format!("/api/reader/11/chapter?path=text%2Fone.xhtml&ticket={t_chapter}"),
            format!("/api/reader/11/chapter?ticket={t_chapter}"),
            format!("/api/reader/9/file?ticket={t_file}"),
            "/api/reader/9/page/1".to_owned(),
            path_of(&ran_out),
        ] {
            assert_eq!(ask(&d, "GET", &uri, &[]).await.status(), 404, "{uri}");
        }
        assert_eq!(ask(&d, "GET", &format!("/api/items/9/image?ticket={t_page}"), &[]).await.status(), 404, "not a picture's either");
        assert!(ask(&d, "GET", "/api/reader/9/page/x?ticket=a", &[]).await.status().is_client_error());
        assert_eq!(ask(&d, "GET", &format!("/api/reader/9/page/1?ticket={t_page}"), &[("host", "evil.example.com")]).await.status(), 421);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_a_reader_view_may_reach_the_readers_addresses() {
        let (_t, d) = live().await;
        let csp = |a: Response| a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        let part = |c: &str, name: &str| c.split("; ").find(|p| p.starts_with(name)).map(str::to_owned);
        let book = "http://127.0.0.1:1/api/reader/";
        let reader = csp(ask(&d, "GET", "/view/v/read/index.html", &[]).await);
        // Exactly: the folder of readers' addresses, for fetch and for pictures, and nothing more.
        let sockets = "ws://127.0.0.1:1/api/socket/";
        assert_eq!(part(&reader, "connect-src").as_deref(), Some(&format!("connect-src {sockets} {book}")[..]), "{reader}");
        let img = part(&reader, "img-src").unwrap();
        assert_eq!(
            img.split(' ').filter(|s| s.starts_with("http")).collect::<Vec<_>>(),
            ["http://127.0.0.1:1/view/v/read/", "http://127.0.0.1:1/api/items/", "http://127.0.0.1:1/api/media/", book],
            "{img}"
        );
        assert_eq!(part(&reader, "default-src").as_deref(), Some("default-src 'none'"));
        assert!(reader.starts_with("sandbox allow-scripts; "), "still a sandbox: {reader}");
        assert!(
            !reader.contains('*') && !reader.contains("https:") && !reader.contains("http: ") && !reader.contains("'unsafe-eval'"),
            "{reader}"
        );
        assert!(
            part(&reader, "frame-src").is_none() && part(&reader, "child-src").is_none(),
            "a chapter is a frame of the view's own, not another address: {reader}"
        );
        // A view that isn't a reader gets none of it: it reaches only its module's sockets.
        for view in ["home", "plain"] {
            let c = csp(ask(&d, "GET", &format!("/view/v/{view}/index.html"), &[]).await);
            assert!(!c.contains("/api/reader/"), "{view}: {c}");
            assert_eq!(part(&c, "connect-src").as_deref(), Some(&format!("connect-src {sockets}")[..]), "{view}: {c}");
        }
        // The rest of a reader's rules are a plain view's.
        let plain = csp(ask(&d, "GET", "/view/v/plain/index.html", &[]).await);
        let strip = |c: &str| {
            c.split("; ")
                .filter(|p| !p.starts_with("connect-src"))
                .map(|p| p.replace(&format!(" {book}"), "").replace("/view/v/read/", "/view/v/plain/"))
                .collect::<Vec<_>>()
        };
        assert_eq!(strip(&reader), strip(&plain));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_may_play_the_server_clips_and_no_other_media() {
        let (_t, d) = live().await;
        let csp = |a: Response| a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        let media = |c: &str| c.split("; ").find(|p| p.starts_with("media-src")).unwrap().to_owned();
        for view in ["home", "plain"] {
            let m = media(&csp(ask(&d, "GET", &format!("/view/v/{view}/index.html"), &[]).await));
            assert!(m.contains("http://127.0.0.1:1/api/items/"), "{m}");
            assert!(
                !m.contains("example") && !m.contains('*') && !m.contains("https:") && !m.contains("http: "),
                "only the view and the server: {m}"
            );
            assert!(m.contains("http://127.0.0.1:1/api/media/"), "a view plays what the module streams: {m}");
            assert_eq!(m.split(' ').filter(|p| p.starts_with("http")).count(), 3, "{m}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_may_open_sockets_to_the_server_and_nothing_else_may_connect() {
        let (_t, d) = live().await;
        let a = ask(&d, "GET", "/view/v/home/index.html", &[]).await;
        let csp = a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        let connect: Vec<&str> = csp.split("; ").filter(|p| p.starts_with("connect-src")).collect();
        assert_eq!(connect, ["connect-src ws://127.0.0.1:1/api/socket/"], "exactly that prefix: {csp}");
        assert!(!csp.contains("default-src 'none'; connect") || csp.contains("default-src 'none'"));

        // The module has no socket route, so it can't be asked for one; nor can a person who isn't there.
        for body in [
            json!({"person": "1", "view": "home", "operationId": "live", "path": {}, "query": {}}),
            json!({"person": "9", "view": "home", "operationId": "live", "path": {}, "query": {}}),
        ] {
            assert!(page_call(&d, "POST", "/api/socket", body.clone()).await.0 >= 400, "{body}");
        }
        // Media is asked for the same way: a route the module doesn't have, or a person who isn't there, gets nothing.
        for body in [
            json!({"person": "1", "view": "home", "operationId": "clip", "path": {}, "query": {}}),
            json!({"person": "9", "view": "home", "operationId": "clip"}),
        ] {
            assert!(page_call(&d, "POST", "/api/media", body.clone()).await.0 >= 400, "{body}");
        }
        assert_eq!(ask(&d, "GET", "/api/media/clip?ticket=x", &[]).await.status(), 403, "an address that wasn't made is no address");
        // A page of another site is turned away before anything else, and a request that isn't an upgrade is too.
        let ws = [("origin", "http://evil.example.com")];
        assert_eq!(ask(&d, "GET", "/api/socket/live?ticket=x", &ws).await.status(), 403);
        assert_eq!(ask(&d, "GET", "/api/socket/live?ticket=x", &[("origin", "null")]).await.status(), 400);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_loads_pictures_from_the_server_and_the_hosts_it_lists() {
        let (_t, d) = live().await;
        let csp = |a: Response| a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        let img = |c: &str| c.split("; ").find(|p| p.starts_with("img-src")).unwrap().to_owned();
        let listed = img(&csp(ask(&d, "GET", "/view/v/home/index.html", &[]).await));
        assert!(listed.contains("http://127.0.0.1:1/api/items/"), "{listed}");
        assert!(listed.contains(" https://tiles.example.org https://maps.example.net:8443 "), "{listed}");
        let plain = img(&csp(ask(&d, "GET", "/view/v/plain/index.html", &[]).await));
        assert!(plain.contains("/api/items/") && !plain.contains("example"), "{plain}");
        for other in ["default-src 'none'", "script-src", "style-src", "font-src", "media-src"] {
            let c = csp(ask(&d, "GET", "/view/v/home/index.html", &[]).await);
            assert!(!c.split("; ").filter(|p| p.starts_with(other)).any(|p| p.contains("example.org")), "{other}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn your_settings_are_each_persons_own() {
        let (_t, d) = live().await;
        let mine = |s: &Value, who: i64| s["personSettings"][who.to_string()].clone();
        let (_, s) = page_call(&d, "GET", "/api/state", Value::Null).await;
        // The section is there, with a value for each made-up person, and the server's settings leave it out.
        for who in [1, 2, 3] {
            assert_eq!(mine(&s, who), json!({"volume": 5}));
        }
        assert_eq!(s["settings"], json!({"greeting": "Hello"}));

        let (status, s) = page_call(&d, "PUT", "/api/settings/me", json!({"person": "2", "values": {"volume": 9}})).await;
        assert_eq!(status, 200, "{s}");
        assert_eq!((mine(&s, 2), mine(&s, 1), mine(&s, 3)), (json!({"volume": 9}), json!({"volume": 5}), json!({"volume": 5})));

        // Another's change leaves Sam's alone, and a null puts the default back.
        let (_, s) = page_call(&d, "PUT", "/api/settings/me", json!({"person": "3", "values": {"volume": 1}})).await;
        assert_eq!((mine(&s, 2), mine(&s, 3)), (json!({"volume": 9}), json!({"volume": 1})));
        let (_, s) = page_call(&d, "PUT", "/api/settings/me", json!({"person": "2", "values": {"volume": null}})).await;
        assert_eq!((mine(&s, 2), mine(&s, 3)), (json!({"volume": 5}), json!({"volume": 1})));

        // What isn't a person's to set, a wrong value and nobody are refused.
        for bad in [
            json!({"person": "2", "values": {"greeting": "Hi"}}),
            json!({"person": "2", "values": {"volume": 11}}),
            json!({"person": "9", "values": {"volume": 2}}),
        ] {
            assert_eq!(page_call(&d, "PUT", "/api/settings/me", bad.clone()).await.0, 400, "{bad}");
        }
        let (_, s) = page_call(&d, "GET", "/api/state", Value::Null).await;
        assert_eq!(
            (mine(&s, 2), mine(&s, 3), s["settings"].clone()),
            (json!({"volume": 5}), json!({"volume": 1}), json!({"greeting": "Hello"}))
        );
    }

    #[tokio::test]
    async fn a_view_has_the_settings_of_the_person_and_keeps_only_its_own_storage() {
        let (_t, d) = live().await;
        let settings = |who: i64, values: Value| {
            let d = d.clone();
            async move {
                page_call(
                    &d,
                    "POST",
                    "/api/view/settings",
                    if values.is_null() {
                        json!({"person": who.to_string()})
                    } else {
                        json!({"person": who.to_string(), "values": values})
                    },
                )
                .await
            }
        };
        assert_eq!(settings(2, Value::Null).await, (200, json!({"values": {"volume": 5}})));
        assert_eq!(settings(2, json!({"volume": 8})).await, (200, json!({"values": {"volume": 8}})));
        assert_eq!(settings(3, Value::Null).await.1, json!({"values": {"volume": 5}}), "another person's");
        assert_eq!(settings(2, json!({"greeting": "Hi"})).await.0, 400, "the server's setting isn't the person's");
        assert_eq!(settings(2, json!({"volume": 11})).await.0, 400);
        assert_eq!(settings(2, Value::Null).await.1, json!({"values": {"volume": 8}}), "a refusal keeps nothing");
        assert_eq!(settings(9, Value::Null).await.0, 400);

        let store = |who: i64, view: &str, op: &str, key: Value, value: Value| {
            let d = d.clone();
            let body = json!({"person": who.to_string(), "view": view, "op": op, "key": key, "value": value});
            async move { page_call(&d, "POST", "/api/view/storage", body).await }
        };
        assert_eq!(store(2, "home", "get", json!("a"), Value::Null).await, (200, json!({})));
        assert_eq!(store(2, "home", "set", json!("a"), json!({"n": [1]})).await.0, 200);
        assert_eq!(store(2, "home", "set", json!("b"), Value::Null).await.0, 200);
        assert_eq!(store(2, "home", "get", json!("a"), Value::Null).await.1, json!({"value": {"n": [1]}}));
        assert_eq!(store(2, "home", "get", json!("b"), Value::Null).await.1, json!({"value": null}));
        assert_eq!(store(2, "home", "keys", Value::Null, Value::Null).await.1, json!({"keys": ["a", "b"]}));
        // Scoped to the person, and shared by the module's views.
        assert_eq!(store(3, "home", "get", json!("a"), Value::Null).await.1, json!({}));
        assert_eq!(store(2, "plain", "get", json!("a"), Value::Null).await.1, json!({"value": {"n": [1]}}));
        // Limits: the key, and 64 KB a value, which changes nothing when it is gone over.
        assert_eq!(store(2, "home", "set", json!(""), json!(1)).await.0, 400);
        assert_eq!(store(2, "home", "set", json!("k".repeat(129)), json!(1)).await.0, 400);
        assert_eq!(store(2, "home", "set", json!("k".repeat(128)), json!(1)).await.0, 200);
        let (status, v) = store(2, "home", "set", json!("big"), json!("x".repeat(64 * 1024))).await;
        assert_eq!((status, v["code"].as_str()), (413, Some("WM4021")), "{v}");
        assert_eq!(store(2, "home", "get", json!("big"), Value::Null).await.1, json!({}));
        // 17 values of 60 KiB come to 1,044,480 bytes: with the small ones, just under 1 MiB.
        for i in 0..17 {
            assert_eq!(store(2, "home", "set", json!(format!("big{i}")), json!("x".repeat(60 * 1024))).await.0, 200);
        }
        assert_eq!(store(2, "home", "set", json!("more"), json!("x".repeat(60 * 1024))).await.0, 413, "1 MiB in all");
        assert_eq!(store(2, "home", "remove", json!("big0"), Value::Null).await.0, 200);
        assert_eq!(store(2, "home", "set", json!("more"), json!("x".repeat(60 * 1024))).await.0, 200);
        assert_eq!(store(9, "home", "keys", Value::Null, Value::Null).await.0, 400);
        assert_eq!(store(2, "home", "wipe", Value::Null, Value::Null).await.0, 400);
    }

    #[test]
    fn the_kit_is_served_by_name_and_for_ever() {
        let files: &[(&str, &[u8])] = &[("hls.js", b"var a"), ("x.wasm", b"\0asm")];
        let r = kit_file(files, "hls.js");
        let h = r.headers();
        assert_eq!(r.status(), 200);
        assert_eq!(h[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
        assert_eq!(h[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(kit_file(files, "x.wasm").headers()[header::CONTENT_TYPE], "application/wasm");
        for no in ["nope.js", "../hls.js", "", "README.md", "hls.js/"] {
            assert_eq!(kit_file(files, no).status(), 404, "{no}");
        }
        assert!(kit::KIT.iter().all(|(n, _)| !n.contains('/') && !n.starts_with("README")), "only scripts are embedded");
    }

    #[tokio::test]
    async fn a_view_may_load_the_scripts_of_the_host_kit_and_no_others() {
        let (_t, d) = live().await;
        let a = ask(&d, "GET", "/view/v/home/index.html", &[]).await;
        let csp = a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned();
        let script = csp.split("; ").find(|p| p.starts_with("script-src")).unwrap();
        assert_eq!(script, "script-src http://127.0.0.1:1/view/v/home/ http://127.0.0.1:1/api/kit/ 'wasm-unsafe-eval'");
        // The kit is for a view, which has no cookie, and nothing in it is a secret.
        assert_eq!(ask(&d, "GET", "/api/kit/none.js", &[]).await.status(), 404);
        // A worker starts from the view's own files or a blob:.
        let worker = csp.split("; ").find(|p| p.starts_with("worker-src")).unwrap();
        assert_eq!(worker, "worker-src http://127.0.0.1:1/view/v/home/ blob:");
        // Binary answers are shown from blob: addresses.
        for part in ["img-src", "media-src"] {
            let p = csp.split("; ").find(|p| p.starts_with(part)).unwrap();
            assert!(p.split(' ').any(|x| x == "blob:"), "{part}: {p}");
        }
    }

    #[tokio::test]
    async fn an_open_editor_keeps_to_its_file() {
        let (_t, d) = door();
        let dir = d.studio.dir().unwrap();
        let manifest = std::fs::read_to_string(dir.join("witty.json")).unwrap();
        std::fs::write(dir.join("witty.json"), manifest.replace("\"screens.json\"", "\"screens.json\", \"ui/*.json\"")).unwrap();
        std::fs::create_dir(dir.join("ui")).unwrap();
        let screens = std::fs::read_to_string(dir.join("screens.json")).unwrap();
        std::fs::write(dir.join("ui/b c.json"), &screens).unwrap();
        let cookie = ("cookie", "witty-studio-1=c");
        let opens = async |uri: &str| {
            let a = ask(&d, "GET", uri, &[cookie]).await;
            let ok = a.status() == 200;
            let b = to_bytes(a.into_body(), 1 << 24).await.unwrap();
            ok.then(|| serde_json::from_slice::<Value>(&b).unwrap()["file"].as_str().unwrap().to_owned())
        };
        let at = "/screens/ui%2Fb%20c.json/api/open";
        assert_eq!(opens(at).await.as_deref(), Some("ui/b c.json"));
        // One that comes before it in the list.
        std::fs::write(dir.join("ui/a.json"), &screens).unwrap();
        assert_eq!(opens(at).await.as_deref(), Some("ui/b c.json"));
        for uri in ["/screens/secret.txt/api/open", "/screens/..%2Fhello%2Fscreens.json/api/open", "/screens/0/api/open"] {
            assert_eq!(opens(uri).await, None, "{uri}");
        }
        assert_eq!(ask(&d, "GET", at, &[]).await.status(), 401);
        assert_eq!(ask(&d, "PUT", "/screens/screens.json/api/file", &[cookie]).await.status(), 401, "a save needs this page's origin");
    }

    #[tokio::test]
    async fn a_new_module_has_nothing_wrong() {
        let (_t, d) = door();
        let s = d.studio.state();
        assert_eq!(s["problems"], json!([]));
        assert_eq!((&s["manifest"]["id"], &s["manifest"]["name"]), (&json!("hello"), &json!("A \"q\"")));
    }
}
