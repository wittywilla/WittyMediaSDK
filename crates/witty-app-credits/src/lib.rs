// SPDX-License-Identifier: GPL-3.0-only
//! The open-source credits of the app: every library it is built from and every native library or asset it carries,
//! each with its licence and the licence's full text.
//!
//! Three files hold them, all in one folder of the app's ([`tool::Places::credits`]):
//!
//! * `crates.json` is made by [`tool::run`]'s `generate` from `cargo about`, once for each target, and merged: a crate
//!   lists the targets it is built for (none listed means all of them). Licence texts are kept once each.
//! * `native.toml` is written by hand: what is bundled that cargo doesn't know about (FFmpeg and its libraries, fonts,
//!   icon shapes), with the licence's full text in a file beside it.
//! * The app's build script reads both, keeps what its target has, and embeds the result deflated ([`Bundle::pack`]).
//!   The app opens it with [`Bundle::unpack`] only when the credits screen is opened.

#![allow(missing_docs)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub mod native;
pub mod tool;

/// Every target the app is built for.
pub const TARGETS: [&str; 7] = [
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
    "aarch64-apple-tvos",
    "aarch64-linux-android",
    "x86_64-unknown-freebsd",
];

/// What kind of thing a credit is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A Rust crate.
    #[default]
    Crate,
    /// A native library, linked into the app or shipped beside it.
    Library,
    /// Something that isn't code: a font, the shapes of icons.
    Asset,
}

/// One credit, as it is written in `crates.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credit {
    pub name: String,
    pub version: String,
    /// The licence as an SPDX expression.
    pub licence: String,
    /// The ids of the licence texts that apply, in `Source::texts`.
    pub texts: Vec<String>,
    /// Where its source is.
    pub source: String,
    /// What it is, when that isn't plain from the name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "is_crate")]
    pub kind: Kind,
    /// The targets it is in; none listed means all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

fn is_crate(kind: &Kind) -> bool {
    *kind == Kind::Crate
}

impl Credit {
    fn is_for(&self, target: &str) -> bool {
        self.targets.is_empty() || self.targets.iter().any(|each| each == target)
    }
}

/// The committed file: credits, and the texts they point at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub texts: BTreeMap<String, String>,
    pub credits: Vec<Credit>,
}

/// The id of a licence text: the licence and a hash of the words, so that two texts of one licence differ by id.
pub fn text_id(licence: &str, text: &str) -> String {
    // FNV-1a: stable, and there is no secret in it.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let licence: String = licence.chars().filter(|each| each.is_ascii_alphanumeric() || *each == '.' || *each == '-').collect();
    format!("{licence}-{:08x}", hash >> 32)
}

impl Source {
    /// Adds a text, returning its id.
    pub fn add_text(&mut self, licence: &str, text: &str) -> String {
        let text = text.replace("\r\n", "\n");
        let id = text_id(licence, &text);
        self.texts.entry(id.clone()).or_insert(text);
        id
    }

    /// Puts everything in the order it is written in, so that the file changes only when the credits do.
    pub fn sort(&mut self) {
        self.credits.sort_by(|a, b| (&a.name, &a.version, a.kind as u8).cmp(&(&b.name, &b.version, b.kind as u8)));
        self.credits.dedup_by(|b, a| {
            let same = a.name == b.name && a.version == b.version && a.kind == b.kind;
            if same {
                for id in std::mem::take(&mut b.texts) {
                    if !a.texts.contains(&id) {
                        a.texts.push(id);
                    }
                }
            }
            if same && a.targets != b.targets {
                // Both are the same crate seen from different targets: it is in both.
                if a.targets.is_empty() || b.targets.is_empty() {
                    a.targets.clear();
                } else {
                    a.targets.extend(std::mem::take(&mut b.targets));
                    a.targets.sort();
                    a.targets.dedup();
                }
            }
            same
        });
        for credit in &mut self.credits {
            if credit.targets.len() == TARGETS.len() {
                credit.targets.clear();
            }
        }
    }

    /// What is wrong with it, if anything: a credit with no licence, no text, no source, or a text that isn't there.
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        for credit in &self.credits {
            let who = format!("{} {}", credit.name, credit.version);
            if credit.licence.trim().is_empty() {
                found.push(format!("{who} has no licence"));
            }
            if credit.texts.is_empty() {
                found.push(format!("{who} has no licence text"));
            }
            for id in &credit.texts {
                match self.texts.get(id) {
                    Some(text) if text.trim().is_empty() => found.push(format!("{who}: licence text {id} is empty")),
                    Some(_) => {}
                    None => found.push(format!("{who}: licence text {id} is missing")),
                }
            }
            if !(credit.source.starts_with("https://") || credit.source.starts_with("http://")) {
                found.push(format!("{who} has no source address"));
            }
            if let Some(target) = credit.targets.iter().find(|target| !TARGETS.contains(&target.as_str())) {
                found.push(format!("{who} names an unknown target {target}"));
            }
        }
        found
    }

    /// What one target ships: the credits it has, and only the texts they use.
    pub fn for_target(&self, target: &str) -> Bundle {
        let mut used: Vec<&String> = Vec::new();
        let mut entries = Vec::new();
        for credit in self.credits.iter().filter(|credit| credit.is_for(target)) {
            let mut texts = Vec::new();
            for id in &credit.texts {
                let at = used.iter().position(|each| *each == id).unwrap_or_else(|| {
                    used.push(id);
                    used.len() - 1
                });
                texts.push(at as u32);
            }
            entries.push(Entry {
                name: credit.name.clone(),
                version: credit.version.clone(),
                licence: credit.licence.clone(),
                texts,
                source: credit.source.clone(),
                note: credit.note.clone(),
                kind: credit.kind,
            });
        }
        let texts = used.iter().map(|id| self.texts.get(*id).cloned().unwrap_or_default()).collect();
        Bundle { texts, entries }
    }
}

/// One credit as the app has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(rename = "n")]
    pub name: String,
    #[serde(rename = "v")]
    pub version: String,
    #[serde(rename = "l")]
    pub licence: String,
    /// Places in [`Bundle::texts`].
    #[serde(rename = "t")]
    pub texts: Vec<u32>,
    #[serde(rename = "u")]
    pub source: String,
    #[serde(rename = "o", default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(rename = "k", default, skip_serializing_if = "is_crate")]
    pub kind: Kind,
}

/// What the app carries: the credits of one target and the texts they share.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    #[serde(rename = "t")]
    pub texts: Vec<String>,
    #[serde(rename = "e")]
    pub entries: Vec<Entry>,
}

impl Bundle {
    /// The deflated form the app embeds.
    pub fn pack(&self) -> Vec<u8> {
        let json = serde_json::to_vec(self).expect("credits are plain data");
        miniz_oxide::deflate::compress_to_vec(&json, 9)
    }

    /// The credits from what [`Bundle::pack`] made.
    pub fn unpack(packed: &[u8]) -> Result<Self, String> {
        let json = miniz_oxide::inflate::decompress_to_vec(packed).map_err(|why| format!("{why:?}"))?;
        serde_json::from_slice(&json).map_err(|why| why.to_string())
    }

    /// The text of an entry's licence, each of its texts one after the other.
    pub fn text_of(&self, entry: &Entry) -> String {
        let all: Vec<&str> = entry.texts.iter().filter_map(|at| self.texts.get(*at as usize)).map(String::as_str).collect();
        all.join("\n\n----------------------------------------\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credit(name: &str, texts: &[&str], targets: &[&str]) -> Credit {
        Credit {
            name: name.into(),
            version: "1.0.0".into(),
            licence: "MIT".into(),
            texts: texts.iter().map(|id| (*id).to_owned()).collect(),
            source: format!("https://example.org/{name}"),
            note: String::new(),
            kind: Kind::Crate,
            targets: targets.iter().map(|target| (*target).to_owned()).collect(),
        }
    }

    fn source() -> Source {
        let mut source = Source::default();
        let mit = source.add_text("MIT", "Permission is hereby granted\r\nfree of charge");
        let apache = source.add_text("Apache-2.0", "Apache License Version 2.0");
        source.credits = vec![credit("beta", &[&mit, &apache], &["aarch64-apple-ios"]), credit("alpha", &[&mit], &[])];
        source
    }

    #[test]
    fn a_target_has_its_crates_and_only_the_texts_they_use() {
        let source = source();
        let ios = source.for_target("aarch64-apple-ios");
        assert_eq!(ios.entries.len(), 2);
        assert_eq!(ios.texts.len(), 2);
        let linux = source.for_target("x86_64-unknown-linux-gnu");
        assert_eq!(linux.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["alpha"]);
        assert_eq!(linux.texts.len(), 1);
        assert!(linux.text_of(&linux.entries[0]).starts_with("Permission is hereby granted\nfree"));
    }

    #[test]
    fn a_bundle_survives_being_packed() {
        let bundle = source().for_target("aarch64-apple-ios");
        let packed = bundle.pack();
        assert_eq!(Bundle::unpack(&packed).unwrap(), bundle);
        assert!(Bundle::unpack(b"not deflated").is_err());
    }

    #[test]
    fn merging_the_targets_of_one_crate_lists_them_and_all_of_them_lists_none() {
        let mut source = Source::default();
        let id = source.add_text("MIT", "text");
        source.credits = TARGETS.iter().map(|target| credit("same", &[&id], &[target])).collect();
        source.sort();
        assert_eq!(source.credits.len(), 1);
        assert!(source.credits[0].targets.is_empty());
        source.credits = vec![credit("same", &[&id], &["aarch64-apple-ios"]), credit("same", &[&id], &["aarch64-apple-tvos"])];
        source.sort();
        assert_eq!(source.credits[0].targets, ["aarch64-apple-ios", "aarch64-apple-tvos"]);
    }

    #[test]
    fn what_has_no_licence_text_or_no_source_is_a_problem() {
        let mut source = source();
        assert!(source.problems().is_empty());
        source.credits[0].texts = vec!["MIT-missing".into()];
        source.credits[1].source = "alpha".into();
        source.credits[1].licence = " ".into();
        let problems = source.problems().join("\n");
        assert!(problems.contains("MIT-missing is missing"), "{problems}");
        assert!(problems.contains("no source address"), "{problems}");
        assert!(problems.contains("no licence"), "{problems}");
        source.credits[1].texts.clear();
        assert!(source.problems().join("\n").contains("no licence text"));
    }

    #[test]
    fn two_texts_of_one_licence_have_two_ids() {
        assert_ne!(text_id("MIT", "Copyright (c) A"), text_id("MIT", "Copyright (c) B"));
        assert_eq!(text_id("MIT", "same"), text_id("MIT", "same"));
    }
}
