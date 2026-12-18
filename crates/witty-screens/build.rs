// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packs the catalogue into the crate: each part with the spaces between its tokens taken out and
//! deflated, unpacked once when it is first used. A server carries a twelfth of the text it would.

use std::io::Write;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let dir = root.join("../../schemas/sdui/9/catalogue");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    println!("cargo::rerun-if-changed={}", dir.display());
    for entry in std::fs::read_dir(&dir).expect("the catalogue is there") {
        let path = entry.expect("a part of the catalogue").path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        println!("cargo::rerun-if-changed={}", path.display());
        let text = std::fs::read_to_string(&path).expect("a part of the catalogue reads");
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(tight(&text).as_bytes()).expect("it deflates");
        let name = format!("{}.z", path.file_name().and_then(|n| n.to_str()).expect("a file's name"));
        std::fs::write(out.join(name), z.finish().expect("it deflates")).expect("it is written");
    }
}

/// JSON without the spaces and line breaks between its tokens; what is inside strings is kept.
fn tight(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let (mut quoted, mut escaped) = (false, false);
    for c in json.chars() {
        if quoted {
            out.push(c);
            (quoted, escaped) = match (escaped, c) {
                (true, _) => (true, false),
                (false, '\\') => (true, true),
                (false, '"') => (false, false),
                _ => (true, false),
            };
        } else if c == '"' {
            quoted = true;
            out.push(c);
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out
}
