// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module running on its own: WittyHost over the person's folders, the module's screens, and what
//! the app is told as things happen.

use crate::{
    config::{Config, Folder},
    data::Files,
    event::{Event, Events, Note},
    own, paths,
    play::Running,
    queue::Line,
    visit::Visits,
};
use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Request, Response, header},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
use tokio::sync::broadcast;
use witty_api::{Problem, host as api, module};
use witty_diag::Severity;
use witty_host::{Kind, Options, Readers, SocketWanted, WittyHost};
use witty_hostkit::socket::Socket;
use witty_manifest::Manifest;
use witty_screens::{
    EnumOption, Item as Shown, ModuleSet, ModuleUi, RouteSpec,
    catalogue::{CommandSpec, SourceSpec},
};

/// The one person the app has.
pub const ME: &str = "1";

/// What the app asks the host for itself, whatever the module may.
const OWN: [&str; 4] = ["library.read", "history.read", "history.write", "files.browse"];

/// A module and what is needed to run it.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The module's folder.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// Its routes.
    pub routes: Option<witty_doc::Doc>,
    /// The program of each process, when it isn't the one in the module's folder.
    pub commands: BTreeMap<String, Vec<String>>,
    /// The other programs the module starts, when they aren't in its folder.
    pub programs: BTreeMap<String, PathBuf>,
    /// The folder of programs the app brings for the module, such as `ffmpeg`.
    pub tools: Option<PathBuf>,
    /// Variables added to the environment of the module's own processes. [`App::start`] refuses one that
    /// is the host's to set: `WITTY_*`, `LD_*`, `DYLD_*`, `*_PROXY`, `PATH`, `HOME` and the like.
    pub env: BTreeMap<String, String>,
    /// What the app is called: the module's name, unless the app has one of its own.
    pub name: String,
    /// Where the app keeps its things.
    pub data: PathBuf,
}

impl Setup {
    /// Reads the module of a folder, which holds its programs as a package does (`bin/<platform>/`).
    /// `data` is where the app keeps its things: the system's usual place without it. What is wrong is
    /// said in words for whoever starts the app.
    pub fn open(dir: &Path, data: Option<PathBuf>) -> Result<Self, String> {
        let dir = crate::config::whole(dir).map_err(|e| format!("There is no module in {}: {e}", dir.display()))?;
        let platform = witty_hostkit::process::platform();
        let checked = witty_manifest::check_packed(&dir, &platform, None);
        let wrong: Vec<String> = checked.found.iter().filter(|d| d.severity == Severity::Error).map(ToString::to_string).collect();
        let manifest =
            checked.manifest.filter(|_| wrong.is_empty()).ok_or_else(|| format!("The module can't be read.\n{}", wrong.join("\n")))?;
        let mut commands = BTreeMap::new();
        for (name, p) in manifest.processes.iter().filter(|(_, p)| !p.helper) {
            let mut file = dir.join(p.path(name, &platform));
            if cfg!(windows) {
                file.set_extension("exe");
            }
            if !file.is_file() {
                return Err(format!("The module has no program for this computer ({platform}): there is no {}.", file.display()));
            }
            commands.insert(name.clone(), vec![file.to_string_lossy().into_owned()]);
        }
        Self::with(dir, manifest, checked.routes, commands, BTreeMap::new(), data)
    }

    /// A module whose programs aren't in its folder: `commands` starts each of its processes, and
    /// `programs` are the others it starts, by name.
    pub fn with(
        dir: PathBuf,
        manifest: Manifest,
        routes: Option<witty_doc::Doc>,
        commands: BTreeMap<String, Vec<String>>,
        programs: BTreeMap<String, PathBuf>,
        data: Option<PathBuf>,
    ) -> Result<Self, String> {
        let data = data
            .or_else(|| paths::data(&manifest.id, &manifest.name))
            .ok_or_else(|| format!("This computer doesn't say where your files are kept. Set {} to a folder.", paths::DATA))?;
        Ok(Self { dir, name: manifest.name.clone(), manifest, routes, commands, programs, tools: None, env: BTreeMap::new(), data })
    }
}

/// How far a library's scan is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Files read so far.
    pub done: i64,
    /// Items found so far.
    pub found: i64,
}

pub(crate) struct Core {
    pub host: WittyHost,
    pub ui: ModuleSet,
    pub setup: Setup,
    pub name: String,
    pub me: module::Person,
    pub visits: Visits,
    /// What the module plays in the app's own player, by session.
    pub running: Mutex<HashMap<String, Running>>,
    /// The queue that goes on when a view of the module's closes, or waits to be gone on with.
    pub line: Mutex<Option<Line>>,
    /// What the live sections of the pages that were opened follow, and when it last happened.
    topics: Mutex<HashMap<String, f64>>,
    /// Where the person stopped in each book.
    pub readers: Readers,
    /// What the files of the items are, wherever they are.
    pub files: Mutex<Files>,
    /// There is a library to show: a folder, or one the module made.
    shelves: AtomicBool,
    config: Mutex<Config>,
    scans: Mutex<BTreeMap<String, Progress>>,
    /// What went wrong as the app started, until it has been read.
    notes: Mutex<Vec<String>>,
    /// Where the page of a source of the module's goes on, by the source and how far in it is.
    cursors: Mutex<HashMap<String, String>>,
    news: broadcast::Sender<Event>,
    /// What there was to open before a page was there to open it.
    waiting: Mutex<Vec<Event>>,
}

/// A module that runs as an app, over the person's own folders and files. Clones are the same one.
#[derive(Clone)]
pub struct App(pub(crate) Arc<Core>);

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("module", &self.0.setup.manifest.id).finish_non_exhaustive()
    }
}

/// Seconds of a clock that only goes forward, for what a page counts.
pub(crate) fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A number for a library, which pages know it by: the same one every time.
pub(crate) fn number(id: &str) -> i64 {
    if let Ok(n) = id.parse::<i64>() {
        return n;
    }
    // FNV-1a, kept within what a number in JavaScript holds whole.
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    (hash & ((1 << 53) - 1)) as i64
}

/// A kind of library in the module's words, else the kind itself with a capital.
pub(crate) fn kind_name(m: &Manifest, kind: &str) -> String {
    let own = m.declares.library_kinds.iter().find(|k| k.id == kind).map(|k| k.label.clone());
    own.filter(|l| !l.is_empty()).unwrap_or_else(|| {
        let mut c = kind.chars();
        c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
    })
}

impl App {
    /// Starts the module over the folders the person chose before. Call it in a tokio runtime.
    pub fn start(setup: Setup) -> Result<Self, String> {
        std::fs::create_dir_all(&setup.data).map_err(|e| format!("The app can't keep its things in {}: {e}", setup.data.display()))?;
        let (mut config, said) = Config::load(&setup.data.join("app.json"));
        let mut notes: Vec<String> = said.into_iter().collect();
        let me = module::Person {
            id: ME.into(),
            name: std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" })
                .ok()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "You".into()),
            admin: true,
            ..module::Person::default()
        };
        let platform = if cfg!(windows) {
            module::DevicePlatform::Windows
        } else if cfg!(target_os = "macos") {
            module::DevicePlatform::Macos
        } else {
            module::DevicePlatform::Linux
        };
        let mut o = Options::new(&setup.dir, setup.manifest.clone(), setup.routes.clone(), setup.commands.clone())
            .as_app()
            .people(vec![me.clone()])
            .device(module::DeviceKind::Desktop, platform);
        o.programs.clone_from(&setup.programs);
        o.keep = Some(setup.data.join("module"));
        let readers = Readers::kept(setup.data.join("places.json"));
        o.readers = readers.clone();
        o.tools.clone_from(&setup.tools);
        o.env.clone_from(&setup.env);
        for f in &config.folders {
            // A drive that isn't plugged in must not keep the app from starting.
            if f.path.is_dir() {
                o = o.folder_library(&f.name, &f.kind, &f.path);
            } else {
                notes.push(format!(
                    "{} can't be found at {}. Plug in its drive and start the app again, or remove it in Settings.",
                    f.name,
                    f.path.display()
                ));
            }
        }
        if setup.manifest.extends.scan.is_none() {
            config.welcomed = true;
        }
        let ui = screens(&setup, &mut notes);
        let host = WittyHost::start(o).map_err(|p| format!("{} couldn't start. {}: {}", setup.name, p.title, p.detail))?;
        let files = Files::load(&setup.data.join("files.json"));
        let core = Arc::new(Core {
            name: setup.name.clone(),
            host,
            ui,
            setup,
            me,
            visits: Visits::default(),
            readers,
            files: Mutex::new(files),
            shelves: AtomicBool::new(false),
            config: Mutex::new(config),
            scans: Mutex::default(),
            notes: Mutex::new(notes),
            cursors: Mutex::default(),
            running: Mutex::default(),
            line: Mutex::default(),
            topics: Mutex::default(),
            news: broadcast::channel(256).0,
            waiting: Mutex::default(),
        });
        tell(&core);
        Ok(Self(core))
    }

    /// Stops the module: its processes are asked to end, and what they keep is written.
    pub async fn stop(&self) {
        self.0.say(Event::Quit { asked: false });
        self.0.host.stop().await;
    }

    /// What the app is called.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The host the module runs on.
    pub fn host(&self) -> &WittyHost {
        &self.0.host
    }

    /// Where the app keeps its things.
    pub fn data(&self) -> &Path {
        &self.0.setup.data
    }

    /// The module's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.0.setup.manifest
    }

    /// The one person the app has.
    pub fn person(&self) -> &module::Person {
        &self.0.me
    }

    /// How the person wants the app to look: `light`, `dark`, or empty to follow the system.
    pub fn look(&self) -> String {
        self.0.config().look
    }

    /// The folders the module scans.
    pub fn folders(&self) -> Vec<Folder> {
        self.0.config().folders
    }

    /// Adds a folder the module scans, and scans it while the app goes on. `kind` is a library kind the
    /// module scans, its first one when it is empty. Why it can't be added is said in plain words.
    pub fn add_folder(&self, name: &str, kind: &str, path: &Path) -> Result<(), String> {
        let kinds = self.0.kinds();
        let kind = if kind.is_empty() { kinds.first().map_or("", String::as_str) } else { kind };
        if !kinds.iter().any(|k| k == kind) {
            return Err(format!("{} reads no folder of that kind.", self.0.name));
        }
        self.0.add_folder(self.0.config().check(name, kind, &path.to_string_lossy())?)
    }

    /// What happens from now on, after what waited for someone to listen.
    pub fn events(&self) -> Events {
        self.0.news()
    }

    /// What went wrong as the app started, in plain words, once.
    pub fn notes(&self) -> Vec<String> {
        self.0.take_notes()
    }

    /// What the module does on a server and can't do here: a title, and why. None of it is on a page as
    /// something to choose; an app may say it on a page of its own.
    pub fn absent(&self) -> Vec<(String, String)> {
        own::needs(&self.0)
    }

    /// Opens one file straight from the disk, as a double click, a drop or the command line asks, and
    /// gives its place in the app for [`visit`](Self::visit). Its folder isn't scanned and becomes no
    /// folder of the app's; the module may read the files beside it. Where the person stopped in it is
    /// there again, also after it was moved. A file the module doesn't open is 415.
    pub async fn open(&self, file: &Path) -> Result<String, Problem> {
        self.0.open(file).await
    }

    /// Opens what the system or another start of the app hands over: files of this computer, or places in
    /// the app. Each comes as [`Event::Go`], or as a [`Note`] saying why it can't be opened. Call it in the
    /// app's tokio runtime.
    pub fn hand(&self, what: Vec<String>) {
        let core = self.0.clone();
        tokio::spawn(async move {
            for w in what {
                match core.place(&w).await {
                    Ok(route) => core.say(Event::Go { route, present: String::new() }),
                    Err(p) => core.say(Event::Note(Note { tone: "warning".into(), ..Note::of(&p) })),
                }
            }
        });
    }

    /// What an address in a page gives: a picture (`/api/app/picture/…`), a page or a picture of a
    /// [`Book`](crate::Book), or what the module serves itself (`/api/v2/modules/…`), read as the person. `headers` may ask for a range. Addresses of the web
    /// aren't the app's: get those yourself.
    pub async fn get(&self, address: &str, headers: &HeaderMap) -> Result<Response<Body>, Problem> {
        self.0.get(address, headers).await
    }

    /// Opens a socket to one of the module's routes that say `x-witty-socket`, for the person: what a
    /// view does with `witty.socket`, for an app that draws the module itself. `operation` is the route's
    /// `operationId`, and `path` and `query` are what stands in its address. The module's limits for
    /// sockets, its permissions and its parental switches hold here as they do for a view.
    pub async fn socket(
        &self,
        operation: &str,
        path: BTreeMap<String, String>,
        query: BTreeMap<String, String>,
    ) -> Result<Socket, Problem> {
        let w = SocketWanted { view: String::new(), operation: operation.to_owned(), path, query };
        Ok(self.0.host.socket_for(&self.0.me, &w).await?.here())
    }

    /// Reads all of what [`get`](Self::get) gives: a picture an app draws itself.
    pub async fn read(&self, address: &str) -> Result<Vec<u8>, Problem> {
        let answer = self.0.get(address, &HeaderMap::new()).await?;
        if !answer.status().is_success() {
            return Err(Problem::new(
                answer.status().as_u16(),
                "WM4001",
                "It can't be read",
                format!("the answer was {}", answer.status()),
            ));
        }
        let bytes = axum::body::to_bytes(answer.into_body(), MOST_READ).await;
        bytes.map(Into::into).map_err(|e| Problem::unreachable(e.to_string()))
    }
}

/// The most bytes [`App::read`] takes: a scanned page can be large.
const MOST_READ: usize = 64 << 20;

/// The module's screens, with the app's own pages beside them.
fn screens(setup: &Setup, notes: &mut Vec<String>) -> ModuleSet {
    let m = &setup.manifest;
    let mut uis = Vec::new();
    for file in m.ui.documents.iter().flat_map(|p| witty_manifest::files(&setup.dir, p)) {
        match witty_screens_kit::open(&setup.dir, &file) {
            (Some(f), _) => {
                if let witty_screens_kit::Content::Module(ui) = f.content {
                    uis.push(*ui);
                }
            }
            (None, found) => {
                notes
                    .push(format!("The screens in {file} can't be read: {}", found.first().map(|d| d.message.clone()).unwrap_or_default()));
            }
        }
    }
    for ui in &mut uis {
        ui.resolve(|id| setup.routes.iter().flat_map(|d| &d.ops).find(|o| o.id == id).map(|o| (o.method.clone(), o.path.clone())));
    }
    let source =
        |kind: &&str| SourceSpec { kind: (*kind).into(), label: (*kind).into(), yields: vec!["view".into()], ..SourceSpec::default() };
    uis.push(ModuleUi {
        sdui: witty_screens::VERSION,
        module: own::MODULE.into(),
        sources: own::SOURCES.iter().map(source).collect(),
        // So an item that leads to a view or a page of the app keeps its link.
        routes: own::ROUTES
            .iter()
            .map(|(pattern, page)| RouteSpec { pattern: (*pattern).into(), page: (*page).into(), ..RouteSpec::default() })
            .collect(),
        commands: own::COMMANDS
            .iter()
            .map(|c| CommandSpec { op: format!("{}:{c}", own::MODULE), label: (*c).into(), ..CommandSpec::default() })
            .collect(),
        ..ModuleUi::default()
    });
    let kinds = m.extends.scan.iter().flat_map(|s| &s.library_kinds);
    ModuleSet::new(uis).with_views(&m.id, m.views.iter().map(|(n, v)| (n.as_str(), v.title.as_str()))).with_library_kinds(&m.id, kinds)
}

/// Passes on what happens in the host to the pages that are open. Both wait until something does.
fn tell(core: &Arc<Core>) {
    let (weak, mut heard) = (Arc::downgrade(core), core.host.heard());
    tokio::spawn(async move {
        loop {
            let e = match heard.recv().await {
                Ok(e) => e,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            let Some(c) = weak.upgrade() else { return };
            c.heard(&e);
        }
    });
    let (weak, mut record) = (Arc::downgrade(core), core.host.record().follow());
    tokio::spawn(async move {
        loop {
            let e = match record.recv().await {
                Ok(e) => e,
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            let Some(c) = weak.upgrade() else { return };
            match e.kind {
                Kind::Emitted => c.happened(e.data["type"].as_str().unwrap_or_default()),
                Kind::Notification => {
                    let text = |k: &str| e.data[k].as_str().unwrap_or_default().to_owned();
                    c.say(Event::Note(Note { title: text("title"), link: text("link"), ..Note::new(text("body"), "") }));
                }
                Kind::State if matches!(e.data["state"].as_str(), Some("waiting" | "disabled")) => {
                    let gone = e.data["state"] == "disabled";
                    let text = if gone {
                        format!("{} stopped working too often. Quit the app and start it again.", c.name)
                    } else {
                        format!("A part of {} stopped, and starts again in a moment.", c.name)
                    };
                    let detail = e.data["why"].as_str().unwrap_or_default().to_owned();
                    c.say(Event::Note(Note { detail, ..Note::new(text, if gone { "danger" } else { "warning" }) }));
                }
                _ => {}
            }
        }
    });
}

impl Core {
    /// Tells everyone who listens.
    pub fn say(&self, news: Event) {
        if let Err(broadcast::error::SendError(e)) = self.news.send(news) {
            // Nobody listens yet. Where to go waits for them; the rest they find as they start.
            if matches!(e, Event::Go { .. } | Event::Note(_)) {
                locked(&self.waiting).push(e);
            }
        }
    }

    /// Notes what a page's live section follows, so its happening is told.
    pub fn follow(&self, topic: &str) {
        locked(&self.topics).entry(topic.to_owned()).or_insert(f64::NEG_INFINITY);
    }

    /// Something happened. Only what a page follows is told.
    fn happened(&self, topic: &str) {
        let followed = locked(&self.topics).get_mut(topic).map(|at| *at = clock()).is_some();
        if followed {
            self.say(Event::Live { topic: topic.into() });
        }
    }

    /// What pages follow that has happened since then.
    pub fn since(&self, then: f64) -> Vec<String> {
        locked(&self.topics).iter().filter(|(_, at)| **at >= then).map(|(t, _)| t.clone()).collect()
    }

    /// What happens from now on, after what waited for someone to listen.
    pub fn news(&self) -> Events {
        let now = self.news.subscribe();
        Events { waited: std::mem::take(&mut *locked(&self.waiting)).into(), now }
    }

    fn heard(self: &Arc<Self>, e: &module::Event) {
        use api::events as ev;
        self.happened(&e.r#type);
        let library = e.data["library"].as_str().unwrap_or_default().to_owned();
        let running = match e.r#type.as_str() {
            ev::LIBRARY_SCAN_STARTED => {
                locked(&self.scans).insert(library.clone(), Progress::default());
                true
            }
            ev::LIBRARY_SCAN_PROGRESS => {
                let n = |k: &str| e.data[k].as_i64().unwrap_or_default();
                locked(&self.scans).insert(library.clone(), Progress { done: n("done"), found: n("found") });
                true
            }
            ev::LIBRARY_SCAN_FINISHED => {
                locked(&self.scans).remove(&library);
                self.settle_later();
                false
            }
            // A picture that came for one, or a file that was opened: what is shown of it is asked again.
            ev::LIBRARY_ITEM_ADDED | ev::LIBRARY_ITEM_CHANGED => return self.say(Event::Changed),
            _ => return,
        };
        let name = self.config().folders.iter().find(|f| witty_host::folder_library_id(&f.path) == library).map(|f| f.name.clone());
        let at = locked(&self.scans).get(&library).copied().unwrap_or_default();
        self.say(Event::Scan { library: number(&library).to_string(), name, running, done: at.done, found: at.found });
    }

    /// The scan of a library that runs now.
    pub fn scan(&self, library: &str) -> Option<Progress> {
        locked(&self.scans).get(library).copied()
    }

    pub fn scanning(&self) -> bool {
        !locked(&self.scans).is_empty()
    }

    pub fn config(&self) -> Config {
        locked(&self.config).clone()
    }

    /// Changes what the app remembers and writes it. What can't be written isn't changed.
    pub fn change(&self, f: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut now = locked(&self.config);
        let mut next = now.clone();
        f(&mut next);
        next.save(&self.setup.data.join("app.json"))?;
        *now = next;
        Ok(())
    }

    /// What went wrong as the app started, once.
    pub fn take_notes(&self) -> Vec<String> {
        std::mem::take(&mut *locked(&self.notes))
    }

    pub fn cursor(&self, key: &str) -> Option<String> {
        locked(&self.cursors).get(key).cloned()
    }

    pub fn keep_cursor(&self, key: String, next: String) {
        let mut all = locked(&self.cursors);
        if all.len() >= 512 {
            all.clear();
        }
        all.insert(key, next);
    }

    /// The host's API as the app itself calls it, for the person.
    pub fn client(&self) -> api::HostClient {
        self.host.client_with(Some(&self.me), &OWN.map(String::from))
    }

    /// The kinds of library the module scans.
    pub fn kinds(&self) -> &[String] {
        self.setup.manifest.extends.scan.as_ref().map_or(&[], |s| &s.library_kinds)
    }

    /// The person's folders, and the libraries the module made itself. Where single files were opened
    /// is none of them.
    pub async fn libraries(&self) -> Vec<api::Library> {
        let loose = self.host.loose_libraries();
        let mut all = self.client().list_libraries().await.map(|l| l.libraries).unwrap_or_default();
        all.retain(|l| !loose.contains(&l.id));
        self.shelves.store(!all.is_empty(), Ordering::Relaxed);
        all
    }

    /// The library of an item, also of a file that was opened on its own.
    pub async fn whose(&self, i: &api::Item) -> Option<api::Library> {
        self.client().list_libraries().await.ok()?.libraries.into_iter().find(|l| l.id == i.library)
    }

    /// Whether the app has what a server's pages of libraries show: folders the module scans, or
    /// libraries it made itself.
    pub fn has_shelves(&self) -> bool {
        !self.kinds().is_empty() || self.shelves.load(Ordering::Relaxed)
    }

    /// The programs a server could start that are here (`tool:ffmpeg`), by name.
    pub fn tools(&self) -> Vec<String> {
        let m = &self.setup.manifest;
        let named = m.permission("programs").into_iter().flat_map(|p| &p.programs).filter_map(|p| p.strip_prefix("tool:"));
        let mut all: Vec<String> = named.filter(|t| self.host.has_program(&format!("tool:{t}"))).map(str::to_owned).collect();
        all.dedup();
        all
    }

    /// A library by the number pages know it by, or by the host's own id.
    pub async fn library(&self, id: &str) -> Option<api::Library> {
        self.libraries().await.into_iter().find(|l| l.id == id || number(&l.id).to_string() == id)
    }

    /// What the module is given in place of a library's number: the host's id of it, which is what
    /// its own calls take.
    pub async fn real(&self, params: &mut BTreeMap<String, Value>) {
        if !params.contains_key("library") {
            return;
        }
        let said = params["library"].as_str().map_or_else(|| params["library"].to_string(), str::to_owned);
        if let Some(l) = self.library(&said).await {
            params.insert("library".into(), l.id.into());
        }
    }

    pub async fn item(&self, id: &str) -> Result<api::Item, Problem> {
        let q = api::GetItemParams { detail: Some(true), watched_by: Some(ME.into()) };
        self.client().get_item(id, &q).await
    }

    /// Adds a folder the person chose, and scans it while the app goes on.
    pub fn add_folder(self: &Arc<Self>, f: Folder) -> Result<(), String> {
        self.change(|c| {
            c.folders.push(f.clone());
            c.welcomed = true;
        })?;
        let core = self.clone();
        tokio::spawn(async move {
            if let Err(p) = core.host.add_folder_library(&f.name, &f.kind, &f.path).await {
                core.say(Event::Note(Note::new(format!("{} couldn't be read: {}", f.name, p.detail), "danger")));
            }
            core.say(Event::Changed);
        });
        Ok(())
    }

    /// Takes a folder out of the app. The files in it stay.
    pub fn remove_folder(&self, path: &Path) -> Result<(), String> {
        self.change(|c| c.folders.retain(|f| f.path != path))?;
        let _ = self.host.remove_library(&witty_host::folder_library_id(path)); // one that wasn't there as the app started has none
        self.say(Event::Changed);
        Ok(())
    }

    /// Scans a library again, or all of them, while the app goes on.
    pub fn rescan(self: &Arc<Self>, library: Option<&str>) {
        for f in self.config().folders {
            let id = witty_host::folder_library_id(&f.path);
            if library.is_none_or(|l| l == id || l == number(&id).to_string()) && self.scan(&id).is_none() {
                let core = self.clone();
                tokio::spawn(async move {
                    if let Err(p) = core.host.rescan(&id).await {
                        core.say(Event::Note(Note::new(format!("{} couldn't be read: {}", f.name, p.detail), "danger")));
                    }
                });
            }
        }
    }

    /// The place in the app for what was asked: a place already, or a file of this computer.
    async fn place(&self, what: &str) -> Result<String, Problem> {
        let there = Path::new(what);
        // A place in the app starts with a slash too, so a file wins only when it is there.
        if what.starts_with('/') && !what.starts_with("//") && !there.is_file() {
            return Ok(what.to_owned());
        }
        self.open(there).await
    }

    async fn open(&self, file: &Path) -> Result<String, Problem> {
        let i = self.host.open_file(file).await?;
        self.known(&i.id).await;
        // It opens all the same, and what waits for it is tried again the next time.
        if let Err(p) = self.settle().await {
            self.say(Event::Note(Note { tone: "warning".into(), ..Note::of(&p) }));
        }
        let id = witty_api::rt::escape(&i.id);
        // Without a view that opens it, the module's page for such an item shows it.
        Ok(if self.opens(&i).is_some() { format!("/play/{id}") } else { format!("/item/{id}") })
    }

    async fn get(&self, address: &str, headers: &HeaderMap) -> Result<Response<Body>, Problem> {
        let gone = || Problem::new(404, "WM4001", "It isn't there", format!("{address} isn't in the app"));
        if let Some(said) = self.playing(address) {
            return said;
        }
        let (path, query) = crate::visit::split(address);
        if let Some(of) = path.strip_prefix("/api/app/picture/") {
            let (item, kind) = of.split_once('/').ok_or_else(gone)?;
            let item = percent_encoding::percent_decode_str(item).decode_utf8_lossy();
            let width = query.get("w").or_else(|| query.get("width")).and_then(|w| w.parse().ok());
            // The host makes an address with a ticket for a picture, which it is then asked for with.
            let made = self.host.image_url("", &self.me, &item, kind, width)?;
            let ticket = crate::visit::split(&made).1.remove("ticket").ok_or_else(gone)?;
            let (kind, bytes) = self.host.picture(&item, &ticket)?;
            let r = Response::builder().header(header::CONTENT_TYPE, kind).body(Body::from(bytes));
            return r.map_err(|e| Problem::mismatch(e.to_string()));
        }
        if path.starts_with("/api/reader/") || address.starts_with("data:image/") {
            let (kind, bytes) = crate::book::picture(self, address).await?;
            let r = Response::builder().header(header::CONTENT_TYPE, kind).body(Body::from(bytes));
            return r.map_err(|e| Problem::mismatch(e.to_string()));
        }
        let base = format!("/api/v2/modules/{}/", self.setup.manifest.id);
        // Its own slash stays, as the module's routes start with one.
        let path = address.strip_prefix(&base).map(|p| format!("/{p}")).ok_or_else(gone)?;
        let mut ask = Request::get(path);
        // Never a cookie of the app's: the module has nothing to do with it.
        for k in [header::RANGE, header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE, header::ACCEPT] {
            if let Some(v) = headers.get(&k) {
                ask = ask.header(k, v);
            }
        }
        let ask = ask.body(Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?;
        let mut a = self.host.request(Some(&self.me), ask).await?;
        let h = a.headers_mut();
        h.remove(header::SET_COOKIE);
        // Where it is shown at an address of the app's, a page in it must not run as the app's.
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; sandbox"));
        h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        Ok(a)
    }

    /// How an item opens: in one of the module's views, or at the module's own page for it.
    pub fn opens(&self, i: &api::Item) -> Option<Opens> {
        if let Some(r) = i.play_route.as_ref().filter(|r| !r.is_empty()) {
            return Some(Opens::Route(r.clone()));
        }
        let e = &self.setup.manifest.extends;
        if let Some(p) = e.players.iter().find(|p| p.media_kinds.contains(&i.kind)) {
            if p.open {
                return Some(Opens::Shared);
            }
            if !p.view.is_empty() {
                return Some(Opens::Player(p.view.clone()));
            }
        }
        let name = i.files.first().map(|f| f.path.rsplit('/').next().unwrap_or(&f.path)).unwrap_or_default();
        let format = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        e.readers.iter().find(|r| r.formats.iter().any(|f| f.eq_ignore_ascii_case(&format))).map(|r| Opens::Reader(r.view.clone()))
    }

    /// An item of a folder as pages show it.
    pub fn shown(&self, i: &api::Item) -> Shown {
        let d = i.detail.clone().unwrap_or_default();
        let watched = i.watched.first();
        let own =
            |k: &str| i.fields.iter().find(|(f, _)| f.rsplit('.').next() == Some(k)).and_then(|(_, v)| v.as_str()).unwrap_or_default();
        let runtime = d.runtime.unwrap_or_default();
        let position = watched.and_then(|w| w.position).unwrap_or_default();
        let mut s = Shown {
            id: i.id.clone(),
            kind: i.kind.clone(),
            kinds: i.module_kind.iter().cloned().collect(),
            title: i.title.clone(),
            overview: [own("overview"), own("description")].into_iter().find(|t| !t.is_empty()).unwrap_or_default().into(),
            artist: [own("artist"), own("author")].into_iter().find(|t| !t.is_empty()).unwrap_or_default().into(),
            year: i.year.or(d.year).unwrap_or_default(),
            rating: d.score.unwrap_or_default(),
            content_rating: d.certificate.unwrap_or_default(),
            runtime_sec: runtime,
            genres: d.genres,
            studio: d.studio.unwrap_or_default(),
            season: d.season.unwrap_or_default(),
            episode: d.episode.unwrap_or_default(),
            show_title: d.show.map(|s| s.title).unwrap_or_default(),
            watched: watched.is_some_and(|w| w.done),
            resume_sec: position,
            progress: if runtime > 0.0 { (position / runtime).clamp(0.0, 1.0) } else { 0.0 },
            route: format!("/item/{}", witty_api::rt::escape(&i.id)),
            ..Shown::default()
        };
        if let Some(p) = &i.pictures {
            for (kind, there) in [("poster", &p.poster), ("backdrop", &p.backdrop), ("logo", &p.logo), ("thumbnail", &p.thumbnail)] {
                if there.is_some() {
                    s.images.insert(kind.into(), format!("/api/app/picture/{}/{kind}", witty_api::rt::escape(&i.id)));
                }
            }
        }
        s.can.push("watched".into());
        match self.opens(i) {
            Some(Opens::Route(r)) => s.play_route = r,
            Some(_) => s.play_id.clone_from(&i.id),
            None => return s,
        }
        s.can.push("play".into());
        s
    }

    /// Whether an entry of `extends.actions` is for a thing of these kinds.
    pub fn action_fits(a: &witty_manifest::Contribution, library_kind: &str, media_kind: &str) -> bool {
        let fits = |kinds: &[String], k: &str| kinds.is_empty() || kinds.iter().any(|x| x == k);
        fits(&a.library_kinds, library_kind) && (a.on != "item" || fits(&a.media_kinds, media_kind))
    }

    pub fn options(list: impl IntoIterator<Item = (String, String)>) -> Vec<EnumOption> {
        list.into_iter().map(|(value, label)| EnumOption { value, label, ..EnumOption::default() }).collect()
    }
}

/// How an item opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Opens {
    /// The app's own player, with what the module says to play.
    Shared,
    /// One of the module's players.
    Player(String),
    /// One of its readers.
    Reader(String),
    /// A place the module gave the item.
    Route(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_has_the_same_number_every_time_and_one_a_page_can_hold() {
        assert_eq!(number("7"), 7);
        assert_eq!(number("held-music"), number("held-music"));
        assert!((0..1 << 53).contains(&number("held-music")) && number("a") != number("b"));
    }
}
