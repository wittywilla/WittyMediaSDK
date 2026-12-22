// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module that writes files into libraries needs of the Host API: `putLibraryFile` and
//! `deleteLibraryFile` (capability `library.files.write`), a rating on a held library's entries,
//! and a job that first runs a while after the module starts.

use axum::{
    body::{Body, Bytes},
    http::{Request, header},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};
use witty::{
    Module, Problem,
    files::{Written, write, write_body, write_from},
    host::{AllowedRequest, GetItemParams, HostClient, LibraryEntry, LibraryNew, ListItemsParams, RatingValue},
};
use witty_host::{Options, WittyHost, people};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    let m = Module::new().job("tidy", |_, _| async { Ok::<(), Problem>(()) }).job("often", |_, _| async { Ok::<(), Problem>(()) });
    let _ = m.run().await;
}

fn permission(c: &str) -> Value {
    json!({"capability": c, "why": "The test needs it."})
}

fn start(more: Value, change: impl FnOnce(&mut Options)) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let permissions = ["library.read", "library.write", "library.files.write", "jobs"].map(permission);
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","settings":"settings.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": permissions});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let settings =
        json!({"type":"object","properties":{"radio":{"type":"string","format":"library","x-witty-access":"write","default":""}}});
    for (name, text) in [("witty.json", m.to_string()), ("settings.json", settings.to_string())] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let commands = BTreeMap::from([("main".to_owned(), [&exe, "--exact", "child", "--nocapture"].map(String::from).into())]);
    let mut o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, commands);
    change(&mut o);
    (dir, WittyHost::start(o).unwrap())
}

/// What a refused call came to: its status and code.
fn refused<T: std::fmt::Debug>(r: Result<T, Problem>) -> (u16, String) {
    let p = r.expect_err("it should have been refused");
    (p.status, p.code)
}

fn new(name: &str, folder: bool) -> LibraryNew {
    LibraryNew { name: name.into(), kind: "radio".into(), folder: Some(folder) }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    all.sort();
    all
}

async fn items_of(c: &HostClient, library: &str) -> Vec<witty::host::Item> {
    c.list_items(&ListItemsParams { library: Some(library.into()), ..Default::default() }).await.unwrap().items
}

fn added(w: Written) -> witty::host::Item {
    match w {
        Written::Added(i) => *i,
        Written::Pending => panic!("it should not be pending"),
    }
}

/// A body that never ends: of exactly the length it says it has, as far as the host can tell.
fn endless() -> Body {
    let first = futures_util::stream::once(async { Ok::<_, std::io::Error>(Bytes::from_static(b"x")) });
    Body::from_stream(first.chain(futures_util::stream::pending()))
}

async fn within<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), f).await.expect("it should have been answered at once")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_library_with_a_folder_takes_new_files_and_makes_items_of_them() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).expect("a folder of its own");
    assert!(folder.is_dir() && names_in(&folder).is_empty());

    let bytes: Vec<u8> = (0..=255).cycle().take(300_000).collect();
    let item = added(write(&c, &lib.id, "albums/one/track 01.flac", bytes.clone()).await.unwrap());
    assert_eq!(std::fs::read(folder.join("albums/one/track 01.flac")).unwrap(), bytes, "the bytes, folders made");
    assert_eq!((item.library.as_str(), item.kind.as_str(), item.title.as_str()), (lib.id.as_str(), "radio", "track 01"));
    assert_eq!((item.files[0].path.as_str(), item.files[0].size), ("albums/one/track 01.flac", 300_000));
    assert_eq!(items_of(&c, &lib.id).await.iter().map(|i| &i.id).collect::<Vec<_>>(), [&item.id]);

    // A file from a disk goes the same way, a piece at a time: and 2 MiB is more than one piece.
    let source = tempfile::NamedTempFile::new().unwrap();
    let big: Vec<u8> = (0..2_000_000_u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(source.path(), &big).unwrap();
    let second = added(write_from(&c, &lib.id, "café ☕/two.bin", source.path()).await.unwrap());
    assert_eq!(std::fs::read(folder.join("café ☕/two.bin")).unwrap(), big);
    assert_eq!((second.title.as_str(), second.files[0].size), ("two", 2_000_000));
    assert_eq!(items_of(&c, &lib.id).await.len(), 2);
    // An empty file is a file.
    added(write(&c, &lib.id, "empty", vec![]).await.unwrap());
    assert_eq!(std::fs::metadata(folder.join("empty")).unwrap().len(), 0);

    // Only a file the module wrote is taken away: the file and its item go.
    c.delete_library_file(&lib.id, "albums/one/track 01.flac").await.unwrap();
    assert!(!folder.join("albums/one/track 01.flac").exists());
    assert_eq!(items_of(&c, &lib.id).await.len(), 2);
    assert_eq!(refused(c.delete_library_file(&lib.id, "albums/one/track 01.flac").await), (404, "WM4001".into()), "gone");
    std::fs::write(folder.join("theirs.bin"), b"not the module's").unwrap();
    assert_eq!(refused(c.delete_library_file(&lib.id, "theirs.bin").await), (404, "WM4001".into()));
    assert!(folder.join("theirs.bin").exists(), "a file someone else put there stays");
    assert_eq!(refused(c.delete_library_file(&lib.id, "never").await), (404, "WM4001".into()));
    assert_eq!(refused(c.delete_library_file(&lib.id, "../theirs.bin").await), (400, "WM4010".into()));
    // It may be written again once it is gone.
    added(write(&c, &lib.id, "albums/one/track 01.flac", b"again".to_vec()).await.unwrap());

    // A library with no folder takes none; one that is taken away takes its written files' record with it.
    let bare = c.create_library(&new("Bare", false)).await.unwrap();
    assert_eq!(refused(write(&c, &bare.id, "a.bin", vec![1]).await), (409, "WM4044".into()));
    assert!(h.library_folder(&bare.id).is_none());
    c.delete_library(&lib.id).await.unwrap();
    assert_eq!(refused(write(&c, &lib.id, "a.bin", vec![1]).await), (404, "WM4001".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_that_leaves_the_folder_or_isn_t_plain_is_refused_and_nothing_is_written() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).unwrap();
    let outside = folder.parent().unwrap().join("outside.bin");
    let long = "n".repeat(256);
    let nine = "a/b/c/d/e/f/g/h/i";
    for bad in [
        "..",
        "../outside.bin",
        "a/../../outside.bin",
        "a/..",
        "a/../b",
        ".",
        "./a",
        "a/./b",
        "/etc/passwd",
        "/outside.bin",
        "a//b",
        "a/",
        "\\outside.bin",
        "a\\b",
        "..\\outside.bin",
        "C:\\x",
        "C:x",
        "a:b",
        "a\0b",
        long.as_str(),
        nine,
    ] {
        assert_eq!(refused(write(&c, &lib.id, bad, b"x".to_vec()).await), (400, "WM4010".into()), "{bad:?}");
    }
    assert!(names_in(&folder).is_empty() && !outside.exists(), "nothing was written or made: {:?}", names_in(&folder));
    // Eight names are the most, and a name of 255 bytes or fewer is fine.
    added(write(&c, &lib.id, "a/b/c/d/e/f/g/h", b"x".to_vec()).await.unwrap());
    added(write(&c, &lib.id, &"n".repeat(100), b"x".to_vec()).await.unwrap());
    // The same rules for taking away.
    for bad in ["..", "a/../b", "/etc/passwd", "a\\b", nine] {
        assert_eq!(refused(c.delete_library_file(&lib.id, bad).await), (400, "WM4010".into()), "{bad:?}");
    }
    h.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_in_the_way_is_never_followed() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("target.bin"), b"theirs").unwrap();
    // A folder that is a link to somewhere else, below the library's own folder.
    std::os::unix::fs::symlink(elsewhere.path(), folder.join("link")).unwrap();
    assert_eq!(refused(write(&c, &lib.id, "link/new.bin", b"x".to_vec()).await), (400, "WM4010".into()));
    assert_eq!(names_in(elsewhere.path()), ["target.bin"], "nothing came out of the folder");
    // A file that is a link, whether it leads anywhere or not.
    std::os::unix::fs::symlink(elsewhere.path().join("target.bin"), folder.join("file-link.bin")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("nothing"), folder.join("dangling.bin")).unwrap();
    for name in ["file-link.bin", "dangling.bin", "link"] {
        assert_eq!(refused(write(&c, &lib.id, name, b"x".to_vec()).await), (400, "WM4010".into()), "{name}");
    }
    assert_eq!(std::fs::read(elsewhere.path().join("target.bin")).unwrap(), b"theirs");
    assert!(!elsewhere.path().join("nothing").exists());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_never_replaced() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).unwrap();
    added(write(&c, &lib.id, "a/one.bin", b"first".to_vec()).await.unwrap());
    assert_eq!(refused(write(&c, &lib.id, "a/one.bin", b"second".to_vec()).await), (409, "WM4043".into()));
    assert_eq!(std::fs::read(folder.join("a/one.bin")).unwrap(), b"first");
    // A file where a folder would go, and a folder where the file would.
    assert_eq!(refused(write(&c, &lib.id, "a/one.bin/two.bin", b"x".to_vec()).await), (409, "WM4043".into()));
    assert_eq!(refused(write(&c, &lib.id, "a", b"x".to_vec()).await), (409, "WM4043".into()));
    // One a person put there is as good as one the module wrote.
    std::fs::write(folder.join("theirs.bin"), b"theirs").unwrap();
    assert_eq!(refused(write(&c, &lib.id, "theirs.bin", b"x".to_vec()).await), (409, "WM4043".into()));
    assert_eq!(std::fs::read(folder.join("theirs.bin")).unwrap(), b"theirs");
    assert_eq!(items_of(&c, &lib.id).await.len(), 1);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_library_the_module_holds_or_was_given_takes_a_file() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let made = c.list_libraries().await.unwrap().libraries[0].id.clone();
    assert_eq!(refused(write(&c, &made, "x.bin", vec![1]).await), (403, "WM4048".into()), "one of the server's own");
    assert_eq!(refused(write(&c, "nope", "x.bin", vec![1]).await), (404, "WM4001".into()));
    assert_eq!(refused(c.delete_library_file(&made, "x.bin").await), (404, "WM4001".into()));

    // An administrator picks it in the setting of format library.
    h.set_settings([("radio".to_owned(), json!(made))].into()).unwrap();
    assert_eq!(refused(write(&c, &made, "x.bin", vec![1]).await), (409, "WM4044".into()), "it has no folder");
    let folder = tempfile::tempdir().unwrap();
    h.give_library_folder(&made, &folder.path().join("picked")).unwrap();
    let item = added(write(&c, &made, "pick/x.bin", vec![1, 2, 3]).await.unwrap());
    assert_eq!(item.library, made);
    assert_eq!(std::fs::read(folder.path().join("picked/pick/x.bin")).unwrap(), [1, 2, 3]);
    assert!(items_of(&c, &made).await.iter().any(|i| i.id == item.id), "an item of the picked library");
    // Read-only, it takes nothing; writable again, it does.
    h.set_library_read_only(&made, true);
    assert_eq!(refused(write(&c, &made, "y.bin", vec![1]).await), (409, "WM4044".into()));
    h.set_library_read_only(&made, false);
    added(write(&c, &made, "y.bin", vec![1]).await.unwrap());
    // It can be taken away, and so is the item.
    c.delete_library_file(&made, "pick/x.bin").await.unwrap();
    assert!(!items_of(&c, &made).await.iter().any(|i| i.id == item.id));
    // Picked no more, it isn't the module's again.
    h.set_settings([("radio".to_owned(), json!(""))].into()).unwrap();
    assert_eq!(refused(write(&c, &made, "z.bin", vec![1]).await), (403, "WM4048".into()));
    assert_eq!(std::fs::read(folder.path().join("picked/y.bin")).unwrap(), [1]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_over_the_limit_is_refused_before_a_byte_is_taken() {
    let (_d, h) = start(json!({"libraryFiles": {"maxBytes": 10}}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).unwrap();
    added(write(&c, &lib.id, "ten.bin", vec![7; 10]).await.unwrap());
    assert_eq!(refused(write(&c, &lib.id, "sub/eleven.bin", vec![7; 11]).await), (413, "WM4046".into()));
    // A length that says so is enough: the body is never read, so it may never come.
    assert_eq!(refused(within(write_body(&c, &lib.id, "sub/long.bin", 11, endless())).await), (413, "WM4046".into()));
    assert_eq!(names_in(&folder), ["ten.bin"], "no file, and no folder made for it");
    h.stop().await;

    // Without a word in the manifest it is 4 GiB, and a manifest may ask for 64 GiB and no more.
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let over = (4_u64 << 30) + 1;
    assert_eq!(refused(within(write_body(&c, &lib.id, "huge.bin", over, endless())).await), (413, "WM4046".into()));
    assert!(names_in(&h.library_folder(&lib.id).unwrap()).is_empty());
    h.stop().await;
    let (_d, h) = start(json!({"libraryFiles": {"maxBytes": 64_u64 << 30}}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    assert_eq!(refused(within(write_body(&c, &lib.id, "huge.bin", (64_u64 << 30) + 1, endless())).await), (413, "WM4046".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_with_no_length_is_refused() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let (http, auth) = h.raw_http();
    // The body is sent in chunks, so it has no Content-Length.
    let chunks = futures_util::stream::iter(vec![Ok::<_, std::io::Error>(Bytes::from_static(b"some")), Ok(Bytes::from_static(b" bytes"))]);
    let mut r = Request::put(format!("http://witty/v1/libraries/{}/files/chunked.bin", lib.id))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from_stream(chunks))
        .unwrap();
    r.headers_mut().extend(auth);
    let a = within(http.send(r)).await.unwrap();
    assert_eq!(a.status().as_u16(), 411);
    let problem: Problem = serde_json::from_slice(&axum::body::to_bytes(a.into_body(), 1 << 16).await.unwrap()).unwrap();
    assert_eq!(problem.code, "WM4047");
    assert!(names_in(&h.library_folder(&lib.id).unwrap()).is_empty());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disk_with_no_room_is_507_and_leaves_nothing() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let folder = h.library_folder(&lib.id).unwrap();
    h.set_free_space(Some(5));
    assert_eq!(refused(write(&c, &lib.id, "six.bin", vec![0; 6]).await), (507, "WM4045".into()));
    assert!(names_in(&folder).is_empty());
    added(write(&c, &lib.id, "five.bin", vec![0; 5]).await.unwrap());
    assert_eq!(refused(write(&c, &lib.id, "one.bin", vec![0; 1]).await), (507, "WM4045".into()), "what was written used the room");
    h.set_free_space(None);
    added(write(&c, &lib.id, "one.bin", vec![0; 1]).await.unwrap());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_scan_is_202_and_the_item_comes_after() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    h.set_slow_scan(true);
    assert_eq!(write(&c, &lib.id, "slow.bin", vec![1, 2]).await.unwrap(), Written::Pending);
    assert!(items_of(&c, &lib.id).await.is_empty(), "no item yet");
    assert!(h.library_folder(&lib.id).unwrap().join("slow.bin").is_file(), "but the file is there");
    assert_eq!(refused(write(&c, &lib.id, "slow.bin", vec![1]).await), (409, "WM4043".into()));
    assert_eq!(h.finish_scans(), 1);
    let items = items_of(&c, &lib.id).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].files[0].path, "slow.bin");
    h.set_slow_scan(false);
    added(write(&c, &lib.id, "quick.bin", vec![1]).await.unwrap());
    // A file whose scan is still going can be taken away, and then there is nothing to finish.
    h.set_slow_scan(true);
    assert_eq!(write(&c, &lib.id, "later.bin", vec![1]).await.unwrap(), Written::Pending);
    c.delete_library_file(&lib.id, "later.bin").await.unwrap();
    assert_eq!(h.finish_scans(), 0);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn writing_files_is_a_capability_of_its_own() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Radio", true)).await.unwrap();
    let without: Vec<String> = ["library.read", "library.write"].map(String::from).into();
    let limited = h.client_with(None, &without);
    assert_eq!(refused(write(&limited, &lib.id, "a.bin", vec![1]).await), (403, "WM2003".into()));
    assert_eq!(refused(limited.delete_library_file(&lib.id, "a.bin").await), (403, "WM2003".into()));
    // Not for a person who isn't an administrator either, as for the rest of what changes a library.
    let sam = people()[1].clone();
    assert_eq!(refused(write(&h.client(Some(&sam)), &lib.id, "a.bin", vec![1]).await), (403, "WM2003".into()));
    assert!(write(&h.client(Some(&people()[0])), &lib.id, "a.bin", vec![1]).await.is_ok());
    h.stop().await;
}

fn entry(path: &str, rating: Option<(&str, &str)>) -> LibraryEntry {
    let rating = rating.map(|(system, value)| RatingValue { system: system.into(), value: value.into() });
    LibraryEntry { path: path.into(), kind: "photo".into(), title: path.into(), rating, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_may_have_a_rating_which_holds_the_item_to_each_person_s_age_limit() {
    let (_d, h) = start(json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&new("Photos", false)).await.unwrap();
    let ids = c
        .put_library_items(
            &lib.id,
            &vec![
                entry("p://a", Some(("us-tv", "TV-14"))),
                entry("p://b", None),
                entry("p://c", Some(("mpaa", "R"))),
                entry("p://d", Some(("age", "7"))),
            ],
        )
        .await
        .unwrap();
    let of = |n: usize| ids[n].id.clone();
    let detail = |id: String| {
        let c = c.clone();
        async move { c.get_item(&id, &GetItemParams { detail: Some(true), ..Default::default() }).await.unwrap().detail.unwrap() }
    };
    let (a, b, r, d) = (detail(of(0)).await, detail(of(1)).await, detail(of(2)).await, detail(of(3)).await);
    assert_eq!((a.certificate.as_deref(), a.min_age), (Some("TV-14"), Some(14)));
    assert_eq!((r.certificate.as_deref(), r.min_age), (Some("R"), Some(17)));
    assert_eq!((d.certificate.as_deref(), d.min_age), (Some("7"), Some(7)));
    assert!(![Some("TV-14"), Some("R"), Some("7")].contains(&b.certificate.as_deref()), "an entry with none has what any item has");
    assert_eq!(b.min_age, Some(0));
    // Sam may see what is for twelve and under, and Robin what is for fifteen and under.
    let ask = |person: i64| {
        let (c, items) = (c.clone(), ids.iter().map(|i| i.id.clone()).collect());
        async move { c.items_allowed(&AllowedRequest { person: person.to_string(), items }).await.unwrap().allowed }
    };
    assert_eq!(ask(2).await, [false, true, false, true]);
    assert_eq!(ask(3).await, [true, true, false, true]);
    assert_eq!(ask(1).await, [true, true, true, true]);
    // Put again, the rating follows the entry: changed, and taken away.
    c.put_library_items(&lib.id, &vec![entry("p://a", Some(("us-tv", "TV-Y"))), entry("p://c", None)]).await.unwrap();
    assert_eq!(detail(of(0)).await.min_age, Some(0));
    assert_eq!(detail(of(2)).await.certificate, b.certificate, "taken away, it is as an item with none");
    // A rating has a system and a value, each of 1 to 32 characters.
    let (long_system, long_value) = ("s".repeat(33), "v".repeat(33));
    for bad in [("", "TV-14"), ("us-tv", ""), (long_system.as_str(), "x"), ("us-tv", long_value.as_str())] {
        let e = c.put_library_items(&lib.id, &vec![entry("p://a", Some(bad))]).await;
        assert_eq!(refused(e).0, 400, "{bad:?}");
    }
    // On the wire it is {system, value}, the same as a rating anywhere else.
    let wire = serde_json::to_value(entry("p://a", Some(("us-tv", "TV-14")))).unwrap();
    assert_eq!(wire["rating"], json!({"system": "us-tv", "value": "TV-14"}));
    assert!(serde_json::to_value(entry("p://a", None)).unwrap().get("rating").is_none());
    h.stop().await;
}

fn started(h: &WittyHost, job: &str) -> usize {
    h.record().since(0).iter().filter(|e| e.kind == witty_host::Kind::Job && e.data["job"] == job && e.data["state"] == "started").count()
}

/// Long enough for a timer that has been told the clock moved to have run a job.
async fn quiet() {
    tokio::time::sleep(Duration::from_millis(400)).await;
}

async fn until(h: &WittyHost, job: &str, count: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while started(h, job) < count && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(started(h, job), count, "{:?}", h.record().since(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_runs_first_after_its_delay_by_the_hosts_clock_and_goes_on_every_so_often() {
    let jobs = json!({"extends": {"jobs": [
        {"id": "tidy", "label": "Tidy", "process": "main", "after": "10m"},
        {"id": "often", "label": "Often", "process": "main", "after": "1m", "every": "5m"}]}});
    let (_d, h) = start(jobs, |_| {});
    quiet().await;
    assert_eq!((started(&h, "tidy"), started(&h, "often"), h.run_due_jobs().await), (0, 0, 0), "nothing runs when the module starts");
    // The clock is the host's, so a test needn't wait.
    h.advance(Duration::from_secs(30));
    quiet().await;
    assert_eq!((started(&h, "tidy"), started(&h, "often")), (0, 0), "not yet");
    h.advance(Duration::from_secs(31));
    until(&h, "often", 1).await;
    assert_eq!(started(&h, "tidy"), 0, "tidy waits for ten minutes");
    // `often` goes on every five minutes after its first run, at 1m01s: 6m01s.
    h.advance(Duration::from_secs(299));
    quiet().await;
    assert_eq!(started(&h, "often"), 1);
    h.advance(Duration::from_secs(2));
    until(&h, "often", 2).await;
    assert_eq!(started(&h, "tidy"), 0);
    // tidy is due at 10m: it runs once, and never again, however far the clock goes.
    h.advance(Duration::from_secs(4 * 60));
    until(&h, "tidy", 1).await;
    h.advance(Duration::from_secs(3600));
    quiet().await;
    assert_eq!(started(&h, "tidy"), 1, "after, on its own, is once");
    assert!(started(&h, "often") >= 3, "and often keeps on");
    h.stop().await;
}
