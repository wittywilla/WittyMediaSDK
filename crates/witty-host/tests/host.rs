// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module on WittyHost: this test program, started again as the module.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};
use witty::{
    Cx, Module, Problem,
    host::{
        EmitEvent, GetStatsHistoryParams, GetStatsNowParams, ItemPatch, ListFolderParams, ListItemsParams, Notification, PersonSettings,
        PutStoreParams, StorePut,
    },
    web::{Json, Path, Router, get, post},
};
use witty_diag::Diagnostic;
use witty_host::{Asset, Kind, Options, Readers, WittyHost, people};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    /// Makes the host call a path names, and answers with what came of it.
    async fn ask(cx: Cx, Path(what): Path<String>) -> Result<Json<Value>, Problem> {
        let h = cx.host();
        let patch = ItemPatch { title: Some("New".into()), ..Default::default() };
        let hex = |s: &str| {
            String::from_utf8(s.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect())
                .unwrap()
        };
        Ok(Json(match what.as_str() {
            w if w.starts_with("ids=") => {
                json!(h.list_items(&ListItemsParams { ids: Some(w[4..].into()), ..Default::default() }).await?)
            }
            // browse-<path in hex>-<hidden>-<limit>-<offset>
            w if w.starts_with("browse-") => {
                let p: Vec<&str> = w.split('-').collect();
                let q = ListFolderParams {
                    path: hex(p[1]),
                    show_hidden: Some(p[2] == "1"),
                    limit: p[3].parse().ok(),
                    offset: p[4].parse().ok(),
                };
                json!(h.list_folder(&q).await?)
            }
            "places" => json!(h.list_places().await?),
            "stats" => json!(h.get_stats_catalog().await?),
            w if w.starts_with("stats-now=") => {
                json!(h.get_stats_now(&GetStatsNowParams { sections: Some(w[10..].into()) }).await?)
            }
            // stats-history-<range>-<series, comma separated>
            w if w.starts_with("stats-history-") => {
                let p: Vec<&str> = w.splitn(4, '-').collect();
                let series = p.get(3).filter(|s| !s.is_empty()).map(|s| s.to_string());
                json!(h.get_stats_history(&GetStatsHistoryParams { range: p[2].into(), series }).await?)
            }
            "stats-drives" => json!(h.get_stats_drives().await?),
            "stats-report" => json!(h.get_stats_report().await?),
            "stats-as-module" => json!(cx.host_as_module().get_stats_catalog().await?),
            "libraries" => json!(h.list_libraries().await?),
            "hello" => json!(h.hello().await?),
            "items" => json!(h.list_items(&ListItemsParams { limit: Some(2), ..Default::default() }).await?),
            "users" => json!(h.list_users().await?),
            "change" => json!(h.update_item("item-1", &patch).await?),
            "change-as-module" => json!(cx.host_as_module().update_item("item-1", &patch).await?),
            "settings" => json!(h.get_settings().await?),
            "mine-set" => json!(h.put_my_settings(&mine(json!({"volume": 9}))).await?),
            "mine-clear" => json!(h.put_my_settings(&mine(json!({"volume": null}))).await?),
            "mine-wrong" => json!(h.put_my_settings(&mine(json!({"volume": "loud"}))).await?),
            "mine-server" => json!(h.put_my_settings(&mine(json!({"colour": "blue"}))).await?),
            "mine-unknown" => json!(h.put_my_settings(&mine(json!({"nope": 1}))).await?),
            "mine-as-module" => json!(cx.host_as_module().put_my_settings(&mine(json!({"volume": 9}))).await?),
            "settings-as-module" => json!(cx.host_as_module().get_settings().await?),
            "put" => json!(h.put_store("a/b", &Default::default(), &StorePut { value: json!([1]) }).await?),
            "put-old" => {
                json!(h.put_store("a/b", &PutStoreParams { if_match: Some("7".into()) }, &StorePut { value: json!([2]) }).await?)
            }
            "get" => json!(h.get_store("a/b").await?),
            "notify" => json!(h.notify(&Notification { title: "Hi".into(), ..Default::default() }).await?),
            "emit" => json!(h.emit_event(&EmitEvent { r#type: "done".into(), data: json!({"n": 1}) }).await?),
            "emit-wrong" => json!(h.emit_event(&EmitEvent { r#type: "done".into(), data: json!({"n": "x"}) }).await?),
            "way-out" => json!(std::env::var("HTTPS_PROXY").ok()),
            _ => json!(h.get_secret("key").await?),
        }))
    }
    let m = Module::new()
        .routes(Router::new().route("/ask/{what}", get(ask)).route("/admin", post(|| async {})).route("/file", get(|| async { "bytes" })))
        .job("tidy", |cx, run| async move { cx.progress(&run, 0.5, "half").await })
        .check("up", |_| async {
            Ok(witty::module::CheckResult { ok: false, detail: Some("nothing answered".into()), fix: Some("Start it.".into()) })
        })
        .event("user.deleted", |cx: Cx, e| async move {
            cx.host().put_store("deleted", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("library.removed", |cx: Cx, e| async move {
            cx.host().put_store("removed", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        });
    let _ = m.run().await;
}

fn mine(values: Value) -> PersonSettings {
    PersonSettings { values: serde_json::from_value(values).unwrap() }
}

fn start(more: Value, change: impl FnOnce(&mut Options)) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let op =
        |id: &str, auth: &str, more: &str| format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}",{more}"responses":{{"204":{{}}}}}}"#);
    let param = r#""parameters":[{"name":"what","in":"path","required":true,"schema":{"type":"string"}}],"#;
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/ask/{{what}}":{{"get":{}}},"/admin":{{"post":{}}},"/file":{{"get":{}}}}}}}"#,
        op("ask", "user", param),
        op("admin", "admin", ""),
        op("file", "ticket", "")
    );
    let ask = |c: &str| json!({"capability": c, "why": "The test needs it.", "optional": c == "secrets"});
    let all =
        ["library.read", "library.write", "users.read", "store", "notify", "jobs", "events.emit", "secrets", "files.browse", "stats.read"];
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","routes":"api.json","settings":"settings.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": all.map(ask),
        "extends":{"jobs":[{"id":"tidy","label":"Tidy","process":"main","byHand":true}],
            "checks":[{"id":"up","label":"Is it up","process":"main"}]},
        "events":{"subscribe":["user.deleted"],"emit":[{"type":"done","schema":"done.json"}]}});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    for (name, text) in [
        ("witty.json", m.to_string()),
        ("api.json", routes),
        (
            "settings.json",
            r#"{"properties":{"colour":{"type":"string","default":"red"},
            "volume":{"type":"integer","minimum":0,"maximum":10,"default":5,"x-witty-scope":"person"}}}"#
                .into(),
        ),
        ("done.json", r#"{"type":"object","properties":{"n":{"type":"integer"}}}"#.into()),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(Diagnostic::to_string).collect::<String>());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let commands = BTreeMap::from([("main".to_owned(), [&exe, "--exact", "child", "--nocapture"].map(Into::into).into())]);
    let mut o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, commands);
    change(&mut o);
    (dir, WittyHost::start(o).unwrap())
}

async fn ask(h: &WittyHost, person: usize, what: &str) -> (u16, Value) {
    let r = Request::get(format!("/ask/{what}")).header("cookie", "secret=1").body(Body::empty()).unwrap();
    let a = h.request(people().get(person), r).await.unwrap();
    let status = a.status().as_u16();
    (status, serde_json::from_slice(&to_bytes(a.into_body(), 1 << 20).await.unwrap()).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_api() {
    let (_d, h) = start(json!({}), |o| o.refuse = vec!["secrets".into(), "store".into()]);
    let (admin, sam) = (0, 1);
    assert_eq!(ask(&h, sam, "hello").await.1["module"], "test");
    let (_, items) = ask(&h, sam, "items").await;
    assert_eq!((items["items"].as_array().unwrap().len(), &items["next"]), (2, &json!("2")));
    assert_eq!(ask(&h, admin, "users").await.1["users"].as_array().unwrap().len(), 3);

    // A person's token does what both they and the module may.
    assert_eq!(ask(&h, sam, "change").await.0, 403);
    assert_eq!(ask(&h, admin, "change").await.1["title"], "New");
    assert_eq!(ask(&h, sam, "change-as-module").await.0, 200);

    assert_eq!(ask(&h, sam, "secret").await.1["code"], "WM2003", "an optional capability can be refused");
    assert_eq!(ask(&h, sam, "put").await.0, 200, "and one that isn't optional can't");
    assert_eq!(ask(&h, sam, "put-old").await.1["code"], "WM4002");
    assert_eq!(ask(&h, sam, "get").await.1, json!({"key": "a/b", "value": [1], "version": 1}));

    assert_eq!(ask(&h, sam, "settings").await.1["values"]["colour"], "red");
    assert!(h.set_settings([("colour".to_owned(), json!(1))].into()).is_err());
    h.set_settings([("colour".to_owned(), json!("blue"))].into()).unwrap();
    assert_eq!(ask(&h, sam, "settings").await.1["values"]["colour"], "blue");

    ask(&h, sam, "notify").await;
    assert_eq!(ask(&h, sam, "emit").await.0, 200);
    assert_eq!(ask(&h, sam, "emit-wrong").await.1["code"], "WM3002");
    let kinds: Vec<Kind> = h.record().since(0).iter().map(|e| e.kind).collect();
    assert!([Kind::HostCall, Kind::RouteCall, Kind::Notification, Kind::Emitted, Kind::State].iter().all(|k| kinds.contains(k)));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn routes_let_in_whom_they_say() {
    let (_d, h) = start(json!({}), |_| {});
    let people = people();
    let call = async |person, method: &str, path: &str| {
        let r = Request::builder().method(method).uri(path).body(Body::empty()).unwrap();
        h.request(person, r).await.map_or_else(|p| p.status, |a| a.status().as_u16())
    };
    assert_eq!(call(None, "GET", "/ask/hello").await, 401);
    assert_eq!(call(Some(&people[1]), "POST", "/admin").await, 403);
    assert_eq!(call(Some(&people[0]), "POST", "/admin").await, 200);
    assert_eq!(call(Some(&people[0]), "GET", "/not/there").await, 404);
    assert_eq!(call(None, "GET", &format!("/file?ticket={}", h.ticket("/file"))).await, 200);
    assert_eq!(call(None, "GET", &format!("/file?ticket={}", h.ticket("/ask"))).await, 401, "a ticket is for a path");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn jobs_and_events() {
    let (_d, h) = start(json!({}), |_| {});
    h.run_job("tidy", Default::default()).await.unwrap();
    assert!(h.record().since(0).iter().any(|e| e.kind == Kind::Job && e.data["done"] == 0.5));
    assert_eq!(h.run_job("other", Default::default()).await.unwrap_err().status, 404);

    let found = h.run_check("up").await.unwrap();
    assert_eq!((found.ok, found.fix.as_deref()), (false, Some("Start it.")));
    let states: Vec<_> = h.record().since(0).iter().filter(|e| e.kind == Kind::Check).map(|e| e.data["state"].clone()).collect();
    assert_eq!(states, ["started", "not ok"]);
    assert_eq!(h.run_check("other").await.unwrap_err().status, 404);

    h.delete_person(2);
    wait(&h, "deleted").await;
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_has_settings_of_their_own() {
    let (_d, h) = start(json!({}), |_| {});
    let (admin, sam) = (0, 1);
    // The default, for a person, and in the server's values for a call that acts for nobody.
    let s = ask(&h, sam, "settings").await.1;
    assert_eq!((&s["values"]["volume"], &s["person"]["volume"], &s["values"]["colour"]), (&json!(5), &json!(5), &json!("red")));
    assert!(ask(&h, sam, "settings-as-module").await.1.get("person").is_none(), "no person in the call, none in the answer");
    assert_eq!(ask(&h, sam, "settings-as-module").await.1["values"]["volume"], 5);

    // Each person has their own.
    assert_eq!(ask(&h, sam, "mine-set").await.0, 200);
    assert_eq!(ask(&h, sam, "settings").await.1["person"]["volume"], 9);
    assert_eq!(ask(&h, admin, "settings").await.1["person"]["volume"], 5);
    assert_eq!(ask(&h, sam, "settings").await.1["values"]["volume"], 5, "the server's values keep the default");
    assert_eq!(h.person_settings(people().get(sam).unwrap().id)["volume"], 9);

    // Null takes it away, so the default applies again.
    assert_eq!(ask(&h, sam, "mine-clear").await.0, 200);
    assert_eq!(ask(&h, sam, "settings").await.1["person"]["volume"], 5);

    // What isn't allowed, and what it says.
    let wrong = ask(&h, sam, "mine-wrong").await;
    assert_eq!((wrong.0, wrong.1["detail"].as_str().unwrap().contains("/volume")), (400, true), "{wrong:?}");
    let server = ask(&h, sam, "mine-server").await;
    assert_eq!((server.0, server.1["detail"].as_str().unwrap().starts_with("colour ")), (400, true), "{server:?}");
    let unknown = ask(&h, sam, "mine-unknown").await;
    assert_eq!((unknown.0, unknown.1["detail"].as_str().unwrap().starts_with("nope ")), (400, true), "{unknown:?}");
    let nobody = ask(&h, sam, "mine-as-module").await;
    assert_eq!((nobody.0, nobody.1["code"].as_str()), (403, Some("WM4003")));
    assert_eq!(ask(&h, sam, "settings").await.1["person"]["volume"], 5, "nothing refused changed anything");

    // An admin changes the server's, not a person's.
    let by_admin = h.set_settings([("volume".to_owned(), json!(1))].into()).unwrap_err();
    assert!(by_admin.detail.starts_with("volume "), "{by_admin:?}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_settings_are_there_next_time() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    assert_eq!(ask(&h, 1, "mine-set").await.0, 200);
    h.stop().await;
    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    assert_eq!(ask(&h, 1, "settings").await.1["person"]["volume"], 9);
    assert_eq!(ask(&h, 2, "settings").await.1["person"]["volume"], 5);
    assert_eq!(ask(&h, 1, "mine-clear").await.0, 200);
    h.stop().await;
    let (_d, h) = start(json!({}), |o| o.keep = Some(k));
    assert_eq!(ask(&h, 1, "settings").await.1["person"]["volume"], 5, "a removed value stays removed");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_kept_is_there_next_time() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    assert_eq!(ask(&h, 1, "put").await.0, 200);
    h.stop().await;
    let (_d, h) = start(json!({}), |o| o.keep = Some(k));
    assert_eq!(ask(&h, 1, "get").await.1["value"], json!([1]));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_waits_for_a_module_that_sleeps_and_outlives_the_host() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    h.delete_person(2);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h.record().since(0).iter().all(|e| e.kind != Kind::State), "the event doesn't ask to start the module");
    h.stop().await;

    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    ask(&h, 1, "hello").await;
    wait(&h, "deleted").await;
    h.stop().await;

    // One that says so does start it.
    let (_d, h) = start(json!({"events":{"subscribe":[{"type":"user.deleted","wake":true}]}}), |_| {});
    h.delete_person(2);
    wait(&h, "deleted").await;
    h.stop().await;
}

async fn wait(h: &WittyHost, key: &str) {
    for _ in 0..200 {
        if h.stored().contains(&key.to_owned()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it never came: {:?}", h.record().since(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_module_with_the_network_gets_a_way_out() {
    let (_d, h) = start(json!({}), |_| {});
    assert_eq!(ask(&h, 1, "way-out").await.1, json!(null));
    h.stop().await;
    let network = json!([{"capability":"network","why":"The test needs it.","hosts":["api.example.com"],"optional":true}]);
    let (_d, h) = start(json!({ "permissions": network, "events": {}, "extends": {} }), |_| {});
    let url = ask(&h, 1, "way-out").await.1.as_str().unwrap().to_owned();
    let at = url.rsplit('@').next().unwrap().to_owned();
    assert!(tokio::net::TcpStream::connect(&at).await.is_ok());
    h.stop().await;
    let (_d, h) = start(json!({ "permissions": network, "events": {}, "extends": {} }), |o| o.refuse = vec!["network".into()]);
    assert_eq!(ask(&h, 1, "way-out").await.1, json!(null), "and not when it is refused");
    h.stop().await;
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn browse(path: &str, hidden: bool, limit: i64, offset: i64) -> String {
    format!("browse-{}-{}-{limit}-{offset}", hex(path), u8::from(hidden))
}

fn names(v: &Value) -> Vec<&str> {
    v["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn items_can_be_asked_for_by_id() {
    let (_d, h) = start(json!({}), |_| {});
    let ids = |v: &Value| v["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let (status, v) = ask(&h, 1, "ids=item-3,item-1,nope,item-5").await;
    assert_eq!(
        (status, ids(&v)),
        (200, ["item-3", "item-1", "item-5"].map(String::from).to_vec()),
        "in the order asked, unknown ones left out"
    );
    assert_eq!(ids(&ask(&h, 1, "ids=nope").await.1), Vec::<String>::new());
    assert_eq!(ids(&ask(&h, 1, "ids=item-1,item-1").await.1).len(), 2, "what is asked twice comes twice");
    let many = (0..501).map(|i| format!("item-{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(ask(&h, 1, &format!("ids={many}")).await.0, 400, "at most 500");
    let ok = (0..500).map(|i| format!("item-{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(ask(&h, 1, &format!("ids={ok}")).await.0, 200);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscribed_module_hears_that_a_library_was_removed() {
    let subscribe = json!({"events":{"subscribe":["user.deleted","library.removed"]}});
    let (_d, h) = start(json!({"events": subscribe["events"]}), |_| {});
    ask(&h, 1, "hello").await;
    assert_eq!(ask(&h, 1, "libraries").await.1["libraries"].as_array().unwrap().len(), 7);
    h.remove_library("films").unwrap();
    wait(&h, "removed").await;
    let heard = h.record().since(0).into_iter().find(|e| e.kind == Kind::Event && e.data["type"] == "library.removed").unwrap();
    assert_eq!(heard.data["data"], json!({"library": "films", "kind": "movies"}));
    assert_eq!(ask(&h, 1, "libraries").await.1["libraries"].as_array().unwrap().len(), 6);
    assert_eq!(ask(&h, 1, "ids=item-1,item-4").await.1["items"].as_array().unwrap().len(), 1, "its items went with it");
    assert_eq!(h.remove_library("films").unwrap_err().status, 404);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_address_serves_one_item_for_ten_minutes() {
    let (_d, h) = start(json!({}), |_| {});
    let sam = people()[1].clone();
    let url = h.image_url("http://127.0.0.1:1", &sam, "item-1", "primary", Some(300)).unwrap();
    let ticket = url.split("ticket=").nth(1).unwrap();
    assert!(url.starts_with("http://127.0.0.1:1/api/items/item-1/image?ticket="));
    let (kind, bytes) = h.picture("item-1", ticket).unwrap();
    let svg = String::from_utf8(bytes).unwrap();
    assert!(
        kind == "image/svg+xml" && svg.contains("Sample film one") && svg.contains("for Sam") && svg.contains("width=\"300\""),
        "{svg}"
    );
    assert!(h.picture("item-2", ticket).is_err(), "another item");
    assert!(h.picture("item-1", &format!("{ticket}x")).is_err(), "a ticket that was changed");
    let gone = h.image_url_lasting("http://h", &sam, "item-1", "thumb", None, Duration::ZERO).unwrap();
    assert!(h.picture("item-1", gone.split("ticket=").nth(1).unwrap()).is_err(), "after it ran out");
    assert_eq!(h.image_url("http://h", &sam, "nope", "primary", None).unwrap_err().status, 404);
    assert_eq!(h.image_url("http://h", &sam, "item-1", "huge", None).unwrap_err().status, 400);
    assert_eq!(h.image_url("http://h", &sam, "item-1", "primary", Some(4097)).unwrap_err().status, 400);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_motion_address_serves_the_clip_of_one_item_for_ten_minutes() {
    let (_d, h) = start(json!({}), |_| {});
    let sam = people()[1].clone();
    let url = h.motion_url("http://127.0.0.1:1", &sam, "item-5").unwrap();
    let ticket = url.split("ticket=").nth(1).unwrap();
    assert!(url.starts_with("http://127.0.0.1:1/api/items/item-5/motion?ticket="));
    let (kind, bytes) = h.motion("item-5", ticket).unwrap();
    assert_eq!(kind, "video/mp4");
    assert_eq!(&bytes[4..8], b"ftyp", "an MP4");
    assert!(h.motion("item-1", ticket).is_err(), "another item");
    assert!(h.motion("item-5", &format!("{ticket}x")).is_err(), "a ticket that was changed");
    let picture = h.image_url("http://h", &sam, "item-5", "primary", None).unwrap();
    assert!(h.motion("item-5", picture.split("ticket=").nth(1).unwrap()).is_err(), "a picture's address isn't a clip's");
    assert!(h.picture("item-5", ticket).is_err(), "nor the other way round");
    let gone = h.motion_url_lasting("http://h", &sam, "item-5", Duration::ZERO).unwrap();
    assert!(h.motion("item-5", gone.split("ticket=").nth(1).unwrap()).is_err(), "after it ran out");
    let none = h.motion_url("http://h", &sam, "item-1").unwrap_err();
    assert_eq!((none.status, none.code.as_str()), (404, "WM4008"), "an item with no clip");
    assert_eq!(h.motion_url("http://h", &sam, "nope").unwrap_err().status, 404);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_administrator_browses_the_folders_of_the_computer() {
    let (_d, h) = start(json!({}), |_| {});
    let t = tempfile::tempdir().unwrap();
    let root = t.path().canonicalize().unwrap();
    for d in ["beta", "Alpha", ".secret"] {
        std::fs::create_dir(root.join(d)).unwrap();
    }
    for (f, n) in [("zed.txt", 3), ("apple.txt", 5), (".hidden", 1)] {
        std::fs::write(root.join(f), vec![b'x'; n]).unwrap();
    }
    let at = root.to_str().unwrap();
    let (admin, sam) = (0, 1);

    let (status, v) = ask(&h, admin, &browse(at, false, 100, 0)).await;
    assert_eq!((status, names(&v)), (200, vec!["Alpha", "beta", "apple.txt", "zed.txt"]), "folders first, by name without case");
    assert_eq!((v["total"].as_i64(), v["more"].as_bool()), (Some(4), Some(false)));
    let file = &v["entries"][2];
    assert_eq!((file["dir"].as_bool(), file["size"].as_i64(), file["hidden"].as_bool()), (Some(false), Some(5), Some(false)));
    assert!(file["modified"].is_string() && v["entries"][0]["dir"] == true && v["entries"][0].get("size").is_none());
    assert!(v.get("note").is_none());

    let v = ask(&h, admin, &browse(at, true, 100, 0)).await.1;
    assert_eq!(names(&v), [".secret", "Alpha", "beta", ".hidden", "apple.txt", "zed.txt"]);
    assert_eq!(v["entries"][0]["hidden"], true);

    // Pages.
    let v = ask(&h, admin, &browse(at, true, 4, 0)).await.1;
    assert_eq!((names(&v).len(), v["more"].as_bool(), v["total"].as_i64()), (4, Some(true), Some(6)));
    let v = ask(&h, admin, &browse(at, true, 4, 4)).await.1;
    assert_eq!((names(&v), v["more"].as_bool()), (vec!["apple.txt", "zed.txt"], Some(false)));
    assert!(names(&ask(&h, admin, &browse(at, true, 4, 60)).await.1).is_empty());

    // A link says what it leads to.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("beta"), root.join("to-dir")).unwrap();
        std::os::unix::fs::symlink(root.join("gone"), root.join("to-nothing")).unwrap();
        let v = ask(&h, admin, &browse(at, false, 100, 0)).await.1;
        let by = |n: &str| v["entries"].as_array().unwrap().iter().find(|e| e["name"] == n).unwrap().clone();
        assert_eq!((by("to-dir")["dir"].clone(), by("to-dir")["link"].clone()), (json!(true), json!("dir")));
        assert_eq!((by("to-nothing")["dir"].clone(), by("to-nothing")["link"].clone()), (json!(false), json!("missing")));
        assert!(by("beta").get("link").is_none());
    }

    // What isn't a folder, and what isn't there.
    assert_eq!(ask(&h, admin, &browse(&format!("{at}/zed.txt"), false, 10, 0)).await.0, 400);
    assert_eq!(ask(&h, admin, &browse(&format!("{at}/nowhere"), false, 10, 0)).await.1["code"], "WM4001");
    assert_eq!(ask(&h, admin, &browse("relative/path", false, 10, 0)).await.0, 400);

    // Network paths.
    for p in ["//server/share", "\\\\server\\share", "\\\\?\\UNC\\server\\share", "/\\server", "\\/server"] {
        let (status, v) = ask(&h, admin, &browse(p, false, 10, 0)).await;
        assert_eq!((status, v["code"].as_str()), (400, Some("WM4005")), "{p}");
    }

    // Only an administrator.
    for what in [browse(at, false, 10, 0), "places".to_owned()] {
        let (status, v) = ask(&h, sam, &what).await;
        assert_eq!((status, v["code"].as_str()), (403, Some("WM4004")), "{what}");
    }

    let places = ask(&h, admin, "places").await.1;
    assert!(places["drives"].is_array() && places["folders"].is_array());
    for d in places["drives"].as_array().unwrap() {
        assert!(d["total"].as_i64().unwrap() >= d["free"].as_i64().unwrap());
    }
    if let Some(home) = std::env::home_dir().filter(|h| h.is_dir()) {
        assert_eq!(places["folders"][0]["kind"], "home");
        assert_eq!(places["folders"][0]["path"], home.to_str().unwrap());
    }
    h.stop().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_cannot_be_read_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, h) = start(json!({}), |_| {});
    let t = tempfile::tempdir().unwrap();
    let locked = t.path().canonicalize().unwrap().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // The superuser reads anything.
    let reads = std::fs::read_dir(&locked).is_ok();
    let (status, v) = ask(&h, 0, &browse(locked.to_str().unwrap(), false, 10, 0)).await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(status, 200);
    if !reads {
        assert_eq!((v["note"].as_str(), names(&v).len()), (Some("denied"), 0));
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn statistics_are_for_the_person_asking() {
    let (_d, h) = start(json!({}), |_| {});
    let (admin, sam) = (0, 1);

    // What each person may see, and how the catalogue says so.
    let c = ask(&h, admin, "stats").await.1;
    assert_eq!((c["access"]["visible"].clone(), c["access"]["full"].clone(), c["everySec"].clone()), (json!(true), json!(true), json!(2)));
    assert_eq!(c["sections"].as_array().unwrap().len(), 14);
    assert_eq!(c["series"].as_array().unwrap().len(), 14);
    assert_eq!(c["ranges"], json!(["15m", "1h", "6h", "24h", "7d", "30d", "90d"]));
    let gpu = c["sections"].as_array().unwrap().iter().find(|s| s["id"] == "gpu").unwrap();
    assert_eq!((gpu["available"].clone(), gpu["why"].is_string()), (json!(false), true), "what a server can't show says why");
    let c = ask(&h, sam, "stats").await.1;
    assert_eq!(c["access"], json!({"visible": true, "full": false}));
    let ids: Vec<&str> = c["sections"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!((ids, c["series"].clone()), (vec!["server", "streams", "games", "libraries"], json!([])));

    // A call that acts for nobody is refused.
    let none = ask(&h, sam, "stats-as-module").await;
    assert_eq!((none.0, none.1["code"].as_str()), (403, Some("WM4007")));

    // One reading: sections asked for, limited to what the person has, and moving a little each time.
    let a = ask(&h, admin, "stats-now=cpu,memory,streams").await.1;
    assert!(a["cpu"]["percent"].is_f64() && a["memory"]["total"].is_i64() && a.get("net").is_none() && a.get("server").is_none());
    assert_eq!(a["streams"].as_array().unwrap().len(), 2);
    let b = ask(&h, admin, "stats-now=cpu").await.1;
    assert_ne!(a["cpu"]["percent"], b["cpu"]["percent"], "the numbers change from call to call");
    assert!((a["cpu"]["percent"].as_f64().unwrap() - b["cpu"]["percent"].as_f64().unwrap()).abs() < 40.0, "and only a little");
    let s = ask(&h, sam, "stats-now=").await.1;
    assert!(s.get("cpu").is_none() && s["server"]["name"].is_null(), "no machine and no server name for a limited person");
    assert_eq!(
        s["streams"].as_array().unwrap().iter().map(|x| x["user"].clone()).collect::<Vec<_>>(),
        [json!("Sam")],
        "only their own streams"
    );
    assert!(ask(&h, sam, "stats-now=cpu").await.1.get("cpu").is_none(), "asking for the machine gets nothing, not an error");

    // History is for the whole machine, and checks what it is asked.
    let v = ask(&h, admin, "stats-history-1h-cpu,memory").await.1;
    assert_eq!(v["stepSec"], 60);
    let times = v["times"].as_array().unwrap().len();
    assert_eq!(
        (
            v["series"]["cpu"].as_array().unwrap().len(),
            v["series"]["memory"].as_array().unwrap().len(),
            v["series"].as_object().unwrap().len()
        ),
        (times, times, 2)
    );
    assert!(v["peak"]["cpu"].is_array());
    let all = ask(&h, admin, "stats-history-15m-").await.1;
    assert_eq!(all["series"].as_object().unwrap().len(), 14, "none named is all of them");
    assert_eq!(ask(&h, admin, "stats-history-2h-cpu").await.0, 400);
    assert_eq!(ask(&h, admin, "stats-history-1h-nope").await.0, 400);
    for what in ["stats-history-1h-cpu", "stats-drives"] {
        let r = ask(&h, sam, what).await;
        assert_eq!((r.0, r.1["code"].as_str()), (403, Some("WM4004")), "{what}");
    }
    let d = ask(&h, admin, "stats-drives").await.1;
    assert!(d["drives"][0]["checked"].as_bool().unwrap());

    // The report: the whole of it, or the libraries and what was watched.
    let full = ask(&h, admin, "stats-report").await.1;
    assert!(full["database"].is_object() && full["duplicates"].is_object() && full["peak"].is_object());
    let own = ask(&h, sam, "stats-report").await.1;
    assert!(own["database"].is_null() && own["duplicates"].is_null() && own["libraries"].as_array().unwrap().len() == 7);
    assert!(!own["mostWatched"].as_array().unwrap().is_empty());

    // The owner's choice.
    h.set_stats_viewers(witty_host::Viewers::Admins);
    assert_eq!(ask(&h, sam, "stats").await.1["access"], json!({"visible": false, "full": false}));
    let r = ask(&h, sam, "stats-now=").await;
    assert_eq!((r.0, r.1["code"].as_str()), (403, Some("WM4007")));
    assert_eq!(ask(&h, sam, "stats-report").await.0, 403);
    assert_eq!(ask(&h, admin, "stats-now=server").await.0, 200, "administrators always may");
    h.stop().await;
}

// ---- Readers

/// A module that has two views, and reads `formats` with the first. The second is no reader.
fn reader_module(id: &str, formats: &[&str], readers: &Readers) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let m = json!({"id":id,"name":"Reader","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha",
        "views":{"read":{"root":"web","fallback":false},"plain":{"root":"web","fallback":false}},
        "extends":{"readers":[{"formats":formats,"view":"read"}]}});
    std::fs::create_dir(dir.path().join("web")).unwrap();
    std::fs::write(dir.path().join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.path().join("witty.json"), m.to_string()).unwrap();
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(Diagnostic::to_string).collect::<String>());
    let mut o = Options::new(dir.path(), c.manifest.unwrap(), None, BTreeMap::new());
    o.readers = readers.clone();
    (dir, WittyHost::start(o).unwrap())
}

const BASE: &str = "http://127.0.0.1:1";

fn call(h: &WittyHost, person: usize, view: &str, item: Option<&str>, method: &str, params: Value) -> Result<Value, Problem> {
    h.reader_call(BASE, &people()[person], view, item, method, params)
}

fn ticket(url: &str) -> &str {
    url.rsplit("ticket=").next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_reader_call_works_for_the_item_the_view_was_opened_with() {
    let (_d, h) = reader_module("reader", &["cbz", "pdf", "epub"], &Readers::default());
    let sam = people()[1].clone();
    let ok = |item: &str, method: &str, params: Value| {
        let a = call(&h, 1, "read", Some(item), method, params).unwrap_or_else(|p| panic!("{method}: {p}"));
        assert_eq!(witty_schemas::check_reader_result(method, &a), [], "{method}: {a}");
        a
    };

    // What the view is given when it opens.
    for (item, format) in [("item-9", "cbz"), ("item-10", "pdf"), ("item-11", "epub")] {
        let params = h.reader_open(&sam, "read", item).unwrap();
        assert_eq!(witty_schemas::check_reader_params(&params), [], "{params}");
        assert_eq!((params["item"].as_str(), params["format"].as_str(), params["start"].as_f64()), (Some(item), Some(format), Some(0.0)));
        assert!(params["book"]["title"].as_str().unwrap().starts_with("Sample"), "{params}");
    }
    assert_eq!(h.reader_open(&sam, "read", "item-9").unwrap()["reading"], "ltr");
    assert!(h.reader_open(&sam, "read", "item-11").unwrap().get("reading").is_none(), "only comics have a way of reading");

    // A comic: five pages drawn by code, each its own address.
    assert_eq!(ok("item-9", "reader.info", json!({})), json!({"pages": 5}));
    let url = ok("item-9", "reader.page", json!({"n": 2}))["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:1/api/reader/item-9/page/2?ticket="), "{url}");
    let (kind, bytes) = h.reader_page("item-9", 2, ticket(&url)).unwrap();
    assert!(kind == "image/svg+xml" && String::from_utf8(bytes).unwrap().contains("<title>Page 3</title>"));
    assert!(h.reader_page("item-9", 3, ticket(&url)).is_err(), "the address is for page 2 only");
    assert_eq!(call(&h, 1, "read", Some("item-9"), "reader.page", json!({"n": 5})).unwrap_err().code, "WM4001");

    // A PDF: the bytes of a small, valid file.
    let file = ok("item-10", "reader.file", json!({}));
    assert_eq!(file["size"], 605, "its size");
    let (kind, bytes) = h.reader_file("item-10", ticket(file["url"].as_str().unwrap())).unwrap();
    assert!(kind == "application/pdf" && bytes.starts_with(b"%PDF-") && bytes.len() == 605 && bytes.ends_with(b"%%EOF\n"));
    assert!(h.reader_file("item-9", ticket(file["url"].as_str().unwrap())).is_err(), "another item");

    // An EPUB: a spine, a chapter without what runs code, and a search.
    let info = ok("item-11", "reader.info", json!({}));
    assert_eq!(info["spine"], json!(["text/one.xhtml", "text/two.xhtml"]));
    assert_eq!(info["toc"][1], json!({"title": "The long way home", "href": "text/two.xhtml"}));
    assert!(info["words"].as_array().unwrap().iter().all(|w| w.as_u64().unwrap() > 10), "{info}");
    let url = ok("item-11", "reader.chapter", json!({"path": "text/one.xhtml"}))["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:1/api/reader/item-11/chapter?path=text%2Fone.xhtml&ticket="), "{url}");
    let (kind, bytes) = h.reader_chapter("item-11", "text/one.xhtml", ticket(&url)).unwrap();
    let html = String::from_utf8(bytes).unwrap();
    assert_eq!(kind, "text/html; charset=utf-8");
    assert!(html.contains("The keeper lit the lantern"), "{html}");
    for gone in ["script", "steal", "onclick", "onload", "iframe", "javascript:", "example.com"] {
        assert!(!html.contains(gone), "{gone} in {html}");
    }
    assert!(h.reader_chapter("item-11", "text/two.xhtml", ticket(&url)).is_err(), "the address is for one chapter");
    assert_eq!(call(&h, 1, "read", Some("item-11"), "reader.chapter", json!({"path": "../etc/passwd"})).unwrap_err().code, "WM4001");
    let hits = ok("item-11", "reader.search", json!({"q": "LANTERN"}))["hits"].as_array().unwrap().clone();
    assert_eq!(hits.iter().map(|x| x["chapter"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 0, 0, 1], "{hits:?}");
    assert_eq!(hits[0]["quote"], "lantern");
    assert!(hits[1]["snippet"].as_str().unwrap().contains("lit the lantern at dusk"), "{hits:?}");
    assert!(hits.iter().all(|x| !x["snippet"].as_str().unwrap().contains("margin")), "a style isn't text: {hits:?}");
    assert_eq!(ok("item-11", "reader.search", json!({"q": "zebra"}))["hits"], json!([]));
    let ran_out = h.reader_url_lasting(BASE, &sam, "item-11", &Asset::File, Duration::ZERO);
    assert!(h.reader_file("item-11", ticket(&ran_out)).is_err(), "an address that ran out");

    // Pictures of one format aren't there for another.
    for (item, method, params) in [
        ("item-10", "reader.page", json!({"n": 0})),
        ("item-11", "reader.page", json!({"n": 0})),
        ("item-9", "reader.file", json!({})),
        ("item-9", "reader.chapter", json!({"path": "a"})),
        ("item-10", "reader.search", json!({"q": "a"})),
    ] {
        assert_eq!(call(&h, 1, "read", Some(item), method, params).unwrap_err().code, "WM4016", "{item} {method}");
    }

    // The rest: progress, annotations, settings, the dictionary, a report.
    ok("item-11", "reader.progress", json!({"position": 1.5, "total": 2}));
    assert_eq!(h.reader_open(&sam, "read", "item-11").unwrap()["start"], 1.5, "it starts where the person stopped");
    assert_eq!(h.readers().progress(2, "item-11"), Some((1.5, 2.0)));
    let a = ok(
        "item-11",
        "reader.annotations.add",
        json!({"annotation": {"kind": "highlight", "chapter": 1, "pos": 0.3, "quote": "the fog", "color": "yellow"}}),
    );
    let id = a["annotation"]["id"].as_i64().unwrap();
    assert_eq!((a["annotation"]["note"].as_str(), a["annotation"]["prefix"].as_str()), (Some(""), Some("")), "what is left out is empty");
    ok("item-11", "reader.annotations.update", json!({"id": id, "patch": {"note": "mine", "color": "green"}}));
    let list = ok("item-11", "reader.annotations.list", json!({}))["annotations"].clone();
    assert_eq!(
        (list[0]["note"].as_str(), list[0]["color"].as_str(), list[0]["quote"].as_str()),
        (Some("mine"), Some("green"), Some("the fog"))
    );
    ok("item-11", "reader.annotations.remove", json!({"id": id}));
    assert_eq!(ok("item-11", "reader.annotations.list", json!({}))["annotations"], json!([]));
    assert_eq!(call(&h, 1, "read", Some("item-11"), "reader.annotations.remove", json!({"id": id})).unwrap_err().status, 404);
    assert_eq!(ok("item-11", "reader.settings.get", json!({})), json!({"values": {}}));
    ok("item-11", "reader.settings.save", json!({"values": {"font": "serif", "size": 18}}));
    assert_eq!(ok("item-11", "reader.settings.get", json!({}))["values"]["size"], 18);
    let d = ok("item-11", "reader.define", json!({"word": "Lantern"}));
    assert!(d["definitions"][0]["meanings"][0]["definitions"][0]["definition"].as_str().unwrap().contains("light"), "{d}");
    assert_eq!(ok("item-11", "reader.define", json!({"word": "zebra"})), json!({"definitions": []}));
    ok("item-11", "reader.report", json!({"level": "warn", "message": "a chapter could not be loaded", "detail": {"page": "2"}}));
    let reports = h.readers().reports();
    assert_eq!(
        (reports[0].level.as_str(), reports[0].message.as_str(), &reports[0].detail),
        ("warn", "a chapter could not be loaded", &json!({"page": "2"}))
    );
    assert!(reports[0].from.ends_with(":read"), "{}", reports[0].from);
    assert!(
        h.record().since(0).iter().any(|e| e.kind == Kind::Log && e.data["text"] == "a chapter could not be loaded"),
        "the host keeps it in its log"
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_call_is_only_for_a_reader_view_and_its_own_book() {
    let (_d, h) = reader_module("reader", &["cbz", "pdf"], &Readers::default());
    let sam = people()[1].clone();
    let params = |m: &str| match m {
        "reader.page" => json!({"n": 0}),
        "reader.chapter" => json!({"path": "text/one.xhtml"}),
        "reader.search" => json!({"q": "a"}),
        "reader.annotations.add" => json!({"annotation": {"kind": "bookmark"}}),
        "reader.annotations.update" => json!({"id": 1, "patch": {}}),
        "reader.annotations.remove" => json!({"id": 1}),
        "reader.progress" => json!({"position": 0, "total": 1}),
        "reader.define" => json!({"word": "a"}),
        "reader.settings.save" => json!({"values": {}}),
        "reader.report" => json!({"level": "info", "message": "a"}),
        _ => json!({}),
    };
    for m in witty_schemas::READER_METHODS {
        // A view that no extends.readers names, however it was opened.
        let e = call(&h, 1, "plain", Some("item-9"), m, params(m)).unwrap_err();
        assert_eq!((e.status, e.code.as_str()), (403, "WM4015"), "{m} in a view that isn't a reader");
        let e = call(&h, 1, "nope", Some("item-9"), m, params(m)).unwrap_err();
        assert_eq!(e.code, "WM4015", "{m} in a view the module doesn't have");
        // A reader view that wasn't opened for an item.
        let e = call(&h, 1, "read", None, m, params(m)).unwrap_err();
        assert_eq!(e.code, "WM4015", "{m} with no item");
        // An item the view doesn't read, an item that isn't a book and one that isn't there.
        assert_eq!(
            call(&h, 1, "read", Some("item-11"), m, params(m)).unwrap_err().code,
            "WM4019",
            "{m} for an EPUB the view doesn't claim"
        );
        assert_eq!(call(&h, 1, "read", Some("item-6"), m, params(m)).unwrap_err().code, "WM4019", "{m} for an item that isn't a book");
        assert_eq!(call(&h, 1, "read", Some("nope"), m, params(m)).unwrap_err().code, "WM4001", "{m} for no item");
    }
    assert_eq!(h.reader_open(&sam, "plain", "item-9").unwrap_err().code, "WM4015");
    assert_eq!(h.reader_open(&sam, "read", "item-11").unwrap_err().code, "WM4019");
    assert!(call(&h, 1, "read", Some("item-9"), "reader.thing", json!({})).is_err());

    // Not even with a good method and bad parameters.
    for (m, bad) in
        [("reader.page", json!({"n": -1})), ("reader.progress", json!({"position": "a", "total": 1})), ("reader.define", json!({}))]
    {
        assert_eq!(call(&h, 1, "read", Some("item-9"), m, bad).unwrap_err().status, 400, "{m}");
    }

    // An address made for one book doesn't serve another, however it is asked for.
    let page = h.reader_url_lasting(BASE, &sam, "item-9", &Asset::Page(0), std::time::Duration::from_secs(60));
    let file = h.reader_url_lasting(BASE, &sam, "item-10", &Asset::File, std::time::Duration::from_secs(60));
    assert!(h.reader_page("item-9", 0, ticket(&page)).is_ok());
    assert!(h.reader_page("item-10", 0, ticket(&page)).is_err());
    assert!(h.reader_file("item-10", ticket(&page)).is_err(), "a page's address isn't a file's");
    assert!(h.reader_file("item-9", ticket(&file)).is_err());
    assert!(h.reader_file("item-10", ticket(&file)).is_ok());
    assert!(h.reader_file("item-10", &format!("{}x", ticket(&file))).is_err(), "a ticket that was changed");
    let image = h.image_url(BASE, &sam, "item-10", "primary", None).unwrap();
    assert!(h.reader_file("item-10", ticket(&image)).is_err(), "a picture's address isn't a file's");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn annotations_have_limits_and_belong_to_one_person_and_book() {
    let (_d, h) = reader_module("reader", &["cbz", "pdf", "epub"], &Readers::default());
    let add = |person, item, a: Value| call(&h, person, "read", Some(item), "reader.annotations.add", json!({"annotation": a}));
    let list = |person, item| {
        call(&h, person, "read", Some(item), "reader.annotations.list", json!({})).unwrap()["annotations"].as_array().unwrap().len()
    };

    // Ink is at most 256 KB.
    let ink = |n: usize| json!({"kind": "ink", "data": "x".repeat(n)});
    assert!(add(1, "item-10", ink(256 * 1024 - 2)).is_ok(), "the ink and its quotes are 256 KB");
    assert_eq!(add(1, "item-10", ink(256 * 1024 - 1)).unwrap_err().status, 400);
    let id = call(&h, 1, "read", Some("item-10"), "reader.annotations.list", json!({})).unwrap()["annotations"][0]["id"].clone();
    let patch = json!({"id": id, "patch": {"data": "x".repeat(256 * 1024 + 1)}});
    assert_eq!(call(&h, 1, "read", Some("item-10"), "reader.annotations.update", patch).unwrap_err().status, 400);
    assert_eq!(list(1, "item-10"), 1, "a refused call changes nothing");

    // 10,000 in a book, for one person; other people and books have their own.
    for _ in 1..10_000 {
        add(1, "item-10", json!({"kind": "bookmark"})).unwrap();
    }
    assert_eq!(list(1, "item-10"), 10_000);
    let over = add(1, "item-10", json!({"kind": "bookmark"})).unwrap_err();
    assert_eq!((over.status, over.code.as_str()), (413, "WM4018"));
    assert_eq!(list(1, "item-10"), 10_000);
    assert!(add(1, "item-11", json!({"kind": "bookmark"})).is_ok(), "another book");
    assert!(add(2, "item-10", json!({"kind": "bookmark"})).is_ok(), "another person");
    let first = call(&h, 1, "read", Some("item-10"), "reader.annotations.list", json!({})).unwrap()["annotations"][0]["id"].clone();
    call(&h, 1, "read", Some("item-10"), "reader.annotations.remove", json!({"id": first})).unwrap();
    assert!(add(1, "item-10", json!({"kind": "bookmark"})).is_ok(), "room again");

    // What one person keeps, another can't see, change or remove.
    assert_eq!((list(1, "item-11"), list(2, "item-11"), list(2, "item-10")), (1, 0, 1));
    let mine = call(&h, 1, "read", Some("item-11"), "reader.annotations.list", json!({})).unwrap()["annotations"][0]["id"].clone();
    for (m, p) in
        [("reader.annotations.remove", json!({"id": mine})), ("reader.annotations.update", json!({"id": mine, "patch": {"note": "x"}}))]
    {
        assert_eq!(call(&h, 2, "read", Some("item-11"), m, p).unwrap_err().status, 404, "{m}");
    }
    assert_eq!(list(1, "item-11"), 1);
    let id_in_other_book =
        call(&h, 1, "read", Some("item-10"), "reader.annotations.list", json!({})).unwrap()["annotations"][1]["id"].clone();
    assert_eq!(call(&h, 1, "read", Some("item-11"), "reader.annotations.remove", json!({"id": id_in_other_book})).unwrap_err().status, 404);

    // Where each person stopped is theirs, and a book's.
    call(&h, 1, "read", Some("item-10"), "reader.progress", json!({"position": 0, "total": 1})).unwrap();
    call(&h, 1, "read", Some("item-11"), "reader.progress", json!({"position": 1.25, "total": 2})).unwrap();
    call(&h, 2, "read", Some("item-11"), "reader.progress", json!({"position": 0.5, "total": 2})).unwrap();
    let r = h.readers();
    assert_eq!(
        (r.progress(2, "item-11"), r.progress(3, "item-11"), r.progress(4, "item-11"), r.progress(2, "item-10")),
        (Some((1.25, 2.0)), Some((0.5, 2.0)), None, Some((0.0, 1.0)))
    );
    let start = |p: usize| h.reader_open(&people()[p], "read", "item-11").unwrap()["start"].clone();
    assert_eq!((start(1), start(2), start(0)), (json!(1.25), json!(0.5), json!(0.0)));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_settings_are_shared_by_every_reader_module() {
    let shared = Readers::default();
    let (_a, one) = reader_module("one", &["cbz"], &shared);
    let (_b, two) = reader_module("two", &["pdf"], &shared);
    let (_c, alone) = reader_module("alone", &["pdf"], &Readers::default());
    let get =
        |h: &WittyHost, person, item| call(h, person, "read", Some(item), "reader.settings.get", json!({})).unwrap()["values"].clone();
    call(&one, 1, "read", Some("item-9"), "reader.settings.save", json!({"values": {"font": "serif", "theme": "dark"}})).unwrap();
    assert_eq!(get(&two, 1, "item-10"), json!({"font": "serif", "theme": "dark"}), "the other reader module sees it");
    assert_eq!(get(&two, 2, "item-10"), json!({}), "it is the person's");
    call(&two, 1, "read", Some("item-10"), "reader.settings.save", json!({"values": {"font": "sans"}})).unwrap();
    assert_eq!(get(&one, 1, "item-9"), json!({"font": "sans"}));
    assert_eq!(get(&alone, 1, "item-10"), json!({}), "a host that doesn't share has its own");

    // At most 16 KB, and a refused save keeps what was there.
    let big = json!({"values": {"x": "y".repeat(16 * 1024)}});
    assert_eq!(call(&one, 1, "read", Some("item-9"), "reader.settings.save", big).unwrap_err().status, 400);
    assert_eq!(get(&one, 1, "item-9"), json!({"font": "sans"}));
    let edge = json!({"values": {"x": "y".repeat(16 * 1024 - 8)}});
    assert!(call(&one, 1, "read", Some("item-9"), "reader.settings.save", edge).is_ok());

    // Annotations and where people stopped are shared too: one server, one set.
    call(&one, 1, "read", Some("item-9"), "reader.annotations.add", json!({"annotation": {"kind": "bookmark", "chapter": 3}})).unwrap();
    assert_eq!(shared.annotations(2, "item-9"), 1);
    one.stop().await;
    two.stop().await;
    alone.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dictionary_is_missing_when_a_host_has_none() {
    let (_a, with) = reader_module("with", &["epub"], &Readers::default());
    let (_b, without) = reader_module("without", &["epub"], &Readers::without_dictionary());
    let define = |h: &WittyHost| call(h, 1, "read", Some("item-11"), "reader.define", json!({"word": "fog"}));
    assert_eq!(define(&with).unwrap()["definitions"][0]["word"], "fog");
    let e = define(&without).unwrap_err();
    assert_eq!((e.status, e.code.as_str()), (404, "WM4017"));
    // Nothing else is missing with it.
    assert!(call(&without, 1, "read", Some("item-11"), "reader.search", json!({"q": "fog"})).is_ok());
    with.stop().await;
    without.stop().await;
}
