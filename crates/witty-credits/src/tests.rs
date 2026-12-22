// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use super::*;
use serde_json::json;

/// A folder of its own under the system's temporary one, gone when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let mut seed = [0u8; 8];
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        seed.copy_from_slice(&(n as u64).to_le_bytes());
        let d = std::env::temp_dir().join(format!("witty-credits-{name}-{}-{}", std::process::id(), u64::from_le_bytes(seed)));
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A made-up crate's folder: its Cargo.toml, and the files named.
fn krate(root: &Path, name: &str, files: &[(&str, &str)]) -> String {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("Cargo.toml"), "").unwrap();
    for (f, t) in files {
        std::fs::write(d.join(f), t).unwrap();
    }
    d.join("Cargo.toml").to_string_lossy().into_owned()
}

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

fn package(name: &str, license: Option<&str>, manifest: &str, kind: &str, source: Option<&str>) -> Value {
    json!({"id": format!("{name} 1.0.0"), "name": name, "version": "1.0.0", "license": license, "license_file": null,
        "manifest_path": manifest, "source": source, "repository": format!("https://example.org/{name}"),
        "targets": [{"kind": [kind], "name": name}]})
}

fn dep(name: &str, kinds: Value) -> Value {
    json!({"name": name, "pkg": format!("{name} 1.0.0"), "dep_kinds": kinds})
}

/// The module `app` and its helper `helper`, in one workspace, and what they use.
fn metadata(root: &Path) -> (String, String) {
    let normal = json!([{"kind": null, "target": null}]);
    let app = krate(root, "app", &[]);
    let pkgs = [
        package("app", Some("AGPL-3.0-or-later"), &app, "bin", None),
        package("helper", Some("AGPL-3.0-or-later"), &krate(root, "helper", &[]), "lib", None),
        package(
            "shipped",
            Some("MIT OR Apache-2.0"),
            &krate(root, "shipped", &[("LICENSE-MIT", "mit text"), ("LICENSE-APACHE", "apache text"), ("README.md", "no")]),
            "lib",
            Some(CRATES_IO),
        ),
        package("bare", Some("MIT/Apache-2.0"), &krate(root, "bare", &[]), "lib", Some(CRATES_IO)),
        package("odd", Some("LicenseRef-Odd"), &krate(root, "odd", &[]), "lib", Some("git+https://example.org/odd.git?rev=abc#abc123")),
        package("deep", Some("Zlib"), &krate(root, "deep", &[("COPYING", "zlib text")]), "lib", Some(CRATES_IO)),
        package("macro", Some("MIT"), &krate(root, "macro", &[]), "proc-macro", Some(CRATES_IO)),
        package("tester", Some("MIT"), &krate(root, "tester", &[]), "lib", Some(CRATES_IO)),
        package("builder", Some("MIT"), &krate(root, "builder", &[]), "lib", Some(CRATES_IO)),
        package("under-macro", Some("GPL-3.0-only"), &krate(root, "under-macro", &[]), "lib", Some(CRATES_IO)),
    ];
    let node = |name: &str, deps: Vec<Value>| json!({"id": format!("{name} 1.0.0"), "deps": deps});
    let v = json!({
        "packages": pkgs,
        "workspace_members": ["app 1.0.0", "helper 1.0.0"],
        "resolve": {"root": null, "nodes": [
            node("app", vec![
                dep("helper", normal.clone()),
                dep("shipped", normal.clone()),
                dep("macro", normal.clone()),
                dep("tester", json!([{"kind": "dev", "target": null}])),
                dep("builder", json!([{"kind": "build", "target": null}])),
            ]),
            node("helper", vec![dep("bare", normal.clone()), dep("odd", json!([{"kind": null, "target": "cfg(unix)"}]))]),
            node("shipped", vec![dep("deep", normal.clone())]),
            node("bare", vec![]), node("odd", vec![]), node("deep", vec![]), node("tester", vec![]), node("builder", vec![]),
            node("macro", vec![dep("under-macro", normal.clone())]), node("under-macro", vec![]),
        ]},
    });
    (v.to_string(), app)
}

#[test]
fn collects_what_is_linked_and_nothing_else() {
    let t = Temp::new("collect");
    let (json, app) = metadata(&t.0);
    let c = Credits::from_metadata(&json, Path::new(&app)).unwrap();
    let names: Vec<&str> = c.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["bare", "deep", "odd", "shipped"], "no workspace member, dev or build dependency, or procedural macro");
    let get = |n: &str| c.entries.iter().find(|e| e.name == n).unwrap();
    assert_eq!(get("shipped").text, "----- LICENSE-APACHE -----\n\napache text\n\n----- LICENSE-MIT -----\n\nmit text");
    assert_eq!(get("deep").text, "zlib text");
    assert_eq!(get("deep").source, "https://crates.io/crates/deep/1.0.0");
    assert_eq!(get("odd").source, "https://example.org/odd/tree/abc123");
    let bare = &get("bare").text;
    assert!(bare.starts_with("MIT License") && bare.contains("Apache License"), "the standard texts of both");
    assert_eq!(get("odd").text, "", "no file and no standard text");

    let r = c.check(&Policy::default());
    assert_eq!(r.problems.iter().map(|p| (p.name.as_str(), p.why)).collect::<Vec<_>>(), [("odd", Why::NoText)]);
    assert!(Credits::from_metadata(&json, Path::new("/nowhere/Cargo.toml")).is_err(), "neither the package nor a root");
}

#[test]
fn falls_back_to_the_standard_texts() {
    assert!(spdx_text("mit").unwrap().contains("Permission is hereby granted"));
    assert_eq!(spdx_text("LGPL-2.1-or-later"), spdx_text("LGPL-2.1-only"));
    assert_eq!(spdx_text("LGPL-2.1+"), spdx_text("LGPL-2.1"));
    for id in [
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Zlib",
        "Unicode-3.0",
        "Unicode-DFS-2016",
        "MPL-2.0",
        "0BSD",
        "BSL-1.0",
        "Unlicense",
        "CC0-1.0",
        "LGPL-2.1",
    ] {
        assert!(spdx_text(id).is_some_and(|t| t.len() > 300), "{id}");
    }
    assert_eq!(spdx_text("GPL-3.0-only"), None);
    assert!(standard("MIT OR GPL-3.0-only").starts_with("MIT License"), "one branch that has a text is enough");
    assert!(!standard("MIT OR GPL-3.0-only").contains("GNU"));
    assert_eq!(standard("MIT AND GPL-3.0-only"), "", "both are needed, and one has no text");
    let both = standard("Apache-2.0 AND LGPL-2.1-only AND LGPL-2.1-or-later");
    assert_eq!(both.matches("Version 2.1, February 1999").count(), 1, "one text once");
}

fn native(name: &str, license: &str, source: &str, offer: Option<&str>) -> Native {
    Native {
        name: name.into(),
        version: "2.0".into(),
        license: license.into(),
        source: source.into(),
        text: "the text".into(),
        offer: offer.map(Into::into),
    }
}

#[test]
fn the_policy_and_the_sources() {
    let mut c = Credits::default();
    c.add(native("fine", "MIT", "", None));
    c.add(native("choice", "GPL-2.0-or-later OR MIT", "", None));
    c.add(native("lesser", "LGPL-2.1-or-later", "https://example.org/lesser-2.0.tar.xz", None));
    c.add(native("offered", "LGPL-2.1-only", "http://example.org/x", Some("Write to us for the source.")));
    c.add(native("nosource", "LGPL-2.1-only", "http://example.org/x", None));
    c.add(native("both", "GPL-3.0-only AND MIT", "https://example.org/both-2.0.tar.gz", None));
    c.add(native("broken", "MIT AND", "", None));
    c.add(Native { text: " ".into(), ..native("textless", "MIT", "", None) });
    let r = c.check(&Policy { forbid: &["GPL-*", "AGPL-*"] });
    let found: Vec<(&str, Why)> = r.problems.iter().map(|p| (p.name.as_str(), p.why)).collect();
    assert_eq!(
        found,
        [("nosource", Why::NoSource), ("both", Why::Forbidden), ("broken", Why::Unreadable), ("textless", Why::NoText)],
        "{:?}",
        r.problems
    );
    assert!(r.problems[1].message.contains("GPL-3.0-only"), "{}", r.problems[1]);
    assert_eq!(r.chosen.len(), 1);
    assert_eq!((r.chosen[0].name.as_str(), r.chosen[0].used.as_str()), ("choice", "MIT"));
    // Without a policy the first branch is used, and it needs a source.
    let r = c.check(&Policy::default());
    assert!(r.problems.iter().any(|p| p.name == "choice" && p.why == Why::NoSource), "{:?}", r.problems);
}

#[test]
fn writes_both_files_and_reads_the_json_back() {
    let t = Temp::new("write");
    let mut c = Credits::default();
    c.entries.push(Entry {
        name: "zeta".into(),
        version: "1.0.0".into(),
        license: "MIT".into(),
        source: "https://crates.io/crates/zeta/1.0.0".into(),
        kind: Kind::Crate,
        text: "MIT text".into(),
        offer: None,
    });
    c.add(native("libfancy", "LGPL-2.1-or-later", "https://example.org/libfancy-2.0.tar.xz", None));
    c.add(Native { text: "with ``` in it".into(), ..native("alpha", "MIT", "", Some("Ask us.")) });
    c.write(&t.0).unwrap();
    let json = std::fs::read(t.0.join(JSON_FILE)).unwrap();
    let v: Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(v["credits"], 1);
    let order: Vec<&str> = v["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(order, ["alpha", "libfancy", "zeta"], "native parts first, then crates, each by name");
    assert_eq!(v["entries"][0]["kind"], "native");
    assert_eq!(v["entries"][0]["offer"], "Ask us.");
    assert!(v["entries"][1].get("offer").is_none());

    let back = CreditsFile::parse(&json).unwrap();
    assert_eq!(back.credits, FORMAT);
    let mut sorted = c.clone();
    sorted.sort();
    assert_eq!(back.entries, sorted.entries, "a round trip");
    assert_eq!(Credits::from_json(&json).unwrap(), sorted);

    let md = std::fs::read_to_string(t.0.join(MARKDOWN_FILE)).unwrap();
    assert!(md.find("## Native parts").unwrap() < md.find("## Rust crates").unwrap());
    assert!(md.contains("### libfancy 2.0\n\n- Licence: `LGPL-2.1-or-later`\n- Source: <https://example.org/libfancy-2.0.tar.xz>\n"));
    assert!(md.contains("- The complete source of this version is at <https://example.org/libfancy-2.0.tar.xz>."));
    assert!(md.contains("````text\nwith ``` in it\n````"), "a fence nothing in it closes");
}

#[test]
fn the_reader_refuses_what_it_does_not_know() {
    let entry = json!({"name": "a", "version": "1", "license": "MIT", "source": "", "kind": "crate", "text": "t"});
    let file = |credits: Value, entries: Value| serde_json::to_vec(&json!({"credits": credits, "entries": entries})).unwrap();
    assert!(CreditsFile::parse(&file(json!(1), json!([entry.clone()]))).is_ok());
    assert!(CreditsFile::parse(&file(json!(2), json!([entry.clone()]))).unwrap_err().0.contains("format 2"));
    assert!(CreditsFile::parse(br#"{"entries": []}"#).is_err(), "no format");
    let mut wrong = entry.clone();
    wrong["kind"] = json!("plugin");
    assert!(CreditsFile::parse(&file(json!(1), json!([wrong]))).is_err(), "an unknown kind");
    let mut missing = entry.clone();
    missing.as_object_mut().unwrap().remove("text");
    assert!(CreditsFile::parse(&file(json!(1), json!([missing]))).is_err(), "a missing field");
    let many: Vec<Value> = (0..=MOST_ENTRIES).map(|_| entry.clone()).collect();
    assert!(CreditsFile::parse(&file(json!(1), json!(many))).unwrap_err().0.contains("entries"));
    assert!(CreditsFile::parse(&vec![b' '; MOST_BYTES + 1]).unwrap_err().0.contains("bytes"));
    assert!(CreditsFile::parse(b"not json").is_err());
}

#[test]
fn a_crate_of_a_repository_has_the_licence_at_its_root() {
    let d = Temp::new("repository");
    let repo = d.0.join("repo");
    let dir = repo.join("crates/part");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(d.0.join("LICENSE"), "someone else's").unwrap();
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
    let p = |source: Value| json!({"name": "part", "version": "1.0.0", "license": "AGPL-3.0-or-later", "source": source, "manifest_path": dir.join("Cargo.toml")});
    assert_eq!(crate_entry(&p(Value::Null)).text, "", "nothing from outside the repository");
    std::fs::write(repo.join("LICENSE"), "the text").unwrap();
    assert_eq!(crate_entry(&p(Value::Null)).text, "the text");
    assert_eq!(crate_entry(&p(json!("git+https://example.org/repo#abc"))).text, "the text");
    assert_eq!(crate_entry(&p(json!("registry+https://github.com/rust-lang/crates.io-index"))).text, "", "a published crate ships its own");
}
