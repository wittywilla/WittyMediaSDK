// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app remembers of its own: the folders the person chose, and how it looks. What the module
//! keeps is WittyHost's.

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// A folder the module scans.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Folder {
    /// What it is called.
    pub name: String,
    /// The kind of library: one the module scans.
    pub kind: String,
    /// Where it is.
    pub path: PathBuf,
}

/// What the app remembers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// The folders.
    pub folders: Vec<Folder>,
    /// The person has been through the first page.
    pub welcomed: bool,
    /// `light`, `dark`, or empty to follow the system.
    pub look: String,
    /// The names of the module's secrets that are set. What they are is kept by the host alone.
    pub secrets: BTreeSet<String>,
}

/// A folder as it is kept and compared: whole, with links followed, and without the `\\?\` Windows puts
/// in front.
pub fn whole(path: &Path) -> std::io::Result<PathBuf> {
    let p = path.canonicalize()?;
    let text = p.to_string_lossy();
    Ok(match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => text.strip_prefix(r"\\?\").map(PathBuf::from).unwrap_or(p.clone()),
    })
}

impl Config {
    /// Reads it. One that can't be read is put aside, as `<name>.bad`, and the app starts afresh and says so.
    pub fn load(file: &Path) -> (Self, Option<String>) {
        let text = match std::fs::read(file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => return (Self::default(), Some(format!("What the app remembers can't be read: {e}"))),
        };
        match serde_json::from_slice(&text) {
            Ok(c) => (c, None),
            Err(_) => {
                let aside = file.with_extension("bad");
                let kept = std::fs::rename(file, &aside).is_ok();
                let where_to = if kept { format!(" The old file is kept as {}.", aside.display()) } else { String::new() };
                (Self::default(), Some(format!("What the app remembered was damaged, so choose your folders again.{where_to}")))
            }
        }
    }

    /// Writes it.
    pub fn save(&self, file: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        crate::paths::write(file, &text).map_err(|e| format!("What you chose can't be kept in {}: {e}", file.display()))
    }

    /// The folder to add, checked: it is there, and it isn't one that is here already, nor inside or
    /// around one, which would show everything twice. The answer says why not in plain words.
    pub fn check(&self, name: &str, kind: &str, path: &str) -> Result<Folder, String> {
        let typed = path.trim();
        if typed.is_empty() {
            return Err("Choose a folder.".into());
        }
        if !Path::new(typed).is_absolute() {
            return Err("Give the whole path of the folder, from the drive or the root.".into());
        }
        let path = whole(Path::new(typed)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "There is no such folder.".to_owned(),
            std::io::ErrorKind::PermissionDenied => "You aren't allowed to read that folder.".to_owned(),
            _ => format!("That folder can't be opened: {e}"),
        })?;
        if !path.is_dir() {
            return Err("That is a file. Choose the folder it is in.".into());
        }
        if let Err(e) = std::fs::read_dir(&path) {
            return Err(format!("That folder can't be read: {e}"));
        }
        for f in self.folders.iter().filter(|f| f.kind == kind) {
            if f.path == path {
                return Err(format!("That folder is here already, as {}.", f.name));
            }
            if path.starts_with(&f.path) {
                return Err(format!("That folder is inside {}, which is here already.", f.name));
            }
            if f.path.starts_with(&path) {
                return Err(format!("{} is inside that folder. Remove it first, or everything in it would show twice.", f.name));
            }
        }
        let usual = || path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let name = Some(name.trim()).filter(|n| !n.is_empty()).map_or_else(usual, str::to_owned);
        Ok(Folder { name, kind: kind.into(), path })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_added_once_and_never_inside_another() {
        let d = tempfile::tempdir().unwrap();
        let inner = d.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(d.path().join("file"), "x").unwrap();
        let mut c = Config::default();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        assert!(c.check("", "photos", "relative").is_err());
        assert!(c.check("", "photos", &text(&d.path().join("none"))).is_err());
        assert!(c.check("", "photos", &text(&d.path().join("file"))).is_err());
        let f = c.check("", "photos", &text(&inner)).unwrap();
        assert_eq!(f.name, "inner");
        c.folders.push(f);
        assert!(c.check("", "photos", &text(&inner)).unwrap_err().contains("already"));
        assert!(c.check("", "photos", &text(d.path())).unwrap_err().contains("twice"));
        assert!(c.check("", "books", &text(&inner)).is_ok(), "another kind may read the same folder");
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_said() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("app.json");
        std::fs::write(&file, "{").unwrap();
        let (c, said) = Config::load(&file);
        assert_eq!(c, Config::default());
        assert!(said.is_some() && file.with_extension("bad").is_file());
        let c = Config { welcomed: true, ..c };
        c.save(&file).unwrap();
        assert_eq!(Config::load(&file), (c, None));
    }
}
