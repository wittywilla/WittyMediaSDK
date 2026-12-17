// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether a module changed since it was released, and still has the version it was released as.
//! A tag never moves, so a changed module has to get a new number before it is tagged again. The
//! `git` program is asked, so a repository is read the way the person running this sees it.

use crate::{WM6016, WM6018};
use std::{path::Path, process::Command};
use witty_diag::Diagnostic;
use witty_manifest::FILE;

/// What isn't a change to the module: its words, and how it is built and checked.
const NOT_CODE: [&str; 3] = [":(exclude)*.md", ":(exclude)docs", ":(exclude).github"];

/// What was found, when nothing is wrong.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// There is no tag for this version, so it hasn't been released.
    NotReleased(String),
    /// Nothing changed since the tag.
    Unchanged(String),
    /// Only documentation, or what builds and checks it, changed since the tag.
    OnlyDocs(String),
}

impl Found {
    /// The tag looked at: `v` and the version.
    pub fn tag(&self) -> &str {
        let (Self::NotReleased(t) | Self::Unchanged(t) | Self::OnlyDocs(t)) = self;
        t
    }

    /// What was found, as one word.
    pub fn state(&self) -> &'static str {
        match self {
            Self::NotReleased(_) => "not-released",
            Self::Unchanged(_) => "unchanged",
            Self::OnlyDocs(_) => "only-docs",
        }
    }
}

impl std::fmt::Display for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotReleased(tag) => write!(f, "{tag} hasn't been released yet, so there is nothing to compare with."),
            Self::Unchanged(tag) => write!(f, "Nothing changed since {tag}."),
            Self::OnlyDocs(tag) => write!(f, "Only documentation changed since {tag}."),
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<(bool, String), Vec<Diagnostic>> {
    let o = Command::new("git").args(args).current_dir(dir).output().map_err(|e| {
        let why = if e.kind() == std::io::ErrorKind::NotFound { "there is no git program".to_owned() } else { e.to_string() };
        vec![Diagnostic::new(&WM6018, why)]
    })?;
    Ok((o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned()))
}

/// Compares the module in a folder with the tag `v<version>` of its version. Fails with WM6016
/// when it changed since, and with WM6018 when git can't say. It counts what is in the folder now,
/// committed or not.
pub fn needs_bump(dir: &Path) -> Result<Found, Vec<Diagnostic>> {
    let text = std::fs::read_to_string(dir.join(FILE)).map_err(|e| vec![Diagnostic::new(&crate::WM6008, format!("{FILE}: {e}"))])?;
    let version = witty_manifest::parse(&text)?.version;
    let tag = format!("v{version}");
    let (inside, _) = git(dir, &["rev-parse", "--is-inside-work-tree"])?;
    if !inside {
        return Err(vec![Diagnostic::new(&WM6018, format!("{} isn't in a git repository", dir.display()))]);
    }
    let (tagged, _) = git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{tag}^{{commit}}")])?;
    if !tagged {
        return Ok(Found::NotReleased(tag));
    }
    let spec = |mut a: Vec<String>| {
        a.extend(["--".into(), ".".into()]);
        a.extend(NOT_CODE.map(String::from));
        a
    };
    let run = |a: Vec<String>| {
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let (ok, out) = git(dir, &a)?;
        if ok { Ok(out) } else { Err(vec![Diagnostic::new(&WM6018, format!("git {} failed", a.join(" ")))]) }
    };
    let changed = run(spec(["diff", "--name-only", "--relative", &tag].map(String::from).into()))?;
    let new = run(spec(["ls-files", "--others", "--exclude-standard"].map(String::from).into()))?;
    let files: Vec<&str> = changed.lines().chain(new.lines()).collect();
    if !files.is_empty() {
        let more = if files.len() > 5 { format!(" and {} more", files.len() - 5) } else { String::new() };
        let shown = files.iter().take(5).copied().collect::<Vec<_>>().join(", ");
        return Err(vec![
            Diagnostic::new(&WM6016, format!("{shown}{more} changed since {tag}, and {FILE} still says {version}"))
                .at(FILE, "/version")
                .locate(&text),
        ]);
    }
    let all = run(["diff", "--name-only", "--relative", &tag, "--", "."].map(String::from).into())?;
    Ok(if all.trim().is_empty() { Found::Unchanged(tag) } else { Found::OnlyDocs(tag) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let o = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    fn put(dir: &Path, name: &str, text: &str) {
        std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    fn code(r: Result<Found, Vec<Diagnostic>>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        run(d.path(), &["init", "-q"]);
        put(
            d.path(),
            FILE,
            r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"}"#,
        );
        put(d.path(), "src/main.rs", "fn main() {}\n");
        put(d.path(), "README.md", "# H\n");
        run(d.path(), &["add", "-A"]);
        run(d.path(), &["commit", "-q", "-m", "first"]);
        d
    }

    #[test]
    fn a_change_since_the_tag_needs_a_new_version() {
        let d = repo();
        let p = d.path();
        // Nothing is tagged yet: this is the first release.
        assert_eq!(needs_bump(p).unwrap(), Found::NotReleased("v1.0.0".into()));
        run(p, &["tag", "v1.0.0"]);
        assert_eq!(needs_bump(p).unwrap(), Found::Unchanged("v1.0.0".into()));

        // Words, and the files that build and check them, are no change.
        put(p, "README.md", "# Hello\n");
        put(p, "docs/more/guide.txt", "How.\n");
        put(p, ".github/workflows/ci.yml", "on: push\n");
        put(p, "notes/NOTES.md", "x\n");
        assert_eq!(needs_bump(p).unwrap(), Found::OnlyDocs("v1.0.0".into()));
        run(p, &["add", "-A"]);
        run(p, &["commit", "-q", "-m", "docs"]);
        assert_eq!(needs_bump(p).unwrap(), Found::OnlyDocs("v1.0.0".into()));

        // A change in code counts, committed or not, and a new file counts too.
        put(p, "src/main.rs", "fn main() { println!(); }\n");
        assert_eq!(code(needs_bump(p)), "WM6016");
        run(p, &["add", "-A"]);
        run(p, &["commit", "-q", "-m", "code"]);
        let d1 = needs_bump(p).unwrap_err();
        assert!(d1[0].message.contains("src/main.rs") && d1[0].message.contains("v1.0.0"), "{d1:?}");
        run(p, &["reset", "-q", "--hard", "v1.0.0"]);
        put(p, "src/new.rs", "\n");
        assert_eq!(code(needs_bump(p)), "WM6016");
        std::fs::remove_file(p.join("src/new.rs")).unwrap();

        // Raising the version releases a new one that has no tag yet.
        put(p, "src/main.rs", "fn main() { 1; }\n");
        let text = std::fs::read_to_string(p.join(FILE)).unwrap().replace("1.0.0", "1.0.1");
        put(p, FILE, &text);
        assert_eq!(needs_bump(p).unwrap(), Found::NotReleased("v1.0.1".into()));
    }

    #[test]
    fn what_is_no_repository_is_said() {
        let d = tempfile::tempdir().unwrap();
        put(
            d.path(),
            FILE,
            r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"}"#,
        );
        // Unless the temporary folder is itself inside a repository.
        if git(d.path(), &["rev-parse", "--is-inside-work-tree"]).unwrap().0 {
            return;
        }
        assert_eq!(code(needs_bump(d.path())), "WM6018");
        assert_eq!(code(needs_bump(&d.path().join("nothing"))), "WM6008");
    }
}
