// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module in an app: files opened straight from the disk, and what is kept of them.

use serde_json::json;
use std::{collections::BTreeMap, path::Path};
use witty_app::{App, Kept, Look, Setup, Taken};
use witty_host::Recorded;

/// An app of a module that takes every `.letter` and has no program.
fn app(at: &Path, name: &str) -> App {
    let (dir, data) = (at.join("module"), at.join(name));
    std::fs::create_dir_all(&dir).unwrap();
    let m = json!({"$schema": "https://witty.example/manifest.json", "id": "sample", "name": "Sample", "version": "1.0.0", "publisher": "Someone",
        "license": "MIT", "declares": {"mediaKinds": [{"id": "letter", "label": "Letter"}]},
        "extends": {"scan": {"libraryKinds": ["letters"], "extensions": [".letter"], "identify": false, "describe": false}}});
    let setup = Setup::with(dir, serde_json::from_value(m).unwrap(), None, BTreeMap::new(), BTreeMap::new(), Some(data)).unwrap();
    App::start(setup).unwrap()
}

fn letter(at: &Path, folder: &str, words: &str) -> std::path::PathBuf {
    let d = at.join(folder);
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("one.letter");
    std::fs::write(&f, words).unwrap();
    f
}

fn item(route: &str) -> &str {
    route.rsplit('/').next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_opens_with_no_folder_and_is_the_same_the_next_time() {
    let t = tempfile::tempdir().unwrap();
    let a = app(t.path(), "data");
    let f = letter(t.path(), "far", "Hello");
    let route = a.open(&f).await.unwrap();
    assert!(a.folders().is_empty(), "its folder is none of the person's");
    assert_eq!(a.visit(&route, &Look::default()).await.unwrap().title(), "one");
    a.stop().await;
    assert_eq!(app(t.path(), "data").open(&f).await.unwrap(), route);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_module_does_not_read_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let a = app(t.path(), "data");
    let other = t.path().join("a.exe");
    std::fs::write(&other, "x").unwrap();
    assert_eq!(a.open(&other).await.unwrap_err().status, 415);
    assert_eq!(a.open(&t.path().join("gone.letter")).await.unwrap_err().status, 404);
    assert_eq!(a.open(t.path()).await.unwrap_err().status, 415, "nor is a folder a file");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_kept_goes_to_another_app_and_waits_there_for_its_file() {
    let t = tempfile::tempdir().unwrap();
    let (one, two) = (app(t.path(), "one"), app(t.path(), "two"));
    let route = one.open(&letter(t.path(), "here", "Hello")).await.unwrap();
    let at = "2026-01-02T03:04:05Z".parse().ok();
    one.host().put_history(&one.person().id, item(&route), Recorded { position: Some(12.0), done: Some(false), at }).unwrap();
    let kept: Kept = serde_json::from_value(serde_json::to_value(one.export().await.unwrap()).unwrap()).unwrap();
    assert_eq!(two.import(kept).await.unwrap(), Taken { items: 0, waiting: 1 });
    // The same letter in another folder.
    let there = two.open(&letter(t.path(), "there", "Hello")).await.unwrap();
    assert_ne!(item(&there), item(&route));
    assert_eq!(two.host().history(&two.person().id)[item(&there)].position, Some(12.0));
    assert_eq!(two.import(Kept::default()).await.unwrap_err().status, 400, "what isn't the format is refused");
}
