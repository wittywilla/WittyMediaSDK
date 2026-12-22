// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Withdrawing a version of a module, and taking it back: editing the module's signed list of
//! withdrawn versions, which every host reads. Whoever signs it speaks for the module, so the
//! list is only ever written with its signature.

use crate::{WM6008, WM6019, pack};
use std::path::{Path, PathBuf};
use witty_diag::Diagnostic;
use witty_hostkit::withdrawals::{Entry, FILE, Severity, Withdrawals, parse_withdrawals};
use witty_manifest::release::Release;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// The most a reason may be: characters.
const REASON: usize = 500;

/// What a change made.
#[derive(Debug)]
pub struct Changed {
    /// The list as it is now.
    pub list: Withdrawals,
    /// The file of its signature.
    pub sig: PathBuf,
    /// The public key it is signed with.
    pub public: String,
}

fn wrong(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(witty_hostkit::CODES.iter().find(|c| c.code == "WM6013").expect("it is in the table"), why)]
}

/// The list in a folder, unless another is named.
pub fn list_file(dir: &Path, list: Option<&Path>) -> PathBuf {
    list.map_or_else(|| dir.join(FILE), Path::to_path_buf)
}

/// The list as it is, or a new one when the file isn't there yet. A new one is for the module the
/// folder's `witty.json` says, or the one named.
fn load(dir: &Path, list: &Path, module: Option<&str>) -> Result<(Withdrawals, bool)> {
    match std::fs::read(list) {
        Ok(b) => {
            let mut l = parse_withdrawals(&b).map_err(|mut d| {
                d.iter_mut().for_each(|d| d.file = list.display().to_string());
                d
            })?;
            if let Some(m) = module.filter(|m| *m != l.module) {
                return Err(wrong(format!("{} is the list of {}, and not of {m}", list.display(), l.module)));
            }
            l.format = witty_hostkit::withdrawals::FORMAT;
            Ok((l, true))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let id = match module {
                Some(m) => m.to_owned(),
                None => {
                    let text = std::fs::read_to_string(dir.join(witty_manifest::FILE)).map_err(|_| {
                        wrong(format!(
                            "there is no {} yet, and no {} to say which module it is for: name it with --module",
                            list.display(),
                            witty_manifest::FILE
                        ))
                    })?;
                    witty_manifest::parse(&text)?.id
                }
            };
            Ok((Withdrawals::new(id), false))
        }
        Err(e) => Err(vec![Diagnostic::new(&WM6008, format!("{}: {e}", list.display()))]),
    }
}

fn version(v: &str) -> Result<Release> {
    v.strip_prefix('v').unwrap_or(v).parse().map_err(wrong)
}

/// Whether an entry is of a version.
fn is(e: &Entry, v: &Release) -> bool {
    e.version.parse().is_ok_and(|e: Release| e == *v)
}

/// Checks a list, writes it, and signs it.
fn save(list: &Path, l: Withdrawals, key: &Path) -> Result<Changed> {
    let bytes = l.to_bytes();
    let doc: serde_json::Value = serde_json::from_slice(&bytes).expect("it is JSON");
    let found: Vec<_> =
        witty_schemas::check_withdrawals(&doc).into_iter().flat_map(|m| wrong(format!("{}: {}", m.pointer, m.message))).collect();
    if !found.is_empty() {
        return Err(found);
    }
    // The key is read first, so a wrong one changes nothing.
    let (line, public) = pack::sign_bytes(&bytes, key)?;
    pack::write_file(list, &bytes)?;
    let sig = pack::sig_file(list);
    pack::write_file(&sig, line.as_bytes())?;
    Ok(Changed { list: l, sig, public })
}

/// Withdraws a version, or changes how or why it was, and signs the list.
pub fn withdraw(dir: &Path, list: &Path, module: Option<&str>, v: &str, severity: Severity, reason: &str, key: &Path) -> Result<Changed> {
    let v = version(v)?;
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > REASON || reason.contains(['\n', '\r']) {
        return Err(wrong(format!("the reason must be one line of at most {REASON} characters, and not empty: people read it")));
    }
    let (mut l, _) = load(dir, list, module)?;
    let at = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).expect("now is a time").to_string();
    let entry = Entry { version: v.to_string(), severity, reason: reason.to_owned(), at };
    match l.withdrawn.iter_mut().find(|e| is(e, &v)) {
        Some(e) => *e = entry,
        None => l.withdrawn.push(entry),
    }
    l.withdrawn.sort_by(|a, b| match (a.version.parse::<Release>(), b.version.parse()) {
        (Ok(a), Ok(b)) => a.listed(&b),
        _ => a.version.cmp(&b.version),
    });
    save(list, l, key)
}

/// Takes a version off the list, and signs it.
pub fn restore(dir: &Path, list: &Path, module: Option<&str>, v: &str, key: &Path) -> Result<Changed> {
    let v = version(v)?;
    let (mut l, there) = load(dir, list, module)?;
    let n = l.withdrawn.len();
    l.withdrawn.retain(|e| !is(e, &v));
    if !there || l.withdrawn.len() == n {
        return Err(vec![Diagnostic::new(&WM6019, format!("{v} isn't withdrawn in {}", list.display()))]);
    }
    save(list, l, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pack::sig_file;
    use witty_hostkit::withdrawals::{read_withdrawals, withdrawn};

    fn key(d: &Path, name: &str) -> (PathBuf, String) {
        let (private, public) = pack::keygen();
        let k = d.join(name);
        std::fs::write(&k, private).unwrap();
        (k, public)
    }

    fn code<T: std::fmt::Debug>(r: Result<T>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    #[test]
    fn a_withdrawal_is_signed_and_a_restore_signs_again() {
        let d = tempfile::tempdir().unwrap();
        let (k, public) = key(d.path(), "a.key");
        let list = d.path().join("withdrawals.json");
        let read = || read_withdrawals(&std::fs::read(&list).unwrap(), &std::fs::read(sig_file(&list)).unwrap(), Some(&public)).unwrap();

        // No list and no witty.json: it can't be known whose it is.
        assert_eq!(code(withdraw(d.path(), &list, None, "1.0.0", Severity::Broken, "Bad.", &k)), "WM6013");
        let c = withdraw(d.path(), &list, Some("hello"), "1.2.0", Severity::Broken, "It loses data.", &k).unwrap();
        assert_eq!(c.public, public);
        withdraw(d.path(), &list, None, "v1.10.0", Severity::Security, "Leaks keys.", &k).unwrap();
        withdraw(d.path(), &list, None, "1.9.0-beta.1", Severity::Broken, "Crashes.", &k).unwrap();
        withdraw(d.path(), &list, None, "2026.12.22-testing.1", Severity::Broken, "Crashes.", &k).unwrap();
        let l = read();
        assert_eq!(l.module, "hello");
        // As in a catalogue: 1.10 is newer than 1.9, and dated builds come after the numbers.
        let order: Vec<_> = l.withdrawn.iter().map(|e| e.version.as_str()).collect();
        assert_eq!(order, ["1.10.0", "1.9.0-beta.1", "1.2.0", "2026.12.22-testing.1"]);
        assert!(l.withdrawn.iter().all(|e| e.at.ends_with('Z') && e.at.len() == 20), "{:?}", l.withdrawn);

        // The same version again changes its entry.
        withdraw(d.path(), &list, None, "1.2.0", Severity::Security, "Worse than we thought.", &k).unwrap();
        let l = read();
        assert_eq!(l.withdrawn.len(), 4);
        let e = withdrawn(&l, "1.2.0").unwrap();
        assert_eq!((e.severity, e.reason.as_str()), (Severity::Security, "Worse than we thought."));

        let c = restore(d.path(), &list, None, "1.2.0", &k).unwrap();
        assert_eq!(c.list.withdrawn.len(), 3);
        assert!(withdrawn(&read(), "1.2.0").is_none());
        assert_eq!(code(restore(d.path(), &list, None, "1.2.0", &k)), "WM6019");
        assert_eq!(code(restore(d.path(), &d.path().join("none.json"), Some("hello"), "1.2.0", &k)), "WM6019");
        restore(d.path(), &list, None, "2026.12.22-testing.1", &k).unwrap();
        restore(d.path(), &list, None, "1.10.0", &k).unwrap();
        restore(d.path(), &list, None, "1.9.0-beta.1", &k).unwrap();
        assert_eq!(read().withdrawn, []);
    }

    #[test]
    fn a_list_is_for_one_module_and_one_key() {
        let d = tempfile::tempdir().unwrap();
        let (k, public) = key(d.path(), "a.key");
        let (other, other_public) = key(d.path(), "b.key");
        let list = d.path().join("withdrawals.json");
        std::fs::write(
            d.path().join("witty.json"),
            r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"}"#,
        )
        .unwrap();
        withdraw(d.path(), &list, None, "1.0.0", Severity::Broken, "Bad.", &k).unwrap();
        assert_eq!(code(withdraw(d.path(), &list, Some("another"), "1.0.1", Severity::Broken, "Bad.", &k)), "WM6013");
        let bytes = std::fs::read(&list).unwrap();
        let sig = std::fs::read(sig_file(&list)).unwrap();
        assert_eq!(read_withdrawals(&bytes, &sig, Some(&other_public)).unwrap_err()[0].code, "WM6006");
        // Signing with another key replaces the signature, which then names that key.
        let c = withdraw(d.path(), &list, None, "1.0.1", Severity::Broken, "Bad.", &other).unwrap();
        assert_eq!(c.public, other_public);
        let (bytes, sig) = (std::fs::read(&list).unwrap(), std::fs::read(sig_file(&list)).unwrap());
        assert!(read_withdrawals(&bytes, &sig, Some(&other_public)).is_ok());
        assert_eq!(read_withdrawals(&bytes, &sig, Some(&public)).unwrap_err()[0].code, "WM6006");
    }

    #[test]
    fn what_is_wrong_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (k, _) = key(d.path(), "a.key");
        let list = d.path().join("withdrawals.json");
        let w = |v: &str, reason: &str, key: &Path| withdraw(d.path(), &list, Some("hello"), v, Severity::Broken, reason, key);
        assert_eq!(code(w("1.0", "Bad.", &k)), "WM6013");
        assert_eq!(code(w("1.0.0-rc.1", "Bad.", &k)), "WM6013");
        assert_eq!(code(w("1.0.0", "", &k)), "WM6013");
        assert_eq!(code(w("1.0.0", "Two\nlines.", &k)), "WM6013");
        assert_eq!(code(w("1.0.0", &"x".repeat(501), &k)), "WM6013");
        assert_eq!(code(w("1.0.0", "Bad.", &d.path().join("none.key"))), "WM6008");
        assert!(!list.exists() && !sig_file(&list).exists());
        w("1.0.0", &"x".repeat(500), &k).unwrap();
        // A list that was changed by hand to something invalid isn't signed again.
        std::fs::write(&list, r#"{"format":1,"module":"hello","withdrawn":[{"version":"1"}]}"#).unwrap();
        assert_eq!(code(w("1.0.1", "Bad.", &k)), "WM6013");
    }
}
