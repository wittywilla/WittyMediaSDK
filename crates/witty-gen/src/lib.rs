// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads the module system's OpenAPI 3.1 documents and generates the SDKs from them: Rust (types,
//! a client, and the trait and router the other side answers with) and TypeScript.
//!
//! It reads the part of OpenAPI those documents use and refuses anything else by name, so nothing
//! in a document is silently left out of an SDK. Modules' own documents (their routes, and the
//! contracts of shared features) are held to the same form, so a client can be made for each.
//!
//! The media server's own contract is read the same way, and [`client_api`] writes its Rust from it:
//! the types with their checks, the typed client for apps, and the server's traits and router. That
//! contract is held to stricter rules than the module API's documents, and a document that breaks one
//! is refused by name.

pub mod client_api;
mod doc;
mod rust;
mod typescript;

pub use doc::{Doc, Event, Kind, Limits, NamedSchema, Op, Param, Place, Prop, Schema};
pub use rust::rust;
pub use typescript::typescript;

/// Every file of the SDKs that comes from the schemas: its path in this repository, and its text.
/// `cargo test -p witty-gen` checks that the committed files are these, and writes them when
/// `WITTY_GEN=write` is set.
pub fn sdk() -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (name, text, api, client, module) in [
        ("host-api", witty_schemas::HOST_API, "HostApi", "HostClient", "host"),
        ("module-api", witty_schemas::MODULE_API, "ModuleApi", "ModuleClient", "module"),
    ] {
        let source = format!("schemas/7/{name}.json");
        let d = Doc::load(text).map_err(|e| format!("{source}: {e}"))?;
        out.push((format!("crates/witty-api/src/{module}.rs"), rust(&d, api, client, &source)?));
        out.push((format!("sdk/ts/src/gen/{name}.ts"), typescript(&d, client, &source)));
    }
    Ok(out)
}

/// Splits a name into words, at anything that isn't a letter or digit and at capitals.
fn words(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut lower = false;
    for c in s.chars() {
        if !c.is_ascii_alphanumeric() {
            out.push(String::new());
            lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && lower {
            out.push(String::new());
        }
        lower = !c.is_ascii_uppercase();
        out.last_mut().expect("never empty").push(c.to_ascii_lowercase());
    }
    out.retain(|w| !w.is_empty());
    out
}

fn pascal(s: &str) -> String {
    words(s).iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect()
}

fn snake(s: &str) -> String {
    words(s).join("_")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn generated_code_is_up_to_date() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let write = std::env::var("WITTY_GEN").is_ok_and(|v| v == "write");
        let mut stale = Vec::new();
        for (path, text) in sdk().unwrap() {
            let file = root.join(&path);
            if write {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, &text).unwrap();
            } else if std::fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n") != text {
                stale.push(path);
            }
        }
        assert!(stale.is_empty(), "not what the schemas generate: {stale:?}. Run: WITTY_GEN=write cargo test -p witty-gen");
    }

    #[test]
    fn names() {
        for (given, p, s) in [
            ("id", "Id", "id"),
            ("disc.analyse", "DiscAnalyse", "disc_analyse"),
            ("If-Match", "IfMatch", "if_match"),
            ("listItems", "ListItems", "list_items"),
            ("video-hls", "VideoHls", "video_hls"),
        ] {
            assert_eq!((pascal(given).as_str(), snake(given).as_str()), (p, s));
        }
    }
}
