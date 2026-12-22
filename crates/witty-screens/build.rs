// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packs the catalogue into the crate: each part as compact JSON, deflated, and unpacked when it
//! is first used. Each built-in page is packed on its own, so that a server reads only the pages
//! it is asked for. Without the `help` feature the words only an editor shows (help, examples,
//! how each form factor draws a component, how it is read aloud) are left out, so a server never
//! holds them.

use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The parts that hold an editor's words, and those words.
const HELPED: [&str; 4] = ["components", "sources", "shapes", "conditions"];
/// Each may be left out of what holds it; a component's description can't, so it stays.
const EDITORS_WORDS: [&str; 5] = ["help", "a11y", "example", "renders", "states"];

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let dir = root.join("../../schemas/sdui/9/catalogue");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let help = std::env::var_os("CARGO_FEATURE_HELP").is_some();
    // The colours and type a component is drawn with matter only to what lays pages out.
    let scene = std::env::var_os("CARGO_FEATURE_SCENE").is_some();
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut pages = String::from(
        "/// The built-in pages, each packed on its own: its ID and its bytes.\npub(crate) static STOCK_PAGES: &[(&str, &[u8])] = &[\n",
    );
    for entry in std::fs::read_dir(&dir).expect("the catalogue is there") {
        let path = entry.expect("a part of the catalogue").path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else { continue };
        println!("cargo::rerun-if-changed={}", path.display());
        let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("a part reads")).expect("a part is JSON");
        if !help && HELPED.contains(&name) {
            strip(&mut v, &EDITORS_WORDS);
        }
        if !scene && name == "components" {
            strip(&mut v, &["tokens"]);
        }
        if name == "stockPages" {
            for (i, page) in v.as_array().expect("the stock pages are a list").iter().enumerate() {
                let id = page["id"].as_str().expect("a stock page has an ID");
                pack(&out.join(format!("stock-{i}.json.z")), page);
                pages.push_str(&format!("    ({id:?}, include_bytes!(concat!(env!(\"OUT_DIR\"), \"/stock-{i}.json.z\"))),\n"));
            }
        } else {
            if scene && name == "components" {
                pack(&out.join("tokens.json.z"), &picked(&v, "type", |c| c["tokens"]["colors"].clone()));
            }
            if scene && name == "experiences" {
                pack(&out.join("wires.json.z"), &picked(&v, "id", |e| e["wire"].clone()));
                pack(&out.join("densities.json.z"), &picked(&v, "id", |e| e["density"].clone()));
            }
            pack(&out.join(format!("{name}.json.z")), &v);
        }
    }
    pages.push_str("];\n");
    std::fs::write(out.join("stock_pages.rs"), pages).expect("it is written");
}

fn pack(to: &Path, v: &Value) {
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(v.to_string().as_bytes()).expect("it deflates");
    std::fs::write(to, z.finish().expect("it deflates")).expect("it is written");
}

/// One thing of each in a part, by its name: what laying out reads on its own, so that the browser's frame
/// doesn't carry the rest.
fn picked(all: &Value, name: &str, one: impl Fn(&Value) -> Value) -> Value {
    let all = all.as_array().expect("the part is a list").iter();
    all.map(|x| (x[name].as_str().expect("each has a name").to_owned(), one(x))).filter(|(_, v)| !v.is_null()).collect()
}

/// Takes out what a build has no use for, wherever it is.
fn strip(v: &mut Value, keys: &[&str]) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| !keys.contains(&k.as_str()));
            m.values_mut().for_each(|v| strip(v, keys));
        }
        Value::Array(l) => l.iter_mut().for_each(|v| strip(v, keys)),
        _ => {}
    }
}
