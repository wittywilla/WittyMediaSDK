// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Folder libraries and the people a host has: what an app that embeds WittyHost runs on.

use axum::body::to_bytes;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Duration};
use witty::{
    Cx, Module,
    host::{GetItemParams, Item, ListItemsParams, ReadItemFileParams, ReadScanFileParams},
    web::{HeaderMap, header},
};
use witty_host::{Options, WittyHost, people};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    let m = Module::new()
        .identify(|cx: Cx, f| async move {
            // A .rom is a game, named by its first four bytes, which it reads from the scan; a .cue is a
            // game whose data file lies beside it.
            if f.path.ends_with(".cue") {
                let files = vec!["disc.bin".to_owned()];
                return Ok(witty::module::Identified { claim: true, kind: Some("game".into()), files, ..Default::default() });
            }
            let q = ReadScanFileParams { library: f.library, path: f.path, range: "bytes=0-3".into() };
            let part = cx.host().read_scan_file(&q, HeaderMap::new()).await?;
            let bytes = to_bytes(part.into_body(), 16).await.unwrap_or_default();
            let title = Some(String::from_utf8_lossy(&bytes).into_owned());
            Ok(witty::module::Identified { claim: true, kind: Some("game".into()), title, ..Default::default() })
        })
        .describe(|_, d| async move {
            let fields = BTreeMap::from([("console".to_owned(), json!("sample"))]);
            Ok(witty::module::Described { year: Some(1999), fields, title: (d.kind != "game").then(|| "not a game".into()) })
        })
        .event("library.scan.finished", |_, _| async { Ok(()) });
    let _ = m.run().await;
}

fn start(change: impl FnOnce(Options) -> Options) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let permission = |c: &str| json!({"capability": c, "why": "The test needs it."});
    let permissions: Vec<Value> = ["library.read", "media.read", "library.write"].map(permission).into();
    let m = json!({"id":"games","name":"Games","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": permissions,
        "extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"describe":true,"extensions":[".rom",".cue"]}},
        "events":{"subscribe":["library.scan.finished"]}});
    std::fs::write(dir.path().join("witty.json"), m.to_string()).unwrap();
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let child: Vec<String> = [&exe, "--exact", "child", "--nocapture"].map(Into::into).into();
    let o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, BTreeMap::from([("main".to_owned(), child)]));
    (dir, WittyHost::start(change(o)).unwrap())
}

fn put(root: &Path, files: &[(&str, &[u8])]) {
    for (p, b) in files {
        let f = root.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b).unwrap();
    }
}

/// A folder of games: two cartridges, a disc with its data file, and what isn't a game.
fn games() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let big: Vec<u8> = b"BIGG".iter().copied().chain((0..(3 << 20)).map(|i| (i % 251) as u8)).collect();
    put(
        d.path(),
        &[
            ("a.rom", b"ABCD and the rest"),
            ("more/big.rom", &big),
            ("disc/game.cue", b"FILE \"DISC.BIN\" BINARY"),
            ("disc/DISC.BIN", b"data of the disc"),
            ("readme.txt", b"not a game"),
            (".hidden.rom", b"HIDE"),
        ],
    );
    d
}

/// The items of a library, by title, once there are `n` of them.
async fn items(h: &WittyHost, library: &str, n: usize) -> Vec<Item> {
    let q = ListItemsParams { library: Some(library.into()), ..Default::default() };
    let mut found = vec![];
    for _ in 0..500 {
        found = h.client(None).list_items(&q).await.unwrap().items;
        if found.len() == n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    found.sort_by(|a, b| a.title.cmp(&b.title));
    found
}

/// The data of each `library.scan.finished` the module was sent, once there are `n`.
async fn finished(h: &WittyHost, n: usize) -> Vec<Value> {
    let seen = || {
        let all = h.record().since(0).into_iter().filter(|e| e.data["type"] == "library.scan.finished");
        all.map(|e| e.data["data"].clone()).collect::<Vec<_>>()
    };
    for _ in 0..500 {
        if seen().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    seen()
}

async fn library_of(h: &WittyHost, kind: &str) -> String {
    let all = h.client(None).list_libraries().await.unwrap().libraries;
    all.into_iter().find(|l| l.kind == kind).unwrap_or_else(|| panic!("no library of {kind}")).id
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_library_is_scanned_with_the_modules_hooks_and_holds_items_of_their_kind() {
    let folder = games();
    let (_d, h) = start(|o| o.folder_library("Games", "games", folder.path()));
    let id = library_of(&h, "games").await;
    let found = items(&h, &id, 3).await;
    // The library is of kind games, and its items are games, as the identify hook says.
    let titles: Vec<(&str, &str)> = found.iter().map(|i| (i.title.as_str(), i.kind.as_str())).collect();
    assert_eq!(titles, [("ABCD", "game"), ("BIGG", "game"), ("game", "game")]);
    // The describe hook gave each a year and a field, under the module's name.
    assert!(found.iter().all(|i| i.year == Some(1999) && i.fields.get("games.console") == Some(&json!("sample"))), "{found:?}");
    // The disc is one item: the sheet, then the file it names, with the name it really has.
    // A title that is really there has a whole number for its id, as a server's has, and nothing made up about it.
    for i in &found {
        assert!(i.id.parse::<i64>().is_ok_and(|n| (1..1 << 53).contains(&n)), "{}", i.id);
        let asked = h.client(None).get_item(&i.id, &GetItemParams { detail: Some(true), ..Default::default() }).await.unwrap();
        let d = asked.detail.unwrap();
        assert!(
            d.certificate.is_none() && d.score.is_none() && d.min_age.is_none() && d.genres.is_empty() && d.collections.is_empty(),
            "{d:?}"
        );
    }
    let disc = found.iter().find(|i| i.title == "game").unwrap();
    let paths: Vec<&str> = disc.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["disc/game.cue", "disc/DISC.BIN"]);
    assert_eq!(disc.files[1].size, 16);
    assert_eq!(disc.files[0].folder.as_deref(), Some("disc"), "the folder of the library it is in");
    // Only the folder library: none of the made-up ones.
    let all = h.client(None).list_libraries().await.unwrap().libraries;
    assert_eq!(all.len(), 1, "{all:?}");
    let l = &all[0];
    assert_eq!((l.name.as_str(), l.item_count, l.scanning), ("Games", 3, false));
    assert!(l.last_scan_at.is_some());
    assert_eq!(l.paths, [folder.path().canonicalize().unwrap().to_string_lossy().into_owned()], "the folder, for library.write");
    let done = finished(&h, 1).await;
    assert_eq!((&done[0]["library"], &done[0]["added"], &done[0]["removed"]), (&json!(id), &json!(3), &json!(0)));
    // Scanned again with nothing changed, nothing is added, changed or removed.
    let again = h.rescan(&id).await.unwrap();
    assert_eq!((again.added.len(), again.changed.len(), again.removed.len()), (0, 0, 0));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_a_folder_library_is_streamed_from_the_disk_in_parts() {
    let folder = games();
    let (_d, h) = start(|o| o.folder_library("Games", "games", folder.path()));
    let id = library_of(&h, "games").await;
    let big = items(&h, &id, 3).await.into_iter().find(|i| i.title == "BIGG").unwrap();
    let all = std::fs::read(folder.path().join("more/big.rom")).unwrap();
    assert_eq!(big.files[0].size, all.len() as i64);
    let c = h.client(None);
    let mut range = HeaderMap::new();
    range.insert(header::RANGE, "bytes=2000000-2000009".parse().unwrap());
    let r = c.read_item_file(&big.id, 0, &ReadItemFileParams::default(), range).await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()[header::CONTENT_RANGE], format!("bytes 2000000-2000009/{}", all.len()));
    assert_eq!(to_bytes(r.into_body(), 1 << 10).await.unwrap().as_ref(), &all[2_000_000..2_000_010]);
    // The end of it, and all of it.
    let mut range = HeaderMap::new();
    range.insert(header::RANGE, "bytes=-4".parse().unwrap());
    let r = c.read_item_file(&big.id, 0, &ReadItemFileParams::default(), range).await.unwrap();
    assert_eq!(to_bytes(r.into_body(), 1 << 10).await.unwrap().as_ref(), &all[all.len() - 4..]);
    let r = c.read_item_file(&big.id, 0, &ReadItemFileParams::default(), HeaderMap::new()).await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_LENGTH].to_str().unwrap()), (200, all.len().to_string().as_str()));
    assert_eq!(to_bytes(r.into_body(), 8 << 20).await.unwrap().as_ref(), all.as_slice());
    // A part past the end is 416; a file of the disc by its path.
    let mut range = HeaderMap::new();
    range.insert(header::RANGE, format!("bytes={}-", all.len()).parse().unwrap());
    let r = c.read_item_file(&big.id, 0, &ReadItemFileParams::default(), range).await.unwrap_err();
    assert_eq!((r.status, r.code.as_str()), (416, "WM3002"), "{r}");
    let disc = c.list_items(&ListItemsParams { library: Some(id), q: Some("game".into()), ..Default::default() }).await.unwrap().items;
    let q = ReadItemFileParams { path: Some("disc/DISC.BIN".into()), ..Default::default() };
    let r = c.read_item_file(&disc[0].id, 0, &q, HeaderMap::new()).await.unwrap();
    assert_eq!(to_bytes(r.into_body(), 1 << 10).await.unwrap().as_ref(), b"data of the disc");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_library_is_scanned_again_when_its_files_change() {
    let folder = games();
    let (_d, h) = start(|o| o.folder_library("Games", "games", folder.path()).rescan_after(Duration::from_millis(200)));
    let id = library_of(&h, "games").await;
    assert_eq!(items(&h, &id, 3).await.len(), 3);
    finished(&h, 1).await;
    put(folder.path(), &[("new/c.rom", b"NEW! game")]);
    let now = items(&h, &id, 4).await;
    assert!(now.iter().any(|i| i.title == "NEW!"), "{now:?}");
    let done = finished(&h, 2).await;
    assert!(done.iter().any(|d| d["added"] == 1), "{done:?}");
    // A file that goes takes its item with it.
    std::fs::remove_file(folder.path().join("a.rom")).unwrap();
    let now = items(&h, &id, 3).await;
    assert!(!now.iter().any(|i| i.title == "ABCD"), "{now:?}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_library_is_added_and_removed_while_the_host_runs() {
    let (_d, h) = start(|o| o.rescan_after(Duration::from_millis(100)));
    // The made-up libraries are there until a folder library is given at the start.
    assert!(h.client(None).list_libraries().await.unwrap().libraries.iter().any(|l| l.id == "101"));
    let folder = games();
    let l = h.add_folder_library("Games", "games", folder.path()).await.unwrap();
    assert_eq!((l.name.as_str(), l.kind.as_str(), l.item_count), ("Games", "games", 3));
    assert_eq!(h.add_folder_library("Again", "games", folder.path()).await.unwrap_err().status, 409, "a folder is one library");
    // The kind is one the module scans, and the folder is one.
    assert_eq!(h.add_folder_library("Movies", "movies", folder.path()).await.unwrap_err().status, 400);
    assert_eq!(h.add_folder_library("None", "games", &folder.path().join("nope")).await.unwrap_err().status, 400);
    assert_eq!(h.add_folder_library("A file", "games", &folder.path().join("a.rom")).await.unwrap_err().status, 400);

    h.remove_library(&l.id).unwrap();
    assert!(!h.client(None).list_libraries().await.unwrap().libraries.iter().any(|x| x.id == l.id));
    assert!(items(&h, &l.id, 0).await.is_empty());
    assert_eq!(h.rescan(&l.id).await.unwrap_err().status, 404);
    // Its folder is no longer watched.
    put(folder.path(), &[("late.rom", b"LATE")]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(items(&h, &l.id, 0).await.is_empty());
    assert!(h.client(None).get_item(&format!("{}-x", l.id), &GetItemParams::default()).await.is_err());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_has_the_people_it_is_given_or_only_its_owner() {
    let (_d, h) = start(|o| o.owner_only("Pat"));
    let all = h.people();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].name.as_str(), all[0].admin, all[0].limited, all[0].limits.len()), ("Pat", true, false, 0));
    h.stop().await;

    let mut kid = people()[1].clone();
    kid.name = "Kid".into();
    let (_d, h) = start(|o| o.people(vec![kid.clone()]));
    assert_eq!(h.people(), [kid]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_has_nothing_made_up() {
    let (_d, h) = start(|o| o.as_app().owner_only("Pat"));
    let me = h.people().remove(0);
    let c = h.client(Some(&me));
    assert!(c.list_libraries().await.unwrap().libraries.is_empty(), "no library until a folder is added");
    assert!(h.image_url("http://127.0.0.1:1", &me, "1", "poster", None).is_err(), "no made-up item");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_says_an_item_has_no_picture_instead_of_drawing_one() {
    let folder = games();
    let (_d, h) = start(|o| o.as_app().owner_only("Pat").folder_library("Games", "games", folder.path()));
    finished(&h, 1).await;
    let me = h.people().remove(0);
    let library = library_of(&h, "games").await;
    let item = items(&h, &library, 1).await.remove(0);
    let url = h.image_url("http://127.0.0.1:1", &me, &item.id, "poster", None).unwrap();
    let ticket = url.split_once("ticket=").unwrap().1.to_owned();
    assert_eq!(h.picture(&item.id, &ticket).unwrap_err().status, 404);
    h.stop().await;
}
