// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API, from made-up people and items.

use crate::{
    Kind, Options, Weak,
    disk::ScanBytes,
    facets::{self, Wanted},
    failed,
    held::Held,
    made, people, transcode,
};
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use witty_api::{
    Problem,
    host::*,
    module::{self, Person},
};
use witty_hostkit::token::{self, Claims};

/// Everything the host keeps. What is serialised is kept between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub settings: BTreeMap<String, Value>,
    /// What each person has set for themselves, by the person's id: only what they changed.
    pub mine: BTreeMap<String, BTreeMap<String, Value>>,
    pub secrets: BTreeMap<String, String>,
    pub store: BTreeMap<String, (i64, Value)>,
    /// What modules recorded of how far each person got in each item (putHistory), by person and item.
    pub history: BTreeMap<String, BTreeMap<String, Recorded>>,
    /// What each person reacted to each item (putItemReaction): -1, or 1; 0 is left out. By person and item.
    pub reactions: BTreeMap<String, BTreeMap<String, i64>>,
    /// The keys an administrator set (putSettings, [`WittyHost::set_settings`](crate::WittyHost::set_settings)), not the ones that only have their default.
    pub set: std::collections::BTreeSet<String>,
    /// The module's id.
    #[serde(skip)]
    pub module: String,
    /// Where each person stopped in what the module plays by a key of its own (`Playing.keep`), in
    /// seconds, by person and key.
    pub kept: BTreeMap<String, BTreeMap<String, f64>>,
    /// The collections a test made, with whose each is ([`Options::collection`]).
    #[serde(skip)]
    collections: Vec<crate::Collection>,
    /// The extras of titles, the made-up ones and those a test gave ([`Options::extra`]).
    #[serde(skip)]
    extras: Vec<(String, String, ItemExtraKind)>,
    #[serde(skip)]
    pub people: Vec<Person>,
    #[serde(skip)]
    items: Vec<Item>,
    /// The server's own folders: where it keeps what the module has, and the module's package.
    #[serde(skip)]
    pub own: Vec<PathBuf>,
    /// The disc detail a test gave to items, by item id.
    #[serde(skip)]
    discs: BTreeMap<String, ItemDisc>,
    /// The files the host sent to the module's scanIdentify, newest last.
    #[serde(skip)]
    sent: Vec<Sent>,
    /// The files a test put beside the sent ones ([`WittyHost::scan_folder_file`](crate::WittyHost::scan_folder_file)).
    #[serde(skip)]
    beside: Vec<Sent>,
    /// The files the module wrote beside items (writeBeside), as (item id, file name). Only these may
    /// the module read, overwrite or delete.
    pub wrote: std::collections::BTreeSet<(String, String)>,
    /// Where the test library's item folders are: the folder of an item is `item-<id>` in it.
    #[serde(skip)]
    pub library_dir: Option<PathBuf>,
    /// How far a test moved the clock on ([`WittyHost::advance`](crate::WittyHost::advance)).
    #[serde(skip)]
    skew: Duration,
    /// The bytes of files a test gave, by item id and the file's path.
    #[serde(skip)]
    given: BTreeMap<(String, String), Vec<u8>>,
    /// The libraries that hold only files opened one at a time ([`WittyHost::open_file`](crate::WittyHost::open_file)):
    /// nothing scans or watches them.
    #[serde(skip)]
    pub loose: std::collections::BTreeSet<String>,
    /// The folder of each folder library, by the library's id: its items' files are read from there.
    #[serde(skip)]
    pub disk: BTreeMap<String, PathBuf>,
    /// The hashes a scan made of a folder library's files, by library and path, with the size and
    /// modified time they were made for: a file that hasn't changed isn't read again.
    #[serde(skip)]
    pub hashed: BTreeMap<(String, String), (u64, Option<jiff::Timestamp>, module::Hashes)>,
    #[serde(skip)]
    libraries: Vec<Library>,
    /// The libraries the module holds, with their items.
    pub held: Vec<Held>,
    /// Counts the ids the host gives to what the module makes.
    pub next_id: u64,
    /// Counts the ids the host gives to pictures a module sets, from 5000.
    pub next_picture: u64,
    /// What the module said of its own version (reportVersion), oldest first.
    #[serde(skip)]
    pub reports: Vec<VersionReport>,
    /// The module's audit rows, oldest first.
    pub audit: Vec<AuditRow>,
    /// The most sessions and recordings at once ([`Options::most_sessions`]).
    #[serde(skip)]
    pub most_sessions: usize,
    /// The transcode sessions that are running.
    #[serde(skip)]
    pub streams: BTreeMap<String, transcode::Stream>,
    /// The content ratings files were written with, by library and path.
    pub file_ratings: Vec<(String, String, RatingValue)>,
    /// The files written in a call for a person, by library and path.
    pub for_person: std::collections::BTreeSet<(String, String)>,
    /// The libraries a person who is no administrator may add files to: their id and the library's.
    #[serde(skip)]
    pub adders: std::collections::BTreeSet<(String, String)>,
    /// The log topics an administrator turned on.
    pub log_topics: Vec<String>,
    /// The host refuses what not every host can do with a picture
    /// ([`plain_pictures`](crate::Options::plain_pictures)).
    #[serde(skip)]
    pub plain: bool,
    /// The module that started each transcode session and recording, by session.
    #[serde(skip)]
    pub started_by: BTreeMap<String, String>,
    /// The play sessions that are running.
    #[serde(skip)]
    pub plays: BTreeMap<String, Play>,
    /// The screen time each person has used, in seconds.
    #[serde(skip)]
    pub screen: BTreeMap<String, f64>,
    /// The people who are signed out.
    #[serde(skip)]
    pub signed_out: std::collections::BTreeSet<String>,
    /// Who may see statistics, and how many readings have been given.
    #[serde(skip)]
    pub stats: crate::stats::Stats,
    #[serde(skip)]
    pub(crate) file: Option<PathBuf>,
    #[serde(skip)]
    pub schema: Option<Value>,
    /// Recordings going on, by session, with the feature route each reads, if it does.
    #[serde(skip)]
    pub recordings: BTreeMap<String, Option<transcode::FeatureRead>>,
    /// The items the module's scan hook identified.
    #[serde(skip)]
    pub identified: std::collections::BTreeSet<String>,
    /// Pictures the module put on items its scan hook identified, by item and kind: the picture's
    /// id, type and bytes.
    #[serde(skip)]
    pub identified_images: BTreeMap<(String, String), (String, &'static str, Vec<u8>)>,
    /// The pictures (item and kind) an administrator set by hand, which a module's own never replaces.
    #[serde(skip)]
    pub admin_pictures: std::collections::BTreeSet<(String, String)>,
    /// The items whose rating an administrator chose, which no module changes.
    pub admin_ratings: std::collections::BTreeSet<String>,
    /// The ratings the module gave items it identified, by item.
    pub item_ratings: BTreeMap<String, RatingValue>,
    /// The items whose kind an administrator chose, which no module changes.
    pub admin_kinds: std::collections::BTreeSet<String>,
    /// The items the module's scan hook described.
    #[serde(skip)]
    pub described: std::collections::BTreeSet<String>,
    /// The routes items play with, by item, as the module set them (setPlayRoute).
    pub play_routes: BTreeMap<String, SetRoute>,
    /// The times the module asked to be started at (putWake), by key. Kept, so a wake that comes
    /// due while the host is off fires when it starts.
    pub wakes: BTreeMap<String, Wake>,
    /// What the module's processes show on the Tasks page (putActivity), by key.
    #[serde(skip)]
    pub activities: BTreeMap<String, Activity>,
    /// The scans a test says are running, by library ([`WittyHost::scan_started`](crate::WittyHost::scan_started)).
    #[serde(skip)]
    pub scans: BTreeMap<String, ScanRun>,
    /// When each library's last scan ended.
    #[serde(skip)]
    pub scanned: BTreeMap<String, jiff::Timestamp>,
    /// Counts the ids of scans.
    #[serde(skip)]
    pub next_scan: u64,
    /// The tasks modules showed (createTask), oldest first, with the ones that ended.
    #[serde(skip)]
    pub tasks: Vec<Task>,
    /// Counts the ids of tasks.
    #[serde(skip)]
    pub next_task: u64,
    /// The pictures an identified file named in `artwork` that the host took in.
    #[serde(skip)]
    pub artwork: Vec<ScanArtwork>,
    /// How many play sessions are active on the server, as a test says ([`Options::playing`],
    /// [`WittyHost::set_playing`](crate::WittyHost::set_playing)). The host doesn't add up its own
    /// `plays` or `streams`: those are single sessions a test starts to try the module's calls,
    /// not the busyness of a server.
    #[serde(skip)]
    pub playing: u32,
    /// Whether requests count as coming from outside the home network
    /// ([`WittyHost::set_away`](crate::WittyHost::set_away)).
    #[serde(skip)]
    pub away: bool,
    /// Where devices reach the host ([`WittyHost::set_reached`](crate::WittyHost::set_reached)).
    #[serde(skip)]
    pub reached: Option<witty_api::module::Reached>,
    /// The wrong passwords people gave to confirm something.
    pub guesses: witty_hostkit::guess::Guesses,
    /// Whether the owner agreed to download logos, from [`Options::logo_consent`](crate::Options::logo_consent).
    #[serde(skip)]
    pub logo_consent: bool,
    /// Where the folders of the libraries the module holds are made (a library made with
    /// `folder: true` gets one named for its id).
    #[serde(skip)]
    pub files_root: Option<PathBuf>,
    /// The folder each library has, by library id: a held library's own, and the ones a test gave
    /// with [`WittyHost::give_library_folder`](crate::WittyHost::give_library_folder).
    #[serde(skip)]
    pub folders: BTreeMap<String, PathBuf>,
    /// The libraries that are read-only.
    #[serde(skip)]
    pub read_only: std::collections::BTreeSet<String>,
    /// The files the module wrote into libraries (putLibraryFile), by library and path: only these
    /// may it take away.
    pub written: std::collections::BTreeSet<(String, String)>,
    /// How many bytes the disk has room for, when a test says so; `None` is as much as there is.
    #[serde(skip)]
    pub room: Option<u64>,
    /// Whether a scan of a new file takes longer than the host waits for.
    #[serde(skip)]
    pub slow_scan: bool,
    /// The files whose scan hasn't finished: library, path and size.
    #[serde(skip)]
    pub scanning: Vec<(String, String, u64)>,
    /// When each job that has an `after` runs next, by its id, on the host's clock.
    #[serde(skip)]
    pub job_next: BTreeMap<String, Instant>,
    /// The files people uploaded for page commands ([`WittyHost::upload`](crate::WittyHost::upload)).
    #[serde(skip)]
    pub uploads: Vec<Upload>,
    /// Counts the ids of uploads.
    #[serde(skip)]
    pub next_upload: u64,
    /// How long things are kept, from [`Options::durations`](crate::Options::durations).
    #[serde(skip)]
    pub durations: crate::Durations,
}

/// A file a person uploaded for a page command.
#[derive(Debug, Clone)]
pub struct Upload {
    /// Its id, which the command gets in `params.upload`.
    pub id: String,
    /// Its original name, sanitised.
    pub name: String,
    /// What the app said it is.
    pub content_type: String,
    /// What is in it.
    pub bytes: axum::body::Bytes,
    /// When it came, by the host's clock.
    pub at: Instant,
    /// The module whose command got it: the only one that may read it.
    pub module: Option<String>,
    /// When that command answered, by the host's clock.
    pub answered: Option<Instant>,
}

/// An uploaded file's name as a module gets it: no folders, no control characters, at most 255
/// characters, and never empty.
pub fn upload_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).take(255).collect();
    let clean = clean.trim();
    if clean.is_empty() || clean == "." || clean == ".." { "upload".into() } else { clean.into() }
}

/// The name as the header carries it: percent-encoded as UTF-8 where it isn't plain ASCII, and `%`.
fn name_header(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_graphic() && b != b'%' || b == b' ' {
            out.push(char::from(b));
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// The most tasks a module may have open at once.
pub const MOST_TASKS: usize = 16;

/// A scan that is running.
#[derive(Debug, Clone)]
pub struct ScanRun {
    /// Its id.
    pub id: String,
    /// When it started.
    pub started: jiff::Timestamp,
    /// How many files it has looked at.
    pub done: i64,
    /// How many of them it has taken in.
    pub found: i64,
    /// How many files it will look at, once they are counted.
    pub total: Option<i64>,
    /// When the last library.scan.progress was sent, by the host's clock.
    pub told: Option<Instant>,
}

/// How a task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// It is going on.
    Running,
    /// It ended well.
    Done,
    /// It ended badly, or the module stopped.
    Failed,
    /// The module stopped it when it was cancelled.
    Cancelled,
}

/// A task a module shows on the server's Tasks page.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    /// Its id.
    pub id: String,
    /// The module that made it.
    pub module: String,
    /// The process that made it.
    pub process: String,
    /// What it is.
    pub title: String,
    /// A line more.
    pub detail: Option<String>,
    /// Whether the page offers to cancel it.
    pub cancellable: bool,
    /// How far it has got, 0 to 1, when that is known.
    pub progress: Option<f64>,
    /// How it stands.
    pub state: TaskState,
    /// A line on how it ended.
    pub result: Option<String>,
    /// The host made it for a diagnose (`extends.diagnose`), for the module to end with a report.
    pub diagnose: bool,
    /// What the diagnose found, given with state done.
    pub report: Option<DiagnoseReport>,
    /// The host failed it with WM4060: it had no patch for too long, or didn't stop when cancelled.
    pub stalled: bool,
    /// When it was last patched (or made), by the host's clock.
    pub last: Instant,
    /// When it was cancelled, by the host's clock.
    pub cancelled_at: Option<Instant>,
}

/// The most checks a diagnose report may have.
pub const MOST_CHECKS: usize = 500;

/// Checks a diagnose report against its schema's limits.
fn report_fits(r: &DiagnoseReport) -> Result<(), Problem> {
    let bad = |why: String| Err(Problem::mismatch(format!("report: {why}")));
    if !(1..=200).contains(&r.summary.chars().count()) {
        return bad("summary is 1 to 200 characters".into());
    }
    if r.checks.len() > MOST_CHECKS {
        return bad(format!("{} checks, and it holds at most {MOST_CHECKS}", r.checks.len()));
    }
    for (i, c) in r.checks.iter().enumerate() {
        let id = c.id.len() <= 64
            && c.id.starts_with(|x: char| x.is_ascii_lowercase() || x.is_ascii_digit())
            && c.id.chars().all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '.' || x == '-');
        if !id || !(1..=120).contains(&c.title.chars().count()) || c.detail.as_ref().is_some_and(|d| d.chars().count() > 1000) {
            return bad(format!("checks[{i}]: an id of a-z, 0-9, . and -, a title of 1 to 120 characters, a detail of at most 1000"));
        }
    }
    Ok(())
}

/// A picture an identified file named in `artwork`, which the host took in as its item's picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanArtwork {
    /// The library.
    pub library: String,
    /// The path of the file that was identified.
    pub path: String,
    /// The picture's kind: poster, backdrop, logo or thumbnail.
    pub kind: String,
    /// The path of the picture's file, with the name the file really has.
    pub file: String,
    /// How big it is.
    pub size: usize,
}

/// How long after scanIdentify sent a file the module may read it: ten minutes.
pub const SCAN_READ_FOR: Duration = Duration::from_secs(600);

/// The most readItemFile gives in one ranged call: 4 MiB.
pub const ITEM_READ_MOST: usize = 4 << 20;

/// The most readScanFile gives in one call: 1 MiB.
pub const SCAN_READ_MOST: usize = 1 << 20;

/// A file the host sent to the module's scanIdentify.
#[derive(Debug)]
pub struct Sent {
    library: String,
    path: String,
    at: Instant,
    bytes: ScanBytes,
}

/// The most wakes a module may have.
pub const MOST_WAKES: usize = 64;

/// The most activities a module may show at once.
pub const MOST_ACTIVITIES: usize = 16;

/// How far ahead a wake may be, in seconds: 366 days.
pub const FURTHEST_WAKE: i64 = 366 * 86_400;

/// A time the module asked to be started at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wake {
    /// When, in seconds since 1970.
    pub at: i64,
    /// The process to start; empty is the module's main one.
    pub process: String,
}

/// Something a module's process shows on the host's Tasks page as running.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// Its name, which the module chose.
    pub key: String,
    /// The process that set it. It goes when that process stops.
    pub process: String,
    /// What is going on.
    pub title: String,
    /// How far it has got, 0 to 1, when that is known.
    pub progress: Option<f64>,
    /// A line more.
    pub detail: Option<String>,
}

/// Checks a key of a wake or an activity: 1 to 64 characters of a-z, 0-9 and -.
fn key_fits(key: &str) -> Result<(), Problem> {
    let fine = (1..=64).contains(&key.len()) && key.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if fine { Ok(()) } else { Err(Problem::mismatch("key is 1 to 64 characters of a-z, 0-9 and -")) }
}

fn too_many(code: &str, title: &str, what: &str, most: usize) -> Problem {
    Problem::new(409, code, title, format!("the module may have at most {most} {what}")).fix("Remove one first.")
}

/// What a module recorded of a person's progress in an item: a part that is left out is as it was.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Recorded {
    /// Where they are, in seconds.
    pub position: Option<f64>,
    /// They finished it.
    pub done: Option<bool>,
    /// When it was last recorded.
    #[serde(default)]
    pub at: Option<jiff::Timestamp>,
}

/// The made-up people as a module sees them: with the module's own parental features that are
/// off for each, as the qualified ids `<module id>.<id>`.
fn module_people(m: &witty_manifest::Manifest, given: &[Person]) -> Vec<Person> {
    let declared: Vec<String> = m.declares.parental.iter().map(|n| format!("{}.{}", m.id, n.id)).collect();
    let mut all: Vec<Person> = if given.is_empty() { people().into() } else { given.to_vec() };
    for p in &mut all {
        p.limits = declared.iter().enumerate().filter(|(i, _)| made::parental_off(&p.id, *i)).map(|(_, id)| id.clone()).collect();
        p.limited = made::limited(p) || !p.limits.is_empty();
    }
    all
}

/// The bytes of the one made-up file every item has.
fn sample() -> Vec<u8> {
    (0..=255).cycle().take(64 << 10).collect()
}

/// A play session that is running.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Play {
    /// Who plays.
    pub person: String,
    /// Where they are.
    pub position: Option<f64>,
    /// Whether it is paused.
    pub paused: bool,
    /// What apps show plays now.
    pub title: String,
    /// The line under it.
    pub subtitle: Option<String>,
    /// The module's route of its picture, when that isn't the item's.
    pub picture: Option<String>,
    /// The picture it started with, which an empty one goes back to.
    pub first_picture: Option<String>,
    /// Whether it has no beginning or end.
    pub live: bool,
    /// The item, when it is one.
    pub item: Option<String>,
    /// The module's key of it, when it isn't an item.
    pub key: Option<String>,
    /// Whether the host keeps where the person stopped (`Playing.keep`).
    pub keep: bool,
    /// The kind it counts as: video or music.
    pub kind: String,
    /// What the module said plays: the stream, what comes next, and the rest.
    pub playing: module::Playing,
    /// The streams it goes through (`Playing.queue`), and those the person may not play left out.
    pub queue: Vec<module::Playing>,
    /// Which of the queue plays, from 0.
    pub place: usize,
}

impl Play {
    /// Takes what plays now. What is left out stays, an empty subtitle goes, and an empty picture is the
    /// first one again.
    pub(crate) fn says(&mut self, title: Option<String>, subtitle: Option<String>, picture: Option<String>) {
        if let Some(t) = title {
            self.title = t.trim().to_owned();
        }
        if let Some(t) = subtitle {
            self.subtitle = Some(t).filter(|t| !t.is_empty());
        }
        if let Some(r) = picture {
            self.picture = if r.is_empty() { self.first_picture.clone() } else { Some(r) };
        }
    }
}

/// The year after a change: 0 takes it away, and nothing leaves it.
pub(crate) fn year(new: Option<i64>, old: Option<i64>) -> Option<i64> {
    new.or(old).filter(|y| *y != 0)
}

/// Whether a person's profile has limits, as the host says or as the made-up people have them.
pub(crate) fn is_limited(p: &Person) -> bool {
    p.limited || made::limited(p)
}

impl State {
    pub fn load(o: &Options) -> Result<Self, Problem> {
        let file = o.keep.as_ref().map(|k| k.join("host.json"));
        let mut s: Self = match file.as_ref().map(std::fs::read) {
            Some(Ok(b)) => serde_json::from_slice(&b).map_err(|e| failed("host.json", e))?,
            _ => Self::default(),
        };
        (s.file, s.people) = (file, module_people(&o.manifest, &o.people));
        (s.module, s.collections, s.plain) = (o.manifest.id.clone(), o.collections.clone(), o.plain_pictures);
        s.extras.clone_from(&o.extras);
        // A topic a newer version no longer declares isn't on.
        s.log_topics.retain(|t| o.manifest.declares.log_topics.iter().any(|d| d.id == *t));
        // A host with folder libraries has those, and none of the made-up ones.
        if o.folders.is_empty() && !o.app {
            (s.items, s.libraries) = (made::items(), made::libraries());
        }
        for f in &o.item_files {
            s.give(f);
        }
        s.restore_pictures();
        s.discs = o.discs.iter().cloned().collect();
        s.playing = o.playing;
        s.logo_consent = o.logo_consent;
        s.durations = o.durations;
        s.identified = o.identified.iter().cloned().collect();
        s.described = o.described.iter().cloned().collect();
        for i in s.items.iter_mut().filter(|i| o.identified.contains(&i.id)) {
            i.module = Some(o.manifest.id.clone());
            i.module_kind = o.module_kinds.iter().find(|(id, _)| *id == i.id).map(|(_, word)| word.clone());
        }
        s.admin_pictures = o.admin_pictures.iter().cloned().collect();
        s.admin_kinds = o.admin_kinds.iter().cloned().collect();
        s.most_sessions = o.most_sessions;
        s.admin_ratings = o.admin_ratings.iter().cloned().collect();
        for (item, by, route) in &o.routes_by {
            s.play_routes.insert(item.clone(), SetRoute { route: route.clone(), by: by.clone() });
        }
        if !o.manifest.settings.is_empty() {
            let text = std::fs::read_to_string(o.dir.join(&o.manifest.settings)).map_err(|e| failed(&o.manifest.settings, e))?;
            let schema: Value = serde_json::from_str(&text).map_err(|e| failed(&o.manifest.settings, e))?;
            let mine = witty_schemas::person_settings(&schema);
            for (k, v) in schema["properties"].as_object().into_iter().flatten().filter(|(k, _)| !mine.contains(k)) {
                if let Some(d) = v.get("default") {
                    s.settings.entry(k.clone()).or_insert_with(|| d.clone());
                }
            }
            s.schema = Some(schema);
        }
        Ok(s)
    }

    /// Adds an item with the files a test gave, or gives an item that is there those files.
    fn give(&mut self, f: &crate::ItemFiles) {
        let files = f.files.iter().enumerate().map(|(i, (path, bytes))| ItemFile {
            folder: None,
            index: i as i64,
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            path: path.clone(),
            size: bytes.len() as i64,
            mime: Some("application/octet-stream".into()),
            modified: Some(made::modified()),
        });
        let files: Vec<ItemFile> = files.collect();
        self.given.retain(|(id, _), _| *id != f.id);
        self.given.extend(f.files.iter().map(|(p, b)| ((f.id.clone(), p.clone()), b.clone())));
        if let Some(i) = self.items.iter_mut().find(|i| i.id == f.id) {
            i.files = files;
            return;
        }
        if !self.libraries.iter().any(|l| l.id == f.library) {
            self.libraries.push(Library { id: f.library.clone(), name: f.library.clone(), kind: f.kind.clone(), ..Default::default() });
        }
        self.items.push(Item {
            id: f.id.clone(),
            library: f.library.clone(),
            kind: f.kind.clone(),
            title: f.title.clone(),
            files,
            ..Default::default()
        });
    }

    /// Whether an item is one a call asks for.
    fn fits(&self, item: &Item, n: &Narrow) -> bool {
        n.library.as_ref().is_none_or(|l| *l == item.library)
            && n.library_kind.as_ref().is_none_or(|k| self.kind_of_library(&item.library) == Some(k))
            && n.kind.as_ref().is_none_or(|k| *k == item.kind)
            && n.module.as_ref().is_none_or(|m| item.module.as_ref() == Some(m))
            && n.module_kind.as_ref().is_none_or(|k| item.module_kind.as_ref() == Some(k))
            && item.title.to_lowercase().contains(&n.text)
            && (n.wanted.all() || n.wanted.fits(item, &self.detail(item)))
    }

    pub(crate) fn kind_of_library(&self, id: &str) -> Option<&String> {
        let held = self.held.iter().map(|h| &h.library);
        self.libraries.iter().chain(held).find(|l| l.id == id).map(|l| &l.kind)
    }

    /// What is known about an item: the made-up detail, with the disc a test gave it.
    ///
    /// A rating is the module's for an item it holds, or the one a file was written with.
    pub fn detail(&self, item: &Item) -> ItemDetail {
        // Nothing is made up about a title that is really there.
        let mut d = if self.disk.contains_key(&item.library) {
            let source = (item.files.len() == 1).then_some(ItemDetailSource::File);
            ItemDetail { year: item.year, source, ..Default::default() }
        } else {
            made::detail(item)
        };
        if let Some(disc) = self.discs.get(&item.id) {
            d.disc = Some(disc.clone());
        }
        // The rating the module gave an item it holds is its certificate, and sets its youngest age.
        let rated = self.held.iter().flat_map(|h| &h.items).find(|i| i.item.id == item.id).and_then(|i| i.rating.as_ref());
        let written =
            |(library, path, _): &&(String, String, RatingValue)| *library == item.library && item.files.iter().any(|f| f.path == *path);
        let rated = rated.or_else(|| self.item_ratings.get(&item.id));
        let rated = rated.or_else(|| self.file_ratings.iter().find(written).map(|(_, _, r)| r));
        if let Some(r) = rated {
            d.certificate = Some(r.value.clone());
            d.min_age = made::rating_age(&r.system, &r.value);
        }
        d.year = d.year.filter(|y| *y != 0);
        d
    }

    /// Whether a person may see an item: one over their age limit they may not, and one with a rating
    /// the host doesn't know nobody with a limited profile may. A call for nobody is the module's own.
    pub fn may_see(&self, person: Option<&Person>, item: &Item) -> bool {
        let Some(p) = person else { return true };
        // What the host knows of the person now counts, not what an older token says.
        let p = self.people.iter().find(|k| k.id == p.id).unwrap_or(p);
        if !is_limited(p) {
            return true;
        }
        let detail = self.detail(item);
        match detail.min_age {
            Some(age) => p.max_age.is_none_or(|most| age <= most),
            None => detail.certificate.is_none(),
        }
    }

    /// An item, for a person who may see it: any other is as one that isn't there.
    pub fn item_for(&self, person: Option<&Person>, id: &str) -> Result<&Item, Problem> {
        self.item(id).filter(|i| self.may_see(person, i)).ok_or_else(|| missing("item", id))
    }

    /// Adds the collections a test made to what is known of an item: those it is in itself, that are
    /// everyone's or belong to the person asking.
    fn add_collections(&self, id: &str, person: Option<&str>, to: &mut Vec<ItemCollection>) {
        let theirs = |c: &&crate::Collection| c.person.as_deref().is_none_or(|owner| person == Some(owner));
        let found = self.collections.iter().filter(theirs).filter(|c| c.members.iter().any(|m| m == id));
        to.extend(found.map(|c| ItemCollection { id: c.id.clone(), name: c.name.clone() }));
    }

    /// The extras of a title that a person may see, trailers first. Each is for the higher of the title's age and its own.
    fn extras_of(&self, item: &Item, person: Option<&Person>) -> Vec<ItemExtra> {
        let of = self.extras.iter().filter(|(title, ..)| *title == item.id);
        let seen = of.filter_map(|(_, id, kind)| Some((self.item_for(person, id).ok()?, *kind)));
        let title_age = self.detail(item).min_age;
        let one = |(extra, kind): (&Item, ItemExtraKind)| {
            let d = self.detail(extra);
            let min_age = title_age.max(d.min_age);
            ItemExtra { id: extra.id.clone(), kind, title: extra.title.clone(), runtime: d.runtime, min_age }
        };
        let mut all: Vec<ItemExtra> = seen.map(one).collect();
        all.sort_by_key(|e| e.kind != ItemExtraKind::Trailer);
        all.truncate(64);
        all
    }

    /// Whether a person may play something of a kind (game, video, music or read) now.
    pub fn may_play(&self, person: &Person, kind: &str) -> Result<(), Problem> {
        let refuse = |code: &str, title: &str, why: &str| Err(Problem::new(403, code, title, why.to_owned()));
        if self.signed_out.contains(&person.id) {
            return refuse("WM4014", "The person is signed out", "nobody can play for a person who is signed out");
        }
        if made::kind_off(person, kind) {
            return refuse("WM4013", "That kind of play is off", &format!("{kind} is turned off for this profile"));
        }
        if made::screen_time(&person.id).is_some_and(|max| self.screen.get(&person.id).copied().unwrap_or(0.0) >= max) {
            return refuse("WM4012", "Screen time is used up", "this person has no screen time left today");
        }
        Ok(())
    }

    /// Notes how far a play session is, and keeps it for the next time when what plays says so.
    pub fn play_moved(&mut self, session: &str, position: f64) -> Result<(), Problem> {
        if !position.is_finite() || position < 0.0 {
            return Err(Problem::mismatch("position is 0 or more"));
        }
        let p = self.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
        p.position = Some(position);
        let p = p.clone();
        if !p.keep || p.live {
            return Ok(());
        }
        match (&p.item, &p.key) {
            (Some(i), _) => self.put_history(i, &HistoryPut { person: p.person.clone(), position: Some(position), done: None }),
            (None, Some(k)) => {
                self.kept.entry(p.person.clone()).or_default().insert(k.clone(), position);
                self.save()
            }
            _ => Ok(()),
        }
    }

    /// The settings whose address a view loads pictures from (`views.<name>.imageSettings`), and every
    /// address template, checked as they are changed.
    pub fn check_picture_hosts(&self, m: &witty_manifest::Manifest, changed: &BTreeMap<String, Value>) -> Result<(), Problem> {
        for (k, v) in changed.iter().filter(|(k, _)| is_picture_host(m, k) || self.is_template(k)) {
            let Some(address) = v.as_str().filter(|a| !a.trim().is_empty()) else { continue };
            witty_manifest::picture_origins(address, self.is_template(k)).map_err(|why| bad_picture_host(k, address, why))?;
        }
        Ok(())
    }

    /// Whether a setting holds an address template (format `address-template`).
    pub(crate) fn is_template(&self, key: &str) -> bool {
        self.schema.as_ref().is_some_and(|s| s["properties"][key]["format"] == "address-template")
    }

    /// Adds an item to the made-up ones: a file a module wrote into a library an administrator picked.
    pub(crate) fn push_item(&mut self, item: Item) {
        self.items.push(item);
    }

    /// Takes away the made-up items that fit.
    pub(crate) fn remove_made_item(&mut self, fits: &dyn Fn(&Item) -> bool) {
        self.items.retain(|i| !fits(i));
    }

    /// Where the libraries' folders are, and the ones the module holds that have one.
    pub fn set_files_root(&mut self, root: PathBuf) {
        for h in self.held.iter().filter(|h| h.folder) {
            self.folders.insert(h.library.id.clone(), root.join(&h.library.id));
        }
        self.files_root = Some(root);
    }

    /// What a file of an item holds: what a test gave it, or the made-up bytes every file has.
    pub fn file_bytes(&self, item: &str, path: &str) -> Vec<u8> {
        self.given
            .get(&(item.to_owned(), path.to_owned()))
            .cloned()
            .or_else(|| crate::reader::made_file(path).map(<[u8]>::to_vec))
            .unwrap_or_else(sample)
    }

    /// The time the host goes by for how long ago a file was sent: the real time, and what a test added.
    pub fn now(&self) -> Instant {
        Instant::now() + self.skew
    }

    /// Moves the clock on.
    pub fn advance(&mut self, by: Duration) {
        self.skew += by;
    }

    /// Keeps an uploaded file, and gives its id.
    pub fn add_upload(&mut self, bytes: Vec<u8>, name: &str, content_type: &str) -> String {
        self.forget_old_uploads();
        self.next_upload += 1;
        let id = format!("upload-{}-{}", self.next_upload, &witty_hostkit::secret()[..8]);
        let (name, content_type) = (upload_name(name), content_type.to_owned());
        self.uploads.push(Upload { id: id.clone(), name, content_type, bytes: bytes.into(), at: self.now(), module: None, answered: None });
        id
    }

    /// Gives an upload to a module's command: from now only that module may read it.
    pub fn give_upload(&mut self, id: &str, module: &str) {
        if let Some(u) = self.uploads.iter_mut().find(|u| u.id == id && u.module.as_deref().is_none_or(|m| m == module)) {
            u.module = Some(module.to_owned());
        }
    }

    /// Says the command an upload was given to answered: it may be read for a while longer.
    pub fn upload_answered(&mut self, id: &str) {
        let now = self.now();
        if let Some(u) = self.uploads.iter_mut().find(|u| u.id == id) {
            u.answered = Some(now);
        }
    }

    /// Deletes the uploads whose time is over.
    fn forget_old_uploads(&mut self) {
        let (now, d) = (self.now(), self.durations);
        self.uploads.retain(|u| {
            now.saturating_duration_since(u.at) <= d.upload_most
                && u.answered.is_none_or(|a| now.saturating_duration_since(a) <= d.upload_after_answer)
        });
    }

    /// An upload a module may read: one its command was given, whose time isn't over.
    pub fn upload(&mut self, id: &str, module: &str) -> Option<Upload> {
        self.forget_old_uploads();
        self.uploads.iter().find(|u| u.id == id && u.module.as_deref() == Some(module)).cloned()
    }

    /// Records a file the host sends to scanIdentify: the module may read it for ten minutes.
    pub fn send_scan_file(&mut self, library: &str, path: &str, bytes: ScanBytes) {
        let now = self.now();
        self.sent.retain(|f| now.saturating_duration_since(f.at) <= SCAN_READ_FOR && !(f.library == library && f.path == path));
        self.sent.push(Sent { library: library.into(), path: path.into(), at: now, bytes });
    }

    /// Registers a file that sits in a library without being sent to scanIdentify, such as the data
    /// file a sheet names. A module may read it as a sibling of a file that was sent.
    pub fn add_scan_folder_file(&mut self, library: &str, path: &str, bytes: ScanBytes) {
        self.beside.retain(|f| !(f.library == library && f.path == path));
        self.beside.push(Sent { library: library.into(), path: path.into(), at: self.now(), bytes });
    }

    /// Puts every file of a folder library beside the ones a scan sends, in place of the ones of
    /// the scan before, so the module may read the siblings of a file it was asked about.
    pub fn set_scan_folder_files(&mut self, library: &str, files: Vec<(String, ScanBytes)>) {
        let at = self.now();
        self.beside.retain(|f| f.library != library);
        self.beside.extend(files.into_iter().map(|(path, bytes)| Sent { library: library.into(), path, at, bytes }));
    }

    /// The bytes of a file a module may read: a file of a library that was sent to scanIdentify within
    /// [`SCAN_READ_FOR`], or a file directly in the same folder as such a file, found by its name. The
    /// path is compared as text against what was sent, never looked up on a disk, and a name with a
    /// folder, `..`, `.` or `\\` in it is never a sibling.
    pub fn scan_file(&self, library: &str, path: &str) -> Option<ScanBytes> {
        self.scan_entry(library, path).map(|f| f.bytes.clone())
    }

    /// The file [`scan_file`](Self::scan_file) finds, with the name it really has.
    fn scan_entry(&self, library: &str, path: &str) -> Option<&Sent> {
        let now = self.now();
        let fresh = |f: &&Sent| f.library == library && now.saturating_duration_since(f.at) <= SCAN_READ_FOR;
        if let Some(f) = self.sent.iter().rev().filter(fresh).find(|f| f.path == path) {
            return Some(f);
        }
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
        let plain = |t: &str| !t.is_empty() && t != "." && t != ".." && !t.contains('\\');
        if !plain(name) || !(folder.is_empty() || folder.split('/').all(plain)) {
            return None;
        }
        fn split(p: &str) -> (&str, &str) {
            p.rsplit_once('/').unwrap_or(("", p))
        }
        let beside = |p: &str| split(p).0 == folder;
        if !self.sent.iter().filter(fresh).any(|f| beside(&f.path)) {
            return None;
        }
        let here: Vec<&Sent> = self.beside.iter().filter(|f| f.library == library && beside(&f.path)).collect();
        if let Some(f) = here.iter().find(|f| f.path == path) {
            return Some(*f);
        }
        // A sheet made on another system may name FILM.BIN for film.bin: the one file whose name
        // differs only in ASCII case, and none when two do.
        let mut like = here.iter().filter(|f| split(&f.path).1.eq_ignore_ascii_case(name));
        match (like.next(), like.next()) {
            (Some(f), None) => Some(*f),
            _ => None,
        }
    }

    /// Takes in the pictures an identified file named in `artwork`, as a server does when it makes the
    /// item: each name is a sibling found as readScanFile finds one, and one that isn't there, or isn't
    /// a PNG, JPEG or WebP of at most 2 MB, is skipped without a word.
    pub fn take_artwork(&mut self, library: &str, path: &str, art: &module::Artwork) {
        let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
        let named = [("poster", &art.poster), ("backdrop", &art.backdrop), ("logo", &art.logo), ("thumbnail", &art.thumbnail)];
        for (kind, name) in named {
            let Some(name) = name.as_deref().filter(|n| !n.is_empty() && !n.contains(['/', '\\'])) else { continue };
            let at = if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") };
            let Some(found) = self.scan_entry(library, &at) else { continue };
            let size = found.bytes.len();
            let head = found.bytes.read(0, 16).unwrap_or_default();
            if size > crate::held::MOST_IMAGE || crate::held::image_type(&head).is_none() {
                continue;
            }
            let taken = ScanArtwork { library: library.into(), path: path.into(), kind: kind.into(), file: found.path.clone(), size };
            self.artwork.retain(|a| !(a.library == library && a.path == path && a.kind == kind));
            self.artwork.push(taken);
        }
    }

    /// Starts a scan of a library that a test says is going on, and gives its id.
    pub fn begin_scan(&mut self, library: &str) -> Result<String, Problem> {
        if !self.all_libraries().iter().any(|l| l.id == library) {
            return Err(missing("library", library));
        }
        if self.scans.contains_key(library) {
            return Err(Problem::mismatch(format!("a scan of the library {library:?} is already going on")));
        }
        self.next_scan += 1;
        let id = format!("scan-{}", self.next_scan);
        self.scans.insert(
            library.into(),
            ScanRun { id: id.clone(), started: jiff::Timestamp::now(), done: 0, found: 0, total: None, told: None },
        );
        Ok(id)
    }

    /// Notes how far a scan has got. Gives its id when library.scan.progress is to be sent now: at
    /// most once a second for each scan, by the host's clock.
    pub fn progress_scan(&mut self, library: &str, done: i64, found: i64) -> Result<Option<String>, Problem> {
        let now = self.now();
        let run = self.scans.get_mut(library).ok_or_else(|| missing("scan of the library", library))?;
        (run.done, run.found) = (done, found);
        if run.told.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(1)) {
            return Ok(None);
        }
        run.told = Some(now);
        Ok(Some(run.id.clone()))
    }

    /// Notes how many files a scan will look at.
    pub fn count_scan(&mut self, library: &str, total: i64) -> Result<(), Problem> {
        self.scans.get_mut(library).ok_or_else(|| missing("scan of the library", library))?.total = Some(total);
        Ok(())
    }

    /// Ends a scan, and gives it.
    pub fn end_scan(&mut self, library: &str) -> Result<ScanRun, Problem> {
        let run = self.scans.remove(library).ok_or_else(|| missing("scan of the library", library))?;
        self.scanned.insert(library.into(), jiff::Timestamp::now());
        Ok(run)
    }

    /// Makes a task, for a module's process.
    pub fn create_task(&mut self, module: &str, process: &str, b: &TaskNew) -> Result<String, Problem> {
        if !(1..=80).contains(&b.title.chars().count()) {
            return Err(Problem::mismatch("title is 1 to 80 characters"));
        }
        if b.detail.as_ref().is_some_and(|d| d.chars().count() > 200) {
            return Err(Problem::mismatch("detail is at most 200 characters"));
        }
        if self.tasks.iter().filter(|t| t.module == module && t.state == TaskState::Running).count() >= MOST_TASKS {
            return Err(Problem::new(
                429,
                "WM4033",
                "Too many tasks",
                format!("the module may have at most {MOST_TASKS} tasks open (running) at once"),
            )
            .fix("End a task with patchTask (done or failed) first, or show one task for several things."));
        }
        self.next_task += 1;
        let id = format!("task-{}", self.next_task);
        let last = self.now();
        self.tasks.push(Task {
            id: id.clone(),
            module: module.into(),
            process: process.into(),
            title: b.title.clone(),
            detail: b.detail.clone(),
            cancellable: b.cancellable.unwrap_or(false),
            progress: None,
            state: TaskState::Running,
            result: None,
            diagnose: false,
            report: None,
            stalled: false,
            last,
            cancelled_at: None,
        });
        Ok(id)
    }

    /// Makes the task of a diagnose, which the module may cancel and ends with a report.
    pub fn begin_diagnose(&mut self, module: &str, process: &str, title: &str) -> Result<String, Problem> {
        let title: String = title.chars().take(80).collect();
        let id = self.create_task(module, process, &TaskNew { title, detail: None, cancellable: Some(true) })?;
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            t.diagnose = true;
        }
        Ok(id)
    }

    /// Fails the diagnose tasks that went quiet (no patch within [`Durations::diagnose_stall`]) or
    /// didn't stop when cancelled (within [`Durations::diagnose_cancel`]), with WM4060.
    ///
    /// [`Durations::diagnose_stall`]: crate::Durations::diagnose_stall
    /// [`Durations::diagnose_cancel`]: crate::Durations::diagnose_cancel
    pub fn stall(&mut self) {
        let (now, d) = (self.now(), self.durations);
        for t in self.tasks.iter_mut().filter(|t| t.diagnose && t.state == TaskState::Running) {
            let quiet = now.saturating_duration_since(t.last) > d.diagnose_stall;
            let deaf = t.cancelled_at.is_some_and(|c| now.saturating_duration_since(c) > d.diagnose_cancel);
            if quiet || deaf {
                t.state = TaskState::Failed;
                t.stalled = true;
                t.result = Some(if deaf {
                    format!("WM4060: it didn't stop within {:?} of being cancelled", d.diagnose_cancel)
                } else {
                    format!("WM4060: nothing was heard of it for {:?}", d.diagnose_stall)
                });
            }
        }
    }

    /// Notes that a diagnose task was cancelled: the module has a while to end it.
    pub fn cancelling(&mut self, id: &str) {
        let now = self.now();
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id && t.diagnose) {
            t.cancelled_at = Some(now);
        }
    }

    /// Changes a task of a module that is still running. One that has ended, or that another module
    /// made, is not there.
    pub fn patch_task(&mut self, module: &str, id: &str, b: &TaskPatch) -> Result<(), Problem> {
        if b.progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(Problem::mismatch("progress is 0 to 1"));
        }
        if b.detail.as_ref().is_some_and(|d| d.chars().count() > 200) || b.result.as_ref().is_some_and(|d| d.chars().count() > 200) {
            return Err(Problem::mismatch("detail and result are at most 200 characters"));
        }
        self.stall();
        let now = self.now();
        if self.tasks.iter().any(|t| t.id == id && t.module == module && t.stalled) {
            return Err(Problem::new(409, "WM4060", "A diagnose went quiet", format!("the host failed the task {id:?} already"))
                .fix("Report progress with patchTask at least every minute, and stop within 10 seconds of task.cancelled."));
        }
        let t = self.tasks.iter_mut().find(|t| t.id == id && t.module == module && t.state == TaskState::Running);
        let t = t.ok_or_else(|| missing("task", id))?;
        match (&b.report, t.diagnose, b.state) {
            (Some(_), false, _) => return Err(Problem::mismatch("report is for the task of a diagnose only")),
            (Some(_), true, s) if s != Some(TaskPatchState::Done) => return Err(Problem::mismatch("report comes with state done")),
            (None, true, Some(TaskPatchState::Done)) => return Err(Problem::mismatch("a diagnose ends done with its report")),
            (Some(r), ..) => report_fits(r)?,
            _ => {}
        }
        t.progress = b.progress.or(t.progress);
        t.detail = b.detail.clone().or_else(|| t.detail.take());
        t.result = b.result.clone().or_else(|| t.result.take());
        t.report = b.report.clone().or_else(|| t.report.take());
        t.last = now;
        match b.state {
            Some(TaskPatchState::Done) => t.state = TaskState::Done,
            Some(TaskPatchState::Failed) => t.state = TaskState::Failed,
            Some(TaskPatchState::Cancelled) => t.state = TaskState::Cancelled,
            Some(TaskPatchState::Running) | None => {}
        }
        Ok(())
    }

    /// Fails the tasks a process left open, as the host does when it stops.
    pub fn fail_open_tasks(&mut self, process: &str) {
        for t in self.tasks.iter_mut().filter(|t| t.process == process && t.state == TaskState::Running) {
            t.state = TaskState::Failed;
            t.result = Some("the module stopped".into());
        }
    }

    /// Writes what is kept, in one step, so a crash leaves the old file or the new one.
    pub fn save(&self) -> Result<(), Problem> {
        let Some(f) = &self.file else { return Ok(()) };
        let new = f.with_extension("new");
        let b = serde_json::to_vec_pretty(self).map_err(|e| failed("host.json", e))?;
        std::fs::write(&new, b).and_then(|()| std::fs::rename(&new, f)).map_err(|e| failed("host.json", e))
    }

    /// The names of the properties each person sets for themselves.
    pub fn person_names(&self) -> Vec<String> {
        self.schema.as_ref().map(witty_schemas::person_settings).unwrap_or_default()
    }

    /// The defaults of the properties each person sets for themselves.
    fn person_defaults(&self) -> BTreeMap<String, Value> {
        let Some(schema) = &self.schema else { return BTreeMap::new() };
        let mine = witty_schemas::person_settings(schema);
        let all = schema["properties"].as_object().into_iter().flatten();
        all.filter(|(k, _)| mine.contains(k)).filter_map(|(k, v)| Some((k.clone(), v.get("default")?.clone()))).collect()
    }

    /// The server's settings, and the defaults of what each person sets, so a job that acts for
    /// nobody reads something.
    pub fn values(&self) -> BTreeMap<String, Value> {
        let mut all = self.person_defaults();
        all.extend(self.settings.clone());
        all
    }

    /// What a person has: the defaults, and what they set.
    pub fn person_values(&self, person: &str) -> BTreeMap<String, Value> {
        let mut all = self.person_defaults();
        all.extend(self.mine.get(person).cloned().unwrap_or_default());
        all
    }

    /// The keys a person set themselves: not the ones that only have their default.
    pub fn person_set(&self, person: &str) -> Vec<String> {
        self.mine.get(person).map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }

    /// The keys an administrator set: not the ones that only have their default.
    pub fn admin_set(&self) -> Vec<String> {
        self.set.iter().cloned().collect()
    }

    /// What a person reacted to an item: 1, -1, or 0 for none.
    pub fn reaction(&self, person: &str, item: &str) -> i64 {
        self.reactions.get(person).and_then(|r| r.get(item)).copied().unwrap_or(0)
    }

    /// Records what a person reacted to an item (1, -1, or 0 to take it away). An unknown item or
    /// person is 404, a value that isn't -1, 0 or 1 is 400 with WM4051. Gives whether it changed.
    pub fn react(&mut self, item: &str, person: &str, value: i64) -> Result<bool, Problem> {
        if !(-1..=1).contains(&value) {
            return Err(bad_reaction());
        }
        if self.item(item).is_none() {
            return Err(missing("item", item));
        }
        if !self.people.iter().any(|p| p.id == person) {
            return Err(missing("person", person));
        }
        if self.reaction(person, item) == value {
            return Ok(false);
        }
        let mine = self.reactions.entry(person.to_owned()).or_default();
        if value == 0 {
            mine.remove(item);
            if mine.is_empty() {
                self.reactions.remove(person);
            }
        } else {
            mine.insert(item.to_owned(), value);
        }
        self.save()?;
        Ok(true)
    }

    /// The made-up libraries.
    pub fn made_libraries(&self) -> &[Library] {
        &self.libraries
    }

    /// The made-up items.
    pub fn made_items(&self) -> &[Item] {
        &self.items
    }

    /// A library as a module sees it: with how many items it has, whether it is being scanned, when it
    /// was last scanned and, for a module that may see them, its folders.
    pub fn library_view(&self, l: &Library, paths: bool) -> Library {
        let mut l = l.clone();
        l.item_count = self.all_items().filter(|i| i.library == l.id).count() as i64;
        l.scanning = self.scans.contains_key(&l.id);
        l.last_scan_at = self.scanned.get(&l.id).copied();
        if paths {
            l.paths = made::LIBRARY_FOLDERS.iter().filter(|(id, _)| *id == l.id).map(|(_, f)| (*f).to_owned()).collect();
            l.paths.extend(self.disk.get(&l.id).map(|f| f.to_string_lossy().into_owned()));
        }
        l
    }

    /// Adds a folder library, with no items until it is scanned. One that held files opened one at a
    /// time becomes it, and its scan finds them again under the same ids.
    pub fn add_folder_library(&mut self, l: Library, folder: PathBuf) -> Result<(), Problem> {
        if self.loose.remove(&l.id) {
            self.libraries.retain(|o| o.id != l.id);
        }
        if self.all_libraries().iter().any(|o| o.id == l.id) {
            return Err(Problem::new(
                409,
                "WM4001",
                "It is there already",
                format!("the folder {} is a library already", folder.display()),
            ));
        }
        self.disk.insert(l.id.clone(), folder);
        self.libraries.push(l);
        Ok(())
    }

    /// The file of an item of a folder library on the disk, when the item is one: `path` is one of
    /// the item's own, relative to its library's folder.
    pub fn disk_file(&self, item: &Item, path: &str) -> Option<PathBuf> {
        if let Some(root) = self.disk.get(&item.library) {
            return Some(root.join(path));
        }
        // A file the module wrote into a library's folder is read from there.
        let root = self.folders.get(&item.library)?;
        let wrote = self.written.contains(&(item.library.clone(), path.to_owned()));
        wrote.then(|| root.join(path)).filter(|f| f.is_file())
    }

    /// Puts what a scan of a folder library found in place of what it had, and gives the ids that
    /// were added, changed and removed. A library that went while it was scanned takes nothing.
    pub fn replace_folder_items(&mut self, library: &str, found: Vec<Item>) -> (Vec<Item>, Vec<Item>, Vec<Item>) {
        if !self.disk.contains_key(library) {
            return Default::default();
        }
        let (old, rest): (Vec<Item>, Vec<Item>) = std::mem::take(&mut self.items).into_iter().partition(|i| i.library == library);
        self.items = rest;
        let added = found.iter().filter(|n| !old.iter().any(|o| o.id == n.id)).cloned().collect();
        let changed = found.iter().filter(|n| old.iter().any(|o| o.id == n.id && o != *n)).cloned().collect();
        let removed = old.iter().filter(|o| !found.iter().any(|n| n.id == o.id)).cloned().collect();
        self.items.extend(found);
        (added, changed, removed)
    }

    /// Says what kind a library of files opened one at a time is, for the file that is opened now.
    pub fn libraries_kind(&mut self, library: &str, kind: &str) {
        if let Some(l) = self.libraries.iter_mut().find(|l| l.id == library) {
            l.kind = kind.to_owned();
        }
    }

    /// Puts in the item of a file that was opened, in place of the one it had.
    pub fn put_loose_item(&mut self, item: Item) {
        self.items.retain(|i| i.id != item.id);
        self.items.push(item);
    }

    /// Takes out the item that was put in while it was described, keeping the picture it was given, and puts
    /// what was there before back.
    pub fn put_back(&mut self, item: &mut Item, old: Option<&Item>) {
        if let Some(there) = self.item(&item.id) {
            item.pictures = there.pictures.clone();
        }
        self.items.retain(|i| i.id != item.id);
        self.items.extend(old.cloned());
    }

    /// The items a folder library has now.
    pub fn folder_items(&self, library: &str) -> Vec<Item> {
        self.items.iter().filter(|i| i.library == library).cloned().collect()
    }

    /// Takes a library and its items away, and gives its kind.
    pub fn remove_library(&mut self, id: &str) -> Result<String, Problem> {
        if let Some(at) = self.held.iter().position(|h| h.library.id == id) {
            let kind = self.held.remove(at).library.kind;
            self.forget_files(id);
            return Ok(kind);
        }
        let at = self.libraries.iter().position(|l| l.id == id).ok_or_else(|| missing("library", id))?;
        self.items.retain(|i| i.library != id);
        self.disk.remove(id);
        self.loose.remove(id);
        self.hashed.retain(|(l, _), _| l != id);
        self.beside.retain(|f| f.library != id);
        Ok(self.libraries.remove(at).kind)
    }

    /// An item of the test library, if there is one.
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.all_items().find(|i| i.id == id)
    }

    pub(crate) fn item_for_change(&mut self, id: &str) -> Option<&mut Item> {
        let held = self.held.iter_mut().flat_map(|h| h.items.iter_mut()).map(|i| &mut i.item);
        self.items.iter_mut().chain(held).find(|i| i.id == id)
    }

    /// Whether an item is the module's own: of a library it holds, or one its scan hook identified.
    fn owned(&self, m: &witty_manifest::Manifest, module: &str, id: &str) -> Result<(), Problem> {
        self.item(id).ok_or_else(|| missing("item", id))?;
        let owns = self.identified.contains(id) || self.held.iter().any(|h| h.items.iter().any(|i| i.item.id == id));
        if !owns || module != m.id {
            return Err(Problem::new(
                403,
                "WM4009",
                "The module doesn't hold it",
                format!("the item {id:?} isn't one this module holds or identified"),
            )
            .fix("Change only items of a library the module holds, or ones its scan hook identified."));
        }
        Ok(())
    }

    /// Whether a module may give an item this rating: one of its own items, and none an administrator rated.
    fn may_rate(&self, m: &witty_manifest::Manifest, module: &str, id: &str, r: &RatingValue) -> Result<(), Problem> {
        self.owned(m, module, id)?;
        if [&r.system, &r.value].iter().any(|t| !(1..=32).contains(&t.chars().count())) {
            return Err(Problem::mismatch("rating has a system and a value of 1 to 32 characters each"));
        }
        if self.admin_ratings.contains(id) {
            let why = format!("the rating of {id:?} was set by hand, and stays");
            return Err(Problem::new(409, "WM4069", "An administrator chose the rating", why).fix("Leave it as it is."));
        }
        Ok(())
    }

    /// Keeps the rating a module gave an item: with an item it holds, or beside one it identified.
    fn rate(&mut self, id: &str, r: RatingValue) {
        match self.held.iter_mut().flat_map(|h| &mut h.items).find(|i| i.item.id == id) {
            Some(i) => i.rating = Some(r),
            None => _ = self.item_ratings.insert(id.to_owned(), r),
        }
    }

    /// Whether a module may say that an item is of another kind: one of its own items, a kind its manifest
    /// lists, and none an administrator chose.
    fn may_set_kind(&self, m: &witty_manifest::Manifest, module: &str, id: &str, kind: &str) -> Result<(), Problem> {
        self.owned(m, module, id)?;
        if !m.extends.scan.as_ref().is_some_and(|s| s.item_kinds.iter().any(|k| k == kind)) || witty_manifest::media_group(kind).is_none() {
            return Err(Problem::new(
                400,
                "WM4064",
                "The module didn't declare that kind",
                format!("extends.scan.itemKinds has no {kind}"),
            )
            .fix("List the kinds the module gives items in extends.scan.itemKinds."));
        }
        if self.admin_kinds.contains(id) {
            return Err(Problem::new(
                409,
                "WM4065",
                "An administrator chose the kind",
                format!("the kind of {id:?} was set by hand, and stays"),
            )
            .fix("Leave it as it is."));
        }
        Ok(())
    }

    /// Sets or clears the route an item plays with, for a module, as a server does:
    ///
    /// - on an item of a library it holds, or one its scan hook identified, always;
    /// - on one its scan hook described, only while no other module's route is there;
    /// - and only a route of its own player, `/play/<kind>/<module>/…`.
    pub fn set_play_route(&mut self, module: &str, id: &str, route: &str) -> Result<(), Problem> {
        let owns = self.identified.contains(id) || self.held.iter().any(|h| h.items.iter().any(|i| i.item.id == id));
        if !owns && !self.described.contains(id) {
            return Err(if self.item(id).is_some() {
                Problem::new(
                    403,
                    "WM4009",
                    "The module doesn't hold it",
                    format!("the item {id:?} isn't in a library this module holds, nor one its scan identified or described"),
                )
            } else {
                missing("item", id)
            });
        }
        if !owns && let Some(other) = self.play_routes.get(id).filter(|r| r.by != module) {
            return Err(Problem::new(
                403,
                "WM4009",
                "The module doesn't hold it",
                format!(
                    "the item {id:?} plays with the route {} set, which only it or the module that holds the item may change",
                    other.by
                ),
            ));
        }
        if route.is_empty() {
            self.play_routes.remove(id);
        } else {
            play_route_fits(module, route).map_err(Problem::mismatch)?;
            self.play_routes.insert(id.into(), SetRoute { route: route.into(), by: module.into() });
        }
        self.save()
    }

    /// What a person has watched of an item: what is made up, with what a module recorded over it.
    pub fn watched(&self, person: &str, item: &str) -> ItemWatched {
        let mut w = made::watched(person, item);
        if let Some(r) = self.history.get(person).and_then(|h| h.get(item)) {
            w.position = r.position.or(w.position);
            w.done = r.done.unwrap_or(w.done);
            w.at = r.at.or(w.at);
        }
        w
    }

    /// Records how far a person got in an item. An unknown item or person is 404.
    pub fn put_history(&mut self, item: &str, b: &HistoryPut) -> Result<(), Problem> {
        if self.item(item).is_none() {
            return Err(missing("item", item));
        }
        if !self.people.iter().any(|p| p.id == b.person) {
            return Err(missing("person", &b.person));
        }
        if b.position.is_none() && b.done.is_none() {
            return Err(Problem::mismatch("history needs a position, done, or both"));
        }
        if b.position.is_some_and(|p| !p.is_finite() || p < 0.0) {
            return Err(Problem::mismatch("position is seconds, 0 or more"));
        }
        let r = self.history.entry(b.person.clone()).or_default().entry(item.to_owned()).or_default();
        r.position = b.position.or(r.position);
        r.done = b.done.or(r.done);
        r.at = Some(jiff::Timestamp::now());
        self.save()
    }

    /// An item as asked for: with its detail, and what a person has watched of it.
    pub fn shown(&self, item: &Item, detail: bool, person: Option<&str>, watched_by: &[String], reaction_of: Option<&str>) -> Item {
        let mut i = item.clone();
        i.play_route = self.play_routes.get(&item.id).map(|r| r.route.clone());
        if detail {
            let mut d = self.detail(item);
            self.add_collections(&item.id, person, &mut d.collections);
            if let Some(show) = &mut d.show {
                self.add_collections(&show.id, person, &mut show.collections);
            }
            let who = person.and_then(|p| self.people.iter().find(|k| k.id == p));
            // Someone the host doesn't know is told of none.
            if person.is_none() || who.is_some() {
                d.extras = self.extras_of(item, who);
            }
            i.detail = Some(d);
        }
        i.watched = watched_by.iter().map(|p| self.watched(p, &item.id)).collect();
        i.reaction = reaction_of.map(|p| self.reaction(p, &item.id));
        i
    }

    /// Ends the sessions nobody has asked for lately, as of a moment. Gives how many ended.
    /// Whether one more session may start. What somebody plays goes before what may be played next: it
    /// ends the oldest warm session nobody has asked for, and a warm one is refused.
    fn room_for_a_session(&mut self, warm: bool) -> Result<(), Problem> {
        if self.streams.len() + self.recordings.len() < self.most_sessions {
            return Ok(());
        }
        let waiting = self.streams.iter().filter(|(_, s)| s.warm && !s.asked).min_by_key(|(_, s)| s.last).map(|(id, _)| id.clone());
        match waiting.filter(|_| !warm) {
            Some(id) => {
                self.streams.remove(&id);
                self.started_by.remove(&id);
                Ok(())
            }
            None => Err(witty_api::rt::Failure::Busy(Duration::from_secs(60)).into()),
        }
    }

    pub fn end_idle(&mut self, now: Instant) -> usize {
        let before = self.streams.len();
        self.streams.retain(|_, s| now.saturating_duration_since(s.last) < transcode::IDLE);
        before - self.streams.len()
    }

    pub fn set_settings(&mut self, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let mut all = self.settings.clone();
        all.extend(changed.clone());
        if let Some(s) = &self.schema {
            let mine = witty_schemas::person_settings(s);
            if let Some(k) = changed.keys().find(|k| mine.contains(k)) {
                return Err(Problem::mismatch(format!("{k} is a setting each person sets for themselves, not the server's")));
            }
            let v = witty_schemas::compile(&witty_schemas::split_settings(s).0).map_err(Problem::mismatch)?;
            let wrong = witty_schemas::mismatches(&v, &json!(all));
            if let Some(m) = wrong.first() {
                return Err(Problem::mismatch(format!("{}: {}", m.pointer, m.message)));
            }
            self.check_write_folders(s, &changed)?;
        } else if let Some(k) = changed.keys().next() {
            return Err(Problem::mismatch(format!("the module has no settings schema ({k})")));
        }
        self.settings = all;
        self.set.extend(changed.keys().cloned());
        self.save()
    }

    /// Refuses a folder the module writes to (format folder, x-witty-access write) that is a system
    /// folder, the server's own or a library's. Empty means the data folder, which is fine.
    fn check_write_folders(&self, schema: &Value, changed: &BTreeMap<String, Value>) -> Result<(), Problem> {
        let on_disk: Vec<String> = self.disk.values().map(|f| f.to_string_lossy().into_owned()).collect();
        let libraries: Vec<&str> = made::LIBRARY_FOLDERS.iter().map(|(_, f)| *f).chain(on_disk.iter().map(String::as_str)).collect();
        for (k, v) in changed {
            let p = &schema["properties"][k];
            let write = p["format"] == "folder" && p["x-witty-access"] == "write";
            let Some(path) = v.as_str().filter(|f| write && !f.trim().is_empty()) else { continue };
            if let Some(why) = crate::folders::refuse(path, &self.own, &libraries) {
                return Err(Problem::new(400, "WM4020", "That folder can't be written to", format!("{k}: {path:?} is {why}"))
                    .fix("Pick a folder of its own, away from the system, the server and the libraries."));
            }
        }
        Ok(())
    }

    /// Changes what a person has set for themselves. A null takes a value away, so the default
    /// applies again.
    pub fn set_person_settings(&mut self, person: &str, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let Some(schema) = &self.schema else {
            let k = changed.keys().next().map_or(String::new(), |k| format!(" ({k})"));
            return Err(Problem::mismatch(format!("the module has no settings schema{k}")));
        };
        let mine = witty_schemas::person_settings(schema);
        if let Some(k) = changed.keys().find(|k| !mine.contains(k)) {
            let how = if schema["properties"].get(k).is_some() {
                "is a setting of the server's, not a person's"
            } else {
                "isn't one of the module's settings"
            };
            return Err(Problem::mismatch(format!("{k} {how}")));
        }
        let mut own = self.mine.get(person).cloned().unwrap_or_default();
        for (k, v) in changed {
            if v.is_null() {
                own.remove(&k);
            } else {
                own.insert(k, v);
            }
        }
        let v = witty_schemas::compile(&witty_schemas::split_settings(schema).1).map_err(Problem::mismatch)?;
        if let Some(m) = witty_schemas::mismatches(&v, &json!(own)).first() {
            return Err(Problem::mismatch(format!("{}: {}", m.pointer, m.message)));
        }
        if own.is_empty() {
            self.mine.remove(person);
        } else {
            self.mine.insert(person.to_owned(), own);
        }
        self.save()
    }
}

pub struct Api(pub Weak);

fn gone() -> Problem {
    Problem::unreachable("WittyHost is stopping")
}

/// The route of a feature's provider that a transcode reads: the provider is found as a feature
/// call finds it (a fake one, or the module's own), and 404 when there is none.
fn read_feature(h: &crate::WittyHost, name: &str, route: &str) -> Result<transcode::FeatureRead, Problem> {
    let provided = h.0.o.provided.iter().any(|p| p.feature == name) || h.manifest().provides.iter().any(|p| p.name == name);
    if !provided {
        return Err(missing("shared feature here", name));
    }
    let found = h.0.o.provided_routes.iter().find(|r| r.feature == name && r.path == route);
    let found = found.ok_or_else(|| missing(&format!("route of the feature {name}"), route))?;
    Ok(transcode::FeatureRead { feature: name.to_owned(), route: route.to_owned(), bytes: found.bytes.clone() })
}

/// What the module's files.writeBeside permission lists in beside.
fn beside_list(h: &crate::WittyHost) -> Vec<String> {
    h.manifest().permission("files.writeBeside").map(|p| p.beside.clone()).unwrap_or_default()
}

/// Whether a setting is one a view loads pictures from.
fn is_picture_host(m: &witty_manifest::Manifest, key: &str) -> bool {
    m.views.values().any(|v| v.image_settings.iter().any(|k| k == key))
}

fn bad_picture_host(key: &str, address: &str, why: impl std::fmt::Display) -> Problem {
    Problem::new(400, "WM4057", "Pictures can't come from there", format!("{key}: {address:?} {why}"))
        .fix("Give the https address of a host on the internet, by its name.")
}

/// The word of an item's kind.
fn kind_word(kind: ItemPatchKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

pub(crate) fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

/// The people whose history is asked for, a list of ids with commas between: at most 50, each a
/// known person, and the call needs history.read.
fn watched_by(s: &State, c: &Claims, who: Option<&str>) -> Result<Vec<String>, Problem> {
    let ids: Vec<&str> = who.into_iter().flat_map(|w| w.split(',')).map(str::trim).filter(|i| !i.is_empty()).collect();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if !c.capabilities.iter().any(|x| x == "history.read") {
        return Err(Problem::new(403, "WM2003", "The module may not do this", "watchedBy needs the capability history.read")
            .fix("Ask for history.read in witty.json's permissions."));
    }
    if ids.len() > 50 {
        return Err(Problem::mismatch("watchedBy has more than 50 people"));
    }
    let mut out = Vec::with_capacity(ids.len());
    for i in ids {
        if !s.people.iter().any(|x| x.id == i) {
            return Err(missing("person", i));
        }
        if !out.iter().any(|o| o == i) {
            out.push(i.to_owned());
        }
    }
    Ok(out)
}

/// The person a call is made for: the one it acts for, or when it acts for nobody, any known person.
fn acting_for(h: &crate::WittyHost, c: &Claims, person: &str) -> Result<Person, Problem> {
    if let Some(p) = &c.person {
        return if p.id == person {
            Ok(p.clone())
        } else {
            Err(Problem::new(403, "WM2003", "Not for this person", "the call acts for another person, and can't name someone else"))
        };
    }
    h.state().people.iter().find(|p| p.id == person).cloned().ok_or_else(|| missing("person", person))
}

/// The person whose reaction a call may read: the one it acts for, when it has reactions.read.
fn reacting(c: &Claims) -> Option<&str> {
    c.person.as_ref().filter(|_| c.capabilities.iter().any(|x| x == "reactions.read")).map(|p| p.id.as_str())
}

/// The reaction listItems filters by, with the person it is for: it needs reactions.read and a
/// person, and the value is 1 or -1.
fn reaction_filter<'a>(c: &Claims, value: Option<i64>, person: Option<&'a str>) -> Result<Option<(&'a str, i64)>, Problem> {
    let Some(v) = value else { return Ok(None) };
    if !c.capabilities.iter().any(|x| x == "reactions.read") {
        return Err(Problem::new(403, "WM2003", "The module may not do this", "reaction needs the capability reactions.read")
            .fix("Ask for reactions.read in witty.json's permissions."));
    }
    let Some(person) = person else { return Err(no_reaction_person("the reaction filter")) };
    if v != 1 && v != -1 {
        return Err(bad_reaction());
    }
    Ok(Some((person, v)))
}

fn no_reaction_person(what: &str) -> Problem {
    Problem::new(
        400,
        "WM4050",
        "A reaction needs a person",
        format!("{what} is for the person the call acts for, and this call acts for nobody"),
    )
    .fix("Call it from a route a person called, not from a job or an event.")
}

fn bad_reaction() -> Problem {
    Problem::new(400, "WM4051", "A reaction is -1, 0 or 1", "1 likes an item, -1 dislikes it and 0 takes the reaction away")
        .fix("Send -1, 0 or 1 (and ask for 1 or -1 in the reaction filter).")
}

/// Which items a call asks for.
struct Narrow {
    library: Option<String>,
    library_kind: Option<String>,
    kind: Option<String>,
    module: Option<String>,
    module_kind: Option<String>,
    /// In lower case.
    text: String,
    wanted: Wanted,
}

/// A page of a list: the cursor is how many came before it.
fn page<T: Clone>(all: &[T], cursor: Option<&str>, limit: i64) -> Result<(Vec<T>, Option<String>), Problem> {
    let from: usize = cursor.unwrap_or("0").parse().map_err(|_| Problem::mismatch("cursor isn't one of the host's"))?;
    let to = from.saturating_add(limit.clamp(1, 500) as usize);
    Ok((all.iter().skip(from).take(to - from).cloned().collect(), (to < all.len()).then(|| to.to_string())))
}

/// The files a room may be started with.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
struct Found<'a>(&'a crate::WittyHost, &'a Api, Claims);

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
impl witty_hostkit::rooms::Find for Found<'_> {
    async fn item(&self, id: &str, file: i64) -> Result<PathBuf, Problem> {
        if !self.2.capabilities.iter().any(|c| c == "media.read") {
            return Err(Problem::new(403, "WM4002", "Not granted", "a room reads an item only when the module has media.read"));
        }
        let item = self.1.get_item(self.2.clone(), id.to_owned(), GetItemParams::default()).await?;
        let path = item.files.iter().find(|f| f.index == file).ok_or_else(|| missing("file", &file.to_string()))?.path.clone();
        self.0.state().disk_file(&item, &path).ok_or_else(|| missing("file on the disk", &path))
    }

    async fn native(&self, name: &str) -> Result<(PathBuf, [u8; 32]), Problem> {
        self.0.0.native.as_ref().and_then(|n| n.verified(name)).ok_or_else(|| missing("verified native file", name))
    }
}

impl HostApi for Api {
    type Ctx = Claims;

    async fn get_activity(&self, _: Claims) -> Result<PlayingNow, Problem> {
        Ok(PlayingNow { playing: i64::from(self.0.get().ok_or_else(gone)?.state().playing) })
    }

    async fn hello(&self, c: Claims) -> Result<HostInfo, Problem> {
        Ok(HostInfo {
            can: self.0.get().map(|h| h.can()).unwrap_or_default(),
            host: if self.0.get().is_some_and(|h| h.0.o.app) { "witty app" } else { "witty dev" }.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            api: witty_schemas::API.into(),
            module: c.module,
            process: c.process,
            capabilities: c.capabilities,
        })
    }

    async fn renew_token(&self, c: Claims) -> Result<Token, Problem> {
        let (token, expires) = self.0.get().ok_or_else(gone)?.0.signer.mint(c, token::PROCESS);
        Ok(Token { token, expires })
    }

    async fn grants(&self, c: Claims) -> Result<Grants, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let one = |p: &witty_manifest::Permission| Grant {
            capability: p.capability.clone(),
            granted: c.capabilities.contains(&p.capability),
            hosts: p.hosts.clone(),
            programs: p.programs.clone(),
            devices: p.devices.clone(),
            images: p.images.clone(),
            features: p.features.clone(),
            ports: p
                .ports
                .iter()
                .map(|r| PortRange {
                    protocol: if r.protocol == "tcp" { PortRangeProtocol::Tcp } else { PortRangeProtocol::Udp },
                    from: i64::from(r.from),
                    to: i64::from(r.to),
                })
                .collect(),
        };
        Ok(Grants { grants: h.manifest().permissions.iter().map(one).collect() })
    }

    async fn verify_native(&self, _: Claims, b: NativeFile) -> Result<NativePath, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let n = h.0.native.as_ref().ok_or_else(|| Problem::not_answered("verifyNative: the module has no native list"))?;
        let b = tokio::task::block_in_place(|| n.verify(&b.file))?;
        h.record().add(Kind::HostCall, "", json!({"operation": "verifyNative", "native": b}));
        Ok(NativePath { path: b })
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    async fn get_room_support(&self, _: Claims) -> Result<RoomSupport, Problem> {
        Ok(self.0.get().ok_or_else(gone)?.0.rooms.support())
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    async fn start_room(&self, c: Claims, b: RoomStart) -> Result<RoomStarted, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let o = &h.0.o;
        let owner = witty_hostkit::rooms::Owner {
            module: o.manifest.id.clone(),
            rooms: o.manifest.rooms.clone(),
            package: o.dir.clone(),
            data: h.0.data.clone(),
            sandbox: None,
        };
        let room = b.room.clone();
        let started = h.0.rooms.start(&owner, &Found(&h, self, c), b).await?;
        h.record().add(Kind::HostCall, "", json!({"operation": "startRoom", "room": room, "id": started.id}));
        Ok(started)
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    async fn stop_room(&self, _: Claims, id: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        h.0.rooms.stop(&h.manifest().id, &id)
    }

    async fn remove_native(&self, _: Claims, name: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let n = h.0.native.as_ref().ok_or_else(|| Problem::not_answered("removeNative: the module has no native list"))?;
        n.remove(&name)
    }

    async fn list_libraries(&self, c: Claims) -> Result<Libraries, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let paths = c.capabilities.iter().any(|x| x == "library.write");
        let s = h.state();
        let view = |l: &Library| Library { may_add: c.person.as_ref().map(|p| s.may_add(p, &l.id)), ..s.library_view(l, paths) };
        let libraries = s.all_libraries().iter().map(view).collect();
        Ok(Libraries { libraries })
    }

    async fn rescan_library(&self, _: Claims, id: String) -> Result<ScanStarted, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if !h.state().all_libraries().iter().any(|l| l.id == id) {
            return Err(missing("library", &id));
        }
        // A folder library is scanned for real, after the answer.
        if h.state().disk.contains_key(&id) {
            let (weak, library) = (self.0.clone(), id.clone());
            tokio::spawn(async move {
                if let Some(h) = weak.get()
                    && let Err(p) = h.rescan(&library).await
                {
                    h.0.record.log("", &format!("the library {library} couldn't be scanned: {p}"));
                }
            });
            return Ok(ScanStarted { task: format!("scan-{id}") });
        }
        // A scan the test host runs at once: it starts, and it ends with nothing found.
        let scan = {
            let mut s = h.state();
            s.next_scan += 1;
            format!("scan-{}", s.next_scan)
        };
        h.send(events::LIBRARY_SCAN_STARTED, json!({"library": id, "scan": scan}));
        h.send(events::LIBRARY_SCAN_FINISHED, json!({"library": id, "scan": scan, "added": 0, "changed": 0, "removed": 0}));
        Ok(ScanStarted { task: format!("scan-{id}") })
    }

    async fn get_library_scan(&self, _: Claims, id: String) -> Result<LibraryScan, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        if !s.all_libraries().iter().any(|l| l.id == id) {
            return Err(missing("library", &id));
        }
        Ok(match s.scans.get(&id) {
            Some(r) => LibraryScan {
                running: true,
                scan: Some(r.id.clone()),
                done: r.done,
                found: r.found,
                total: r.total,
                started_at: Some(r.started),
            },
            None => LibraryScan::default(),
        })
    }

    async fn cancel_library_scan(&self, _: Claims, id: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let run = {
            let mut s = h.state();
            s.check_held(&id)?;
            s.end_scan(&id)?
        };
        // The scan stops at its next file, keeping what it added, and ends as any scan does.
        h.send(events::LIBRARY_SCAN_FINISHED, json!({"library": id, "scan": run.id, "added": run.found, "changed": 0, "removed": 0}));
        Ok(())
    }

    async fn create_task(&self, c: Claims, b: TaskNew) -> Result<TaskMade, Problem> {
        let id = self.0.get().ok_or_else(gone)?.state().create_task(&c.module, &c.process, &b)?;
        Ok(TaskMade { id })
    }

    async fn patch_task(&self, c: Claims, id: String, b: TaskPatch) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().patch_task(&c.module, &id, &b)
    }

    async fn list_items(&self, c: Claims, q: ListItemsParams) -> Result<ItemPage, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if q.offset.is_some_and(|o| o < 0 || q.cursor.is_some()) {
            return Err(Problem::mismatch("offset is 0 or more, and isn't given with cursor"));
        }
        if q.desc == Some(true) && q.sort.is_none() {
            return Err(Problem::mismatch("desc needs sort"));
        }
        let sort = q.sort.as_deref().map(facets::Sort::named).transpose()?;
        let narrow = Narrow {
            library: q.library,
            library_kind: q.library_kind,
            kind: q.kind,
            module: q.module,
            module_kind: q.module_kind,
            text: q.q.unwrap_or_default().to_lowercase(),
            wanted: Wanted::read(q.r#where.as_deref(), q.min_score)?,
        };
        let state = h.state();
        let watched_by = watched_by(&state, &c, q.watched_by.as_deref())?;
        let reaction_of = reacting(&c).map(str::to_owned);
        let reacted = reaction_filter(&c, q.reaction, reaction_of.as_deref())?;
        let who = c.person.as_ref();
        let fits =
            |i: &&Item| state.fits(i, &narrow) && state.may_see(who, i) && reacted.is_none_or(|(p, v)| state.reaction(p, &i.id) == v);
        let mut all: Vec<&Item> = match q.ids.as_deref() {
            None => state.all_items().filter(fits).collect(),
            Some(ids) => {
                let ids: Vec<&str> = ids.split(',').filter(|i| !i.is_empty()).collect();
                if ids.len() > 500 {
                    return Err(Problem::mismatch("ids has more than 500 ids"));
                }
                // In the order asked, without the ones the person may not see.
                ids.iter().filter_map(|id| state.item(id)).filter(fits).collect()
            }
        };
        if let Some(by) = sort {
            let mut known: Vec<_> = all.iter().map(|i| (*i, state.detail(i))).collect();
            facets::sort(&mut known, by, q.desc == Some(true));
            all = known.into_iter().map(|(i, _)| i).collect();
        }
        let from = q.offset.map(|o| o.to_string());
        let (items, next) = page(&all, q.cursor.as_deref().or(from.as_deref()), q.limit.unwrap_or(50))?;
        let shown = |i: &&Item| state.shown(i, q.detail == Some(true), who.map(|p| p.id.as_str()), &watched_by, reaction_of.as_deref());
        Ok(ItemPage { items: items.iter().map(shown).collect(), next })
    }

    async fn list_facets(&self, c: Claims, q: ListFacetsParams) -> Result<ItemFacets, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let by = facets::named(&q.by)?;
        let narrow = Narrow {
            library: q.library,
            library_kind: q.library_kind,
            kind: q.kind,
            module: q.module,
            module_kind: q.module_kind,
            text: q.q.unwrap_or_default().to_lowercase(),
            wanted: Wanted::read(q.r#where.as_deref(), q.min_score)?,
        };
        let state = h.state();
        let items: Vec<_> = state
            .all_items()
            .filter(|i| state.fits(i, &narrow) && state.may_see(c.person.as_ref(), i))
            .map(|i| (i, state.detail(i)))
            .collect();
        Ok(ItemFacets { count: items.len() as i64, facets: facets::count(&by, &items) })
    }

    async fn report_version(&self, _: Claims, b: VersionReport) -> Result<(), Problem> {
        if !b.works && b.reason.as_deref().is_none_or(|r| r.trim().is_empty()) {
            return Err(Problem::mismatch("reason says what went wrong, and is needed when the version doesn't work"));
        }
        self.0.get().ok_or_else(gone)?.state().reports.push(b);
        Ok(())
    }

    async fn get_item(&self, c: Claims, id: String, q: GetItemParams) -> Result<Item, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        let watched_by = watched_by(&s, &c, q.watched_by.as_deref())?;
        let i = s.item_for(c.person.as_ref(), &id)?;
        Ok(s.shown(i, q.detail == Some(true), c.person.as_ref().map(|p| p.id.as_str()), &watched_by, reacting(&c)))
    }

    async fn update_item(&self, c: Claims, id: String, b: ItemPatch) -> Result<Item, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let item = {
            let mut s = h.state();
            if let Some(kind) = b.kind {
                s.may_set_kind(h.manifest(), &c.module, &id, kind_word(kind).as_str())?;
            }
            if let Some(r) = &b.rating {
                s.may_rate(h.manifest(), &c.module, &id, r)?;
            }
            let i = s.item_for_change(&id).ok_or_else(|| missing("item", &id))?;
            if let Some(t) = b.title {
                i.title = t;
            }
            i.year = year(b.year, i.year);
            i.fields.extend(b.fields);
            if let Some(kind) = b.kind {
                i.kind = kind_word(kind);
            }
            let item = i.clone();
            if let Some(r) = b.rating {
                s.rate(&id, r);
            }
            s.save()?;
            item
        };
        h.send(events::LIBRARY_ITEM_CHANGED, json!({"item": item.id, "library": item.library, "kind": item.kind}));
        Ok(item)
    }

    async fn put_item_reaction(&self, c: Claims, id: String, b: ItemReaction) -> Result<(), Problem> {
        let Some(person) = &c.person else { return Err(no_reaction_person("putItemReaction")) };
        let h = self.0.get().ok_or_else(gone)?;
        h.state().item_for(Some(person), &id)?;
        h.react(&id, &person.id, b.value)
    }

    async fn set_play_route(&self, c: Claims, id: String, b: PlayRoute) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().set_play_route(&c.module, &id, &b.route)
    }

    async fn delete_item(&self, _: Claims, id: String) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().delete_item(&id)
    }

    async fn create_library(&self, _: Claims, b: LibraryNew) -> Result<Library, Problem> {
        self.0.get().ok_or_else(gone)?.state().create_library(&b)
    }

    async fn rename_library(&self, _: Claims, id: String, b: LibraryRename) -> Result<Library, Problem> {
        self.0.get().ok_or_else(gone)?.state().rename_library(&id, &b.name)
    }

    async fn delete_library(&self, _: Claims, id: String) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().delete_library(&id)
    }

    async fn put_library_items(&self, _: Claims, id: String, b: LibraryEntries) -> Result<LibraryItemIds, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let module = h.manifest().id.clone();
        let ids = h.state().put_items(&module, &id, &b)?;
        Ok(ids)
    }

    async fn put_history(&self, _: Claims, item: String, b: HistoryPut) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().put_history(&item, &b)
    }

    async fn put_library_file(
        &self,
        c: Claims,
        headers: HeaderMap,
        id: String,
        path: String,
        q: PutLibraryFileParams,
        data: axum::body::Body,
    ) -> Result<(u16, LibraryFileWritten), Problem> {
        crate::files::put(&self.0.get().ok_or_else(gone)?, &c, &headers, &id, &path, q, data).await
    }

    async fn delete_library_file(&self, c: Claims, id: String, path: String) -> Result<(), Problem> {
        crate::files::delete(&self.0.get().ok_or_else(gone)?, &c, &id, &path)
    }

    async fn put_item_picture(
        &self,
        _: Claims,
        headers: HeaderMap,
        id: String,
        kind: String,
        data: Vec<u8>,
    ) -> Result<PictureMade, Problem> {
        let kind_of = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
        let host = self.0.get().ok_or_else(gone)?;
        let made = host.state().put_picture(&id, &kind, kind_of, data)?;
        host.pictured(&id);
        Ok(PictureMade { id: made })
    }

    async fn delete_item_picture(&self, _: Claims, id: String, kind: String) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().delete_picture(&id, &kind)
    }

    async fn items_allowed(&self, _: Claims, b: AllowedRequest) -> Result<Allowed, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if b.items.len() > 500 {
            return Err(Problem::mismatch("items has more than 500 ids"));
        }
        let s = h.state();
        let Some(who) = s.people.iter().find(|p| p.id == b.person) else {
            return Err(missing("person", &b.person));
        };
        let ok = |id: &String| s.item(id).is_some_and(|i| s.may_see(Some(who), i));
        Ok(Allowed { allowed: b.items.iter().map(ok).collect() })
    }

    async fn ratings_allowed(&self, _: Claims, b: RatingsAllowedRequest) -> Result<RatingsAllowed, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if !(1..=200).contains(&b.ratings.len()) {
            return Err(Problem::mismatch("ratings has 1 to 200 ratings"));
        }
        if b.ratings.iter().any(|r| r.system.chars().count() > 32 || r.value.chars().count() > 32) {
            return Err(Problem::mismatch("a rating's system and value are at most 32 characters"));
        }
        let Some(who) = h.state().people.iter().find(|p| p.id == b.person).cloned() else {
            return Err(missing("person", &b.person));
        };
        let ok = |r: &RatingValue| match made::rating_age(&r.system, &r.value) {
            Some(age) => who.max_age.is_none_or(|c| age <= c),
            None => !made::limited(&who),
        };
        Ok(RatingsAllowed { allowed: b.ratings.iter().map(ok).collect() })
    }

    async fn write_beside(&self, _: Claims, _: HeaderMap, id: String, name: String, data: Vec<u8>) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let list = beside_list(&h);
        h.state().write_beside(&list, &id, &name, &data)
    }

    async fn read_beside(&self, _: Claims, headers: HeaderMap, id: String, name: String) -> Result<Response, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let bytes = h.state().read_beside(&id, &name)?;
        Ok(ranged(&headers, bytes))
    }

    async fn delete_beside(&self, _: Claims, id: String, name: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let list = beside_list(&h);
        h.state().delete_beside(&list, &id, &name)
    }

    async fn get_item_location(&self, _: Claims, id: String) -> Result<ItemLocation, Problem> {
        // TODO(helper): only a process that says `helper: true` may ask, when the manifest has that flag;
        // until then the capability media.read.direct is what lets a call in.
        let h = self.0.get().ok_or_else(gone)?;
        let path = h.state().item_folder(&id)?;
        Ok(ItemLocation { path: path.to_string_lossy().into_owned() })
    }

    async fn get_encoders(&self, _: Claims) -> Result<EncoderList, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        Ok(EncoderList { encoders: h.0.o.encoders.clone() })
    }

    async fn get_server(&self, _: Claims) -> Result<ServerInfo, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        // The host listens on a local socket, not on the network: the address says so.
        let address = format!("witty-host://{}", witty_api::rt::escape(&h.0.at));
        let logo_consent = h.state().logo_consent;
        Ok(ServerInfo { address, name: "witty-host".into(), version: env!("CARGO_PKG_VERSION").into(), logo_consent })
    }

    async fn read_item_file(
        &self,
        c: Claims,
        headers: HeaderMap,
        id: String,
        index: i64,
        q: ReadItemFileParams,
    ) -> Result<Response, Problem> {
        let item = self.get_item(c, id, GetItemParams::default()).await?;
        let path = match q.path {
            // A path wins over the index, and must stay inside the item.
            Some(p) => {
                transcode::relative(&p, "path")?;
                item.files.iter().find(|f| f.path == p).ok_or_else(|| missing("file", &p))?;
                p
            }
            None => item.files.iter().find(|f| f.index == index).ok_or_else(|| missing("file", &index.to_string()))?.path.clone(),
        };
        let h = self.0.get().ok_or_else(gone)?;
        let on_disk = h.state().disk_file(&item, &path);
        if let Some(file) = on_disk {
            // Streamed from the disk, a piece at a time.
            return crate::disk::serve_file(&file, &headers).await;
        }
        let bytes = h.state().file_bytes(&item.id, &path);
        Ok(ranged(&headers, bytes))
    }

    async fn read_scan_file(&self, _: Claims, _: HeaderMap, q: ReadScanFileParams) -> Result<Response, Problem> {
        // bytes=a-b or bytes=a-, and nothing else: no suffix, no several ranges.
        let bad = || Problem::mismatch("Range is bytes=a-b or bytes=a-");
        let (from, to) = q.range.strip_prefix("bytes=").and_then(|r| r.split_once('-')).ok_or_else(bad)?;
        let from: usize = from.parse().map_err(|_| bad())?;
        let to: Option<usize> = if to.is_empty() { None } else { Some(to.parse().map_err(|_| bad())?) };
        if to.is_some_and(|t| t < from) {
            return Err(bad());
        }
        let h = self.0.get().ok_or_else(gone)?;
        let all = h.state().scan_file(&q.library, &q.path).ok_or_else(|| missing("file", &q.path))?;
        let len = all.len();
        if from >= len {
            return Err(Problem::new(416, "WM3002", "The request doesn't match the contract", format!("the file has {len} bytes")));
        }
        let last = to.map_or(len - 1, |t| t.min(len - 1)).min(from + SCAN_READ_MOST - 1);
        let part =
            all.read(from, last + 1 - from).map_err(|e| Problem::new(500, "WM3004", "Something went wrong", format!("{}: {e}", q.path)))?;
        let kind = (header::CONTENT_TYPE, "application/octet-stream".to_owned());
        let range = (header::CONTENT_RANGE, format!("bytes {from}-{last}/{len}"));
        Ok((StatusCode::PARTIAL_CONTENT, [kind, range], part).into_response())
    }

    async fn read_upload(&self, c: Claims, headers: HeaderMap, id: String) -> Result<Response, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        // Another module's, an unknown one and one whose time is over all look the same.
        let u = h.state().upload(&id, &c.module).ok_or_else(|| missing("upload", &id))?;
        let mut a = streamed(&headers, u.bytes, &u.content_type);
        if let Ok(v) = header::HeaderValue::from_str(&name_header(&u.name)) {
            a.headers_mut().insert(witty_api::UPLOAD_NAME_HEADER, v);
        }
        Ok(a)
    }

    async fn get_picture(&self, _: Claims, _: HeaderMap, id: String) -> Result<Response, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let (kind, bytes) = h.state().picture(&id).ok_or_else(|| missing("picture", &id))?;
        Ok(([(header::CONTENT_TYPE, kind)], bytes).into_response())
    }

    async fn transcode(&self, c: Claims, b: TranscodeRequest) -> Result<TranscodeStream, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let routes = h.routes().map(witty_hostkit::routes::Routes::all);
        // A stream for a person has nothing in it they may not see, nor of a kind that is off for them.
        let allowed = |s: &State| {
            for id in b.item.iter().chain(b.playout.iter().filter_map(|e| e.item.as_ref())) {
                let i = s.item_for(c.person.as_ref(), id)?;
                if let (Some(p), Some(kind)) = (&c.person, witty_manifest::media_group(&i.kind)) {
                    s.may_play(p, kind)?;
                }
            }
            Ok::<_, Problem>(())
        };
        let made = {
            let mut s = h.state();
            s.end_idle(Instant::now());
            allowed(&s)?;
            transcode::check(&s, h.manifest(), routes, h.data(), &c, &b)?
        };
        // The module is asked for its bytes with nothing locked.
        let source = match (&b.media, &b.route) {
            (Some(_), Some(r)) => {
                let (_, source) = h.read_route(r, 0, 1).await?;
                transcode::within(&b, source.length)?;
                Some(source)
            }
            _ => None,
        };
        let mut s = h.state();
        allowed(&s)?;
        if let transcode::Made::Session { .. } | transcode::Made::Recording { .. } = made {
            s.room_for_a_session(b.warm == Some(true))?;
        }
        let id = format!("stream-{}", &witty_hostkit::secret()[..8]);
        // The provider of a feature's route is looked for after the request is known to be fine.
        let feature = b.feature.as_ref().map(|f| read_feature(&h, &f.name, &f.route)).transpose()?;
        // Whether the video is copied is said whenever it was asked for, whatever is made.
        let asked = b.copy_video == Some(true);
        let why = transcode::not_copied(&b).or_else(|| {
            (!matches!(made, transcode::Made::Session { .. } | transcode::Made::Recording { .. }))
                .then_some("what is made has no video stream")
        });
        let copied = TranscodeStream {
            video_copied: asked.then_some(why.is_none()),
            video_not_copied: why.filter(|_| asked).map(str::to_owned),
            ..Default::default()
        };
        match made {
            transcode::Made::Still => Ok(TranscodeStream { url: format!("/api/v2/stills/{id}.jpg"), ..copied }),
            transcode::Made::Data(path) => {
                drop(s);
                let file = h.data().join(&path);
                let written =
                    file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, b"made up, not audio"));
                written.map_err(|e| Problem::new(500, "WM3004", "Something went wrong", format!("{path}: {e}")))?;
                Ok(TranscodeStream { url: format!("data:{path}"), ..copied })
            }
            transcode::Made::Recording { to, file, append } => {
                // witty-host records nothing real: it makes the file, or goes on at the end of the
                // one that is there, and the session stays until ended. A feature route's bytes are
                // what it writes, so a test sees what was read.
                let bytes: &[u8] = match &feature {
                    Some(f) => &f.bytes,
                    None if append => b"made up, more of the recording",
                    None => b"made up, not a recording",
                };
                let made = if append {
                    use std::io::Write;
                    std::fs::OpenOptions::new().append(true).open(&file).and_then(|mut f| f.write_all(bytes))
                } else {
                    file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, bytes))
                };
                made.map_err(|_| Problem::new(507, "WM3004", "Something went wrong", "the recording can't be written (disk)"))?;
                s.recordings.insert(id.clone(), feature);
                s.started_by.insert(id.clone(), c.module.clone());
                Ok(TranscodeStream { session: Some(id), url: to, ..copied })
            }
            transcode::Made::Session { live, titles, hls, length, copy_video, squeezes, seconds } => {
                let limits = transcode::Limits { max_height: b.max_height, max_kbps: None };
                let copy_video = copy_video == Some(true);
                let stream = transcode::Stream {
                    last: Instant::now(),
                    live,
                    titles,
                    hls,
                    limits,
                    feature,
                    length,
                    copy_video,
                    squeezes,
                    hdr: b.hdr,
                    seconds,
                    warm: b.warm == Some(true),
                    asked: false,
                    source,
                };
                s.streams.insert(id.clone(), stream);
                s.started_by.insert(id.clone(), c.module.clone());
                Ok(TranscodeStream { url: format!("/api/v2/playbacks/{id}/index.m3u8"), session: Some(id), ..copied })
            }
        }
    }

    async fn end_transcode(&self, _: Claims, session: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.end_idle(Instant::now());
        if s.recordings.remove(&session).is_some() {
            drop(s);
            h.send(witty_api::host::events::TRANSCODE_ENDED, serde_json::json!({"session": session, "reason": "stopped"}));
            return Ok(());
        }
        let stream = s.streams.remove(&session).ok_or_else(|| missing("session", &session))?;
        drop(s);
        if stream.live || stream.source.is_some() {
            h.send(witty_api::host::events::TRANSCODE_ENDED, serde_json::json!({"session": session, "reason": "stopped"}));
        }
        Ok(())
    }

    async fn create_ticket(&self, c: Claims, b: TicketRequest) -> Result<RouteTicket, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let bad = b.path.len() > 512
            || !b.path.starts_with('/')
            || b.path.contains(['?', '#', '\\', '\0'])
            || b.path.split('/').any(|p| p == ".." || p == ".");
        if bad {
            return Err(Problem::mismatch("path is a prefix of a route's path: it starts with /, and has no ?, # or .. in it"));
        }
        if !(1..=21_600).contains(&b.ttl) {
            return Err(Problem::mismatch("ttl is 1 to 21600 seconds (6 hours)"));
        }
        let person = match b.person {
            Some(p) => Some(acting_for(&h, &c, &p)?),
            None => c.person.clone(),
        };
        let ticket = h.mint_ticket(&b.path, person, std::time::Duration::from_secs(b.ttl as u64));
        Ok(RouteTicket { query: format!("ticket={ticket}"), ticket })
    }

    async fn start_session(&self, c: Claims, b: PlayStart) -> Result<PlaySession, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let person = acting_for(&h, &c, &b.person)?;
        if b.title.trim().is_empty() || b.title.chars().count() > 200 {
            return Err(Problem::mismatch("title is 1 to 200 characters"));
        }
        let kind = format!("{:?}", b.kind).to_lowercase();
        let mut s = h.state();
        if let Some(i) = &b.item {
            s.item_for(Some(&person), i)?;
        }
        s.may_play(&person, &kind)?;
        s.next_id += 1;
        let id = format!("play-{}", s.next_id);
        s.plays.insert(id.clone(), Play { person: person.id.clone(), title: b.title, item: b.item, ..Default::default() });
        Ok(PlaySession { session: id })
    }

    async fn change_session(&self, _: Claims, id: String, b: PlayChange) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        h.sayable(b.title.as_deref(), b.subtitle.as_deref(), b.picture.as_deref()).map_err(Problem::mismatch)?;
        let mut s = h.state();
        if !s.plays.contains_key(&id) {
            return Err(missing("session", &id));
        }
        if let Some(position) = b.position {
            s.play_moved(&id, position)?;
        }
        let p = s.plays.get_mut(&id).ok_or_else(|| missing("session", &id))?;
        p.says(b.title, b.subtitle, b.picture);
        if let Some(st) = b.state {
            p.paused = st == PlayChangeState::Paused;
        }
        Ok(())
    }

    async fn end_session(&self, _: Claims, id: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        h.state().plays.remove(&id).map(drop).ok_or_else(|| missing("session", &id))
    }

    async fn add_audit(&self, c: Claims, b: AuditEntry) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
        let mut parts = b.action.split('.');
        let fine = b.action.len() <= 64
            && parts.next().is_some_and(|f| word(f) && f.starts_with(|c: char| c.is_ascii_lowercase()))
            && parts.all(word);
        if !fine {
            return Err(Problem::mismatch("action is a lowercase dotted id of at most 64 characters, such as channel.record"));
        }
        if b.detail.as_deref().is_some_and(|d| d.len() > 2048) || b.target.as_deref().is_some_and(|t| t.chars().count() > 256) {
            return Err(Problem::mismatch("detail is at most 2 KB and target at most 256 characters"));
        }
        let person = match b.person {
            Some(p) => Some(acting_for(&h, &c, &p)?.id),
            None => c.person.as_ref().map(|p| p.id.clone()),
        };
        let mut s = h.state();
        s.audit.push(AuditRow { time: jiff::Timestamp::now(), action: b.action, target: b.target, detail: b.detail, person });
        let over = s.audit.len().saturating_sub(10_000);
        s.audit.drain(..over);
        s.save()
    }

    async fn list_audit(&self, _: Claims, q: ListAuditParams) -> Result<AuditPage, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let newest_first: Vec<AuditRow> = h.state().audit.iter().rev().cloned().collect();
        let (rows, next) = page(&newest_first, q.cursor.as_deref(), q.limit.unwrap_or(50).min(200))?;
        Ok(AuditPage { rows, next })
    }

    async fn get_settings(&self, c: Claims) -> Result<Settings, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        let person = c.person.as_ref().map(|p| s.person_values(&p.id)).unwrap_or_default();
        let person_set = c.person.as_ref().map(|p| s.person_set(&p.id)).unwrap_or_default();
        Ok(Settings { values: s.values(), set: s.admin_set(), person, person_set })
    }

    async fn put_settings(&self, c: Claims, b: SettingsPut) -> Result<(), Problem> {
        if c.person.as_ref().is_some_and(|p| !p.admin) {
            return Err(Problem::new(403, "WM2007", "This account may not do that", "putSettings"));
        }
        let h = self.0.get().ok_or_else(gone)?;
        // Whose hosts a view loads pictures from is an administrator's to say, not the module's.
        let hosts: Vec<(&String, &Value)> = b.values.iter().filter(|(k, _)| is_picture_host(h.manifest(), k)).collect();
        if let Some((k, _)) = hosts.first()
            && c.person.is_none()
        {
            return Err(Problem::new(403, "WM2007", "This account may not do that", format!("only an administrator changes {k}")));
        }
        for (k, v) in hosts {
            let Some(address) = v.as_str().filter(|a| !a.trim().is_empty()) else { continue };
            let template = h.state().is_template(k);
            witty_hostkit::egress::picture_hosts(address, template).await.map_err(|why| bad_picture_host(k, address, why))?;
        }
        h.set_settings(b.values)
    }

    async fn put_my_settings(&self, c: Claims, b: PersonSettings) -> Result<(), Problem> {
        let Some(p) = c.person else {
            return Err(Problem::new(
                403,
                "WM4003",
                "No person",
                "putMySettings changes a person's own settings, and this call acts for nobody",
            )
            .fix("Call it with a person's token: from a route a person called, not from a job or an event."));
        };
        self.0.get().ok_or_else(gone)?.set_person_settings(&p.id, b.values)
    }

    async fn list_places(&self, c: Claims) -> Result<Places, Problem> {
        if !c.person.as_ref().is_some_and(|p| p.admin) {
            return Err(crate::browse::admins_only());
        }
        tokio::task::spawn_blocking(crate::browse::places).await.map_err(|e| Problem::unreachable(e.to_string()))
    }

    async fn list_folder(&self, c: Claims, q: ListFolderParams) -> Result<Folder, Problem> {
        if !c.person.as_ref().is_some_and(|p| p.admin) {
            return Err(crate::browse::admins_only());
        }
        tokio::task::spawn_blocking(move || crate::browse::folder(&q)).await.map_err(|e| Problem::unreachable(e.to_string()))?
    }

    async fn get_stats_catalog(&self, c: Claims) -> Result<StatsCatalog, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::catalog(viewers, c.person.as_ref())
    }

    async fn get_stats_now(&self, c: Claims, q: GetStatsNowParams) -> Result<StatsNow, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        let (viewers, n) = (s.stats.viewers, s.stats.readings);
        let out = crate::stats::now(viewers, c.person.as_ref(), &q, n)?;
        s.stats.readings += 1;
        Ok(out)
    }

    async fn get_stats_history(&self, c: Claims, q: GetStatsHistoryParams) -> Result<StatsHistory, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::history(viewers, c.person.as_ref(), &q)
    }

    async fn get_stats_drives(&self, c: Claims) -> Result<StatsDrives, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::drives(viewers, c.person.as_ref())
    }

    async fn get_stats_report(&self, c: Claims) -> Result<StatsReport, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        let libraries: Vec<(String, String, String)> =
            s.all_libraries().iter().map(|l| (l.id.clone(), l.name.clone(), l.kind.clone())).collect();
        crate::stats::report(s.stats.viewers, c.person.as_ref(), &libraries)
    }

    async fn get_secret(&self, _: Claims, name: String) -> Result<Secret, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let value = h.state().secrets.get(&name).cloned().ok_or_else(|| missing("secret", &name))?;
        Ok(Secret { name, value })
    }

    async fn list_store(&self, _: Claims, q: ListStoreParams) -> Result<StoreList, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let prefix = q.prefix.unwrap_or_default();
        let one = |(k, (version, value)): (&String, &(i64, Value))| StoreValue { key: k.clone(), value: value.clone(), version: *version };
        let all: Vec<StoreValue> = h.state().store.iter().filter(|(k, _)| k.starts_with(&prefix)).map(one).collect();
        let (entries, next) = page(&all, q.cursor.as_deref(), 100)?;
        Ok(StoreList { entries, next })
    }

    async fn get_store(&self, _: Claims, key: String) -> Result<StoreValue, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let (version, value) = h.state().store.get(&key).cloned().ok_or_else(|| missing("store entry", &key))?;
        Ok(StoreValue { key, value, version })
    }

    async fn put_store(&self, _: Claims, key: String, q: PutStoreParams, b: StorePut) -> Result<StoreValue, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        let now = s.store.get(&key).map_or(0, |e| e.0);
        if let Some(want) = q.if_match.as_ref().filter(|w| w.trim_matches('"') != now.to_string()) {
            return Err(Problem::new(412, "WM4002", "It changed in the meantime", format!("{key} is at version {now}, not {want}")));
        }
        s.store.insert(key.clone(), (now + 1, b.value.clone()));
        s.save()?;
        Ok(StoreValue { key, value: b.value, version: now + 1 })
    }

    async fn delete_store(&self, _: Claims, key: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.store.remove(&key);
        s.save()
    }

    async fn notify(&self, c: Claims, b: Notification) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.record().add(Kind::Notification, &c.process, json!(b));
        Ok(())
    }

    async fn put_wake(&self, _: Claims, key: String, b: WakePut) -> Result<(), Problem> {
        key_fits(&key)?;
        let h = self.0.get().ok_or_else(gone)?;
        let now = jiff::Timestamp::now().as_second();
        if b.at <= now || b.at > now + FURTHEST_WAKE {
            return Err(Problem::mismatch("at is a time after now and at most 366 days ahead, in seconds since 1970"));
        }
        let process = b.process.unwrap_or_default();
        if !process.is_empty() && !h.manifest().processes.contains_key(&process) {
            return Err(Problem::new(400, "WM1005", "Unknown process", format!("the module has no process {process:?}"))
                .fix("Name one of the module's processes, or leave process out for the main one."));
        }
        {
            let mut s = h.state();
            if !s.wakes.contains_key(&key) && s.wakes.len() >= MOST_WAKES {
                return Err(too_many("WM4022", "Too many wakes", "wakes", MOST_WAKES));
            }
            s.wakes.insert(key, Wake { at: b.at, process });
            s.save()?;
        }
        h.0.bell.notify_one();
        Ok(())
    }

    async fn delete_wake(&self, _: Claims, key: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.wakes.remove(&key).ok_or_else(|| missing("wake", &key))?;
        s.save()
    }

    async fn put_activity(&self, c: Claims, key: String, b: ActivityPut) -> Result<(), Problem> {
        key_fits(&key)?;
        let h = self.0.get().ok_or_else(gone)?;
        if !(1..=100).contains(&b.title.chars().count()) {
            return Err(Problem::mismatch("title is 1 to 100 characters"));
        }
        if b.progress.is_some_and(|p| !(0.0..=1.0).contains(&p)) {
            return Err(Problem::mismatch("progress is 0 to 1"));
        }
        if b.detail.as_ref().is_some_and(|d| d.chars().count() > 200) {
            return Err(Problem::mismatch("detail is at most 200 characters"));
        }
        let mut s = h.state();
        if !s.activities.contains_key(&key) && s.activities.len() >= MOST_ACTIVITIES {
            return Err(too_many("WM4023", "Too many activities", "activities on the Tasks page", MOST_ACTIVITIES));
        }
        s.activities.insert(key.clone(), Activity { key, process: c.process, title: b.title, progress: b.progress, detail: b.detail });
        Ok(())
    }

    async fn delete_activity(&self, _: Claims, key: String) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.state().activities.remove(&key);
        Ok(())
    }

    async fn get_folder_space(&self, _: Claims, setting: String) -> Result<FolderSpace, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let path = {
            let s = h.state();
            let p = s.schema.as_ref().map(|v| &v["properties"][setting.as_str()]);
            if p.is_none_or(|p| p["format"] != "folder") {
                return Err(Problem::mismatch(format!("{setting} isn't a setting with format folder")));
            }
            let set = s.settings.get(&setting).and_then(Value::as_str).filter(|f| !f.trim().is_empty());
            set.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("the setting {setting} has no folder set")))?.to_owned()
        };
        let (free, total) = tokio::task::spawn_blocking(move || crate::folders::space(&path))
            .await
            .ok()
            .flatten()
            .ok_or_else(|| Problem::new(500, "WM3004", "Something went wrong", format!("the volume of {setting} can't be read")))?;
        Ok(FolderSpace { free: free.min(i64::MAX as u64) as i64, total: total.min(i64::MAX as u64) as i64 })
    }

    async fn change_transcode(&self, _: Claims, session: String, b: TranscodeLimits) -> Result<(), Problem> {
        transcode::check_limits(&b)?;
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.end_idle(Instant::now());
        if s.recordings.contains_key(&session) {
            return Err(Problem::mismatch("a recording has no picture size or bitrate to change"));
        }
        let stream = s.streams.get_mut(&session).ok_or_else(|| missing("session", &session))?;
        if !stream.hls {
            return Err(Problem::mismatch("only an HLS session has limits to change: this one makes a file"));
        }
        // The real host applies it at the next segment boundary, on the same timeline and playlist.
        stream.limits.max_height = b.max_height.or(stream.limits.max_height);
        stream.limits.max_kbps = b.max_kbps.or(stream.limits.max_kbps);
        // Another size or bitrate is another picture, so the video isn't copied any more.
        stream.copy_video = false;
        stream.last = Instant::now();
        Ok(())
    }
    async fn get_transcode(&self, c: Claims, session: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.end_idle(Instant::now());
        let runs = s.streams.contains_key(&session) || s.recordings.contains_key(&session);
        // Another module's is as one that isn't there, so nobody learns of it.
        let ours = s.started_by.get(&session) == Some(&c.module);
        if runs && ours { Ok(()) } else { Err(missing("session", &session)) }
    }

    async fn job_progress(&self, c: Claims, b: Progress) -> Result<(), Problem> {
        let d = json!({"run": b.run, "state": "running", "done": b.done, "note": b.note});
        self.0.get().ok_or_else(gone)?.record().add(Kind::Job, &c.process, d);
        Ok(())
    }

    async fn list_users(&self, _: Claims) -> Result<Users, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let one = |p: &Person| User { id: p.id.clone(), name: p.name.clone(), admin: p.admin, avatar: None };
        let users = h.state().people.iter().map(one).collect();
        Ok(Users { users })
    }

    async fn get_user_limits(&self, c: Claims, id: String) -> Result<PersonLimits, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        let p = s.people.iter().find(|p| p.id == id).ok_or_else(|| missing("person", &id))?;
        // Another module's switches count in `limited`, and are never named.
        let own = format!("{}.", c.module);
        Ok(PersonLimits {
            limits: p.limits.iter().filter(|l| l.starts_with(&own)).cloned().collect(),
            limited: made::limited(p) || !p.limits.is_empty(),
            max_age: p.max_age,
            kinds_off: p.kinds_off.clone(),
            channels_off: p.channels_off.clone(),
        })
    }

    async fn get_feature(&self, _: Claims, name: String) -> Result<Feature, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if let Some(p) = h.0.o.provided.iter().find(|p| p.feature == name) {
            let version = p.contract["version"].as_str().unwrap_or("1.0.0").to_owned();
            return Ok(Feature { name, version, provider: crate::FAKE_PROVIDER.into() });
        }
        let m = h.manifest();
        let f = m.provides.iter().find(|p| p.name == name).ok_or_else(|| missing("shared feature here", &name))?;
        Ok(Feature { name, version: f.version.clone(), provider: m.id.clone() })
    }

    async fn call_feature(&self, c: Claims, name: String, call: String, b: FeatureCall) -> Result<FeatureAnswer, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let fake = h.0.o.provided.iter().find(|p| p.feature == name);
        let (contract, process) = match fake {
            Some(p) => (p.contract.clone(), None),
            None => {
                let f = h.manifest().provides.iter().find(|p| p.name == name).ok_or_else(|| missing("shared feature here", &name))?;
                // The contract says which calls there are, and what a request and an answer look like.
                let text = std::fs::read_to_string(h.0.o.dir.join(Path::new(&f.contract)))
                    .map_err(|e| Problem::mismatch(format!("{}: {e}", f.contract)))?;
                let contract: Value = serde_json::from_str(&text).map_err(|e| Problem::mismatch(format!("{}: {e}", f.contract)))?;
                (contract, Some(f.process.clone()))
            }
        };
        let (request, response) =
            witty_schemas::feature_call(&contract, &call).ok_or_else(|| missing(&format!("call of the feature {name}"), &call))?;
        let check = |schema: &Value, v: &Value| -> Result<Option<String>, Problem> {
            let v2 = witty_schemas::compile(schema).map_err(Problem::mismatch)?;
            Ok(witty_schemas::mismatches(&v2, v).first().map(|m| format!("{}: {}", m.pointer, m.message)))
        };
        if let Some(m) = check(request, &b)? {
            return Err(Problem::mismatch(format!("the request of {name}.{call} doesn't match its contract at {m}")));
        }
        let answer = match (fake, process) {
            (Some(p), _) => (p.handler)(&call, b)?,
            (None, process) => {
                let process = process.unwrap_or_default();
                let l = h.process(&process)?.acquire().await?;
                let asked = h.asked(c.person.as_ref(), &process, std::time::Duration::from_secs(30));
                l.client(&asked)?.answer_feature(&name, &call, &b).await?
            }
        };
        if let Some(m) = check(response, &answer)? {
            return Err(Problem::new(502, "WM3006", "The answer doesn't match the contract", format!("{name}.{call} at {m}")));
        }
        Ok(answer)
    }

    async fn emit_event(&self, c: Claims, b: EmitEvent) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let m = h.manifest();
        let read = |name: &str| -> Result<Value, Problem> {
            let text = std::fs::read_to_string(h.0.o.dir.join(Path::new(name))).map_err(|e| Problem::mismatch(e.to_string()))?;
            serde_json::from_str(&text).map_err(|e| Problem::mismatch(format!("{name}: {e}")))
        };
        // One of the module's own events, <module>.<type>; or one of the contract of a feature it
        // provides, which the host delivers as <feature>.<type>.
        let (kind, schema) = match m.events.emit.iter().find(|e| e.r#type == b.r#type) {
            Some(declared) => (format!("{}.{}", m.id, b.r#type), read(&declared.schema)?),
            None => {
                let mut found = None;
                for p in &m.provides {
                    if let Some(s) = witty_schemas::feature_event(&read(&p.contract)?, &b.r#type) {
                        found = Some((format!("{}.{}", p.name, b.r#type), s.clone()));
                        break;
                    }
                }
                found.ok_or_else(|| {
                    Problem::mismatch(format!(
                        "witty.json's events.emit has no {}, and no feature the module provides has that event",
                        b.r#type
                    ))
                })?
            }
        };
        let v = witty_schemas::compile(&schema).map_err(Problem::mismatch)?;
        if let Some(w) = witty_schemas::mismatches(&v, &b.data).first() {
            return Err(Problem::mismatch(format!("the event's data{}: {}", w.pointer, w.message)));
        }
        h.record().add(Kind::Emitted, &c.process, json!({"type": kind, "data": b.data}));
        let e = module::Event { source: m.id.clone(), ..Default::default() };
        h.queue(module::Event { id: witty_hostkit::secret()[..16].into(), r#type: kind, time: jiff::Timestamp::now(), data: b.data, ..e });
        Ok(())
    }

    async fn open_socket(
        &self,
        c: Claims,
        operation_id: String,
        q: OpenSocketParams,
        upgrade: axum::extract::ws::WebSocketUpgrade,
    ) -> Result<Response, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let opened = h.open_process_socket(&c.process, c.person.as_ref(), &operation_id, q.witty_socket.as_deref()).await?;
        Ok(witty_hostkit::socket::hold(upgrade, h.socket_limits()).on_upgrade(|other| opened.relay(other)))
    }

    async fn get_container_engine(&self, _: Claims) -> Result<ContainerEngine, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let engines = h.manifest().permission("containers").map(|p| p.engines.clone()).unwrap_or_default();
        Ok(match h.0.o.container_engine.clone() {
            Some(e) if witty_hostkit::containers::wanted(&e, &engines) => e,
            Some(_) => witty_hostkit::containers::none(&engines),
            None => witty_hostkit::containers::find(&engines).await,
        })
    }

    async fn list_tools(&self, _: Claims) -> Result<Tools, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let asked = h.manifest().permission("programs").map(|p| p.programs.clone()).unwrap_or_default();
        let one = |name: &String| {
            let path = h.program(name)?.to_string_lossy().into_owned();
            Some(Tool { name: name.strip_prefix("tool:").unwrap_or(name).into(), version: None, path })
        };
        Ok(Tools { tools: asked.iter().filter_map(one).collect() })
    }
}

/// Answers with a part of a file, or all of it: with its type, length and range.
fn streamed(h: &HeaderMap, all: axum::body::Bytes, kind: &str) -> Response {
    let len = all.len();
    let mut r = Response::builder().header(header::ACCEPT_RANGES, "bytes").header(header::CONTENT_TYPE, kind);
    let (from, to) = match h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes=")) {
        None => (0, len),
        Some(range) => {
            let (a, b) = range.split_once('-').unwrap_or((range, ""));
            let fits = match (a.parse::<usize>(), b.parse::<usize>()) {
                (Ok(a), Ok(b)) if a <= b && a < len => Some((a, b.min(len - 1))),
                (Ok(a), Err(_)) if b.is_empty() && a < len => Some((a, len - 1)),
                (Err(_), Ok(n)) if a.is_empty() && n > 0 && len > 0 => Some((len.saturating_sub(n), len - 1)),
                _ => None,
            };
            let Some((a, b)) = fits else {
                let r = r.status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}"));
                return r.body(axum::body::Body::empty()).unwrap_or_default();
            };
            r = r.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {a}-{b}/{len}"));
            (a, b + 1)
        }
    };
    // The host keeps an upload in memory; the module gets it as a stream all the same.
    r.header(header::CONTENT_LENGTH, to - from).body(axum::body::Body::from(all.slice(from..to))).unwrap_or_default()
}

/// Answers with a part of a file, or all of it.
fn ranged(h: &HeaderMap, all: Vec<u8>) -> Response {
    let kind = (header::CONTENT_TYPE, "application/octet-stream".to_owned());
    let takes = (header::ACCEPT_RANGES, "bytes".to_owned());
    match crate::disk::span(h, all.len() as u64) {
        Err(refused) => refused,
        Ok(None) => ([kind, takes], all).into_response(),
        Ok(Some((from, to))) => {
            let to = to.min(from + ITEM_READ_MOST as u64 - 1);
            let range = (header::CONTENT_RANGE, format!("bytes {from}-{to}/{}", all.len()));
            (StatusCode::PARTIAL_CONTENT, [kind, takes, range], all[from as usize..=to as usize].to_vec()).into_response()
        }
    }
}

/// A play route, and the module that set it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetRoute {
    pub route: String,
    pub by: String,
}

/// Whether a route is one a module's own player answers: `/play/<kind>/<module>/…`, at most 512
/// characters, with no scheme or host, no `..`, `#`, `\`, spaces or control characters.
pub fn play_route_fits(module: &str, route: &str) -> Result<(), String> {
    if route.chars().count() > 512 {
        return Err("route is longer than 512 characters".into());
    }
    if route.contains("..")
        || route.contains('#')
        || route.contains('\\')
        || route.contains("//")
        || route.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("route can't have .., #, \\, //, spaces or control characters".into());
    }
    let path = route.split('?').next().unwrap_or_default();
    let mut parts = path.strip_prefix("/play/").ok_or("route starts /play/<kind>/<module id>/")?.splitn(3, '/');
    let kind = parts.next().unwrap_or_default();
    if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err("route's kind is lowercase letters, digits and -".into());
    }
    if parts.next() != Some(module) {
        return Err(format!("route is for this module's own player: /play/{kind}/{module}/…"));
    }
    if parts.next().is_none_or(str::is_empty) {
        return Err(format!("route names what to play after /play/{kind}/{module}/"));
    }
    Ok(())
}
