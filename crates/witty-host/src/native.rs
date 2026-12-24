// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The native files a module downloaded, checked against the `native.json` of its signed package.
//! A file is made runnable only when its name, size and SHA-256 match an entry for this
//! computer's os and arch. Nothing in the module's data folder is ever runnable: the file is
//! copied while it is hashed, so what was checked is what is kept, into the native folder, which
//! the real server's sandbox is the only to give execute rights.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};
use witty_api::Problem;

/// One entry of `native.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    pub name: String,
    pub sha256: String,
    pub os: String,
    pub arch: String,
    /// `program` or `library`: only a program is made runnable, which a Unix file mode says.
    #[cfg_attr(not(unix), expect(dead_code, reason = "Windows runs a file by its name, not its mode"))]
    pub kind: String,
    pub size: u64,
}

/// What the module may run, and where.
#[derive(Debug)]
pub struct Native {
    dir: PathBuf,
    data: PathBuf,
    list: Vec<Entry>,
    os: &'static str,
    arch: &'static str,
}

fn refuse(code: &str, title: &str, why: impl Into<String>) -> Problem {
    Problem::new(403, code, title, why)
}

fn outside(why: impl Into<String>) -> Problem {
    Problem::new(400, "WM4032", "Not a file of the data folder", why)
        .fix("Give the file's path inside the data folder, with forward slashes and no ..")
}

impl Native {
    /// For a module's list, its data folder, and the folder the verified files go to.
    pub fn new(dir: PathBuf, data: PathBuf, list: Vec<Entry>) -> Self {
        Self { dir, data, list, os: std::env::consts::OS, arch: std::env::consts::ARCH }
    }

    /// The folder of the verified files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file(&self, rel: &str) -> Result<(PathBuf, String), Problem> {
        let path = Path::new(rel);
        let plain = !rel.is_empty() && !rel.contains(['\\', ':', '\0']) && path.components().all(|c| matches!(c, Component::Normal(_)));
        if !plain {
            return Err(outside(format!("{rel:?} isn't a path inside the data folder")));
        }
        let full = self.data.join(path);
        let real = full.canonicalize().map_err(|_| outside(format!("there is no file {rel:?} in the data folder")))?;
        let root = self.data.canonicalize().map_err(|e| outside(e.to_string()))?;
        let meta = std::fs::symlink_metadata(&full).map_err(|e| outside(e.to_string()))?;
        if !real.starts_with(&root) || meta.file_type().is_symlink() || !meta.is_file() {
            return Err(outside(format!("{rel:?} isn't a plain file of the data folder")));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok((real, name))
    }

    /// Checks a file of the data folder, and makes it runnable: it is moved to the native folder,
    /// and the answer is where. A file that doesn't match is refused, and nothing is deleted.
    pub fn verify(&self, rel: &str) -> Result<String, Problem> {
        let (from, name) = self.file(rel)?;
        let entry = self.list.iter().find(|e| e.name == name && e.os == self.os && e.arch == self.arch).ok_or_else(|| {
            let elsewhere = self.list.iter().any(|e| e.name == name);
            let why = if elsewhere {
                format!("{name} is listed, but not for {} {}", self.os, self.arch)
            } else {
                format!("{name} isn't in native.json")
            };
            refuse("WM4030", "Not in the module's native list", why)
                .fix("Only files that native.json of the signed package lists, for this os and arch, can be made runnable.")
        })?;
        let wrong = |why: String| {
            refuse("WM4031", "The file isn't what native.json says", why).fix("Download the file again from where its publisher put it.")
        };
        let size = std::fs::metadata(&from).map_err(|e| outside(e.to_string()))?.len();
        if size != entry.size {
            return Err(wrong(format!("{name} is {size} bytes, and native.json says {}", entry.size)));
        }
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| Problem::new(500, "WM5010", "WittyHost couldn't start", format!("the native folder: {e}")))?;
        // One pass: what is hashed is what is kept, so the file can't change in between.
        let part = self.dir.join(format!(".{name}.{}", &witty_hostkit::secret()[..8]));
        let copied = (|| -> std::io::Result<String> {
            let (mut src, mut out) = (std::fs::File::open(&from)?, std::fs::File::create(&part)?);
            let (mut hash, mut buf, mut total) = (Sha256::new(), vec![0u8; 1 << 16], 0u64);
            loop {
                let n = src.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > entry.size {
                    break; // it grew after its size was read
                }
                hash.update(&buf[..n]);
                out.write_all(&buf[..n])?;
            }
            out.flush()?;
            Ok(if total == entry.size { hash.finalize().iter().map(|b| format!("{b:02x}")).collect() } else { String::new() })
        })();
        let sum = match copied {
            Ok(s) => s,
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(outside(e.to_string()));
            }
        };
        if sum != entry.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(wrong(format!("the SHA-256 of {name} isn't the one in native.json")));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if entry.kind == "program" { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&part, std::fs::Permissions::from_mode(mode));
        }
        let to = self.dir.join(&name);
        let _ = std::fs::remove_file(&to); // Windows can't rename over a file
        std::fs::rename(&part, &to)
            .map_err(|e| Problem::new(500, "WM5010", "WittyHost couldn't start", format!("the native folder: {e}")))?;
        let _ = std::fs::remove_file(&from);
        Ok(to.to_string_lossy().into_owned())
    }

    /// Where a file that was verified is, and the SHA-256 it has to have.
    pub fn verified(&self, name: &str) -> Option<(PathBuf, [u8; 32])> {
        let e = self.list.iter().find(|e| e.name == name && e.os == self.os && e.arch == self.arch)?;
        let mut sha = [0; 32];
        for (i, b) in sha.iter_mut().enumerate() {
            *b = u8::from_str_radix(e.sha256.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some((self.dir.join(name), sha)).filter(|(p, _)| p.is_file())
    }

    /// Removes a file from the native folder. One that isn't there is already removed.
    pub fn remove(&self, name: &str) -> Result<(), Problem> {
        let ok = !name.is_empty()
            && name.len() <= 128
            && !name.starts_with('.')
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if !ok {
            return Err(Problem::mismatch(format!("{name:?} isn't a name in the native folder")));
        }
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(Problem::new(500, "WM5010", "WittyHost couldn't start", e.to_string()))
            }
            _ => Ok(()),
        }
    }
}
