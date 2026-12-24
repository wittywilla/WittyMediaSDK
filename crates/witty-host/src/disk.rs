// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Folder libraries: a folder of this computer whose files the module's scan hooks make into items,
//! as a server's library is, and that is scanned again when its files change. Their files are read
//! from the disk a piece at a time, never whole.

use crate::{FolderLibrary, Kind, Weak, WittyHost, hashes};
use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use jiff::Timestamp;
use serde_json::json;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, sync::mpsc, task::JoinHandle};
use witty_api::{
    Problem,
    host::{Item, ItemFile, Library, events},
    module,
};

/// How long a folder must be quiet after a change before it is scanned again, unless
/// [`Options::rescan_after`](crate::Options::rescan_after) says otherwise.
pub const RESCAN_AFTER: Duration = Duration::from_secs(2);

/// The bytes of a file a scan sent: held in memory (a test's), or a file on the disk.
#[derive(Debug, Clone)]
pub enum ScanBytes {
    /// What a test gave.
    Held(Arc<[u8]>),
    /// A file of a folder library.
    Disk(PathBuf),
}

impl ScanBytes {
    /// How long it is. A file that can't be read is empty.
    pub fn len(&self) -> usize {
        match self {
            Self::Held(b) => b.len(),
            Self::Disk(p) => std::fs::metadata(p).map_or(0, |m| usize::try_from(m.len()).unwrap_or(usize::MAX)),
        }
    }

    /// At most `most` bytes from `from` on.
    pub fn read(&self, from: usize, most: usize) -> std::io::Result<Vec<u8>> {
        match self {
            Self::Held(b) => Ok(b.get(from..).map_or(&[][..], |b| &b[..most.min(b.len())]).to_vec()),
            Self::Disk(p) => {
                let mut f = std::fs::File::open(p)?;
                f.seek(SeekFrom::Start(from as u64))?;
                let mut out = Vec::with_capacity(most.min(1 << 20));
                f.take(most as u64).read_to_end(&mut out)?;
                Ok(out)
            }
        }
    }
}

/// A file a scan sends to the module's identify hook.
#[derive(Debug, Clone)]
pub struct ScanFile {
    /// Relative to the library's folder, with `/` between names.
    pub path: String,
    pub size: u64,
    pub modified: Option<Timestamp>,
    pub hashes: Option<module::Hashes>,
    pub bytes: ScanBytes,
}

/// A file found in a library's folder.
#[derive(Debug, Clone)]
struct Found {
    path: String,
    size: u64,
    modified: Option<Timestamp>,
}

/// Every file under a folder, by its path relative to it, in order of name. Hidden files and
/// folders (a name that starts with a dot) are left out, and a link to a folder isn't followed.
fn walk(root: &Path) -> Vec<Found> {
    fn go(dir: &Path, under: &str, out: &mut Vec<Found>) {
        let Ok(read) = std::fs::read_dir(dir) else { return };
        let mut all: Vec<std::fs::DirEntry> = read.flatten().collect();
        all.sort_by_key(std::fs::DirEntry::file_name);
        for e in all {
            let Ok(name) = e.file_name().into_string() else { continue };
            if name.starts_with('.') || name.contains('\\') {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            let path = if under.is_empty() { name } else { format!("{under}/{name}") };
            if kind.is_dir() {
                go(&e.path(), &path, out);
            } else if let Ok(m) = std::fs::metadata(e.path())
                && m.is_file()
            {
                let modified = m.modified().ok().and_then(|t| Timestamp::try_from(t).ok());
                out.push(Found { path, size: m.len(), modified });
            }
        }
    }
    let mut out = vec![];
    go(root, "", &mut out);
    out
}

/// The files of one folder, without those of the folders in it.
fn beside(folder: &Path) -> Vec<Found> {
    let mut out = vec![];
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let Ok(m) = std::fs::metadata(e.path()) else { continue };
        if m.is_file() && !name.contains('\\') {
            let modified = m.modified().ok().and_then(|t| Timestamp::try_from(t).ok());
            out.push(Found { path: name, size: m.len(), modified });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// A server's libraries and titles have whole numbers for ids, and modules keep them as such: so a folder's do too.
/// 53 bits of a hash, which a number in JavaScript holds exactly; never 0, which stands for none.
fn number_of(text: &str) -> String {
    let first = Sha1::digest(text.as_bytes()).iter().take(8).fold(0_u64, |n, b| (n << 8) | u64::from(*b));
    (first >> 11).max(1).to_string()
}

/// The id of the library of a folder: the same for the same folder every time.
pub fn library_id(folder: &Path) -> String {
    number_of(&folder.to_string_lossy())
}

/// The id of an item of a folder library, from its library and its first file (or its group).
fn item_id(library: &str, key: &str) -> String {
    number_of(&format!("{library}/{key}"))
}

/// The answer for a part that a file of `len` bytes doesn't have.
fn not_there(len: u64) -> Response {
    let why = format!("the file has {len} bytes, and the part asked for isn't among them");
    let mut r = Problem::new(416, "WM3002", "The request doesn't match the contract", why).into_response();
    if let Ok(v) = header::HeaderValue::from_str(&format!("bytes */{len}")) {
        r.headers_mut().insert(header::CONTENT_RANGE, v);
    }
    r
}

/// The part of `len` bytes a request's `Range` asks for: `Ok(None)` for all of it (no range, or one
/// that isn't of bytes), `Ok(Some((first, last)))` for one part, and the 416 answer for a part that
/// isn't there.
pub fn span(h: &HeaderMap, len: u64) -> Result<Option<(u64, u64)>, Response> {
    let Some(r) = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    let (from, to) = r.split_once('-').unwrap_or((r, ""));
    if len == 0 {
        return Err(not_there(0));
    }
    let (from, to) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(f), Ok(t)) => (f, t.min(len - 1)),
        (Ok(f), Err(_)) => (f, len - 1),
        (Err(_), Ok(last)) => (len.saturating_sub(last), len - 1),
        _ => (1, 0),
    };
    if from > to || from >= len {
        return Err(not_there(len));
    }
    Ok(Some((from, to)))
}

/// How much of a file is read at once when it is served.
const PIECE: usize = 64 << 10;

/// Serves a file of the disk, or the part of it the request's `Range` asks for, read a piece at a
/// time as it is sent.
pub async fn serve_file(file: &Path, h: &HeaderMap) -> Result<Response, Problem> {
    let unreadable = |e: std::io::Error| Problem::new(404, "WM4001", "It isn't there", format!("the file can't be read: {e}"));
    let mut f = tokio::fs::File::open(file).await.map_err(unreadable)?;
    let len = f.metadata().await.map_err(unreadable)?.len();
    let (status, from, count, range) = match span(h, len) {
        Err(refused) => return Ok(refused),
        Ok(None) => (StatusCode::OK, 0, len, None),
        Ok(Some((a, b))) => (StatusCode::PARTIAL_CONTENT, a, b - a + 1, Some(format!("bytes {a}-{b}/{len}"))),
    };
    tokio::io::AsyncSeekExt::seek(&mut f, SeekFrom::Start(from)).await.map_err(unreadable)?;
    let pieces = futures_util::stream::unfold(Some(f.take(count)), |r| async move {
        let mut r = r?;
        let mut buf = vec![0; PIECE];
        match r.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), Some(r)))
            }
            // The answer ends with the error, and nothing is read after it.
            Err(e) => Some((Err(e), None)),
        }
    });
    let mut a = (status, Body::from_stream(pieces)).into_response();
    let headers = a.headers_mut();
    headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::ACCEPT_RANGES, header::HeaderValue::from_static("bytes"));
    headers.insert(header::CONTENT_LENGTH, count.into());
    if let Some(r) = range.and_then(|r| header::HeaderValue::from_str(&r).ok()) {
        headers.insert(header::CONTENT_RANGE, r);
    }
    Ok(a)
}

/// What a scan of a folder library did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderScan {
    /// The scan's id, as its events say.
    pub scan: String,
    /// The items it added, by id.
    pub added: Vec<String>,
    /// The items whose files changed, by id.
    pub changed: Vec<String>,
    /// The items whose files went, by id.
    pub removed: Vec<String>,
}

/// The watcher of a folder library, and what scans it again when it changes. Both end when it goes.
pub struct Watching {
    _watcher: notify::RecommendedWatcher,
    task: JoinHandle<()>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Scans a library again when its folder has been quiet for `quiet` after a change.
async fn rescan_on_change(h: Weak, library: String, mut changes: mpsc::UnboundedReceiver<()>, quiet: Duration) {
    while changes.recv().await.is_some() {
        // One copy is often many changes: wait until there are none for a while.
        loop {
            match tokio::time::timeout(quiet, changes.recv()).await {
                Ok(Some(())) => {}
                Ok(None) => return,
                Err(_) => break,
            }
        }
        let Some(h) = h.get() else { return };
        if let Err(p) = h.rescan(&library).await {
            h.0.record.log("", &format!("the library {library} couldn't be scanned again: {p}"));
        }
    }
}

impl WittyHost {
    /// The library kinds the module scans, and the scan's other settings.
    fn scan_settings(&self) -> witty_manifest::Scan {
        self.0.o.manifest.extends.scan.clone().unwrap_or_default()
    }

    /// Checks a folder library before it is made: its kind is one the module scans, and its folder is
    /// one. Gives the library, and the folder as it really is.
    fn folder_library(&self, f: &FolderLibrary) -> Result<(Library, PathBuf), Problem> {
        let scan = self.scan_settings();
        if !scan.library_kinds.contains(&f.kind) {
            return Err(Problem::mismatch(format!(
                "the module scans libraries of the kinds {:?} (extends.scan.libraryKinds), not {:?}",
                scan.library_kinds, f.kind
            )));
        }
        let folder = f.path.canonicalize().map_err(|e| Problem::mismatch(format!("{}: {e}", f.path.display())))?;
        if !folder.is_dir() {
            return Err(Problem::mismatch(format!("{} isn't a folder", folder.display())));
        }
        let l = Library {
            id: library_id(&folder),
            name: f.name.clone(),
            kind: f.kind.clone(),
            created_at: Timestamp::now(),
            ..Default::default()
        };
        Ok((l, folder))
    }

    /// Adds the libraries [`Options::folder_library`](crate::Options::folder_library) gave, watches
    /// them and scans each, as the host starts.
    pub(crate) fn start_folders(&self) -> Result<(), Problem> {
        for f in &self.0.o.folders {
            let (l, folder) = self.folder_library(f)?;
            let id = l.id.clone();
            self.state().add_folder_library(l, folder.clone())?;
            self.watch(&id, &folder)?;
            let h = self.weak();
            self.0.tasks.lock().expect("never held over a panic").push(tokio::spawn(async move {
                if let Some(h) = h.get()
                    && let Err(p) = h.rescan(&id).await
                {
                    h.0.record.log("", &format!("the library {id} couldn't be scanned: {p}"));
                }
            }));
        }
        Ok(())
    }

    /// Adds a library of a folder of this computer while the host runs, as an administrator does:
    /// `kind` is one of the library kinds the module scans (`extends.scan.libraryKinds`), and its
    /// items are of the kinds the module's identify hook says. It is scanned before this returns,
    /// and again whenever its files change. Gives the library.
    pub async fn add_folder_library(&self, name: &str, kind: &str, path: &Path) -> Result<Library, Problem> {
        let (l, folder) = self.folder_library(&FolderLibrary { name: name.into(), kind: kind.into(), path: path.into() })?;
        let id = l.id.clone();
        self.state().add_folder_library(l, folder.clone())?;
        if let Err(p) = self.watch(&id, &folder) {
            drop(self.state().remove_library(&id));
            return Err(p);
        }
        self.rescan(&id).await?;
        let s = self.state();
        let l = s
            .all_libraries()
            .into_iter()
            .find(|l| l.id == id)
            .ok_or_else(|| Problem::not_answered("the library went while it was scanned"))?;
        Ok(s.library_view(&l, true))
    }

    /// Opens one file from the disk, in no library of the person's: a double click, a drop or a command
    /// line. The module identifies and describes it as a scan does, and may read what is beside it in
    /// its folder; nothing else is looked at, and nothing is watched. Gives its item, whose id is the
    /// same every time, so where the person stopped is there again. A file of a folder library that was
    /// scanned is the item it has there.
    ///
    /// A file the module doesn't open is 415, and one that isn't there 404.
    pub async fn open_file(&self, path: &Path) -> Result<Item, Problem> {
        let gone = |e: std::io::Error| Problem::new(404, "WM4001", "It isn't there", format!("{}: {e}", path.display()));
        let file = path.canonicalize().map_err(gone)?;
        let meta = std::fs::metadata(&file).map_err(gone)?;
        let refused = || {
            let why = format!("{} isn't a file {} opens", path.display(), self.0.o.manifest.name);
            Problem::new(415, "WM3002", "Not a file this opens", why)
        };
        let (Some(folder), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else { return Err(refused()) };
        if !meta.is_file() {
            return Err(refused());
        }
        {
            let s = self.state();
            let has = |i: &&Item| i.files.first().and_then(|f| s.disk_file(i, &f.path)).is_some_and(|f| f == file);
            // One that was opened on its own is looked at again, as it may have changed.
            let there = s.disk.keys().filter(|l| !s.loose.contains(*l)).flat_map(|l| s.folder_items(l)).collect::<Vec<_>>();
            if let Some(i) = there.iter().find(has) {
                return Ok(i.clone());
            }
        }
        let scan = self.scan_settings();
        let lower = name.to_lowercase();
        let reads = |f: &String| lower.rsplit_once('.').is_some_and(|(_, e)| f.eq_ignore_ascii_case(e));
        // One its readers open that its scan doesn't look for is an item as it is, as the server's own scan
        // makes it one.
        let scanned = scan.extensions.iter().any(|e| lower.ends_with(&e.to_lowercase()));
        let known = scanned || self.0.o.manifest.extends.readers.iter().any(|r| r.formats.iter().any(reads));
        if !known {
            return Err(refused());
        }
        let library = library_id(folder);
        let at = folder.to_owned();
        let all = tokio::task::spawn_blocking(move || beside(&at)).await.map_err(|e| Problem::unreachable(e.to_string()))?;
        let found = all.iter().find(|f| f.path == name).cloned().ok_or_else(refused)?;
        let hashes = if scan.hashes.is_empty() || !scanned { None } else { Some(self.hashes_of(&library, folder, &found).await?) };
        let kinds = if scan.library_kinds.is_empty() { vec![String::new()] } else { scan.library_kinds.clone() };
        // A module may tell its library kinds apart by what is in the file, so each is asked in turn.
        for kind in kinds {
            let l = Library {
                id: library.clone(),
                name: folder.file_name().map_or_else(|| folder.display().to_string(), |n| n.to_string_lossy().into_owned()),
                kind: kind.clone(),
                created_at: Timestamp::now(),
                ..Default::default()
            };
            {
                let mut s = self.state();
                if s.loose.contains(&library) {
                    s.libraries_kind(&library, &kind);
                } else if !s.disk.contains_key(&library) {
                    s.add_folder_library(l, folder.to_owned())?;
                    s.loose.insert(library.clone());
                }
                s.set_scan_folder_files(&library, all.iter().map(|f| (f.path.clone(), ScanBytes::Disk(folder.join(&f.path)))).collect());
            }
            let sent = [ScanFile {
                path: found.path.clone(),
                size: found.size,
                modified: found.modified,
                hashes: hashes.clone(),
                bytes: ScanBytes::Disk(file.clone()),
            }];
            let answers = if scan.identify && scanned {
                self.identify_files(&library, &kind, &sent, &mut |_, _| ()).await?
            } else {
                vec![module::Identified { claim: true, ..Default::default() }]
            };
            let Some(mut item) = self.items_of(&library, &all, &sent, &answers).into_iter().next() else { continue };
            item.added = Some(Timestamp::now());
            let before = self.state().item(&item.id).map(|i| i.files.clone());
            if scan.describe && scanned {
                // The module asks for the item it describes, and may give it a picture.
                self.state().put_loose_item(item.clone());
                self.describe(&mut item).await;
            }
            let mut s = self.state();
            if scan.identify && scanned {
                s.identified.insert(item.id.clone());
            }
            if scan.describe && scanned {
                s.described.insert(item.id.clone());
            }
            if let Some(there) = s.folder_items(&library).into_iter().find(|i| i.id == item.id) {
                item.pictures = there.pictures;
            }
            s.put_loose_item(item.clone());
            drop(s);
            // As after a scan: a module gives a new item its picture when it hears of it.
            if before.as_ref() != Some(&item.files) {
                let which = if before.is_none() { events::LIBRARY_ITEM_ADDED } else { events::LIBRARY_ITEM_CHANGED };
                self.send(which, json!({"item": item.id, "library": library, "kind": item.kind}));
            }
            return Ok(item);
        }
        let mut s = self.state();
        if s.loose.contains(&library) && s.folder_items(&library).is_empty() {
            drop(s.remove_library(&library));
        }
        Err(refused())
    }

    /// The libraries that only hold files [`open_file`](Self::open_file) opened, which an app doesn't
    /// show among the person's own.
    pub fn loose_libraries(&self) -> Vec<String> {
        self.state().loose.iter().cloned().collect()
    }

    /// Watches a library's folder: a change scans it again, once it has been quiet for a while.
    fn watch(&self, library: &str, folder: &Path) -> Result<(), Problem> {
        let (changed, changes) = mpsc::unbounded_channel();
        let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if e.is_ok_and(|e| !e.kind.is_access()) {
                let _ = changed.send(()); // the library may have gone
            }
        })
        .map_err(|e| crate::failed("a watcher of the library's folder", e))?;
        notify::Watcher::watch(&mut w, folder, notify::RecursiveMode::Recursive)
            .map_err(|e| crate::failed(&folder.display().to_string(), e))?;
        let task = tokio::spawn(rescan_on_change(self.weak(), library.into(), changes, self.0.o.rescan_after));
        self.0.folders.lock().expect("never held over a panic").insert(library.into(), Watching { _watcher: w, task });
        Ok(())
    }

    /// Stops watching a folder library.
    pub(crate) fn unwatch(&self, library: &str) {
        let gone = self.0.folders.lock().expect("never held over a panic").remove(library);
        drop(gone);
    }

    /// Scans a folder library now, as a server does: it sends `library.scan.started`, asks the
    /// module's identify hook about each file (in `scanIdentifyBatch` calls with `extends.scan.batch`,
    /// with the hashes `extends.scan.hashes` asks for), describes each item that is new or changed
    /// with its describe hook (`extends.scan.describe`), and ends with `library.scan.finished`, with
    /// `library.scan.progress` on the way. The module's answers make the items: files with one group
    /// are one item, and the files a claim lists belong to it. Gives what changed.
    ///
    /// A library that isn't a folder library is 404, and one that is being scanned is refused.
    pub async fn rescan(&self, library: &str) -> Result<FolderScan, Problem> {
        let (folder, kind) = {
            let s = self.state();
            // One of files opened one at a time stays just those.
            let folder = s.disk.get(library).filter(|_| !s.loose.contains(library)).cloned();
            let folder =
                folder.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no folder library {library:?}")))?;
            let kind = s.all_libraries().into_iter().find(|l| l.id == library).map(|l| l.kind).unwrap_or_default();
            (folder, kind)
        };
        let scan = self.scan_started(library)?;
        let found = self.scan_folder(library, &kind, &folder).await;
        // A scan that was cancelled has been told of already.
        let run = self.state().end_scan(library);
        let (added, changed, removed) = match found {
            Ok(items) => self.state().replace_folder_items(library, items),
            Err(p) => {
                if run.is_ok() {
                    self.send(
                        events::LIBRARY_SCAN_FINISHED,
                        json!({"library": library, "scan": scan, "added": 0, "changed": 0, "removed": 0}),
                    );
                }
                return Err(p);
            }
        };
        for (which, all) in
            [(events::LIBRARY_ITEM_ADDED, &added), (events::LIBRARY_ITEM_CHANGED, &changed), (events::LIBRARY_ITEM_REMOVED, &removed)]
        {
            for i in all {
                self.send(which, json!({"item": i.id, "library": library, "kind": i.kind}));
            }
        }
        if run.is_ok() {
            self.send(
                events::LIBRARY_SCAN_FINISHED,
                json!({"library": library, "scan": scan, "added": added.len(), "changed": changed.len(), "removed": removed.len()}),
            );
        }
        let ids = |all: Vec<Item>| all.into_iter().map(|i| i.id).collect();
        Ok(FolderScan { scan, added: ids(added), changed: ids(changed), removed: ids(removed) })
    }

    /// Walks a library's folder and makes its items, with the module's hooks.
    async fn scan_folder(&self, library: &str, kind: &str, folder: &Path) -> Result<Vec<Item>, Problem> {
        let scan = self.scan_settings();
        let root = folder.to_owned();
        let all = tokio::task::spawn_blocking(move || walk(&root)).await.map_err(|e| Problem::unreachable(e.to_string()))?;
        self.state().set_scan_folder_files(library, all.iter().map(|f| (f.path.clone(), ScanBytes::Disk(folder.join(&f.path)))).collect());
        let endings: Vec<String> = scan.extensions.iter().map(|e| e.to_lowercase()).collect();
        let sent: Vec<&Found> =
            all.iter().filter(|f| endings.is_empty() || endings.iter().any(|e| f.path.to_lowercase().ends_with(e))).collect();

        let mut files = Vec::with_capacity(sent.len());
        for f in &sent {
            let hashes = if scan.hashes.is_empty() { None } else { Some(self.hashes_of(library, folder, f).await?) };
            files.push(ScanFile {
                path: f.path.clone(),
                size: f.size,
                modified: f.modified,
                hashes,
                bytes: ScanBytes::Disk(folder.join(&f.path)),
            });
        }
        let _ = self.scan_total(library, files.len() as i64);
        let answers = if scan.identify {
            let mut progress = |done: usize, found: usize| {
                let _ = self.scan_progress(library, done as i64, found as i64);
            };
            self.identify_files(library, kind, &files, &mut progress).await?
        } else {
            vec![module::Identified { claim: true, ..Default::default() }; files.len()]
        };
        let _ = self.scan_progress(library, files.len() as i64, answers.iter().filter(|a| a.claim).count() as i64);
        let mut items = self.items_of(library, &all, &files, &answers);

        // The items that are new or changed are described; the others are as they were.
        let before: BTreeMap<String, Item> = self.state().folder_items(library).into_iter().map(|i| (i.id.clone(), i)).collect();
        for i in &mut items {
            match before.get(&i.id) {
                Some(old) if old.files == i.files && old.kind == i.kind && old.module_kind == i.module_kind => *i = old.clone(),
                old => {
                    i.added = old.and_then(|o| o.added).or_else(|| Some(Timestamp::now()));
                    if scan.describe {
                        self.describe_new(i, old).await;
                    }
                }
            }
        }
        let mut s = self.state();
        if scan.identify {
            s.identified.extend(items.iter().map(|i| i.id.clone()));
        }
        if scan.describe {
            s.described.extend(items.iter().map(|i| i.id.clone()));
        }
        Ok(items)
    }

    /// Describes an item a scan found. The module asks for the item it describes and may give it a picture,
    /// so it is there while it does; what the library had is put back, for the scan to say what changed.
    async fn describe_new(&self, i: &mut Item, old: Option<&Item>) {
        self.state().put_loose_item(i.clone());
        self.describe(i).await;
        self.state().put_back(i, old);
    }

    /// The hashes of a file the manifest asks for, made again only when the file changed.
    async fn hashes_of(&self, library: &str, folder: &Path, f: &Found) -> Result<module::Hashes, Problem> {
        let key = (library.to_owned(), f.path.clone());
        if let Some((size, modified, h)) = self.state().hashed.get(&key)
            && (*size, *modified) == (f.size, f.modified)
        {
            return Ok(h.clone());
        }
        let (file, wanted) = (folder.join(&f.path), self.scan_settings().hashes);
        let made =
            tokio::task::spawn_blocking(move || hashes::of_file(&file, &wanted)).await.map_err(|e| Problem::unreachable(e.to_string()))?;
        let h = made.map_err(|e| Problem::new(500, "WM3004", "Something went wrong", format!("{}: {e}", f.path)))?;
        self.state().hashed.insert(key, (f.size, f.modified, h.clone()));
        Ok(h)
    }

    /// Asks the module's describe hook about an item, and takes in what it says. A hook that fails
    /// leaves the item as identified, and the record says why.
    async fn describe(&self, i: &mut Item) {
        let scan = self.scan_settings();
        let name = if scan.process.is_empty() { self.0.o.manifest.main().unwrap_or("main").to_owned() } else { scan.process.clone() };
        let asked = module::Describe {
            item: i.id.clone(),
            library: i.library.clone(),
            kind: i.kind.clone(),
            module_kind: i.module_kind.clone(),
            path: place(&i.files),
        };
        let answer = async {
            let l = self.process(&name)?.acquire().await?;
            l.client(&self.asked(None, &name, Duration::from_secs(30)))?.scan_describe(&asked).await
        }
        .await;
        match answer {
            Ok(d) => {
                if let Some(t) = d.title.filter(|t| !t.trim().is_empty()) {
                    i.title = t;
                }
                i.year = crate::host::year(d.year, i.year);
                let module = &self.0.o.manifest.id;
                // A module fills only fields of its own.
                let own = format!("{module}.");
                let whole = |k: String| if k.starts_with(&own) { k } else { format!("{own}{k}") };
                i.fields = d.fields.into_iter().map(|(k, v)| (whole(k), v)).collect();
            }
            Err(p) => {
                self.0.record.add(Kind::Log, &name, json!({"level": "error", "text": format!("scanDescribe of {} failed: {p}", i.id)}))
            }
        }
    }

    /// The items the module's answers make of a folder's files: each claimed file is an item, or
    /// part of the item of its group, with the files its claim lists after it.
    fn items_of(&self, library: &str, all: &[Found], files: &[ScanFile], answers: &[module::Identified]) -> Vec<Item> {
        let scan = self.scan_settings();
        let fallback = match self.0.o.manifest.declares.media_kinds.as_slice() {
            [only] => only.id.clone(),
            _ => scan.library_kinds.first().cloned().unwrap_or_default(),
        };
        let found: BTreeMap<&str, &Found> = all.iter().map(|f| (f.path.as_str(), f)).collect();
        let folder_of = |p: &str| p.rsplit_once('/').map_or(String::new(), |(f, _)| f.to_owned());
        // A file another claim lists is that item's, never one of its own.
        let listed = |f: &ScanFile, a: &module::Identified| -> Vec<String> {
            let folder = folder_of(&f.path);
            a.files.iter().take(64).filter_map(|n| sibling(all, &folder, n)).filter(|p| *p != f.path).collect()
        };
        let taken: BTreeSet<String> = files.iter().zip(answers).filter(|(_, a)| a.claim).flat_map(|(f, a)| listed(f, a)).collect();
        let mut items: Vec<Item> = vec![];
        let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
        let now = Timestamp::now();
        for (f, a) in files.iter().zip(answers) {
            if !a.claim || taken.contains(&f.path) {
                continue;
            }
            let mut paths = vec![f.path.clone()];
            paths.extend(listed(f, a));
            let key = a.group.clone().unwrap_or_else(|| f.path.clone());
            let at = *by_key.entry(key.clone()).or_insert_with(|| {
                let name = f.path.rsplit('/').next().unwrap_or(&f.path);
                let stem = name.rsplit_once('.').map_or(name, |(s, _)| s).to_owned();
                items.push(Item {
                    id: item_id(library, &key),
                    library: library.into(),
                    kind: a.kind.clone().unwrap_or_else(|| fallback.clone()),
                    module: scan.identify.then(|| self.0.o.manifest.id.clone()),
                    module_kind: a.module_kind.clone().filter(|k| crate::held::kind_ok(k)),
                    title: a.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or(stem),
                    updated_at: Some(now),
                    ..Default::default()
                });
                items.len() - 1
            });
            let i = &mut items[at];
            for p in paths {
                if !i.files.iter().any(|x| x.path == p) {
                    let name = p.rsplit('/').next().unwrap_or(&p).to_owned();
                    let (size, modified) = found.get(p.as_str()).map_or((0, None), |f| (f.size, f.modified));
                    let index = i.files.len() as i64;
                    i.files.push(ItemFile {
                        folder: Some(p.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned()),
                        index,
                        name,
                        path: p,
                        size: size as i64,
                        mime: Some("application/octet-stream".into()),
                        modified,
                    });
                }
            }
        }
        items
    }
}

/// Where an item is in its library: its one file, or the folder its files are all in.
fn place(files: &[ItemFile]) -> String {
    let [first, rest @ ..] = files else { return String::new() };
    if rest.is_empty() {
        return first.path.clone();
    }
    let mut folder = first.path.rsplit_once('/').map_or("", |(f, _)| f);
    while !folder.is_empty() && !rest.iter().all(|f| f.path.strip_prefix(folder).is_some_and(|r| r.starts_with('/'))) {
        folder = folder.rsplit_once('/').map_or("", |(f, _)| f);
    }
    folder.to_owned()
}

#[cfg(test)]
#[test]
fn an_item_is_at_its_file_or_the_folder_of_its_files() {
    let at = |paths: &[&str]| place(&paths.iter().map(|p| ItemFile { path: (*p).into(), ..Default::default() }).collect::<Vec<_>>());
    assert_eq!(at(&["a/b.cbz"]), "a/b.cbz");
    assert_eq!(at(&["a/b/1.bin", "a/b/2.bin"]), "a/b");
    assert_eq!(at(&["a/b/1.bin", "a/bc/2.bin"]), "a");
    assert_eq!(at(&["a/1.bin", "2.bin"]), "");
}

/// The file a claim names as belonging to one in `folder`: a name, or a path in that folder,
/// matched as readScanFile matches a sibling (the exact name, then the one that differs only in
/// ASCII case). Nothing for a name in another folder, one that isn't plain, or one that matches two.
fn sibling(all: &[Found], folder: &str, named: &str) -> Option<String> {
    let (at, name) = named.rsplit_once('/').unwrap_or((folder, named));
    if at != folder || name.is_empty() || name == "." || name == ".." || name.contains('\\') {
        return None;
    }
    let here: Vec<&Found> = all.iter().filter(|f| f.path.rsplit_once('/').map_or("", |(f, _)| f) == folder).collect();
    let name_of = |f: &Found| f.path.rsplit('/').next().unwrap_or_default().to_owned();
    if let Some(f) = here.iter().find(|f| name_of(f) == name) {
        return Some(f.path.clone());
    }
    let mut like = here.iter().filter(|f| name_of(f).eq_ignore_ascii_case(name));
    match (like.next(), like.next()) {
        (Some(f), None) => Some(f.path.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_one_part_of_bytes_or_the_whole() {
        let ask = |r: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::RANGE, r.parse().unwrap());
            span(&h, 100).map_err(|a| a.status().as_u16())
        };
        assert_eq!(span(&HeaderMap::new(), 100).unwrap(), None);
        assert_eq!(ask("bytes=0-9"), Ok(Some((0, 9))));
        assert_eq!(ask("bytes=90-"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=-10"), Ok(Some((90, 99))));
        assert_eq!(ask("bytes=50-500"), Ok(Some((50, 99))));
        assert_eq!(ask("items=0-1"), Ok(None));
        for bad in ["bytes=100-", "bytes=5-2", "bytes=a-b", "bytes=-0"] {
            assert_eq!(ask(bad), Err(416), "{bad}");
        }
    }

    #[test]
    fn a_walk_finds_the_files_of_a_folder_and_leaves_out_hidden_ones() {
        let d = tempfile::tempdir().unwrap();
        for (p, b) in [("b.bin", "bb"), ("a/x.bin", "x"), (".hidden", "h"), (".git/config", "c"), ("a/.y", "y")] {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b).unwrap();
        }
        let found: Vec<(String, u64)> = walk(d.path()).into_iter().map(|f| (f.path, f.size)).collect();
        assert_eq!(found, [("a/x.bin".to_owned(), 1), ("b.bin".to_owned(), 2)]);
    }

    #[test]
    fn a_listed_file_is_a_sibling_by_name_then_by_case() {
        let f = |p: &str| Found { path: p.into(), size: 0, modified: None };
        let all = [f("g/disc.cue"), f("g/DISC.BIN"), f("g/two.a"), f("g/TWO.A"), f("other/x.bin"), f("top.bin")];
        assert_eq!(sibling(&all, "g", "disc.bin").as_deref(), Some("g/DISC.BIN"));
        assert_eq!(sibling(&all, "g", "g/disc.bin").as_deref(), Some("g/DISC.BIN"));
        assert_eq!(sibling(&all, "g", "two.a").as_deref(), Some("g/two.a"), "the exact name first");
        assert_eq!(sibling(&all, "g", "Two.A"), None, "two that differ only in case");
        for no in ["x.bin", "other/x.bin", "../top.bin", "..", "", "a\\b"] {
            assert_eq!(sibling(&all, "g", no), None, "{no}");
        }
        assert_eq!(sibling(&all, "", "top.bin").as_deref(), Some("top.bin"));
    }

    #[test]
    fn the_same_folder_is_the_same_library() {
        assert_eq!(library_id(Path::new("/media/games")), library_id(Path::new("/media/games")));
        assert_ne!(library_id(Path::new("/media/games")), library_id(Path::new("/media/games2")));
        assert_eq!(item_id("1", "a.bin"), item_id("1", "a.bin"));
        assert!(item_id("1", "a.bin") != item_id("2", "a.bin") && item_id("1", "a.bin") != item_id("1", "b.bin"));
        for id in [library_id(Path::new("/media/games")), item_id("1", "a.bin"), item_id("1", "")] {
            assert!((1..1_i64 << 53).contains(&id.parse().unwrap()), "{id}: a number that JavaScript holds exactly");
        }
    }

    #[test]
    fn bytes_on_the_disk_are_read_in_parts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"0123456789").unwrap();
        let disk = ScanBytes::Disk(d.path().join("f"));
        let held = ScanBytes::Held(Arc::from(&b"0123456789"[..]));
        for b in [&disk, &held] {
            assert_eq!(b.len(), 10);
            assert_eq!(b.read(2, 3).unwrap(), b"234");
            assert_eq!(b.read(8, 100).unwrap(), b"89");
            assert_eq!(b.read(20, 1).unwrap(), b"");
        }
    }
}
