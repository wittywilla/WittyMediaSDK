//! A view that is running: its session, what it asks the server on a thread of its own, and the files it loads.
//!
//! Nothing here knows about a window. Whoever has the window gives it a [`Surface`] to put text in the page with, feeds
//! it what the page said ([`Runtime::heard`]) and calls [`Runtime::pump`] when woken; what comes out is what the app
//! must do ([`Event`]).

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Map, Value};

use crate::page;
use crate::serve::{self, Origins, Policy};
use crate::session::{
    Control, Device, Effect, Identity, Out, Params, Person, Reply, ServerName, Session, Theme, Wants,
};
use crate::wire::Problem;

/// How many calls a view may have out at once. More are refused at once, so a page that asks in a loop can't fill the
/// machine with threads.
pub const MOST_ASKING: usize = 16;

/// What the server is asked, as the person looking: the files of a view and the calls the bridge passes on.
pub trait Backend: Send + Sync + 'static {
    /// A file of a module's view: `path` is clean (see [`serve::clean`]) and relative to the view's folder.
    fn file(&self, module: &str, view: &str, path: &str) -> Result<Vec<u8>, Problem>;

    /// A call of the bridge that is the server's to answer: `call`, `image`, `media`, `socket`, `settings.get`,
    /// `settings.save` and the `reader.*` calls, with params that fit the schema.
    fn ask(&self, open: &Open, method: &str, params: &Map<String, Value>) -> Result<Reply, Problem>;
}

/// How a view is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Display {
    /// In the page's place.
    #[default]
    Page,
    /// Over what the person was doing, with an answer when it closes (`views.<name>.display: "dialog"`).
    Dialog,
}

/// A view that is to be opened.
#[derive(Clone, Debug)]
pub struct Open {
    /// The bridge version the module's views speak, as the server lists it; `hello` gives it.
    pub api: String,
    pub module: String,
    pub view: String,
    pub person: Person,
    pub device: Device,
    /// The bridge's platform: ios, macos, windows, linux, android and the like.
    pub platform: String,
    pub locale: String,
    /// What opened it (its `witty.params`).
    pub params: Params,
    pub theme: Theme,
    /// The server, as `https://host:port`.
    pub server: String,
    /// The server's name, coloured as its owner did; the view gets it in `hello`. None where there is no server.
    pub server_name: Option<ServerName>,
    /// Whether it is a reader, which may read its book.
    pub reader: bool,
    /// Whether it may have the controllers: its manifest's `features` lists `gamepad`.
    pub gamepad: bool,
    pub display: Display,
}

impl Open {
    /// `<module>.<view>`, the way a page names it.
    pub fn id(&self) -> String {
        format!("{}.{}", self.module, self.view)
    }
}

/// What the app must do.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page that holds the view loaded, and is ready for the handshake.
    Ready,
    /// A key that means going back came from the page. The app asks the view with [`Runtime::ask_back`] first.
    BackKey,
    Do(Effect),
    /// Answer through [`Runtime::answer`] with the id.
    Ask {
        id: u64,
        wants: Wants,
    },
    /// The view's answer to back: whether it handled it.
    Back(bool),
    Control(bool),
    /// A film of a page of the server started playing, or stopped.
    Media(bool),
    /// Focus reached an edge of the view (`up`, `down`, `left` or `right`) and goes on into the app.
    Edge(String),
}

/// Where text for the view goes.
pub trait Surface {
    /// Runs this script in the page that holds the view.
    fn run(&mut self, script: &str);
}

enum Inbound {
    Page(String),
    Answered(u64, Result<Reply, Problem>),
}

/// What wakes the app's thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// One running view.
pub struct Runtime {
    open: Open,
    session: Session,
    backend: Arc<dyn Backend>,
    inbox: Receiver<Inbound>,
    into: Sender<Inbound>,
    wake: Waker,
    surface: Box<dyn Surface>,
    nonce: String,
    out: Arc<AtomicUsize>,
}

/// A number nobody can guess, as text: from the system's random keys.
pub fn unguessable() -> String {
    let mut text = String::new();
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u8(1);
        text.push_str(&format!("{:016x}", hasher.finish()));
    }
    text
}

impl Runtime {
    pub fn new(open: Open, backend: Arc<dyn Backend>, surface: Box<dyn Surface>, wake: Waker) -> Result<Self, String> {
        let who = Identity {
            api: open.api.clone(),
            module: open.module.clone(),
            view: open.view.clone(),
            person: open.person.clone(),
            device: open.device,
            platform: open.platform.clone(),
            locale: open.locale.clone(),
        };
        let mut session = Session::new(who, open.params.clone(), open.theme.clone())?;
        if let Some(name) = open.server_name.clone() {
            session.set_server(name);
        }
        let (into, inbox) = channel();
        Ok(Self {
            open,
            session,
            backend,
            inbox,
            into,
            wake,
            surface,
            nonce: unguessable(),
            out: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// Says that the module runs as an app of its own, without a server. Before the page is loaded.
    pub fn set_alone(&mut self) {
        self.session.set_alone();
    }

    pub fn open(&self) -> &Open {
        &self.open
    }

    /// The nonce that starts every message of the page that holds the view.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// A way to give the runtime what the page says, from the page's own thread.
    pub fn listener(&self) -> impl Fn(String) + 'static {
        let (into, wake) = (self.into.clone(), self.wake.clone());
        move |message| {
            if into.send(Inbound::Page(message)).is_ok() {
                wake();
            }
        }
    }

    /// What serves the page and the files of this view.
    pub fn files(&self, origins: Origins) -> Files {
        Files::new(&self.open, self.backend.clone(), origins, self.nonce.clone())
    }

    /// Reads what is waiting and does what can be done at once; the rest is what the app does.
    pub fn pump(&mut self, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(inbound) = self.inbox.try_recv() {
            let outs = match inbound {
                Inbound::Page(message) => self.page(&message, now, &mut events),
                Inbound::Answered(id, answer) => self.session.answer(id, answer),
            };
            self.carry_out(outs, &mut events);
        }
        let late = self.session.expire(now);
        self.carry_out(late, &mut events);
        events
    }

    /// When [`Runtime::pump`] must be called even if nothing else happens: a view has to answer `back` in a second.
    pub fn due(&self) -> Option<Instant> {
        self.session.due()
    }

    fn page(&mut self, message: &str, now: Instant, events: &mut Vec<Event>) -> Vec<Out> {
        let Some(text) = page::message_of(&self.nonce, message) else {
            log::warn!("A message to the app that didn't come from its page was dropped.");
            return Vec::new();
        };
        if let Ok(Value::Object(shell)) = serde_json::from_str::<Value>(text)
            && let Some(Value::String(what)) = shell.get("shell")
        {
            match what.as_str() {
                page::READY => events.push(Event::Ready),
                page::BACK => events.push(Event::BackKey),
                page::EDGE => {
                    if let Some(Value::String(way)) = shell.get("way") {
                        events.push(Event::Edge(way.clone()));
                    }
                }
                _ => {}
            }
            return Vec::new();
        }
        self.session.receive(text, now)
    }

    fn carry_out(&mut self, outs: Vec<Out>, events: &mut Vec<Event>) {
        for out in outs {
            match out {
                Out::Send(text) => self.surface.run(&page::deliver(&text)),
                Out::Forward { id, method, params } => self.forward(id, method, params, events),
                Out::Ask { id, wants } => events.push(Event::Ask { id, wants }),
                Out::Do(effect) => events.push(Event::Do(effect)),
                Out::Back(handled) => events.push(Event::Back(handled)),
                Out::Control(handled) => events.push(Event::Control(handled)),
            }
        }
    }

    /// Asks the server, as the person looking, on a thread of its own.
    fn forward(&mut self, id: u64, method: &'static str, params: Map<String, Value>, events: &mut Vec<Event>) {
        if self.out.fetch_add(1, Ordering::AcqRel) >= MOST_ASKING {
            self.out.fetch_sub(1, Ordering::AcqRel);
            let busy = Problem::new(429, "WM5010", "Too many calls at once.").fix("Wait for some to answer.");
            let outs = self.session.answer(id, Err(busy));
            self.carry_out(outs, events);
            return;
        }
        let (backend, open, into, wake, out) =
            (self.backend.clone(), self.open.clone(), self.into.clone(), self.wake.clone(), self.out.clone());
        let started = std::thread::Builder::new().name("witty-view-ask".into()).spawn(move || {
            let answer = backend.ask(&open, method, &params);
            out.fetch_sub(1, Ordering::AcqRel);
            if into.send(Inbound::Answered(id, answer)).is_ok() {
                wake();
            }
        });
        if started.is_err() {
            self.out.fetch_sub(1, Ordering::AcqRel);
            let outs = self.session.answer(id, Err(Problem::unreachable("The call couldn't be started.")));
            self.carry_out(outs, events);
        }
    }

    /// The app's answer to an [`Event::Ask`].
    pub fn answer(&mut self, id: u64, answer: Result<Reply, Problem>) -> Vec<Event> {
        let mut events = Vec::new();
        let outs = self.session.answer(id, answer);
        self.carry_out(outs, &mut events);
        events
    }

    /// The person went back: asks the view if it handled that. [`Event::Back`] says what it answered.
    pub fn ask_back(&mut self, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        let outs = self.session.ask_back(now);
        self.carry_out(outs, &mut events);
        events
    }

    pub fn control(&mut self, what: Control, now: Instant) -> Vec<Event> {
        let mut events = Vec::new();
        let outs = self.session.control(what, now);
        self.carry_out(outs, &mut events);
        events
    }

    pub fn restyle(&mut self, theme: Theme) -> Vec<Event> {
        let mut events = Vec::new();
        self.open.theme = theme.clone();
        let outs = self.session.restyle(theme);
        self.carry_out(outs, &mut events);
        events
    }

    pub fn visibility(&mut self, visible: bool) {
        let outs = self.session.visibility(visible);
        self.carry_out(outs, &mut Vec::new());
    }

    pub fn settings_changed(&mut self, values: Map<String, Value>) {
        let outs = self.session.settings_changed(values);
        self.carry_out(outs, &mut Vec::new());
    }
}

/// What a request for a file of the page or the view is answered with.
#[derive(Clone, Debug, PartialEq)]
pub struct Served {
    pub status: u16,
    /// Header names in lower case, with their values.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Served {
    fn plain(status: u16) -> Self {
        Self { status, headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())], body: Vec::new() }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

/// Serves the page that holds a view, and the view's own files, from what the server sends.
pub struct Files {
    module: String,
    view: String,
    backend: Arc<dyn Backend>,
    origins: Origins,
    server: String,
    reader: bool,
    gamepad: bool,
    nonce: String,
    /// Files already fetched, so a page that loads one twice asks once.
    kept: Mutex<HashMap<String, Vec<u8>>>,
}

/// A file a view loads is at most this big, so that a broken server can't fill the memory.
const LARGEST_FILE: usize = 64 * 1024 * 1024;
/// And the files kept in all.
const MOST_KEPT: usize = 128 * 1024 * 1024;

impl Files {
    fn new(open: &Open, backend: Arc<dyn Backend>, origins: Origins, nonce: String) -> Self {
        Self {
            module: open.module.clone(),
            view: open.view.clone(),
            backend,
            origins,
            server: open.server.clone(),
            reader: open.reader,
            gamepad: open.gamepad,
            nonce,
            kept: Mutex::default(),
        }
    }

    /// The first address to load: the page that holds the view.
    pub fn start(&self) -> String {
        self.origins.page()
    }

    /// What `witty-host` serves: the page, and nothing else.
    pub fn shell(&self, path: &str) -> Served {
        if serve::clean(path).as_deref() != Some("index.html") {
            return Served::plain(404);
        }
        let body = page::shell(&self.origins.start(&self.module, &self.view), self.gamepad, &self.nonce).into_bytes();
        let csp = serve::shell_csp(&self.origins.view, &self.nonce);
        Served {
            status: 200,
            headers: vec![
                ("content-type".into(), "text/html; charset=utf-8".into()),
                ("content-security-policy".into(), csp),
                ("x-content-type-options".into(), "nosniff".into()),
                ("cache-control".into(), "no-store".into()),
            ],
            body,
        }
    }

    /// What `witty-view` serves: a file of the view, under `/<module>/<view>/`.
    pub fn file(&self, path: &str) -> Served {
        let Some(clean) = serve::clean(path) else { return Served::plain(400) };
        let Some(inside) = clean.strip_prefix(&format!("{}/{}/", self.module, self.view)) else {
            return Served::plain(404);
        };
        let bytes = match self.fetch(inside) {
            Ok(bytes) => bytes,
            Err(problem) => {
                log::info!("A file of {}.{} wasn't had: {}", self.module, self.view, problem.title);
                return Served::plain(if problem.status == 404 { 404 } else { 502 });
            }
        };
        let kind = serve::mime(inside);
        let body = if kind.starts_with("text/html") {
            serve::inject(&String::from_utf8_lossy(&bytes), &self.nonce).into_bytes()
        } else {
            bytes
        };
        let files = self.origins.files(&self.module, &self.view);
        let csp = serve::csp(&Policy {
            files: &files,
            server: &self.server,
            module: &self.module,
            reader: self.reader,
            shell: &self.origins.shell,
            nonce: &self.nonce,
        });
        Served {
            status: 200,
            headers: vec![
                ("content-type".into(), kind.into()),
                ("content-security-policy".into(), csp),
                ("x-content-type-options".into(), "nosniff".into()),
                ("cache-control".into(), "no-store".into()),
                // A script of a frame with no origin is fetched as from a stranger.
                ("access-control-allow-origin".into(), "*".into()),
            ],
            body,
        }
    }

    fn fetch(&self, path: &str) -> Result<Vec<u8>, Problem> {
        if let Some(bytes) = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(path) {
            return Ok(bytes.clone());
        }
        let bytes = self.backend.file(&self.module, &self.view, path)?;
        if bytes.len() > LARGEST_FILE {
            return Err(
                Problem::new(413, "WM5011", "The file is too big.").detail("A file of a view is at most 64 MB.")
            );
        }
        let mut kept = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.values().map(Vec::len).sum::<usize>() + bytes.len() <= MOST_KEPT {
            kept.insert(path.to_owned(), bytes.clone());
        }
        Ok(bytes)
    }
}

/// What a person asked of a view's runtime in a test, and what it was told.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use serde_json::json;

    #[derive(Clone, Default)]
    pub struct Page(pub Arc<Mutex<Vec<String>>>);

    impl Surface for Page {
        fn run(&mut self, script: &str) {
            self.0.lock().unwrap().push(script.to_owned());
        }
    }

    pub struct Server {
        pub files: HashMap<String, Vec<u8>>,
        pub asked: Mutex<Vec<(String, Value)>>,
    }

    impl Backend for Server {
        fn file(&self, _: &str, _: &str, path: &str) -> Result<Vec<u8>, Problem> {
            self.files.get(path).cloned().ok_or_else(|| Problem::new(404, "WM5002", "No such file."))
        }

        fn ask(&self, _: &Open, method: &str, params: &Map<String, Value>) -> Result<Reply, Problem> {
            self.asked.lock().unwrap().push((method.to_owned(), Value::Object(params.clone())));
            match method {
                "call" if params["operation"] == "logo" => {
                    Ok(Reply::Bytes { kind: "image/png".into(), data: vec![9, 9] })
                }
                "call" => Ok(Reply::Json(json!({"shelves": ["one"]}))),
                _ => Err(Problem::new(404, "WM4008", "None.")),
            }
        }
    }

    pub fn tokens() -> crate::session::Tokens {
        let c = |s: &str| s.to_owned();
        crate::session::Tokens {
            surface: c("#000000"),
            surface_raised: c("#111111"),
            text: c("#ffffff"),
            text_muted: c("#bbbbbb"),
            accent: c("#2060ff"),
            on_accent: c("#ffffff"),
            border: c("#333333"),
            field: c("#222222"),
            danger: c("#ff3030"),
            focus: c("#ffd000"),
            radius: 6.0,
            font: c("system-ui"),
        }
    }

    pub fn open(reader: bool) -> Open {
        let mut params = Params::new();
        if reader {
            params.insert("item".into(), "9".into());
        }
        Open {
            api: "7.0".into(),
            module: "madeup".into(),
            view: "shelf".into(),
            person: Person { id: "1".into(), name: "Sam".into(), profile: None, admin: false },
            device: Device::Desktop,
            platform: "linux".into(),
            locale: "en-GB".into(),
            params,
            theme: Theme {
                dark: true,
                tokens: tokens(),
                heading_end: 0.0,
                control_radius: None,
                heading_font: None,
                values: Default::default(),
            },
            server: "https://server.example".into(),
            reader,
            server_name: Some(ServerName { name: "Riverside".into(), parts: Vec::new() }),
            gamepad: false,
            display: Display::Page,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    fn runtime(reader: bool) -> (Runtime, Page, Arc<Server>, Arc<AtomicUsize>) {
        let page = Page::default();
        let server = Arc::new(Server { files: HashMap::new(), asked: Mutex::default() });
        let woken = Arc::new(AtomicUsize::new(0));
        let w = woken.clone();
        let wake: Waker = Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        let runtime = Runtime::new(open(reader), server.clone(), Box::new(page.clone()), wake).unwrap();
        (runtime, page, server, woken)
    }

    fn said(runtime: &Runtime, text: &str) -> String {
        format!("{}\n{}", runtime.nonce(), text)
    }

    fn pump_until(runtime: &mut Runtime, enough: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let mut all = Vec::new();
        for _ in 0..200 {
            all.extend(runtime.pump(Instant::now()));
            if enough(&all) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    #[test]
    fn the_page_is_ready_and_the_view_says_hello() {
        let (mut runtime, page, _, woken) = runtime(false);
        let listen = runtime.listener();
        listen(said(&runtime, r#"{"shell":"ready"}"#));
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":1,"method":"hello"}"#));
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        assert_eq!(runtime.pump(Instant::now()), [Event::Ready]);
        let sent = page.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].starts_with("window.__witty&&window.__witty.post(\"") && sent[0].contains("madeup"));
        assert!(sent[0].contains("Riverside"), "the view knows whose server it is on");
        // A message without the page's nonce is not the page's, whoever sent it.
        listen(r#"{"jsonrpc":"2.0","id":2,"method":"hello"}"#.to_owned());
        listen("wrong\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"hello\"}".to_owned());
        assert!(runtime.pump(Instant::now()).is_empty());
        assert_eq!(page.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_call_goes_to_the_server_on_its_own_thread_and_the_answer_reaches_the_view() {
        let (mut runtime, page, server, _) = runtime(false);
        let listen = runtime.listener();
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":4,"method":"call","params":{"operation":"listShelves"}}"#));
        listen(said(
            &runtime,
            r#"{"jsonrpc":"2.0","id":5,"method":"call","params":{"operation":"logo","path":{"id":2}}}"#,
        ));
        let mut told = 0;
        for _ in 0..200 {
            runtime.pump(Instant::now());
            told = page.0.lock().unwrap().len();
            if told == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(told, 2);
        let all = page.0.lock().unwrap().join("\n");
        assert!(all.contains("shelves") && all.contains("$witty"));
        assert_eq!(server.asked.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_reader_call_in_a_view_with_no_book_never_reaches_the_server() {
        let (mut runtime, page, server, _) = runtime(false);
        let listen = runtime.listener();
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":4,"method":"reader.info"}"#));
        runtime.pump(Instant::now());
        assert!(page.0.lock().unwrap()[0].contains("WM4015"));
        assert!(server.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_apps_own_events_come_out_and_the_apps_answers_go_in() {
        let (mut runtime, page, _, _) = runtime(false);
        let listen = runtime.listener();
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":1,"method":"navigate","params":{"page":"library"}}"#));
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":2,"method":"cast","params":{}}"#));
        listen(said(&runtime, r#"{"shell":"back"}"#));
        let events = runtime.pump(Instant::now());
        assert!(matches!(events[0], Event::Do(Effect::Navigate { .. })));
        assert!(matches!(events[1], Event::Ask { id: 2, wants: Wants::Cast { .. } }));
        assert_eq!(events[2], Event::BackKey);
        runtime.answer(2, Ok(Reply::Json(json!({"cancelled": true}))));
        assert!(page.0.lock().unwrap().iter().any(|s| s.contains("cancelled")));
    }

    #[test]
    fn back_is_asked_of_the_view_and_a_silent_view_is_a_no() {
        let (mut runtime, page, _, _) = runtime(false);
        let now = Instant::now();
        runtime.ask_back(now);
        assert!(page.0.lock().unwrap()[0].contains("back"));
        assert!(runtime.due().is_some());
        assert!(runtime.pump(now).is_empty());
        assert_eq!(runtime.pump(now + Duration::from_secs(2)), [Event::Back(false)]);
        assert_eq!(runtime.due(), None);
    }

    #[test]
    fn too_many_calls_at_once_are_refused_not_queued() {
        let (mut runtime, page, _, _) = runtime(false);
        let busy = runtime.out.clone();
        busy.store(MOST_ASKING, Ordering::SeqCst);
        let listen = runtime.listener();
        listen(said(&runtime, r#"{"jsonrpc":"2.0","id":4,"method":"call","params":{"operation":"listShelves"}}"#));
        pump_until(&mut runtime, |_| !page.0.lock().unwrap().is_empty());
        assert!(page.0.lock().unwrap()[0].contains("WM5010"));
    }

    fn served(files: &[(&str, &str)]) -> Files {
        let server = Server {
            files: files.iter().map(|(name, body)| ((*name).to_owned(), body.as_bytes().to_vec())).collect(),
            asked: Mutex::default(),
        };
        Files::new(&open(false), Arc::new(server), Origins::of(false), "n0nce".into())
    }

    #[test]
    fn the_page_that_holds_the_view_is_served_with_its_own_rules() {
        let files = served(&[]);
        let page = files.shell("/index.html");
        assert_eq!(page.status, 200);
        assert!(page.header("content-security-policy").unwrap().contains("frame-src witty-view://app/"));
        let body = String::from_utf8(page.body).unwrap();
        assert!(body.contains("witty-view://app/madeup/shelf/index.html") && body.contains("n0nce"));
        assert_eq!(files.shell("/other.html").status, 404);
        assert_eq!(files.start(), "witty-host://app/index.html");
    }

    #[test]
    fn a_files_of_the_view_come_from_the_server_under_the_views_rules() {
        let files = served(&[("index.html", "<html><head></head><body>hi</body></html>"), ("app.js", "go()")]);
        let page = files.file("/madeup/shelf/index.html");
        assert_eq!(page.status, 200);
        let body = String::from_utf8(page.body.clone()).unwrap();
        assert!(body.contains("<head><script nonce=\"n0nce\">") && body.contains("hi"));
        assert_eq!(page.header("content-type"), Some("text/html; charset=utf-8"));
        assert!(
            page.header("content-security-policy").unwrap().starts_with("sandbox allow-scripts; default-src 'none'")
        );
        assert_eq!(page.header("access-control-allow-origin"), Some("*"));
        let script = files.file("/madeup/shelf/app.js");
        assert_eq!(script.body, b"go()");
        assert_eq!(script.header("content-type"), Some("text/javascript; charset=utf-8"));
        // Another module's folder, a way out of the folder, and a file the server hasn't are all refused.
        assert_eq!(files.file("/other/shelf/app.js").status, 404);
        assert_eq!(files.file("/madeup/shelf/../../x").status, 400);
        assert_eq!(files.file("/madeup/shelf/%2e%2e/x").status, 400);
        assert_eq!(files.file("/madeup/shelf/none.js").status, 404);
    }
}
