// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A reader module that takes books apart (`book: true`): the host asks its four host routes for
//! info, pages, chapters and search, and keeps the rest of the reader bridge itself.

use axum::{body::Body, http::Request};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use witty::{
    Module,
    web::{Json, Path, Query, Response, Router, get, header},
};
use witty_host::{Options, WittyHost, people};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    async fn info(Path(item): Path<String>) -> Json<Value> {
        Json(match item.as_str() {
            "9" => json!({"pages": 8}),
            _ => json!({"spine": ["a.xhtml"], "toc": [{"title": "A", "href": "a.xhtml"}], "words": [3]}),
        })
    }
    async fn page(Path((item, n)): Path<(String, usize)>) -> Response {
        // Page 7 is longer than a page may be.
        let bytes = if n == 7 { vec![1; (16 << 20) + 1] } else { format!("{item}:{n}").into_bytes() };
        axum::response::IntoResponse::into_response(([(header::CONTENT_TYPE, "image/x-module")], bytes))
    }
    async fn chapter(Path(item): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
        let path = q.get("path").cloned().unwrap_or_default();
        let html = if path == "big" { "x".repeat((8 << 20) + 1) } else { format!("<p>{item} {path}</p>") };
        axum::response::IntoResponse::into_response(([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html))
    }
    async fn search(Path(item): Path<String>, Query(q): Query<BTreeMap<String, String>>) -> Json<Value> {
        let q = q.get("q").cloned().unwrap_or_default();
        // More than a search may give: the host cuts it to 200.
        let hits: Vec<Value> =
            (0..250).map(|i| json!({"chapter": i, "snippet": format!("{item} {q}"), "quote": q, "prefix": ""})).collect();
        Json(json!({"hits": hits}))
    }
    let m = Module::new().routes(
        Router::new()
            .route("/reader/{item}/info", get(info))
            .route("/reader/{item}/pages/{n}", get(page))
            .route("/reader/{item}/chapter", get(chapter))
            .route("/reader/{item}/search", get(search)),
    );
    let _ = m.run().await;
}

fn start() -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let op = |id: &str, path: &str, query: &str| {
        let q =
            if query.is_empty() { String::new() } else { format!(r#"{{"name":"{query}","in":"query","schema":{{"type":"string"}}}},"#) };
        let n = if path.contains("{n}") { r#",{"name":"n","in":"path","required":true,"schema":{"type":"integer"}}"# } else { "" };
        format!(
            r#""{path}":{{"get":{{"operationId":"{id}","x-witty-auth":"host","parameters":[{q}{{"name":"item","in":"path","required":true,"schema":{{"type":"string"}}}}{n}],"responses":{{"200":{{"description":"x"}}}}}}}}"#
        )
    };
    let paths = [
        op("readerInfo", "/reader/{item}/info", ""),
        op("readerPage", "/reader/{item}/pages/{n}", ""),
        op("readerChapter", "/reader/{item}/chapter", "path"),
        op("readerSearch", "/reader/{item}/search", "q"),
    ]
    .join(",");
    let routes = format!(r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{{paths}}}}}"#);
    let m = json!({"id":"books","name":"Books","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","routes":"api.json","processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "views":{"read":{"root":"web","fallback":false}},
        "extends":{"readers":[{"formats":["cbz","epub"],"view":"read","book":true}]}});
    std::fs::create_dir(dir.path().join("web")).unwrap();
    std::fs::write(dir.path().join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.path().join("witty.json"), m.to_string()).unwrap();
    std::fs::write(dir.path().join("api.json"), routes).unwrap();
    let c = witty_manifest::check(dir.path(), None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let child: Vec<String> = [&exe, "--exact", "child", "--nocapture"].map(Into::into).into();
    let o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, BTreeMap::from([("main".to_owned(), child)]));
    (dir, WittyHost::start(o).unwrap())
}

const BASE: &str = "http://127.0.0.1:1";

fn ticket(url: &str) -> &str {
    url.rsplit("ticket=").next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_takes_books_apart_answers_info_pages_chapters_and_search() {
    let (_d, h) = start();
    let sam = people()[1].clone();
    let ask = |item: &'static str, method: &'static str, params: Value| {
        let (h, sam) = (h.clone(), sam.clone());
        async move { h.reader_ask(BASE, &sam, "read", Some(item), method, params).await }
    };
    // The routes are the host's: nobody else reaches them.
    let direct = h.request(Some(&sam), Request::get("/reader/9/info").body(Body::empty()).unwrap()).await;
    assert_eq!(direct.unwrap_err().code, "WM3007");

    // Info is the module's JSON, for a comic and for an EPUB.
    assert_eq!(ask("9", "reader.info", json!({})).await.unwrap(), json!({"pages": 8}));
    let info = ask("11", "reader.info", json!({})).await.unwrap();
    assert_eq!(info["spine"], json!(["a.xhtml"]));

    // A page is the module's bytes with its Content-Type, even past the test library's five pages.
    let url = ask("9", "reader.page", json!({"n": 6})).await.unwrap()["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:1/api/reader/9/page/6?ticket="), "{url}");
    let (kind, bytes) = h.reader_page("9", 6, ticket(&url)).await.unwrap();
    assert_eq!((kind.as_str(), bytes), ("image/x-module", b"9:6".to_vec()));
    assert!(h.reader_page("9", 5, ticket(&url)).await.is_err(), "the address is for page 6 only");
    // A page of more than 16 MiB is an error.
    let long = ask("9", "reader.page", json!({"n": 7})).await.unwrap()["url"].as_str().unwrap().to_owned();
    assert_eq!(h.reader_page("9", 7, ticket(&long)).await.unwrap_err().status, 502);

    // A chapter is the module's HTML with its Content-Type, at most 8 MiB.
    let url = ask("11", "reader.chapter", json!({"path": "a.xhtml"})).await.unwrap()["url"].as_str().unwrap().to_owned();
    let (kind, bytes) = h.reader_chapter("11", "a.xhtml", ticket(&url)).await.unwrap();
    assert_eq!((kind.as_str(), bytes), ("text/html; charset=utf-8", b"<p>11 a.xhtml</p>".to_vec()));
    let long = ask("11", "reader.chapter", json!({"path": "big"})).await.unwrap()["url"].as_str().unwrap().to_owned();
    assert_eq!(h.reader_chapter("11", "big", ticket(&long)).await.unwrap_err().status, 502);

    // Search is the module's JSON, cut to 200 hits.
    let hits = ask("11", "reader.search", json!({"q": "lantern"})).await.unwrap()["hits"].as_array().unwrap().clone();
    assert_eq!((hits.len(), hits[0]["quote"].as_str(), hits[0]["snippet"].as_str()), (200, Some("lantern"), Some("11 lantern")));

    // What the host keeps stays the host's, and a format the module doesn't list isn't asked.
    assert_eq!(ask("11", "reader.progress", json!({"position": 1.5, "total": 2})).await.unwrap(), json!({}));
    assert_eq!(h.readers().progress("2", "11"), Some((1.5, 2.0)));
    assert_eq!(ask("10", "reader.info", json!({})).await.unwrap_err().code, "WM4019");
    h.stop().await;
}
