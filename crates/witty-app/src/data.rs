// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app keeps for the person, in the one format an app and a server can swap: how far they got
//! in each file, where they stopped in a book, and the bookmarks, notes and saves their module keeps.
//! `docs/APP.md` in the SDK describes the format.
//!
//! A file is known by what is in it, not by where it is, so what is kept follows it to another folder,
//! another computer and another app.

use crate::core::{App, Core, ME, locked};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};
use witty_api::{Problem, Timestamp, host as api};
use witty_host::{Recorded, Stopped};

/// What the format calls itself.
pub const FORMAT: &str = "witty-kept";
/// The format's version.
pub const VERSION: u32 = 1;
/// How much of a file's start and of its end is in its print.
const PART: u64 = 64 * 1024;

/// The module's operations that give and take what it keeps itself.
const EXPORT: &str = "exportKept";
const IMPORT: &str = "importKept";

/// Which file something is about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIs {
    /// Its name, without its folder. Only for people to read, and to look for it faster.
    pub name: String,
    /// How long it is, in bytes.
    pub size: u64,
    /// SHA-256, in lower-case hex, of its size as eight bytes (the lowest first), its first 64 KiB and
    /// its last 64 KiB. Of a file shorter than 128 KiB: of its size and all of it.
    pub print: String,
}

/// How far someone got.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reached {
    /// Where, in seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
    /// They finished it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    /// When it was kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
}

/// What is kept about one file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptItem {
    /// Which file.
    pub file: FileIs,
    /// How far they got.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Reached>,
    /// Where they stopped reading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Stopped>,
    /// What the module keeps of it, as it said: `bookmarks`, `notes` and `saves`, each a list.
    #[serde(flatten)]
    pub module: Map<String, Value>,
}

/// Whose it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Of {
    /// The module's ID.
    pub id: String,
    /// The version that wrote it.
    #[serde(default)]
    pub version: String,
}

/// Everything the person has in an app: what [`App::export`] gives and [`App::import`] takes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// [`FORMAT`].
    pub format: String,
    /// [`VERSION`].
    pub version: u32,
    /// The module.
    pub module: Of,
    /// When it was written.
    #[serde(default)]
    pub made: Option<Timestamp>,
    /// By file.
    #[serde(default)]
    pub items: Vec<KeptItem>,
}

/// What came of taking something in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Taken {
    /// How many files it was put with.
    pub items: usize,
    /// How many files aren't here yet. What is kept of them waits, and is there as each is opened or
    /// scanned.
    pub waiting: usize,
}

/// Says which file one is.
pub fn file_is(path: &Path) -> std::io::Result<FileIs> {
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut h = Sha256::new();
    h.update(size.to_le_bytes());
    let mut part = Vec::new();
    let first = if size <= 2 * PART { size } else { PART };
    f.by_ref().take(first).read_to_end(&mut part)?;
    h.update(&part);
    if size > 2 * PART {
        part.clear();
        f.seek(SeekFrom::Start(size - PART))?;
        f.take(PART).read_to_end(&mut part)?;
        h.update(&part);
    }
    let print = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok(FileIs { name: path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()), size, print })
}

/// Which file each item is, and what waits for its file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Files {
    /// By item. The files that were opened from anywhere, and those something is kept of.
    items: BTreeMap<String, FileIs>,
    /// What was taken in of files that aren't here yet.
    waiting: Vec<KeptItem>,
}

impl Files {
    /// Reads them. A file that isn't there yet, or can't be read, is none.
    pub fn load(file: &Path) -> Self {
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

/// Whether what comes in is newer than what is here. What says no time is only taken where there is none.
fn newer(theirs: Option<Timestamp>, ours: Option<Option<Timestamp>>) -> bool {
    match ours {
        None => true,
        Some(ours) => theirs.is_some_and(|t| ours.is_none_or(|o| t > o)),
    }
}

fn unkept(e: impl std::fmt::Display) -> Problem {
    Problem::new(500, "WM3004", "It couldn't be kept", e.to_string())
}

impl Core {
    fn save_files(&self, f: &Files) -> Result<(), Problem> {
        crate::paths::write(&self.setup.data.join("files.json"), &serde_json::to_vec(f).map_err(unkept)?).map_err(unkept)
    }

    /// Notes which file an item is, and gives it. None when its file can't be read now, and wasn't before.
    pub async fn known(&self, item: &str) -> Option<FileIs> {
        let path = self.host.disk_files(item).into_iter().next();
        let read = match path {
            Some(p) => tokio::task::spawn_blocking(move || file_is(&p)).await.ok()?.ok(),
            None => None,
        };
        let mut f = locked(&self.files);
        let Some(is) = read else { return f.items.get(item).cloned() };
        if f.items.get(item) != Some(&is) {
            let old = f.items.insert(item.to_owned(), is.clone());
            // Not written, it is only read again the next time.
            if self.save_files(&f).is_err() && old.is_none() {
                f.items.remove(item);
            }
        }
        Some(is)
    }

    pub(crate) fn operation(&self, id: &str) -> Option<crate::act::Request> {
        let op = self.host.routes()?.named(id)?;
        Some(crate::act::Request { method: op.method.clone(), path: op.path.clone(), body: Value::Null })
    }

    async fn export(&self) -> Result<Kept, Problem> {
        let mut all: BTreeMap<String, KeptItem> = BTreeMap::new();
        for (item, r) in self.host.history(ME) {
            all.entry(item).or_default().progress = Some(Reached { position: r.position, done: r.done, at: r.at });
        }
        for (item, at) in self.readers.places(ME) {
            all.entry(item).or_default().place = Some(at);
        }
        if let Some(r) = self.operation(EXPORT) {
            let said = crate::act::answer(self, r, &Map::new()).await?;
            for (item, own) in said.get("items").and_then(Value::as_object).into_iter().flatten() {
                all.entry(item.clone()).or_default().module = own.as_object().cloned().unwrap_or_default();
            }
        }
        let mut items = Vec::new();
        for (item, mut k) in all {
            // What is about no file of this computer, such as a channel, stays with the app.
            if let Some(is) = self.known(&item).await {
                k.file = is;
                items.push(k);
            }
        }
        // What still waits for its file goes along too.
        items.extend(locked(&self.files).waiting.iter().cloned());
        let m = &self.setup.manifest;
        Ok(Kept {
            format: FORMAT.into(),
            version: VERSION,
            module: Of { id: m.id.clone(), version: m.version.clone() },
            made: Some(Timestamp::now()),
            items,
        })
    }

    async fn import(&self, k: Kept) -> Result<Taken, Problem> {
        if k.format != FORMAT || k.version != VERSION {
            return Err(Problem::mismatch(format!("this isn't a file of version {VERSION} of what an app keeps")));
        }
        if k.module.id != self.setup.manifest.id {
            return Err(Problem::mismatch(format!("this is what {} keeps, and this app runs {}", k.module.id, self.setup.manifest.id)));
        }
        {
            let mut f = locked(&self.files);
            let mut next = f.clone();
            for i in k.items {
                next.waiting.retain(|w| w.file.print != i.file.print);
                next.waiting.push(i);
            }
            // It is all written before any of it is used, so nothing is lost when the app is stopped now.
            self.save_files(&next)?;
            *f = next;
        }
        self.settle().await
    }

    /// Every item of the person's folders that may be one of these files, going by the name and length.
    async fn like(&self, wanted: &[FileIs]) -> Vec<String> {
        let loose = self.host.loose_libraries();
        let mut q = api::ListItemsParams { limit: Some(100), ..Default::default() };
        let mut out = Vec::new();
        // One that can't be listed now is found the next time.
        while let Ok(page) = self.client().list_items(&q).await {
            let fits = |i: &&api::Item| {
                let first = i.files.first();
                !loose.contains(&i.library)
                    && first.is_some_and(|f| wanted.iter().any(|w| i64::try_from(w.size) == Ok(f.size) && w.name == f.name))
            };
            out.extend(page.items.iter().filter(fits).map(|i| i.id.clone()));
            match page.next {
                Some(next) => q.cursor = Some(next),
                None => break,
            }
        }
        out
    }

    /// Puts what waits with the files that are here by now.
    pub async fn settle(&self) -> Result<Taken, Problem> {
        let waiting = locked(&self.files).waiting.clone();
        if waiting.is_empty() {
            return Ok(Taken::default());
        }
        let wanted: Vec<FileIs> = waiting.iter().map(|w| w.file.clone()).collect();
        for id in self.like(&wanted).await {
            self.known(&id).await;
        }
        let here = locked(&self.files).items.clone();
        let (history, places) = (self.host.history(ME), self.readers.places(ME));
        let (mut done, mut own) = (Vec::new(), Map::new());
        for w in &waiting {
            // The same file may be here twice, in two folders: both get it.
            for item in here.iter().filter(|(_, f)| f.print == w.file.print).map(|(i, _)| i) {
                if let Some(p) = w.progress.as_ref().filter(|p| newer(p.at, history.get(item).map(|h| h.at))) {
                    self.host.put_history(ME, item, Recorded { position: p.position, done: p.done, at: p.at })?;
                }
                if let Some(p) = w.place.filter(|p| newer(p.at, places.get(item).map(|h| h.at))) {
                    self.readers.put_place(ME, item, p)?;
                }
                if !w.module.is_empty() {
                    own.insert(item.clone(), w.module.clone().into());
                }
                done.push(w.file.print.clone());
            }
        }
        if let (false, Some(mut r)) = (own.is_empty(), self.operation(IMPORT)) {
            r.body = json!({ "items": own });
            crate::act::answer(self, r, &Map::new()).await?;
        }
        done.dedup();
        let mut f = locked(&self.files);
        let mut next = f.clone();
        // One that came in meanwhile stays, for the next time.
        next.waiting.retain(|w| !(done.contains(&w.file.print) && waiting.contains(w)));
        if !done.is_empty() {
            self.save_files(&next)?;
        }
        let taken = Taken { items: done.len(), waiting: next.waiting.len() };
        *f = next;
        Ok(taken)
    }

    /// The same, after a scan and while the app goes on. What goes wrong is tried again the next time.
    pub fn settle_later(self: &Arc<Self>) {
        if locked(&self.files).waiting.is_empty() {
            return;
        }
        let core = self.clone();
        tokio::spawn(async move {
            if core.settle().await.is_ok_and(|t| t.items > 0) {
                core.say(crate::Event::Changed);
            }
        });
    }
}

impl App {
    /// Everything the person has in the app, by file: how far they got, where they stopped, and the
    /// bookmarks, notes and saves the module gives (its operation `exportKept`). Write it as JSON.
    pub async fn export(&self) -> Result<Kept, Problem> {
        self.0.export().await
    }

    /// Takes in what another app or a server exported. Of progress and places the newer stays; bookmarks,
    /// notes and saves go to the module (`importKept`), which joins them with its own. What is of files
    /// that aren't here yet waits for them.
    pub async fn import(&self, k: Kept) -> Result<Taken, Problem> {
        let taken = self.0.import(k).await?;
        self.0.say(crate::Event::Changed);
        Ok(taken)
    }

    /// Whether the module gives and takes the bookmarks, notes and saves it keeps. Without it only
    /// progress and places are in [`export`](Self::export), and an app should say so.
    pub fn exports_notes(&self) -> bool {
        self.0.operation(EXPORT).is_some() && self.0.operation(IMPORT).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_what_is_in_it() {
        let d = tempfile::tempdir().unwrap();
        let put = |name: &str, bytes: &[u8]| {
            let f = d.path().join(name);
            std::fs::write(&f, bytes).unwrap();
            file_is(&f).unwrap()
        };
        let long = vec![7_u8; 300_000];
        let (a, b) = (put("a.bin", &long), put("b.bin", &long));
        assert_eq!((&a.print, a.size), (&b.print, 300_000), "its name is no part of it");
        let mut end = long.clone();
        *end.last_mut().unwrap() = 8;
        assert_ne!(put("c.bin", &end).print, a.print);
        assert_ne!(put("d.bin", &long[1..]).print, a.print, "nor may it be shorter");
        assert_ne!(put("e.bin", b"").print, put("f.bin", b"\0").print);
    }

    #[test]
    fn what_is_newer_stays() {
        let at = |s: i64| Some(Timestamp::from_second(s).unwrap());
        assert!(newer(None, None) && newer(at(1), None), "nothing is here yet");
        assert!(newer(at(2), Some(at(1))) && newer(at(1), Some(None)));
        assert!(!newer(at(1), Some(at(2))) && !newer(at(1), Some(at(1))) && !newer(None, Some(at(1))) && !newer(None, Some(None)));
    }

    #[test]
    fn it_is_written_as_the_docs_say() {
        let text = json!({
            "format": "witty-kept", "version": 1, "module": {"id": "sample", "version": "1.0.0"}, "made": "2026-01-02T03:04:05Z",
            "items": [{
                "file": {"name": "a.txt", "size": 3, "print": "00"},
                "progress": {"position": 12.5, "done": false, "at": "2026-01-02T03:04:05Z"},
                "place": {"position": 4.0, "total": 10.0, "at": "2026-01-02T03:04:05Z"},
                "notes": [{"text": "Here"}],
            }],
        });
        let k: Kept = serde_json::from_value(text.clone()).unwrap();
        assert_eq!(k.items[0].module["notes"][0]["text"], "Here");
        assert_eq!(serde_json::to_value(&k).unwrap(), text);
    }
}
