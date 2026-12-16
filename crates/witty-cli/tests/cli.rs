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
    assert!(private.contains("PRIVATE KEY") && !v.to_string().contains("PRIVATE"));
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(d.path().join("a.key")).unwrap().permissions()) & 0o777, 0o600);
    assert_eq!(witty(d.path(), &["keygen", "a.key"]).0, 3);
    assert_eq!(std::fs::read_to_string(d.path().join("a.key")).unwrap(), private);
}
