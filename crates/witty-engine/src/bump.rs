// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Raising a module's version, in every place it is written. Each file keeps its formatting: only
//! the version's own text changes. Nothing is written until every file could be changed.

use crate::{WM6008, WM6017};
use semver::Version;
use std::{
    ops::Range,
    path::{Path, PathBuf},
};
use witty_diag::Diagnostic;
use witty_manifest::{
    FILE,
    release::{Release, fits},
};

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// How the version is to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bump {
    /// 1.2.3 to 1.2.4.
    Patch,
    /// 1.2.3 to 1.3.0.
    Minor,
    /// 1.2.3 to 2.0.0.
    Major,
    /// This one, which must be newer.
    Exact(Version),
}

impl Bump {
    /// `patch`, `minor`, `major`, or a version.
    pub fn parse(s: &str) -> std::result::Result<Self, String> {
        match s {
            "patch" => Ok(Self::Patch),
            "minor" => Ok(Self::Minor),
            "major" => Ok(Self::Major),
            v => numbered(v.strip_prefix('v').unwrap_or(v))
                .map(Self::Exact)
                .ok_or_else(|| format!("{v:?} is neither patch, minor, major nor a version such as 1.2.3")),
        }
    }
}

/// A version that is a number. A module's source never has a date for one.
fn numbered(v: &str) -> Option<Version> {
    v.parse::<Release>().ok()?.numbered().cloned()
}

/// What a bump changed.
#[derive(Debug)]
pub struct Bumped {
    /// The version before.
    pub from: String,
    /// The version now.
    pub to: String,
    /// Every file whose version was changed.
    pub files: Vec<PathBuf>,
    /// The changelog that got an entry.
    pub changelog: Option<PathBuf>,
    /// The folders whose `witty.json` now needs this version, and what it asks for.
    pub consumers: Vec<(PathBuf, String)>,
}

fn wrong(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(&WM6017, why)]
}

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

/// The version after a bump. A pre-release keeps its label, so 0.4.0-alpha goes to 0.4.1-alpha.
pub fn next(current: &Version, by: &Bump) -> Result<Version> {
    let mut v = match by {
        Bump::Patch => Version::new(current.major, current.minor, current.patch + 1),
        Bump::Minor => Version::new(current.major, current.minor + 1, 0),
        Bump::Major => Version::new(current.major + 1, 0, 0),
        Bump::Exact(v) => Version::new(v.major, v.minor, v.patch),
    };
    v.pre = match by {
        Bump::Exact(v) => v.pre.clone(),
        _ => current.pre.clone(),
    };
    if v <= *current {
        return Err(wrong(format!(
            "{v} isn't newer than {current}. A version that was published never comes back, so a changed module gets a new number."
        )));
    }
    Ok(v)
}

/// Raises the version of the module in a folder: in `witty.json`, in every `Cargo.toml` that says
/// one, in `package.json` and `package-lock.json`, and in `Cargo.lock` for what it changed. With a
/// note, the changelog gets an entry. Each folder of `consumers` that asks for this module gets a
/// range that starts at the new version.
pub fn bump(dir: &Path, by: &Bump, note: Option<&str>, changelog: Option<&Path>, consumers: &[PathBuf]) -> Result<Bumped> {
    let manifest = witty_manifest::parse(&read(&dir.join(FILE))?).map_err(|mut d| {
        d.iter_mut().for_each(|d| d.file = FILE.into());
        d
    })?;
    let current = numbered(&manifest.version)
        .ok_or_else(|| wrong(format!("{FILE} has the version {}, and only a number can be raised", manifest.version)))?;
    let new = next(&current, by)?;
    let (from, to) = (current.to_string(), new.to_string());

    let mut edits: Vec<(PathBuf, String)> = vec![];
    let mut files = vec![];
    let mut put = |path: PathBuf, text: String, files: &mut Vec<PathBuf>| {
        files.push(path.clone());
        edits.push((path, text));
    };

    let at = dir.join(FILE);
    let text = set_json(&read(&at)?, &["version"], &to).ok_or_else(|| wrong(format!("{FILE} has no version to change")))?;
    put(at, text, &mut files);
    for (name, paths) in
        [("package.json", &[&["version"][..]][..]), ("package-lock.json", &[&["version"][..], &["packages", "", "version"][..]][..])]
    {
        let at = dir.join(name);
        if let Ok(mut text) = std::fs::read_to_string(&at) {
            let mut changed = false;
            for path in paths {
                if let Some(t) = set_json(&text, path, &to) {
                    (text, changed) = (t, true);
                }
            }
            if changed {
                put(at, text, &mut files);
            }
        }
    }
    let mut was = vec![];
    for name in witty_manifest::files(dir, "**/Cargo.toml") {
        let at = dir.join(&name);
        let (text, old) = set_cargo(&read(&at)?, &to);
        if !old.is_empty() {
            was.extend(old);
            put(at, text, &mut files);
        }
    }
    if let Some(text) = std::fs::read_to_string(dir.join("Cargo.lock")).ok().and_then(|lock| set_lock(&lock, &was, &to)) {
        put(dir.join("Cargo.lock"), text, &mut files);
    }

    let mut done_changelog = None;
    if let Some(note) = note {
        let at = changelog.map(Path::to_path_buf).unwrap_or_else(|| dir.join("CHANGELOG.md"));
        let text = std::fs::read_to_string(&at).map_err(|e| {
            let why = format!("{}: {e}. A note goes in a changelog: name one with --changelog", at.display());
            wrong(why)
        })?;
        let today = jiff::ZonedDateTime::now().date().to_string();
        put(at.clone(), add_changelog(&text, &to, note.trim(), &today), &mut vec![]);
        done_changelog = Some(at);
    }

    let mut asked = vec![];
    for c in consumers {
        let at = c.join(FILE);
        let text = read(&at)?;
        let id = &manifest.id;
        let range = serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| wrong(format!("{}: {e}", at.display())))?
            .pointer(&format!("/requires/{id}"))
            .and_then(|v| v.as_str().map(str::to_owned));
        let Some(range) = range else {
            return Err(wrong(format!("{} doesn't ask for {id} in requires, so there is no range to raise", at.display())));
        };
        let raised = raise_range(&range, &to).map_err(|e| wrong(format!("{}: {e}", at.display())))?;
        let text =
            set_json(&text, &["requires", id], &raised).ok_or_else(|| wrong(format!("{}: requires.{id} can't be found", at.display())))?;
        put(at, text, &mut vec![]);
        asked.push((c.clone(), raised));
    }

    for (path, text) in &edits {
        std::fs::write(path, text).map_err(io(path))?;
    }
    Ok(Bumped { from, to, files, changelog: done_changelog, consumers: asked })
}

fn read(p: &Path) -> Result<String> {
    std::fs::read_to_string(p).map_err(io(p))
}

/// Raises the lower end of a range to a version, keeping its upper end. `^1.2.0` and `~1.2.0` have
/// an upper end that isn't written, so it is written now.
pub fn raise_range(range: &str, version: &str) -> std::result::Result<String, String> {
    let mut upper = vec![];
    for part in range.split_whitespace() {
        let from = |p: &str| Version::parse(p.trim_start_matches(['^', '~'])).map_err(|_| format!("{range:?} isn't a range"));
        if part.starts_with('<') {
            upper.push(part.to_owned());
        } else if let Some(v) = part.strip_prefix('^') {
            let v = from(v)?;
            let end = match (v.major, v.minor) {
                (0, 0) => format!("0.0.{}", v.patch + 1),
                (0, m) => format!("0.{}.0", m + 1),
                (m, _) => format!("{}.0.0", m + 1),
            };
            upper.push(format!("<{end}"));
        } else if let Some(v) = part.strip_prefix('~') {
            let v = from(v)?;
            upper.push(format!("<{}.{}.0", v.major, v.minor + 1));
        } else if !part.starts_with('>') {
            from(part)?;
        }
    }
    let out = std::iter::once(format!(">={version}")).chain(upper).collect::<Vec<_>>().join(" ");
    match fits(&out, version, None) {
        Some(true) => Ok(out),
        _ => Err(format!("{version} is beyond the upper end of {range:?}: change the range by hand")),
    }
}

/// Puts the entry for a version at the top of a changelog, below its title and what introduces it,
/// in the style of the entry that is there: its heading (`1.2.0`, `v1.2.0`, `[1.2.0] - date`) and
/// whether it lists with dashes.
pub fn add_changelog(text: &str, version: &str, note: &str, today: &str) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let start = |i: usize| lines[..i].iter().map(|l| l.len()).sum::<usize>();
    let heading = |i: usize| lines[i].strip_prefix("## ").map(str::trim);
    let unreleased = |h: &str| h.trim_matches(['[', ']']).eq_ignore_ascii_case("unreleased");
    let mut first = (0..lines.len()).find(|&i| heading(i).is_some());
    let mut at = first.map_or(text.len(), start);
    if let Some(i) = first.filter(|&i| heading(i).is_some_and(unreleased)) {
        first = (i + 1..lines.len()).find(|&j| heading(j).is_some());
        at = first.map_or(text.len(), start);
    }
    let style = first.and_then(heading).unwrap_or_default();
    let (word, rest) = style.split_once(' ').unwrap_or((style, ""));
    let date = match rest.trim_start().chars().next() {
        Some('-') => format!(" - {today}"),
        Some('(') => format!(" ({today})"),
        _ => String::new(),
    };
    let name = if word.starts_with('[') {
        format!("[{version}]")
    } else if word.starts_with('v') {
        format!("v{version}")
    } else {
        version.to_owned()
    };
    // Whether the entries list with dashes or stars, or run on as paragraphs.
    let body = first.and_then(|i| lines[i + 1..].iter().map(|l| l.trim()).find(|l| !l.is_empty())).unwrap_or_default();
    let note = match body.chars().next() {
        Some(m @ ('-' | '*')) if body[1..].starts_with(' ') => format!("{m} {note}"),
        _ => note.to_owned(),
    };
    let entry = format!("## {name}{date}{eol}{eol}{note}{eol}");
    let mut out = text[..at].to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out += eol;
    }
    if first.is_none() && !out.is_empty() && !out.ends_with(&format!("{eol}{eol}")) {
        out += eol;
    }
    out += &entry;
    if at < text.len() {
        out += eol;
    }
    out + &text[at..]
}

/// A JSON document with the string at a path replaced. The rest is as it was written.
pub fn set_json(text: &str, path: &[&str], value: &str) -> Option<String> {
    let r = Scan { s: text.as_bytes(), i: 0 }.find(path)?;
    Some(format!("{}{value}{}", &text[..r.start], &text[r.end..]))
}

/// Reads JSON as far as it takes to find one string, without making anything of the rest.
struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.space();
        (self.s.get(self.i) == Some(&c)).then(|| self.i += 1)
    }

    /// A string at the cursor: where its text is, between the quotes.
    fn string(&mut self) -> Option<Range<usize>> {
        self.eat(b'"')?;
        let from = self.i;
        while *self.s.get(self.i)? != b'"' {
            self.i += if self.s[self.i] == b'\\' { 2 } else { 1 };
        }
        self.i += 1;
        Some(from..self.i - 1)
    }

    fn skip(&mut self) -> Option<()> {
        self.space();
        match self.s.get(self.i)? {
            b'"' => {
                self.string()?;
            }
            b'{' | b'[' => {
                let mut depth = 0;
                loop {
                    match self.s.get(self.i)? {
                        b'"' => {
                            self.string()?;
                        }
                        b'{' | b'[' => (depth, self.i) = (depth + 1, self.i + 1),
                        b'}' | b']' => {
                            (depth, self.i) = (depth - 1, self.i + 1);
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => self.i += 1,
                    }
                }
            }
            _ => {
                while self.s.get(self.i).is_some_and(|c| !b",}] \t\r\n".contains(c)) {
                    self.i += 1;
                }
            }
        }
        Some(())
    }

    fn find(&mut self, path: &[&str]) -> Option<Range<usize>> {
        let Some((key, rest)) = path.split_first() else {
            return self.string();
        };
        self.eat(b'{')?;
        loop {
            let k = self.string()?;
            self.eat(b':')?;
            if &self.s[k] == key.as_bytes() {
                return self.find(rest);
            }
            self.skip()?;
            self.eat(b',')?;
        }
    }
}

/// A `Cargo.toml` with its version replaced, where it says one: the package's own, or a
/// workspace's for the packages that share it. Gives the versions that were there.
fn set_cargo(text: &str, version: &str) -> (String, Vec<String>) {
    let (mut out, mut old, mut table, mut done) = (String::new(), vec![], String::new(), false);
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        if t.starts_with('[') {
            table = t.split('#').next().unwrap_or(t).trim().to_owned();
            done = false;
        }
        let mut line = line.to_owned();
        let ours = !done && (table == "[package]" || table == "[workspace.package]");
        let value = t.strip_prefix("version").map(str::trim_start).and_then(|r| r.strip_prefix('=')).map(str::trim_start);
        if let (true, Some(v)) = (ours, value)
            && let Some(end) = v.strip_prefix('"').and_then(|r| r.find('"'))
        {
            old.push(v[1..=end].to_owned());
            let quote = line.find(&format!("\"{}\"", &v[1..=end])).unwrap_or(0);
            line = format!("{}\"{version}\"{}", &line[..quote], &line[quote + end + 2..]);
            done = true;
        }
        out += &line;
    }
    (out, old)
}

/// A `Cargo.lock` with the version of the packages of this folder, which have no source, replaced.
fn set_lock(text: &str, old: &[String], version: &str) -> Option<String> {
    let (mut out, mut block, mut changed) = (String::new(), vec![], false);
    let flush = |block: &mut Vec<&str>, out: &mut String, changed: &mut bool| {
        let local = !block.iter().any(|l| l.starts_with("source"));
        for l in block.drain(..) {
            let v = l.strip_prefix("version = \"").and_then(|r| r.trim_end().strip_suffix('"'));
            match v {
                Some(v) if local && old.iter().any(|o| o == v) => {
                    *out += &format!("version = \"{version}\"{}", &l[l.trim_end().len()..]);
                    *changed = true;
                }
                _ => *out += l,
            }
        }
    };
    for line in text.split_inclusive('\n') {
        if line.starts_with('[') {
            flush(&mut block, &mut out, &mut changed);
        }
        block.push(line);
    }
    flush(&mut block, &mut out, &mut changed);
    changed.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn a_pre_release_keeps_its_label() {
        for (now, by, want) in [
            ("1.2.3", Bump::Patch, "1.2.4"),
            ("1.2.3", Bump::Minor, "1.3.0"),
            ("1.2.3", Bump::Major, "2.0.0"),
            ("0.4.0-alpha", Bump::Patch, "0.4.1-alpha"),
            ("0.4.0-alpha", Bump::Minor, "0.5.0-alpha"),
            ("0.4.0-alpha", Bump::Major, "1.0.0-alpha"),
            ("0.4.0-beta.2", Bump::Patch, "0.4.1-beta.2"),
            ("0.4.0-alpha", Bump::Exact(v("0.4.0-beta")), "0.4.0-beta"),
            ("0.4.0-alpha", Bump::Exact(v("0.4.0")), "0.4.0"),
            ("0.4.0", Bump::Exact(v("1.0.0-alpha")), "1.0.0-alpha"),
        ] {
            assert_eq!(next(&v(now), &by).unwrap(), v(want), "{now} {by:?}");
        }
    }

    #[test]
    fn a_version_never_goes_back() {
        for (now, to) in [("1.2.3", "1.2.3"), ("1.2.3", "1.2.2"), ("1.0.0", "1.0.0-beta"), ("0.4.0-beta", "0.4.0-alpha")] {
            let d = next(&v(now), &Bump::Exact(v(to))).unwrap_err();
            assert_eq!(d[0].code, "WM6017", "{now} {to}");
        }
        assert_eq!(Bump::parse("v1.2.0").unwrap(), Bump::Exact(v("1.2.0")));
        assert!(Bump::parse("big").is_err());
    }

    #[test]
    fn json_keeps_its_formatting() {
        let text = "{\n\t\"name\": \"x\",\n  \"provides\": [{\"version\" : \"9.9.9\"}],\n  \"version\" : \"1.0.0\" ,\n \"requires\":{\"a\":\">=1.0.0 <2.0.0\"}}\n";
        let out = set_json(text, &["version"], "1.0.1").unwrap();
        assert_eq!(out, text.replace("\"1.0.0\" ,", "\"1.0.1\" ,"));
        assert_eq!(set_json(text, &["requires", "a"], ">=1.1.0").unwrap(), text.replace(">=1.0.0 <2.0.0", ">=1.1.0"));
        assert_eq!(set_json(text, &["nothing"], "1"), None);
        let lock = r#"{"name":"x","version":"1.0.0","packages":{"":{"name":"x","version":"1.0.0"},"node_modules/y":{"version":"3.0.0"}}}"#;
        let out = set_json(lock, &["packages", "", "version"], "1.0.1").unwrap();
        assert_eq!(
            out,
            r#"{"name":"x","version":"1.0.0","packages":{"":{"name":"x","version":"1.0.1"},"node_modules/y":{"version":"3.0.0"}}}"#
        );
    }

    #[test]
    fn cargo_files_change_only_where_they_say_a_version() {
        let own = "# a module\n[package]\nname = \"m\"\nversion = \"0.1.0\" # now\nedition = \"2024\"\n\n[dependencies]\nserde = { version = \"1\" }\n";
        let (out, old) = set_cargo(own, "0.1.1");
        assert_eq!((out.as_str(), old), (own.replace("\"0.1.0\" # now", "\"0.1.1\" # now").as_str(), vec!["0.1.0".to_owned()]));
        let ws = "[workspace]\nmembers = [\"a\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n\n[workspace.dependencies]\nx = { version = \"2\" }\n";
        assert_eq!(set_cargo(ws, "0.2.0").0, ws.replace("0.1.0", "0.2.0"));
        let member = "[package]\nname = \"a\"\nversion.workspace = true\n";
        assert_eq!(set_cargo(member, "0.2.0"), (member.to_owned(), vec![]));
        let both = "[package]\nname = \"a\"\nversion.workspace = true\nedition.workspace = true\n";
        assert_eq!(set_cargo(both, "9.9.9").1, Vec::<String>::new());
    }

    #[test]
    fn the_lock_follows_only_what_is_local() {
        let lock = "version = 4\n\n[[package]]\nname = \"m\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"0.1.0\"\nsource = \"registry+x\"\nchecksum = \"y\"\n";
        let out = set_lock(lock, &["0.1.0".into()], "0.2.0").unwrap();
        assert_eq!(out, lock.replacen("\"0.1.0\"", "\"0.2.0\"", 1));
        assert_eq!(set_lock(lock, &["3.0.0".into()], "0.2.0"), None);
    }

    #[test]
    fn a_changelog_gets_its_entry_in_its_own_style() {
        let plain = "# Changes\n\nWhat changed.\n\n## 0.3.0\n\n- Did a thing.\n\n## 0.2.0\n\n- Old.\n";
        assert_eq!(
            add_changelog(plain, "0.3.1", "Fixed it.", "2026-12-01"),
            "# Changes\n\nWhat changed.\n\n## 0.3.1\n\n- Fixed it.\n\n## 0.3.0\n\n- Did a thing.\n\n## 0.2.0\n\n- Old.\n"
        );
        let keep = "# Changelog\n\n## [Unreleased]\n\n## [0.3.0] - 2026-11-01\n\nProse.\n";
        assert_eq!(
            add_changelog(keep, "0.4.0", "More.", "2026-12-01"),
            "# Changelog\n\n## [Unreleased]\n\n## [0.4.0] - 2026-12-01\n\nMore.\n\n## [0.3.0] - 2026-11-01\n\nProse.\n"
        );
        let tagged = "## v1.0.0\r\n\r\n* a\r\n";
        assert_eq!(add_changelog(tagged, "1.0.1", "b", "d"), "## v1.0.1\r\n\r\n* b\r\n\r\n## v1.0.0\r\n\r\n* a\r\n");
        assert_eq!(add_changelog("# Changes\n\nIntro.\n", "0.1.0", "First.", "d"), "# Changes\n\nIntro.\n\n## 0.1.0\n\nFirst.\n");
        assert_eq!(add_changelog("", "0.1.0", "First.", "d"), "## 0.1.0\n\nFirst.\n");
    }

    #[test]
    fn a_consumers_range_starts_at_the_new_version_and_ends_where_it_did() {
        for (range, want) in [
            (">=1.0.0 <2.0.0", ">=1.2.0 <2.0.0"),
            (">=1.0.0", ">=1.2.0"),
            (">1.0.0 <=1.5.0", ">=1.2.0 <=1.5.0"),
            ("^1.0.0", ">=1.2.0 <2.0.0"),
            ("1.0.0", ">=1.2.0"),
        ] {
            assert_eq!(raise_range(range, "1.2.0").unwrap(), want, "{range}");
        }
        // Past the end of the range, there is nothing to raise it to.
        assert!(raise_range("^0.1.0", "1.2.0").is_err());
        assert!(raise_range("~1.1.0", "1.2.0").is_err());
        assert_eq!(raise_range("~1.1.0", "1.1.4").unwrap(), ">=1.1.4 <1.2.0");
        assert_eq!(raise_range(">=0.4.0-alpha", "0.5.0-alpha").unwrap(), ">=0.5.0-alpha");
        assert!(raise_range("nonsense", "1.0.0").is_err());
    }

    fn module(d: &Path) {
        std::fs::write(d.join(FILE), "{\n  \"id\": \"hello\",\n  \"name\": \"H\",\n  \"version\": \"0.4.0-alpha\",\n  \"publisher\": \"someone\",\n  \"license\": \"MIT\",\n  \"status\": \"stable\",\n  \"api\": \"7\",\n  \"server\": \">=0.10.0-alpha\"\n}\n").unwrap();
    }

    #[test]
    fn every_file_that_says_the_version_is_changed() {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n);
        module(d.path());
        std::fs::write(at("Cargo.toml"), "[workspace]\nmembers = [\"a\"]\n[workspace.package]\nversion = \"0.4.0-alpha\"\n").unwrap();
        std::fs::create_dir(at("a")).unwrap();
        std::fs::write(at("a/Cargo.toml"), "[package]\nname = \"a\"\nversion.workspace = true\n").unwrap();
        std::fs::create_dir(at("b")).unwrap();
        std::fs::write(at("b/Cargo.toml"), "[package]\nname = \"b\"\nversion = \"0.4.0-alpha\"\n").unwrap();
        std::fs::write(at("Cargo.lock"), "[[package]]\nname = \"a\"\nversion = \"0.4.0-alpha\"\n").unwrap();
        std::fs::write(at("package.json"), "{\n \"version\": \"0.4.0-alpha\"\n}\n").unwrap();
        std::fs::write(at("package-lock.json"), "{\"version\":\"0.4.0-alpha\",\"packages\":{\"\":{\"version\":\"0.4.0-alpha\"}}}").unwrap();
        std::fs::write(at("CHANGELOG.md"), "# Log\n\n## 0.4.0-alpha\n\n- x\n").unwrap();
        let consumer = at("server");
        std::fs::create_dir(&consumer).unwrap();
        std::fs::write(consumer.join(FILE), "{\"requires\": {\"hello\": \">=0.4.0-alpha <1.0.0\", \"other\": \"^1.0.0\"}}").unwrap();

        let b = bump(d.path(), &Bump::Patch, Some("Fixed."), None, std::slice::from_ref(&consumer)).unwrap();
        assert_eq!((b.from.as_str(), b.to.as_str()), ("0.4.0-alpha", "0.4.1-alpha"));
        assert_eq!(b.consumers[0].1, ">=0.4.1-alpha <1.0.0");
        let get = |n: &str| std::fs::read_to_string(at(n)).unwrap();
        assert!(get(FILE).contains("\"version\": \"0.4.1-alpha\",\n  \"publisher\""));
        assert!(get("Cargo.toml").contains("version = \"0.4.1-alpha\""));
        assert!(get("a/Cargo.toml").contains("version.workspace = true"));
        assert!(get("b/Cargo.toml").contains("version = \"0.4.1-alpha\""));
        assert!(get("Cargo.lock").contains("0.4.1-alpha"));
        assert_eq!(get("package.json"), "{\n \"version\": \"0.4.1-alpha\"\n}\n");
        assert_eq!(get("package-lock.json").matches("0.4.1-alpha").count(), 2);
        assert!(get("CHANGELOG.md").starts_with("# Log\n\n## 0.4.1-alpha\n\n- Fixed.\n\n## 0.4.0-alpha"));
        assert_eq!(get("server/witty.json"), "{\"requires\": {\"hello\": \">=0.4.1-alpha <1.0.0\", \"other\": \"^1.0.0\"}}");

        // Going back, or to what a consumer's range excludes, changes nothing.
        let before = get(FILE);
        assert_eq!(bump(d.path(), &Bump::Exact(v("0.4.0")), None, None, &[]).unwrap_err()[0].code, "WM6017");
        assert_eq!(bump(d.path(), &Bump::Major, None, None, std::slice::from_ref(&consumer)).unwrap_err()[0].code, "WM6017");
        assert_eq!(bump(d.path(), &Bump::Patch, Some("n"), Some(&at("none.md")), &[]).unwrap_err()[0].code, "WM6017");
        assert_eq!(get(FILE), before);
    }
}
