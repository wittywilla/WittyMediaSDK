// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Finds dependencies that are too much for a small computer. These are warnings: what counts in
//! the end is what `witty test` measures.

use crate::{WM6009, WM6030};
use std::path::Path;
use toml::{Table, Value};
use witty_diag::Diagnostic;

/// Crates that carry a browser or another language's runtime, and what to do instead.
const HEAVY: &[(&[&str], &str)] = &[
    (
        &["chromiumoxide", "headless_chrome", "fantoccini", "thirtyfour"],
        "It runs a whole browser. Ask the site's API, or read its page, over HTTP.",
    ),
    (&["tauri", "wry", "tao", "eframe", "iced", "slint"], "A module has no window. Show pages with SDUI or a view."),
    (&["deno_core", "v8", "rusty_v8", "pyo3", "mlua", "wasmtime"], "It starts another language's runtime. Write that part in Rust."),
    (&["polars", "datafusion", "duckdb"], "It is made for large data on large machines. Page through it, and keep what is needed."),
];

/// Looks at the module's own `Cargo.toml`. One that can't be read is Cargo's to report.
pub fn check(dir: &Path) -> Vec<Diagnostic> {
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    let Ok(all) = text.parse::<Table>() else { return vec![] };
    let mut out = vec![];
    let mut found = |name: &str, message: String, fix: &str| {
        let mut d = Diagnostic::new(&WM6009, message).at("Cargo.toml", "").fix(fix).warning();
        let at = text.lines().position(|l| l.trim_start().strip_prefix(name).is_some_and(|r| r.trim_start().starts_with(['=', '.'])));
        d.line = at.map_or(0, |i| i as u32 + 1);
        out.push(d);
    };
    for (name, dep) in all.get("dependencies").and_then(Value::as_table).into_iter().flatten() {
        let real = dep.get("package").and_then(Value::as_str).unwrap_or(name);
        if let Some((_, fix)) = HEAVY.iter().find(|(names, _)| names.contains(&real)) {
            found(name, format!("{real} is heavy"), fix);
        }
        let has = |f: &str| dep.get("features").and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(f)));
        if real == "tokio" && (has("full") || has("rt-multi-thread")) {
            let fix = "Use the features macros and rt, with #[tokio::main(flavor = \"current_thread\")]. Put heavy work in spawn_blocking.";
            found(name, "tokio starts a thread for every core".into(), fix);
        }
    }
    // A program built for size runs slower; speed is what a small computer needs.
    let release = all.get("profile").and_then(|p| p.get("release"));
    if let Some(level @ ("s" | "z")) = release.and_then(|r| r.get("opt-level")).and_then(Value::as_str) {
        let mut d = Diagnostic::new(&WM6030, format!("the release profile builds for size (opt-level = \"{level}\")"))
            .at("Cargo.toml", "")
            .fix("Take opt-level out of [profile.release] (or set 3). Keep lto and codegen-units = 1.")
            .warning();
        let at = text.lines().position(|l| l.trim_start().starts_with("opt-level"));
        d.line = at.map_or(0, |i| i as u32 + 1);
        out.push(d);
    }
    out
}

#[cfg(test)]
#[test]
fn heavy_dependencies_are_named_with_their_line() {
    let d = tempfile::tempdir().unwrap();
    let put = |t: &str| std::fs::write(d.path().join("Cargo.toml"), t).unwrap();
    put(
        "[dependencies]\nserde = \"1\"\nweb = { package = \"wry\", version = \"1\" }\ntokio = { version = \"1\", features = [\"full\"] }\n",
    );
    let found: Vec<_> = check(d.path()).into_iter().map(|d| (d.code, d.line)).collect();
    assert_eq!(found, [("WM6009".to_owned(), 4), ("WM6009".to_owned(), 3)]);
    put("[dependencies]\ntokio = { version = \"1\", features = [\"rt\"] }\n");
    assert!(check(d.path()).is_empty());
    put("[");
    assert!(check(d.path()).is_empty());
    put("[profile.release]\nopt-level = \"z\"\nlto = true\n");
    let found: Vec<_> = check(d.path()).into_iter().map(|d| (d.code, d.line)).collect();
    assert_eq!(found, [("WM6030".to_owned(), 2)]);
    put("[profile.release]\nopt-level = 3\nlto = true\n");
    assert!(check(d.path()).is_empty());
}
