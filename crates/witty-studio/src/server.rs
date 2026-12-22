// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page, and what it asks for. It listens on this computer only, and answers only a browser
//! that was given the one-time address: other sites open in that browser can't reach it.

use crate::{News, Studio};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{Method, StatusCode, header},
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
use witty_manifest::release::{Channel, Release};
use witty_viewhost::ViewHost;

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
    studio: Studio,
    /// The module's views: their files, the bridge and the addresses they open. What views keep
    /// with `storage` is kept in memory, and is gone when Studio stops.
    views: ViewHost,
    /// The screen editor of each file opened so far, so each file is watched once.
    editors: Mutex<BTreeMap<PathBuf, Router>>,
}

/// Where the views are: the module Studio has open, and the host it runs on.
struct Module(Studio);

impl witty_viewhost::Source for Module {
    fn host(&self) -> Option<witty_host::WittyHost> {
        self.0.host()
    }

    fn module(&self) -> Option<(PathBuf, witty_manifest::Manifest)> {
        let p = witty_engine::project::check(&self.0.dir()?).0?;
        Some((p.dir, p.manifest))
    }
}

impl Door {
    fn new(host: String, key: String, cookie: String, views: String, studio: Studio) -> Self {
        let source = Arc::new(Module(studio.clone()));
        let views = ViewHost::new(source, witty_viewhost::Options { host: host.clone(), key: views });
        Self { host, key, cookie, studio, views, editors: Mutex::default() }
    }
}

type Shared = State<Arc<Door>>;

/// Starts the page on a port of this computer, or any free one for 0.
pub async fn serve(studio: Studio, port: u16) -> std::io::Result<Server> {
    let l = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
    let host = l.local_addr()?.to_string();
    let [key, cookie, views] = [(); 3].map(|()| witty_hostkit::secret());
    let url = format!("http://{host}/?key={key}");
    let app = router(Arc::new(Door::new(host, key, cookie, views, studio)));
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
        .route("/api/job", post(job))
        .route("/api/run-check", post(run_check))
        .route("/api/event", post(event))
        .route("/api/settings", put(settings))
        .route("/api/settings/me", put(my_settings))
        .route("/api/test", post(test))
        .route("/api/pack", get(package_version).post(package))
        .route("/screens/{file}/", any(screens))
        .route("/screens/{file}/{*rest}", any(screens))
        .with_state(door.clone())
        // The page relays what its views ask: the view host's bridge, behind the page's cookie.
        .merge(door.views.bridge())
        .layer(middleware::from_fn_with_state(door.clone(), admit));
    // A view has no cookie, so the addresses it opens hold a ticket that is good for that one only.
    door.views.here(own.merge(door.views.open()))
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
    s["views"] = json!(d.views.views());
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

async fn test(State(d): Shared) -> Answer {
    Ok(Json(json!(d.studio.test().await?)))
}

/// What to package: the version in witty.json, or today's testing or nightly build of a number.
#[derive(Clone, Copy, Default, Deserialize)]
struct Build {
    channel: Option<Channel>,
    build: Option<u32>,
}

impl Build {
    fn dated(self) -> Option<pack::Dated> {
        self.channel.map(|channel| pack::Dated { channel, date: pack::today(), build: self.build.unwrap_or(1) })
    }
}

/// The version a package would have, before it is made.
async fn package_version(State(d): Shared, Query(b): Query<Build>) -> Answer {
    let dir = d.studio.dir().ok_or_else(|| Problem::mismatch("no module is open"))?;
    let m = witty_manifest::parse(&std::fs::read_to_string(dir.join(witty_manifest::FILE))?)?;
    let (release, line) = match b.dated() {
        Some(b) => pack::dated(&m.version, &b).map(|(r, l)| (r, Some(l.to_string())))?,
        None => (m.version.parse::<Release>().map_err(Problem::mismatch)?, m.said_line().map(str::to_owned)),
    };
    let channel = release.channel();
    let page =
        json!({"version": release, "shown": release.shown(), "channel": channel.name(), "inProgress": release.in_progress(), "line": line});
    Ok(Json(page))
}

async fn package(State(d): Shared, Json(b): Json<Build>) -> Answer {
    let dir = d.studio.dir().ok_or_else(|| Problem::mismatch("no module is open"))?;
    let made = tokio::task::spawn_blocking(move || {
        let p = witty_engine::project::open(&dir)?;
        pack::pack(&p, Platform::here(), b.dated().as_ref(), &mut |_| {})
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use serde_json::Value;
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
        (d, Arc::new(Door::new(s("127.0.0.1:1"), s("k"), s("c"), s("v"), studio)))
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
        (d, Arc::new(Door::new(s("127.0.0.1:1"), s("k"), s("c"), s("v"), studio)))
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

    #[tokio::test]
    async fn the_page_relays_its_views_behind_its_cookie() {
        let (_t, d) = live().await;
        let cookie = ("cookie", "witty-studio-1=c");
        let origin = ("origin", "http://127.0.0.1:1");
        // The bridge is the page's: its cookie and its origin, as the page's own calls.
        assert_eq!(ask(&d, "POST", "/api/view/storage", &[origin]).await.status(), 401);
        assert_eq!(ask(&d, "POST", "/api/view/storage", &[cookie]).await.status(), 401);
        let (status, v) = page_call(&d, "POST", "/api/view/storage", serde_json::json!({"person": "2", "op": "keys"})).await;
        assert_eq!((status, v), (200, serde_json::json!({"keys": []})));
        // A view's files need no cookie, only the key in their address, and the state says where they are.
        assert_eq!(ask(&d, "GET", "/view/v/home/index.html", &[]).await.status(), 200);
        assert_eq!(ask(&d, "GET", "/view/v/home/index.html", &[("host", "evil.example.com")]).await.status(), 421);
        assert_eq!(page_call(&d, "GET", "/api/state", Value::Null).await.1["views"], "/view/v/");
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
    async fn the_page_says_which_version_a_package_gets() {
        let (_t, d) = door();
        let version = async |q: &str| page_call(&d, "GET", &format!("/api/pack{q}"), Value::Null).await;
        let own = d.studio.state()["manifest"]["version"].as_str().unwrap().to_owned();
        let (status, v) = version("").await;
        assert_eq!((status, &v["version"], &v["inProgress"], &v["line"]), (200, &json!(own), &json!(false), &Value::Null));
        let (status, v) = version("?channel=nightly&build=4").await;
        assert_eq!((status, &v["channel"], &v["inProgress"]), (200, &json!("Nightly"), &json!(true)));
        assert!(v["version"].as_str().unwrap().ends_with("-nightly.4") && own.starts_with(v["line"].as_str().unwrap()), "{v}");
        assert!(v["shown"].as_str().unwrap().starts_with("Nightly 20"), "{v}");
        assert_eq!(version("?channel=testing").await.1["shown"].as_str().unwrap().rsplit('.').next(), Some("1"));
        assert_eq!(version("?channel=testing&build=0").await.0, 422);
        assert_eq!(version("?channel=stable&build=1").await.0, 422, "a release has a number");
        assert_eq!(version("?channel=weekly").await.0, 400);
    }

    #[tokio::test]
    async fn a_new_module_has_nothing_wrong() {
        let (_t, d) = door();
        let s = d.studio.state();
        let wrong: Vec<_> = s["problems"].as_array().unwrap().iter().filter(|p| p["severity"] != "info").collect();
        assert!(wrong.is_empty(), "a note may be there, such as that it is unfinished: {wrong:?}");
        assert_eq!((&s["manifest"]["id"], &s["manifest"]["name"]), (&json!("hello"), &json!("A \"q\"")));
    }
}
