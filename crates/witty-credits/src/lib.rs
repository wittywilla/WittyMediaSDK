// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Credits for everything a program includes that others made: the Rust crates it links, found
//! with `cargo metadata`, and native parts added by hand, each with its licence, its full licence
//! text and where its source is.
//!
//! `witty pack` writes them into every module package, and an app can do the same from a build
//! script or an xtask:
//!
//! ```no_run
//! use witty_credits::{Collect, Credits, Native, Policy};
//!
//! let mut c = Credits::collect(&Collect { manifest_path: "Cargo.toml".into(), ..Collect::default() })?;
//! c.add(Native {
//!     name: "libexample".into(),
//!     version: "1.2.3".into(),
//!     license: "LGPL-2.1-or-later".into(),
//!     source: "https://example.org/libexample-1.2.3.tar.xz".into(),
//!     text: std::fs::read_to_string("licenses/libexample.txt")?,
//!     offer: None,
//! });
//! let report = c.check(&Policy { forbid: &["GPL-*", "AGPL-*"] });
//! assert!(report.problems.is_empty(), "{:?}", report.problems);
//! c.write("target/credits".as_ref())?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Its only dependencies are serde and serde_json, so anything may link it.

#[cfg(feature = "app")]
pub mod app;
mod expr;
mod texts;

pub use expr::{Expr, matches};
pub use texts::spdx_text;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The format of `credits.json`.
pub const FORMAT: u32 = 1;
/// The machine-readable file [`Credits::write`] makes.
pub const JSON_FILE: &str = "credits.json";
/// The file people read, which [`Credits::write`] makes.
pub const MARKDOWN_FILE: &str = "CREDITS.md";

/// What a part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A native library or program, added with [`Credits::add`].
    Native,
    /// A Rust crate the program links.
    Crate,
}

/// One part, as `credits.json` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence, an SPDX expression.
    pub license: String,
    /// Where its source is: an https address, best one for this very version. Empty when unknown.
    pub source: String,
    /// What it is.
    pub kind: Kind,
    /// The full text of its licence.
    pub text: String,
    /// A written offer of its source, for a copyleft part that is distributed without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<String>,
}

/// A part that isn't a crate, such as a native library: what [`Credits::add`] takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Native {
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its licence, an SPDX expression.
    pub license: String,
    /// Where the source of this version is (https).
    pub source: String,
    /// The full text of its licence.
    pub text: String,
    /// A written offer of its source.
    pub offer: Option<String>,
}

/// What [`Credits::collect`] asks `cargo metadata` for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Collect {
    /// The `Cargo.toml` of the program's package.
    pub manifest_path: PathBuf,
    /// The Rust target it is built for, such as `x86_64-unknown-linux-gnu`. `None` takes the
    /// dependencies of every target.
    pub target: Option<String>,
    /// The features it is built with.
    pub features: Vec<String>,
    /// `--all-features`.
    pub all_features: bool,
    /// `--no-default-features`.
    pub no_default_features: bool,
    /// `--offline --locked`: only what is already downloaded, and the lock file as it is, which
    /// is then never written.
    pub offline: bool,
}

/// Which licences may not be used: SPDX ids or patterns, such as `GPL-*`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Policy<'a> {
    /// The ids, or patterns with `*` and `?`, that are refused. Case doesn't count.
    pub forbid: &'a [&'a str],
}

/// Why a part can't be distributed as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Why {
    /// Its licence can't be read as an SPDX expression.
    Unreadable,
    /// Every way its licence could be met uses a licence the policy forbids.
    Forbidden,
    /// It has no licence text: it ships none, and none of the SPDX texts this crate has fits.
    NoText,
    /// It is under a GPL licence, and has neither an https source nor a written offer.
    NoSource,
}

/// Something wrong with one part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// What is wrong.
    pub why: Why,
    /// What the part is.
    pub kind: Kind,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// What is wrong, in a sentence.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.name, self.version, self.message)
    }
}

/// A part whose licence lets one choose (`A OR B`), and what it is used under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// What the part is.
    pub kind: Kind,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Its whole licence.
    pub license: String,
    /// The part of it the policy allows, and which is used.
    pub used: String,
}

/// What [`Credits::check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// What must be fixed.
    pub problems: Vec<Problem>,
    /// The parts with a choice of licence, and the one the policy leaves.
    pub chosen: Vec<Chosen>,
}

/// Why credits couldn't be collected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// The credits of one program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credits {
    /// Every part, in no order until [`write`](Self::write) or [`sort`](Self::sort).
    pub entries: Vec<Entry>,
}

/// `credits.json`, as [`Credits::write`] makes it and a server reads it with
/// [`parse`](Self::parse).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditsFile {
    /// Its format: [`FORMAT`].
    pub credits: u32,
    /// Every part.
    pub entries: Vec<Entry>,
}

/// The most entries a `credits.json` may have.
pub const MOST_ENTRIES: usize = 10_000;
/// The largest a `credits.json` may be, in bytes.
pub const MOST_BYTES: usize = 64 << 20;

impl CreditsFile {
    /// Reads a `credits.json`. Refuses one larger than [`MOST_BYTES`], one of another format than
    /// [`FORMAT`], an entry with a field missing or a `kind` other than `native` or `crate`, and
    /// more than [`MOST_ENTRIES`] entries.
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MOST_BYTES {
            return Err(Error(format!("{JSON_FILE} is {} bytes, and at most {MOST_BYTES} are read", bytes.len())));
        }
        let head: serde_json::Map<String, Value> = serde_json::from_slice(bytes).map_err(|e| Error(format!("{JSON_FILE}: {e}")))?;
        match head.get("credits").and_then(Value::as_u64) {
            Some(n) if n == u64::from(FORMAT) => {}
            Some(n) => return Err(Error(format!("{JSON_FILE} is of format {n}, and only {FORMAT} is known"))),
            None => return Err(Error(format!("{JSON_FILE} doesn't say its format in credits"))),
        }
        if head.get("entries").and_then(Value::as_array).is_some_and(|a| a.len() > MOST_ENTRIES) {
            return Err(Error(format!("{JSON_FILE} has more than {MOST_ENTRIES} entries")));
        }
        serde_json::from_value(Value::Object(head)).map_err(|e| Error(format!("{JSON_FILE}: {e}")))
    }
}

/// The licence ids whose texts say that the source must come with what is distributed.
const COPYLEFT: [&str; 3] = ["GPL-*", "LGPL-*", "AGPL-*"];

impl Credits {
    /// Runs `cargo metadata` for a package, and credits every crate its normal dependencies link
    /// for the target and features: dev-dependencies, build-dependencies and procedural macros
    /// aren't linked, and neither are the crates of the package's own workspace credited. Uses
    /// the `cargo` in `CARGO` when it is set, as in a build script.
    pub fn collect(c: &Collect) -> Result<Self, Error> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut cmd = Command::new(cargo);
        cmd.args(["metadata", "--format-version", "1", "--manifest-path"]).arg(&c.manifest_path);
        if let Some(t) = &c.target {
            cmd.args(["--filter-platform", t]);
        }
        if c.all_features {
            cmd.arg("--all-features");
        }
        if c.no_default_features {
            cmd.arg("--no-default-features");
        }
        if !c.features.is_empty() {
            cmd.args(["--features", &c.features.join(",")]);
        }
        if c.offline {
            cmd.args(["--offline", "--locked"]);
        }
        let out = cmd.stdin(Stdio::null()).stderr(Stdio::piped()).output().map_err(|e| Error(format!("cargo metadata: {e}")))?;
        if !out.status.success() {
            return Err(Error(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        Self::from_metadata(&String::from_utf8_lossy(&out.stdout), &c.manifest_path)
    }

    /// Credits the crates of `cargo metadata --format-version 1` output, for the package whose
    /// `Cargo.toml` is `manifest_path` (or the resolve's root). See [`collect`](Self::collect).
    pub fn from_metadata(json: &str, manifest_path: &Path) -> Result<Self, Error> {
        let v: Value = serde_json::from_str(json).map_err(|e| Error(format!("cargo metadata's output: {e}")))?;
        let packages: HashMap<&str, &Value> =
            v["packages"].as_array().into_iter().flatten().filter_map(|p| Some((p["id"].as_str()?, p))).collect();
        let members: HashSet<&str> = v["workspace_members"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let nodes: HashMap<&str, &Value> =
            v["resolve"]["nodes"].as_array().into_iter().flatten().filter_map(|n| Some((n["id"].as_str()?, n))).collect();
        let want = manifest_path.canonicalize().unwrap_or_else(|_| manifest_path.into());
        let same =
            |p: &Value| p["manifest_path"].as_str().is_some_and(|m| Path::new(m).canonicalize().unwrap_or_else(|_| m.into()) == want);
        let root = packages
            .values()
            .copied()
            .find(|p| same(p))
            .and_then(|p| p["id"].as_str())
            .or_else(|| v["resolve"]["root"].as_str())
            .ok_or_else(|| Error(format!("{} isn't a package of that workspace", manifest_path.display())))?;
        if !nodes.contains_key(root) {
            return Err(Error("cargo metadata has no resolved dependencies (was it run with --no-deps?)".into()));
        }

        let (mut seen, mut next) = (HashSet::from([root]), vec![root]);
        while let Some(id) = next.pop() {
            for d in nodes.get(id).map(|n| &n["deps"]).and_then(Value::as_array).into_iter().flatten() {
                // Before cargo had dep_kinds every dependency counted; now only a normal one does.
                let normal = d["dep_kinds"].as_array().is_none_or(|k| k.iter().any(|k| k["kind"].is_null()));
                let Some(pkg) = d["pkg"].as_str() else { continue };
                if !normal || packages.get(pkg).copied().is_some_and(proc_macro) {
                    continue;
                }
                if seen.insert(pkg) {
                    next.push(pkg);
                }
            }
        }
        let mut entries: Vec<Entry> = seen
            .into_iter()
            .filter(|id| *id != root && !members.contains(id))
            .filter_map(|id| packages.get(id).copied())
            .map(crate_entry)
            .collect();
        entries.sort_by(order);
        Ok(Self { entries })
    }

    /// Adds a part that isn't a crate.
    pub fn add(&mut self, n: Native) {
        self.entries.push(Entry {
            name: n.name,
            version: n.version,
            license: n.license,
            source: n.source,
            kind: Kind::Native,
            text: n.text,
            offer: n.offer.filter(|o| !o.trim().is_empty()),
        });
    }

    /// Puts the entries in the order they are written: native parts first, then crates, each by
    /// name and version.
    pub fn sort(&mut self) {
        self.entries.sort_by(order);
    }

    /// Checks every part against a policy. A licence with a choice (`A OR B`) is fine when one
    /// branch is allowed, and [`Report::chosen`] says which; `A AND B` needs both. It also finds
    /// a part with no licence text, and a GPL, LGPL or AGPL part with neither an https source
    /// nor a written offer.
    pub fn check(&self, policy: &Policy<'_>) -> Report {
        let mut r = Report::default();
        for e in &self.entries {
            let mut found: Vec<(Why, String)> = Vec::new();
            let mut bad = |why, message: String| found.push((why, message));
            if e.text.trim().is_empty() {
                bad(Why::NoText, "has no licence text: it ships none, and there is no standard text for its licence".into());
            }
            let expr = match Expr::parse(&e.license) {
                Ok(x) => x,
                Err(why) => {
                    bad(Why::Unreadable, format!("its licence {:?} isn't an SPDX expression: {why}", e.license));
                    r.problems.extend(found.into_iter().map(|(why, message)| problem(e, why, message)));
                    continue;
                }
            };
            let allowed = |id: &str| !policy.forbid.iter().any(|p| matches(p, id));
            let used = match expr.choose(&allowed) {
                Some(used) => used,
                None => {
                    let forbidden: Vec<&str> = expr.ids().into_iter().filter(|i| !allowed(i)).collect();
                    bad(Why::Forbidden, format!("{} is forbidden, and its licence {} has no other way", forbidden.join(", "), e.license));
                    expr.clone()
                }
            };
            if used != expr {
                r.chosen.push(Chosen {
                    kind: e.kind,
                    name: e.name.clone(),
                    version: e.version.clone(),
                    license: e.license.clone(),
                    used: used.to_string(),
                });
            }
            let copyleft = used.ids().into_iter().any(|i| COPYLEFT.iter().any(|p| matches(p, i)));
            if copyleft && !e.source.starts_with("https://") && e.offer.is_none() {
                bad(Why::NoSource, format!("is under {used}, and has neither an https source nor a written offer of its source"));
            }
            r.problems.extend(found.into_iter().map(|(why, message)| problem(e, why, message)));
        }
        r
    }

    /// `credits.json`: `{"credits": 1, "entries": [...]}`, sorted as [`sort`](Self::sort) does.
    pub fn json(&self) -> String {
        let mut entries = self.entries.clone();
        entries.sort_by(order);
        let mut s = serde_json::to_string_pretty(&CreditsFile { credits: FORMAT, entries }).expect("plain data");
        s.push('\n');
        s
    }

    /// Reads a `credits.json` back: see [`CreditsFile::parse`].
    pub fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        CreditsFile::parse(bytes).map(|f| Self { entries: f.entries })
    }

    /// `CREDITS.md`, for people.
    pub fn markdown(&self) -> String {
        let mut entries: Vec<&Entry> = self.entries.iter().collect();
        entries.sort_by(|a, b| order(a, b));
        let mut out = String::from(
            "# Credits\n\nThis includes the work of others, listed here with their licences, the full text of each licence, and where the source of each is.\n",
        );
        for (kind, title) in [(Kind::Native, "Native parts"), (Kind::Crate, "Rust crates")] {
            let some: Vec<&&Entry> = entries.iter().filter(|e| e.kind == kind).collect();
            if some.is_empty() {
                continue;
            }
            out += &format!("\n## {title}\n");
            for e in some {
                out += &format!("\n### {} {}\n\n- Licence: `{}`\n", e.name, e.version, e.license);
                if e.source.is_empty() {
                    out += "- Source: not known\n";
                } else {
                    out += &format!("- Source: <{}>\n", e.source);
                }
                let copyleft = Expr::parse(&e.license).is_ok_and(|x| x.ids().iter().any(|i| COPYLEFT.iter().any(|p| matches(p, i))));
                match &e.offer {
                    Some(offer) => out += &format!("- Written offer of the source:\n\n{}\n", fenced(offer)),
                    None if copyleft && !e.source.is_empty() => {
                        out += &format!("- The complete source of this version is at <{}>.\n", e.source);
                    }
                    None => {}
                }
                out += &format!("\n<details><summary>Licence text</summary>\n\n{}\n\n</details>\n", fenced(&e.text));
            }
        }
        out
    }

    /// Writes `credits.json` and `CREDITS.md` into a folder, which is made when it isn't there.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(JSON_FILE), self.json())?;
        std::fs::write(dir.join(MARKDOWN_FILE), self.markdown())
    }
}

fn problem(e: &Entry, why: Why, message: String) -> Problem {
    Problem { why, kind: e.kind, name: e.name.clone(), version: e.version.clone(), message }
}

fn order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    (a.kind, a.name.to_lowercase(), &a.version).cmp(&(b.kind, b.name.to_lowercase(), &b.version))
}

/// Text in a fence that nothing in it can close.
fn fenced(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{}\n{fence}", text.trim_end())
}

fn proc_macro(p: &Value) -> bool {
    let kinds = p["targets"].as_array().into_iter().flatten().flat_map(|t| t["kind"].as_array().into_iter().flatten());
    kinds.filter_map(Value::as_str).any(|k| k == "proc-macro")
}

/// Where a crate's source is: crates.io's page of this version, its git repository at the
/// revision, or its repository.
fn source(p: &Value) -> String {
    let (name, version) = (p["name"].as_str().unwrap_or_default(), p["version"].as_str().unwrap_or_default());
    let from = p["source"].as_str().unwrap_or_default();
    if from == "registry+https://github.com/rust-lang/crates.io-index" || from == "sparse+https://index.crates.io/" {
        return format!("https://crates.io/crates/{name}/{version}");
    }
    if let Some(git) = from.strip_prefix("git+").filter(|g| g.starts_with("https://")) {
        // git+https://host/repo?rev=…#<commit>: the commit pins it.
        let (repo, commit) = git.split_once('#').unwrap_or((git, ""));
        let repo = repo.split('?').next().unwrap_or(repo).trim_end_matches(".git");
        return if commit.is_empty() { repo.to_owned() } else { format!("{repo}/tree/{commit}") };
    }
    p["repository"].as_str().filter(|r| r.starts_with("https://")).unwrap_or_default().to_owned()
}

fn crate_entry(p: &Value) -> Entry {
    let s = |k: &str| p[k].as_str().unwrap_or_default().to_owned();
    let dir = Path::new(p["manifest_path"].as_str().unwrap_or_default()).parent().map(Path::to_path_buf).unwrap_or_default();
    let mut license = s("license");
    let mut files = shipped(&dir);
    // A crate from a repository, or beside this one, may have its licence at the repository's root.
    if files.is_empty() && !p["source"].as_str().is_some_and(|s| s.starts_with("registry+") || s.starts_with("sparse+")) {
        files = of_repository(&dir);
    }
    if let Some(f) = p["license_file"].as_str().filter(|f| !f.is_empty()) {
        let path = dir.join(f);
        if !files.iter().any(|(p, _)| *p == path)
            && let Ok(t) = std::fs::read(&path)
        {
            files.push((path, String::from_utf8_lossy(&t).into_owned()));
        }
        if license.is_empty() {
            license = "LicenseRef-license-file".into();
        }
    }
    let text = match files.len() {
        0 => standard(&license),
        1 => files.remove(0).1,
        _ => files
            .iter()
            .map(|(p, t)| format!("----- {} -----\n\n{}", p.file_name().unwrap_or_default().to_string_lossy(), t.trim_end()))
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    Entry { name: s("name"), version: s("version"), license, source: source(p), kind: Kind::Crate, text, offer: None }
}

/// The licence files a crate ships at the top of its folder, by name.
fn shipped(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_uppercase();
            ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"].iter().any(|p| n.starts_with(p))
        })
        .filter_map(|e| Some((e.path(), String::from_utf8_lossy(&std::fs::read(e.path()).ok()?).into_owned())))
        .collect();
    out.sort();
    out
}

/// The licence files of the repository or workspace a crate's folder is in: the nearest there are,
/// and none from above its root.
fn of_repository(dir: &Path) -> Vec<(PathBuf, String)> {
    let root = |d: &Path| {
        d.join(".git").exists() || std::fs::read_to_string(d.join("Cargo.toml")).is_ok_and(|t| t.lines().any(|l| l.trim() == "[workspace]"))
    };
    for d in dir.ancestors() {
        let files = shipped(d);
        if !files.is_empty() || root(d) {
            return files;
        }
    }
    vec![]
}

/// The standard texts of a licence expression's ids, when they are enough to meet it: every id's
/// that this crate has, or nothing.
fn standard(license: &str) -> String {
    let Ok(expr) = Expr::parse(license) else { return String::new() };
    if expr.choose(&|id| spdx_text(id).is_some()).is_none() {
        return String::new();
    }
    let mut seen = HashSet::new();
    let texts: Vec<&str> = expr.ids().into_iter().filter_map(spdx_text).filter(|t| seen.insert(t.as_ptr())).collect();
    texts.iter().map(|t| t.trim_end()).collect::<Vec<_>>().join("\n\n----------\n\n")
}

#[cfg(test)]
mod tests;
