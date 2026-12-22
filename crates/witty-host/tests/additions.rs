// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module says of its items, what each person may see of them, playing without a page, backup and
//! removal, why a module can't do something now, and the hosts of a view's pictures.

use axum::body::to_bytes;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, time::Duration};
use witty::{
    Cx, Failure, Module, Problem,
    host::{
        ContainerEngine, ContainerEngineEngine, GetItemParams, HistoryPut, HostClient, ItemPatch, LibraryEntry, LibraryNew,
        ListFacetsParams, ListItemsParams, PlayChange, RatingValue, SettingsPut, TranscodeRequest,
    },
    module::{BackupPrepared, JobRunWhy, PlayOpen, PlayRef, Playing, PlayingKind},
    web::{Router, get},
};
use witty_host::{Options, WittyHost, people};

/// Adds a line to a file of the data folder, for a test to see what the module was told.
fn told(what: &str) {
    let f = witty::data().expect("a data folder").join("db/told");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    std::fs::write(f, format!("{old}{what}\n")).unwrap();
}

/// Whether the test asks the module to refuse something: a file of the data folder says so.
fn refuses(what: &str) -> Result<(), Problem> {
    match witty::data().expect("a data folder").join("files").join(format!("refuse-{what}")).exists() {
        true => Err(Failure::Lacks(format!("no {what} today")).into()),
        false => Ok(()),
    }
}

fn playing(ask: &PlayOpen) -> Result<Playing, Problem> {
    let base = Playing { kind: PlayingKind::Music, stream: "/stations/7/live".into(), title: "Station 7".into(), ..Default::default() };
    let to = |key: &str| Some(PlayRef { key: Some(key.into()), ..Default::default() });
    Ok(match ask.key.as_deref() {
        Some("station/7") => Playing {
            live: Some(true),
            subtitle: Some("Live".into()),
            next: to("station/8"),
            picture: Some("/pictures/7?size=2".into()),
            ..base
        },
        Some("episode/1") => Playing { keep: Some(true), duration: Some(1800.0), ..base },
        Some("elsewhere") => Playing { stream: "https://example.com/live".into(), ..base },
        Some("up") => Playing { stream: "/stations/../secret".into(), ..base },
        Some("signed-in") => Playing { stream: "/me".into(), ..base },
        Some("untitled") => Playing { title: " ".into(), ..base },
        Some("both") => Playing { next: Some(PlayRef { item: Some("1".into()), key: Some("a".into()), ..Default::default() }), ..base },
        Some("adult") => Playing { rating: Some(witty::module::RatingValue { system: "us-tv".into(), value: "TV-MA".into() }), ..base },
        Some("odd") => Playing { rating: Some(witty::module::RatingValue { system: "nowhere".into(), value: "?".into() }), ..base },
        Some("film") => Playing { kind: PlayingKind::Video, ..base },
        Some(_) => return Err(Failure::Busy(Duration::from_secs(90)).into()),
        None => Playing { title: format!("Item {}", ask.item.as_deref().unwrap_or_default()), ..base },
    })
}

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    let m = Module::new()
        .routes(
            Router::new()
                .route("/stations/{id}/live", get(|| async { "sound" }))
                .route("/pictures/{id}", get(|| async { "picture" }))
                .route("/me", get(|| async { "me" })),
        )
        .play(|_, ask| async move {
            witty::log("info", "scan", "a line of a topic");
            witty::log("warn", "scan", "a warning of a topic");
            witty::log("info", "", "a line of none");
            playing(&ask)
        })
        .job("later", |_: Cx, _| async { Err(Failure::Busy(Duration::from_secs(600)).into()) })
        .backup(|_| async {
            told("backup");
            refuses("backup")?;
            Ok(BackupPrepared { extra: std::fs::read_to_string(witty::data().unwrap().join("files/extra")).into_iter().collect() })
        })
        .backed_up(|_, b| async move {
            told(&format!("backed-up {}", b.worked));
            Ok(())
        })
        .restoring(|_| async { refuses("restoring") })
        .restore(|_| async {
            told("restore");
            refuses("restore")
        })
        .uninstall(|_, _| async { refuses("uninstall") });
    let _ = m.run().await;
}

fn permission(c: &str) -> Value {
    json!({"capability": c, "why": "The test needs it."})
}

const ROUTES: &str = r#"{"openapi":"3.1.0","info":{"title":"Test","version":"1"},"paths":{
"/stations/{id}/live":{"get":{"operationId":"stationLive","x-witty-auth":"ticket","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"},"example":"7"}],"responses":{"200":{"description":"Sound."}}}},
"/pictures/{id}":{"get":{"operationId":"picture","x-witty-auth":"ticket","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"},"example":"7"}],"responses":{"200":{"description":"A picture."}}}},
"/me":{"get":{"operationId":"me","x-witty-auth":"user","responses":{"200":{"description":"Me."}}}}}}"#;

fn start(more: Value, change: impl FnOnce(Options) -> Options) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let mut permissions =
        ["library.read", "library.write", "library.files.write", "history.write", "sessions", "transcode", "jobs", "data", "users.read"]
            .map(permission)
            .to_vec();
    permissions.push(json!({"capability":"containers","why":"The test needs it.","images":["example/emulator:1.2"],"engines":["podman"]}));
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","settings":"settings.json","http":"routes.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "data":{"backup":"library"},
        "views":{"map":{"root":"web","images":["https://tiles.example.org"],"imageSettings":["tiles"]}},
        "extends":{"players":[{"mediaKinds":["music"],"open":true}],"jobs":[{"id":"later","after":"1m"}]},
        "declares":{"logTopics":[{"id":"scan","label":"Scanning"}]},
        "permissions": permissions});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let settings =
        json!({"type":"object","properties":{"tiles":{"type":"string","format":"uri","default":""},"name":{"type":"string","default":""}}});
    std::fs::create_dir(dir.path().join("web")).unwrap();
    for (name, text) in [
        ("witty.json", m.to_string()),
        ("settings.json", settings.to_string()),
        ("routes.json", ROUTES.into()),
        ("web/index.html", "<!doctype html><title>Map</title>".into()),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let c = witty_manifest::check(dir.path(), None);
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let commands = BTreeMap::from([("main".to_owned(), [&exe, "--exact", "child", "--nocapture"].map(String::from).into())]);
    let o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, commands);
    (dir, WittyHost::start(change(o)).unwrap())
}

fn refused<T: std::fmt::Debug>(r: Result<T, Problem>) -> (u16, String) {
    let p = r.expect_err("it should have been refused");
    (p.status, p.code)
}

fn entry(path: &str, kind: &str, word: Option<&str>) -> LibraryEntry {
    LibraryEntry { path: path.into(), kind: kind.into(), module_kind: word.map(str::to_owned), title: path.into(), ..Default::default() }
}

async fn ids(c: &HostClient, q: ListItemsParams) -> Vec<String> {
    c.list_items(&q).await.unwrap().items.into_iter().map(|i| i.id).collect()
}

fn key(k: &str) -> PlayRef {
    PlayRef { key: Some(k.into()), ..Default::default() }
}

fn item(i: &str) -> PlayRef {
    PlayRef { item: Some(i.into()), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_says_whose_it_is_and_the_modules_word_for_it() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Mine".into(), kind: "music".into(), folder: None }).await.unwrap().id;
    c.put_library_items(&lib, &vec![entry("test://1", "music", Some("cd")), entry("test://2", "music", None)]).await.unwrap();
    let of = |module: Option<&str>, word: Option<&str>| ListItemsParams {
        module: module.map(str::to_owned),
        module_kind: word.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(ids(&c, of(Some("test"), None)).await.len(), 2);
    let cds = c.list_items(&of(Some("test"), Some("cd"))).await.unwrap().items;
    assert_eq!(cds.len(), 1);
    assert_eq!((cds[0].kind.as_str(), cds[0].module.as_deref(), cds[0].module_kind.as_deref()), ("music", Some("test"), Some("cd")));
    assert!(ids(&c, of(Some("another"), None)).await.is_empty());
    assert!(ids(&c, of(None, None)).await.len() > 2, "the made-up items are no module's");
    let bad = c.put_library_items(&lib, &vec![entry("test://1", "music", Some("A CD"))]).await;
    assert_eq!(refused(bad).0, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_private_collection_is_told_to_nobody_but_its_person() {
    let (_d, h) = start(json!({}), |o| {
        o.collection("c1", "Everyone's", None, &["1"]).collection("c2", "Sam's", Some("2"), &["1"]).collection(
            "c3",
            "Another",
            None,
            &["4"],
        )
    });
    let [alex, sam, robin] = people();
    let names = |c: HostClient| async move {
        let one = c.get_item("1", &GetItemParams { detail: Some(true), ..Default::default() }).await.unwrap().detail.unwrap();
        let page = c.list_items(&ListItemsParams { ids: Some("1".into()), detail: Some(true), ..Default::default() }).await.unwrap();
        let listed = page.items[0].detail.clone().unwrap();
        assert_eq!(one.collections, listed.collections, "one item and a page say the same");
        one.collections.into_iter().map(|c| c.id).filter(|id| ["c1", "c2", "c3"].contains(&id.as_str())).collect::<Vec<_>>()
    };
    assert_eq!(names(h.client(Some(&sam))).await, ["c1", "c2"]);
    assert_eq!(names(h.client(Some(&robin))).await, ["c1"]);
    assert_eq!(names(h.client(Some(&alex))).await, ["c1"], "not to an administrator either");
    assert_eq!(names(h.client(None)).await, ["c1"], "nor to a call for nobody");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_over_a_persons_age_limit_or_with_an_unknown_rating_is_not_there_for_them() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Mine".into(), kind: "music".into(), folder: None }).await.unwrap().id;
    let rated = |path: &str, system: &str, value: &str| LibraryEntry {
        rating: Some(RatingValue { system: system.into(), value: value.into() }),
        ..entry(path, "music", None)
    };
    let made = c
        .put_library_items(
            &lib,
            &vec![
                rated("test://ma", "us-tv", "TV-MA"),
                rated("test://odd", "nowhere", "?"),
                rated("test://g", "us-tv", "TV-G"),
                entry("test://none", "music", None),
            ],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|i| i.id)
        .collect::<Vec<_>>();
    let [alex, sam, _] = people();
    let q = || ListItemsParams { library: Some(lib.clone()), ..Default::default() };
    let mut seen = ids(&h.client(Some(&sam)), q()).await;
    seen.sort();
    let mut fine = vec![made[2].clone(), made[3].clone()];
    fine.sort();
    assert_eq!(seen, fine);
    assert_eq!(ids(&h.client(Some(&alex)), q()).await.len(), 4);
    for id in &made[..2] {
        assert_eq!(refused(h.client(Some(&sam)).get_item(id, &GetItemParams::default()).await), (404, "WM4001".into()));
        assert_eq!(refused(h.image_url("http://h", &sam, id, "poster", None)), (404, "WM4001".into()));
        assert_eq!(refused(h.open_play(&sam, &item(id), None).await), (404, "WM4001".into()));
    }
    let by = ListFacetsParams { by: "library".into(), library: Some(lib.clone()), ..Default::default() };
    let count = |f: witty::host::ItemFacets| f.count;
    assert_eq!(count(h.client(Some(&sam)).list_facets(&by).await.unwrap()), 2, "a count gives no hidden item away");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_year_of_0_is_none() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Mine".into(), kind: "music".into(), folder: None }).await.unwrap().id;
    let id = c.put_library_items(&lib, &vec![entry("test://1", "music", None)]).await.unwrap().remove(0).id;
    let patch = |year| ItemPatch { year, ..Default::default() };
    assert_eq!(c.update_item(&id, &patch(Some(1999))).await.unwrap().year, Some(1999));
    assert_eq!(c.update_item(&id, &patch(None)).await.unwrap().year, Some(1999));
    assert_eq!(c.update_item(&id, &patch(Some(0))).await.unwrap().year, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_plays_what_the_module_says_without_a_page() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, robin] = people();
    let o = h.open_play(&alex, &key("station/7"), None).await.unwrap();
    assert_eq!((o.playing.title.as_str(), o.playing.live, o.at), ("Station 7", Some(true), 0.0));
    // The addresses need nobody signed in, and are for these routes only.
    let get = |to: String| axum::http::Request::get(to).body(axum::body::Body::empty()).unwrap();
    for (to, want) in [(o.stream.clone(), "sound"), (o.picture.clone().unwrap(), "picture")] {
        let a = h.request(None, get(to)).await.unwrap();
        assert_eq!(to_bytes(a.into_body(), 100).await.unwrap(), want);
    }
    let other = o.stream.replace("/stations/7/", "/stations/8/");
    assert!(h.request(None, get(other)).await.is_err());

    // What plays now changes while the stream goes on; an empty picture is the first one again.
    let c = h.client(None);
    let now = |title: Option<&str>, picture: Option<&str>| PlayChange {
        title: title.map(Into::into),
        picture: picture.map(Into::into),
        ..Default::default()
    };
    c.change_session(&o.session, &now(Some("A song"), Some("/pictures/9"))).await.unwrap();
    let p = h.play(&o.session).unwrap();
    assert_eq!((p.title.as_str(), p.subtitle.as_deref(), p.picture.as_deref()), ("A song", Some("Live"), Some("/pictures/9")));
    c.change_session(&o.session, &now(None, Some(""))).await.unwrap();
    assert_eq!(h.play(&o.session).unwrap().picture.as_deref(), Some("/pictures/7?size=2"));
    for bad in ["https://example.com/p.jpg", "/me", "/pictures/../me", "/nothing"] {
        assert_eq!(refused(c.change_session(&o.session, &now(None, Some(bad))).await).0, 400, "{bad}");
    }
    assert!(h.stop_play(&o.session) && h.play(&o.session).is_none());

    // Where a person stopped is kept for a key, for that person.
    let e = h.open_play(&sam, &key("episode/1"), None).await.unwrap();
    h.play_at(&e.session, 61.5).unwrap();
    assert_eq!(h.open_play(&sam, &key("episode/1"), None).await.unwrap().at, 61.5);
    assert_eq!(h.open_play(&sam, &key("episode/1"), Some(5.0)).await.unwrap().at, 5.0);
    assert_eq!(h.open_play(&robin, &key("episode/1"), None).await.unwrap().at, 0.0);
    h.delete_person("2");
    assert_eq!(h.open_play(&alex, &key("episode/1"), None).await.unwrap().at, 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_can_t_or_may_not_be_played_leaves_no_session() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, _] = people();
    for bad in ["elsewhere", "up", "signed-in", "untitled", "both"] {
        assert_eq!(refused(h.open_play(&alex, &key(bad), None).await), (502, "WM4058".into()), "{bad}");
    }
    let busy = h.open_play(&alex, &key("anything else"), None).await.unwrap_err();
    assert_eq!(busy.failure(), Some(Failure::Busy(Duration::from_secs(90))));
    // An age limit holds for a key as for an item, and an unknown rating is over it.
    for over in ["adult", "odd"] {
        assert_eq!(refused(h.open_play(&sam, &key(over), None).await), (404, "WM4001".into()), "{over}");
        assert!(h.open_play(&alex, &key(over), None).await.is_ok(), "{over}");
    }
    assert_eq!(refused(h.open_play(&alex, &PlayRef::default(), None).await).0, 400);
    assert_eq!(refused(h.open_play(&alex, &PlayRef { item: Some("1".into()), ..key("a") }, None).await).0, 400);
    h.sign_out("2");
    assert_eq!(refused(h.open_play(&sam, &key("station/7"), None).await), (403, "WM4014".into()));
    assert!(h.plays().iter().all(|(_, person)| person != "2"), "nothing is left of what was refused");
}

/// Puts a file in the data folder.
fn put(h: &WittyHost, path: &str, text: &str) {
    let f = h.data().join(path);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, text).unwrap();
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_is_told_before_and_after_and_goes_back_whole() {
    let (_d, h) = start(json!({}), |o| o);
    put(&h, "files/a", "one");
    put(&h, "more/b", "two");
    put(&h, "other", "left out");
    put(&h, "files/extra", "more");
    h.set_settings(BTreeMap::from([("name".into(), json!("before"))])).unwrap();
    let copy = tempfile::tempdir().unwrap();
    let about = h.backup(copy.path()).await.unwrap().unwrap();
    assert_eq!((about.module.as_str(), about.files), ("test", true));
    assert_eq!((read(copy.path(), "data/files/a"), read(copy.path(), "data/more/b")), ("one".into(), "two".into()));
    assert!(!copy.path().join("data/other").exists(), "only db, files and what the module names");
    assert_eq!(read(h.data(), "db/told"), "backup\nbacked-up true\n");
    assert_eq!(refused(h.backup(copy.path()).await).0, 400, "never over another backup");

    put(&h, "files/a", "changed");
    h.set_settings(BTreeMap::from([("name".into(), json!("after"))])).unwrap();
    h.restore(copy.path()).await.unwrap();
    assert_eq!(read(h.data(), "files/a"), "one");
    assert!(read(h.data(), "db/told").ends_with("restore\n"));
    assert_eq!(h.client(None).get_settings().await.unwrap().values["name"], "before");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_or_restore_that_fails_changes_nothing() {
    let (_d, h) = start(json!({}), |o| o);
    put(&h, "files/a", "one");
    // A path that leads out of the data folder is refused, and the module hears that it failed.
    for out in ["../../etc", "/etc/hosts", "files/../../x", "gone"] {
        put(&h, "files/extra", out);
        let to = tempfile::tempdir().unwrap();
        assert!(h.backup(&to.path().join("b")).await.is_err(), "{out}");
        assert!(!to.path().join("b").exists());
        assert!(read(h.data(), "db/told").ends_with("backed-up false\n"));
    }
    std::fs::remove_file(h.data().join("files/extra")).unwrap();
    put(&h, "files/refuse-backup", "");
    let to = tempfile::tempdir().unwrap();
    assert_eq!(refused(h.backup(&to.path().join("b")).await), (424, "WM4056".into()));
    std::fs::remove_file(h.data().join("files/refuse-backup")).unwrap();

    // The module refuses the data once it is back: what was there is put back.
    put(&h, "files/refuse-restore", "");
    let copy = to.path().join("c");
    h.backup(&copy).await.unwrap().unwrap();
    std::fs::remove_file(h.data().join("files/refuse-restore")).unwrap();
    put(&h, "files/a", "newer");
    assert_eq!(refused(h.restore(&copy).await), (424, "WM4056".into()));
    assert_eq!(read(h.data(), "files/a"), "newer");
    assert!(h.open_play(&people()[0], &key("station/7"), None).await.is_ok(), "and it runs again");
    // It refuses to let go: nothing is touched.
    put(&h, "files/refuse-restoring", "");
    assert_eq!(refused(h.restore(&copy).await).0, 424);
    assert_eq!(read(h.data(), "files/a"), "newer");
    // A backup of another module.
    let text = read(&copy, "witty-backup.json").replace("\"test\"", "\"other\"");
    std::fs::write(copy.join("witty-backup.json"), text).unwrap();
    assert_eq!(refused(h.restore(&copy).await).0, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_s_data_goes_only_when_it_is_said_and_the_module_agrees() {
    let run = |uninstall: &'static str, refuse: bool, answer: Option<bool>| async move {
        let (_d, h) = start(json!({"data":{"backup":"library","uninstall":uninstall}}), |o| o);
        put(&h, "files/a", "one");
        if refuse {
            put(&h, "files/refuse-uninstall", "");
        }
        let went = h.uninstall(answer).await.map_err(|p| p.code);
        assert_eq!(went == Ok(true), read(h.data(), "files/a").is_empty(), "{uninstall} {refuse} {answer:?}");
        went
    };
    assert_eq!(run("ask", false, None).await, Ok(false), "no answer keeps it");
    assert_eq!(run("ask", false, Some(false)).await, Ok(false));
    assert_eq!(run("ask", false, Some(true)).await, Ok(true));
    assert_eq!(run("keep", false, Some(true)).await, Ok(false));
    assert_eq!(run("remove", false, None).await, Ok(true));
    assert_eq!(run("remove", true, Some(true)).await, Err("WM4056".into()), "a refusal keeps it");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_job_runs_again_after_the_time_it_says() {
    let (_d, h) = start(json!({}), |o| o);
    let runs = || h.record().since(0).iter().filter(|e| e.data["job"] == "later" && e.data["state"] == "started").count();
    h.advance(Duration::from_secs(61));
    for _ in 0..500 {
        if h.record().since(0).iter().any(|e| e.data["job"] == "later" && e.data["state"] == "failed") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(runs(), 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    h.advance(Duration::from_secs(500));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(runs(), 1, "not before the 600 s it asked for");
    h.advance(Duration::from_secs(101));
    for _ in 0..500 {
        if runs() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(runs(), 2);
    let p = h.run_job("later", JobRunWhy::Hand).await.unwrap_err();
    assert_eq!((p.status, p.retry_after.map(|s| s.get())), (503, Some(600)));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_administrator_says_where_a_view_s_pictures_come_from() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, _, _] = people();
    assert_eq!(h.view_images("map"), ["https://tiles.example.org"]);
    let to = |a: &str| SettingsPut { values: BTreeMap::from([("tiles".to_owned(), json!(a))]) };
    let good = "https://maps.example.com/{z}/{x}/{y}.png";
    assert_eq!(refused(h.client(None).put_settings(&to(good)).await), (403, "WM2007".into()), "not the module itself");
    let c = h.client(Some(&alex));
    for bad in [
        "http://maps.example.com/",
        "https://127.0.0.1/",
        "https://192.168.1.4/x",
        "https://[::1]/",
        "https://localhost/",
        "https://nas/",
        "https://nas.local/",
        "https://127.1/",
        "https://me:pw@maps.example.com/",
        "https://maps.example.com; script-src *",
        "data:image/png,x",
        "//maps.example.com",
    ] {
        assert_eq!(refused(c.put_settings(&to(bad)).await), (400, "WM4057".into()), "{bad}");
        assert_eq!(refused(h.set_settings(to(bad).values)), (400, "WM4057".into()), "{bad}");
    }
    assert_eq!(h.view_images("map"), ["https://tiles.example.org"], "nothing refused was kept");
    h.set_settings(to(good).values).unwrap();
    assert_eq!(h.view_images("map"), ["https://tiles.example.org", "https://maps.example.com"]);
    assert!(h.view_images("nope").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_container_engine_is_told_as_it_is() {
    let engine = |e| ContainerEngine {
        there: true,
        engine: Some(e),
        version: Some("5.4.0".into()),
        address: Some("unix:///run/x.sock".into()),
        why: None,
    };
    let (_d, h) = start(json!({}), |o| o.container_engine(engine(ContainerEngineEngine::Podman)));
    assert_eq!(h.client(None).get_container_engine().await.unwrap(), engine(ContainerEngineEngine::Podman));
    assert_eq!(refused(h.client_with(None, &["library.read".into()]).get_container_engine().await), (403, "WM2003".into()));
    // An engine the module doesn't list is none, with why.
    let (_d, h) = start(json!({}), |o| o.container_engine(engine(ContainerEngineEngine::Docker)));
    let none = h.client(None).get_container_engine().await.unwrap();
    assert!(!none.there && none.address.is_none() && none.why.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copied_video_and_a_squeeze_are_answered_for() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let ask = |more: Value| -> TranscodeRequest {
        let mut v = json!({"item":"1","profile":"auto"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    };
    let t = c.transcode(&ask(json!({"copyVideo": true}))).await.unwrap();
    assert_eq!((t.video_copied, t.video_not_copied), (Some(true), None));
    assert_eq!(h.session_copies_video(&t.session.unwrap()), Some(true));
    let t = c.transcode(&ask(json!({"copyVideo": true, "maxHeight": 720}))).await.unwrap();
    assert!(t.video_copied == Some(false) && t.video_not_copied.is_some());
    assert_eq!(h.session_copies_video(&t.session.unwrap()), Some(false));
    assert_eq!(c.transcode(&ask(json!({}))).await.unwrap().video_copied, None);

    // The squeeze is over the credits of the item, or not at all.
    let credits = |id: &'static str| {
        let c = c.clone();
        async move {
            c.get_item(id, &GetItemParams { detail: Some(true), ..Default::default() })
                .await
                .unwrap()
                .detail
                .unwrap()
                .markers
                .and_then(|m| m.credits)
                .map(|m| m.from)
        }
    };
    let list = |id: &str, more: Value| {
        let mut e = json!({"item": id, "squeeze": {"next": {"title": "What comes next"}}});
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<TranscodeRequest>(json!({"profile": "auto", "playout": [e]})).unwrap()
    };
    let from = credits("1").await;
    let s = c.transcode(&list("1", json!({}))).await.unwrap().session.unwrap();
    let got: Vec<f64> = h.session_squeezes(&s).unwrap().iter().map(|q| q.from).collect();
    assert_eq!(got, from.into_iter().collect::<Vec<_>>());
    let s = c.transcode(&list("1", json!({"to": 5.0}))).await.unwrap().session.unwrap();
    assert!(h.session_squeezes(&s).unwrap().is_empty(), "the entry ends before the credits");
    for bad in [
        json!({"squeeze": {"next": {"title": " "}}}),
        json!({"squeeze": {"next": {"title": "A", "image": "../x.png"}}}),
        json!({"squeeze": {"next": {"title": "A", "picture": "nope"}}}),
    ] {
        assert!(c.transcode(&list("1", bad.clone())).await.is_err(), "{bad}");
    }
    let slate = json!({"profile": "auto", "playout": [{"slate": {"text": "Soon"}, "seconds": 5, "squeeze": {"next": {"title": "A"}}}]});
    assert_eq!(refused(c.transcode(&serde_json::from_value(slate).unwrap()).await).0, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_written_file_becomes_an_entry_s_file() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Shows".into(), kind: "music".into(), folder: Some(true) }).await.unwrap().id;
    let episode = |file: Option<&str>| LibraryEntry { file: file.map(str::to_owned), ..entry("test://episode/1", "music", None) };
    let id = c.put_library_items(&lib, &vec![episode(None)]).await.unwrap().remove(0).id;
    c.put_history(&id, &HistoryPut { person: "2".into(), position: Some(9.0), done: None }).await.ok();
    assert_eq!(refused(c.put_library_items(&lib, &vec![episode(Some("one.mp3"))]).await), (404, "WM4059".into()));

    witty::files::write(&c, &lib, "one.mp3", b"sound".to_vec()).await.unwrap();
    let all = || ListItemsParams { library: Some(lib.clone()), ..Default::default() };
    assert_eq!(ids(&c, all()).await.len(), 2, "until an entry names it, it is an item of its own");
    c.put_library_items(&lib, &vec![episode(None)]).await.unwrap();
    assert_eq!(ids(&c, all()).await.len(), 2, "and a set that doesn't name it leaves it");
    assert_eq!(c.put_library_items(&lib, &vec![episode(Some("one.mp3"))]).await.unwrap()[0].id, id);
    let items = c.list_items(&all()).await.unwrap().items;
    assert_eq!(
        (items.len(), items[0].id.as_str(), items[0].files[0].path.as_str(), items[0].files[0].size),
        (1, id.as_str(), "one.mp3", 5)
    );
    let two = vec![episode(Some("one.mp3")), LibraryEntry { file: Some("one.mp3".into()), ..entry("test://episode/2", "music", None) }];
    assert_eq!(refused(c.put_library_items(&lib, &two).await).0, 400);
    c.put_library_items(&lib, &vec![episode(None)]).await.unwrap();
    assert_eq!(ids(&c, all()).await.len(), 2, "let go of, it is an item of its own again");
    c.put_library_items(&lib, &vec![episode(Some("one.mp3"))]).await.unwrap();
    c.delete_library_file(&lib, "one.mp3").await.unwrap();
    let items = c.list_items(&all()).await.unwrap().items;
    assert_eq!((items.len(), items[0].id.as_str(), items[0].files.len()), (1, id.as_str(), 0), "the entry stays, without the file");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_may_read_people_hears_whose_limits_changed_and_not_what() {
    let subscribe = json!({"events":{"subscribe":["user.limits.changed"]}});
    let (_d, h) = start(subscribe.clone(), |o| o);
    h.process("").unwrap().acquire().await.unwrap();
    let sam = people()[1].clone();
    let told = |h: &WittyHost| {
        let all = h.record().since(0).into_iter().filter(|e| e.data["type"] == "user.limits.changed");
        all.map(|e| e.data["data"].clone()).collect::<Vec<_>>()
    };
    assert!(h.client(Some(&sam)).get_item("3", &GetItemParams::default()).await.is_err());
    h.change_limits("2", |_| {}).unwrap(); // nothing changed, and nobody is told
    h.change_limits("2", |p| {
        p.max_age = Some(17);
        p.admin = true;
    })
    .unwrap();
    assert!(h.client(Some(&sam)).get_item("3", &GetItemParams::default()).await.is_ok(), "it counts at once");
    for _ in 0..500 {
        if !told(&h).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(told(&h), [json!({"user": "2"})], "once, the person and nothing more");
    assert_eq!(refused(h.change_limits("nope", |_| {})).0, 404);

    // Without users.read nobody tells the module, though its manifest asks for the event.
    let mut without = subscribe;
    without["permissions"] = json!(["library.read", "library.write", "jobs"].map(permission));
    let (_d, h) = start(without, |o| o);
    h.process("").unwrap().acquire().await.unwrap();
    h.change_limits("2", |p| p.max_age = Some(7)).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(told(&h).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_module_that_started_a_transcode_session_hears_that_it_runs() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let ask: TranscodeRequest = serde_json::from_value(json!({"item": "1", "profile": "auto"})).unwrap();
    let session = c.transcode(&ask).await.unwrap().session.unwrap();
    c.get_transcode(&session).await.unwrap();
    let other = h.client_as_module("another", &["transcode".into()]);
    assert_eq!(refused(other.get_transcode(&session).await), (404, "WM4001".into()));
    assert_eq!(refused(c.get_transcode("nope").await), (404, "WM4001".into()));
    c.end_transcode(&session).await.unwrap();
    assert_eq!(refused(c.get_transcode(&session).await), (404, "WM4001".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_is_told_which_log_topics_are_on_and_its_lines_are_filtered_by_them() {
    let (_d, h) = start(json!({}), |o| o);
    let alex = people()[0].clone();
    // What the last play wrote, once its last line is there.
    let play = || async {
        let from = h.record().since(0).last().map_or(0, |e| e.id);
        h.open_play(&alex, &key("station/7"), None).await.unwrap();
        let said = || -> Vec<(Value, String)> {
            let all = h.record().since(from).into_iter().filter(|e| e.data["text"].as_str().is_some_and(|t| t.starts_with("a ")));
            all.map(|e| (e.data["topic"].clone(), e.data["text"].as_str().unwrap().to_owned())).collect()
        };
        for _ in 0..500 {
            if said().iter().any(|(_, t)| t == "a line of none") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        said()
    };
    let warning = (json!("scan"), "a warning of a topic".to_owned());
    let line = (json!("scan"), "a line of a topic".to_owned());
    let none = (Value::Null, "a line of none".to_owned());
    assert_eq!(play().await, [warning.clone(), none.clone()], "off until it is turned on");
    h.set_log_topics(&["scan"]).await.unwrap();
    assert_eq!(play().await, [line.clone(), warning.clone(), none.clone()], "the running process heard it");
    h.process("").unwrap().stop().await;
    h.process("").unwrap().resume().await;
    assert_eq!(play().await, [line, warning.clone(), none.clone()], "and one that starts is told");
    h.set_log_topics(&[]).await.unwrap();
    assert_eq!(play().await, [warning, none]);
    assert_eq!(refused(h.set_log_topics(&["nope"]).await).0, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_sound_and_picture_are_held_to_the_items_files_too() {
    let files = || vec![("disc/a.bin".to_owned(), vec![0; 4096]), ("disc/b.bin".to_owned(), vec![0; 2048])];
    let disc = |o: Options| o.item_files("d", "101", "movie", "A disc", files());
    let media = |file: &str, length: i64| json!({"type": "clip", "container": "mpegts", "files": [file], "extents": [[0, 0, length]], "video": 4113, "audio": 4352});
    let ask = |more: Value| -> TranscodeRequest {
        let mut v = json!({"item": "d", "profile": "auto", "media": media("disc/a.bin", 4096), "maxHeight": 480});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    };
    let (_d, h) = start(json!({}), disc);
    let c = h.client(None);
    let sound = |m: Value| json!({"secondAudio": {"audio": 6656, "gain": -6, "media": m}});
    let picture = |m: Value| json!({"secondVideo": {"video": 6912, "x": 0.6, "y": 0.05, "width": 0.35, "media": m}});
    let mut both = sound(media("disc/b.bin", 2048));
    both.as_object_mut().unwrap().extend(picture(media("disc/b.bin", 100)).as_object().unwrap().clone());
    both["hdr"] = json!("normal");
    both["copyVideo"] = json!(true);
    let t = c.transcode(&ask(both)).await.unwrap();
    let session = t.session.unwrap();
    assert_eq!((h.session_seconds(&session), t.video_copied), (Some((true, true)), Some(false)));
    assert_eq!(h.session_hdr(&session), Some(witty::host::TranscodeRequestHdr::Normal));
    assert_eq!(h.session_limits(&session).unwrap().max_height, Some(480), "maxHeight goes for a disc's media");
    // Without media of their own they are read from the first's.
    c.transcode(&ask(json!({"secondAudio": {"audio": 6656}}))).await.unwrap();

    // Past the end of a file, a file the item doesn't have, and a path that leads out: for each of the two.
    for make in [&sound as &dyn Fn(Value) -> Value, &picture] {
        for bad in [media("disc/b.bin", 2049), media("disc/c.bin", 1), media("../b.bin", 1)] {
            let (status, code) = refused(c.transcode(&ask(make(bad.clone()))).await);
            assert!([400, 403, 404].contains(&status), "{bad}: {status} {code}");
        }
    }
    for bad in [
        json!({"secondAudio": {"audio": 0}}),
        json!({"secondAudio": {"audio": 1, "gain": 40}}),
        json!({"secondVideo": {"video": 1, "x": 0.8, "y": 0, "width": 0.5}}),
        json!({"secondVideo": {"video": 1, "x": 0, "y": 0, "width": 0}}),
        json!({"secondVideo": {"video": 1, "x": 0, "y": 0, "width": 0.5}, "profile": "audio-hls"}),
        json!({"secondAudio": {"audio": 1}, "still": true}),
    ] {
        assert_eq!(refused(c.transcode(&ask(bad.clone())).await).0, 400, "{bad}");
    }
    // A host that can't says so, and never leaves it out in silence.
    let (_d, h) = start(json!({}), |o| disc(o).plain_pictures());
    let c = h.client(None);
    for part in
        [json!({"secondAudio": {"audio": 1}}), json!({"secondVideo": {"video": 1, "x": 0, "y": 0, "width": 0.5}}), json!({"hdr": "normal"})]
    {
        assert_eq!(refused(c.transcode(&ask(part.clone())).await), (501, "WM4061".into()), "{part}");
    }
    c.transcode(&ask(json!({"hdr": "keep"}))).await.unwrap();
}
