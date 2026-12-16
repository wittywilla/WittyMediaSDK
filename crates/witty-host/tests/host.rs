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
    host::{EmitEvent, ItemPatch, ListItemsParams, Notification, PutStoreParams, StorePut},
    web::{Json, Path, Router, get, post},
};
use witty_diag::Diagnostic;
use witty_host::{Kind, Options, WittyHost, people};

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
        Ok(Json(match what.as_str() {
            "hello" => json!(h.hello().await?),
            "items" => json!(h.list_items(&ListItemsParams { limit: Some(2), ..Default::default() }).await?),
            "users" => json!(h.list_users().await?),
            "change" => json!(h.update_item("item-1", &patch).await?),
            "change-as-module" => json!(cx.host_as_module().update_item("item-1", &patch).await?),
            "settings" => json!(h.get_settings().await?),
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
        });
    let _ = m.run().await;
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
    let all = ["library.read", "library.write", "users.read", "store", "notify", "jobs", "events.emit", "secrets"];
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
        ("settings.json", r#"{"properties":{"colour":{"type":"string","default":"red"}}}"#.into()),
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
    assert_eq!(call(None, "GET", &format!("/file?ticket={}", h.ticket("file"))).await, 200);
    assert_eq!(call(None, "GET", &format!("/file?ticket={}", h.ticket("ask"))).await, 401, "a ticket is for one route");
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
