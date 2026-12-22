// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module writes into a library's folder: `putLibraryFile` and `deleteLibraryFile`
//! (capability `library.files.write`).
//!
//! The host writes the body to disk as it reads it, a piece at a time, so a file as large as the
//! manifest allows never sits in memory. It never replaces a file, never follows a link, and only
//! takes away what the module wrote. "Scanning" the file makes an item of it, as a scan of the
//! library would, and answers with it.

use crate::{WittyHost, failed, host::State};
use axum::{
    body::Body,
    http::{HeaderMap, header::CONTENT_LENGTH},
};
use http_body_util::BodyExt;
use serde_json::json;
use std::{
    io::Write,
    path::{Path, PathBuf},
};
use witty_api::{
    Problem,
    host::{Item, LibraryFileWritten, PutLibraryFileParams, RatingValue, events},
    module::Person,
};
use witty_hostkit::token::Claims;

/// The most names a file's path has.
pub const MOST_NAMES: usize = 8;

/// The most bytes one name of a path has.
pub const MOST_NAME_BYTES: usize = 255;

fn bad_path(path: &str, why: &str) -> Problem {
    Problem::new(400, "WM4010", "A path leaves its folder", format!("{path:?} {why}"))
        .fix("Use a relative path of 1 to 8 plain names with / between them: none is . or .., and none has a backslash, a colon or a NUL.")
}

fn exists(path: &str, what: &str) -> Problem {
    Problem::new(409, "WM4043", "The file is there already", format!("{path:?} {what}"))
        .fix("A file is never replaced: write it under another name.")
}

/// The names of a file's path, or why it can't be one: it is relative, 1 to 8 names of 1 to 255
/// bytes each, none `.` or `..`, and none with a backslash, a colon or a NUL.
pub fn names(path: &str) -> Result<Vec<&str>, Problem> {
    let all: Vec<&str> = path.split('/').collect();
    if all.len() > MOST_NAMES {
        return Err(bad_path(path, "has more than 8 names"));
    }
    for n in &all {
        let why = match *n {
            "" => "has an empty name: it starts or ends with /, or has // in it",
            "." | ".." => "has a . or .. in it",
            n if n.len() > MOST_NAME_BYTES => "has a name of more than 255 bytes",
            n if n.contains(['\\', '\0', ':']) => "has a backslash, a colon or a NUL in it",
            _ => continue,
        };
        return Err(bad_path(path, why));
    }
    Ok(all)
}

/// Where a file goes in a library's folder, when nothing is in its way: no name of the path is a
/// link, and nothing is there already.
fn place(folder: &Path, path: &str, names: &[&str]) -> Result<PathBuf, Problem> {
    let mut at = folder.to_path_buf();
    for (i, n) in names.iter().enumerate() {
        at.push(n);
        let last = i + 1 == names.len();
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return Err(bad_path(path, "has a link in its way, and a link is never followed")),
            Ok(_) if last => return Err(exists(path, "is there already")),
            Ok(m) if !m.is_dir() => return Err(exists(path, &format!("has a file where a folder would go ({n})"))),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(failed("a library's folder", e)),
        }
    }
    Ok(at)
}

fn no_length() -> Problem {
    Problem::new(411, "WM4047", "A file with no length", "putLibraryFile needs Content-Length: the host says no before it takes a byte")
        .fix("Send the file's size in Content-Length, not as chunks.")
}

fn too_long(length: u64, most: u64) -> Problem {
    Problem::new(413, "WM4046", "The file is over the module's limit", format!("{length} bytes, and the most is {most}"))
        .fix("Raise libraryFiles.maxBytes in witty.json (at most 64 GiB), or write a smaller file.")
}

fn no_room() -> Problem {
    Problem::new(507, "WM4045", "No room for the file", "the disk the library is on has no room for it")
        .fix("Free some space, or write to another library.")
}

fn not_yours(id: &str) -> Problem {
    Problem::new(403, "WM4048", "The module may not write there", format!("the library {id:?} isn't one this module holds or was given"))
        .fix("Write to a library made with createLibrary (folder: true), or one an administrator picked in a setting of format library.")
}

fn refuses(id: &str, why: &str) -> Problem {
    Problem::new(409, "WM4044", "The library takes no files", format!("the library {id:?} {why}"))
        .fix("Make the library with folder: true, or ask the administrator for one that isn't read-only.")
}

fn io(e: &std::io::Error) -> Problem {
    if e.kind() == std::io::ErrorKind::StorageFull {
        no_room()
    } else {
        Problem::new(500, "WM3004", "Something went wrong", format!("the file can't be written: {e}"))
    }
}

impl State {
    /// The libraries an administrator picked for the module to write in: the values of its settings
    /// with format library and x-witty-access write.
    fn picked(&self) -> Vec<String> {
        let props = self.schema.as_ref().and_then(|s| s["properties"].as_object());
        let write = |p: &serde_json::Value| p["format"] == "library" && p["x-witty-access"] == "write";
        let keys = props.into_iter().flatten().filter(|(_, p)| write(p)).map(|(k, _)| k);
        keys.filter_map(|k| self.settings.get(k)?.as_str().map(str::to_owned)).collect()
    }

    /// Whether a person may add files to a library: an administrator, and who a test says
    /// ([`WittyHost::let_add`]). It is asked of the person as the host knows them now, and nobody it
    /// doesn't know, or who is signed out, may.
    pub(crate) fn may_add(&self, person: &Person, library: &str) -> bool {
        let Some(p) = self.people.iter().find(|p| p.id == person.id) else { return false };
        !self.signed_out.contains(&p.id) && (p.admin || self.adders.contains(&(p.id.clone(), library.to_owned())))
    }

    /// The folder of a library the module may write to, or, in a call for a person, one they may add
    /// to; or why it may not.
    fn writable(&self, c: &Claims, id: &str) -> Result<PathBuf, Problem> {
        if !self.all_libraries().iter().any(|l| l.id == id) {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no library {id:?}")));
        }
        let held = self.held.iter().any(|h| h.library.id == id);
        // A call for a person does what that person may, and no more: the module's own libraries too.
        let may = match &c.person {
            Some(p) => self.may_add(p, id),
            None => held || self.picked().iter().any(|p| p == id),
        };
        if !may {
            return Err(not_yours(id));
        }
        if self.read_only.contains(id) {
            return Err(refuses(id, "is read-only"));
        }
        self.folders.get(id).cloned().ok_or_else(|| refuses(id, "has no folder"))
    }

    /// Finishes the scans that were slow: makes their items. Gives them.
    pub(crate) fn finish_scans(&mut self) -> Vec<Item> {
        let waiting = std::mem::take(&mut self.scanning);
        waiting.into_iter().filter_map(|(library, path, size)| self.add_scanned(&library, &path, size).ok()).collect()
    }
}

/// Writes a new file into a library's folder, and scans it.
pub async fn put(
    h: &WittyHost,
    c: &Claims,
    headers: &HeaderMap,
    id: &str,
    path: &str,
    q: PutLibraryFileParams,
    mut body: Body,
) -> Result<(u16, LibraryFileWritten), Problem> {
    let length = headers
        .get(CONTENT_LENGTH)
        .ok_or_else(no_length)?
        .to_str()
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .ok_or_else(|| Problem::mismatch("Content-Length isn't a number of bytes"))?;
    let most = h.manifest().library_file_most();
    if length > most {
        return Err(too_long(length, most));
    }
    let rating = match (q.rating_system, q.rating) {
        (None, None) => None,
        (Some(system), Some(value)) if [&system, &value].iter().all(|t| (1..=32).contains(&t.chars().count())) => {
            Some(RatingValue { system, value })
        }
        _ => return Err(Problem::mismatch("rating and ratingSystem go together, each 1 to 32 characters")),
    };
    let names = names(path)?;
    let (target, room) = {
        let s = h.state();
        let folder = s.writable(c, id)?;
        let target = place(&folder, path, &names)?;
        if s.room.is_some_and(|room| length > room) {
            return Err(no_room());
        }
        (target, s.room)
    };
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| io(&e))?;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => exists(path, "is there already"),
        _ => io(&e),
    })?;
    // The body is written as it comes. Whatever goes wrong takes the part that was written away.
    let mut seen = 0u64;
    let written = async {
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|e| Problem::mismatch(format!("the body couldn't be read: {e}")))?;
            let Ok(chunk) = frame.into_data() else { continue };
            seen += chunk.len() as u64;
            if seen > length {
                return Err(Problem::mismatch("the body is longer than Content-Length says"));
            }
            file.write_all(&chunk).map_err(|e| io(&e))?;
        }
        if seen != length {
            return Err(Problem::mismatch("the body is shorter than Content-Length says"));
        }
        Ok(())
    }
    .await;
    drop(file);
    if let Err(e) = written {
        drop(std::fs::remove_file(&target));
        return Err(e);
    }
    let rel = names.join("/");
    let (answer, item) = {
        let mut s = h.state();
        s.written.insert((id.to_owned(), rel.clone()));
        // Before the item is there, so nobody sees it without its rating.
        s.file_ratings.retain(|(l, p, _)| !(l == id && *p == rel));
        if c.person.is_some() {
            s.for_person.insert((id.to_owned(), rel.clone()));
        }
        s.file_ratings.extend(rating.map(|r| (id.to_owned(), rel.clone(), r)));
        if room.is_some() {
            s.room = s.room.map(|r| r.saturating_sub(length));
        }
        let slow = s.slow_scan;
        let scanned = if slow {
            s.scanning.push((id.to_owned(), rel, length));
            None
        } else {
            Some(s.add_scanned(id, &rel, length)?)
        };
        s.save()?;
        match scanned {
            Some(item) => ((201, LibraryFileWritten { item: Some(item.clone()), pending: None }), Some(item)),
            None => ((202, LibraryFileWritten { item: None, pending: Some(true) }), None),
        }
    };
    if let Some(i) = item {
        h.send(events::LIBRARY_ITEM_ADDED, json!({"item": i.id, "library": i.library, "kind": i.kind}));
    }
    Ok(answer)
}

/// Takes away a file the module wrote, and its item. Anything else is 404.
pub fn delete(h: &WittyHost, c: &Claims, id: &str, path: &str) -> Result<(), Problem> {
    let gone =
        || Problem::new(404, "WM4001", "It isn't there", format!("there is no file {path:?} in the library {id:?} that this module wrote"));
    let names = names(path)?;
    let rel = names.join("/");
    let mut s = h.state();
    if !s.written.contains(&(id.to_owned(), rel.clone())) {
        return Err(gone());
    }
    // One it wrote for a person into a library that isn't its own goes only in a call for someone who may
    // add there, and so does any file in a call for a person.
    let own = s.held.iter().any(|h| h.library.id == id) || s.picked().iter().any(|p| p == id);
    let theirs = s.for_person.contains(&(id.to_owned(), rel.clone())) && !own;
    if c.person.as_ref().map_or(theirs, |p| !s.may_add(p, id)) {
        return Err(not_yours(id));
    }
    s.for_person.remove(&(id.to_owned(), rel.clone()));
    s.file_ratings.retain(|(l, p, _)| !(l == id && *p == rel));
    if let Some(folder) = s.folders.get(id) {
        let at = names.iter().fold(folder.clone(), |p, n| p.join(n));
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() || !m.is_file() => return Err(gone()),
            Ok(_) => std::fs::remove_file(&at).map_err(|e| io(&e))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(&e)),
        }
    }
    s.written.remove(&(id.to_owned(), rel.clone()));
    s.scanning.retain(|(l, p, _)| !(l == id && *p == rel));
    s.remove_scanned(id, &rel);
    s.save()
}
