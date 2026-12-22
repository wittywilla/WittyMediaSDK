// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module writes beside an item (`files.writeBeside`), and where an item is on disk
//! (`media.read.direct`). The test host keeps each item's folder under its own run folder, so what
//! a module wrote is there to be seen.

use crate::host::State;
use std::path::PathBuf;
use witty_api::Problem;

/// The most one file beside an item may hold: 8 MiB.
pub const BESIDE_MOST: usize = 8 << 20;

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

fn not_plain(name: &str) -> Problem {
    Problem::new(
        400,
        "WM4034",
        "Not a plain file name",
        format!("{name:?} is empty, `.` or `..`, longer than 255 bytes, or has a /, \\, : or control character in it"),
    )
    .fix("Give a file name, not a path.")
}

fn not_listed(name: &str) -> Problem {
    Problem::new(
        403,
        "WM2010",
        "Not a name the module may write",
        format!("{name:?} matches none of the patterns in the beside list of files.writeBeside"),
    )
    .fix("List the name in the permission's beside in witty.json, or write another name.")
}

fn not_yours(name: &str, why: &str) -> Problem {
    Problem::new(409, "WM4035", "Not a file the module wrote", format!("{name:?} {why}, so the module may not change it"))
        .fix("A module overwrites and deletes only the files it wrote itself. Pick another name.")
}

impl State {
    /// The folder of an item in the test library, made when it isn't there: the absolute path a
    /// helper opens, and the folder files are written beside.
    pub fn item_folder(&self, id: &str) -> Result<PathBuf, Problem> {
        self.item(id).ok_or_else(|| missing("item", id))?;
        let root = self.library_dir.as_ref().ok_or_else(|| missing("library folder", id))?;
        // `.` and `..` are never an item's own folder name.
        let dir = root.join(format!("item-{}", witty_api::rt::escape(id)));
        std::fs::create_dir_all(&dir).map_err(|e| crate::failed("the item's folder", e))?;
        Ok(dir)
    }

    /// Writes a file beside an item, for a module whose `beside` list is `list`: it may make the
    /// file, or replace one it wrote itself, and nothing else.
    pub fn write_beside(&mut self, list: &[String], id: &str, name: &str, data: &[u8]) -> Result<(), Problem> {
        if !witty_manifest::plain_name(name) {
            return Err(not_plain(name));
        }
        if !witty_manifest::beside_name(list, name) {
            return Err(not_listed(name));
        }
        if data.len() > BESIDE_MOST {
            return Err(Problem::new(413, "WM3003", "The body is too large", "at most 8 MB"));
        }
        let path = self.item_folder(id)?.join(name);
        let mine = self.wrote.contains(&(id.to_owned(), name.to_owned()));
        match std::fs::symlink_metadata(&path) {
            Ok(m) if !(mine && m.is_file()) => {
                return Err(not_yours(
                    name,
                    if mine { "is no longer a plain file" } else { "is already there, and the module didn't write it" },
                ));
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(crate::failed(name, e)),
            _ => {}
        }
        std::fs::write(&path, data).map_err(|e| crate::failed(name, e))?;
        self.wrote.insert((id.to_owned(), name.to_owned()));
        self.save()
    }

    /// Reads a file the module wrote beside an item, and no other.
    pub fn read_beside(&self, id: &str, name: &str) -> Result<Vec<u8>, Problem> {
        if !witty_manifest::plain_name(name) {
            return Err(not_plain(name));
        }
        self.item(id).ok_or_else(|| missing("item", id))?;
        if !self.wrote.contains(&(id.to_owned(), name.to_owned())) {
            return Err(missing("file", name));
        }
        let path = self.item_folder(id)?.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => std::fs::read(&path).map_err(|e| crate::failed(name, e)),
            _ => Err(missing("file", name)),
        }
    }

    /// Deletes a file the module wrote beside an item, and no other.
    pub fn delete_beside(&mut self, list: &[String], id: &str, name: &str) -> Result<(), Problem> {
        if !witty_manifest::plain_name(name) {
            return Err(not_plain(name));
        }
        if !witty_manifest::beside_name(list, name) {
            return Err(not_listed(name));
        }
        let path = self.item_folder(id)?.join(name);
        let key = (id.to_owned(), name.to_owned());
        let mine = self.wrote.contains(&key);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A file that was taken away since is no longer recorded.
                if self.wrote.remove(&key) {
                    self.save()?;
                }
                Err(missing("file", name))
            }
            Err(e) => Err(crate::failed(name, e)),
            Ok(m) if mine && m.is_file() => {
                std::fs::remove_file(&path).map_err(|e| crate::failed(name, e))?;
                self.wrote.remove(&key);
                self.save()
            }
            Ok(_) => Err(not_yours(name, if mine { "is no longer a plain file" } else { "is there, and the module didn't write it" })),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_names_are_what_the_rule_says() {
        let long = "a".repeat(255);
        let too_long = "a".repeat(256);
        for (name, want) in [
            ("a.nfo", true),
            (long.as_str(), true),
            (too_long.as_str(), false),
            ("", false),
            (".", false),
            ("..", false),
            ("...", true),
            ("a/b", false),
            ("a\\b", false),
            ("a:b", false),
            ("a\0b", false),
            ("a\nb", false),
            ("é", true),
        ] {
            assert_eq!(witty_manifest::plain_name(name), want, "{name:?}");
        }
        // 128 two-byte letters are 256 bytes.
        assert!(!witty_manifest::plain_name(&"é".repeat(128)));
        assert!(witty_manifest::plain_name(&"é".repeat(127)));
    }
}
