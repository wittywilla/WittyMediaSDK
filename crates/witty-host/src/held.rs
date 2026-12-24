// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Libraries a module holds: it makes them, fills them and removes them, and nobody else does.

use crate::{failed, host::State};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use witty_api::{
    Problem,
    host::{Item, ItemFile, ItemPictures, Library, LibraryEntry, LibraryItemId, LibraryNew, RatingValue},
};

/// The number the first library or item the module makes gets: above every made-up id.
pub const FIRST_HELD: u64 = 1000;

/// The most items a held library has.
pub const MOST_ITEMS: usize = 20_000;

/// The largest picture, in bytes.
pub const MOST_IMAGE: usize = 2 << 20;

/// A library the module holds, with its items.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Held {
    /// The library.
    pub library: Library,
    /// Its items, each with the path the module knows it by.
    pub items: Vec<HeldItem>,
    /// Whether it has a folder, made with `folder: true`, for putLibraryFile to write into.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
}

/// An item of a held library.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HeldItem {
    /// The module's own address of it.
    pub path: String,
    /// What apps see.
    pub item: Item,
    /// The rating the module gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<RatingValue>,
    /// The pictures it has, by kind, with their id and type.
    #[serde(skip)]
    pub images: BTreeMap<String, (String, &'static str, Vec<u8>)>,
}

/// The pictures an item has, by the names of its `pictures`.
pub const PICTURE_KINDS: [&str; 4] = ["poster", "backdrop", "logo", "thumbnail"];

/// The first picture id: above every item id, so a picture never looks like an item.
pub const FIRST_PICTURE: u64 = 5000;

fn not_held(what: &str, id: &str) -> Problem {
    Problem::new(403, "WM4009", "The module doesn't hold it", format!("the {what} {id:?} isn't in a library this module holds"))
        .fix("A module changes only the libraries it made with createLibrary.")
}

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

/// Whether a word is a kind: a small letter, then at most 31 of a-z, 0-9 and -.
pub(crate) fn kind_ok(k: &str) -> bool {
    let mut c = k.chars();
    k.len() <= 32 && c.next().is_some_and(|c| c.is_ascii_lowercase()) && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether a held item is known by the path of a file written into the library, and not by an
/// entry's own address.
fn is_file(path: &str) -> bool {
    scheme(path).is_none()
}

/// A file written into a library, as its item has it.
fn written_file(path: &str, size: u64) -> ItemFile {
    ItemFile {
        folder: None,
        index: 0,
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        path: path.to_owned(),
        size: i64::try_from(size).unwrap_or(i64::MAX),
        mime: Some("application/octet-stream".into()),
        modified: Some(jiff::Timestamp::now()),
    }
}

/// The scheme of a module's own address, `scheme://rest`.
fn scheme(path: &str) -> Option<&str> {
    let (s, rest) = path.split_once("://")?;
    let mut c = s.chars();
    let fine =
        c.next().is_some_and(|c| c.is_ascii_lowercase()) && c.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c));
    (fine && !rest.is_empty()).then_some(s)
}

/// What type a picture is, from its first bytes.
pub fn image_type(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl State {
    /// Every library: the made-up ones, and the held.
    pub fn all_libraries(&self) -> Vec<Library> {
        self.made_libraries().iter().cloned().chain(self.held.iter().map(|h| h.library.clone())).collect()
    }

    /// Every item: the made-up ones, and those of held libraries.
    pub fn all_items(&self) -> impl Iterator<Item = &Item> {
        self.made_items().iter().chain(self.held.iter().flat_map(|h| h.items.iter().map(|i| &i.item)))
    }

    /// Finds a held library, or says why the module can't change it.
    fn held_at(&self, id: &str) -> Result<usize, Problem> {
        match self.held.iter().position(|h| h.library.id == id) {
            Some(i) => Ok(i),
            None if self.made_libraries().iter().any(|l| l.id == id) => Err(not_held("library", id)),
            None => Err(missing("library", id)),
        }
    }

    /// Whether a library is one the module holds: Ok, 404 for one that isn't there, 403 with WM4009 for one that isn't the module's.
    pub fn check_held(&self, id: &str) -> Result<(), Problem> {
        self.held_at(id).map(drop)
    }

    /// Gives the next number for a library or an item the module makes. Numbers start above
    /// every made-up library and item, so they never meet one.
    pub(crate) fn take_id(&mut self) -> u64 {
        self.next_id = self.next_id.max(FIRST_HELD - 1) + 1;
        self.next_id
    }

    /// Makes a library, which the module then holds.
    pub fn create_library(&mut self, b: &LibraryNew) -> Result<Library, Problem> {
        let name = b.name.trim();
        if name.is_empty() || name.chars().count() > 100 || !kind_ok(&b.kind) {
            return Err(Problem::mismatch(
                "a library has a name of 1 to 100 characters and a kind of lowercase letters, digits and dashes",
            ));
        }
        let library = Library {
            id: self.take_id().to_string(),
            name: name.into(),
            kind: b.kind.clone(),
            created_at: jiff::Timestamp::now(),
            ..Default::default()
        };
        let folder = b.folder == Some(true);
        if folder {
            let root = self.files_root.clone().ok_or_else(|| failed("the libraries' folders", "this host keeps none"))?;
            let at = root.join(&library.id);
            std::fs::create_dir_all(&at).map_err(|e| failed("the library's folder", e))?;
            self.folders.insert(library.id.clone(), at);
        }
        self.held.push(Held { library: library.clone(), items: vec![], folder });
        self.save()?;
        Ok(library)
    }

    /// Renames a held library.
    pub fn rename_library(&mut self, id: &str, name: &str) -> Result<Library, Problem> {
        let at = self.held_at(id)?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Problem::mismatch("a library has a name of 1 to 100 characters"));
        }
        self.held[at].library.name = name.into();
        let l = self.held[at].library.clone();
        self.save()?;
        Ok(l)
    }

    /// Removes a held library with its items.
    pub fn delete_library(&mut self, id: &str) -> Result<(), Problem> {
        let at = self.held_at(id)?;
        let gone = self.held.remove(at);
        gone.items.iter().for_each(|i| self.drop_files(i));
        self.forget_files(id);
        self.save()
    }

    /// Sets the whole set of items of a held library, matched by path.
    pub fn put_items(&mut self, module: &str, id: &str, entries: &[LibraryEntry]) -> Result<Vec<LibraryItemId>, Problem> {
        let at = self.held_at(id)?;
        if entries.len() > MOST_ITEMS {
            return Err(Problem::mismatch(format!("a library has at most {MOST_ITEMS} items")));
        }
        let mut seen = BTreeSet::new();
        for (n, e) in entries.iter().enumerate() {
            let bad = |why: &str| Problem::mismatch(format!("entry {n}: {why}"));
            if e.path.len() > 2048 || scheme(&e.path).is_none_or(|s| ["file", "http", "https", "data", "ftp"].contains(&s)) {
                return Err(bad("path is the module's own address, such as myscheme://something, not a file or web address"));
            }
            if !seen.insert(e.path.as_str()) {
                return Err(bad("path is in the list twice"));
            }
            if !kind_ok(&e.kind) || e.title.trim().is_empty() || e.title.chars().count() > 500 {
                return Err(bad("kind is lowercase letters, digits and dashes, and title is 1 to 500 characters"));
            }
            if e.module_kind.as_ref().is_some_and(|k| !kind_ok(k)) {
                return Err(bad("moduleKind is 1 to 32 lowercase letters, digits and dashes"));
            }
            if e.tags.len() > 64 || e.tags.iter().any(|t| t.chars().count() > 64) {
                return Err(bad("tags are at most 64, of at most 64 characters"));
            }
            if e.rating
                .as_ref()
                .is_some_and(|r| r.system.is_empty() || r.value.is_empty() || r.system.chars().count() > 32 || r.value.chars().count() > 32)
            {
                return Err(bad("rating has a system and a value of 1 to 32 characters each"));
            }
            if let Some(k) = e.fields.keys().find(|k| !k.starts_with(&format!("{module}."))) {
                return Err(bad(&format!("the field {k} isn't named {module}.<name>")));
            }
        }
        let library = self.held[at].library.id.clone();
        // A file an entry names is one this module wrote into this library, for that entry alone.
        let mut named = BTreeSet::new();
        for (n, f) in entries.iter().enumerate().filter_map(|(n, e)| Some((n, e.file.as_ref()?))) {
            if !self.written.contains(&(library.clone(), f.clone())) {
                return Err(Problem::new(
                    404,
                    "WM4059",
                    "The module wrote no such file",
                    format!("entry {n}: there is no file {f:?} in the library {library:?} that this module wrote"),
                )
                .fix("Write the file with putLibraryFile first, and name it by the same path."));
            }
            if !named.insert(f.clone()) {
                return Err(Problem::mismatch(format!("entry {n}: the file {f:?} is another entry's already")));
            }
        }
        // What the written files are: from the items that have them, or the scans that still go on.
        let mut files: BTreeMap<String, ItemFile> =
            self.held[at].items.iter().filter_map(|i| i.item.files.first()).map(|f| (f.path.clone(), f.clone())).collect();
        for (_, path, size) in self.scanning.iter().filter(|(l, p, _)| *l == library && named.contains(p)) {
            files.entry(path.clone()).or_insert_with(|| written_file(path, *size));
        }
        self.scanning.retain(|(l, p, _)| !(*l == library && named.contains(p)));
        let (own, entered): (Vec<HeldItem>, Vec<HeldItem>) = self.held[at].items.drain(..).partition(|i| is_file(&i.path));
        let mut old: BTreeMap<String, HeldItem> = entered.into_iter().map(|i| (i.path.clone(), i)).collect();
        let mut ids = vec![];
        for e in entries {
            let mut held = old.remove(&e.path).unwrap_or_else(|| {
                let item = Item {
                    id: self.take_id().to_string(),
                    library: library.clone(),
                    added: Some(jiff::Timestamp::now()),
                    ..Default::default()
                };
                HeldItem { path: e.path.clone(), item, rating: None, images: BTreeMap::new() }
            });
            held.rating = e.rating.clone();
            held.item.kind = e.kind.clone();
            held.item.module = Some(module.to_owned());
            held.item.module_kind = e.module_kind.clone();
            held.item.files = e.file.as_ref().and_then(|f| files.get(f)).cloned().into_iter().collect();
            held.item.title = e.title.trim().into();
            held.item.tags = e.tags.clone();
            held.item.fields = e.fields.clone();
            ids.push(LibraryItemId { path: e.path.clone(), id: held.item.id.clone() });
            self.held[at].items.push(held);
        }
        old.values().for_each(|i| self.drop_files(i));
        // The items of written files aren't part of the set: they stay, unless an entry took the file in.
        let mut alone: BTreeSet<String> = own.iter().map(|i| i.path.clone()).collect();
        for i in own {
            if named.contains(&i.path) {
                self.drop_files(&i);
            } else {
                self.held[at].items.push(i);
            }
        }
        // A file its entry let go of is an item of its own again.
        alone.extend(named);
        let waiting: BTreeSet<String> = self.scanning.iter().filter(|(l, _, _)| *l == library).map(|(_, p, _)| p.clone()).collect();
        let written = self.written.clone();
        for (_, path) in written.into_iter().filter(|(l, p)| *l == library && !alone.contains(p) && !waiting.contains(p)) {
            let size = files.get(&path).map_or(0, |f| f.size.unsigned_abs());
            self.add_scanned(&library, &path, size)?;
        }
        self.save()?;
        Ok(ids)
    }

    /// Finds an item of a held library.
    fn held_item(&self, id: &str) -> Result<(usize, usize), Problem> {
        for (a, h) in self.held.iter().enumerate() {
            if let Some(b) = h.items.iter().position(|i| i.item.id == id) {
                return Ok((a, b));
            }
        }
        if self.made_items().iter().any(|i| i.id == id) { Err(not_held("item", id)) } else { Err(missing("item", id)) }
    }

    /// Makes the item a scan makes of a file written into a library's folder, and adds it: to the
    /// library, whether the module holds it or an administrator picked it.
    pub(crate) fn add_scanned(&mut self, library: &str, path: &str, size: u64) -> Result<Item, Problem> {
        let kind = self.all_libraries().into_iter().find(|l| l.id == library).ok_or_else(|| missing("library", library))?.kind;
        let name = path.rsplit('/').next().unwrap_or(path);
        let title = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or(name, |(stem, _)| stem);
        let file = written_file(path, size);
        let item = Item {
            id: self.take_id().to_string(),
            library: library.to_owned(),
            kind,
            module: Some(self.module.clone()),
            title: title.to_owned(),
            added: Some(jiff::Timestamp::now()),
            files: vec![file],
            ..Default::default()
        };
        match self.held.iter_mut().find(|h| h.library.id == library) {
            Some(h) => h.items.push(HeldItem { path: path.to_owned(), item: item.clone(), rating: None, images: BTreeMap::new() }),
            None => self.push_item(item.clone()),
        }
        Ok(item)
    }

    /// Takes away the item a file made, when it has one.
    pub(crate) fn remove_scanned(&mut self, library: &str, path: &str) {
        let made_by = |i: &Item| i.library == library && i.files.first().is_some_and(|f| f.path == path);
        if let Some(h) = self.held.iter_mut().find(|h| h.library.id == library) {
            // An entry that had the file stays, without it.
            h.items.iter_mut().filter(|i| !is_file(&i.path) && made_by(&i.item)).for_each(|i| i.item.files.clear());
            let (gone, kept): (Vec<_>, Vec<_>) = h.items.drain(..).partition(|i| made_by(&i.item));
            h.items = kept;
            gone.iter().for_each(|i| self.drop_files(i));
        } else {
            self.remove_made_item(&made_by);
        }
    }

    /// Forgets the files a library's folder was told about, with the library.
    pub(crate) fn forget_files(&mut self, library: &str) {
        self.written.retain(|(l, _)| l != library);
        self.for_person.retain(|(l, _)| l != library);
        self.file_ratings.retain(|(l, _, _)| l != library);
        self.scanning.retain(|(l, _, _)| l != library);
        self.folders.remove(library);
        self.read_only.remove(library);
    }

    /// Removes an item of a held library.
    pub fn delete_item(&mut self, id: &str) -> Result<(), Problem> {
        let (a, b) = self.held_item(id)?;
        let gone = self.held[a].items.remove(b);
        self.drop_files(&gone);
        self.save()
    }

    /// Where a module may put pictures: an item of a library it holds, or one its scan hook
    /// identified. Anything else is 403 with WM4009, and an item that isn't there is 404.
    fn picture_target(&self, id: &str, kind: &str) -> Result<Option<(usize, usize)>, Problem> {
        let target = match self.held_item(id) {
            Ok(at) => Some(at),
            Err(e) if self.identified.contains(id) && self.item(id).is_some() => {
                drop(e);
                None
            }
            Err(e) => return Err(e),
        };
        if self.admin_pictures.contains(&(id.to_owned(), kind.to_owned())) {
            return Err(Problem::new(
                409,
                "WM4025",
                "An administrator's picture stays",
                format!("an administrator set the {kind} of item {id:?} by hand, and that wins over a module's"),
            )
            .fix("Leave it alone, or ask the administrator to remove theirs."));
        }
        Ok(target)
    }

    /// Sets a picture of an item of a held library, or one the scan hook identified. Gives the picture's id.
    pub fn put_picture(&mut self, id: &str, kind: &str, content_type: Option<&str>, data: Vec<u8>) -> Result<String, Problem> {
        let target = self.picture_target(id, kind)?;
        if !PICTURE_KINDS.contains(&kind) {
            return Err(Problem::mismatch("kind is poster, backdrop, logo or thumbnail"));
        }
        if data.len() > MOST_IMAGE {
            return Err(Problem::new(413, "WM3003", "The body is too large", "at most 2 MB"));
        }
        let wrong = |why: String| Problem::new(415, "WM3002", "The request doesn't match the contract", why);
        let found = image_type(&data).ok_or_else(|| wrong("the body isn't a PNG, JPEG or WebP picture (its first bytes say so)".into()))?;
        let said = content_type.map(|t| t.split(';').next().unwrap_or_default().trim().to_lowercase());
        if said.as_deref().is_some_and(|t| t != found) {
            return Err(wrong(format!("Content-Type says {}, but the picture is {found}", said.unwrap_or_default())));
        }
        self.next_picture = self.next_picture.max(FIRST_PICTURE - 1) + 1;
        let pid = self.next_picture.to_string();
        let Some((a, b)) = target else {
            // An identified item isn't kept between runs: its picture stays in memory.
            self.identified_images.insert((id.to_owned(), kind.to_owned()), (pid.clone(), found, data));
            let item = self.item_for_change(id).ok_or_else(|| missing("item", id))?;
            *picture_slot(item.pictures.get_or_insert_with(Default::default), kind) = Some(pid.clone());
            return Ok(pid);
        };
        if let Some(dir) = self.picture_dir() {
            std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(&pid), &data)).map_err(|e| failed("pictures", e))?;
        }
        let old = self.held[a].items[b].images.insert(kind.into(), (pid.clone(), found, data));
        if let Some((old, _, _)) = old {
            self.drop_file(&old);
        }
        let pictures = self.held[a].items[b].item.pictures.get_or_insert_with(Default::default);
        *picture_slot(pictures, kind) = Some(pid.clone());
        self.save()?;
        Ok(pid)
    }

    /// Removes a picture of an item of a held library, or one the scan hook identified.
    pub fn delete_picture(&mut self, id: &str, kind: &str) -> Result<(), Problem> {
        let target = self.picture_target(id, kind)?;
        if !PICTURE_KINDS.contains(&kind) {
            return Err(Problem::mismatch("kind is poster, backdrop, logo or thumbnail"));
        }
        let Some((a, b)) = target else {
            self.identified_images.remove(&(id.to_owned(), kind.to_owned())).ok_or_else(|| missing("picture", kind))?;
            let item = self.item_for_change(id).ok_or_else(|| missing("item", id))?;
            if let Some(p) = item.pictures.as_mut() {
                *picture_slot(p, kind) = None;
            }
            if item.pictures.as_ref().is_some_and(|p| *p == ItemPictures::default()) {
                item.pictures = None;
            }
            return Ok(());
        };
        let it = &mut self.held[a].items[b];
        let (old, _, _) = it.images.remove(kind).ok_or_else(|| missing("picture", kind))?;
        if let Some(p) = it.item.pictures.as_mut() {
            *picture_slot(p, kind) = None;
        }
        if it.item.pictures.as_ref().is_some_and(|p| *p == ItemPictures::default()) {
            it.item.pictures = None;
        }
        self.drop_file(&old);
        self.save()
    }

    /// Where the bytes of the pictures are kept, beside the rest of what the host keeps.
    fn picture_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.file.as_ref()?.parent()?.join("pictures"))
    }

    fn drop_file(&self, pid: &str) {
        if let Some(dir) = self.picture_dir() {
            let _ = std::fs::remove_file(dir.join(pid));
        }
    }

    /// Removes the picture files of an item that is gone.
    fn drop_files(&self, item: &HeldItem) {
        item.images.values().for_each(|(pid, _, _)| self.drop_file(pid));
    }

    /// Reads back the bytes of the pictures the items name, when the host starts. A picture whose
    /// file is gone or isn't a picture is taken off the item.
    pub fn restore_pictures(&mut self) {
        let Some(dir) = self.picture_dir() else { return };
        for it in self.held.iter_mut().flat_map(|h| h.items.iter_mut()) {
            let Some(mut pictures) = it.item.pictures.take() else { continue };
            for kind in PICTURE_KINDS {
                let slot = picture_slot(&mut pictures, kind);
                let Some(pid) = slot.clone() else { continue };
                match std::fs::read(dir.join(&pid)).ok().and_then(|b| Some((image_type(&b)?, b))) {
                    Some((found, bytes)) => {
                        it.images.insert(kind.into(), (pid, found, bytes));
                    }
                    None => *slot = None,
                }
            }
            it.item.pictures = (pictures != ItemPictures::default()).then_some(pictures);
        }
    }

    /// A picture of a held item by its kind (poster, backdrop, logo or thumbnail), with its type.
    pub fn image(&self, id: &str, kind: &str) -> Option<(&'static str, Vec<u8>)> {
        if let Some(found) = self.identified_images.get(&(id.to_owned(), kind.to_owned())) {
            return Some((found.1, found.2.clone()));
        }
        let found = self.held.iter().flat_map(|h| &h.items).find(|i| i.item.id == id)?.images.get(kind)?;
        Some((found.1, found.2.clone()))
    }

    /// A picture of a held item by its id, with its type.
    pub fn picture(&self, id: &str) -> Option<(&'static str, Vec<u8>)> {
        let mut all = self.held.iter().flat_map(|h| &h.items).flat_map(|i| i.images.values()).chain(self.identified_images.values());
        all.find(|(pid, _, _)| pid == id).map(|(_, kind, bytes)| (*kind, bytes.clone()))
    }
}

/// The place in an item's pictures for a kind.
fn picture_slot<'a>(p: &'a mut ItemPictures, kind: &str) -> &'a mut Option<String> {
    match kind {
        "poster" => &mut p.poster,
        "backdrop" => &mut p.backdrop,
        "logo" => &mut p.logo,
        _ => &mut p.thumbnail,
    }
}
