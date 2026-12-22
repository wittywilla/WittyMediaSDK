// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The catalogue a store offers (`schemas/7/catalog.json`): the modules, their versions and where
//! to download each package. It is signed with the store's own key, and a server reads it with
//! [`read_catalog`]. Fields this version doesn't know are kept out of the way: they aren't
//! mistakes, because a newer tool may add them within a format.

use crate::{
    CODES,
    package::signed_by,
    withdrawals::{Withdrawals, withdrawn},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use witty_diag::{Code, Diagnostic, pointer};
use witty_manifest::release::{Channel, Data, Offer, Release, Server};

/// The format this reads: the module API it is for.
pub const FORMAT: u32 = 7;
/// The most a catalogue may be.
pub const LARGEST: usize = 8 << 20;
/// The catalogue's usual file name; its signature is this and `.sig`.
pub const FILE: &str = "catalog.json";
/// The platform of a package that has no programs, and so runs anywhere.
pub const ANY: &str = "any-any";

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// A package to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// `<os>-<arch>`, or [`ANY`].
    pub platform: String,
    /// Where to get it.
    pub url: String,
    /// Its size, in bytes.
    pub size: u64,
    /// The digest of the whole file, in lowercase hexadecimal.
    pub sha256: String,
    /// What a newer format adds.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An icon or a screenshot to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// Where to get it: see [`resolve`].
    pub url: String,
    /// The digest of the whole file, in lowercase hexadecimal.
    pub sha256: String,
    /// Its size, in bytes.
    pub size: u64,
    /// What it is, such as `image/png`.
    #[serde(rename = "type")]
    pub media: String,
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
    /// What a newer format adds.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The media type of an SVG, which only an icon may be.
pub const SVG: &str = "image/svg+xml";

/// A range of ports a module may bind, as the catalogue lists it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Port {
    /// `udp` or `tcp`.
    pub protocol: String,
    /// The first port.
    pub from: u32,
    /// The last port.
    pub to: u32,
}

/// One version of a module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// The version.
    pub version: String,
    /// The channel it is on, which its version says too.
    pub channel: Channel,
    /// The release a testing or nightly build leads to, as `0.5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The data it keeps, when it keeps any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Data>,
    /// The module API minor it needs, as `7` or `7.2`.
    pub api: String,
    /// The servers it runs on, as a range.
    pub server: String,
    /// `stable`, `beta`, `experimental` or `incomplete`.
    pub status: String,
    /// One line on what is missing or may break.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_note: Option<String>,
    /// What it asks for.
    pub capabilities: Vec<String>,
    /// The outside hosts its views load pictures from, sorted: shown with what it asks for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view_images: Vec<String>,
    /// What the settings are called whose address its views load pictures from too, sorted: whoever
    /// installs it chooses those hosts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view_image_settings: Vec<String>,
    /// The ports it may bind on the home network, sorted: shown with what it asks for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    /// When it was listed, as RFC 3339.
    pub published: String,
    /// What changed, as Markdown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<String>,
    /// What its screens add to the apps (`witty_screens::Summary`), when it has screens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screens: Option<Value>,
    /// What else it adds to a server, when it adds anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adds: Option<Adds>,
    /// A package for each platform, sorted by platform.
    pub packages: Vec<Package>,
    /// What a newer format adds.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What a version adds to a server besides its screens, so a store can say it before anything is
/// downloaded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Adds {
    /// How many routes of its own it answers.
    #[serde(skip_serializing_if = "is_zero")]
    pub routes: u32,
    /// Its views, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<String>,
    /// The titles of its settings pages.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<String>,
    /// It keeps data of its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub data: bool,
    /// The shared features it offers to other modules.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// The kinds of library it scans.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scans: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Version {
    /// The package for a platform such as `linux-x64`: its own, else the one for every platform.
    pub fn package(&self, platform: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.platform == platform).or_else(|| self.packages.iter().find(|p| p.platform == ANY))
    }

    /// What it is as a build on offer. `None` when its version isn't one, which reading a
    /// catalogue rules out.
    pub fn offer(&self) -> Option<Offer<'_>> {
        let release = self.version.parse().ok()?;
        Some(Offer { release, api: &self.api, server: &self.server, data: self.data, withdrawn: false })
    }

    /// Whether a server can run it.
    pub fn supports(&self, server: &Server<'_>) -> bool {
        self.offer().is_some_and(|o| o.runs_on(server).is_ok())
    }

    /// Whether this entry is of the version a manifest describes, and says of it what it says.
    pub fn matches(&self, m: &witty_manifest::Manifest) -> bool {
        let mut asked: Vec<&str> = m.permissions.iter().map(|p| p.capability.as_str()).collect();
        let mut listed: Vec<&str> = self.capabilities.iter().map(String::as_str).collect();
        asked.sort_unstable();
        listed.sort_unstable();
        (&self.version, &self.api, &self.server, &self.status) == (&m.version, &m.api, &m.server, &m.status)
            && (self.line.as_deref(), self.data) == (m.said_line(), m.keeps())
            && asked == listed
    }
}

/// A module, and its versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    /// Its id.
    pub id: String,
    /// The name people see.
    pub name: String,
    /// What it does, in a line.
    pub summary: String,
    /// The public key that signs its packages.
    pub publisher: String,
    /// Where its releases are, as `owner/name`.
    pub repo: String,
    /// Where to look for it in a store.
    pub categories: Vec<String>,
    /// Its icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Picture>,
    /// Pictures of it, in the order to show them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<Picture>,
    /// Its versions, in the order of [`Release::listed`].
    pub versions: Vec<Version>,
    /// The address of its signed list of withdrawn versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<String>,
    /// What a newer format adds.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Module {
    /// The entry of a version.
    pub fn find(&self, version: &str) -> Option<&Version> {
        self.versions.iter().find(|v| v.version == version)
    }

    /// Its builds that have a package for a platform, for [`change`](witty_manifest::release::change)
    /// and [`update`](witty_manifest::release::update) to choose from. Those on its publisher's list
    /// are marked as withdrawn; a list of another module says nothing about it.
    pub fn offers(&self, platform: &str, list: Option<&Withdrawals>) -> Vec<Offer<'_>> {
        let list = list.filter(|l| l.module == self.id);
        let mine = self.versions.iter().filter(|v| v.package(platform).is_some());
        mine.filter_map(|v| Some(Offer { withdrawn: list.is_some_and(|l| withdrawn(l, &v.version).is_some()), ..v.offer()? })).collect()
    }
}

/// A catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    /// [`FORMAT`].
    pub format: u32,
    /// The modules, sorted by id.
    pub modules: Vec<Module>,
    /// What a newer format adds.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn code(c: &str) -> &'static Code {
    CODES.iter().find(|k| k.code == c).expect("it is in the table")
}

fn problem(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(code("WM6014"), why)]
}

impl Catalog {
    /// A catalogue with nothing in it.
    pub fn new() -> Self {
        Self { format: FORMAT, modules: vec![], extra: Map::new() }
    }

    /// The entry of a module.
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|m| m.id == id)
    }

    /// As the file is written: indented, and ending with a line break. Sign these bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut text = serde_json::to_string_pretty(self).expect("it is JSON");
        text.push('\n');
        text.into_bytes()
    }
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

/// The longest address a store's catalogue may point at.
pub const LONGEST_URL: usize = 2048;

/// Whether a store's catalogue may point at this: an `https` address, or a path below the folder
/// the catalogue is in.
pub fn valid_url(s: &str) -> bool {
    if s.is_empty() || s.len() > LONGEST_URL || s.contains(|c: char| c == '\\' || c == ' ' || c == '#' || c.is_control()) {
        return false;
    }
    if let Some(rest) = s.strip_prefix("https://") {
        let host = rest.split(['/', '?']).next().unwrap_or_default();
        return !host.is_empty() && !host.contains('@');
    }
    // A path: no scheme, no query, and nothing that leaves the folder, however it is written.
    let dots = s.to_ascii_lowercase().replace("%2e", ".").replace("%2f", "/").replace("%5c", "/");
    !s.contains([':', '?']) && dots.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Turns what a catalogue says into an address, given where the catalogue itself came from.
/// `None` when [`valid_url`] refuses it.
pub fn resolve(catalog: &str, reference: &str) -> Option<String> {
    if !valid_url(reference) {
        return None;
    }
    if reference.starts_with("https://") {
        return Some(reference.into());
    }
    let base = catalog.split(['?', '#']).next().unwrap_or_default();
    let after = base.find("://")? + 3;
    // The catalogue's folder: everything up to the last slash, or the host when there is no path.
    let folder = match base[after..].rfind('/') {
        Some(i) => &base[..=after + i],
        None => return Some(format!("{base}/{reference}")),
    };
    Some(format!("{folder}{reference}"))
}

/// What the format of a document is, when it says one.
pub fn format_of(doc: &Value) -> Option<u64> {
    doc["format"].as_u64()
}

/// What is wrong in a catalogue that its schema can't say: a version that isn't one, a channel that
/// isn't the version's, a line that is missing or out of place, data from a later format, and a
/// picture that is somewhere it may not be, or an SVG where it can't be.
pub fn disagreements(doc: &Value) -> Vec<Diagnostic> {
    let mut found = vec![];
    let mut wrong = |at: String, why: String| found.push(Diagnostic::new(code("WM6014"), why).at(FILE, at));
    for (i, m) in doc["modules"].as_array().into_iter().flatten().enumerate() {
        for (j, v) in m["versions"].as_array().into_iter().flatten().enumerate() {
            let at = |field: &str| pointer!["modules", i, "versions", j, field];
            let release: Release = match v["version"].as_str().unwrap_or_default().parse() {
                Ok(r) => r,
                Err(why) => {
                    wrong(at("version"), why);
                    continue;
                }
            };
            if let Some(said) = v["channel"].as_str().filter(|c| *c != release.channel().as_str()) {
                wrong(at("channel"), format!("{release} is on {}, and this says {said}", release.channel()));
            }
            if let Err(why) = release.line(v["line"].as_str()) {
                wrong(at("line"), why);
            }
            if v["data"]["migratesFrom"].as_u64() > v["data"]["format"].as_u64() {
                wrong(at("data"), format!("{release} brings up data from a later format than it keeps"));
            }
        }
        let shots =
            m["screenshots"].as_array().into_iter().flatten().enumerate().map(|(j, p)| (pointer!["modules", i, "screenshots", j], p));
        for (at, p) in shots.clone().chain(m.get("icon").map(|p| (pointer!["modules", i, "icon"], p))) {
            if p["url"].as_str().is_some_and(|u| !valid_url(u)) {
                wrong(format!("{at}/url"), "a picture is at an https address, or in the catalogue's own folder".into());
            }
        }
        for (at, _) in shots.filter(|(_, p)| p["type"] == SVG) {
            wrong(format!("{at}/type"), "a screenshot is a PNG, JPEG or WebP".into());
        }
    }
    found
}

/// Reads a catalogue and checks it against its schema, without checking who signed it: for a tool
/// that edits one. A newer format is refused, and fields it doesn't know are kept.
pub fn parse_catalog(bytes: &[u8]) -> Result<Catalog> {
    if bytes.len() > LARGEST {
        return Err(problem(format!("it is {} bytes, and a catalogue may be {LARGEST}", bytes.len())));
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|e| problem(format!("it can't be read: {e}")))?;
    match format_of(&doc) {
        Some(f) if f > u64::from(FORMAT) => {
            return Err(vec![Diagnostic::new(code("WM6015"), format!("it is format {f}, and this reads format {FORMAT}"))]);
        }
        Some(f) if f < u64::from(FORMAT) => return Err(problem(format!("it is format {f}, and this reads format {FORMAT}"))),
        _ => {}
    }
    let mut wrong: Vec<_> =
        witty_schemas::check_catalog(&doc).into_iter().map(|m| Diagnostic::new(code("WM6014"), m.message).at(FILE, m.pointer)).collect();
    if wrong.is_empty() {
        wrong = disagreements(&doc);
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    serde_json::from_value(doc).map_err(|e| problem(e.to_string()))
}

/// Reads a catalogue a server can use: signed over its exact bytes by one of the keys the server
/// trusts for the store (none, and nothing is trusted), of a format this reads, and made as the
/// schema says. Fields it doesn't know are ignored.
pub fn read_catalog(bytes: &[u8], sig: &[u8], keys: &[&str]) -> Result<Catalog> {
    let bad = |why: String| vec![Diagnostic::new(code("WM6006"), format!("the catalogue: {why}")).at(FILE, "")];
    let by = signed_by(bytes, sig, None).map_err(bad)?;
    if !keys.contains(&by.as_str()) {
        return Err(bad(format!("it is signed with {by}, which isn't a key this store is known by")));
    }
    parse_catalog(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::prelude::{BASE64_STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};

    fn key(n: u8) -> (SigningKey, String) {
        let k = SigningKey::from_bytes(&[n; 32]);
        let public = format!("ed25519:{}", BASE64_STANDARD.encode(k.verifying_key().as_bytes()));
        (k, public)
    }

    fn sign(k: &(SigningKey, String), bytes: &[u8]) -> Vec<u8> {
        format!("{} {}\n", k.1, BASE64_STANDARD.encode(k.0.sign(bytes).to_bytes())).into_bytes()
    }

    fn catalog() -> Catalog {
        let package = Package {
            platform: "linux-x64".into(),
            url: "https://example.com/a.wmod".into(),
            size: 5,
            sha256: "b".repeat(64),
            extra: Map::new(),
        };
        let version = Version {
            version: "1.0.0".into(),
            channel: Channel::Stable,
            line: None,
            data: Some(Data { format: 2, migrates_from: 1 }),
            api: "7".into(),
            server: ">=0.10.0-alpha".into(),
            status: "stable".into(),
            status_note: None,
            capabilities: vec!["network".into()],
            view_images: vec!["https://tiles.example.org".into()],
            view_image_settings: vec!["Map tiles".into()],
            ports: vec![Port { protocol: "udp".into(), from: 47998, to: 48000 }],
            published: "2026-12-01T10:00:00Z".into(),
            changelog: Some("- First.".into()),
            screens: Some(serde_json::json!({"navigation": ["Play"], "settings": true})),
            adds: Some(Adds { routes: 2, data: true, ..Default::default() }),
            packages: vec![package],
            extra: Map::new(),
        };
        let module = Module {
            id: "hello".into(),
            name: "Hello".into(),
            summary: "Says hi.".into(),
            publisher: key(9).1,
            repo: "someone/hello".into(),
            categories: vec!["tools".into()],
            icon: Some(picture("images/icon.svg", SVG)),
            screenshots: vec![picture("https://example.com/one.webp", "image/webp")],
            versions: vec![version],
            withdrawn: Some("https://example.com/withdrawals.json".into()),
            extra: Map::new(),
        };
        Catalog { format: FORMAT, modules: vec![module], extra: Map::new() }
    }

    fn picture(url: &str, media: &str) -> Picture {
        Picture { url: url.into(), sha256: "c".repeat(64), size: 9, media: media.into(), width: 4, height: 3, extra: Map::new() }
    }

    fn code_of(r: Result<Catalog>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    #[test]
    fn a_signed_catalogue_is_read_by_the_key_of_its_store() {
        let store = key(1);
        let bytes = catalog().to_bytes();
        let sig = sign(&store, &bytes);
        assert_eq!(read_catalog(&bytes, &sig, &[&store.1]).unwrap(), catalog());
        // A store may have changed its key: any of the keys it is known by.
        assert!(read_catalog(&bytes, &sig, &[&key(2).1, &store.1]).is_ok());
        // Nobody is trusted without a key, and a key that isn't the store's isn't either.
        assert_eq!(code_of(read_catalog(&bytes, &sig, &[])), "WM6006");
        assert_eq!(code_of(read_catalog(&bytes, &sig, &[&key(2).1])), "WM6006");
        assert_eq!(code_of(read_catalog(&bytes, b"", &[&store.1])), "WM6006");
        // Signed by another key: good in itself, and still not the store's.
        let other = sign(&key(2), &bytes);
        assert_eq!(code_of(read_catalog(&bytes, &other, &[&store.1])), "WM6006");
    }

    #[test]
    fn a_catalogue_points_at_https_or_inside_its_own_folder() {
        for good in ["https://example.com/a.wmod", "https://example.com/a.wmod?x=1", "a.wmod", "pkg/a-1.0.0.wmod", "a..b.wmod"] {
            assert!(valid_url(good), "{good}");
        }
        for bad in [
            "",
            "http://example.com/a",
            "file:///tmp/a",
            "https://",
            "https://u:p@example.com/a",
            "/abs",
            "../a",
            "a/../b",
            "./a",
            "a//b",
            "a?x",
            "a#x",
            "a b",
            "a\\b",
            "%2e%2e/a",
            "a%2f..",
            "//host/a",
            "javascript:1",
            "https://example.com/#x",
        ] {
            assert!(!valid_url(bad), "{bad}");
        }
        assert!(!valid_url(&format!("https://example.com/{}", "a".repeat(LONGEST_URL))));
        let at = "https://example.com/store/catalog.json?v=2";
        assert_eq!(resolve(at, "pkg/a.wmod").as_deref(), Some("https://example.com/store/pkg/a.wmod"));
        assert_eq!(resolve("https://example.com", "a.wmod").as_deref(), Some("https://example.com/a.wmod"));
        assert_eq!(resolve(at, "https://example.org/a").as_deref(), Some("https://example.org/a"));
        assert_eq!(resolve(at, "../a"), None);
    }

    #[test]
    fn a_module_and_its_versions_and_packages_are_found() {
        let c = catalog();
        let m = c.module("hello").unwrap();
        assert!(c.module("nope").is_none() && m.find("2.0.0").is_none());
        let v = m.find("1.0.0").unwrap();
        assert_eq!(v.package("linux-x64").unwrap().size, 5);
        assert!(v.package("windows-x64").is_none());
        let mut any = v.clone();
        any.packages[0].platform = ANY.into();
        assert!(any.package("windows-x64").is_some());
        let runs = |version, line, api| v.supports(&Server { version, line, api });
        assert!(runs("0.10.1-alpha", None, "7.2") && runs("2026.12.22-testing.1", Some("0.10"), "7.2"));
        assert!(!runs("0.9.5", None, "7.2") && !runs("0.10.1", None, "6") && !runs("2026.12.22-testing.1", Some("0.9"), "7.2"));
        let manifest = witty_manifest::parse(
            r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7",
            "server":">=0.10.0-alpha","data":{"format":2,"migrations":"main"},"permissions":[{"capability":"network","why":"Reads the weather.","hosts":["a.example.com"]}]}"#,
        )
        .unwrap();
        assert!(v.matches(&manifest));
        let mut other = manifest.clone();
        other.permissions.clear();
        assert!(!v.matches(&other));
        other = manifest.clone();
        other.data = None;
        assert!(!v.matches(&other));
    }

    #[test]
    fn a_module_offers_what_has_a_package_for_the_platform() {
        let mut c = catalog();
        let m = &mut c.modules[0];
        let mut day = m.versions[0].clone();
        (day.version, day.channel, day.line) = ("2026.12.22-testing.1".into(), Channel::Testing, Some("0.5".into()));
        day.packages[0].platform = ANY.into();
        m.versions.push(day);
        let shown =
            |list: Option<&Withdrawals>, p| m.offers(p, list).iter().map(|o| format!("{} {}", o.release, o.withdrawn)).collect::<Vec<_>>();
        assert_eq!(shown(None, "linux-x64"), ["1.0.0 false", "2026.12.22-testing.1 false"]);
        assert_eq!(shown(None, "macos-x64"), ["2026.12.22-testing.1 false"]);
        let mut list = Withdrawals::new("hello");
        list.withdrawn.push(crate::withdrawals::Entry {
            version: "2026.12.22-testing.1".into(),
            severity: crate::withdrawals::Severity::Broken,
            reason: "It is bad.".into(),
            at: "2026-12-22T10:00:00Z".into(),
        });
        assert_eq!(shown(Some(&list), "macos-x64"), ["2026.12.22-testing.1 true"]);
        list.module = "other".into();
        assert_eq!(shown(Some(&list), "macos-x64"), ["2026.12.22-testing.1 false"]);
    }

    #[test]
    fn an_entry_that_disagrees_with_its_version_is_refused() {
        let store = key(1);
        let wrong = |change: &dyn Fn(&mut Value)| {
            let mut doc: Value = serde_json::from_slice(&catalog().to_bytes()).unwrap();
            change(&mut doc["modules"][0]);
            let bytes = serde_json::to_vec(&doc).unwrap();
            let e = read_catalog(&bytes, &sign(&store, &bytes), &[&store.1]).err().unwrap_or_default();
            assert!(e.iter().all(|d| d.code == "WM6014"), "{e:?}");
            e.into_iter().map(|d| d.pointer.replace("/modules/0/", "")).collect::<Vec<_>>()
        };
        let dated = |v: &mut Value| {
            v["version"] = "2026.12.22-nightly.1".into();
            v["channel"] = "nightly".into();
            v["line"] = "0.5".into();
        };
        assert!(wrong(&|_| ()).is_empty());
        assert!(wrong(&|m| dated(&mut m["versions"][0])).is_empty());
        assert_eq!(wrong(&|m| m["versions"][0]["channel"] = "beta".into()), ["versions/0/channel"]);
        assert_eq!(wrong(&|m| m["versions"][0]["line"] = "1.0".into()), ["versions/0/line"]);
        assert_eq!(wrong(&|m| m["versions"][0]["data"]["migratesFrom"] = 3.into()), ["versions/0/data"]);
        assert_eq!(wrong(&|m| m["versions"][0]["version"] = "2026.2.30-testing.1".into()), ["versions/0/version"]);
        let testing = |m: &mut Value| {
            dated(&mut m["versions"][0]);
            m["versions"][0]["channel"] = "testing".into();
        };
        assert_eq!(wrong(&testing), ["versions/0/channel"]);
        let no_line = |m: &mut Value| {
            dated(&mut m["versions"][0]);
            m["versions"][0].as_object_mut().unwrap().remove("line");
        };
        assert_eq!(wrong(&no_line), ["versions/0/line"]);
        assert_eq!(wrong(&|m| m["icon"]["url"] = "../a.png".into()), ["icon/url"]);
        assert_eq!(wrong(&|m| m["screenshots"][0]["url"] = "http://example.com/a.png".into()), ["screenshots/0/url"]);
        assert_eq!(wrong(&|m| m["screenshots"][0]["type"] = SVG.into()), ["screenshots/0/type"]);
    }

    #[test]
    fn a_catalogue_that_was_changed_is_refused() {
        let store = key(1);
        let bytes = catalog().to_bytes();
        let sig = sign(&store, &bytes);
        let text = String::from_utf8(bytes).unwrap();
        for changed in [
            text.replace("\"size\": 5", "\"size\": 6"),
            text.replace("https://example.com/a.wmod", "https://example.org/a.wmod"),
            format!("{text} "),
            text.replace("1.0.0", "1.0.1"),
        ] {
            assert_eq!(code_of(read_catalog(changed.as_bytes(), &sig, &[&store.1])), "WM6006", "{changed}");
        }
    }

    #[test]
    fn a_newer_format_is_refused_with_its_own_code_and_unknown_fields_are_not_mistakes() {
        let store = key(1);
        let read = |doc: &Value| {
            let bytes = serde_json::to_vec(doc).unwrap();
            read_catalog(&bytes, &sign(&store, &bytes), &[&store.1])
        };
        let mut doc: Value = serde_json::from_slice(&catalog().to_bytes()).unwrap();
        doc["format"] = 8.into();
        let e = read(&doc).unwrap_err();
        assert_eq!(e[0].code, "WM6015");
        assert!(e[0].message.contains("format 8"), "{e:?}");
        doc["format"] = 6.into();
        assert_eq!(code_of(read(&doc)), "WM6014");

        doc["format"] = 7.into();
        doc["motd"] = "Welcome".into();
        doc["modules"][0]["rating"] = 5.into();
        doc["modules"][0]["versions"][0]["yanked"] = false.into();
        doc["modules"][0]["versions"][0]["packages"][0]["mirrors"] = serde_json::json!(["https://example.net/a.wmod"]);
        let c = read(&doc).unwrap();
        assert_eq!(c.modules[0].id, "hello");
        assert_eq!(c.extra["motd"], "Welcome");
        // They survive being written again, for a tool that edits the catalogue.
        let back: Value = serde_json::from_slice(&c.to_bytes()).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn a_catalogue_that_is_signed_and_wrong_says_what() {
        let store = key(1);
        let read = |doc: &Value| {
            let bytes = serde_json::to_vec(doc).unwrap();
            read_catalog(&bytes, &sign(&store, &bytes), &[&store.1])
        };
        let mut doc: Value = serde_json::from_slice(&catalog().to_bytes()).unwrap();
        doc["modules"][0]["versions"][0]["packages"][0]["sha256"] = "xyz".into();
        doc["modules"][0].as_object_mut().unwrap().remove("repo");
        let e = read(&doc).unwrap_err();
        assert!(e.iter().all(|d| d.code == "WM6014") && e.len() == 2, "{e:?}");
        assert!(e.iter().any(|d| d.pointer == "/modules/0/versions/0/packages/0/sha256"));
        let big = vec![b' '; LARGEST + 1];
        assert_eq!(code_of(read_catalog(&big, &sign(&store, &big), &[&store.1])), "WM6014");
    }
}
