// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the app finds its module, and where it keeps its own things.

use std::path::{Path, PathBuf};

/// Names the folder the app keeps its things in, in place of the system's usual one.
pub const DATA: &str = "WITTY_APP_DATA";

/// The folder an app called `name` keeps its things in: `%APPDATA%\<name>` on Windows,
/// `~/Library/Application Support/<name>` on macOS and `$XDG_DATA_HOME/<id>` (or
/// `~/.local/share/<id>`) elsewhere. `None` when the system doesn't say where a person's files are.
pub fn data(id: &str, name: &str) -> Option<PathBuf> {
    let set = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
    if let Some(own) = set(DATA) {
        return Some(own);
    }
    if cfg!(windows) {
        set("APPDATA").map(|d| d.join(file_name(name)))
    } else if cfg!(target_os = "macos") {
        set("HOME").map(|h| h.join("Library/Application Support").join(file_name(name)))
    } else {
        set("XDG_DATA_HOME").or_else(|| set("HOME").map(|h| h.join(".local/share"))).map(|d| d.join(file_name(id)))
    }
}

/// A name as a file or folder may have it on every system.
pub fn file_name(name: &str) -> String {
    let kept: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let kept = kept.trim_matches(['.', ' ']);
    if kept.is_empty() { "witty-app".to_owned() } else { kept.to_owned() }
}

/// The module's folder in a packed app: `module` beside the program, beside its folder (the program with
/// the window on Linux), or in `Resources` of a macOS app.
pub fn packed_module(program: &Path) -> Option<PathBuf> {
    let beside = program.parent()?;
    [beside.join("module"), beside.join("../module"), beside.join("../Resources/module")]
        .into_iter()
        .find(|d| d.join(witty_manifest::FILE).is_file())
}

/// The folder of programs a packed app brings for its module (`tool:ffmpeg`), if it brings any.
pub fn packed_tools(module: &Path) -> Option<PathBuf> {
    Some(module.with_file_name("tools")).filter(|d| d.is_dir())
}

/// Writes a file whole: beside the old one first, so a crash leaves one or the other.
pub fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = file.with_extension("new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_folder_name_on_every_system() {
        assert_eq!(file_name("Witty: Play?"), "Witty- Play-");
        assert_eq!(file_name("../up"), "-up");
        assert_eq!(file_name(" . "), "witty-app");
    }
}
