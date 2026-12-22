// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module adds for its app alone: `app.json` in its folder. A server reads none of it. Without
//! the file the app has the module's own name and icon, and nothing else.

use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

/// The file.
pub const FILE: &str = "app.json";

/// What it holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Extras {
    /// The schema an editor may check it with.
    #[serde(rename = "$schema")]
    pub schema: String,
    /// The app's name, when it isn't the module's.
    pub name: String,
    /// The app's identifier, such as `org.example.photos`. Without one, `app.witty.<module>`.
    pub identifier: String,
    /// A square PNG of 256 to 1024 pixels, as a path in the module's folder. Without one, the
    /// manifest's icon when that is a PNG.
    pub icon: String,
    /// The files the app opens.
    pub files: Vec<Files>,
    /// Arguments of its own on the command line.
    pub arguments: Vec<Argument>,
}

/// Files the app opens, which the system offers it for once it is installed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Files {
    /// What such a file is called: Photo.
    pub name: String,
    /// The endings, without the dot.
    pub extensions: Vec<String>,
    /// Their media types.
    pub types: Vec<String>,
}

/// An argument of its own: `--room 4` opens the place `to` says, with `{value}` filled in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Argument {
    /// Its name, without the dashes.
    pub name: String,
    /// What `--help` says of it.
    pub help: String,
    /// The place in the app it opens, such as `/page/wittyplay-room?room={value}`. With `{value}` in it, the
    /// argument takes a value.
    pub to: String,
}

impl Argument {
    /// Whether it takes a value.
    pub fn takes_value(&self) -> bool {
        self.to.contains("{value}")
    }

    /// The place it opens.
    pub fn place(&self, value: &str) -> String {
        self.to.replace("{value}", &witty_api::rt::escape(value))
    }
}

impl Extras {
    /// The app's identifier: its own, or one made of the module's ID.
    pub fn id(&self, module: &str) -> String {
        if self.identifier.is_empty() { format!("app.witty.{module}") } else { self.identifier.clone() }
    }

    /// The icon's file in the module's folder, when there is one: its own, else the manifest's when that
    /// is a PNG.
    pub fn picture(&self, dir: &Path, manifest: &str) -> Option<std::path::PathBuf> {
        let named = if self.icon.is_empty() { manifest } else { &self.icon };
        Some(dir.join(named)).filter(|f| named.ends_with(".png") && f.is_file())
    }
}

/// The names the app's own arguments have.
pub const TAKEN: [&str; 7] = ["module", "data", "browser", "install", "uninstall", "help", "version"];

impl Extras {
    /// Reads the file of a module's folder. No file is nothing extra; one that is wrong says why.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(dir.join(FILE)) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("{FILE}: {e}")),
        };
        let e: Self = serde_json::from_str(&text).map_err(|e| format!("{FILE}: {e}"))?;
        e.check(dir).map_err(|why| format!("{FILE}: {why}"))?;
        Ok(e)
    }

    fn check(&self, dir: &Path) -> Result<(), String> {
        let word = |s: &str, more: &str| {
            !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || more.contains(c))
        };
        if self.name.chars().count() > 60 || self.name.chars().any(char::is_control) {
            return Err("name is at most 60 characters on one line".into());
        }
        let part = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !self.identifier.is_empty()
            && (self.identifier.len() > 100 || !self.identifier.contains('.') || !self.identifier.split('.').all(part))
        {
            return Err(format!("identifier {:?} isn't one such as org.example.photos", self.identifier));
        }
        if !self.icon.is_empty() {
            let inside = !self.icon.starts_with('/')
                && !self.icon.contains(['\\', ':'])
                && self.icon.split('/').all(|p| !matches!(p, "" | "." | ".."));
            if !inside || !self.icon.ends_with(".png") {
                return Err("icon is a PNG in the module's folder".into());
            }
            if !dir.join(&self.icon).is_file() {
                return Err(format!("there is no {}", self.icon));
            }
        }
        for f in &self.files {
            if f.name.is_empty() || f.extensions.is_empty() || !f.extensions.iter().all(|e| word(e, "")) {
                return Err("each of files has a name and extensions, in lower case and without the dot".into());
            }
            let kind = |t: &String| {
                t.split_once('/').is_some_and(|(a, b)| {
                    word(a, "") && !b.is_empty() && b.len() <= 100 && b.chars().all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
                })
            };
            if !f.types.iter().all(kind) {
                return Err(format!("types of {:?} are media types, such as image/png", f.name));
            }
        }
        let mut seen: BTreeSet<&str> = TAKEN.into();
        for a in &self.arguments {
            if !word(&a.name, "-") || a.name.starts_with('-') || a.help.is_empty() {
                return Err("each of arguments has a name in lower case and a help text".into());
            }
            if !seen.insert(&a.name) {
                return Err(format!("--{} is there already", a.name));
            }
            if !a.to.starts_with('/') || a.to.starts_with("//") {
                return Err(format!("to of --{} is a place in the app, such as /page/mymodule-room", a.name));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Extras, String> {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("icon.png"), "x").unwrap();
        std::fs::write(d.path().join(FILE), text).unwrap();
        Extras::read(d.path())
    }

    #[test]
    fn a_module_adds_an_icon_files_and_arguments() {
        let e = read(
            r#"{"name":"Photos","identifier":"org.example.photos","icon":"icon.png",
                "files":[{"name":"Photo","extensions":["jpg","png"],"types":["image/jpeg"]}],
                "arguments":[{"name":"album","help":"Opens an album","to":"/page/photos-album?album={value}"},{"name":"map","help":"Opens the map","to":"/view/map"}]}"#,
        )
        .unwrap();
        assert!(e.arguments[0].takes_value() && !e.arguments[1].takes_value());
        assert_eq!(e.arguments[0].place("a b&c"), "/page/photos-album?album=a%20b%26c");
        assert_eq!(Extras::read(tempfile::tempdir().unwrap().path()), Ok(Extras::default()));
    }

    #[test]
    fn what_is_wrong_is_said() {
        for (bad, why) in [
            (r#"{"icon":"../icon.png"}"#, "PNG"),
            (r#"{"icon":"none.png"}"#, "no none.png"),
            (r#"{"arguments":[{"name":"data","help":"x","to":"/x"}]}"#, "already"),
            (r#"{"arguments":[{"name":"x","help":"x","to":"https://example.org"}]}"#, "place"),
            (r#"{"identifier":"photos"}"#, "org.example"),
            (r#"{"colour":1}"#, "colour"),
        ] {
            assert!(read(bad).unwrap_err().contains(why), "{bad}");
        }
    }
}
