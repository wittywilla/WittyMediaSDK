// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The generated client and server, talking over a real local socket.

use axum::{
    body::Body,
    http::{HeaderMap, request::Parts},
    response::{IntoResponse, Response},
};
use std::{sync::Arc, time::Duration};
use witty_api::{
    Caller, Operation, Problem,
    host::{self, HostApi, HostClient},
    rt, socket,
};

struct Host;

impl HostApi for Host {
    type Ctx = String;

    async fn get_item(&self, who: String, id: String, _: host::GetItemParams) -> Result<host::Item, Problem> {
        match id.as_str() {
            "slow" => tokio::time::sleep(Duration::from_secs(5)).await,
            "none" => return Err(Problem::new(404, "WM1", "No such item", id).fix("Look again.")),
            "huge" => return Ok(host::Item { id, title: "x".repeat(rt::MAX_BODY), ..Default::default() }),
            _ => {}
        }
        Ok(host::Item { id, title: who, ..Default::default() })
    }

    async fn list_items(&self, _: String, q: host::ListItemsParams) -> Result<host::ItemPage, Problem> {
        Ok(host::ItemPage { next: Some(format!("{:?} {:?}", q.q, q.limit)), ..Default::default() })
    }

    async fn put_store(&self, _: String, key: String, q: host::PutStoreParams, body: host::StorePut) -> Result<host::StoreValue, Problem> {
        Ok(host::StoreValue { key, value: body.value, version: q.if_match.unwrap_or_default().parse().unwrap_or(0) })
    }

    async fn read_item_file(
        &self,
        _: String,
        h: HeaderMap,
        id: String,
        index: i64,
        _: host::ReadItemFileParams,
    ) -> Result<Response, Problem> {
        Ok(Body::from(format!("{id} {index} {}", h["range"].to_str().unwrap())).into_response())
    }

    async fn notify(&self, _: String, _: host::Notification) -> Result<(), Problem> {
        Ok(())
    }
}

fn guard(op: &'static Operation, p: &Parts) -> Result<String, Problem> {
    let who = p.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if who.is_empty() {
        return Err(Problem::new(401, "WM2001", "Who are you?", op.id));
    }
    Ok(format!("{who} {}", op.capability))
}

fn serve() -> (tempfile::TempDir, rt::Http) {
    let dir = tempfile::tempdir().unwrap();
    let at = socket::address(dir.path(), "host");
    let l = socket::Listener::bind(&at).unwrap();
    tokio::spawn(axum::serve(l, host::router(Arc::new(Host), guard)).into_future());
    (dir, rt::Http::new(&at))
}

#[tokio::test]
async fn calls_arrive_as_they_were_made() {
    let (_dir, http) = serve();
    let c = HostClient(Caller::new(http.clone(), rt::bearer("me").unwrap()));

    let odd = "a/b c%2F?é";
    let item = c.get_item(odd, &Default::default()).await.unwrap();
    assert_eq!((item.id.as_str(), item.title.as_str()), (odd, "Bearer me library.read"));

    let q = host::ListItemsParams { q: Some("x & y=z+é".into()), limit: Some(7), ..Default::default() };
    assert_eq!(c.list_items(&q).await.unwrap().next.unwrap(), r#"Some("x & y=z+é") Some(7)"#);

    let put = host::StorePut { value: serde_json::json!({"a": [1, null]}) };
    let v = c.put_store("k", &host::PutStoreParams { if_match: Some("4".into()) }, &put).await.unwrap();
    assert_eq!((v.value, v.version), (put.value, 4));

    c.notify(&Default::default()).await.unwrap();

    let a = c
        .read_item_file("x", 2, &Default::default(), HeaderMap::from_iter([(axum::http::header::RANGE, "bytes=0-".parse().unwrap())]))
        .await
        .unwrap();
    assert_eq!(axum::body::to_bytes(a.into_body(), 100).await.unwrap(), "x 2 bytes=0-");
}

#[tokio::test]
async fn failures_say_why() {
    let (_dir, http) = serve();
    let c = HostClient(Caller::new(http.clone(), rt::bearer("me").unwrap()).within(Duration::from_millis(200)));

    let p = c.get_item("none", &Default::default()).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str(), p.fix.as_str()), (404, "WM1", "Look again."));
    assert_eq!(c.list_users().await.unwrap_err().code, "WM3001", "an operation the host doesn't have");
    assert_eq!(c.get_item("slow", &Default::default()).await.unwrap_err().code, "WM3005", "one that takes too long");

    let nobody = HostClient(Caller::new(http.clone(), HeaderMap::new()));
    assert_eq!(nobody.get_item("x", &Default::default()).await.unwrap_err().code, "WM2001");

    let raw = |method: &str, path: &str, body: &str| {
        let r = axum::http::Request::builder().method(method).uri(format!("http://h{path}")).header("authorization", "x");
        r.body(Body::from(body.to_owned())).unwrap()
    };
    for (r, status) in [
        (raw("GET", "/v1/nope", ""), 404),
        (raw("DELETE", "/v1/items", ""), 405),
        (raw("GET", "/v1/items?limit=many", ""), 400),
        (raw("POST", "/v1/notify", "{"), 400),
        (raw("POST", "/v1/notify", &" ".repeat(rt::MAX_BODY + 1)), 413),
    ] {
        assert_eq!(http.send(r).await.unwrap().status().as_u16(), status);
    }

    let gone = HostClient(Caller::new(rt::Http::new("/nowhere/at/all.sock"), HeaderMap::new()));
    assert_eq!(gone.hello().await.unwrap_err().code, "WM3005");
}

#[tokio::test]
async fn calls_overlap() {
    let (_dir, http) = serve();
    let c = HostClient(Caller::new(http, rt::bearer("me").unwrap()));
    let slow = tokio::spawn({
        let c = c.clone();
        async move { c.get_item("slow", &Default::default()).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::time::timeout(Duration::from_secs(1), c.get_item("fast", &Default::default()))
        .await
        .expect("a slow call must not hold up another")
        .unwrap();
    slow.abort();
}

#[test]
fn addresses_that_are_too_long_are_refused() {
    let long = socket::address(std::path::Path::new(&format!("/tmp/{}", "x".repeat(200))), "a");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _in = rt.enter();
    assert!(socket::Listener::bind(&long).unwrap_err().to_string().contains("may be at most"));
}

#[tokio::test]
async fn an_answer_over_the_size_cap_is_refused() {
    let (_dir, http) = serve();
    let c = HostClient(Caller::new(http, rt::bearer("me").unwrap()));
    assert!(c.get_item("huge", &Default::default()).await.is_err());
    c.get_item("small", &Default::default()).await.unwrap();
}

#[test]
fn what_is_not_there_is_left_out_times_are_text_and_too_deep_is_refused() {
    let item = serde_json::to_value(host::Item::default()).unwrap();
    assert!(item.as_object().unwrap().values().all(|v| !v.is_null()), "{item}");
    let t: witty_api::Timestamp = "2026-12-22T10:00:00Z".parse().unwrap();
    assert_eq!(serde_json::to_value(t).unwrap(), "2026-12-22T10:00:00Z");
    let deep = format!("{}{}", "[".repeat(5000), "]".repeat(5000));
    assert!(serde_json::from_str::<serde_json::Value>(&deep).is_err());
}
