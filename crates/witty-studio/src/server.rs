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
}

type Shared = State<Arc<Door>>;

/// Starts the page on a port of this computer, or any free one for 0.
pub async fn serve(studio: Studio, port: u16) -> std::io::Result<Server> {
    let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let host = l.local_addr()?.to_string();
    let [key, cookie, views] = [(); 3].map(|()| witty_hostkit::secret());
    let url = format!("http://{host}/?key={key}");
    let app = router(Arc::new(Door { host, key, cookie, views, studio, editors: Mutex::default() }));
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
        .route("/api/job", post(job))
        .route("/api/event", post(event))
        .route("/api/settings", put(settings))
        .route("/api/test", post(test))
        .route("/api/pack", post(package))
        .route("/screens/{file}/", any(screens))
        .route("/screens/{file}/{*rest}", any(screens))
        .layer(middleware::from_fn_with_state(door.clone(), admit));
    own.route("/view/{key}/{name}/{*file}", get(view)).layer(middleware::from_fn_with_state(door.clone(), here)).with_state(door)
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
    person: i64,
    /// An operationId, with what goes in its path and query; or a method and a path.
    operation: String,
    path: Value,
    query: BTreeMap<String, Value>,
    method: String,
    body: Value,
}

impl Default for Call {
    fn default() -> Self {
        Self { person: 1, operation: String::new(), path: Value::Null, query: BTreeMap::new(), method: String::new(), body: Value::Null }
    }
}

fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

async fn call(State(d): Shared, Json(c): Json<Call>) -> Answer {
    let h = running(&d)?;
    let (method, mut uri) = if c.operation.is_empty() {
        (c.method, plain(&c.path))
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
    let body = if c.body.is_null() { Body::empty() } else { Body::from(c.body.to_string()) };
    let r = axum::http::Request::builder().method(method.as_str()).uri(uri).header(header::CONTENT_TYPE, "application/json").body(body);
    let person = witty_host::people().into_iter().find(|p| p.id == c.person);
    let a = h.request(person.as_ref(), r.map_err(|e| Problem::mismatch(e.to_string()))?).await?;
    let status = a.status().as_u16();
    let kind = a.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    let b = to_bytes(a.into_body(), witty_api::rt::MAX_BODY).await.map_err(|e| Problem::unreachable(e.to_string()))?;
    let body = serde_json::from_slice(&b).unwrap_or_else(|_| match std::str::from_utf8(&b) {
        Ok("") => Value::Null,
        Ok(s) => s.into(),
        Err(_) => format!("{} bytes", b.len()).into(),
    });
    Ok(Json(json!({"status": status, "type": kind, "body": body})))
}

#[derive(Deserialize)]
struct Job {
    id: String,
}

async fn job(State(d): Shared, Json(j): Json<Job>) -> Answer {
    let r = running(&d)?.run_job(&j.id, witty_api::module::JobRunWhy::default()).await?;
    Ok(Json(json!(r)))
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
    let csp = format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} 'wasm-unsafe-eval'; style-src {own} 'unsafe-inline'; img-src {own} data: blob:; font-src {own}; media-src {own} blob:; worker-src blob:; frame-ancestors http://{}",
        d.host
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
        (d, Arc::new(Door { host: s("127.0.0.1:1"), key: s("k"), cookie: s("c"), views: s("v"), studio, editors: Mutex::default() }))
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
