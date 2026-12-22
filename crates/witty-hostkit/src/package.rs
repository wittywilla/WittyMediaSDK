// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checking packages, and putting them where a host runs them from. Files are read in small
//! pieces, so a large package takes no more memory than a small one, and nothing is written that
//! its publisher didn't sign.

use crate::{
    CODES,
    withdrawals::{Entry, Severity, Withdrawals, withdrawn},
};
use base64::prelude::{BASE64_STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
};
use witty_diag::Diagnostic;
use witty_manifest::{
    FILE, Manifest,
    release::{Channel, Release, Server, fits, has_api},
};
use zip::ZipArchive;

/// The list of every file's digest, in a package.
pub const DIGESTS: &str = "META-INF/DIGESTS";
/// The publisher's signature of that list.
pub const SIGNATURE: &str = "META-INF/SIGNATURE";
/// The most a package may be, opened up, so a small file can't fill a disk. `witty pack` refuses
/// to make a larger one.
pub const LARGEST: u64 = 4 << 30;
/// The most of a file that is read into memory.
const TEXT: u64 = 8 << 20;
/// The most files. `witty pack` refuses to make a package with more.
pub const FILES: usize = 20_000;

/// Why a package of `files` files and `bytes` bytes opened up is more than a host installs, as
/// the host says it; `None` when it fits. `witty pack` asks this before it writes a package.
pub fn too_big(files: usize, bytes: u64) -> Option<String> {
    if files > FILES {
        Some(format!("it has {files} files, and may have {FILES}"))
    } else if bytes > LARGEST {
        Some(format!("it is {bytes} bytes opened up, and may be {LARGEST}"))
    } else {
        None
    }
}

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

fn problem(code: &str, file: &Path, why: impl std::fmt::Display) -> Vec<Diagnostic> {
    let c = CODES.iter().find(|c| c.code == code).expect("it is in the table");
    vec![Diagnostic::new(c, format!("{}: {why}", file.display()))]
}

/// A package whose list of files was read. Nothing in it is trusted yet.
#[derive(Debug)]
pub struct Package {
    file: PathBuf,
    zip: ZipArchive<BufReader<File>>,
    list: Vec<u8>,
    /// Each file's digest.
    digests: BTreeMap<String, String>,
}

/// Whether a name is one every system can make a file of, below the folder it is put in.
fn usable(name: &str) -> bool {
    let reserved = |s: &str| {
        let stem = s.split('.').next().unwrap_or_default().to_ascii_lowercase();
        let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        ["con", "prn", "aux", "nul"].contains(&stem.as_str()) || port("com") || port("lpt")
    };
    let part = |s: &str| !s.is_empty() && !s.ends_with(['.', ' ']) && !reserved(s);
    name.len() <= 400 && name.split('/').all(part) && !name.contains(|c: char| c.is_control() || "\\:*?\"<>|".contains(c))
}

impl Package {
    /// Opens a package and reads its list.
    pub fn open(file: &Path) -> Result<Self> {
        let bad = |e: String| problem("WM6005", file, e);
        let f = File::open(file).map_err(|e| bad(e.to_string()))?;
        let zip = ZipArchive::new(BufReader::new(f)).map_err(|e| bad(e.to_string()))?;
        if let Some(why) = too_big(zip.len(), 0) {
            return Err(bad(why));
        }
        let mut p = Self { file: file.into(), zip, list: vec![], digests: BTreeMap::new() };
        p.list = p.small(DIGESTS)?.ok_or_else(|| bad(format!("it has no {DIGESTS}")))?;
        let list = String::from_utf8(p.list.clone()).map_err(|e| bad(e.to_string()))?;
        let mut seen = BTreeSet::new();
        for l in list.lines() {
            let (d, n) = l.split_once("  ").ok_or_else(|| bad(format!("{DIGESTS} has a line that isn't a digest and a name")))?;
            // Two names that differ only in case are one file on some systems.
            if !usable(n) || n.to_ascii_lowercase().starts_with("meta-inf/") || !seen.insert(n.to_lowercase()) {
                return Err(bad(format!("{n:?} isn't a name that belongs in a package")));
            }
            p.digests.insert(n.into(), d.into());
        }
        for i in 0..p.zip.len() {
            let f = p.zip.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
            let name = f.name().map_err(|e| bad(e.to_string()))?;
            let known = p.digests.contains_key(name.as_ref()) || [DIGESTS, SIGNATURE].contains(&name.as_ref());
            if !known || !f.is_file() || f.is_symlink() {
                return Err(bad(format!("{name:?} isn't a file the package lists")));
            }
        }
        Ok(p)
    }

    /// A file that is read whole, if it is there.
    fn small(&mut self, name: &str) -> Result<Option<Vec<u8>>> {
        let file = self.file.clone();
        let bad = |e: String| problem("WM6005", &file, format!("{name}: {e}"));
        let mut f = match self.zip.by_name(name) {
            Ok(f) => f,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(bad(e.to_string())),
        };
        let mut b = Vec::new();
        (&mut f).take(TEXT + 1).read_to_end(&mut b).map_err(|e| bad(e.to_string()))?;
        if b.len() as u64 > TEXT { Err(bad("it is too large".into())) } else { Ok(Some(b)) }
    }

    /// Its list of files, as it was signed.
    pub fn list(&self) -> &[u8] {
        &self.list
    }

    /// Checks its signature, and that it is by a key when one is given. Gives the key it is by.
    pub fn signed(&mut self, key: Option<&str>) -> Result<String> {
        let line = self.small(SIGNATURE)?;
        let bad = |e: &str| problem("WM6006", &self.file, e);
        let line = line.ok_or_else(|| bad("it isn't signed"))?;
        signed_by(&self.list, &line, key).map_err(|e| bad(&e))
    }

    /// Checks every file against the list, and writes them into a folder when one is given. The
    /// folder must be new, and whoever asks removes it when this fails.
    pub fn files(&mut self, to: Option<&Path>) -> Result<()> {
        let file = self.file.clone();
        let mut left = LARGEST;
        for (name, want) in &self.digests {
            let bad = |e: String| problem("WM6005", &file, format!("{name}: {e}"));
            let io = |e: std::io::Error| problem("WM6005", &file, format!("{name}: {e}"));
            let mut f = self.zip.by_name(name).map_err(|_| bad("it is missing".into()))?;
            let mut out = match to {
                None => None,
                Some(d) => {
                    let path = d.join(name);
                    std::fs::create_dir_all(path.parent().unwrap_or(d)).map_err(io)?;
                    Some(create(&path, name.starts_with("bin/") || name.starts_with("bundled/")).map_err(io)?)
                }
            };
            let (mut hash, mut piece) = (Sha256::new(), vec![0; 64 << 10]);
            loop {
                let n = f.read(&mut piece).map_err(io)?;
                if n == 0 {
                    break;
                }
                left = left.checked_sub(n as u64).ok_or_else(|| bad(too_big(0, LARGEST + 1).expect("over")))?;
                hash.update(&piece[..n]);
                if let Some(o) = &mut out {
                    o.write_all(&piece[..n]).map_err(io)?;
                }
            }
            let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if got != *want {
                return Err(bad("it isn't as it was packed".into()));
            }
        }
        Ok(())
    }

    /// The platforms it has programs or bundled native files for, such as `linux-x64`. None for a
    /// module without programs.
    pub fn platforms(&self) -> BTreeSet<String> {
        let under = |n: &str| {
            n.strip_prefix("bin/").or_else(|| n.strip_prefix("bundled/")).and_then(|r| r.split_once('/')).map(|(p, _)| p.to_owned())
        };
        self.digests.keys().filter_map(|n| under(n)).collect()
    }

    /// Its manifest.
    pub fn manifest(&mut self) -> Result<Manifest> {
        let text = self.small(FILE)?.ok_or_else(|| problem("WM6005", &self.file, "it has no witty.json"))?;
        witty_manifest::parse(&String::from_utf8_lossy(&text))
    }
}

/// Checks a signature line, `ed25519:<public key> <signature>`, of some bytes, and that it is by a
/// key when one is given. Gives the key it is by, or why not.
pub fn signed_by(data: &[u8], line: &[u8], key: Option<&str>) -> std::result::Result<String, String> {
    let (by, s) = std::str::from_utf8(line).ok().and_then(|l| l.trim().split_once(' ')).ok_or("the signature can't be read")?;
    let decode = |s: &str| BASE64_STANDARD.decode(s).unwrap_or_default();
    let public = by.strip_prefix("ed25519:").and_then(|k| decode(k).try_into().ok()).and_then(|k| VerifyingKey::from_bytes(&k).ok());
    let s = Signature::from_slice(&decode(s)).map_err(|_| "the signature can't be read")?;
    let public = public.ok_or("the key can't be read")?;
    public.verify_strict(data, &s).map_err(|_| "the signature doesn't match")?;
    if key.is_some_and(|k| k != by) {
        return Err(format!("it is signed with another key, {by}"));
    }
    Ok(by.into())
}

fn create(path: &Path, program: bool) -> std::io::Result<File> {
    let mut o = File::options();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, if program { 0o755 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = program;
    o.open(path)
}

/// Checks a whole package: its signature, every file, and its manifest. Gives the manifest, and
/// the key it is signed with.
pub fn verify(file: &Path, key: Option<&str>) -> Result<(Manifest, String)> {
    let mut p = Package::open(file)?;
    let by = p.signed(key)?;
    p.files(None)?;
    Ok((p.manifest()?, by))
}

/// The version of something a server has: a module, or a shared feature one offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Has {
    /// The version.
    pub version: String,
    /// Its line, when the version is a date.
    pub line: Option<String>,
}

/// Everything a module needs that a server doesn't offer, each with the range it asks for: the
/// server's version, the module API, the modules it is built on, and the shared features it uses
/// and can't do without. `modules` are those installed, by id, and `features` those on offer, by
/// name.
pub fn needs(m: &Manifest, server: &Server<'_>, modules: &BTreeMap<String, Has>, features: &BTreeMap<String, Has>) -> Vec<Diagnostic> {
    let mut found = vec![];
    let mut wrong = |at: &str, why: String| found.extend(problem("WM6010", Path::new(FILE), why).into_iter().map(|d| d.at(FILE, at)));
    if !has_api(server.api, &m.api) {
        wrong("/api", format!("it needs module API {}, and this server has {}", m.api, server.api));
    }
    if fits(&m.server, server.version, server.line) != Some(true) {
        wrong("/server", format!("it runs on servers {}, and this one is {}", m.server, server.version));
    }
    let lacks = |range: &str, has: Option<&Has>| has.is_none_or(|h| fits(range, &h.version, h.line.as_deref()) != Some(true));
    for (id, range) in &m.requires {
        let has = modules.get(id);
        if lacks(range, has) {
            let there = has.map_or_else(|| "isn't installed".into(), |h| format!("is installed at {}", h.version));
            wrong(&format!("/requires/{id}"), format!("it needs the module {id} {range}, which {there}"));
        }
    }
    for (i, u) in m.uses.iter().enumerate().filter(|(_, u)| !u.optional) {
        let has = features.get(&u.name);
        if lacks(&u.range, has) {
            let offered = has.map_or_else(|| "no module offers".into(), |h| format!("is offered at {}", h.version));
            wrong(&format!("/uses/{i}"), format!("it needs {} {}, which {offered}", u.name, u.range));
        }
    }
    found
}

/// The host a package is installed on.
#[derive(Debug, Clone, Copy)]
pub struct Host<'a> {
    /// The server.
    pub server: Server<'a>,
    /// Its platform, as `linux-x64`.
    pub platform: &'a str,
}

/// What is there of a module, and what someone chose for it.
#[derive(Debug, Clone, Copy)]
pub struct Choice<'a> {
    /// The channel it follows.
    pub channel: Channel,
    /// The version in use, when there is one. Its folder is there.
    pub installed: Option<&'a str>,
    /// The format its data has now. `None` when it has none.
    pub data: Option<u32>,
}

/// A module that was installed. It isn't turned on: an administrator agrees to what it asks first.
#[derive(Debug)]
pub struct Installed {
    /// What it is.
    pub manifest: Manifest,
    /// Its publisher's key.
    pub by: String,
    /// Where it is.
    pub dir: PathBuf,
    /// Why its publisher withdrew this version, when it did. Only a broken one gets here: a
    /// version withdrawn for security isn't installed.
    pub withdrawn: Option<Entry>,
}

/// Puts a package at `<modules>/<id>/<version>`, whole or not at all. With a key, the package must
/// be by it. Without one, it must be by whoever signed the version in use, or without one in use,
/// every version that is there. Versions that are there stay: the host removes them once the new
/// one runs.
///
/// The channel must offer it, and it must open the data there is. When the channel also offers the
/// version in use, it must be newer. Otherwise the channel was changed, and its number may be any.
///
/// With its publisher's list of withdrawn versions, a version withdrawn for security is refused,
/// and one that is broken is installed, and the result says so.
pub fn install(
    file: &Path,
    key: Option<&str>,
    host: &Host<'_>,
    modules: &Path,
    choice: &Choice<'_>,
    withdrawals: Option<&Withdrawals>,
) -> Result<Installed> {
    let mut p = Package::open(file)?;
    let by = p.signed(key)?;
    let m = p.manifest()?;
    let wrong = |why: String| problem("WM6010", file, why);
    let withdrawal = match withdrawals {
        Some(w) if w.module != m.id => {
            return Err(problem("WM6013", file, format!("the list of withdrawn versions is of {}, and this is {}", w.module, m.id)));
        }
        Some(w) => withdrawn(w, &m.version).cloned(),
        None => None,
    };
    if let Some(e) = withdrawal.as_ref().filter(|e| e.severity == Severity::Security) {
        return Err(problem("WM6012", file, format!("{} {} was withdrawn for security on {}: {}", m.id, m.version, e.at, e.reason)));
    }
    let offer = m.offer().map_err(&wrong)?;
    offer.runs_on(&host.server).map_err(|why| wrong(why.to_string()))?;
    for (name, process) in &m.processes {
        let program = process.path(name, host.platform);
        if !p.digests.contains_key(&program) && !p.digests.contains_key(&format!("{program}.exe")) {
            return Err(wrong(format!("it has no program {name} for {}", host.platform)));
        }
    }

    let own = modules.join(&m.id);
    if key.is_none() {
        let there = std::fs::read_dir(&own).into_iter().flatten().flatten().filter_map(|d| d.file_name().into_string().ok());
        let there: Vec<String> = match choice.installed {
            Some(v) => vec![v.into()],
            None => there.filter(|v| v.parse::<Release>().is_ok()).collect(),
        };
        for v in there {
            let signed = std::fs::read_to_string(own.join(&v).join(SIGNATURE)).unwrap_or_default();
            if signed.split(' ').next() != Some(&by) {
                return Err(problem("WM6006", file, format!("it is signed with another key than {v}, which is installed: {by}")));
            }
        }
    }
    let (new, channel) = (&offer.release, choice.channel);
    if !channel.offers(new) {
        return Err(problem("WM6024", file, format!("{} is on {}, and {channel} doesn't offer that", new.shown(), new.channel())));
    }
    offer.opens(choice.data).map_err(|why| problem("WM6023", file, why))?;
    let dir = own.join(&m.version);
    if dir.exists() {
        if std::fs::read(dir.join(DIGESTS)).is_ok_and(|d| d == p.list) {
            return Ok(Installed { manifest: m, by, dir, withdrawn: withdrawal });
        }
        return Err(problem("WM6011", file, format!("{} is there already, with other contents", new.shown())));
    }
    if let Some(v) = choice.installed {
        let old: Release = v.parse().map_err(&wrong)?;
        if channel.offers(&old) && new.newer_than(&old) != Some(true) {
            return Err(problem("WM6011", file, format!("it is {}, and {} is installed", new.shown(), old.shown())));
        }
    }

    let io = |e: std::io::Error| problem("WM6005", file, format!("it can't be put in {}: {e}", modules.display()));
    std::fs::create_dir_all(&own).map_err(io)?;
    // In the same folder, so it can be moved in one step, with a name that is no version.
    let staged = Staged(own.join(format!(".new-{}", &crate::secret()[..12])));
    std::fs::create_dir(&staged.0).map_err(io)?;
    p.files(Some(&staged.0))?;
    let signature = p.small(SIGNATURE)?.unwrap_or_default();
    std::fs::create_dir(staged.0.join("META-INF")).map_err(io)?;
    std::fs::write(staged.0.join(DIGESTS), &p.list).map_err(io)?;
    std::fs::write(staged.0.join(SIGNATURE), signature).map_err(io)?;
    std::fs::rename(&staged.0, &dir).map_err(io)?;
    Ok(Installed { manifest: m, by, dir, withdrawn: withdrawal })
}

/// A folder that goes unless it was moved.
struct Staged(PathBuf);

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[test]
fn names_every_system_can_use() {
    for n in ["a", "bin/linux-x64/a", "web/app.min.js", "com10/x", "console.js"] {
        assert!(usable(n), "{n}");
    }
    for n in ["", "/a", "a//b", "../a", "a/..", ".", "a\\b", "C:a", "nul", "web/CON.txt", "com1", "a.", "a ", "a\nb", "a?"] {
        assert!(!usable(n), "{n:?}");
    }
}

#[cfg(test)]
#[test]
fn a_server_says_everything_it_doesnt_offer() {
    let m = witty_manifest::parse(
        r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7.2",
        "server":">=0.10.0-alpha","requires":{"shelf":">=0.5.2"},
        "uses":[{"name":"disc.analysis","range":"^1.2.0"},{"name":"example.extra","range":"^1.0.0","optional":true}]}"#,
    )
    .unwrap();
    let has = |name: &str, v: &str, line: Option<&str>| {
        BTreeMap::from([(name.to_owned(), Has { version: v.into(), line: line.map(Into::into) })])
    };
    let (shelf, disc) = (|v, line| has("shelf", v, line), |v, line| has("disc.analysis", v, line));
    let server = |version, line, api| Server { version, line, api };
    let now = server("0.10.1-alpha", None, "7.2");
    assert!(needs(&m, &now, &shelf("0.5.2", None), &disc("1.3.0", None)).is_empty());
    let found = needs(&m, &server("0.9.5", None, "7.1"), &shelf("0.5.1", None), &disc("1.0.0", None));
    assert_eq!(
        found.iter().map(|d| (d.code.as_str(), d.pointer.as_str())).collect::<Vec<_>>(),
        [("WM6010", "/api"), ("WM6010", "/server"), ("WM6010", "/requires/shelf"), ("WM6010", "/uses/0")]
    );
    assert!(found[3].message.contains("^1.2.0") && found[3].message.contains("1.0.0"), "{}", found[3].message);
    let found = needs(&m, &now, &BTreeMap::new(), &BTreeMap::new());
    assert!(found[0].message.contains("isn't installed") && found[1].message.contains("no module offers"));

    // A dated build goes by its line, of a server and of a module alike.
    let day = "2026.12.22-testing.1";
    let dated = |a, b, c| needs(&m, &server(day, Some(a), "7.2"), &shelf(day, Some(b)), &disc(day, Some(c)));
    assert!(dated("0.10", "0.5", "1.2").is_empty());
    let at: Vec<_> = dated("0.9", "0.4", "1.1").into_iter().map(|d| d.pointer).collect();
    assert_eq!(at, ["/server", "/requires/shelf", "/uses/0"]);
}
