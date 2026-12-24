// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The words the renderer writes itself ("Nothing here yet", "See all", "Try again"), in every
//! language the catalogue ships (`catalogue/words.json`). A word is asked for by its ID and the
//! app's language; a language that has no entry for it, and a word with no entry at all, fall back
//! to English.

use crate::catalogue::words;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The words, by ID and then by language.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Words {
    /// The languages besides English that the words are translated into: a language tag each,
    /// with a region where the languages of two regions differ (`pt-BR`, `pt-PT`).
    pub locales: Vec<String>,
    /// The locale a language, or a tag the app may send instead, is read as when it has no entry
    /// of its own: `pt` is `pt-BR`, `nb` is `no`.
    pub defaults: BTreeMap<String, String>,
    /// Each word: its text in English (`en`) and in each of the locales that has it. A language
    /// that lacks a word says it in English. A brace stands for a value: `{num}`, `{value}`,
    /// `{count}`, `{title}`.
    pub words: BTreeMap<String, BTreeMap<String, String>>,
}

/// What an app's locale is read as, most exact first: the tag, what the catalogue reads it as,
/// then its language and what the catalogue reads that as. `pt-BR` is `pt-BR`; `pt-AO` is `pt`,
/// which is `pt-BR`; `de-AT` is `de`.
fn reading(locale: &str) -> impl Iterator<Item = String> {
    let tag = locale.replace('_', "-").to_lowercase();
    let primary = tag.split('-').next().unwrap_or("").to_owned();
    let d = &words().defaults;
    let own = |k: &str| d.iter().find(|(from, _)| from.eq_ignore_ascii_case(k)).map(|(_, to)| to.to_lowercase());
    [Some(tag.clone()), own(&tag), Some(primary.clone()), own(&primary)].into_iter().flatten().filter(|t| !t.is_empty())
}

/// The shipped locale an app's locale is read in, or empty for English, which is also what a
/// language with no words is. A page records it in [`crate::Meta::language`], so that what draws
/// it speaks the same.
pub fn language(locale: &str) -> &'static str {
    let own = &words().locales;
    reading(locale).find_map(|t| own.iter().find(|l| l.eq_ignore_ascii_case(&t))).map_or("", |l| l.as_str())
}

/// A word in a language: the app's locale, or what [`language`] answered. English when the
/// language has no such word, and empty when there is no such word.
pub fn word(locale: &str, id: &str) -> &'static str {
    let Some(entry) = words().words.get(id) else { return "" };
    let own = |k: &str| entry.iter().find(|(l, _)| l.eq_ignore_ascii_case(k)).map(|(_, t)| t.as_str());
    reading(locale).find_map(|t| own(&t)).or_else(|| own("en")).unwrap_or("")
}

/// A word with its braces filled in.
pub fn fill(locale: &str, id: &str, values: &[(&str, &str)]) -> String {
    let mut out = word(locale, id).to_owned();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The sources that write words.
    const SOURCES: &[(&str, &str)] = &[
        ("frame.rs", include_str!("frame.rs")),
        ("render.rs", include_str!("render.rs")),
        ("stage.rs", include_str!("stage.rs")),
        ("normalise.rs", include_str!("normalise.rs")),
        ("nav.rs", include_str!("nav.rs")),
        ("render/parts.rs", include_str!("render/parts.rs")),
        ("stage/parts.rs", include_str!("stage/parts.rs")),
        ("stage/form.rs", include_str!("stage/form.rs")),
        ("stage/guide.rs", include_str!("stage/guide.rs")),
        ("world.rs", include_str!("world.rs")),
    ];

    /// The IDs a source asks for in a call: `word("id")`, `word_with("id", ..)`,
    /// `words::word(locale, "id")` and `words::fill(locale, "id", ..)`.
    fn asked(source: &str) -> Vec<String> {
        let quoted = |rest: &str| rest.trim_start().strip_prefix('"').and_then(|a| a.split_once('"')).map(|(id, _)| id.to_owned());
        let mut out = Vec::new();
        for call in ["word(", "word_with("] {
            for (at, _) in source.match_indices(call) {
                let before = source[..at].chars().next_back().unwrap_or(' ');
                if before == '.' {
                    out.extend(quoted(&source[at + call.len()..]));
                }
            }
        }
        for call in ["words::word(", "words::fill("] {
            for (at, _) in source.match_indices(call) {
                out.extend(source[at + call.len()..].split_once(',').and_then(|(_, rest)| quoted(rest)));
            }
        }
        out
    }

    /// The languages the old web app shipped, and now every screen does.
    const SHIPPED: &[&str] = &[
        "ar", "cs", "da", "de", "el", "es", "fi", "fr", "he", "hi", "hu", "it", "ja", "ko", "nl", "no", "pl", "pt-BR", "pt-PT", "ru", "sv",
        "th", "tr", "uk", "vi", "zh",
    ];

    /// What every language has to keep of the English: its braces.
    fn braces(t: &str) -> Vec<String> {
        let mut b: Vec<_> = t.split('{').skip(1).filter_map(|r| r.split_once('}').map(|(n, _)| n.to_owned())).collect();
        b.sort();
        b
    }

    /// A missing word falls back to English, so it is only said, never an error; a malformed one is.
    #[test]
    fn every_shipped_language_is_well_formed_and_says_what_it_lacks() {
        let w = words();
        assert_eq!(w.locales, SHIPPED);
        assert!(w.defaults.values().all(|d| w.locales.contains(d)), "a default is a shipped locale");
        let mut lacking: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (id, entry) in &w.words {
            assert!(entry.get("en").is_some_and(|t| !t.is_empty()), "{id} has no English");
            for (l, t) in entry {
                assert!(l == "en" || w.locales.contains(l), "{id} has {l}, which is not shipped");
                assert!(!t.trim().is_empty(), "{id} is empty in {l}");
                assert_eq!(braces(t), braces(&entry["en"]), "{id} in {l} must keep the English braces");
            }
            for l in &w.locales {
                if !entry.contains_key(l) {
                    lacking.entry(l).or_default().push(id);
                }
            }
        }
        for (l, ids) in &lacking {
            println!("{l} says in English: {}", ids.join(", "));
        }
        println!("{} words in {} languages; {} languages fall back to English for some", w.words.len(), w.locales.len(), lacking.len());
    }

    #[test]
    fn the_sources_ask_only_for_words_there_are_and_every_word_is_asked() {
        let w = &words().words;
        let mut used = std::collections::BTreeSet::new();
        for (name, src) in SOURCES {
            // The tests of a source ask for words too.
            let src = src.split("#[cfg(test)]").next().unwrap_or(src);
            for id in asked(src) {
                assert!(w.contains_key(&id), "{name} asks for the word {id}, which the catalogue lacks");
                used.insert(id);
            }
        }
        // Words asked for through a table of IDs are written out in the source as strings.
        let written = |id: &str| SOURCES.iter().any(|(_, src)| src.contains(&format!("\"{id}\"")));
        let loose: Vec<_> = w.keys().filter(|k| !used.contains(*k) && !written(k)).collect();
        assert!(loose.is_empty(), "no source asks for {loose:?}");
    }

    #[test]
    fn a_language_is_found_by_its_tag_and_falls_back_to_english() {
        assert_ne!(word("es", "seeAll"), "See all");
        assert_eq!(word("pt-BR", "seeAll"), word("pt", "seeAll"));
        assert_eq!(word("pt-AO", "seeAll"), word("pt-BR", "seeAll"));
        assert_ne!(word("pt-PT", "season"), "");
        assert_eq!(word("nb-NO", "seeAll"), word("no", "seeAll"));
        assert_eq!(word("de-AT", "seeAll"), word("de", "seeAll"));
        assert_eq!(word("de_CH", "seeAll"), word("de", "seeAll"));
        assert_ne!(word("ja-JP", "seeAll"), "See all");
        assert_eq!(word("xx", "seeAll"), "See all");
        assert_eq!(word("", "seeAll"), "See all");
        assert_eq!(word("fr", "nothing like it"), "");
        assert_eq!((language("pt"), language("pt-pt"), language("de-CH")), ("pt-BR", "pt-PT", "de"));
        assert_eq!(language("en-GB"), "");
        assert_eq!((language("ja-JP"), language("xx")), ("ja", ""));
        assert!(fill("nl", "season", &[("num", "3")]).contains('3'));
    }
}
