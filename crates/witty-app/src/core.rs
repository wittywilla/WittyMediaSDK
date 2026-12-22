// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module running on its own: WittyHost over the person's folders, the module's screens, and what
//! the app tells its page as things happen.

use crate::{
    config::{Config, Folder},
    extras::Extras,
    own, paths,
    visit::Visits,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};
use tokio::sync::broadcast;
use witty_api::{Problem, host as api, module};
use witty_diag::Severity;
use witty_host::{Kind, Options, Readers, WittyHost};
use witty_manifest::Manifest;
use witty_screens::{
    EnumOption, Item as Shown, ModuleSet, ModuleUi, RouteSpec,
    catalogue::{CommandSpec, SourceSpec},
};
use witty_screens_text::Text;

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
    /// What the module adds for its app.
    pub extras: Extras,
    /// Where the app keeps its things.
    pub data: PathBuf,
}

impl Setup {
    /// Reads the module of a folder, which holds its programs as a package does (`bin/<platform>/`).
    /// `data` is where the app keeps its things: the system's usual place without it. What is wrong is
    /// said in words for whoever starts the app.
    pub fn open(dir: &Path, data: Option<PathBuf>) -> Result<Self, String> {
        let dir = crate::config::whole(dir).map_err(|e| format!("There is no module in {}: {e}", dir.display()))?;
        let checked = witty_manifest::check(&dir, None);
        let wrong: Vec<String> = checked.found.iter().filter(|d| d.severity == Severity::Error).map(ToString::to_string).collect();
        let manifest =
            checked.manifest.filter(|_| wrong.is_empty()).ok_or_else(|| format!("The module can't be read.\n{}", wrong.join("\n")))?;
        let mut commands = BTreeMap::new();
        let platform = witty_hostkit::process::platform();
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

    /// A module whose programs were built apart from its folder, as `witty app` does.
    pub fn with(
        dir: PathBuf,
        manifest: Manifest,
        routes: Option<witty_doc::Doc>,
        commands: BTreeMap<String, Vec<String>>,
        programs: BTreeMap<String, PathBuf>,
        data: Option<PathBuf>,
    ) -> Result<Self, String> {
        let extras = Extras::read(&dir)?;
        let name = if extras.name.is_empty() { &manifest.name } else { &extras.name };
        let data = data
            .or_else(|| paths::data(&manifest.id, name))
            .ok_or_else(|| format!("This computer doesn't say where your files are kept. Set {} to a folder.", paths::DATA))?;
        let tools = paths::packed_tools(&dir);
        Ok(Self { dir, manifest, routes, commands, programs, tools, extras, data })
    }

    /// What the app is called.
    pub fn name(&self) -> &str {
        if self.extras.name.is_empty() { &self.manifest.name } else { &self.extras.name }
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
    pub text: Mutex<Text>,
    /// `http://127.0.0.1:1234`, once the door is open.
    pub base: OnceLock<String>,
    config: Mutex<Config>,
    scans: Mutex<BTreeMap<String, Progress>>,
    /// What went wrong as the app started, until it has been read.
    notes: Mutex<Vec<String>>,
    /// Where the page of a source of the module's goes on, by the source and how far in it is.
    cursors: Mutex<HashMap<String, String>>,
    news: broadcast::Sender<Value>,
    /// What there was to open before a page was there to open it.
    waiting: Mutex<Vec<Value>>,
}

/// The app's core. Clones are the same one.
#[derive(Clone)]
pub struct App(pub(crate) Arc<Core>);

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("module", &self.0.setup.manifest.id).finish_non_exhaustive()
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A number for a library, which pages know it by: the same one every time.
pub(crate) fn number(id: &str) -> i64 {
    if let Ok(n) = id.parse::<i64>() {
        return n;
    }
    if let Some(n) = id.strip_prefix("folder-").and_then(|h| i64::from_str_radix(h, 16).ok()) {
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
        o.readers = Readers::kept(setup.data.join("places.json"));
        o.tools.clone_from(&setup.tools);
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
        let host = WittyHost::start(o).map_err(|p| format!("{} couldn't start. {}: {}", setup.name(), p.title, p.detail))?;
        let core = Arc::new(Core {
            name: setup.name().to_owned(),
            host,
            ui,
            setup,
            me,
            visits: Visits::default(),
            text: Mutex::default(),
            base: OnceLock::new(),
            config: Mutex::new(config),
            scans: Mutex::default(),
            notes: Mutex::new(notes),
            cursors: Mutex::default(),
            news: broadcast::channel(256).0,
            waiting: Mutex::default(),
        });
        tell(&core);
        Ok(Self(core))
    }

    /// Stops the module: its processes are asked to end, and what they keep is written.
    pub async fn stop(&self) {
        self.0.say(json!({"type": "quit"}));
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

    /// Opens places in the app, or files of this computer, in the page that shows.
    pub fn open(&self, what: &[String]) {
        let core = self.0.clone();
        let what = what.to_vec();
        tokio::spawn(async move {
            for w in what {
                match core.place(&w).await {
                    Ok(route) => core.say(json!({"type": "go", "route": route})),
                    Err(why) => core.say(json!({"type": "note", "text": why, "tone": "warning"})),
                }
            }
        });
    }
}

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
    ModuleSet::new(uis).with_views(&m.id, m.views.iter().map(|(n, v)| (n.as_str(), v.title.as_str())))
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
                Kind::Notification => {
                    let text = |k: &str| e.data[k].as_str().unwrap_or_default().to_owned();
                    c.say(json!({"type": "note", "title": text("title"), "text": text("body"), "link": text("link")}));
                }
                Kind::State if matches!(e.data["state"].as_str(), Some("waiting" | "disabled")) => {
                    let gone = e.data["state"] == "disabled";
                    let text = if gone {
                        format!("{} stopped working too often. Quit the app and start it again.", c.name)
                    } else {
                        format!("A part of {} stopped, and starts again in a moment.", c.name)
                    };
                    c.say(json!({"type": "note", "text": text, "detail": e.data["why"], "tone": if gone { "danger" } else { "warning" }}));
                }
                _ => {}
            }
        }
    });
}

impl Core {
    /// Tells every page that is open.
    pub fn say(&self, news: Value) {
        if let Err(e) = self.news.send(news) {
            // Nobody listens yet. Where to go waits for the page; the rest it finds as it opens.
            if matches!(e.0["type"].as_str(), Some("go" | "note")) {
                locked(&self.waiting).push(e.0);
            }
        }
    }

    /// What happens from now on, after what waited for a page.
    pub fn news(&self) -> (Vec<Value>, broadcast::Receiver<Value>) {
        let now = self.news.subscribe();
        (std::mem::take(&mut *locked(&self.waiting)), now)
    }

    fn heard(&self, e: &module::Event) {
        use api::events as ev;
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
                false
            }
            _ => return,
        };
        let name = self.config().folders.iter().find(|f| witty_host::folder_library_id(&f.path) == library).map(|f| f.name.clone());
        let at = locked(&self.scans).get(&library).copied().unwrap_or_default();
        self.say(json!({"type": "scan", "library": number(&library).to_string(), "name": name, "running": running, "done": at.done, "found": at.found}));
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

    pub async fn libraries(&self) -> Vec<api::Library> {
        self.client().list_libraries().await.map(|l| l.libraries).unwrap_or_default()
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
                core.say(json!({"type": "note", "text": format!("{} couldn't be read: {}", f.name, p.detail), "tone": "danger"}));
            }
            core.say(json!({"type": "changed"}));
        });
        Ok(())
    }

    /// Takes a folder out of the app. The files in it stay.
    pub fn remove_folder(&self, path: &Path) -> Result<(), String> {
        self.change(|c| c.folders.retain(|f| f.path != path))?;
        let _ = self.host.remove_library(&witty_host::folder_library_id(path)); // one that wasn't there as the app started has none
        self.say(json!({"type": "changed"}));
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
                        core.say(json!({"type": "note", "text": format!("{} couldn't be read: {}", f.name, p.detail), "tone": "danger"}));
                    }
                });
            }
        }
    }

    /// The place in the app for what was asked: a place already, or the item of a file of this computer.
    pub async fn place(&self, what: &str) -> Result<String, String> {
        let there = Path::new(what);
        // A place in the app starts with a slash too, so a file wins only when it is there.
        if what.starts_with('/') && !what.starts_with("//") && !there.is_file() {
            return Ok(what.to_owned());
        }
        let file = crate::config::whole(there).map_err(|_| format!("There is no file {what}."))?;
        let folder = self.config().folders.into_iter().find(|f| file.starts_with(&f.path));
        let Some(f) = folder else {
            return Err(format!("{} isn't in a folder the app has. Add its folder in Settings to open it.", file.display()));
        };
        let inside = file.strip_prefix(&f.path).unwrap_or(&file).to_string_lossy().replace('\\', "/");
        let mut q = api::ListItemsParams { library: Some(witty_host::folder_library_id(&f.path)), limit: Some(100), ..Default::default() };
        loop {
            let page = self.client().list_items(&q).await.map_err(|p| p.detail)?;
            if let Some(i) = page.items.iter().find(|i| i.files.iter().any(|f| f.path == inside)) {
                return Ok(format!("/play/{}", witty_api::rt::escape(&i.id)));
            }
            match page.next {
                Some(next) => q.cursor = Some(next),
                None => return Err(format!("{} hasn't been read yet, or isn't a file {} opens.", file.display(), self.name)),
            }
        }
    }

    /// How an item opens: in one of the module's views, or at the module's own page for it.
    pub fn opens(&self, i: &api::Item) -> Option<Opens> {
        if let Some(r) = i.play_route.as_ref().filter(|r| !r.is_empty()) {
            return Some(Opens::Route(r.clone()));
        }
        let e = &self.setup.manifest.extends;
        if let Some(p) = e.players.iter().find(|p| p.media_kinds.contains(&i.kind)) {
            return Some(Opens::Player(p.view.clone()));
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
        assert_eq!(number("folder-0000000000ff"), 255);
        assert_eq!(number("held-music"), number("held-music"));
        assert!((0..1 << 53).contains(&number("held-music")) && number("a") != number("b"));
    }
}
