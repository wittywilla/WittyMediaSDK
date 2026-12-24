// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every English text a screen can show, for translators. It is read from the catalogue and from
//! the renderer's own source, so nothing has to be listed by hand.

use regex_lite::Regex;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use witty_screens::catalogue::catalogue;

/// The parts of the renderer that write text.
const SOURCES: &[&str] = &[
    include_str!("../../witty-screens/src/cards.rs"),
    include_str!("../../witty-screens/src/experience.rs"),
    include_str!("../../witty-screens/src/frame.rs"),
    include_str!("../../witty-screens/src/nav.rs"),
    include_str!("../../witty-screens/src/normalise.rs"),
    include_str!("../../witty-screens/src/render.rs"),
    include_str!("../../witty-screens/src/render/parts.rs"),
    include_str!("../../witty-screens/src/stage/parts.rs"),
    include_str!("../../witty-screens/src/stage/form.rs"),
    include_str!("../../witty-screens/src/stage/guide.rs"),
    include_str!("../../witty-screens/src/stage.rs"),
];

/// The catalogue's fields that a person reads.
const FIELDS: &[&str] = &[
    "buttonLabel",
    "confirm",
    "description",
    "emptyHint",
    "emptyText",
    "help",
    "label",
    "name",
    "note",
    "noteDesktop",
    "placeholder",
    "submitLabel",
    "summary",
    "tagline",
    "text",
    "title",
];

/// The texts, as the file translators work from.
pub fn texts() -> Value {
    let mut all = BTreeSet::new();
    let c = catalogue();
    let parts = [
        json!(c.components),
        json!(c.sources),
        json!(c.commands),
        json!(c.experiences),
        json!(c.presets),
        json!(c.page_kinds),
        json!(c.lists),
        json!(c.stock_pages),
        json!(c.tv_levels),
    ];
    parts.iter().for_each(|p| walk(p, "", &mut all));
    let names: BTreeSet<&str> = c.components.iter().map(|c| c.kind.as_str()).collect();
    SOURCES.iter().for_each(|s| written(s, &names, &mut all));
    all.extend(c.words.words.values().filter_map(|w| w.get("en")).cloned());
    json!({"$comment": "Every English text a screen can show. Made by `witty screens gen`. Braces stand for a value.", "texts": all})
}

fn walk(v: &Value, key: &str, all: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) => m.iter().filter(|(k, _)| *k != "example").for_each(|(k, v)| walk(v, k, all)),
        Value::Array(l) => l.iter().for_each(|v| walk(v, key, all)),
        // A name in code, such as an ID, starts with a small letter; a text doesn't.
        Value::String(s) if FIELDS.contains(&key) && s.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) => {
            all.insert(s.clone());
        }
        _ => {}
    }
}

/// The texts in a Rust file: those that start as a sentence does, and those that follow a number.
fn written(source: &str, names: &BTreeSet<&str>, all: &mut BTreeSet<String>) {
    let literal = Regex::new(r#""((?:[^"\\]|\\.)*)""#).expect("it is a pattern");
    let text = Regex::new(r"^[A-Z][a-z]|^\{\w*\} [a-z]{2,}|^ [a-z]+").expect("it is a pattern");
    let code = Regex::new(r"^\s*(//|#)|expect\(|panic!|Err\(|assert|unreachable").expect("it is a pattern");
    let shown = source.split("#[cfg(test)]").next().unwrap_or_default().lines().filter(|l| !code.is_match(l));
    for l in shown {
        let found = literal.captures_iter(l).map(|c| c[1].to_owned());
        all.extend(found.filter(|s| text.is_match(s) && !names.contains(s.as_str())));
    }
}
