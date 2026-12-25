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
        ContainerEngine, ContainerEngineEngine, GetItemParams, HistoryPut, HostClient, ItemExtraKind, ItemPatch, LibraryEntry, LibraryNew,
        ListFacetsParams, ListItemsParams, PlayChange, PutLibraryFileParams, RatingValue, SettingsPut, TranscodeRequest,
    },
    module::{BackupPrepared, CommandRequest, JobRunWhy, Person, PersonChannelsOff, PlayOpen, PlayRef, Playing, PlayingKind},
    web::{Router, get},
};
use witty_host::{Options, PASSWORD, WittyHost, people};
use witty_screens::{Action, Answer};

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

/// What a command hears of the password: whether it was right, and the names of its params.
fn heard(cx: &Cx, r: &CommandRequest) -> Answer {
    told(&format!("ran {}", cx.confirmed()));
    Answer::message(format!("{} {:?}", cx.confirmed(), r.params.keys().collect::<Vec<_>>()), "info")
}

/// A disc image inside something else, read in ranges. `how` is what is wrong with the answer.
async fn image(axum::extract::Path(how): axum::extract::Path<String>, headers: axum::http::HeaderMap) -> axum::response::Response {
    let body: Vec<u8> = (0..=255).collect();
    let range = headers.get("range").and_then(|r| r.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-'));
    let Some((from, to)) = range.and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?))) else {
        return axum::response::IntoResponse::into_response(body);
    };
    let changed = witty::data().unwrap().join("files/changed").exists();
    let etag = match how.as_str() {
        "weak" => "W/\"1\"",
        _ if changed => "\"2\"",
        _ => "\"1\"",
    };
    let mut a = axum::response::Response::builder().status(match how.as_str() {
        "whole" => 200,
        "moved" => 302,
        _ => 206,
    });
    if how == "moved" {
        a = a.header("location", "/image/good");
    }
    if how != "untagged" {
        a = a.header("etag", etag);
    }
    let said = if how == "other" { from + 1 } else { from };
    a.header("content-range", format!("bytes {said}-{to}/256")).body(body[from..=to].to_vec().into()).unwrap()
}

fn album(base: &Playing) -> Vec<Playing> {
    let one = |title: &str| Playing { title: title.into(), ..base.clone() };
    let adult = witty::module::RatingValue { system: "us-tv".into(), value: "TV-MA".into() };
    let next = Some(PlayRef { key: Some("station/7".into()), ..Default::default() });
    vec![one("One"), Playing { rating: Some(adult), ..one("Adult") }, Playing { next, ..one("Three") }]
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
        Some("now") => Playing {
            live: Some(true),
            now_playing: Some("/stations/7/now".into()),
            ttl: Some(600),
            renew: Some("/stations/7/fresh".into()),
            ..base
        },
        Some("album") => Playing { title: "One".into(), queue: album(&base), start: Some(0), ..base },
        Some("queue-start") => Playing { title: "One".into(), queue: album(&base), start: Some(3), ..base },
        Some("queue-elsewhere") => {
            let away = Playing { stream: "https://example.com/live".into(), ..base.clone() };
            Playing { queue: vec![base.clone(), away], ..base }
        }
        Some("of-item") => Playing { keep: Some(true), item: Some("4".into()), ..base },
        Some("of-hidden") => Playing { item: Some("3".into()), ..base },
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
                .route("/stations/{id}/fresh", get(|| async { r#"{"kind":"music","stream":"/stations/8/live","title":"Station 7"}"# }))
                .route("/stations/{id}/now", get(|| async { r#"{"title":"A song","subtitle":""}"# }))
                .route("/pictures/{id}", get(|| async { "picture" }))
                .route("/image/{how}", get(image))
                .route("/me", get(|| async { "me" })),
        )
        .play(|_, ask| async move {
            witty::log("info", "scan", "a line of a topic");
            witty::log("warn", "scan", "a warning of a topic");
            witty::log("info", "", "a line of none");
            playing(&ask)
        })
        .command("wipe", |cx: Cx, r| async move { Ok(heard(&cx, &r)) })
        .command("tidy", |cx: Cx, r| async move { Ok(heard(&cx, &r)) })
        .event("user.limits.changed", |cx: Cx, e| async move {
            let l = cx.limits_of(e.data["user"].as_str().unwrap_or_default()).await;
            told(&format!("limits {:?} {}", l.max_age(), l.channel_off(PersonChannelsOff::Tuner)));
            Ok(())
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
"/stations/{id}/fresh":{"get":{"operationId":"stationFresh","x-witty-auth":"ticket","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"},"example":"7"}],"responses":{"200":{"description":"A new address."}}}},
"/stations/{id}/now":{"get":{"operationId":"stationNow","x-witty-auth":"ticket","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"},"example":"7"}],"responses":{"200":{"description":"What plays."}}}},
"/pictures/{id}":{"get":{"operationId":"picture","x-witty-auth":"ticket","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"},"example":"7"}],"responses":{"200":{"description":"A picture."}}}},
"/image/{how}":{"get":{"operationId":"image","x-witty-auth":"host","parameters":[{"name":"how","in":"path","required":true,"schema":{"type":"string"},"example":"good"}],"responses":{"200":{"description":"The image."}}}},
"/me":{"get":{"operationId":"me","x-witty-auth":"user","responses":{"200":{"description":"Me."}}}}}}"#;

const SCREENS: &str = r#"{"sdui":9,"module":"test","commands":[
{"op":"test:wipe","label":"Delete everything","reauth":true},{"op":"test:tidy","label":"Tidy"}]}"#;

fn start(more: Value, change: impl FnOnce(Options) -> Options) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let mut permissions =
        ["library.read", "library.write", "library.files.write", "history.write", "sessions", "transcode", "jobs", "data", "users.read"]
            .map(permission)
            .to_vec();
    permissions.push(json!({"capability":"containers","why":"The test needs it.","images":["example/emulator:1.2"],"engines":["podman"]}));
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","settings":"settings.json","routes":"routes.json","ui":{"documents":["screens.json"]},
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "data":{"backup":"library"},
        "views":{"map":{"root":"web","images":["https://tiles.example.org"],"imageSettings":["tiles"]}},
        "extends":{"players":[{"mediaKinds":["music"],"open":true}],"jobs":[{"id":"later","label":"Later","process":"main","after":"1m"}]},
        "declares":{"logTopics":[{"id":"scan","label":"Scanning"}]},
        "permissions": permissions});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let settings = json!({"type":"object","properties":{"tiles":{"type":"string","format":"address-template","default":""},"name":{"type":"string","default":""}}});
    std::fs::create_dir(dir.path().join("web")).unwrap();
    for (name, text) in [
        ("witty.json", m.to_string()),
        ("settings.json", settings.to_string()),
        ("routes.json", ROUTES.into()),
        ("screens.json", SCREENS.into()),
        ("web/index.html", "<!doctype html><title>Map</title>".into()),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.manifest.is_some(), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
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

/// What the host sent of a kind of event since it was listened to.
fn said(heard: &mut tokio::sync::broadcast::Receiver<witty::module::Event>, kind: &str) -> Vec<Value> {
    std::iter::from_fn(|| heard.try_recv().ok()).filter(|e| e.r#type == kind).map(|e| e.data).collect()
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
async fn a_title_says_which_extras_it_has() {
    let (_d, h) = start(json!({}), |o| o.extra("1", "gone", ItemExtraKind::Interview).extra("4", "5", ItemExtraKind::Other));
    let detail = Some(true);
    let c = h.client(None);
    let of = |id: &'static str| {
        let c = h.client(None);
        async move { c.get_item(id, &GetItemParams { detail, ..Default::default() }).await.unwrap().detail.unwrap().extras }
    };
    let extras = of("1").await;
    let told: Vec<_> = extras.iter().map(|e| (e.id.as_str(), e.kind, e.min_age)).collect();
    assert_eq!(told, [("8", ItemExtraKind::Trailer, Some(0)), ("2", ItemExtraKind::Featurette, Some(12))]);
    assert_eq!((of("3").await.len(), of("4").await.len()), (0, 1));
    let page = c.list_items(&ListItemsParams { ids: Some("1".into()), detail, ..Default::default() }).await.unwrap();
    assert_eq!(page.items[0].detail.as_ref().unwrap().extras, extras, "one item and a page say the same");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_age_limit_holds_for_extras_too() {
    // Item 3 is for 16 and up, the others here are for everyone; Sam has a limit. Movie 4 has no extras of its own.
    let (_d, h) = start(json!({}), |o| {
        o.extra("4", "3", ItemExtraKind::Interview).extra("4", "5", ItemExtraKind::Trailer).extra("3", "5", ItemExtraKind::Trailer)
    });
    let [alex, sam, _] = people();
    let asked = GetItemParams { detail: Some(true), ..Default::default() };
    let of = |c: HostClient, id: &'static str| {
        let asked = asked.clone();
        async move { c.get_item(id, &asked).await.unwrap().detail.unwrap().extras }
    };
    let kinds = |l: &[witty::host::ItemExtra]| l.iter().map(|e| (e.id.clone(), e.min_age)).collect::<Vec<_>>();
    let all = vec![("5".to_owned(), Some(0)), ("3".to_owned(), Some(16))];
    assert_eq!(kinds(&of(h.client(None), "4").await), all, "trailers first, each with its age");
    assert_eq!(kinds(&of(h.client(Some(&alex)), "4").await), all);
    assert_eq!(kinds(&of(h.client(Some(&sam)), "4").await), all[..1], "not the one over the limit");
    assert_eq!(kinds(&of(h.client(None), "3").await), [("5".to_owned(), Some(16))], "a title's age is its extras' too");
    assert_eq!(refused(h.client(Some(&sam)).get_item("3", &asked).await), (404, "WM4001".into()));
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

#[tokio::test(flavor = "multi_thread")]
async fn a_play_goes_through_its_queue_and_keeps_the_history_of_its_item() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, _] = people();
    // Sam doesn't hear of the one that is over Sam's limit, and the queue goes on past it.
    for (who, titles) in [(&alex, vec!["One", "Adult", "Three"]), (&sam, vec!["One", "Three"])] {
        let a = h.open_play(who, &key("album"), None).await.unwrap();
        let mut heard = vec![h.play(&a.session).unwrap().title];
        assert!(h.play_on(&a.session, false).await.unwrap().is_none(), "nothing came before");
        for _ in 1..titles.len() {
            let b = h.play_on(&a.session, true).await.unwrap().unwrap();
            assert_eq!(b.session, a.session, "one session for the queue");
            heard.push(h.play(&b.session).unwrap().title);
        }
        assert_eq!(heard, titles);
        // Past its end it is what the last one says comes next.
        let next = h.play_on(&a.session, true).await.unwrap().unwrap();
        assert_eq!(h.play(&next.session).unwrap().key.as_deref(), Some("station/7"));
        assert!(h.play(&a.session).is_none(), "the one before has ended");
    }
    for bad in ["queue-elsewhere", "queue-start"] {
        assert_eq!(refused(h.open_play(&alex, &key(bad), None).await), (502, "WM4058".into()), "{bad}");
    }

    // A key whose history is an item's begins where that was left, and moves it.
    let one = h.open_play(&alex, &key("of-item"), None).await.unwrap();
    h.play_at(&one.session, 42.0).unwrap();
    assert_eq!(h.open_play(&alex, &key("of-item"), None).await.unwrap().at, 42.0);
    // Item 3 is over Sam's age limit, so a key that says it is that item's is too.
    assert!(h.open_play(&alex, &key("of-hidden"), None).await.is_ok());
    assert_eq!(refused(h.open_play(&sam, &key("of-hidden"), None).await).0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_play_says_what_plays_now_and_gets_new_addresses_while_it_is_allowed() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, ..] = people();
    let a = h.open_play(&alex, &key("now"), None).await.unwrap();
    let now = h.now_playing(&a.session).await.unwrap();
    assert_eq!((now.title.as_deref(), now.subtitle.as_deref()), (Some("A song"), Some("")));
    assert_eq!(h.play(&a.session).unwrap().title, "A song");
    let b = h.renew_play(&a.session).await.unwrap();
    assert!(b.stream.starts_with("/stations/8/live?ticket="), "the module said where: {}", b.stream);
    h.stop_play(&a.session);
    assert_eq!(refused(h.renew_play(&a.session).await).0, 404, "an ended session has no more addresses");
    let a = h.open_play(&alex, &key("station/7"), None).await.unwrap();
    let b = h.renew_play(&a.session).await.unwrap();
    assert!(b.stream.starts_with("/stations/7/live?ticket=") && b.stream != a.stream, "a new ticket: {}", b.stream);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rated_file_is_never_seen_by_a_profile_it_is_not_for() {
    for slow in [false, true] {
        let (dir, h) = start(json!({}), |o| o);
        let c = h.client(None);
        let sam = people()[1].clone();
        let lib = c.create_library(&LibraryNew { name: "Shows".into(), kind: "music".into(), folder: Some(true) }).await.unwrap().id;
        h.set_slow_scan(slow);
        let file = dir.path().join("sound");
        std::fs::write(&file, b"sound").unwrap();
        let rated = |v: &str| RatingValue { system: "us-tv".into(), value: v.into() };
        for (path, value) in [("adult.mp3", "TV-MA"), ("odd.mp3", "unheard of"), ("fine.mp3", "TV-G")] {
            witty::files::write_from_rated(&c, &lib, path, &file, &rated(value)).await.unwrap();
        }
        h.finish_scans();
        let all = || ListItemsParams { library: Some(lib.clone()), ..Default::default() };
        assert_eq!(ids(&c, all()).await.len(), 3);
        assert_eq!(h.client(Some(&sam)).list_items(&all()).await.unwrap().items.len(), 1, "slow: {slow}");
        // An entry that takes the file in without a rating keeps the file's.
        let taken = LibraryEntry { file: Some("adult.mp3".into()), ..entry("test://episode/1", "music", None) };
        let id = c.put_library_items(&lib, &vec![taken]).await.unwrap().remove(0).id;
        assert_eq!(refused(h.client(Some(&sam)).get_item(&id, &GetItemParams::default()).await).0, 404);
        assert_eq!(refused(h.open_play(&sam, &item(&id), None).await).0, 404);
        // Half a rating is no rating, and nothing is written.
        let half = PutLibraryFileParams { rating: Some("TV-MA".into()), rating_system: None };
        assert_eq!(refused(c.put_library_file(&lib, "half.mp3", &half, 1, axum::body::Body::from("x")).await).0, 400);
        assert!(!h.library_folder(&lib).unwrap().join("half.mp3").exists());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_s_file_goes_only_where_that_person_may_add_and_never_over_another() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, robin] = people();
    let folder = tempfile::tempdir().unwrap();
    h.give_library_folder("103", folder.path()).unwrap();
    let write = |who: Option<&Person>, path: &'static str| {
        let c = h.client(who);
        async move { witty::files::write(&c, "103", path, b"photo".to_vec()).await }
    };
    assert_eq!(refused(write(None, "a.jpg").await), (403, "WM4048".into()), "the module itself may not");
    assert_eq!(refused(write(Some(&sam), "a.jpg").await), (403, "WM4048".into()));
    h.let_add(&sam, "103", true);
    write(Some(&sam), "a.jpg").await.unwrap();
    assert_eq!(refused(write(Some(&sam), "a.jpg").await), (409, "WM4043".into()), "never over one that is there");
    assert_eq!(refused(write(Some(&robin), "b.jpg").await), (403, "WM4048".into()));
    write(Some(&alex), "b.jpg").await.unwrap();
    let may = |who: Option<Person>| {
        let c = h.client(who.as_ref());
        async move { c.list_libraries().await.unwrap().libraries.into_iter().find(|l| l.id == "103").unwrap().may_add }
    };
    assert_eq!((may(Some(sam.clone())).await, may(Some(robin)).await, may(None).await), (Some(true), Some(false), None));
    // Not for the module alone to take away, nor for a person who may add there no more.
    assert_eq!(refused(h.client(None).delete_library_file("103", "a.jpg").await).0, 403);
    h.let_add(&sam, "103", false);
    assert_eq!(refused(h.client(Some(&sam)).delete_library_file("103", "a.jpg").await).0, 403);
    assert_eq!(refused(write(Some(&sam), "c.jpg").await), (403, "WM4048".into()));
    assert!(folder.path().join("a.jpg").exists());
    h.client(Some(&alex)).delete_library_file("103", "a.jpg").await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_a_person_may_see_is_shared() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, _] = people();
    let all = |i: &[&str]| i.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(h.shareable(&alex, &all(&["1", "3"])).unwrap().len(), 2);
    assert_eq!(refused(h.shareable(&sam, &all(&["1", "3"]))).0, 404, "one that is hidden refuses them all");
    assert_eq!(refused(h.shareable(&alex, &[])).0, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_needs_the_password_runs_only_with_it() {
    let (d, h) = start(json!({}), |o| o);
    let [alex, ..] = people();
    let ask = |name: &'static str, confirm: Option<Value>| {
        let mut params = BTreeMap::from([("a".to_owned(), json!(1))]);
        params.extend(confirm.map(|c| ("confirm".to_owned(), c)));
        let (h, alex) = (h.clone(), alex.clone());
        async move { h.command(Some(&alex), name, &CommandRequest { params, ..Default::default() }).await.map(|a| a.message) }
    };
    let needs = (403, "WM4062".to_owned());
    // The module writes a line each time one of its commands runs.
    let ran = || std::fs::read_to_string(h.data().join("db/told")).unwrap_or_default().matches("ran ").count();
    assert_eq!(refused(ask("wipe", None).await), needs, "not without it");
    for wrong in [json!({}), json!(true), json!(null), json!({"password": null})] {
        assert_eq!(refused(ask("wipe", Some(wrong.clone())).await).0, 403, "{wrong}");
    }
    assert_eq!(refused(ask("wipe", Some(json!({"password": "guess"}))).await), (403, "WM2011".into()));
    assert_eq!(ran(), 0, "the module isn't called before the right one");
    assert_eq!(ask("wipe", Some(json!({"password": PASSWORD}))).await.unwrap(), "true [\"a\"]", "it never gets the password");
    // A page can't be used to guess it: past a few wrong ones there is a wait, for a right one as well.
    for _ in 0..5 {
        assert_eq!(refused(ask("wipe", Some(json!({"password": "guess"}))).await), (403, "WM2011".into()));
    }
    for p in ["guess", PASSWORD] {
        assert_eq!(refused(ask("wipe", Some(json!({"password": p}))).await), (429, "WM2013".into()));
    }
    assert_eq!(ran(), 1, "the right one ran it once, and nothing else did");
    // One that doesn't ask for it isn't confirmed, and never gets one that was sent all the same.
    assert_eq!(ask("tidy", Some(json!({"password": PASSWORD}))).await.unwrap(), "false [\"a\"]");
    // Nobody can be asked: no person, and no way to say that they confirmed it.
    let nobody = CommandRequest { params: [("confirm".to_owned(), json!({"password": PASSWORD}))].into(), ..Default::default() };
    assert_eq!(refused(h.command(None, "wipe", &nobody).await), (403, "WM2011".into()));
    // When the file that says so can't be read, every command needs it.
    std::fs::write(d.path().join("screens.json"), "{").unwrap();
    assert_eq!(refused(ask("tidy", None).await), needs);

    // An app on its own has no passwords, so it never runs there: not with a test's password either.
    let (_d, h) = start(json!({}), |o| Options { app: true, ..o });
    let r = CommandRequest { params: [("confirm".to_owned(), json!({"password": PASSWORD}))].into(), ..Default::default() };
    let me = h.people().remove(0);
    assert_eq!(refused(h.command(Some(&me), "wipe", &r).await).0, 403);
    assert_eq!(refused(h.command(Some(&me), "wipe", &CommandRequest::default()).await), needs);
}

#[tokio::test(flavor = "multi_thread")]
async fn hello_says_what_not_every_host_can() {
    let (_d, h) = start(json!({}), |o| o.can(["share"]));
    assert_eq!(h.client(None).hello().await.unwrap().can, ["share", "people"]);
    let [alex, ..] = people();
    let (_d, h) = start(json!({}), |o| Options { people: vec![alex], ..o });
    assert!(h.client(None).hello().await.unwrap().can.is_empty(), "one person has nobody else to choose");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_s_play_action_of_a_key_becomes_one_of_streams() {
    let (_d, h) = start(json!({}), |o| o);
    let [alex, sam, _] = people();
    let a = h.play_action(&alex, &Action::play_key("test", "now")).await.unwrap();
    let s = a.as_stream().expect("an app can play it");
    assert!(s.url.starts_with("/api/v2/modules/test/stations/7/live?ticket="), "{}", s.url);
    assert_eq!(
        (s.renew, s.now_playing),
        (format!("/api/v2/playbacks/{}/renew", s.session), format!("/api/v2/playbacks/{}/now", s.session))
    );
    assert_eq!((s.ttl, s.live, s.cast), (600, true, false));
    for (who, titles) in [(&alex, vec!["One", "Adult", "Three"]), (&sam, vec!["One", "Three"])] {
        let a = h.play_action(who, &Action::play_key("test", "album")).await.unwrap();
        let (list, start) = a.queued().expect("an app can play all of it");
        let heard: Vec<_> = list.iter().map(|q| if let witty_screens::Queued::Stream(s) = q { s.title.as_str() } else { "" }).collect();
        assert_eq!((heard, start), (titles, 0), "what the person may not play isn't in it");
    }
    assert_eq!(refused(h.play_action(&alex, &Action::play_key("other", "now")).await).0, 404);
    assert_eq!(refused(h.play_action(&alex, &Action::play_key("test", "")).await).0, 400);
    assert_eq!(refused(h.play_action(&sam, &Action::play_key("test", "adult")).await).0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_s_limits_are_the_module_s_own_and_right_after_they_change() {
    let (_d, h) = start(json!({"events":{"subscribe":["user.limits.changed"]}}), |o| o);
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    h.change_limits("1", |p| p.limits = vec!["test.adult".into(), "other.secret".into(), "tester.secret".into()]).unwrap();
    let l = c.get_user_limits("1").await.unwrap();
    assert_eq!((l.limits.as_slice(), l.limited), (&["test.adult".to_owned()][..], true), "another module's is never named");
    let alex = h.asked(Some(&people()[0]), "main", Duration::from_secs(1)).context.person.unwrap();
    assert_eq!((alex.limits, alex.limited), (l.limits, true), "nor in who asks");
    // Of another module's switch alone it says that there is a limit, and not which.
    h.change_limits("1", |p| p.limits = vec!["other.secret".into()]).unwrap();
    let l = c.get_user_limits("1").await.unwrap();
    assert!(l.limits.is_empty() && l.limited);

    h.change_limits("2", |p| (p.max_age, p.channels_off) = (Some(9), vec![PersonChannelsOff::Tuner])).unwrap();
    let l = c.get_user_limits("2").await.unwrap();
    assert_eq!((l.max_age, l.channels_off.as_slice(), l.limited), (Some(9), &[PersonChannelsOff::Tuner][..], true));
    let said = h.data().join("db/told");
    for _ in 0..500 {
        if std::fs::read_to_string(&said).is_ok_and(|t| t.contains("limits Some(9) true")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // No answer about somebody is every limit there is.
    h.send("user.limits.changed", json!({"user": "nobody"}));
    for _ in 0..500 {
        if std::fs::read_to_string(&said).is_ok_and(|t| t.contains("limits Some(0) true")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(std::fs::read_to_string(&said).unwrap().contains("limits Some(0) true"));
    let told = std::fs::read_to_string(&said).unwrap();
    assert!(told.contains("limits Some(9) true"), "the module sees the new ones when it hears of it: {told}");
    // A kind of channel alone is a limit too.
    h.change_limits("2", |p| (p.max_age, p.limits) = (None, vec![])).unwrap();
    assert!(c.get_user_limits("2").await.unwrap().limited);

    assert_eq!(refused(c.get_user_limits("nope").await), (404, "WM4001".into()));
    let without = h.client_with(None, &["library.read".to_owned()]);
    assert_eq!(refused(without.get_user_limits("2").await).0, 403, "users.read is needed");
    let sam = people()[1].clone();
    assert_eq!(refused(h.client(Some(&sam)).get_user_limits("1").await).0, 403, "a person who isn't an administrator can't ask");
}

#[tokio::test(flavor = "multi_thread")]
async fn media_comes_from_a_route_that_answers_in_ranges_and_stays_the_same() {
    let (_d, h) = start(json!({}), |o| o.most_sessions(20));
    let mut heard = h.heard();
    let [alex, sam, _] = people();
    let ask = |more: Value| {
        let mut all = json!({"item": "1", "profile": "auto", "media": {"container": "mpeg", "extents": [[0, 10, 20], [0, -1, 5], [0, 200, 56]]},
            "route": {"operationId": "image", "path": {"how": "good"}}});
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<TranscodeRequest>(all).unwrap()
    };
    let c = h.client(None);
    let session = c.transcode(&ask(json!({"length": 5.0}))).await.unwrap().session.unwrap();
    assert_eq!(h.read_media(&session, 10, 3).await.unwrap(), [10, 11, 12]);
    for how in ["whole", "moved", "weak", "untagged", "other", "nope/../good"] {
        let r = c.transcode(&ask(json!({"route": {"operationId": "image", "path": {"how": how}}}))).await;
        let good = how.contains('/');
        // A value with a slash is one part of the path, so it is only a name the route doesn't know.
        assert_eq!(r.is_ok(), good, "{how}");
        if let Err(p) = r {
            assert_eq!((p.status, p.code.as_str()), (502, "WM4063"), "{how}");
        }
    }
    let past = json!({"extents": [[0, 200, 57]]});
    let named = json!({"files": ["a.iso"], "extents": [[0, 0, 1]]});
    let second = json!({"extents": [[1, 0, 1]]});
    for (why, bad) in [
        ("past the end", json!({"media": past})),
        ("a file as well", json!({"media": named})),
        ("another file", json!({"media": second})),
        ("file as well", json!({"file": 0})),
        ("no item", json!({"item": null})),
        ("no media", json!({"media": null})),
        ("up", json!({"route": {"operationId": "image", "path": {"how": ".."}}})),
        ("an input as well", json!({"input": "a.mpg"})),
    ] {
        assert_eq!(refused(c.transcode(&ask(bad)).await).0, 400, "{why}");
    }
    let elsewhere = json!({"route": {"operationId": "https://example.com/a"}});
    assert_eq!(refused(c.transcode(&ask(elsewhere)).await).0, 404, "only a route of the module's own");
    // The item says who may see it: 3 is over Sam's age.
    assert_eq!(refused(h.client(Some(&sam)).transcode(&ask(json!({"item": "3"}))).await).0, 404);
    h.client(Some(&alex)).transcode(&ask(json!({"item": "3"}))).await.unwrap();

    // It changes while it plays: the session ends, and says why.
    std::fs::create_dir_all(h.data().join("files")).unwrap();
    std::fs::write(h.data().join("files/changed"), "").unwrap();
    assert_eq!(refused(h.read_media(&session, 10, 3).await), (502, "WM4063".into()));
    assert!(!h.sessions().contains(&session));
    assert_eq!(said(&mut heard, "transcode.ended"), [json!({"session": session, "reason": "source"})]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warm_session_is_one_like_any_other() {
    let (_d, h) = start(json!({}), |o| o);
    let c = h.client(None);
    let ask = |more: Value| {
        let mut all = json!({"item": "1", "profile": "auto", "warm": true});
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value::<TranscodeRequest>(all).unwrap()
    };
    let session = c.transcode(&ask(json!({}))).await.unwrap().session.unwrap();
    assert_eq!((h.session_warm(&session), h.sessions().len()), (Some(true), 1), "it counts");
    assert_eq!(refused(c.transcode(&ask(json!({"still": true}))).await).0, 400);
    assert_eq!(h.end_idle_sessions(std::time::Instant::now() + Duration::from_secs(120)), 1, "nobody asked for it");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_somebody_plays_goes_before_what_is_warm() {
    let (_d, h) = start(json!({}), |o| o.most_sessions(2));
    let c = h.client(None);
    let ask = |warm: bool| serde_json::from_value::<TranscodeRequest>(json!({"item": "1", "profile": "auto", "warm": warm})).unwrap();
    let first = c.transcode(&ask(true)).await.unwrap().session.unwrap();
    let second = c.transcode(&ask(true)).await.unwrap().session.unwrap();
    assert_eq!(refused(c.transcode(&ask(true)).await), (503, "WM4053".into()), "warm ones are bounded");
    let played = c.transcode(&ask(false)).await.unwrap().session.unwrap();
    assert!(!h.sessions().contains(&first) && h.sessions().contains(&second), "the oldest nobody asked for makes room");
    c.transcode(&ask(false)).await.unwrap();
    assert!(!h.sessions().contains(&second) && h.sessions().contains(&played));
    assert_eq!(refused(c.transcode(&ask(false)).await), (503, "WM4053".into()), "what plays isn't ended for another");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_rates_its_own_items_and_the_age_limit_holds_at_once() {
    let (_d, h) = start(json!({}), |o| o.identified(&["1", "3"]).admin_rating("3"));
    let [_, sam, _] = people();
    let (c, kid) = (h.client(None), h.client(Some(&sam)));
    let to = |value: &str| serde_json::from_value::<ItemPatch>(json!({"rating": {"system": "us-tv", "value": value}})).unwrap();
    kid.get_item("1", &GetItemParams::default()).await.unwrap();
    assert_eq!(refused(c.update_item("2", &to("TV-G")).await), (403, "WM4009".into()), "not one it identified: no way round a limit");
    let other = h.client_as_module("another", &["library.write".into()]);
    assert_eq!(refused(other.update_item("1", &to("TV-G")).await), (403, "WM4009".into()));
    assert_eq!(refused(c.update_item("3", &to("TV-G")).await), (409, "WM4069".into()), "an administrator's stays");
    assert_eq!(refused(c.update_item("1", &to("")).await).0, 400);
    c.update_item("1", &to("TV-MA")).await.unwrap();
    assert_eq!(refused(kid.get_item("1", &GetItemParams::default()).await).0, 404, "over their age");
    c.update_item("1", &to("TV-G")).await.unwrap();
    kid.get_item("1", &GetItemParams::default()).await.unwrap();
    c.update_item("1", &to("made-up")).await.unwrap();
    assert_eq!(refused(kid.get_item("1", &GetItemParams::default()).await).0, 404, "one nobody knows hides it");
}

#[tokio::test(flavor = "multi_thread")]
async fn guesses_count_for_the_person_who_is_signed_in_and_a_restart_keeps_them() {
    let keep = tempfile::tempdir().unwrap();
    let kept = keep.path().to_owned();
    let (d, h) = start(json!({}), |o| Options { keep: Some(kept.clone()), ..o });
    let [alex, sam, _] = people();
    let wipe = |h: &WittyHost, who: Option<&witty::module::Person>, password: &str| {
        let params = BTreeMap::from([("confirm".to_owned(), json!({"password": password, "person": "1", "user": "1"}))]);
        let (h, who) = (h.clone(), who.cloned());
        async move { h.command(who.as_ref(), "wipe", &CommandRequest { params, ..Default::default() }).await }
    };
    for _ in 0..5 {
        assert_eq!(refused(wipe(&h, Some(&sam), "guess").await), (403, "WM2011".into()));
    }
    for _ in 0..8 {
        assert_eq!(refused(wipe(&h, None, "guess").await).0, 403, "without a person there is nobody to count it for");
    }
    assert_eq!(refused(wipe(&h, Some(&sam), PASSWORD).await), (429, "WM2013".into()));
    wipe(&h, Some(&alex), PASSWORD).await.expect("nobody is locked out by somebody else's guesses");
    h.stop().await;

    // The wait goes on, whatever starts again.
    let c = witty_manifest::check(d.path(), None);
    let mut o = Options::new(d.path(), c.manifest.unwrap(), c.routes, BTreeMap::new());
    o.keep = Some(kept);
    let again = WittyHost::start(o).unwrap();
    // The wait may be over by now, which takes a second; the count isn't, so the next one waits longer.
    let mut soon = 0;
    for _ in 0..3 {
        soon += usize::from(refused(wipe(&again, Some(&sam), "guess").await).0 == 429);
    }
    assert!(soon >= 2, "a restart gives no new guesses");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_changes_the_kind_of_its_own_items_alone() {
    let scan = json!({"extends": {"scan": {"process": "main", "libraryKinds": ["movies"], "itemKinds": ["show", "album"]}}});
    let (_d, h) = start(scan, |o| o.identified(&["1", "3"]).admin_kind("3"));
    let mut heard = h.heard();
    let c = h.client(None);
    let to = |kind: &str| serde_json::from_value::<ItemPatch>(json!({"kind": kind, "title": "New"})).unwrap();
    assert_eq!(refused(c.update_item("2", &to("show")).await), (403, "WM4009".into()), "not one it identified");
    let other = h.client_as_module("another", &["library.write".into()]);
    assert_eq!(refused(other.update_item("1", &to("show")).await), (403, "WM4009".into()));
    assert_eq!(refused(c.update_item("1", &to("episode")).await), (400, "WM4064".into()), "not one it declared");
    assert_eq!(refused(c.update_item("3", &to("show")).await), (409, "WM4065".into()), "an administrator's stays");
    assert!(serde_json::from_value::<ItemPatch>(json!({"kind": "hologram"})).is_err(), "never guessed");
    let one = c.get_item("1", &GetItemParams::default()).await.unwrap();
    assert_eq!((one.kind.as_str(), one.title.as_str()), ("movie", "Sample film one"), "what is refused changes nothing");

    // Music is off for them: what it is now is what counts.
    h.change_limits("1", |p| p.kinds_off = vec![witty::module::PersonKindsOff::Music]).unwrap();
    let alex = people()[0].clone();
    let ask: TranscodeRequest = serde_json::from_value(json!({"item": "1", "profile": "auto"})).unwrap();
    h.client(Some(&alex)).transcode(&ask).await.unwrap();
    assert_eq!(c.update_item("1", &to("album")).await.unwrap().kind, "album");
    assert_eq!(refused(h.client(Some(&alex)).transcode(&ask).await), (403, "WM4013".into()));
    let told = said(&mut heard, "library.item.changed").len();
    assert_eq!(told, 1, "what is refused tells nobody");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_a_test_gives_has_the_modules_own_word() {
    let (_d, h) = start(json!({}), |o| o.identified_as("1", "game"));
    let one = h.client(None).get_item("1", &GetItemParams::default()).await.unwrap();
    assert_eq!((one.module.as_deref(), one.module_kind.as_deref()), (Some("test"), Some("game")));
}
