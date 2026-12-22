// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The reference pages, made from the schemas and the error codes, so they can't disagree with
//! what the tools do. `cargo test -p witty-engine` checks that the committed pages are these, and
//! writes them when `WITTY_GEN=write` is set.

use serde_json::Value;
use std::fmt::Write;
use witty_doc::{Doc, Place};

/// Every page: its path in this repository, and its text.
pub fn pages() -> Vec<(&'static str, String)> {
    vec![
        ("docs/reference/manifest.md", schema_page("witty.json", witty_schemas::MANIFEST)),
        ("docs/reference/catalog.md", schema_page("catalog.json", witty_schemas::CATALOG)),
        ("docs/reference/withdrawals.md", schema_page("withdrawals.json", witty_schemas::WITHDRAWALS)),
        ("docs/reference/native.md", native()),
        ("docs/reference/capabilities.md", capabilities()),
        ("docs/reference/host-api.md", api("What a module calls on its host", witty_schemas::HOST_API)),
        ("docs/reference/module-api.md", api("What a host calls on a module", witty_schemas::MODULE_API)),
        ("docs/reference/errors.md", errors()),
    ]
}

/// Text in a cell of a table: one line, with nothing that ends the cell.
fn cell(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|").replace('<', "&lt;")
}

fn top(title: &str) -> String {
    format!("<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->\n\n# {title}\n")
}

fn errors() -> String {
    let mut out = top("Error codes");
    out += "\nEvery tool of WittySDK reports these. `witty explain <code>` prints the same.\n";
    let mut all: Vec<_> = crate::codes().collect();
    all.sort_by_key(|c| c.code);
    for c in all {
        let _ = write!(out, "\n## {}\n\n**{}.** {}\n\nWhat to do: {}\n", c.code, c.title, cell(c.explain), cell(c.fix));
    }
    out
}

fn native() -> String {
    let m: Value = serde_json::from_str(witty_schemas::NATIVE).expect("the tests read it");
    let mut out = top("native.json");
    let _ = write!(out, "\n{}\n\nA JSON list of at most {} entries, each:\n", m["description"].as_str().unwrap_or_default(), m["maxItems"]);
    fields(&mut out, &m["items"]);
    out
}

fn capabilities() -> String {
    let mut out = top("Capabilities");
    out += "\nA module asks for these in `permissions`, each with the reason an administrator reads.\n\n| Capability | Risk | What it opens | Since |\n| --- | --- | --- | --- |\n";
    for c in witty_schemas::capabilities() {
        let risk = format!("{:?}", c.risk).to_lowercase();
        let mut what = c.summary.clone();
        if c.opt_in {
            what += " Opt-in: an administrator turns it on by itself, and the module asks for it as optional.";
        }
        if !c.consent.is_empty() {
            what += &format!(" Consent says: \"{}\"", c.consent);
        }
        let _ = writeln!(out, "| `{}` | {risk} | {} | {} |", c.name, cell(&what), c.since);
    }
    out
}

fn api(title: &str, text: &str) -> String {
    let d = Doc::load(text).expect("the tests read it");
    let mut out = top(title);
    let _ = write!(out, "\n{} {}. The full types are in the Rust crate `witty-api`.\n", d.title, d.version);
    for o in &d.ops {
        let _ = write!(out, "\n## {}\n\n`{} {}`\n\n{}\n", o.id, o.method, o.path, cell(&o.summary));
        if !o.capability.is_empty() {
            let _ = write!(out, "\nNeeds the capability `{}`.\n", o.capability.replace('|', "` or `"));
        }
        if !o.params.is_empty() {
            out += "\n| Parameter | In | Required | |\n| --- | --- | --- | --- |\n";
        }
        for p in &o.params {
            let place = match p.place {
                Place::Path => "path",
                Place::Query => "query",
                Place::Header => "header",
            };
            let need = if p.required { "yes" } else { "no" };
            let _ = writeln!(out, "| `{}` | {place} | {need} | {} |", p.name, cell(&p.description));
        }
        let body = o.body.as_ref().map_or(String::new(), |b| format!("Takes `{b}`. "));
        let answer = match &o.answer {
            Some(a) => format!("`{a}`"),
            None if o.stream => "a stream of bytes".into(),
            None => "nothing".into(),
        };
        let _ = write!(out, "\n{body}Answers {}: {answer}.\n", o.status);
    }
    if !d.events.is_empty() {
        out += "\n## Events\n\n| Event | Data | |\n| --- | --- | --- |\n";
        for e in &d.events {
            let _ = writeln!(out, "| `{}` | `{}` | {} |", e.name, e.data, cell(&e.summary));
        }
    }
    out
}

/// What a value may be, in a few words.
fn kind(v: &Value) -> String {
    if let Some(r) = v["$ref"].as_str() {
        let name = r.rsplit('/').next().unwrap_or_default();
        return format!("[{name}](#{})", name.to_lowercase());
    }
    if let Some(c) = v.get("const") {
        return format!("`{c}`");
    }
    if let Some(all) = v["enum"].as_array() {
        return all.iter().map(|x| format!("`{x}`")).collect::<Vec<_>>().join(", ");
    }
    if let Some(all) = v["oneOf"].as_array().or(v["anyOf"].as_array()).filter(|_| v["type"].is_null()) {
        return all.iter().map(kind).collect::<Vec<_>>().join(" or ");
    }
    match v["type"].as_str() {
        Some("array") => format!("list of {}", kind(&v["items"])),
        Some("object") if v["additionalProperties"].is_object() => format!("names to {}", kind(&v["additionalProperties"])),
        Some(t) => t.into(),
        None => "anything".into(),
    }
}

fn fields(out: &mut String, v: &Value) {
    let Some(all) = v["properties"].as_object().filter(|p| !p.is_empty()) else { return };
    let required = |n: &str| v["required"].as_array().is_some_and(|r| r.iter().any(|x| x == n));
    *out += "\n| Field | Type | Required | |\n| --- | --- | --- | --- |\n";
    for (name, p) in all {
        let need = if required(name) { "yes" } else { "no" };
        let _ = writeln!(out, "| `{name}` | {} | {need} | {} |", cell(&kind(p)), cell(p["description"].as_str().unwrap_or_default()));
    }
    for (name, p) in all {
        let inner = if p["properties"].is_object() { p } else { &p["items"] };
        if inner["properties"].is_object() {
            let _ = write!(out, "\nIn `{name}`:\n");
            fields(out, inner);
        }
    }
}

/// The page of a JSON Schema: its fields, and what each of its definitions has.
fn schema_page(title: &str, text: &str) -> String {
    let m: Value = serde_json::from_str(text).expect("the tests read it");
    let mut out = top(title);
    let _ = write!(out, "\n{}\n", m["description"].as_str().unwrap_or_default());
    fields(&mut out, &m);
    for (name, v) in m["$defs"].as_object().into_iter().flatten() {
        let _ = write!(out, "\n## {name}\n");
        if let Some(d) = v["description"].as_str() {
            let _ = write!(out, "\n{d}\n");
        }
        if !v["properties"].is_object() {
            let _ = write!(out, "\nA value of the type: {}", kind(v));
            match v["pattern"].as_str() {
                Some(p) => drop(writeln!(out, ", matching `{p}`.")),
                None => out += ".\n",
            }
        }
        fields(&mut out, v);
    }
    out
}

#[cfg(test)]
#[test]
fn the_pages_are_up_to_date() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let write = std::env::var("WITTY_GEN").is_ok_and(|v| v == "write");
    for (path, text) in pages() {
        let file = root.join(path);
        if write {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, &text).unwrap();
        }
        let there = std::fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n");
        assert!(there == text, "{path} is old. Run: WITTY_GEN=write cargo test -p witty-engine");
    }
}
