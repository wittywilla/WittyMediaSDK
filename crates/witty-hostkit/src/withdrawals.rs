// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's signed list of withdrawn versions (`schemas/7/withdrawals.json`). A release can't be
//! taken back from everyone who has seen it, so its publisher signs a list of the versions to stop
//! offering, and a host checks it when it installs or updates.

use crate::{CODES, package::signed_by};
use serde::{Deserialize, Serialize};
use witty_diag::{Code, Diagnostic};
use witty_manifest::release::Release;

/// The list's file name, beside the module.
pub const FILE: &str = "withdrawals.json";
/// The format of the list, which a reader that doesn't know it refuses.
pub const FORMAT: u32 = 1;
/// The most of a list that is read.
const LARGEST: usize = 2 << 20;

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// How bad a withdrawn version is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Warn, and never install it on its own.
    Broken,
    /// Refuse it, and stop using it where it is in use.
    Security,
}

/// One version taken back, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The version.
    pub version: String,
    /// How bad it is.
    pub severity: Severity,
    /// Why, in one line.
    pub reason: String,
    /// When, as RFC 3339.
    pub at: String,
}

/// A module's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withdrawals {
    /// [`FORMAT`].
    pub format: u32,
    /// The module's id.
    pub module: String,
    /// The versions taken back, in the order of [`Release::listed`].
    pub withdrawn: Vec<Entry>,
}

fn code(c: &str) -> &'static Code {
    CODES.iter().find(|k| k.code == c).expect("it is in the table")
}

fn problem(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(code("WM6013"), why)]
}

/// Reads a list and checks it against its schema, without checking who signed it. A tool that
/// edits a list reads it so; a host uses [`read_withdrawals`].
pub fn parse_withdrawals(bytes: &[u8]) -> Result<Withdrawals> {
    if bytes.len() > LARGEST {
        return Err(problem("the list is larger than 2 MB"));
    }
    let doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| problem(format!("it can't be read: {e}")))?;
    if let Some(f) = doc["format"].as_u64().filter(|&f| f != u64::from(FORMAT)) {
        return Err(problem(format!("it is format {f}, and this reads format {FORMAT}")));
    }
    let wrong: Vec<_> = witty_schemas::check_withdrawals(&doc)
        .into_iter()
        .map(|m| Diagnostic::new(code("WM6013"), m.message).at(FILE, m.pointer))
        .collect();
    if !wrong.is_empty() {
        return Err(wrong);
    }
    serde_json::from_value(doc).map_err(|e| problem(e.to_string()))
}

/// Reads a list a host can trust: its signature must match its exact bytes, and be by the key when
/// one is given. Without a key, any key will do: say which one is the publisher's.
pub fn read_withdrawals(bytes: &[u8], sig: &[u8], key: Option<&str>) -> Result<Withdrawals> {
    let bad = |why: String| vec![Diagnostic::new(code("WM6006"), format!("the list of withdrawn versions: {why}")).at(FILE, "")];
    signed_by(bytes, sig, key).map_err(bad)?;
    parse_withdrawals(bytes)
}

/// The entry for a version, when it was withdrawn.
pub fn withdrawn<'a>(list: &'a Withdrawals, version: &str) -> Option<&'a Entry> {
    let want: Release = version.strip_prefix('v').unwrap_or(version).parse().ok()?;
    list.withdrawn.iter().find(|e| e.version.parse().is_ok_and(|v: Release| v == want))
}

impl Withdrawals {
    /// A list with nothing withdrawn.
    pub fn new(module: impl Into<String>) -> Self {
        Self { format: FORMAT, module: module.into(), withdrawn: vec![] }
    }

    /// The list as the file is written: indented, and ending with a line break. Sign these bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut text = serde_json::to_string_pretty(self).expect("it is JSON");
        text.push('\n');
        text.into_bytes()
    }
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

    fn sign(k: &SigningKey, public: &str, bytes: &[u8]) -> Vec<u8> {
        format!("{public} {}\n", BASE64_STANDARD.encode(k.sign(bytes).to_bytes())).into_bytes()
    }

    fn list() -> Withdrawals {
        let entry =
            |v: &str, severity| Entry { version: v.into(), severity, reason: "It is bad.".into(), at: "2026-12-01T10:00:00Z".into() };
        Withdrawals {
            format: FORMAT,
            module: "hello".into(),
            withdrawn: vec![
                entry("1.1.0-beta.2", Severity::Security),
                entry("1.0.0", Severity::Broken),
                entry("2026.12.22-testing.1", Severity::Broken),
            ],
        }
    }

    fn code(r: Result<Withdrawals>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    #[test]
    fn a_signed_list_is_read_and_looked_up() {
        let (k, public) = key(1);
        let bytes = list().to_bytes();
        let sig = sign(&k, &public, &bytes);
        let l = read_withdrawals(&bytes, &sig, None).unwrap();
        assert_eq!(l, list());
        assert_eq!(read_withdrawals(&bytes, &sig, Some(&public)).unwrap(), l);
        assert_eq!(withdrawn(&l, "1.0.0").unwrap().severity, Severity::Broken);
        assert_eq!(withdrawn(&l, "v1.1.0-beta.2").unwrap().severity, Severity::Security);
        assert!(withdrawn(&l, "2026.12.22-testing.1").is_some() && withdrawn(&l, "2026.12.22-nightly.1").is_none());
        assert!(withdrawn(&l, "1.1.0-beta").is_none() && withdrawn(&l, "2.0.0").is_none() && withdrawn(&l, "x").is_none());
        assert!(bytes.ends_with(b"}\n"));
    }

    #[test]
    fn a_list_that_isnt_what_its_publisher_signed_is_refused() {
        let (k, public) = key(1);
        let bytes = list().to_bytes();
        let sig = sign(&k, &public, &bytes);
        // Another key than the one it must be by.
        assert_eq!(code(read_withdrawals(&bytes, &sig, Some(&key(2).1))), "WM6006");
        // A list changed after it was signed, even by a space.
        let mut tampered = bytes.clone();
        tampered.insert(1, b' ');
        assert_eq!(code(read_withdrawals(&tampered, &sig, None)), "WM6006");
        let fewer = Withdrawals { withdrawn: vec![], ..list() }.to_bytes();
        assert_eq!(code(read_withdrawals(&fewer, &sig, None)), "WM6006");
        // Signed by somebody else, or not signed at all.
        let (other, other_public) = key(2);
        assert_eq!(code(read_withdrawals(&bytes, &sign(&other, &other_public, &bytes), Some(&public))), "WM6006");
        assert_eq!(code(read_withdrawals(&bytes, b"", None)), "WM6006");
        assert_eq!(code(read_withdrawals(&bytes, b"ed25519:AAAA nonsense", None)), "WM6006");
    }

    #[test]
    fn a_list_that_is_signed_and_wrong_is_refused_for_what_is_wrong() {
        let (k, public) = key(1);
        let read = |text: &str| read_withdrawals(text.as_bytes(), &sign(&k, &public, text.as_bytes()), None);
        assert_eq!(code(read("[")), "WM6013");
        assert_eq!(code(read(r#"{"format":1,"module":"hello"}"#)), "WM6013");
        let newer = read(r#"{"format":2,"module":"hello","withdrawn":[]}"#).unwrap_err();
        assert!(newer[0].message.contains("format 2"), "{newer:?}");
        let many = read(r#"{"format":1,"module":"Hello","withdrawn":[{"version":"1","severity":"x","reason":"","at":"no"}]}"#).unwrap_err();
        assert!(many.len() >= 4 && many.iter().all(|d| d.code == "WM6013"), "{many:?}");
        assert!(many.iter().any(|d| d.pointer == "/withdrawn/0/severity"));
        // Unknown fields are not this format.
        assert_eq!(code(read(r#"{"format":1,"module":"hello","withdrawn":[],"x":1}"#)), "WM6013");
        assert_eq!(parse_withdrawals(&vec![b' '; 3 << 20]).unwrap_err()[0].code, "WM6013");
    }
}
