// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Hosts a module's views on a [`WittyHost`]: the files of each view, served with the policy that
//! keeps it in its sandbox; the bridge, which answers what a view asks of the host (`call`,
//! `settings`, `storage`, `image`, `socket`, `media` and the reader's calls) for the person
//! looking; and the ticketed, signed addresses those answers give, which a view opens without a
//! cookie. WittyStudio and `witty app` both use it.
//!
//! A view runs in a frame with no origin of its own, and the page around it passes on what the
//! view asks with `postMessage`. That page posts to the [bridge](ViewHost::bridge); the view
//! itself reaches only the [open](ViewHost::open) addresses. An app embeds the whole with
//! [`router`].

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, Query, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use witty_api::{Problem, module::Person};
use witty_host::WittyHost;
use witty_manifest::Manifest;
use witty_manifest::parental::Part;

/// The scripts of the host kit (`kit/view/`), embedded when this is built.
mod kit {
    include!(concat!(env!("OUT_DIR"), "/kit.rs"));
}

/// Where a view host finds the module: the host it runs on, and the folder and manifest its
/// views are served from. Asked at each request, so a host that is started again, or a manifest
/// that changes, is seen at once.
pub trait Source: Send + Sync + 'static {
    /// The running host, if the module runs.
    fn host(&self) -> Option<WittyHost>;
    /// The module's folder, and its manifest, whose `views` say where each view's files are.
    fn module(&self) -> Option<(PathBuf, Manifest)>;
}

impl Source for WittyHost {
    fn host(&self) -> Option<WittyHost> {
        Some(self.clone())
    }

    fn module(&self) -> Option<(PathBuf, Manifest)> {
        Some((self.dir().to_owned(), self.manifest().clone()))
    }
}

/// Where the view host is reached, and the secret of its views' addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// The name and port it is reached at, such as `127.0.0.1:1234`. A request sent to another name
    /// is refused, as one is when a site points its own name at this computer, and every address
    /// it makes is under this one.
    pub host: String,
    /// In the address of every view, which can't have a cookie: only a request that has it gets a
    /// view's files. A secret: make it with a random generator, such as `witty_hostkit::secret()`.
    pub key: String,
}

/// What views keep: by person and module, then by key.
type Kept = BTreeMap<(String, String), BTreeMap<String, Value>>;

struct Shared {
    source: Arc<dyn Source>,
    o: Options,
    /// What views keep with `storage`, by person and module (every view of the module shares it).
    storage: Mutex<Kept>,
    /// The file it is written to after each change. Without one it is gone when the view host is.
    file: Option<PathBuf>,
}

/// What one person's views of one module keep, as the file holds it.
#[derive(serde::Serialize, Deserialize)]
struct KeptRow {
    person: String,
    module: String,
    values: BTreeMap<String, Value>,
}

/// Writes what views keep: whole, beside the old file first, so a crash leaves one or the other.
fn keep(file: &std::path::Path, kept: &Kept) -> Result<(), Problem> {
    let row = |((person, module), values): (&(String, String), &BTreeMap<String, Value>)| KeptRow {
        person: person.clone(),
        module: module.clone(),
        values: values.clone(),
    };
    let rows: Vec<KeptRow> = kept.iter().map(row).collect();
    let new = file.with_extension("new");
    std::fs::write(&new, serde_json::to_vec(&rows).unwrap_or_default())
        .and_then(|()| std::fs::rename(&new, file))
        .map_err(|e| Problem::new(500, "WM3004", "Something went wrong", format!("what the view keeps can't be written: {e}")))
}

type Shares = State<Arc<Shared>>;

type Answer = Result<Json<Value>, Problem>;

/// The views of a module on one host. Clones are the same one.
#[derive(Clone)]
pub struct ViewHost(Arc<Shared>);

impl std::fmt::Debug for ViewHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewHost").field("host", &self.0.o.host).finish_non_exhaustive()
    }
}

impl ViewHost {
    /// A view host for the module `source` finds.
    pub fn new(source: Arc<dyn Source>, o: Options) -> Self {
        Self(Arc::new(Shared { source, o, storage: Mutex::default(), file: None }))
    }

    /// Like [`new`](Self::new), but what views keep with `storage` is in this file, and is there again
    /// the next time. A file that isn't there yet, or can't be read, is nothing kept.
    pub fn kept(source: Arc<dyn Source>, o: Options, file: impl Into<PathBuf>) -> Self {
        let file = file.into();
        let rows: Vec<KeptRow> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let kept: Kept = rows.into_iter().map(|r| ((r.person, r.module), r.values)).collect();
        Self(Arc::new(Shared { source, o, storage: Mutex::new(kept), file: Some(file) }))
    }

    /// Where each view's files are: `/view/<key>/`, then the view's name and its file.
    pub fn views(&self) -> String {
        format!("/view/{}/", self.0.o.key)
    }

    /// Where a person's views are served from: the address a view guarded by a parental switch
    /// needs. `None` when the view is off for them, or there is no such person or view.
    pub fn view_address(&self, person: &str, view: &str) -> Option<String> {
        let host = self.0.source.host()?;
        let person = person_of(&host, person).ok()?;
        host.manifest().views.contains_key(view).then_some(())?;
        host.may_open(&person, view).ok()?;
        Some(format!("/view/{}~{}/{view}/", self.0.o.key, person.id))
    }

    /// The bridge: what the page around a view posts the view's calls to, for a person it names.
    /// It has no guard of its own, as the page's own calls have whatever guard the page has: put
    /// that guard on it, as WittyStudio puts its cookie, and [`router`] the page's origin.
    ///
    /// - `POST /api/call` and `/api/call/raw`: one of the module's routes, as a person;
    /// - `GET /api/save`: one of the module's GET routes, as a file to download;
    /// - `POST /api/view/settings` and `/api/view/storage`: the person's settings and storage;
    /// - `POST /api/image`, `/api/socket` and `/api/media`: addresses of a picture, a socket and media;
    /// - `POST /api/reader/open` and `/api/reader`: a reader view's book and its calls.
    pub fn bridge(&self) -> Router {
        Router::new()
            .route("/api/call", post(call))
            .route("/api/call/raw", post(call_raw))
            .route("/api/save", get(save))
            .route("/api/view/settings", post(view_settings))
            .route("/api/view/storage", post(view_storage))
            .route("/api/view/share", post(view_share))
            .route("/api/view/play", post(view_play))
            .route("/api/image", post(image))
            .route("/api/socket", post(socket_url))
            .route("/api/media", post(media_url))
            .route("/api/reader/open", post(reader_open))
            .route("/api/reader", post(reader))
            .with_state(self.0.clone())
    }

    /// What a view reaches by itself, with no cookie: its own files (with the key in the address),
    /// the host kit's scripts, and the addresses the bridge made, each with a ticket for it alone.
    pub fn open(&self) -> Router {
        Router::new()
            .route("/api/items/{id}/image", get(picture))
            .route("/api/items/{id}/motion", get(motion))
            .route("/api/socket/{operation}", get(socket))
            .route("/api/media/{operation}", get(media))
            .route("/api/reader/{id}/file", get(reader_file))
            .route("/api/reader/{id}/page/{n}", get(reader_page))
            .route("/api/reader/{id}/chapter", get(reader_chapter))
            .route("/api/kit/{file}", get(kit_script))
            .route("/view/{key}/{name}/{*file}", get(view))
            .with_state(self.0.clone())
    }

    /// Refuses a request that was sent to another name than [`Options::host`] with 421, as one is
    /// when a site points its own name at this computer. Put it on every route of the server.
    pub fn here<S: Clone + Send + Sync + 'static>(&self, r: Router<S>) -> Router<S> {
        r.layer(middleware::from_fn_with_state(self.0.clone(), here))
    }
}

/// Everything an app needs to show the views of the module on `host`, served at [`Options::host`]:
/// the [bridge](ViewHost::bridge), which answers only the app's own page (a call that a page of
/// another site sends says so, and is refused with 401), the views' files and the addresses they
/// open. A request sent to another name is 421. The app's page (`/`) is the app's own: merge it in.
pub fn router(host: WittyHost, o: Options) -> Router {
    let v = ViewHost::new(Arc::new(host), o);
    let bridge = v.bridge().layer(middleware::from_fn_with_state(v.0.clone(), own_page));
    v.here(bridge.merge(v.open()))
}

/// Refuses a request that was sent to another name, as one is when a site points its own name at
/// this computer.
async fn here(State(d): Shares, r: Request, next: Next) -> Response {
    if r.headers().get(header::HOST).is_none_or(|h| h.as_bytes() != d.o.host.as_bytes()) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    next.run(r).await
}

/// Lets in only the calls of the page served at the host's own address: a browser says where a
/// page that calls came from, and the page of another site isn't this one.
async fn own_page(State(d): Shares, r: Request, next: Next) -> Response {
    let ours = r.method() == Method::GET || r.headers().get(header::ORIGIN).is_some_and(|o| *o == *format!("http://{}", d.o.host));
    if !ours {
        return (StatusCode::UNAUTHORIZED, "Only the app's own page may ask this.").into_response();
    }
    next.run(r).await
}

fn running(d: &Shared) -> Result<WittyHost, Problem> {
    let h = d.source.host().ok_or_else(|| Problem::new(409, "WM5004", "The module is off", "start it first"))?;
    // The one address that is let in ([`here`]), so it is how the device got here.
    if let Some((name, port)) = d.o.host.rsplit_once(':').and_then(|(n, p)| Some((n, p.parse().ok()?))) {
        h.set_reached(Some((name.trim_start_matches('[').trim_end_matches(']'), port)))?;
    }
    Ok(h)
}

fn base(d: &Shared) -> String {
    format!("http://{}", d.o.host)
}

/// A person of the host, by id.
fn person_of(h: &WittyHost, id: &str) -> Result<Person, Problem> {
    h.people().into_iter().find(|x| x.id == id).ok_or_else(|| Problem::mismatch(format!("there is no person {id}")))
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

/// The password the app asked the person for, in the headers a route takes it in. It comes only from the
/// app's own page: a view's call has no headers.
fn password(from: &header::HeaderMap, r: &mut axum::http::Request<Body>) {
    for k in [witty_host::CONFIRM_PASSWORD, witty_host::CONFIRM_CODE] {
        if let Some(v) = from.get(k) {
            r.headers_mut().insert(k, v.clone());
        }
    }
}

async fn call(State(d): Shares, headers: header::HeaderMap, Json(c): Json<Call>) -> Result<Response, Problem> {
    let h = running(&d)?;
    let (method, uri) = address(&h, &c)?;
    let body = if c.body.is_null() { Body::empty() } else { Body::from(c.body.to_string()) };
    let r = axum::http::Request::builder().method(method.as_str()).uri(uri).header(header::CONTENT_TYPE, "application/json").body(body);
    let mut r = r.map_err(|e| Problem::mismatch(e.to_string()))?;
    password(&headers, &mut r);
    answer(&h, &c.person, r).await
}

/// What the bridge's `call` sends when its body is bytes: the body is the request's, streamed as
/// it comes, and the rest is in the address, as JSON.
async fn call_raw(
    State(d): Shares,
    Query(q): Query<BTreeMap<String, String>>,
    headers: header::HeaderMap,
    body: Body,
) -> Result<Response, Problem> {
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
    let mut r = r.map_err(|e| Problem::mismatch(e.to_string()))?;
    password(&headers, &mut r);
    answer(&h, &c.person, r).await
}

/// The method and address of a call: of an operation, with its path and query filled in.
fn address(h: &WittyHost, c: &Call) -> Result<(String, String), Problem> {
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
async fn answer(h: &WittyHost, person: &str, r: axum::http::Request<Body>) -> Result<Response, Problem> {
    let person = h.people().into_iter().find(|p| p.id == person);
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
    person: String,
    operation: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    query: Option<String>,
    name: String,
}

async fn save(State(d): Shares, Query(s): Query<Save>, h: HeaderMap) -> Result<Response, Problem> {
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
        return Err(Problem::mismatch(format!("{} isn't a GET route", c.operation)));
    }
    let mut r = axum::http::Request::builder().method("GET").uri(uri);
    if let Some(range) = h.get(header::RANGE) {
        r = r.header(header::RANGE, range);
    }
    let person = host.people().into_iter().find(|p| p.id == c.person);
    let a = host.request(person.as_ref(), r.body(Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?).await?;
    let name: String = s.name.chars().filter(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '/')).collect();
    let mut out = streamed(a);
    if let Ok(v) = header::HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        out.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(out)
}

#[derive(Deserialize)]
struct ViewSettings {
    person: String,
    values: Option<BTreeMap<String, Value>>,
}

/// A view's `settings.get` and `settings.save`: what a person has set for themselves, and saving it
/// as the module's own putMySettings would, which refuses any key that isn't theirs.
async fn view_settings(State(d): Shares, Json(s): Json<ViewSettings>) -> Answer {
    let h = running(&d)?;
    let person = person_of(&h, &s.person)?;
    if let Some(values) = s.values {
        h.set_person_settings(&person.id, values)?;
    }
    Ok(Json(json!({ "values": h.person_settings(&person.id) })))
}

#[derive(Deserialize)]
struct ShareAsked {
    person: String,
    items: Vec<String>,
}

/// The items a view's `share` asked for, for the page's share dialog: only if the person may see them all.
async fn view_share(State(d): Shares, Json(s): Json<ShareAsked>) -> Answer {
    let h = running(&d)?;
    let person = person_of(&h, &s.person)?;
    Ok(Json(json!({ "items": h.shareable(&person, &s.items)? })))
}

#[derive(Deserialize)]
struct PlayKey {
    person: String,
    key: String,
    at: Option<f64>,
}

/// What a view's `play` with a `key` of the module's own is: the module says it (`playOpen`), and the page
/// shows it. The page has no player, so the play ends at once.
async fn view_play(State(d): Shares, Json(p): Json<PlayKey>) -> Answer {
    let h = running(&d)?;
    let person = person_of(&h, &p.person)?;
    let what = witty_api::module::PlayRef { key: Some(p.key), ..Default::default() };
    let opened = h.open_play(&person, &what, p.at).await?;
    h.stop_play(&opened.session);
    Ok(Json(json!({ "at": opened.at, "playing": opened.playing })))
}

#[derive(Deserialize)]
struct Keep {
    person: String,
    op: String,
    key: Option<String>,
    value: Option<Value>,
}

/// A view's `storage`, for a person and this module, which all its views share.
async fn view_storage(State(d): Shares, Json(k): Json<Keep>) -> Answer {
    let h = running(&d)?;
    person_of(&h, &k.person)?;
    let module = h.manifest().id.clone();
    let key = || match k.key.as_deref() {
        Some(key) if (1..=128).contains(&key.chars().count()) => Ok(key.to_owned()),
        _ => Err(Problem::mismatch("key is 1 to 128 characters")),
    };
    let mut all = d.storage.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mine = all.entry((k.person.clone(), module)).or_default();
    let answer = match k.op.as_str() {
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
        op => return Err(Problem::mismatch(format!("there is no storage call {op:?}"))),
    };
    if let Some(file) = d.file.as_ref().filter(|_| matches!(k.op.as_str(), "set" | "remove")) {
        keep(file, &all)?;
    }
    Ok(Json(answer))
}

#[derive(Deserialize)]
struct Picture {
    person: String,
    item: String,
    kind: Option<String>,
    width: Option<i64>,
}

/// What a view's `image` asks for: an address that shows the item's picture, for that person.
async fn image(State(d): Shares, Json(p): Json<Picture>) -> Answer {
    let host = running(&d)?;
    let person = person_of(&host, &p.person)?;
    let url = match p.kind.as_deref() {
        // The clip has no width, so it is ignored.
        Some("motion") => host.motion_url(&base(&d), &person, &p.item)?,
        kind => host.image_url(&base(&d), &person, &p.item, kind.unwrap_or("poster"), p.width)?,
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

fn wanted(s: Socket) -> witty_host::SocketWanted {
    let text = |m: BTreeMap<String, Value>| m.into_iter().map(|(k, v)| (k, plain(&v))).collect();
    witty_host::SocketWanted { view: s.view, operation: s.operation, path: text(s.path), query: text(s.query) }
}

/// What a view's `socket` asks for: an address to open a WebSocket to one of the module's routes.
async fn socket_url(State(d): Shares, Json(s): Json<Socket>) -> Answer {
    let host = running(&d)?;
    let person = person_of(&host, &s.person)?;
    let url = host.socket_url(&base(&d), &person, &wanted(s))?;
    Ok(Json(json!({ "url": url })))
}

/// What a view's `media` asks for: a route of the module, or a stream it started.
#[derive(Deserialize)]
#[serde(untagged)]
enum Media {
    Stream { person: String, view: String, stream: String },
    Route(Socket),
}

/// Answers a view's `media` with an address to play from.
async fn media_url(State(d): Shares, Json(m): Json<Media>) -> Answer {
    let host = running(&d)?;
    let url = match m {
        Media::Stream { person, view, stream } => host.stream_url(&base(&d), &person_of(&host, &person)?, &view, &stream)?,
        Media::Route(s) => {
            let person = person_of(&host, &s.person)?;
            host.media_url(&base(&d), &person, &wanted(s))?
        }
    };
    Ok(Json(json!({ "url": url })))
}

/// A view's media: the module's route, streamed with the request's Range. The address's ticket is
/// what lets a view in, as for its pictures.
async fn media(State(d): Shares, Path(operation): Path<String>, Query(q): Query<BTreeMap<String, String>>, h: HeaderMap) -> Response {
    let host = match running(&d) {
        Ok(h) => h,
        Err(p) => return p.into_response(),
    };
    match host.serve_media(ticket(&q), &operation, None, &h).await {
        Ok(a) => a,
        Err(p) => p.into_response(),
    }
}

/// A view's WebSocket. A view has no cookie, so the address's ticket is what lets it in. A page of
/// another site may not open it: the browser says where the page came from, and a view says
/// `null`.
async fn socket(
    State(d): Shares,
    Path(operation): Path<String>,
    Query(q): Query<BTreeMap<String, String>>,
    h: HeaderMap,
    ws: Result<axum::extract::ws::WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let origin = h.get(header::ORIGIN).and_then(|o| o.to_str().ok());
    if origin.is_some_and(|o| o != "null" && o != base(&d)) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(ws) = ws else { return StatusCode::BAD_REQUEST.into_response() };
    let host = match running(&d) {
        Ok(h) => h,
        Err(p) => return p.into_response(),
    };
    host.accept_socket(ws, &operation, ticket(&q), None).await
}

/// A picture, for whoever holds its ticket.
async fn picture(State(d): Shares, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let found = d.source.host().and_then(|h| h.picture(&id, ticket(&q)).ok());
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
async fn motion(State(d): Shares, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let found = d.source.host().and_then(|h| h.motion(&id, ticket(&q)).ok());
    let Some((kind, bytes)) = found else { return StatusCode::NOT_FOUND.into_response() };
    let h = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=60"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
    ];
    (h, bytes).into_response()
}

#[derive(Deserialize)]
struct OpenReader {
    person: String,
    view: String,
    item: String,
}

/// What a reader view is given when the page opens it for an item: the params of its `hello`.
async fn reader_open(State(d): Shares, Json(o): Json<OpenReader>) -> Answer {
    let host = running(&d)?;
    let person = person_of(&host, &o.person)?;
    host.may_open(&person, &o.view)?;
    Ok(Json(host.reader_open(&person, &o.view, &o.item)?))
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
async fn reader(State(d): Shares, Json(c): Json<ReaderCall>) -> Answer {
    let host = running(&d)?;
    let params = if c.params.is_null() { json!({}) } else { c.params };
    let person = person_of(&host, &c.person)?;
    host.may_open(&person, &c.view)?;
    Ok(Json(host.reader_ask(&base(&d), &person, &c.view, c.item.as_deref(), &c.method, params).await?))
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
async fn reader_file(State(d): Shares, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>, h: HeaderMap) -> Response {
    let Some(host) = d.source.host() else { return StatusCode::NOT_FOUND.into_response() };
    match host.reader_disk_file(&id, ticket(&q)) {
        // A person's own file, which may be long: a piece at a time.
        Ok(Some(file)) => match witty_host::serve_file(&file, &h).await {
            Ok(mut r) => {
                let kind = if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
                    "application/pdf"
                } else {
                    "application/octet-stream"
                };
                r.headers_mut().extend(reader_headers(kind));
                r
            }
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
        Ok(None) => match host.reader_file(&id, ticket(&q)) {
            Ok((kind, bytes)) => ranged(kind, bytes, &h),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        },
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A page of a comic, for whoever holds its ticket.
async fn reader_page(State(d): Shares, Path((id, n)): Path<(String, usize)>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let Some(host) = d.source.host() else { return StatusCode::NOT_FOUND.into_response() };
    match host.reader_page(&id, n, ticket(&q)).await {
        Ok((kind, bytes)) => (reader_headers(&kind), bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A chapter of an EPUB, sanitised, for whoever holds its ticket.
async fn reader_chapter(State(d): Shares, Path(id): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
    let path = q.get("path").map_or("", String::as_str);
    let Some(host) = d.source.host() else { return StatusCode::NOT_FOUND.into_response() };
    match host.reader_chapter(&id, path, ticket(&q)).await {
        Ok((kind, bytes)) => (reader_headers(&kind), bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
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

/// The policy a view's files are served with: a sandbox with scripts, its own files (to fetch too), the host
/// kit's scripts, the pictures and media of the host, the outside hosts the view's manifest lists
/// for pictures, the module's sockets, and for a reader view the readers' addresses.
fn policy(host: &str, key: &str, name: &str, m: &Manifest, images: &[String]) -> String {
    let own = format!("http://{host}/view/{key}/{name}/");
    // The pictures of the library, and the outside hosts the view's manifest lists.
    let pictures = format!("http://{host}/api/items/");
    let media = format!("http://{host}/api/media/");
    // The vetted scripts every host serves to views.
    let kit = format!("http://{host}/api/kit/");
    let outside: String = images.iter().map(|h| format!(" {h}")).collect();
    // A reader view also gets the book: its pages as pictures, and its file and chapters to read.
    // The addresses can't be named one by one (a view is loaded before it opens a book), so it is
    // the folder of readers' addresses, which only a ticket made for one book and one page, chapter
    // or file opens.
    let reads = m.extends.readers.iter().any(|r| r.view == name);
    let readers = format!("http://{host}/api/reader/");
    let (book_images, book_connect) = if reads { (format!(" {readers}"), format!(" {readers}")) } else { Default::default() };
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} {kit} 'wasm-unsafe-eval'; style-src {own} 'unsafe-inline'; img-src {own} {pictures} {media}{book_images}{outside} data: blob:; font-src {own}; media-src {own} {pictures} {media} blob:; connect-src {own} ws://{host}/api/socket/{book_connect}; worker-src {own} blob:; frame-ancestors http://{host}"
    )
}

/// A file of a view. The view runs in a frame with no origin of its own, so it has no cookie: the
/// key in the address is what lets it in, and it can reach nothing but its own files.
async fn view(State(d): Shares, Path((key, name, file)): Path<(String, String, String)>) -> Response {
    let none = || StatusCode::NOT_FOUND.into_response();
    // The key, and after a `~` who the address was made for.
    let (secret, person) = key.split_once('~').map_or((key.as_str(), None), |(k, p)| (k, Some(p)));
    let Some((dir, m)) = d.source.module().filter(|_| secret == d.o.key) else { return none() };
    // A guarded view is served only at a person's own address, and only while it is on for them.
    if m.views.get(&name).is_some_and(|v| !v.parental.is_empty())
        || d.source.host().is_some_and(|h| !h.guards().of(Part::View, &name).is_empty())
    {
        let may = || d.source.host().zip(person).is_some_and(|(h, p)| person_of(&h, p).is_ok_and(|p| h.may_open(&p, &name).is_ok()));
        if !may() {
            return none();
        }
    }
    let Some(root) = m.views.get(&name).and_then(|v| dir.join(&v.root).canonicalize().ok()) else { return none() };
    let Some(path) = root.join(&file).canonicalize().ok().filter(|f| f.starts_with(&root) && f.is_file()) else { return none() };
    let Ok(bytes) = std::fs::read(&path) else { return none() };
    // A module that is off has no settings to look at, so only what its manifest lists.
    let images = d.source.host().map_or_else(|| m.views[&name].images.clone(), |h| h.view_images(&name));
    let csp = policy(&d.o.host, &key, &name, &m, &images);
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
mod tests;
