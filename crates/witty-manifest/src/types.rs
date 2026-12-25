// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

#![allow(missing_docs, reason = "schemas/7/manifest.json says what each field means, and is what editors show")]

use crate::release;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, time::Duration};

macro_rules! object {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident: $t:ty,)* })*) => { $(
        $(#[$m])*
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($(#[$fm])* #[serde(skip_serializing_if = "is_default")] pub $f: $t,)* }
    )* };
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

object! {
    /// `witty.json`.
    Manifest {
        #[serde(rename = "$schema")]
        schema: String,
        id: String,
        name: String,
        version: String,
        line: String,
        publisher: String,
        license: String,
        repo: String,
        homepage: String,
        status: String,
        status_note: String,
        api: String,
        server: String,
        summary: String,
        description: String,
        icon: String,
        screenshots: Vec<String>,
        categories: Vec<String>,
        requires: BTreeMap<String, String>,
        permissions: Vec<Permission>,
        processes: BTreeMap<String, Process>,
        routes: String,
        ui: Ui,
        views: BTreeMap<String, View>,
        extends: Extends,
        declares: Declares,
        launches: Vec<Launch>,
        provides: Vec<Provide>,
        uses: Vec<Use>,
        events: Events,
        data: Option<Data>,
        settings: String,
        settings_pages: Vec<SettingsPage>,
        native: String,
        rooms: BTreeMap<String, Room>,
        library_files: Option<LibraryFiles>,
        bundled: Vec<Bundled>,
        locales: String,
        build: BTreeMap<String, Build>,
    }
    /// A capability asked for, and why.
    Permission {
        capability: String,
        why: String,
        optional: bool,
        hosts: Vec<String>,
        any: bool,
        programs: Vec<String>,
        /// What one run of a program may use, by its name in `programs`.
        program_limits: BTreeMap<String, Limits>,
        devices: Vec<String>,
        /// For `containers`: the images it runs.
        images: Vec<String>,
        /// For `containers`: the engines it works with; empty is any.
        engines: Vec<String>,
        features: Vec<String>,
        ports: Vec<Port>,
        beside: Vec<String>,
    }
    /// A range of ports on the home network.
    Port { protocol: String, from: u32, to: u32, why: String, }
    /// An installed app a `launch` action of the module may open.
    Launch { android: String, why: String, }
    /// A native part the package bundles or the module links, with its credit.
    Bundled {
        name: String,
        version: String,
        license: String,
        source: String,
        text: String,
        offer: String,
        /// Its files for each platform (`linux-x64`), each under `bundled/<platform>/`.
        files: BTreeMap<String, Vec<String>>,
    }
    /// One program the module runs.
    Process {
        run: String,
        entry: String,
        /// A helper's arguments; `$WITTY_BUNDLED` and `$WITTY_DATA` are replaced by the host.
        args: Vec<String>,
        /// A helper: built with the system's C library, packed under `bundled/<platform>/`, and the
        /// only kind of process that may load native libraries.
        helper: bool,
        idle_stop: String,
        start_timeout: String,
        /// `None` is all of the module's, and an empty list is none.
        permissions: Option<Vec<String>>,
        /// An optional permission of the module: the process runs only when it is granted.
        opt_in: String,
        limits: Limits,
    }
    /// A program the module has the host start in a closed room, and the most a start may ask for.
    Room {
        program: RoomProgram,
        /// How many may run at once: one when it isn't said.
        at_once: Option<u32>,
        memory_mb: u64,
        seconds: u64,
        cpu: Option<f64>,
        threads: Option<u32>,
        gpu: bool,
        jit: bool,
        shared_memory: bool,
        why: String,
    }
    /// Which program a room runs: one of the package's, or one `native.json` lists.
    RoomProgram { package: String, native: String, }
    /// What a process may use.
    Limits { memory: String, cpu: Option<f64>, processes: Option<u32>, files: Option<u32>, disk: String, reason: String, }
    /// The module's SDUI documents.
    Ui { documents: Vec<String>, }
    /// A custom view.
    View {
        root: String,
        title: String,
        fallback: serde_json::Value,
        features: Vec<String>,
        images: Vec<String>,
        /// Server settings whose address the view may also load pictures from.
        image_settings: Vec<String>,
        display: String,
        gives: String,
        parental: String,
    }
    /// What an entry does when picked: one of the three.
    Run { call: Option<String>, page: Option<String>, view: Option<String>, }
    /// An entry in one of the host's menus, on an item or library, or in the player.
    Contribution {
        id: String,
        label: String,
        icon: String,
        admin: bool,
        run: Run,
        after: String,
        version: u32,
        later: String,
        menu: String,
        on: String,
        place: String,
        media_kinds: Vec<String>,
        library_kinds: Vec<String>,
        kinds: Vec<String>,
        confirm: String,
        before: String,
        saves: Vec<String>,
        parental: String,
    }
    /// Work the host schedules.
    Job { id: String, label: String, process: String, every: String, after: String, at: String, at_start: bool, timeout: String, by_hand: bool, }
    /// The library kinds the module scans.
    Scan { library_kinds: Vec<String>, item_kinds: Vec<String>, process: String, describe: bool, identify: bool, batch: bool, extensions: Vec<String>, hashes: Vec<String>, facets: Vec<Facet>, }
    /// A question an administrator's diagnostics ask the module.
    Check { id: String, label: String, process: String, }
    /// Folders or files an administrator may have the module diagnose.
    Diagnose { process: String, kinds: Vec<DiagnoseKind>, options: String, }
    /// One kind of folder or file a diagnose takes.
    DiagnoseKind { name: String, title: String, markers: Vec<String>, extensions: Vec<String>, }
    /// A way to group and filter the library, filled in by the module's `scanDescribe`.
    Facet { id: String, label: String, }
    /// A player or reader: a view for media kinds or file formats. A player may have no view.
    Opens { media_kinds: Vec<String>, kinds: Vec<String>, formats: Vec<String>, view: String, stream: String, open: bool, book: bool, parental: String, }
    /// What the module adds to the host's extension points.
    Extends {
        menus: Vec<Contribution>,
        actions: Vec<Contribution>,
        player_controls: Vec<Contribution>,
        jobs: Vec<Job>,
        scan: Option<Scan>,
        checks: Vec<Check>,
        diagnose: Option<Diagnose>,
        players: Vec<Opens>,
        readers: Vec<Opens>,
        setup: Vec<Contribution>,
        visualizer: Option<Visualizer>,
        doctor: bool,
    }
    /// Something with an id and a label.
    Named { id: String, label: String, icon: String, }
    /// A log topic, with the label a log filter shows.
    LogTopic { id: String, label: String, description: String, }
    /// A page of the module's settings, drawn by the server.
    SettingsPage { id: String, title: String, after: String, keywords: Vec<String>, notes: Vec<Note>, admin: bool, launch: String, hidden: bool, parental: String, }
    /// A note on a settings page.
    Note { label: String, text: String, }
    /// Files for the apps' visualizer.
    Visualizer { effects: String, library: String, transitions: String, palettes: String, guard: String, parental: String, }
    /// Facts a host reads without running anything.
    Declares {
        library_kinds: Vec<Named>,
        media_kinds: Vec<Named>,
        parental: Vec<Named>,
        log_topics: Vec<LogTopic>,
        notify_kinds: Vec<Named>,
        flags: Vec<String>,
    }
    /// A shared feature offered to other modules.
    Provide { name: String, version: String, contract: String, process: String, label: String, }
    /// A shared feature used.
    Use { name: String, range: String, optional: bool, }
    /// Events wanted and sent.
    Events { subscribe: Vec<Subscription>, emit: Vec<Emit>, }
    /// An event sent, with the schema of its data.
    Emit { r#type: String, schema: String, }
    /// What the module keeps.
    Data { format: Option<u32>, migrates_from: Option<u32>, migrations: String, backup: String, export: bool, uninstall: String, personal: bool, }
    /// What the module may write into a library's folder.
    LibraryFiles { max_bytes: Option<u64>, }
    /// How one process is made.
    Build { kind: String, main: String, command: Vec<String>, loads_libraries: bool, }
}

/// An event wanted. In `witty.json` it may be just the type.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Either", into = "Either")]
pub struct Subscription {
    pub r#type: String,
    pub wake: bool,
    pub process: String,
    /// Only for items (or a library) of these kinds. Empty: of any.
    pub kinds: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Either {
    Short(String),
    Long {
        r#type: String,
        #[serde(default, skip_serializing_if = "is_default")]
        wake: bool,
        #[serde(default, skip_serializing_if = "is_default")]
        process: String,
        #[serde(default, skip_serializing_if = "is_default")]
        kinds: Vec<String>,
    },
}

impl From<Either> for Subscription {
    fn from(e: Either) -> Self {
        match e {
            Either::Short(r#type) => Self { r#type, ..Self::default() },
            Either::Long { r#type, wake, process, kinds } => Self { r#type, wake, process, kinds },
        }
    }
}

impl From<Subscription> for Either {
    fn from(s: Subscription) -> Self {
        if s.wake || !s.process.is_empty() || !s.kinds.is_empty() {
            Self::Long { r#type: s.r#type, wake: s.wake, process: s.process, kinds: s.kinds }
        } else {
            Self::Short(s.r#type)
        }
    }
}

impl Subscription {
    /// Whether this takes an event with this data: of any kind, or of one of [`kinds`](Self::kinds).
    pub fn takes(&self, data: &serde_json::Value) -> bool {
        self.kinds.is_empty() || data["kind"].as_str().is_some_and(|k| self.kinds.iter().any(|x| x == k))
    }
}

impl Manifest {
    /// The release line it says beside its version, when it says one.
    pub fn said_line(&self) -> Option<&str> {
        Some(self.line.as_str()).filter(|l| !l.is_empty())
    }

    /// The data it keeps, when it keeps any.
    pub fn keeps(&self) -> Option<release::Data> {
        self.data.as_ref().map(|d| release::Data { format: d.format.unwrap_or(1), migrates_from: d.migrates_from.unwrap_or(1) })
    }

    /// What it is as a build on offer. `Err` when its version isn't one, which reading it rules out.
    pub fn offer(&self) -> Result<release::Offer<'_>, String> {
        Ok(release::Offer { release: self.version.parse()?, api: &self.api, server: &self.server, data: self.keeps(), withdrawn: false })
    }

    /// The programs of its own that it starts and that are no process of it: what `programs` lists
    /// that is neither a tool of the host nor one of its processes.
    pub fn own_programs(&self) -> impl Iterator<Item = &str> {
        let all = self.permission("programs").map(|p| p.programs.as_slice()).unwrap_or_default();
        let started = all.iter().map(String::as_str).filter(|p| !p.starts_with("tool:"));
        // One given by its path is a file of the package as it is.
        let in_rooms = self.rooms.values().map(|r| r.program.package.as_str()).filter(|p| !p.is_empty() && !p.contains('/'));
        let names: std::collections::BTreeSet<&str> = started.chain(in_rooms).filter(|p| !self.processes.contains_key(*p)).collect();
        names.into_iter()
    }

    /// The process that answers what names none: `main`, or the only one.
    pub fn main(&self) -> Option<&str> {
        match self.processes.get_key_value("main") {
            Some((k, _)) => Some(k),
            None if self.processes.len() == 1 => self.processes.keys().next().map(String::as_str),
            None => None,
        }
    }

    /// Finds a permission by its capability.
    pub fn permission(&self, capability: &str) -> Option<&Permission> {
        self.permissions.iter().find(|p| p.capability == capability)
    }

    /// What a process may be given: its own list, or the module's.
    pub fn capabilities(&self, process: &str) -> Vec<String> {
        match self.processes.get(process).and_then(|p| p.permissions.clone()) {
            Some(own) => own,
            None => self.permissions.iter().map(|p| p.capability.clone()).collect(),
        }
    }
}

impl Process {
    /// The program's name in the package, under `bin/<os>-<arch>/`, or `bundled/<os>-<arch>/` for
    /// a helper.
    pub fn program<'a>(&'a self, name: &'a str) -> &'a str {
        if self.entry.is_empty() { name } else { &self.entry }
    }

    /// The folder of the package its program is in, for a platform such as `linux-x64`.
    pub fn folder(&self, platform: &str) -> String {
        format!("{}/{platform}", if self.helper { BUNDLED } else { "bin" })
    }

    /// Where its program is in the package, for a platform, without `.exe`.
    pub fn path(&self, name: &str, platform: &str) -> String {
        format!("{}/{}", self.folder(platform), self.program(name))
    }
}

/// The folder of a package that holds its bundled native files, one folder for each platform.
pub const BUNDLED: &str = "bundled";

/// The settings keyword of the one property whose value is the library an administrator
/// supplies (capability `native.userLibrary`).
pub const USER_LIBRARY: &str = "x-witty-user-library";

/// The capability that lets a helper load the library an administrator supplies.
pub const USER_LIBRARY_CAPABILITY: &str = "native.userLibrary";

/// Reads one of the manifest's durations, such as `30s`.
pub fn duration(s: &str) -> Option<Duration> {
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let n: u64 = s[..split].parse().ok()?;
    match &s[split..] {
        "ms" => Some(Duration::from_millis(n)),
        "s" => Some(Duration::from_secs(n)),
        "m" => n.checked_mul(60).map(Duration::from_secs),
        "h" => n.checked_mul(3600).map(Duration::from_secs),
        _ => None,
    }
}

/// The most a file written into a library may be, when the manifest says nothing: 4 GiB.
pub const LIBRARY_FILE_DEFAULT: u64 = 4 << 30;

/// The most `libraryFiles.maxBytes` may be: 64 GiB.
pub const LIBRARY_FILE_MOST: u64 = 64 << 30;

/// The longest a job's `after` may be: 24 hours.
pub const JOB_AFTER_MOST: Duration = Duration::from_secs(24 * 3600);

impl Manifest {
    /// The most bytes one file written into a library may be.
    pub fn library_file_most(&self) -> u64 {
        self.library_files.as_ref().and_then(|l| l.max_bytes).unwrap_or(LIBRARY_FILE_DEFAULT).min(LIBRARY_FILE_MOST)
    }
}

/// Reads one of the manifest's sizes, such as `128MB`, in bytes.
pub fn size(s: &str) -> Option<u64> {
    let split = s.find(|c: char| !c.is_ascii_digit())?;
    let unit = match &s[split..] {
        "B" => 1,
        "KB" => 1 << 10,
        "MB" => 1 << 20,
        "GB" => 1 << 30,
        _ => return None,
    };
    s[..split].parse::<u64>().ok()?.checked_mul(unit)
}
