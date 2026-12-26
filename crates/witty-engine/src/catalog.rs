// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A store's catalogue: adding packages to it, signing it with the store's key, and checking it.
//! Nothing is downloaded, so what is checked is its shape, its order and its signature; what a
//! package is made of was checked when it was added.

use crate::{WM6008, WM6020, pack, picture};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};
use witty_diag::{Code, Diagnostic};
use witty_hostkit::{
    CODES,
    catalog::{ANY, Adds, Catalog, LARGEST, Module, Package, Picture, disagreements, parse_catalog},
    package::{self, signed_by},
};
use witty_manifest::release::{Channel, Release};

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// The most of a version's changelog.
const CHANGELOG: usize = 20_000;

/// What adding a package did.
#[derive(Debug, PartialEq, Eq)]
pub struct Added {
    /// The module.
    pub id: String,
    /// Its version.
    pub version: String,
    /// The channel it is on.
    pub channel: Channel,
    /// The package's platform.
    pub platform: String,
    /// Where it is to be downloaded from.
    pub url: String,
    /// The package was listed before, and its entry was replaced.
    pub replaced: bool,
    /// The module is new to the catalogue, and its publisher is the key that signed this package.
    pub new_module: bool,
}

fn code(c: &str) -> &'static Code {
    CODES.iter().find(|k| k.code == c).expect("it is in the table")
}

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

fn cannot(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(&WM6020, why)]
}

fn unsound(why: impl Into<String>) -> Diagnostic {
    Diagnostic::new(code("WM6014"), why)
}

/// The text of a version in a changelog, without its heading: what is under `## 0.3.0`,
/// `## v0.3.0` or `## [0.3.0] - 2026-11-01`, up to the next heading of that level.
pub fn changelog_for(md: &str, version: &str) -> String {
    let (mut out, mut inside) = (vec![], false);
    let md = md.replace("\r\n", "\n");
    for line in md.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            if inside {
                break;
            }
            let first = rest.split_whitespace().next().unwrap_or_default();
            inside = first.trim_matches(['[', ']']).trim_start_matches('v') == version;
        } else if inside {
            out.push(line);
        }
    }
    out.join("\n").trim().to_owned()
}

/// Where a package is downloaded from, when it is in `base`: a web address, or a folder, which is
/// made one with `file://`.
fn at(base: &str, file: &str) -> String {
    let base = if base.contains("://") {
        base.to_owned()
    } else {
        let path = std::path::absolute(base).unwrap_or_else(|_| base.into()).to_string_lossy().replace('\\', "/");
        format!("file://{}{path}", if path.starts_with('/') { "" } else { "/" })
    };
    format!("{}/{file}", base.trim_end_matches('/'))
}

fn digest(file: &Path) -> Result<(String, u64)> {
    let mut f = std::fs::File::open(file).map_err(io(file))?;
    let (mut hash, mut piece, mut size) = (Sha256::new(), vec![0; 64 << 10], 0);
    loop {
        let n = f.read(&mut piece).map_err(io(file))?;
        if n == 0 {
            break;
        }
        hash.update(&piece[..n]);
        size += n as u64;
    }
    Ok((pack::hex(&hash.finalize()), size))
}

/// What a package's screens and manifest add to a server, as a catalogue lists them. Only the
/// JSON files are read out of the package.
fn adds_of(path: &Path, m: &witty_manifest::Manifest) -> Result<(Option<Value>, Option<Adds>, Vec<String>)> {
    let bad = |e: zip::result::ZipError| cannot(format!("{}: {e}", path.display()));
    let dir = tempfile::tempdir().map_err(io(path))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).map_err(io(path))?)).map_err(bad)?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(bad)?;
        // The package was verified, so no name leads out of the folder.
        let Some(name) = f.enclosed_name().filter(|n| n.extension().is_some_and(|e| e == "json")) else { continue };
        let to = dir.path().join(name);
        std::fs::create_dir_all(to.parent().unwrap_or(dir.path())).map_err(io(path))?;
        std::io::copy(&mut f, &mut std::fs::File::create(&to).map_err(io(path))?).map_err(io(path))?;
    }
    let documents = m.ui.documents.iter().flat_map(|p| witty_manifest::files(dir.path(), p));
    let uis = documents.filter_map(|d| match witty_screens_kit::open(dir.path(), &d).0?.content {
        witty_screens_kit::Content::Module(ui) => Some(*ui),
        _ => None,
    });
    let uis: Vec<_> = uis.collect();
    let screens = (!uis.is_empty())
        .then(|| serde_json::to_value(witty_screens::summary_of(uis)).expect("it is JSON"))
        .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()));
    let routes = std::fs::read_to_string(dir.path().join(&m.routes)).ok().and_then(|t| witty_doc::Doc::load(&t).ok());
    let adds = Adds {
        routes: routes.map_or(0, |d| u32::try_from(d.ops.len()).unwrap_or(u32::MAX)),
        views: m.views.keys().cloned().collect(),
        settings: m.settings_pages.iter().map(|p| p.title.clone()).collect(),
        data: m.data.is_some(),
        features: m.provides.iter().map(|p| p.name.clone()).collect(),
        scans: m.extends.scan.iter().flat_map(|s| s.library_kinds.clone()).take(16).collect(),
    };
    let settings: Value =
        std::fs::read(dir.path().join(&m.settings)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let called = |k: &String| settings["properties"][k]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(k).to_owned();
    let mut pictures: Vec<String> = m.views.values().flat_map(|v| &v.image_settings).map(called).collect();
    pictures.sort();
    pictures.dedup();
    Ok((screens, Some(adds).filter(|a| *a != Adds::default()), pictures))
}

/// The folder beside a catalogue its pictures are put in, one below it for each module.
const PICTURES: &str = "images";

/// The bytes of pictures, by their addresses.
type Bytes = BTreeMap<String, Vec<u8>>;

/// The icon and the screenshots of a package, as a catalogue lists them, with the bytes of each by
/// its address. Its name is its digest, so a picture that changes gets a new address and an old
/// catalogue keeps its own.
fn pictures_of(path: &Path, m: &witty_manifest::Manifest) -> Result<(Option<Picture>, Vec<Picture>, Bytes)> {
    let bad = |e: zip::result::ZipError| cannot(format!("{}: {e}", path.display()));
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).map_err(io(path))?)).map_err(bad)?;
    let mut files = BTreeMap::new();
    let mut one = |name: &str, icon: bool| {
        let mut bytes = vec![];
        let most = if icon { picture::LARGEST_ICON } else { picture::LARGEST_SCREENSHOT };
        z.by_name(name).map_err(bad)?.take(most as u64 + 1).read_to_end(&mut bytes).map_err(io(path))?;
        let look = picture::look(&bytes, icon).map_err(|why| cannot(format!("{}: {name}: {why}", path.display())))?;
        let sha256 = pack::hex(&Sha256::digest(&bytes));
        let url = format!("{PICTURES}/{}/{sha256}.{}", m.id, look.ending);
        let size = bytes.len() as u64;
        files.insert(url.clone(), bytes);
        Ok::<_, Vec<Diagnostic>>(Picture {
            url,
            sha256,
            size,
            media: look.media.into(),
            width: look.width,
            height: look.height,
            extra: Default::default(),
        })
    };
    let icon = Some(&m.icon).filter(|i| !i.is_empty()).map(|i| one(i, true)).transpose()?;
    let shots = m.screenshots.iter().map(|s| one(s, false)).collect::<Result<_>>()?;
    Ok((icon, shots, files))
}

/// Whether a version speaks for its module before another: it is on a steadier channel, or on the
/// same one and newer.
fn speaks_before(a: &Release, b: &Release) -> bool {
    a.channel() > b.channel() || (a.channel() == b.channel() && a.newer_than(b) == Some(true))
}

/// Adds packages to a catalogue, which is made when the file isn't there. Each is verified first:
/// it is whole and signed. Its key becomes the module's publisher the first time, and a package
/// signed with another key is refused after that. A package for a platform that is listed already
/// replaces it. Its icon and screenshots are put beside the catalogue, in `images`. Nothing is
/// written unless every package could be added. The catalogue is signed again with `sign`.
pub fn add(file: &Path, packages: &[PathBuf], base: Option<&str>, changelog: Option<&Path>, withdrawn: Option<&str>) -> Result<Vec<Added>> {
    let mut catalog = match std::fs::read(file) {
        Ok(b) => parse_catalog(&b)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Catalog::new(),
        Err(e) => return Err(io(file)(e)),
    };
    let notes = changelog.map(|c| std::fs::read_to_string(c).map_err(io(c))).transpose()?;
    let mut done = vec![];
    let mut pictures = BTreeMap::new();
    for path in packages {
        let (m, by) = package::verify(path, None)?;
        let platforms = package::Package::open(path)?.platforms();
        let platform = match (m.processes.is_empty(), platforms.len()) {
            (true, 0) => ANY.to_owned(),
            (false, 1) => platforms.into_iter().next().expect("it has one"),
            (true, _) => return Err(cannot(format!("{}: {} has no processes, and the package has programs", path.display(), m.id))),
            (false, n) => return Err(cannot(format!("{}: a package has the programs of one platform, and this has {n}", path.display()))),
        };
        if m.summary.is_empty() || m.repo.is_empty() {
            return Err(cannot(format!("{}: witty.json needs a summary and a repo, which a catalogue entry shows", path.display())));
        }
        let release: Release = m.version.parse().map_err(|e| cannot(format!("{}: {e}", path.display())))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let url = match base {
            Some(b) => at(b, &name),
            None => at(&format!("https://github.com/{}/releases/download/v{}", m.repo, m.version), &name),
        };
        let (sha256, size) = digest(path)?;
        let note = notes.as_deref().map(|n| changelog_for(n, &m.version)).filter(|n| !n.is_empty());
        if note.as_ref().is_some_and(|n| n.chars().count() > CHANGELOG) {
            return Err(cannot(format!("the changelog of {} {} is longer than {CHANGELOG} characters", m.id, m.version)));
        }

        let i = match catalog.modules.iter().position(|c| c.id == m.id) {
            Some(i) => i,
            None => {
                let new = Module {
                    id: m.id.clone(),
                    name: String::new(),
                    summary: String::new(),
                    publisher: by.clone(),
                    repo: String::new(),
                    categories: vec![],
                    icon: None,
                    screenshots: vec![],
                    versions: vec![],
                    withdrawn: None,
                    extra: Default::default(),
                };
                catalog.modules.push(new);
                catalog.modules.len() - 1
            }
        };
        let new_module = catalog.modules[i].versions.is_empty();
        let module = &mut catalog.modules[i];
        if module.publisher != by {
            return Err(cannot(format!(
                "{}: it is signed with {by}, and the publisher of {} is {}",
                path.display(),
                m.id,
                module.publisher
            )));
        }
        // What a module says about itself comes from the newest version of its steadiest channel,
        // so an older one doesn't put old words back, and a nightly build doesn't speak for a release.
        if !module.versions.iter().any(|v| v.version.parse().is_ok_and(|v: Release| speaks_before(&v, &release))) {
            let (icon, shots, files) = pictures_of(path, &m)?;
            (module.icon, module.screenshots) = (icon, shots);
            pictures.extend(files);
            (module.name, module.summary, module.repo) = (m.name.clone(), m.summary.clone(), m.repo.clone());
            if !m.categories.is_empty() {
                module.categories = m.categories.clone();
            }
        }
        if let Some(w) = withdrawn {
            module.withdrawn = Some(w.to_owned());
        }
        let capabilities = m.permissions.iter().map(|p| p.capability.clone()).collect();
        let mut view_images: Vec<String> = m.views.values().flat_map(|v| v.images.iter().cloned()).collect();
        view_images.sort();
        view_images.dedup();
        let mut ports: Vec<witty_hostkit::catalog::Port> = m
            .permissions
            .iter()
            .flat_map(|p| &p.ports)
            .map(|r| witty_hostkit::catalog::Port { protocol: r.protocol.clone(), from: r.from, to: r.to })
            .collect();
        ports.sort();
        ports.dedup();
        let published = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).expect("now is a time").to_string();
        let at = match module.versions.iter().position(|v| v.version.parse().is_ok_and(|v: Release| v == release)) {
            Some(j) => j,
            None => {
                let v = witty_hostkit::catalog::Version {
                    version: m.version.clone(),
                    channel: release.channel(),
                    line: None,
                    data: None,
                    api: String::new(),
                    server: String::new(),
                    status: String::new(),
                    status_note: None,
                    capabilities: vec![],
                    view_images: vec![],
                    view_image_settings: vec![],
                    ports: vec![],
                    published,
                    changelog: None,
                    screens: None,
                    adds: None,
                    packages: vec![],
                    extra: Default::default(),
                };
                module.versions.push(v);
                module.versions.len() - 1
            }
        };
        let v = &mut module.versions[at];
        (v.api, v.server, v.status, v.capabilities) = (m.api.clone(), m.server.clone(), m.status.clone(), capabilities);
        (v.channel, v.line, v.data) = (release.channel(), m.said_line().map(Into::into), m.keeps());
        v.view_images = view_images;
        v.ports = ports;
        (v.screens, v.adds, v.view_image_settings) = adds_of(path, &m)?;
        v.status_note = Some(m.status_note.clone()).filter(|n| !n.is_empty());
        if note.is_some() {
            v.changelog = note;
        }
        let others = v.packages.iter().any(|p| (p.platform == ANY) != (platform == ANY));
        if others {
            return Err(cannot(format!(
                "{}: {} {} has packages for a platform and for any, and it can't have both",
                path.display(),
                m.id,
                m.version
            )));
        }
        let entry = Package { platform: platform.clone(), url: url.clone(), size, sha256, extra: Default::default() };
        let replaced = match v.packages.iter_mut().find(|p| p.platform == platform) {
            Some(p) => {
                p.url = entry.url;
                (p.size, p.sha256) = (entry.size, entry.sha256);
                true
            }
            None => {
                v.packages.push(entry);
                false
            }
        };
        v.packages.sort_by(|a, b| a.platform.cmp(&b.platform));
        module.versions.sort_by(|a, b| match (a.version.parse::<Release>(), b.version.parse()) {
            (Ok(a), Ok(b)) => a.listed(&b),
            _ => a.version.cmp(&b.version),
        });
        catalog.modules.sort_by(|a, b| a.id.cmp(&b.id));
        done.push(Added { id: m.id, version: m.version, channel: release.channel(), platform, url, replaced, new_module });
    }
    let bytes = catalog.to_bytes();
    let found = problems(&bytes).0;
    if !found.is_empty() {
        return Err(found);
    }
    // The pictures first, so the catalogue never names one that isn't there.
    let listed = |url: &str| catalog.modules.iter().any(|m| m.icon.iter().chain(&m.screenshots).any(|p| p.url == url));
    for (url, bytes) in pictures.iter().filter(|(url, _)| listed(url)) {
        let to = file.with_file_name("").join(url);
        std::fs::create_dir_all(to.parent().unwrap_or(&to)).map_err(io(&to))?;
        pack::write_file(&to, bytes)?;
    }
    pack::write_file(file, &bytes)?;
    Ok(done)
}

/// Every problem in the catalogue's bytes, and how many modules and versions it lists. What the
/// schema says; that a version, its channel and its line agree; that modules are sorted by id and
/// each one's versions as [`Release::listed`] has them, with none twice; and that a version has one
/// package for each platform, or one for every platform.
fn problems(bytes: &[u8]) -> (Vec<Diagnostic>, usize, usize) {
    let mut found = vec![];
    if bytes.len() > LARGEST {
        found.push(unsound(format!("it is {} bytes, and a catalogue may be {LARGEST}", bytes.len())));
    }
    let doc: Value = match serde_json::from_slice(bytes) {
        Ok(d) => d,
        Err(e) => return (vec![unsound(format!("it can't be read: {e}"))], 0, 0),
    };
    match witty_hostkit::catalog::format_of(&doc) {
        Some(f) if f > 7 => {
            return (vec![Diagnostic::new(code("WM6015"), format!("it is format {f}, and this reads format 7"))], 0, 0);
        }
        _ => {}
    }
    found.extend(witty_schemas::check_catalog(&doc).into_iter().map(|m| unsound(m.message).at("catalog.json", m.pointer)));
    found.extend(disagreements(&doc));

    let (mut modules, mut versions) = (0, 0);
    let list = doc["modules"].as_array().cloned().unwrap_or_default();
    modules += list.len();
    let mut last: Option<&str> = None;
    let mut seen = std::collections::BTreeSet::new();
    for (i, m) in list.iter().enumerate() {
        let id = m["id"].as_str().unwrap_or_default();
        if !seen.insert(id) {
            found.push(unsound(format!("{id} is listed twice")).at("catalog.json", format!("/modules/{i}")));
        } else if last.is_some_and(|l| l > id) {
            found.push(
                unsound(format!("{id} comes after {}: modules are sorted by id", last.unwrap_or_default()))
                    .at("catalog.json", format!("/modules/{i}")),
            );
        }
        last = Some(id);
        let vs = m["versions"].as_array().cloned().unwrap_or_default();
        versions += vs.len();
        let mut before: Option<Release> = None;
        let mut had = vec![];
        for (j, v) in vs.iter().enumerate() {
            let at = format!("/modules/{i}/versions/{j}");
            if let Some(now) = v["version"].as_str().and_then(|s| s.parse::<Release>().ok()) {
                if had.contains(&now) {
                    found.push(unsound(format!("{id} {now} is listed twice")).at("catalog.json", &at));
                } else if before.as_ref().is_some_and(|b| b.listed(&now).is_gt()) {
                    found.push(
                        unsound(format!(
                            "{id} {now} is out of order: versions with a number come first, then testing builds, then nightly ones, each newest first"
                        ))
                        .at("catalog.json", &at),
                    );
                }
                before = Some(now.clone());
                had.push(now);
            }
            let ps = v["packages"].as_array().cloned().unwrap_or_default();
            let platforms: Vec<&str> = ps.iter().filter_map(|p| p["platform"].as_str()).collect();
            for (k, p) in platforms.iter().enumerate() {
                if platforms[..k].contains(p) {
                    found.push(unsound(format!("{id} has two packages for {p}")).at("catalog.json", format!("{at}/packages/{k}")));
                }
            }
            if platforms.contains(&ANY) && platforms.len() > 1 {
                found.push(
                    unsound(format!("{id} has a package for every platform, and others for single ones"))
                        .at("catalog.json", format!("{at}/packages")),
                );
            }
        }
    }
    (found, modules, versions)
}

/// What checking a catalogue found.
#[derive(Debug)]
pub struct Checked {
    /// Everything wrong with it.
    pub problems: Vec<Diagnostic>,
    /// How many modules it lists.
    pub modules: usize,
    /// How many versions in all.
    pub versions: usize,
    /// The key it is signed with, when it is signed well.
    pub public: Option<String>,
}

/// Checks a catalogue and its signature, and with a key that it is signed with that key. Reports
/// every problem it finds.
pub fn check(file: &Path, public: Option<&str>) -> Checked {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => return Checked { problems: io(file)(e), modules: 0, versions: 0, public: None },
    };
    let (mut found, modules, versions) = problems(&bytes);
    let sig = pack::sig_file(file);
    let signed = match std::fs::read(&sig) {
        Err(e) => Err(format!("{}: {e}", sig.display())),
        Ok(line) => signed_by(&bytes, &line, public),
    };
    let public = match signed {
        Ok(by) => Some(by),
        Err(why) => {
            found.push(Diagnostic::new(code("WM6006"), format!("the catalogue: {why}")).at(file.display().to_string(), ""));
            None
        }
    };
    Checked { problems: found, modules, versions, public }
}

/// Signs a catalogue with the store's key, in the file of its signature. Only one that passes its
/// checks is signed. Gives the public key.
pub fn sign(file: &Path, key: &Path) -> Result<String> {
    let bytes = std::fs::read(file).map_err(io(file))?;
    let found = problems(&bytes).0;
    if !found.is_empty() {
        return Err(found);
    }
    let (line, public) = pack::sign_bytes(&bytes, key)?;
    pack::write_file(&pack::sig_file(file), line.as_bytes())?;
    Ok(public)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    /// The catalogue takes as many of a module's pages and sources as a summary has.
    #[test]
    fn the_schema_has_the_summarys_limits() {
        let schema: serde_json::Value = serde_json::from_str(include_str!("../../../schemas/7/catalog.json")).unwrap();
        fn screens(v: &serde_json::Value) -> Option<&serde_json::Value> {
            v.pointer("/screens/properties")
                .or_else(|| v.as_object().and_then(|m| m.values().find_map(screens)))
                .or_else(|| v.as_array().and_then(|l| l.iter().find_map(screens)))
        }
        let screens = screens(&schema).unwrap();
        assert_eq!(screens["pages"]["maxItems"], witty_screens::SUMMARY_PAGES);
        assert_eq!(screens["sources"]["maximum"], witty_screens::SUMMARY_SOURCES);
    }

    fn key(d: &Path, name: &str) -> (PathBuf, String) {
        let (private, public) = pack::keygen();
        let k = d.join(name);
        std::fs::write(&k, private).unwrap();
        (k, public)
    }

    /// A package of a module, signed with a key, with a program for a platform when it has one.
    fn package(d: &Path, id: &str, version: &str, program: Option<&str>, key: &Path) -> PathBuf {
        package_with(d, id, version, program, key, "")
    }

    /// The same, with more in the manifest: a comma first.
    fn package_with(d: &Path, id: &str, version: &str, program: Option<&str>, key: &Path, more: &str) -> PathBuf {
        let runs = if program.is_some() { r#","processes":{"main":{"limits":{"memory":"8MB","cpu":0.1}}}"# } else { "" };
        let line = if version.contains("-testing.") || version.contains("-nightly.") { r#","line":"0.5""# } else { "" };
        let manifest = format!(
            r#"{{"id":"{id}","name":"Name of {id}","version":"{version}"{line},"publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha","summary":"Does {id}.","repo":"someone/{id}","categories":["tools"],"permissions":[{{"capability":"notify","why":"Tells people what happened."}}]{runs}{more}}}"#
        );
        let mut files = pack::Files::new();
        files.insert("witty.json".into(), manifest.into_bytes());
        if let Some(p) = program {
            files.insert(format!("bin/{p}/main"), b"program".to_vec());
        }
        let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", pack::hex(&sha2::Sha256::digest(b)))).collect();
        files.insert(pack::DIGESTS.into(), digests.into_bytes());
        let name = format!("{id}-{version}-{}.wmod", program.unwrap_or("any"));
        let out = d.join("dist").join(name);
        pack::write(&out, &files).unwrap();
        pack::sign(&out, key).unwrap();
        out
    }

    fn code_of<T: std::fmt::Debug>(r: Result<T>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    fn read(file: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    }

    #[test]
    fn the_hosts_a_modules_views_load_pictures_from_are_listed_with_what_it_asks_for() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        let views = r#","views":{"map":{"root":"web","fallback":false,"images":["https://b.example.org","https://a.example.org"]},"list":{"root":"web2","fallback":false,"images":["https://b.example.org"]}}"#;
        let (with, without) = (package_with(d.path(), "maps", "1.0.0", None, &k, views), package(d.path(), "plain", "1.0.0", None, &k));
        add(&file, &[with, without], None, None, None).unwrap();
        let doc = read(&file);
        let by = |id: &str| doc["modules"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["versions"][0].clone();
        assert_eq!(by("maps")["viewImages"], serde_json::json!(["https://a.example.org", "https://b.example.org"]));
        assert!(by("plain").get("viewImages").is_none(), "left out when there are none");
        witty_hostkit::catalog::parse_catalog(&std::fs::read(&file).unwrap()).unwrap();
    }

    #[test]
    fn the_ports_a_module_may_bind_are_listed_with_what_it_asks_for() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        let r = |p: &str, from: u32, to: u32| format!(r#"{{"protocol":"{p}","from":{from},"to":{to},"why":"What the ports are for."}}"#);
        let more = format!(
            r#","permissions":[{{"capability":"network.listen.lan","why":"Listens for the stream.","ports":[{},{},{}]}}]"#,
            r("udp", 47998, 48000),
            r("tcp", 47984, 47984),
            r("udp", 47998, 48000)
        );
        let (with, without) = (package_with(d.path(), "stream", "1.0.0", None, &k, &more), package(d.path(), "plain", "1.0.0", None, &k));
        add(&file, &[with, without], None, None, None).unwrap();
        let doc = read(&file);
        let by = |id: &str| doc["modules"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap()["versions"][0].clone();
        assert_eq!(
            by("stream")["ports"],
            serde_json::json!([{"protocol":"tcp","from":47984,"to":47984},{"protocol":"udp","from":47998,"to":48000}]),
            "sorted, without repeats"
        );
        assert!(by("plain").get("ports").is_none(), "left out when there are none");
        witty_hostkit::catalog::parse_catalog(&std::fs::read(&file).unwrap()).unwrap();
    }

    #[test]
    fn a_catalogue_is_made_by_adding_packages_and_is_always_sorted() {
        let d = tempfile::tempdir().unwrap();
        let (k, public) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        let (b2, b1, z) = (
            package(d.path(), "bee", "1.2.0", Some("linux-x64"), &k),
            package(d.path(), "bee", "1.10.0-beta", Some("macos-arm64"), &k),
            package(d.path(), "zed", "0.1.0", None, &k),
        );
        std::fs::write(d.path().join("CHANGELOG.md"), "# Log\n\n## [1.10.0-beta] - 2026-12-01\n\n- Newer.\n\n## v1.2.0\n\n- Older.\n")
            .unwrap();
        let log = d.path().join("CHANGELOG.md");

        let done = add(&file, &[z.clone(), b2.clone(), b1.clone()], Some("https://dl.example.com/files/"), Some(&log), None).unwrap();
        assert_eq!(done.len(), 3);
        assert_eq!(done[1].url, "https://dl.example.com/files/bee-1.2.0-linux-x64.wmod");
        assert!(done.iter().all(|a| a.new_module == (a.id == "zed" || a.version == "1.2.0" || a.version == "1.10.0-beta") || !a.replaced));
        let doc = read(&file);
        let ids: Vec<_> = doc["modules"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["bee", "zed"]);
        let bee = &doc["modules"][0];
        assert_eq!(bee["publisher"], public.as_str());
        // Newest first: 1.10.0-beta is newer than 1.2.0, since it is compared as a number.
        assert_eq!((bee["versions"][0]["version"].as_str(), bee["versions"][1]["version"].as_str()), (Some("1.10.0-beta"), Some("1.2.0")));
        assert_eq!(bee["versions"][0]["changelog"], "- Newer.");
        assert_eq!(bee["versions"][1]["changelog"], "- Older.");
        assert_eq!(bee["versions"][1]["capabilities"][0], "notify");
        let p = &bee["versions"][1]["packages"][0];
        assert_eq!(p["platform"], "linux-x64");
        assert_eq!(p["size"].as_u64().unwrap(), std::fs::metadata(&b2).unwrap().len());
        assert_eq!(p["sha256"].as_str().unwrap(), pack::hex(&sha2::Sha256::digest(std::fs::read(&b2).unwrap())));
        assert_eq!(doc["modules"][1]["versions"][0]["packages"][0]["platform"], "any-any");
        assert!(doc["modules"][1]["versions"][0].get("changelog").is_none());

        // A second platform of a version joins it, in order, and the same one again replaces it.
        let l2 = package(d.path(), "bee", "1.2.0", Some("linux-arm64"), &k);
        let again = add(&file, &[l2, b2.clone()], None, None, Some("https://dl.example.com/withdrawals.json")).unwrap();
        assert_eq!(again.iter().map(|a| a.replaced).collect::<Vec<_>>(), [false, true]);
        assert_eq!(again[0].url, "https://github.com/someone/bee/releases/download/v1.2.0/bee-1.2.0-linux-arm64.wmod");
        let doc = read(&file);
        let platforms: Vec<_> =
            doc["modules"][0]["versions"][1]["packages"].as_array().unwrap().iter().map(|p| p["platform"].as_str().unwrap()).collect();
        assert_eq!(platforms, ["linux-arm64", "linux-x64"]);
        assert_eq!(doc["modules"][0]["withdrawn"], "https://dl.example.com/withdrawals.json");
        // It kept what it had: the changelog, though this time none was given.
        assert_eq!(doc["modules"][0]["versions"][1]["changelog"], "- Older.");
        assert_eq!(doc["modules"][0]["versions"].as_array().unwrap().len(), 2);
        assert_eq!(check(&file, None).problems.iter().map(|d| d.code.as_str()).collect::<Vec<_>>(), ["WM6006"], "it isn't signed yet");
    }

    #[test]
    fn an_entry_sums_up_what_a_version_adds_and_an_older_one_keeps_the_words() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        let more = r#","ui":{"documents":["screens.json"]},"routes":"api.json","data":{"format":1,"migrations":"main"},"declares":{"libraryKinds":[{"id":"games","label":"Games"}]},"settingsPages":[{"id":"general","title":"General"}],"views":{"play":{"root":"web","fallback":false}}"#;
        let newer = package_with(d.path(), "shelf", "1.1.0", None, &k, more);
        let screens = r#"{"sdui":9,"module":"shelf","pages":[{"id":"shelf","kind":"library","title":"Shelf","match":{"libraryKind":"games"},"sections":[]}],"navigation":[{"id":"shelf","type":"page","page":"shelf"}]}"#;
        let routes = r#"{"openapi":"3.1.0","info":{"title":"T","version":"1"},"paths":{"/a":{"get":{"operationId":"a","x-witty-auth":"user","responses":{"204":{"description":"ok"}}}}}}"#;
        add_files(&newer, &[("screens.json", screens), ("api.json", routes)], &k);
        add(&file, &[newer], None, None, None).unwrap();
        let older = package(d.path(), "shelf", "1.0.0", None, &k);
        add(&file, &[older], None, None, None).unwrap();
        let doc = read(&file);
        let v = &doc["modules"][0]["versions"][0];
        assert_eq!(v["screens"]["pages"][0]["title"], "Shelf");
        assert_eq!(v["screens"]["navigation"], serde_json::json!(["Shelf"]));
        assert_eq!(v["screens"]["libraryKinds"], serde_json::json!(["games"]));
        assert_eq!(v["adds"], serde_json::json!({"routes": 1, "views": ["play"], "settings": ["General"], "data": true}));
        assert!(doc["modules"][0]["versions"][1].get("screens").is_none(), "nothing to say");
        assert_eq!(doc["modules"][0]["versions"][1]["version"], "1.0.0");
        assert_eq!((&v["channel"], &v["data"]), (&"stable".into(), &serde_json::json!({"format": 1, "migratesFrom": 1})));
        assert!(doc["modules"][0]["versions"][1].get("data").is_none() && v.get("line").is_none());
        witty_hostkit::catalog::parse_catalog(&std::fs::read(&file).unwrap()).unwrap();
    }

    #[test]
    fn a_catalogue_has_one_order_whatever_was_added_first() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let want = [
            "1.10.0-beta",
            "1.2.0",
            "1.2.0-alpha",
            "2026.12.22-testing.10",
            "2026.12.22-testing.9",
            "2026.12.23-nightly.1",
            "2026.2.3-nightly.4",
        ];
        let all: Vec<_> = want.iter().map(|v| package(d.path(), "bee", v, None, &k)).collect();
        for turn in 0..all.len() {
            let file = d.path().join(format!("{turn}.json"));
            let mut some = all.clone();
            some.rotate_left(turn);
            some.swap(1, 4);
            let done = add(&file, &some, None, None, None).unwrap();
            assert_eq!(done.iter().filter(|a| a.channel == Channel::Nightly).count(), 2);
            let doc = read(&file);
            let vs = doc["modules"][0]["versions"].as_array().unwrap();
            assert_eq!(vs.iter().map(|v| v["version"].as_str().unwrap()).collect::<Vec<_>>(), want);
            let channels: Vec<_> = vs.iter().map(|v| v["channel"].as_str().unwrap()).collect();
            assert_eq!(channels, ["beta", "stable", "alpha", "testing", "testing", "nightly", "nightly"]);
            assert!(vs.iter().all(|v| v["line"].as_str() == v["version"].as_str().unwrap().contains("2026").then_some("0.5")));
            assert!(check(&file, None).problems.iter().all(|p| p.code == "WM6006"), "only unsigned");
        }
        // Another order is a mistake, and so is a channel that isn't the version's.
        let file = d.path().join("0.json");
        let mut doc = read(&file);
        doc["modules"][0]["versions"].as_array_mut().unwrap().swap(2, 3);
        doc["modules"][0]["versions"][0]["channel"] = "stable".into();
        std::fs::write(&file, doc.to_string()).unwrap();
        let found = check(&file, None).problems;
        assert!(found.iter().any(|p| p.message.contains("out of order")), "{found:?}");
        assert!(found.iter().any(|p| p.pointer == "/modules/0/versions/0/channel"), "{found:?}");
        // Nothing is added to a catalogue that has such an entry.
        assert_eq!(code_of(add(&file, &all[..1], None, None, None)), "WM6014");
    }

    #[test]
    fn the_steadiest_channel_speaks_for_a_module() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        // Each version has its own words, category and pictures: its number is the width.
        const KINDS: [&str; 11] =
            ["video", "music", "photos", "books", "games", "tv", "discs", "tools", "integrations", "appearance", "system"];
        let kind = |width: u32| KINDS[width as usize % KINDS.len()];
        let make = |version: &str, width: u32| {
            let category = kind(width);
            let more = format!(
                r#","name":"From {width}","summary":"Says {width}.","categories":["{category}"],"icon":"icon.svg","screenshots":["one.png","two.png"]"#
            );
            let p = package_with(d.path(), "bee", version, None, &k, &more);
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} 8"/>"#);
            add_bytes(&p, &[("icon.svg", svg.as_bytes()), ("one.png", &picture::png(width, 9)), ("two.png", &picture::png(width, 10))], &k);
            p
        };
        for (version, width, speaks) in [
            ("2026.12.22-nightly.1", 1, 1),
            ("2026.12.23-nightly.1", 2, 2),
            ("2026.12.22-nightly.2", 3, 2),
            ("2026.12.20-testing.1", 4, 4),
            ("2026.12.24-nightly.1", 5, 4),
            ("0.6.0-alpha", 6, 6),
            ("2026.12.25-testing.1", 7, 6),
            ("0.4.0-beta", 8, 8),
            ("0.7.0-alpha", 9, 8),
            ("2026.12.25-nightly.1", 10, 8),
            ("0.3.0", 11, 11),
            ("0.8.0-beta", 12, 11),
            ("2026.12.26-nightly.1", 13, 11),
            ("0.2.0", 14, 11),
            ("0.3.1", 15, 15),
        ] {
            add(&file, &[make(version, width)], None, None, None).unwrap();
            let m = &read(&file)["modules"][0];
            assert_eq!((&m["name"], &m["summary"]), (&format!("From {speaks}").into(), &format!("Says {speaks}.").into()), "{version}");
            assert_eq!(m["categories"], serde_json::json!([kind(speaks)]), "{version}");
            assert_eq!((&m["icon"]["width"], &m["icon"]["type"]), (&speaks.into(), &"image/svg+xml".into()), "{version}");
            let shots = m["screenshots"].as_array().unwrap();
            assert_eq!(shots.iter().map(|s| s["width"].as_u64().unwrap()).collect::<Vec<_>>(), [u64::from(speaks); 2], "{version}");
            // Every picture is there, and is what the entry says.
            for p in shots.iter().chain([&m["icon"]]) {
                let bytes = std::fs::read(d.path().join(p["url"].as_str().unwrap())).unwrap();
                assert_eq!(p["sha256"].as_str().unwrap(), pack::hex(&sha2::Sha256::digest(&bytes)));
                assert_eq!(p["size"].as_u64().unwrap(), bytes.len() as u64);
            }
        }
        // A picture no store can show isn't listed, and nothing is changed.
        let before = std::fs::read(&file).unwrap();
        let p = make("0.3.2", 16);
        add_bytes(&p, &[("one.png", b"GIF89a")], &k);
        assert_eq!(code_of(add(&file, &[p], None, None, None)), "WM6020");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    fn add_files(package: &Path, more: &[(&str, &str)], key: &Path) {
        add_bytes(package, &more.iter().map(|(n, t)| (*n, t.as_bytes())).collect::<Vec<_>>(), key);
    }

    /// Puts more files in a package that `package_with` made, and signs it again.
    fn add_bytes(package: &Path, more: &[(&str, &[u8])], key: &Path) {
        let mut z = zip::ZipArchive::new(std::fs::File::open(package).unwrap()).unwrap();
        let mut files = pack::Files::new();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            if !name.starts_with("META-INF/") {
                let mut b = vec![];
                std::io::Read::read_to_end(&mut f, &mut b).unwrap();
                files.insert(name, b);
            }
        }
        files.extend(more.iter().map(|(n, b)| ((*n).to_owned(), b.to_vec())));
        let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", pack::hex(&sha2::Sha256::digest(b)))).collect();
        files.insert(pack::DIGESTS.into(), digests.into_bytes());
        pack::write(package, &files).unwrap();
        pack::sign(package, key).unwrap();
    }

    #[test]
    fn a_module_stays_with_its_publisher_and_a_refused_package_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let (other, _) = key(d.path(), "b.key");
        let file = d.path().join("catalog.json");
        add(&file, &[package(d.path(), "bee", "1.0.0", None, &k)], None, None, None).unwrap();
        let before = std::fs::read(&file).unwrap();
        let theirs = package(d.path(), "bee", "1.0.1", None, &other);
        let good = package(d.path(), "zed", "1.0.0", None, &other);
        // Even one that comes with a package that would be fine.
        assert_eq!(code_of(add(&file, &[good.clone(), theirs], None, None, None)), "WM6020");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        // Another module is another publisher's.
        add(&file, &[good], None, None, None).unwrap();
        // A package that was changed isn't whole.
        let broken = package(d.path(), "bee", "1.0.2", None, &k);
        let bytes = std::fs::read(&broken).unwrap();
        std::fs::write(&broken, &bytes[..bytes.len() / 2]).unwrap();
        assert_eq!(code_of(add(&file, &[broken], None, None, None)), "WM6005");
        assert_eq!(code_of(add(&file, &[d.path().join("none.wmod")], None, None, None)), "WM6005");
        // The same version for every platform and for one can't both be listed.
        let mixed = package(d.path(), "bee", "1.0.0", Some("linux-x64"), &k);
        assert_eq!(code_of(add(&file, &[mixed], None, None, None)), "WM6020");
    }

    #[test]
    fn a_catalogue_is_signed_and_checked() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let (store, store_public) = key(d.path(), "store.key");
        let file = d.path().join("catalog.json");
        add(
            &file,
            &[package(d.path(), "bee", "1.0.0", None, &k), package(d.path(), "ant", "2.0.0", Some("linux-x64"), &k)],
            None,
            None,
            None,
        )
        .unwrap();
        let c = check(&file, None);
        assert_eq!((c.modules, c.versions), (2, 2));
        assert_eq!(sign(&file, &store).unwrap(), store_public);
        let c = check(&file, Some(&store_public));
        assert_eq!((c.problems.len(), c.public.as_deref()), (0, Some(store_public.as_str())), "{:?}", c.problems);
        // Without a key it is checked for its own sake: a signature that is good.
        assert!(check(&file, None).problems.is_empty());
        let wrong = check(&file, Some(&key(d.path(), "c.key").1));
        assert_eq!(wrong.problems[0].code, "WM6006");

        // A catalogue that was changed afterwards no longer matches its signature.
        let good = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, good.replace("\"size\"", "\"size\" ")).unwrap();
        assert_eq!(check(&file, None).problems[0].code, "WM6006");
        std::fs::write(&file, &good).unwrap();
        std::fs::remove_file(pack::sig_file(&file)).unwrap();
        assert_eq!(check(&file, None).problems[0].code, "WM6006");
        std::fs::write(d.path().join("nothing.json"), "").unwrap();
        assert_eq!(check(&d.path().join("none.json"), None).problems[0].code, "WM6008");
    }

    #[test]
    fn every_problem_of_a_catalogue_is_reported_and_none_is_signed() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let (store, _) = key(d.path(), "store.key");
        let file = d.path().join("catalog.json");
        add(
            &file,
            &[
                package(d.path(), "ant", "2.0.0", None, &k),
                package(d.path(), "bee", "1.0.0", None, &k),
                package(d.path(), "bee", "1.1.0", None, &k),
            ],
            None,
            None,
            None,
        )
        .unwrap();
        let mut doc = read(&file);
        // Modules in the wrong order, a module twice, versions oldest first, a platform twice,
        // and one value that isn't what the schema says.
        let modules = doc["modules"].as_array_mut().unwrap();
        modules.reverse();
        modules[0]["versions"].as_array_mut().unwrap().reverse();
        let twice = modules[0].clone();
        modules.push(twice);
        let pkg = modules[1]["versions"][0]["packages"][0].clone();
        modules[1]["versions"][0]["packages"].as_array_mut().unwrap().push(pkg);
        modules[1]["name"] = "".into();
        std::fs::write(&file, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let found = check(&file, None).problems;
        let text: Vec<_> = found.iter().map(|d| d.message.as_str()).collect();
        for want in ["sorted by id", "listed twice", "out of order", "two packages for any-any", "shorter than 1"] {
            assert!(text.iter().any(|t| t.contains(want)), "{want}: {text:#?}");
        }
        assert_eq!(code_of(sign(&file, &store)), "WM6014");
        assert!(!pack::sig_file(&file).exists());

        std::fs::write(&file, r#"{"format":8,"modules":[]}"#).unwrap();
        assert_eq!(check(&file, None).problems[0].code, "WM6015");
        assert_eq!(code_of(add(&file, &[], None, None, None)), "WM6015");
        std::fs::write(&file, "nonsense").unwrap();
        assert_eq!(check(&file, None).problems[0].code, "WM6014");
    }

    #[test]
    fn what_a_newer_tool_added_is_kept_and_a_folder_is_a_web_address() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let file = d.path().join("catalog.json");
        add(&file, &[package(d.path(), "bee", "1.0.0", None, &k)], None, None, None).unwrap();
        let mut doc = read(&file);
        doc["motd"] = "Hi".into();
        doc["modules"][0]["versions"][0]["yanked"] = false.into();
        std::fs::write(&file, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let done = add(&file, &[package(d.path(), "bee", "1.0.1", None, &k)], Some(d.path().to_str().unwrap()), None, None).unwrap();
        assert!(done[0].url.starts_with("file://") && done[0].url.ends_with("/bee-1.0.1-any.wmod"), "{}", done[0].url);
        let doc = read(&file);
        assert_eq!((doc["motd"].as_str(), doc["modules"][0]["versions"][1]["yanked"].as_bool()), (Some("Hi"), Some(false)));
        assert!(check(&file, None).problems.iter().all(|d| d.code == "WM6006"));
    }

    #[test]
    fn a_changelog_gives_the_section_of_a_version() {
        let md = "# Log\n\n## 0.3.0\n\nThree.\n\n- a\n\n## v0.2.0\r\n\r\nTwo.\r\n\r\n## [0.1.0] - 2026-11-01\n\nOne.\n";
        assert_eq!(changelog_for(md, "0.3.0"), "Three.\n\n- a");
        assert_eq!(changelog_for(md, "0.2.0"), "Two.");
        assert_eq!(changelog_for(md, "0.1.0"), "One.");
        assert_eq!(changelog_for(md, "0.4.0"), "");
    }
}
