// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A theme's package: a ZIP holding its `theme.json` and the pictures and fonts its scene and
//! type name. It is what an administrator installs for everyone, what a profile installs for
//! itself, and what a theme is downloaded as. A package has no stylesheet: every platform draws a
//! theme from its tokens, so it looks the same everywhere.

use super::{ThemeData, ThemeError, ThemeFile, built_in, is_built_in, valid_id};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};

/// The largest package, in bytes.
pub const MAX_ZIP_BYTES: usize = 25 << 20;
/// The largest file in a package, unpacked, in bytes.
pub const MAX_FILE_BYTES: u64 = 10 << 20;
/// The most files in a package.
pub const MAX_FILES: usize = 200;
/// The most a package's files come to, unpacked, in bytes.
pub const MAX_UNPACKED_BYTES: u64 = 64 << 20;
/// The most entries a package's directory may list, folders included.
const MAX_ENTRIES: usize = 1000;

/// The theme's own file in a package.
const THEME_JSON: &str = "theme.json";

/// The kinds of file a package may hold and how each is served.
const CONTENT_TYPES: [(&str, &str); 14] = [
    ("json", "application/json"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("gif", "image/gif"),
    ("avif", "image/avif"),
    ("svg", "image/svg+xml"),
    ("woff2", "font/woff2"),
    ("woff", "font/woff"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("txt", "text/plain; charset=utf-8"),
    ("md", "text/plain; charset=utf-8"),
];

/// How a file of a package is served, by its name; nothing for a kind a package can't hold.
pub fn content_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    CONTENT_TYPES.iter().find(|(e, _)| *e == ext).map(|(_, t)| *t)
}

/// A file's name in a package as a request names it, made safe: no way out of the package, no
/// empty parts. Nothing when it can't be one.
pub fn theme_file_path(name: &str) -> Option<String> {
    let mut parts = Vec::new();
    for p in name.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let out = parts.join("/");
    (!out.is_empty() && safe_name(&out)).then_some(out)
}

/// Whether a name in a package is one a theme may use: relative, clean, printable.
fn safe_name(name: &str) -> bool {
    name.len() <= 255
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && !name.chars().any(char::is_control)
}

/// A theme and its files.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemePackage {
    /// The theme.
    pub theme: ThemeFile,
    /// Its other files by name.
    files: BTreeMap<String, Vec<u8>>,
}

fn bad(s: impl Into<String>) -> ThemeError {
    ThemeError::one(s)
}

impl ThemePackage {
    /// A package of a theme and its files, checked. Its ID must be set.
    pub fn new(theme: ThemeFile, files: BTreeMap<String, Vec<u8>>) -> Result<Self, ThemeError> {
        if files.len() + 1 > MAX_FILES {
            return Err(bad(format!("a theme has at most {MAX_FILES} files")));
        }
        let mut total = 0u64;
        for (name, body) in &files {
            check_file(name, body)?;
            total += body.len() as u64;
        }
        if total > MAX_UNPACKED_BYTES {
            return Err(bad(format!("a theme's files come to at most {} MB", MAX_UNPACKED_BYTES >> 20)));
        }
        if !valid_id(&theme.id) {
            return Err(bad(r#"choose a theme id (theme.json "id") of letters, digits, dots, dashes or underscores"#));
        }
        theme.check(&files.keys().cloned().collect())?;
        Ok(Self { theme, files })
    }

    /// Reads and checks an uploaded package. Its ID is theme.json's `id`, or else the uploaded
    /// file's name; a built-in theme's ID is refused.
    pub fn read(zip: &[u8], file_name: &str) -> Result<Self, ThemeError> {
        if zip.len() > MAX_ZIP_BYTES {
            return Err(bad(format!("a theme package is at most {} MB", MAX_ZIP_BYTES >> 20)));
        }
        let not_zip = || bad("not a ZIP file: themes are packed as .zip");
        let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|_| not_zip())?;
        if archive.len() > MAX_ENTRIES {
            return Err(bad(format!("a theme has at most {MAX_FILES} files")));
        }
        let mut files = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut theme_json = None;
        let mut total = 0u64;
        for i in 0..archive.len() {
            let mut f = archive.by_index(i).map_err(|_| not_zip())?;
            let name = f.name().map_err(|_| bad("a file in the ZIP has a name that can't be read"))?.into_owned();
            if f.is_dir() {
                continue;
            }
            if f.is_symlink() || !safe_name(&name) {
                return Err(bad(format!("unsafe file name in ZIP: {name:?}")));
            }
            if !seen.insert(name.to_lowercase()) {
                return Err(bad(format!("{name:?} is in the ZIP twice")));
            }
            if seen.len() > MAX_FILES {
                return Err(bad(format!("a theme has at most {MAX_FILES} files")));
            }
            if f.size() > MAX_FILE_BYTES {
                return Err(bad(format!("{name} is larger than {} MB", MAX_FILE_BYTES >> 20)));
            }
            let mut body = Vec::new();
            (&mut f).take(MAX_FILE_BYTES + 1).read_to_end(&mut body).map_err(|_| bad(format!("{name} can't be read")))?;
            if body.len() as u64 > MAX_FILE_BYTES {
                return Err(bad(format!("{name} is larger than {} MB", MAX_FILE_BYTES >> 20)));
            }
            total += body.len() as u64;
            if total > MAX_UNPACKED_BYTES {
                return Err(bad(format!("a theme's files come to at most {} MB", MAX_UNPACKED_BYTES >> 20)));
            }
            if name == THEME_JSON {
                theme_json = Some(body);
            } else {
                files.insert(name, body);
            }
        }
        let raw = theme_json.ok_or_else(|| bad("theme.json is missing from the top level of the ZIP"))?;
        let mut theme: ThemeFile = serde_json::from_slice(&raw).map_err(|e| bad(format!("theme.json: {e}")))?;
        if theme.id.is_empty() {
            let base = file_name.rsplit(['/', '\\']).next().unwrap_or("");
            let stem = base.rsplit_once('.').map_or(base, |(s, _)| s).to_lowercase();
            let mut id = String::new();
            for c in stem.chars() {
                if c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c) {
                    id.push(c);
                } else if !id.ends_with('-') {
                    id.push('-');
                }
            }
            theme.id = id;
        }
        theme.id = theme.id.to_lowercase();
        if is_built_in(&theme.id) {
            return Err(bad(format!("{:?} is a built-in theme; give your theme a different id", theme.id)));
        }
        Self::new(theme, files)
    }

    /// The package as a ZIP.
    pub fn write(&self) -> Result<Vec<u8>, ThemeError> {
        let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default();
        let json = serde_json::to_vec_pretty(&self.theme).map_err(|e| bad(e.to_string()))?;
        for (name, body) in std::iter::once((THEME_JSON, json.as_slice())).chain(self.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())))
        {
            w.start_file(name, opts).map_err(|e| bad(e.to_string()))?;
            w.write_all(body).map_err(|e| bad(e.to_string()))?;
        }
        Ok(w.finish().map_err(|e| bad(e.to_string()))?.into_inner())
    }

    /// One of its files by the name a request gives, and how it is served; theme.json too.
    pub fn file(&self, name: &str) -> Option<(Vec<u8>, &'static str)> {
        let name = theme_file_path(name)?;
        let kind = content_type(&name)?;
        if name == THEME_JSON {
            return serde_json::to_vec_pretty(&self.theme).ok().map(|b| (b, kind));
        }
        self.files.get(&name).map(|b| (b.clone(), kind))
    }

    /// The names of its files, theme.json first.
    pub fn file_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(THEME_JSON).chain(self.files.keys().map(String::as_str))
    }

    /// The theme worked out.
    pub fn data(&self) -> ThemeData {
        ThemeData::of(self.theme.clone(), false)
    }
}

/// A built-in theme as a package, to download as a starting point.
pub fn built_in_package(id: &str) -> Option<Vec<u8>> {
    let t = built_in(id)?;
    ThemePackage { theme: t.file.clone(), files: BTreeMap::new() }.write().ok()
}

/// Whether a file may be in a package.
fn check_file(name: &str, body: &[u8]) -> Result<(), ThemeError> {
    if !safe_name(name) {
        return Err(bad(format!("unsafe file name in ZIP: {name:?}")));
    }
    if body.len() as u64 > MAX_FILE_BYTES {
        return Err(bad(format!("{name} is larger than {} MB", MAX_FILE_BYTES >> 20)));
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".css") {
        return Err(bad(format!(
            "{name}: a theme has no stylesheet. Set its colours in theme.json's seeds and overrides, its typefaces in type and fonts, and its background in scene"
        )));
    }
    match content_type(name) {
        None => Err(bad(format!("file type not allowed in a theme: {name} (allowed: theme.json, images, fonts, txt, md)"))),
        Some("application/json") => Err(bad(format!("{name}: the one JSON file of a theme is theme.json at the top"))),
        Some(_) if lower.ends_with(".svg") && unsafe_svg(body) => Err(bad(format!(
            "{name} names an address on another site or holds a script. A theme uses its own files so that nobody's device contacts anyone else"
        ))),
        Some(_) => Ok(()),
    }
}

/// Whether a picture drawn from text reaches outside its package or runs anything.
fn unsafe_svg(body: &[u8]) -> bool {
    let t = String::from_utf8_lossy(body).to_lowercase();
    let t = strip_data(&t).replace("http://www.w3.org/", "");
    ["http:", "https:", "//", "/\\", "\\/", "\\\\", "<script", "javascript:", "<foreignobject", "&#", "@import"]
        .iter()
        .any(|m| t.contains(m))
        || t.split(|c: char| c.is_whitespace() || c == '<').any(|w| w.starts_with("on") && w.contains('='))
}

/// Text without its inline base64 data, which is the package's own.
fn strip_data(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut rest = t;
    while let Some(i) = rest.find(";base64,") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 8..];
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c))).unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}
