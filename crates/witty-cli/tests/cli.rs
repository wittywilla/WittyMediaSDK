// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The command as scripts and CI see it: exit codes, and one JSON document on standard output.

use serde_json::Value;
use std::{path::Path, process::Command};

fn witty(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_witty")).args(args).current_dir(dir).env_remove("WITTY_SDK").env("CI", "1").output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (o.status.code().unwrap(), text(o.stdout), text(o.stderr))
}

fn json(dir: &Path, args: &[&str]) -> (i32, Value) {
    let (code, out, _) = witty(dir, &[args, &["--json"]].concat());
    (code, serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out}")))
}

#[test]
fn a_new_module_is_fine_from_the_start() {
    let d = tempfile::tempdir().unwrap();
    for t in ["service", "view", "screens"] {
        let (code, v) = json(d.path(), &["new", t, "-t", t, "-n", "It's \"new\""]);
        assert_eq!(code, 0, "{v}");
        assert!(v["files"].as_array().unwrap().iter().any(|f| f == "witty.json"));
        let (code, v) = json(&d.path().join(t), &["check", "--strict"]);
        assert_eq!((code, &v["ok"]), (0, &Value::Bool(true)), "{v}");
        // Nothing of anyone's is written over.
        let (code, v) = json(d.path(), &["new", t]);
        assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6004")), "{v}");
    }
}

#[test]
fn screens_are_checked_with_the_module() {
    let d = tempfile::tempdir().unwrap();
    json(d.path(), &["new", "hello"]);
    let m = d.path().join("hello");
    let at = m.join("screens.json");
    let text = std::fs::read_to_string(&at).unwrap();
    for (was, is, code) in [("sayHello", "sayHullo", "WM1007"), ("\"Button\"", "\"Buton\"", "SD1100"), ("primary", "loud", "SD1100")] {
        std::fs::write(&at, text.replace(was, is)).unwrap();
        let (exit, v) = json(&m, &["check"]);
        assert_eq!((exit, v["diagnostics"][0]["code"].as_str()), (1, Some(code)), "{v}");
        assert!(v["diagnostics"][0]["line"].as_u64() > Some(1), "{v}");
    }
    // A module of screens alone has nothing to answer a data source of its own.
    let only = d.path().join("only");
    json(d.path(), &["new", "only", "-t", "screens"]);
    let at_only = only.join("screens.json");
    let mut screens: Value = serde_json::from_str(&std::fs::read_to_string(&at_only).unwrap()).unwrap();
    screens["sources"] = serde_json::json!([{"type": "onlyThings", "label": "Things", "description": "Some things of its own.",
        "icon": "star", "yields": ["movie"], "cardStyle": "poster"}]);
    std::fs::write(&at_only, screens.to_string()).unwrap();
    let (exit, v) = json(&only, &["check"]);
    assert_eq!((exit, v["diagnostics"][0]["code"].as_str()), (1, Some("WM1009")), "{v}");
    std::fs::write(&at, text).unwrap();
    assert_eq!(json(&m, &["screens", "lint", "screens.json", "--strict"]).0, 0);
    let (exit, svg, _) = witty(&m, &["screens", "draw", "screens.json", "--device", "tv"]);
    assert!(exit == 0 && svg.starts_with("<svg"), "{svg}");
    assert_eq!(witty(&m, &["explain", "SD3001"]).0, 0);
    assert_eq!(witty(&m, &["schema", "module-ui"]).0, 0);
}

#[test]
fn exit_codes_say_whose_mistake_it_is() {
    let d = tempfile::tempdir().unwrap();
    let code = |args: &[&str]| witty(d.path(), args).0;
    assert_eq!(code(&["check"]), 1);
    assert_eq!(code(&["test"]), 1);
    assert_eq!(code(&["pack"]), 1);
    assert_eq!(code(&["nonsense"]), 2);
    assert_eq!(code(&["explain", "WM0000"]), 2);
    assert_eq!(code(&["schema", "nothing"]), 2);
    assert_eq!(code(&["build", "--platform", "amiga-68k"]), 2);
    assert_eq!(code(&["explain", "wm1003"]), 0);
    assert_eq!(code(&["schema", "manifest"]), 0);
}

#[test]
fn warnings_only_fail_when_asked() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "heavy"]).0, 0);
    let m = d.path().join("heavy");
    let cargo = std::fs::read_to_string(m.join("Cargo.toml")).unwrap();
    std::fs::write(m.join("Cargo.toml"), cargo.replace("\"rt\"", "\"full\"")).unwrap();
    let (code, out, _) = witty(&m, &["check"]);
    assert!(code == 0 && out.contains("WM6009"), "{out}");
    assert_eq!(witty(&m, &["check", "--strict"]).0, 1);
}

#[test]
fn a_key_is_never_written_over_or_shown() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = json(d.path(), &["keygen", "a.key"]);
    assert_eq!(code, 0);
    let private = std::fs::read_to_string(d.path().join("a.key")).unwrap();
    assert!(private.trim().len() == 44 && !v.to_string().contains(private.trim()), "a key is 32 bytes in base64, and isn't shown");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(d.path().join("a.key")).unwrap().permissions()) & 0o777, 0o600);
    assert_eq!(witty(d.path(), &["keygen", "a.key"]).0, 3);
    assert_eq!(std::fs::read_to_string(d.path().join("a.key")).unwrap(), private);
}

fn version_of(m: &Path) -> String {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(m.join("witty.json")).unwrap()).unwrap();
    v["version"].as_str().unwrap().to_owned()
}

#[test]
fn bump_raises_the_version_everywhere_and_never_lowers_it() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "mod", "-t", "view"]).0, 0);
    let m = d.path().join("mod");
    let first = version_of(&m);
    std::fs::write(m.join("CHANGELOG.md"), format!("# Changes\n\n## {first}\n\n- Started.\n")).unwrap();
    let server = d.path().join("server");
    std::fs::create_dir(&server).unwrap();
    std::fs::write(server.join("witty.json"), format!("{{\"requires\":{{\"mod\":\">={first} <1.0.0\"}}}}")).unwrap();

    let (code, v) = json(&m, &["bump", "--note", "Fixed a thing.", "--consumer", "../server"]);
    assert_eq!(code, 0, "{v}");
    let second = version_of(&m);
    assert_eq!((v["from"].as_str(), v["to"].as_str()), (Some(first.as_str()), Some(second.as_str())));
    assert_ne!(first, second);
    let log = std::fs::read_to_string(m.join("CHANGELOG.md")).unwrap();
    assert!(log.contains(&format!("## {second}\n\n- Fixed a thing.\n\n## {first}")), "{log}");
    assert!(std::fs::read_to_string(server.join("witty.json")).unwrap().contains(&format!(">={second} <1.0.0")));
    assert_eq!(witty(&m, &["check", "--strict"]).0, 0);

    // A named version must be newer. Anything else is a mistake in the command.
    let (code, v) = json(&m, &["bump", &first]);
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6017")), "{v}");
    assert_eq!(version_of(&m), second);
    assert_eq!(witty(&m, &["bump", "huge"]).0, 2);
    assert_eq!(witty(&m, &["bump", "--changelog", "CHANGELOG.md"]).0, 2);
    assert_eq!(witty(&m, &["bump", "minor"]).0, 0);
    assert_ne!(version_of(&m), second);
    assert_eq!(witty(&m, &["bump", "9.9.9"]).0, 0);
    assert_eq!(version_of(&m), "9.9.9");
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn needs_bump_asks_git_what_changed_since_the_tag() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "mod", "-t", "view"]).0, 0);
    let m = d.path().join("mod");
    git(&m, &["init", "-q"]);
    git(&m, &["add", "-A"]);
    git(&m, &["commit", "-q", "-m", "first"]);
    let (code, v) = json(&m, &["needs-bump"]);
    assert_eq!((code, v["state"].as_str()), (0, Some("not-released")), "{v}");

    let version = version_of(&m);
    git(&m, &["tag", &format!("v{version}")]);
    assert_eq!(json(&m, &["needs-bump"]).1["state"], "unchanged");
    std::fs::write(m.join("README.md"), "Only words.\n").unwrap();
    assert_eq!(json(&m, &["needs-bump"]).1["state"], "only-docs");

    std::fs::write(
        m.join("witty.json"),
        std::fs::read_to_string(m.join("witty.json")).unwrap().replace("\"name\"", "\"summary\": \"New.\", \"name\""),
    )
    .unwrap();
    let (code, out, err) = witty(&m, &["needs-bump"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("WM6016") && err.contains(&format!("v{version}")), "{err}");
    assert_eq!(witty(&m, &["bump"]).0, 0);
    assert_eq!(witty(&m, &["needs-bump"]).0, 0);
}

#[test]
fn withdrawals_are_signed_and_taken_back() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "mod", "-t", "view"]).0, 0);
    let m = d.path().join("mod");
    let (code, k) = json(d.path(), &["keygen", "a.key"]);
    assert_eq!(code, 0);
    let public = k["public"].as_str().unwrap().to_owned();

    let (code, v) = json(&m, &["withdraw", "0.1.0", "--severity", "security", "--reason", "Leaks tokens.", "--key", "../a.key"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(v["public"], public.as_str());
    let list = std::fs::read_to_string(m.join("withdrawals.json")).unwrap();
    let doc: Value = serde_json::from_str(&list).unwrap();
    assert_eq!((doc["module"].as_str(), doc["withdrawn"][0]["severity"].as_str()), (Some("mod"), Some("security")), "{list}");
    let sig = std::fs::read_to_string(m.join("withdrawals.json.sig")).unwrap();
    assert!(sig.starts_with(&format!("{public} ")) && sig.ends_with('\n') && sig.lines().count() == 1, "{sig}");
    // The list is part of the module's folder, and is not in its package.
    assert_eq!(witty(&m, &["check", "--strict"]).0, 0);

    // A list of another name, and one more version.
    let other = d.path().join("other.json");
    let args =
        ["withdraw", "0.2.0", "--severity", "broken", "--reason", "Crashes.", "--key", "../a.key", "--list", other.to_str().unwrap()];
    assert_eq!(json(&m, &args).0, 0);
    assert!(std::fs::read_to_string(d.path().join("other.json.sig")).is_ok());

    let (code, v) = json(&m, &["restore", "0.1.0", "--key", "../a.key"]);
    assert_eq!((code, v["withdrawn"].as_array().map(Vec::len)), (0, Some(0)), "{v}");
    let (code, v) = json(&m, &["restore", "0.1.0", "--key", "../a.key"]);
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6019")), "{v}");

    // Mistakes in the command, and in the entry.
    let bad = |args: &[&str]| witty(&m, args).0;
    assert_eq!(bad(&["withdraw", "0.3.0", "--severity", "awful", "--reason", "x", "--key", "../a.key"]), 2);
    assert_eq!(bad(&["withdraw", "0.3.0", "--severity", "broken", "--key", "../a.key"]), 2);
    assert_eq!(bad(&["withdraw", "0.3.0", "--severity", "broken", "--reason", "x\ny", "--key", "../a.key"]), 1);
    assert_eq!(bad(&["withdraw", "0.3.0", "--severity", "broken", "--reason", "x", "--key", "../none.key"]), 1);
    let before = std::fs::read_to_string(m.join("withdrawals.json")).unwrap();
    assert_eq!(bad(&["withdraw", "nonsense", "--severity", "broken", "--reason", "x", "--key", "../a.key"]), 1);
    assert_eq!(std::fs::read_to_string(m.join("withdrawals.json")).unwrap(), before);
    assert_eq!(bad(&["schema", "withdrawals"]), 0);
}

#[test]
fn a_catalogue_is_made_signed_and_checked() {
    let d = tempfile::tempdir().unwrap();
    // A module with no program, which packs for every platform without building anything.
    let m = d.path().join("mod");
    std::fs::create_dir(&m).unwrap();
    std::fs::write(
        m.join("witty.json"),
        r#"{"id":"mod","name":"Mod","version":"0.3.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha","repo":"someone/mod","summary":"Does it."}"#,
    )
    .unwrap();
    let version = version_of(&m);
    std::fs::write(m.join("CHANGELOG.md"), format!("# Log\n\n## {version}\n\n- Started.\n")).unwrap();
    let key = |name: &str| json(d.path(), &["keygen", name]).1["public"].as_str().unwrap().to_owned();
    let (publisher, store) = (key("mod.key"), key("store.key"));
    let package = format!("dist/mod-{version}-any.wmod");
    let catalog = d.path().join("catalog.json");
    let read = || -> Value { serde_json::from_str(&std::fs::read_to_string(&catalog).unwrap()).unwrap() };

    // A package that isn't signed isn't listed, and nothing is made of it.
    assert_eq!(witty(&m, &["pack"]).0, 0);
    let (code, v) = json(&m, &["catalog", "add", &package, "--catalog", "../catalog.json"]);
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6006")), "{v}");
    assert!(!catalog.exists());

    assert_eq!(witty(&m, &["pack", "--key", "../mod.key"]).0, 0);
    let (code, v) = json(&m, &["catalog", "add", &package, "--catalog", "../catalog.json", "--changelog", "CHANGELOG.md"]);
    assert_eq!(code, 0, "{v}");
    let c = read();
    let (module, listed) = (&c["modules"][0], &c["modules"][0]["versions"][0]);
    assert_eq!((c["format"].as_i64(), module["publisher"].as_str()), (Some(7), Some(publisher.as_str())), "{c}");
    assert_eq!((listed["changelog"].as_str(), listed["packages"][0]["platform"].as_str()), (Some("- Started."), Some("any-any")));
    assert_eq!(listed["packages"][0]["url"], format!("https://github.com/someone/mod/releases/download/v{version}/mod-{version}-any.wmod"));

    // The same package again replaces its entry.
    let (code, v) = json(&m, &["catalog", "add", &package, "--catalog", "../catalog.json", "--base", "https://dl.example.com"]);
    assert_eq!((code, v["added"][0]["replaced"].as_bool()), (0, Some(true)), "{v}");
    assert_eq!(read()["modules"][0]["versions"][0]["packages"].as_array().unwrap().len(), 1);

    // A catalogue is checked whole, and only the store's key makes it one.
    fn args<'a>(more: &[&'a str]) -> Vec<&'a str> {
        [&["catalog"][..], more, &["--catalog", "../catalog.json"]].concat()
    }
    let (code, v) = json(&m, &args(&["check"]));
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6006")), "{v}");
    assert_eq!(witty(&m, &[&args(&["sign"])[..], &["--key", "../store.key"]].concat()).0, 0);
    let (code, v) = json(&m, &args(&["check"]));
    assert_eq!((code, v["public"].as_str(), v["versions"].as_u64()), (0, Some(store.as_str()), Some(1)), "{v}");
    assert_eq!(witty(&m, &[&args(&["check"])[..], &["--pub", &store]].concat()).0, 0);
    assert_eq!(witty(&m, &[&args(&["check"])[..], &["--pub", &publisher]].concat()).0, 1);

    // Changed after it was signed.
    let signed = std::fs::read_to_string(&catalog).unwrap();
    std::fs::write(&catalog, signed.replace("- Started.", "- Started!")).unwrap();
    let (code, v) = json(&m, &args(&["check"]));
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6006")), "{v}");
    std::fs::write(&catalog, &signed).unwrap();

    // Another key can't speak for the module.
    key("other.key");
    assert_eq!(witty(&m, &["pack", "--key", "../other.key"]).0, 0);
    let (code, v) = json(&m, &["catalog", "add", &package, "--catalog", "../catalog.json"]);
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6020")), "{v}");
    assert_eq!(std::fs::read_to_string(&catalog).unwrap(), signed);
    assert_eq!(witty(&m, &["catalog", "add", "--catalog", "../catalog.json"]).0, 2);
    assert_eq!(witty(&m, &["schema", "catalog"]).0, 0);
}

#[test]
fn check_can_ask_whether_a_server_is_in_the_range() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "mod", "-t", "view"]).0, 0);
    let m = d.path().join("mod");
    let range = serde_json::from_str::<Value>(&std::fs::read_to_string(m.join("witty.json")).unwrap()).unwrap()["server"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(range.starts_with(">=0.10"), "{range}");
    assert_eq!(witty(&m, &["check", "--strict", "--server", "0.10.9-alpha"]).0, 0);
    let (code, v) = json(&m, &["check", "--server", "0.9.5-alpha"]);
    // A new module also has the note that it is unfinished.
    let found = v["diagnostics"].as_array().unwrap().iter().find(|d| d["severity"] == "error").unwrap();
    assert_eq!((code, found["code"].as_str(), found["pointer"].as_str()), (1, Some("WM6021"), Some("/server")), "{v}");
    // Without it nothing is asked, and a version that isn't one is a mistake in the command.
    assert_eq!(witty(&m, &["check"]).0, 0);
    assert_eq!(witty(&m, &["check", "--server", "soon"]).0, 2);
}

#[test]
fn a_new_module_has_its_workflows_and_old_ones_can_be_given_them() {
    let d = tempfile::tempdir().unwrap();
    let (code, v) = json(d.path(), &["new", "fresh"]);
    assert_eq!(code, 0, "{v}");
    let files: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    for f in [".github/workflows/ci.yml", ".github/workflows/release.yml", ".github/workflows/withdraw.yml", ".gitignore"] {
        assert!(files.contains(&f), "{files:?}");
    }
    let m = d.path().join("fresh");
    // Already as it should be.
    assert_eq!(json(&m, &["workflows"]).1["files"], serde_json::json!([]));
    // A module that has its own is not written over, and nothing else is touched.
    let ci = m.join(".github/workflows/ci.yml");
    std::fs::write(&ci, "mine\n").unwrap();
    let (code, v) = json(&m, &["workflows"]);
    assert_eq!((code, v["diagnostics"][0]["code"].as_str()), (1, Some("WM6004")), "{v}");
    assert_eq!(std::fs::read_to_string(&ci).unwrap(), "mine\n");
    let (code, v) = json(&m, &["workflows", "--force"]);
    assert_eq!((code, &v["files"]), (0, &serde_json::json!([".github/workflows/ci.yml"])), "{v}");
    assert_ne!(std::fs::read_to_string(&ci).unwrap(), "mine\n");
}

#[test]
fn the_changelog_gives_the_text_of_a_version() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("CHANGELOG.md"), "# Changes\n\n## [0.2.0] - 2026-01-02\n\n- Faster.\n\n## 0.1.0\n\n- First.\n").unwrap();
    let (code, out, _) = witty(d.path(), &["changelog", "0.2.0"]);
    assert_eq!((code, out.trim()), (0, "- Faster."));
    // The tag's own name works too.
    assert_eq!(witty(d.path(), &["changelog", "v0.1.0"]).1.trim(), "- First.");
    assert_eq!(witty(d.path(), &["changelog", "0.3.0"]).0, 1);
    std::fs::remove_file(d.path().join("CHANGELOG.md")).unwrap();
    assert_eq!(witty(d.path(), &["changelog", "0.1.0"]).0, 3);
}

#[test]
fn signing_a_made_package_adds_the_signature_and_nothing_else() {
    let d = tempfile::tempdir().unwrap();
    // A module with no program, so nothing is built.
    let m = d.path().join("mod");
    std::fs::create_dir(&m).unwrap();
    std::fs::write(m.join("icon.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"/>"#).unwrap();
    std::fs::write(
        m.join("witty.json"),
        r#"{"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha","icon":"icon.svg"}"#,
    )
    .unwrap();
    let (code, out, err) = witty(&m, &["pack"]);
    assert_eq!(code, 0, "{out}{err}");
    let package = std::fs::read_dir(m.join("dist")).unwrap().next().unwrap().unwrap().path();
    let unsigned = names(&package);
    assert!(!unsigned.iter().any(|n| n.contains("SIGNATURE")), "{unsigned:?}");
    let (code, _, err) = witty(&m, &["verify", package.to_str().unwrap()]);
    assert_ne!(code, 0, "{err}");

    let key = d.path().join("k.key");
    assert_eq!(witty(d.path(), &["keygen", key.to_str().unwrap()]).0, 0);
    let (code, out, err) = witty(d.path(), &["sign", package.to_str().unwrap(), "--key", key.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let signed = names(&package);
    // Every file, with the same bytes, and one more.
    assert_eq!(signed.len(), unsigned.len() + 1, "{unsigned:?} {signed:?}");
    assert!(unsigned.iter().all(|n| signed.contains(n)));
    assert_eq!(witty(d.path(), &["verify", package.to_str().unwrap()]).0, 0);
}

/// Every file of a package with a digest of what is in it.
fn names(package: &Path) -> Vec<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(package).unwrap()).unwrap();
    let mut all: Vec<String> = (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes).unwrap();
            // The name and what it holds, so a changed file counts as another one.
            format!(
                "{} {:x}",
                f.name().unwrap(),
                bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
            )
        })
        .collect();
    all.sort();
    all
}

#[test]
fn check_takes_several_module_folders() {
    let d = tempfile::tempdir().unwrap();
    for name in ["first", "second"] {
        assert_eq!(witty(d.path(), &["new", name, "-t", "screens"]).0, 0);
    }
    assert_eq!(witty(d.path(), &["check", "first", "second"]).0, 0);
    std::fs::write(d.path().join("second/witty.json"), "{}").unwrap();
    let (code, _, text) = witty(d.path(), &["check", "first", "second"]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("second/witty.json:1:1: error") && !text.contains("first/witty.json:1:1: error"), "{text}");
}

#[test]
fn pack_puts_packages_where_asked_and_sign_takes_the_key_of_the_home_folder() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty(d.path(), &["new", "shelf", "-t", "screens"]).0, 0);
    let (code, _, err) = witty(d.path(), &["-C", "shelf", "pack", "--all", "--out", "release"]);
    assert_eq!(code, 0, "{err}");
    let made: Vec<_> = std::fs::read_dir(d.path().join("release")).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(made.len(), 1, "{made:?}");
    assert!(made[0].to_string_lossy().ends_with("-any.wmod"));
    let file = made[0].to_string_lossy().into_owned();
    let home = d.path().join("home");
    std::fs::create_dir_all(home.join(".witty")).unwrap();
    let sign = || {
        let o = Command::new(env!("CARGO_BIN_EXE_witty"))
            .args(["sign", &file])
            .current_dir(d.path())
            .env_remove("WITTY_KEY")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("CI", "1")
            .output()
            .unwrap();
        o.status.code().unwrap()
    };
    // A home with no key: said, and nothing is signed.
    assert_eq!(sign(), 2);
    assert_eq!(witty(d.path(), &["keygen", "home/.witty/release.key"]).0, 0);
    assert_eq!(sign(), 0);
    assert_eq!(witty(d.path(), &["verify", &file]).0, 0);
}

/// The names of the packages in a module's `dist/`.
fn packages(module: &Path) -> Vec<String> {
    let mut all: Vec<String> =
        std::fs::read_dir(module.join("dist")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

const HEAD: &str = r#""id":"shelf","name":"Shelf","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha""#;

/// A view alone has no program, so one package is for every system.
#[test]
fn a_module_of_a_view_is_one_package_for_every_system() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("web")).unwrap();
    std::fs::write(d.path().join("web/index.html"), "<p>hi").unwrap();
    std::fs::write(d.path().join("witty.json"), format!(r#"{{{HEAD},"views":{{"home":{{"root":"web","fallback":false}}}}}}"#)).unwrap();
    let (code, _, err) = witty(d.path(), &["pack", "--all"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(packages(d.path()), ["shelf-1.0.0-any.wmod"]);
}

/// A testing or nightly build has a date and its line in the package, and the source has neither.
#[test]
fn a_testing_build_is_packed_and_listed_with_its_date() {
    let d = tempfile::tempdir().unwrap();
    let text = format!(r#"{{{HEAD},"summary":"Holds things.","repo":"someone/shelf"}}"#);
    std::fs::write(d.path().join("witty.json"), &text).unwrap();
    assert_eq!(witty(d.path(), &["keygen", "a.key"]).0, 0);
    let (code, v) = json(d.path(), &["pack", "--channel", "testing", "--date", "2026-12-22", "--build", "2", "--key", "a.key"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!((&v["version"], &v["channel"], &v["line"]), (&"2026.12.22-testing.2".into(), &"testing".into(), &"1.0".into()));
    assert_eq!(packages(d.path()), ["shelf-2026.12.22-testing.2-any.wmod"]);
    assert_eq!(std::fs::read_to_string(d.path().join("witty.json")).unwrap(), text);
    let file = "dist/shelf-2026.12.22-testing.2-any.wmod";
    let (_, v) = json(d.path(), &["verify", file]);
    assert_eq!((&v["version"], &v["line"]), (&"2026.12.22-testing.2".into(), &"1.0".into()));
    let (code, v) = json(d.path(), &["catalog", "add", file, "--catalog", "catalog.json"]);
    assert_eq!((code, &v["added"][0]["channel"]), (0, &"testing".into()), "{v}");
    // Today, when no day is given.
    let (code, v) = json(d.path(), &["pack", "--channel", "nightly", "--build", "1"]);
    assert_eq!((code, &v["channel"]), (0, &"nightly".into()), "{v}");
    // A release has a number, a build is counted from 1, and it can't be left out.
    for bad in [
        &["pack", "--channel", "beta", "--build", "1"][..],
        &["pack", "--channel", "testing"],
        &["pack", "--channel", "testing", "--build", "0"],
        &["pack", "--channel", "testing", "--build", "1", "--date", "2026-02-30"],
        &["pack", "--build", "1"],
    ] {
        assert_eq!(witty(d.path(), bad).0, 2, "{bad:?}");
    }
    // A server whose version is a date is known by its line.
    assert_eq!(witty(d.path(), &["check", "--server", "2026.12.22-testing.1", "--line", "0.10"]).0, 0);
    assert_eq!(witty(d.path(), &["check", "--server", "2026.12.22-testing.1", "--line", "0.9"]).0, 1);
    assert_eq!(witty(d.path(), &["check", "--server", "2026.12.22-testing.1"]).0, 2);
}

/// A program that something else than cargo builds is told what to build for and where to put it,
/// and each system has its own package.
#[cfg(unix)]
#[test]
fn a_command_build_makes_a_package_for_each_system_named() {
    let d = tempfile::tempdir().unwrap();
    let manifest = format!(
        r#"{{{HEAD},"processes":{{"main":{{"limits":{{"memory":"8MB","cpu":0.1}}}}}},"build":{{"main":{{"kind":"command","command":["sh","-c","echo $WITTY_OS $WITTY_ARCH > \"$WITTY_OUT\""]}}}}}}"#
    );
    std::fs::write(d.path().join("witty.json"), manifest).unwrap();
    let (code, _, err) = witty(d.path(), &["pack", "--platform", "linux-arm64,macos-x64,windows-x64"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(packages(d.path()), ["shelf-1.0.0-linux-arm64.wmod", "shelf-1.0.0-macos-x64.wmod", "shelf-1.0.0-windows-x64.wmod"]);
}

/// A helper that was built elsewhere has programs for some systems: `--all` leaves out the others,
/// and naming one of them is refused.
#[test]
fn packing_every_system_leaves_out_those_with_no_program() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("bundled/linux-x64")).unwrap();
    std::fs::write(d.path().join("bundled/linux-x64/main"), b"\x7fELF program").unwrap();
    std::fs::write(d.path().join("LICENCE.txt"), "Words.").unwrap();
    let manifest = format!(
        r#"{{{HEAD},"processes":{{"main":{{"helper":true,"limits":{{"memory":"8MB","cpu":0.1}}}}}},"bundled":[{{"name":"part","version":"1","license":"MIT",
        "source":"https://example.org/part-1.tar.xz","text":"LICENCE.txt","files":{{"linux-x64":["bundled/linux-x64/main"]}}}}]}}"#
    );
    std::fs::write(d.path().join("witty.json"), manifest).unwrap();
    assert_eq!(witty(d.path(), &["pack", "--platform", "windows-x64"]).0, 1);
    let (code, _, err) = witty(d.path(), &["pack", "--all"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("Left out windows-x64"), "{err}");
    assert_eq!(packages(d.path()), ["shelf-1.0.0-linux-x64.wmod"]);
}
