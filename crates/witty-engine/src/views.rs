// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opens each view of a module once in a browser, as an app does, and says what went wrong as it came up.
//!
//! The browser is one the computer has: it runs headless and muted, with a profile that is thrown away,
//! and reaches nothing but the host. It is spoken to over its DevTools protocol.

use axum::{
    Router,
    http::{StatusCode, header},
    response::{Html, IntoResponse},
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    net::{TcpListener, TcpStream},
    process::{Child, Command},
};
use tokio_tungstenite::{WebSocketStream, client_async, tungstenite::Message};
use witty_host::WittyHost;

/// All of a module's views together: `witty test` has a minute for the module.
const ALL: Duration = Duration::from_secs(40);
/// One view, until it has loaded.
const LOAD: Duration = Duration::from_secs(10);
/// How long nothing may happen before a view that loaded counts as up.
const QUIET: Duration = Duration::from_millis(600);
/// A view that never gets quiet, such as one with a stream, is up this long after it loaded.
const BUSY: Duration = Duration::from_secs(4);
/// How many are open at once.
const TABS: usize = 4;
/// How long the browser may take to start.
const START: Duration = Duration::from_secs(15);

/// How the views came up.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Loaded {
    /// There is no browser on this computer, and why that is thought.
    NoBrowser(String),
    /// What went wrong, each with its view. Nothing: they all came up.
    Views(Vec<String>),
}

/// The browser of this computer: what `CHROME` says, or a Chrome, Chromium or Edge where they are put.
fn browser() -> Result<PathBuf, String> {
    if let Some(said) = std::env::var_os("CHROME").filter(|c| !c.is_empty()) {
        let p = PathBuf::from(said);
        return if p.is_file() { Ok(p) } else { Err(format!("CHROME says {}, and it isn't there", p.display())) };
    }
    let mut places = vec![];
    if cfg!(target_os = "macos") {
        for a in ["Google Chrome", "Chromium", "Microsoft Edge"] {
            places.push(PathBuf::from(format!("/Applications/{a}.app/Contents/MacOS/{a}")));
        }
    } else if cfg!(windows) {
        for root in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os) {
            for p in ["Google/Chrome/Application/chrome.exe", "Chromium/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe"] {
                places.push(PathBuf::from(&root).join(p));
            }
        }
    } else {
        for dir in std::env::var_os("PATH").iter().flat_map(std::env::split_paths) {
            for p in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome", "microsoft-edge"] {
                places.push(dir.join(p));
            }
        }
    }
    places.into_iter().find(|p| p.is_file()).ok_or_else(|| "there is no Chrome, Chromium or Edge here, and CHROME names none".into())
}

/// Loads each view of the module once, for the person with this id.
pub(crate) async fn load(h: &WittyHost, person: &str) -> Loaded {
    let program = match browser() {
        Ok(p) => p,
        Err(why) => return Loaded::NoBrowser(why),
    };
    match open_all(h, person, &program).await {
        Ok(found) => Loaded::Views(found),
        Err(why) => Loaded::Views(vec![format!("{}: {why}", program.display())]),
    }
}

/// The page around each view, and the app's side of the bridge.
fn pages(h: &WittyHost, person: &str, base: &str, key: &str) -> Router {
    let m = h.manifest().clone();
    let name = h.people().into_iter().find(|p| p.id == person).map(|p| p.name).unwrap_or_default();
    let mut pages = BTreeMap::new();
    for view in m.views.keys() {
        // A reader is opened for a book, as an app opens it, when there is one of its formats.
        let reads: Vec<_> = m.extends.readers.iter().filter(|r| r.view == *view).collect();
        let formats: HashSet<String> = reads.iter().flat_map(|r| &r.formats).map(|f| f.to_lowercase()).collect();
        let book = h.books().into_iter().find(|b| formats.contains(b.format)).map(|b| b.item);
        let what = json!({
            "state": { "module": m.id, "person": { "id": person, "name": name }, "views": m.views },
            "view": { "name": view, "params": {}, "reads": book },
            "src": format!("{base}/view/{key}~{person}/{view}/index.html"),
        });
        // In a script element, so nothing in it may end that.
        let page = include_str!("views.html").replace("{{WHAT}}", &what.to_string().replace('<', "\\u003c"));
        pages.insert(view.clone(), page);
    }
    let bridge = || async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../../witty-app/web/bridge.js")) };
    let page = move |axum::extract::Path(view): axum::extract::Path<String>| {
        let page = pages.get(&view).cloned();
        async move { page.map_or_else(|| StatusCode::NOT_FOUND.into_response(), |p| Html(p).into_response()) }
    };
    Router::new().route("/test/bridge.js", get(bridge)).route("/test/view/{name}", get(page))
}

async fn open_all(h: &WittyHost, person: &str, program: &std::path::Path) -> Result<Vec<String>, String> {
    let said = |e: std::io::Error| e.to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(said)?;
    let host = listener.local_addr().map_err(said)?.to_string();
    let (base, key) = (format!("http://{host}"), witty_hostkit::secret());
    let app = witty_viewhost::router(h.clone(), witty_viewhost::Options { host, key: key.clone() }).merge(pages(h, person, &base, &key));
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let views: Vec<String> = h.manifest().views.keys().cloned().collect();
    let found = async {
        let (mut browser, ws) = Browser::start(program).await?;
        let found = Watch::new(ws, &views, &base, &format!("{base}/view/{key}~{person}/")).run().await;
        browser.end().await;
        found
    }
    .await;
    server.abort();
    found
}

struct Browser {
    child: Child,
    /// Its profile, which goes with it.
    _profile: tempfile::TempDir,
}

type Socket = WebSocketStream<TcpStream>;

impl Browser {
    async fn start(program: &std::path::Path) -> Result<(Self, Socket), String> {
        let profile = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut c = Command::new(program);
        // Headless, so there is never a window; muted; and with no other host than this one to reach.
        c.args([
            "--headless=new",
            "--mute-audio",
            "--autoplay-policy=user-gesture-required",
            "--no-first-run",
            "--no-default-browser-check",
        ])
        .args(["--disable-extensions", "--disable-background-networking", "--disable-component-update", "--disable-sync"])
        .args(["--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1", "--remote-debugging-port=0", "--window-size=1280,800"])
        .arg(format!("--user-data-dir={}", profile.path().display()));
        // A container has no room for the browser's own sandbox, and what it opens is the module's own.
        if std::env::var_os("CI").is_some() {
            c.arg("--no-sandbox");
        }
        c.args(std::env::var("CHROME_FLAGS").unwrap_or_default().split_whitespace());
        c.arg("about:blank").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
        let mut child = c.spawn().map_err(|e| format!("it couldn't be started: {e}"))?;
        let mut lines = BufReader::new(child.stderr.take().expect("it is piped")).lines();
        let mut last = String::new();
        let at = async {
            while let Ok(Some(l)) = lines.next_line().await {
                if let Some((_, at)) = l.split_once("DevTools listening on ") {
                    return Some(at.trim().to_owned());
                }
                last = l;
            }
            None
        };
        let at = tokio::time::timeout(START, at).await.map_err(|_| format!("it wasn't ready within {START:?}"))?;
        let at = at.ok_or_else(|| format!("it ended as it started: {last}"))?;
        // What it goes on to print is read, so it never waits for somebody to.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        let to = at.strip_prefix("ws://").and_then(|a| a.split('/').next()).ok_or("its address can't be read")?.to_owned();
        let tcp = TcpStream::connect(&to).await.map_err(|e| format!("it doesn't answer: {e}"))?;
        let (ws, _) = client_async(at, tcp).await.map_err(|e| format!("it doesn't answer: {e}"))?;
        Ok((Self { child, _profile: profile }, ws))
    }

    /// It was asked to close; one that doesn't is ended.
    async fn end(&mut self) {
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }
}

/// A view that is open.
struct Tab {
    view: String,
    target: String,
    session: String,
    since: Instant,
    loaded: Option<Instant>,
    /// When something last happened in it.
    last: Instant,
    /// The requests under way.
    waits: HashSet<String>,
    found: Vec<String>,
}

struct Watch<'a> {
    ws: Socket,
    base: &'a str,
    /// The start of the address of the view's files, which holds the key: never shown.
    files: &'a str,
    next: Vec<String>,
    last_id: u64,
    /// The view each question to open a tab was for.
    asked: HashMap<u64, String>,
    /// The view of each tab that was made, and the session of each that was attached to: either comes first.
    made: HashMap<String, String>,
    sessions: HashMap<String, String>,
    /// The session of the tab a frame's or a worker's session belongs to.
    under: HashMap<String, String>,
    tabs: Vec<Tab>,
    /// The address of each request.
    urls: HashMap<String, String>,
    found: Vec<String>,
}

impl<'a> Watch<'a> {
    fn new(ws: Socket, views: &[String], base: &'a str, files: &'a str) -> Self {
        Self {
            ws,
            base,
            files,
            next: views.iter().rev().cloned().collect(),
            last_id: 0,
            asked: HashMap::new(),
            made: HashMap::new(),
            sessions: HashMap::new(),
            under: HashMap::new(),
            tabs: vec![],
            urls: HashMap::new(),
            found: vec![],
        }
    }

    async fn send(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<u64, String> {
        self.last_id += 1;
        let mut m = json!({"id": self.last_id, "method": method, "params": params});
        if let Some(s) = session {
            m["sessionId"] = s.into();
        }
        self.ws.send(Message::text(m.to_string())).await.map_err(|e| format!("it stopped answering: {e}"))?;
        Ok(self.last_id)
    }

    /// Opens them all, a few at a time, and gives what went wrong.
    async fn run(mut self) -> Result<Vec<String>, String> {
        let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true});
        self.send(None, "Target.setAutoAttach", attach).await?;
        let start = Instant::now();
        loop {
            while self.tabs.len() + self.asked.len() + self.made.len() < TABS
                && let Some(view) = self.next.pop()
            {
                let id = self.send(None, "Target.createTarget", json!({"url": "about:blank", "newWindow": true})).await?;
                self.asked.insert(id, view);
            }
            self.end_the_ready().await?;
            if self.tabs.is_empty() && self.asked.is_empty() && self.made.is_empty() && self.next.is_empty() {
                break;
            }
            if start.elapsed() > ALL {
                let open = self.tabs.iter().map(|t| &t.view).chain(self.asked.values()).chain(self.made.values()).chain(&self.next);
                let late: Vec<&str> = open.map(String::as_str).collect();
                self.found.push(format!("the views took more than {ALL:?} together, so these weren't seen: {}", late.join(", ")));
                break;
            }
            match tokio::time::timeout(Duration::from_millis(100), self.ws.next()).await {
                Err(_) => {}
                Ok(Some(Ok(Message::Text(t)))) => {
                    let m: Value = serde_json::from_str(&t).unwrap_or_default();
                    self.heard(&m).await?;
                }
                Ok(Some(Ok(_))) => {}
                Ok(None | Some(Err(_))) => return Err("it ended while the views were open".into()),
            }
        }
        let _ = self.send(None, "Browser.close", json!({})).await;
        Ok(self.found)
    }

    /// Closes the tabs whose view is up, or never came.
    async fn end_the_ready(&mut self) -> Result<(), String> {
        let ready = |t: &Tab| match t.loaded {
            Some(at) => (t.waits.is_empty() && t.last.max(at).elapsed() > QUIET) || at.elapsed() > BUSY,
            None => t.since.elapsed() > LOAD,
        };
        while let Some(i) = self.tabs.iter().position(ready) {
            let mut t = self.tabs.swap_remove(i);
            if t.loaded.is_none() {
                t.found.push(format!("it didn't load within {LOAD:?}"));
            }
            let more = t.found.len().saturating_sub(5);
            t.found.truncate(5);
            self.found.extend(t.found.into_iter().map(|f| format!("{}: {f}", t.view)));
            if more > 0 {
                self.found.push(format!("{}: and {more} more", t.view));
            }
            self.send(None, "Target.closeTarget", json!({"targetId": t.target})).await?;
        }
        Ok(())
    }

    /// Goes to the view, once its tab was made and attached to.
    async fn go(&mut self, target: &str) -> Result<(), String> {
        if !self.made.contains_key(target) || !self.sessions.contains_key(target) {
            return Ok(());
        }
        let (Some(view), Some(session)) = (self.made.remove(target), self.sessions.remove(target)) else { return Ok(()) };
        let url = format!("{}/test/view/{view}", self.base);
        self.send(Some(&session), "Page.navigate", json!({"url": url})).await?;
        let now = Instant::now();
        let (target, waits) = (target.to_owned(), HashSet::new());
        self.tabs.push(Tab { view, target, session, since: now, loaded: None, last: now, waits, found: vec![] });
        Ok(())
    }

    async fn heard(&mut self, m: &Value) -> Result<(), String> {
        if let Some(view) = m["id"].as_u64().and_then(|id| self.asked.remove(&id)) {
            let Some(target) = m["result"]["targetId"].as_str() else {
                self.found
                    .push(format!("{view}: the browser opened no tab for it: {}", m["error"]["message"].as_str().unwrap_or_default()));
                return Ok(());
            };
            self.made.insert(target.to_owned(), view);
            return self.go(target).await;
        }
        let (p, from) = (&m["params"], m["sessionId"].as_str().unwrap_or_default().to_owned());
        if m["method"] == "Target.attachedToTarget" {
            let session = p["sessionId"].as_str().unwrap_or_default().to_owned();
            for what in ["Runtime.enable", "Log.enable", "Network.enable", "Page.enable"] {
                self.send(Some(&session), what, json!({})).await?;
            }
            let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true});
            self.send(Some(&session), "Target.setAutoAttach", attach).await?;
            self.send(Some(&session), "Runtime.runIfWaitingForDebugger", json!({})).await?;
            if from.is_empty() {
                let target = p["targetInfo"]["targetId"].as_str().unwrap_or_default().to_owned();
                self.sessions.insert(target.clone(), session);
                return self.go(&target).await;
            }
            let top = self.under.get(&from).cloned().unwrap_or(from);
            self.under.insert(session, top);
            return Ok(());
        }
        let top = self.under.get(&from).unwrap_or(&from);
        let Some(i) = self.tabs.iter().position(|t| t.session == *top) else { return Ok(()) };
        let own = self.tabs[i].session == from;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let request = text(&p["requestId"]);
        let mut bad = None;
        match m["method"].as_str().unwrap_or_default() {
            "Page.loadEventFired" if own => self.tabs[i].loaded = Some(Instant::now()),
            "Inspector.targetCrashed" => bad = Some("the page crashed".to_owned()),
            "Runtime.exceptionThrown" => {
                let d = &p["exceptionDetails"];
                bad = Some(d["exception"]["description"].as_str().map_or_else(|| text(&d["text"]), str::to_owned));
            }
            "Runtime.consoleAPICalled" if p["type"] == "error" || p["type"] == "assert" => {
                let shown = |a: &Value| a["description"].as_str().map_or_else(|| a["value"].to_string(), str::to_owned);
                let all: Vec<String> = p["args"].as_array().into_iter().flatten().map(shown).collect();
                bad = Some(format!("the console says {}", all.join(" ")));
            }
            // A request that failed is told below, with its status.
            "Log.entryAdded" if p["entry"]["level"] == "error" && p["entry"]["source"] != "network" => {
                bad = Some(format!("{} {}", text(&p["entry"]["text"]), text(&p["entry"]["url"])));
            }
            "Network.requestWillBeSent" => {
                self.urls.insert(request.clone(), text(&p["request"]["url"]));
                self.tabs[i].waits.insert(request);
            }
            "Network.responseReceived" => {
                let (status, url) = (p["response"]["status"].as_u64().unwrap_or_default(), text(&p["response"]["url"]));
                // What the host refuses of a call is the view's to hear and to show, in a library this empty.
                let told = url.strip_prefix(self.base).is_some_and(|u| u.starts_with("/api/")) && status < 500;
                if status >= 400 && !told {
                    bad = Some(format!("{status} for {url}"));
                }
            }
            "Network.loadingFinished" => _ = self.tabs[i].waits.remove(&request),
            "Network.loadingFailed" => {
                self.tabs[i].waits.remove(&request);
                let (why, url) = (text(&p["errorText"]), self.urls.get(&request).cloned().unwrap_or_default());
                // Only this host is reached here, so a picture from outside doesn't come. One the view may not
                // load at all says so in the log.
                if p["canceled"] != true && why != "net::ERR_NAME_NOT_RESOLVED" && p["blockedReason"] != "csp" && why != "net::ERR_ABORTED"
                {
                    bad = Some(format!("{why} for {url}"));
                }
            }
            _ => return Ok(()),
        }
        let tab = &mut self.tabs[i];
        tab.last = Instant::now();
        if let Some(why) = bad {
            let why: String = why.trim().replace(self.files, "").replace(self.base, "").chars().take(300).collect();
            if !tab.found.contains(&why) {
                tab.found.push(why);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module of views alone, each a page with this in it and this as its script.
    fn module(views: &[(&str, &str, &str)]) -> (tempfile::TempDir, WittyHost) {
        let d = tempfile::tempdir().unwrap();
        let mut all = serde_json::Map::new();
        for (name, body, script) in views {
            std::fs::create_dir(d.path().join(name)).unwrap();
            std::fs::write(d.path().join(name).join("index.html"), format!("<!doctype html><title>{name}</title>{body}")).unwrap();
            if !script.is_empty() {
                std::fs::write(d.path().join(name).join("view.js"), script).unwrap();
            }
            all.insert((*name).into(), json!({"root": name, "fallback": false, "images": ["https://tiles.example.org"]}));
        }
        let m = json!({"id":"seen","name":"Seen","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7",
            "server":">=0.10.0-alpha","views":all});
        std::fs::write(d.path().join("witty.json"), m.to_string()).unwrap();
        let c = witty_manifest::check(d.path(), None);
        let mut o = witty_host::Options::new(d.path(), c.manifest.unwrap(), c.routes, BTreeMap::new());
        o.people = crate::conformance::test_people().into();
        (d, WittyHost::start(o).unwrap())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_view_that_comes_up_is_fine_and_one_that_does_not_says_why() {
        let hello = r"addEventListener('message', (e) => {
              const port = e.ports[0]
              port.onmessage = ({ data }) => {
                if (data.id !== 1) return
                if (data.result.person.id !== 'admin') throw new Error('who?')
                port.postMessage({ jsonrpc: '2.0', method: 'controls', params: { actions: ['play'] } })
                port.postMessage({ jsonrpc: '2.0', id: 2, method: 'call', params: { operation: 'none' } })
              }
              port.postMessage({ jsonrpc: '2.0', id: 1, method: 'hello', params: {} })
            })";
        let runs = r#"<script src="view.js"></script>"#;
        let (_d, h) = module(&[
            ("fine", &format!(r#"{runs}<img src="https://tiles.example.org/1.png" alt="">"#), hello),
            ("still", "<p>Nothing runs here.", ""),
            ("says", runs, "console.error('no', 7)"),
            ("throws", runs, "setTimeout(() => { throw new Error('later') }, 100)"),
            ("lacks", runs, ""),
            ("reaches", r#"<img src="https://elsewhere.example.org/1.png" alt="">"#, ""),
        ]);
        let start = Instant::now();
        let found = match load(&h, "admin").await {
            Loaded::NoBrowser(why) => return eprintln!("not tried: {why}"),
            Loaded::Views(found) => found,
        };
        let of = |view: &str| found.iter().filter(|f| f.starts_with(&format!("{view}: "))).cloned().collect::<Vec<_>>();
        assert!(of("fine").is_empty() && of("still").is_empty(), "{found:?}");
        assert_eq!(of("says"), [r#"says: the console says "no" 7"#], "{found:?}");
        assert!(of("throws").len() == 1 && of("throws")[0].contains("later"), "{found:?}");
        assert_eq!(of("lacks"), ["lacks: 404 for lacks/view.js"], "{found:?}");
        assert!(of("reaches").iter().any(|f| f.contains("elsewhere.example.org")), "{found:?}");
        assert!(!found.iter().any(|f| f.contains("~admin")), "the key of the address is never shown: {found:?}");
        assert!(start.elapsed() < ALL, "{:?}", start.elapsed());
    }
}
