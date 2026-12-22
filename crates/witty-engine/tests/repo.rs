// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the repository says about itself.

use std::path::Path;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// docs/SPEC.md points at the pages made from the schemas and the other docs.
#[test]
fn the_specification_links_to_what_is_there() {
    let docs = root().join("docs");
    let text = std::fs::read_to_string(docs.join("SPEC.md")).unwrap();
    let links: Vec<&str> = text.split("](").skip(1).filter_map(|r| r.split(')').next()).collect();
    assert!(links.len() > 8, "{links:?}");
    for link in links {
        let file = link.split('#').next().unwrap_or_default();
        assert!(file.is_empty() || docs.join(file).exists(), "{link}");
    }
}

/// The SDK is a library and no module: its version is the workspace's, and the module API it is for
/// is the one its schemas describe.
#[test]
fn the_sdk_says_its_version_and_module_api() {
    assert!(!root().join("witty.json").exists());
    semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    for file in ["schemas/7/module-api.json", "schemas/7/host-api.json"] {
        let api: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root().join(file)).unwrap()).unwrap();
        assert_eq!(api["info"]["version"], "7.0.0", "{file}");
    }
}
