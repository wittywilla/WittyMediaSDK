// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use super::*;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:1";

/// A module with views (`read` reads books), a setting each person sets and the made-up library,
/// on a running host, and the router an app would embed.
fn live() -> (tempfile::TempDir, WittyHost, Router) {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().canonicalize().unwrap();
    std::fs::create_dir(dir.join("web")).unwrap();
    std::fs::write(dir.join("web/index.html"), "<p>hi").unwrap();
    std::fs::write(dir.join("secret.txt"), "s").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        r#"{"type":"object","properties":{"greeting":{"type":"string","default":"Hello"},"volume":{"type":"integer","minimum":0,"maximum":10,"default":5,"x-witty-scope":"person"}}}"#,
    )
    .unwrap();
    let manifest = json!({"id":"live","name":"Live","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","settings":"settings.json",
        "views":{"home":{"root":"web","fallback":false,"images":["https://tiles.example.org","https://maps.example.net:8443"]},
                 "plain":{"root":"web","fallback":false},"read":{"root":"web","fallback":false}},
        "extends":{"readers":[{"formats":["cbz","pdf","epub"],"view":"read"}]},
        "permissions":[{"capability":"library.read","why":"Shows the pictures of items."}]});
    std::fs::write(dir.join("witty.json"), manifest.to_string()).unwrap();
    let c = witty_manifest::check(&dir, None);
    assert!(c.found.iter().all(|f| f.severity != witty_diag::Severity::Error), "{:?}", c.found);
    let o = witty_host::Options::new(&dir, c.manifest.unwrap(), c.routes, BTreeMap::new());
    let h = WittyHost::start(o).unwrap();
    let r = router(h.clone(), Options { host: HOST.into(), key: "v".into() });
    (d, h, r)
}

async fn ask(r: &Router, method: &str, uri: &str, h: &[(&str, &str)]) -> Response {
    let mut q = axum::http::Request::builder().method(method).uri(uri);
    if !h.iter().any(|(k, _)| *k == "host") {
        q = q.header("host", HOST);
    }
    for (k, v) in h {
        q = q.header(*k, *v);
    }
    r.clone().oneshot(q.body(Body::empty()).unwrap()).await.unwrap()
}

/// A call from the app's own page, with a body.
async fn page_call(r: &Router, method: &str, uri: &str, body: Value) -> (u16, Value) {
    let q = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("host", HOST)
        .header("origin", "http://127.0.0.1:1")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let a = r.clone().oneshot(q).await.unwrap();
    let status = a.status().as_u16();
    let b = to_bytes(a.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn ticket_of(url: &str) -> String {
    url.split("ticket=").nth(1).unwrap().to_owned()
}

fn path_of(url: &str) -> String {
    url.strip_prefix("http://127.0.0.1:1").unwrap().to_owned()
}

fn csp(a: &Response) -> String {
    a.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_view_gets_its_own_files_and_no_others() {
    let (_t, _h, r) = live();
    let a = ask(&r, "GET", "/view/v/home/index.html", &[]).await;
    assert_eq!(a.status(), 200);
    assert!(csp(&a).starts_with("sandbox allow-scripts; default-src 'none'"));
    for uri in [
        "/view/x/home/index.html",
        "/view/v/other/index.html",
        "/view/v/home/..%2Fsecret.txt",
        "/view/v/home/%2Fetc%2Fhosts",
        "/view/v/home/",
    ] {
        assert!(ask(&r, "GET", uri, &[]).await.status().is_client_error(), "{uri}");
    }
    assert_eq!(ask(&r, "GET", "/view/v/home/index.html", &[("host", "evil.example.com")]).await.status(), 421);
}

#[tokio::test]
async fn only_the_apps_own_page_may_use_the_bridge() {
    let (_t, _h, r) = live();
    let body = json!({"person": "1", "op": "keys"}).to_string();
    let post = |origin: Option<&'static str>| {
        let (r, body) = (r.clone(), body.clone());
        async move {
            let mut q = axum::http::Request::builder().method("POST").uri("/api/view/storage").header("host", HOST);
            q = q.header("content-type", "application/json");
            if let Some(o) = origin {
                q = q.header("origin", o);
            }
            r.oneshot(q.body(Body::from(body)).unwrap()).await.unwrap().status().as_u16()
        }
    };
    assert_eq!(post(Some("http://127.0.0.1:1")).await, 200);
    assert_eq!(post(Some("https://evil.example.com")).await, 401);
    assert_eq!(post(Some("null")).await, 401, "a view itself has no origin and isn't the page");
    assert_eq!(post(None).await, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_may_ask_for_the_picture_of_an_item() {
    let (_t, h, r) = live();
    let (status, v) = page_call(&r, "POST", "/api/image", json!({"person": "2", "item": "1", "kind": "backdrop", "width": 640})).await;
    assert_eq!(status, 200, "{v}");
    let url = v["url"].as_str().unwrap().to_owned();
    let path = path_of(&url);
    assert!(path.starts_with("/api/items/1/image?ticket="), "{url}");

    // The view has no cookie and is no page: only the address lets it in.
    let a = ask(&r, "GET", &path, &[]).await;
    assert_eq!(a.status(), 200);
    assert_eq!(a.headers()[header::CONTENT_TYPE], "image/svg+xml");
    let text = String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    assert!(text.contains("for Sam") && text.contains("Sample film one") && text.contains("width=\"640\""), "{text}");

    // Not for another item, a ticket that was changed, none, nor a host with another name.
    let other = format!("/api/items/2/image?ticket={}", ticket_of(&url));
    for uri in [other.as_str(), &format!("{path}x"), "/api/items/1/image", "/api/items/nope/image?ticket=wtk_x.y"] {
        assert_eq!(ask(&r, "GET", uri, &[]).await.status(), 404, "{uri}");
    }
    assert_eq!(ask(&r, "GET", &path, &[("host", "evil.example.com")]).await.status(), 421);

    // After it ran out.
    let sam = witty_host::people()[1].clone();
    let old = h.image_url_lasting("http://127.0.0.1:1", &sam, "1", "poster", None, std::time::Duration::ZERO).unwrap();
    assert_eq!(ask(&r, "GET", &path_of(&old), &[]).await.status(), 404);

    // What can't be asked for.
    for ask_for in [
        json!({"person": "2", "item": "nope"}),
        json!({"person": "9", "item": "1"}),
        json!({"person": "2", "item": "1", "kind": "huge"}),
        json!({"person": "2", "item": "1", "width": 5000}),
    ] {
        assert!(page_call(&r, "POST", "/api/image", ask_for.clone()).await.0 >= 400, "{ask_for}");
    }
    assert_eq!(ask(&r, "POST", "/api/image", &[]).await.status(), 401, "the bridge is for the page");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_may_ask_for_the_motion_clip_of_an_item() {
    let (_t, h, r) = live();
    let (status, v) = page_call(&r, "POST", "/api/image", json!({"person": "2", "item": "5", "kind": "motion", "width": 99})).await;
    assert_eq!(status, 200, "{v}");
    let url = v["url"].as_str().unwrap().to_owned();
    let path = path_of(&url);
    assert!(path.starts_with("/api/items/5/motion?ticket="), "{url}");

    // It serves for the person it was made for, to a view that has no cookie.
    let a = ask(&r, "GET", &path, &[]).await;
    assert_eq!(a.status(), 200);
    assert_eq!(a.headers()[header::CONTENT_TYPE], "video/mp4");
    let bytes = to_bytes(a.into_body(), 1 << 20).await.unwrap();
    assert_eq!(&bytes[4..8], b"ftyp", "an MP4");
    let sam = witty_host::people()[1].clone();
    assert_eq!(h.motion("5", &ticket_of(&url)).unwrap().1, bytes.to_vec(), "the clip made for Sam");

    // Not for another item, a changed ticket, none, a picture's address, nor another host name.
    let picture = page_call(&r, "POST", "/api/image", json!({"person": "2", "item": "5"})).await.1["url"].as_str().unwrap().to_owned();
    let other = format!("/api/items/1/motion?ticket={}", ticket_of(&url));
    let as_picture = format!("/api/items/5/motion?ticket={}", ticket_of(&picture));
    let as_clip = format!("/api/items/5/image?ticket={}", ticket_of(&url));
    for uri in [other.as_str(), &format!("{path}x"), "/api/items/5/motion", as_picture.as_str(), as_clip.as_str()] {
        assert_eq!(ask(&r, "GET", uri, &[]).await.status(), 404, "{uri}");
    }
    assert_eq!(ask(&r, "GET", &path, &[("host", "evil.example.com")]).await.status(), 421);

    // After it ran out.
    let old = h.motion_url_lasting("http://127.0.0.1:1", &sam, "5", std::time::Duration::ZERO).unwrap();
    assert_eq!(ask(&r, "GET", &path_of(&old), &[]).await.status(), 404);

    // An item with no clip gets the error, not an address; an unknown one, or another person, can't ask.
    let (status, v) = page_call(&r, "POST", "/api/image", json!({"person": "2", "item": "1", "kind": "motion"})).await;
    assert_eq!((status, v["code"].as_str()), (404, Some("WM4008")), "{v}");
    assert!(v.get("url").is_none(), "{v}");
    for ask_for in [json!({"person": "2", "item": "nope", "kind": "motion"}), json!({"person": "9", "item": "5", "kind": "motion"})] {
        assert!(page_call(&r, "POST", "/api/image", ask_for.clone()).await.0 >= 400, "{ask_for}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_view_is_given_its_book_and_asks_only_about_it() {
    let (_t, _h, r) = live();
    let read = |item: Option<&str>, method: &str, params: Value| json!({"person": "2", "view": "read", "item": item, "method": method, "params": params});
    let (status, p) = page_call(&r, "POST", "/api/reader/open", json!({"person": "2", "view": "read", "item": "11"})).await;
    assert_eq!((status, &p["format"], &p["book"]["title"]), (200, &json!("epub"), &json!("Sample novel")), "{p}");
    assert_eq!(witty_schemas::check_reader_params(&p), []);

    let (status, v) = page_call(&r, "POST", "/api/reader", read(Some("11"), "reader.info", json!({}))).await;
    assert_eq!((status, v["spine"].as_array().map(Vec::len)), (200, Some(2)), "{v}");
    let (status, v) = page_call(&r, "POST", "/api/reader", read(Some("11"), "reader.search", json!({"q": "fog"}))).await;
    assert_eq!((status, v["hits"].as_array().map(Vec::len)), (200, Some(2)), "{v}");

    // Not in a view that is no reader, not without an item, not for what isn't a book, and no other call.
    for (view, item, want) in
        [("plain", Some("11"), "WM4015"), ("home", Some("11"), "WM4015"), ("read", None, "WM4015"), ("read", Some("6"), "WM4019")]
    {
        let ask_for = json!({"person": "2", "view": view, "item": item, "method": "reader.info", "params": {}});
        let (status, v) = page_call(&r, "POST", "/api/reader", ask_for).await;
        assert_eq!((v["code"].as_str(), status >= 400), (Some(want), true), "{view} {item:?}: {v}");
    }
    for (ask_for, why) in [
        (json!({"person": "9", "view": "read", "item": "11", "method": "reader.info"}), "nobody"),
        (json!({"person": "2", "view": "read", "item": "11", "method": "image", "params": {"item": "11"}}), "not a reader call"),
        (json!({"person": "2", "view": "read", "item": "11", "method": "reader.page", "params": {"n": "1"}}), "bad parameters"),
    ] {
        assert_eq!(page_call(&r, "POST", "/api/reader", ask_for).await.0, 400, "{why}");
    }
    assert_eq!(ask(&r, "POST", "/api/reader", &[]).await.status(), 401, "the bridge is for the page");
    assert_eq!(ask(&r, "POST", "/api/reader/open", &[]).await.status(), 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_file_of_a_book_is_served_in_parts_for_one_ticket() {
    let (_t, _h, r) = live();
    let read = |item: &str, method: &str| json!({"person": "2", "view": "read", "item": item, "method": method, "params": {}});
    let (status, v) = page_call(&r, "POST", "/api/reader", read("10", "reader.file")).await;
    assert_eq!((status, &v["size"]), (200, &json!(605)), "{v}");
    let url = v["url"].as_str().unwrap().to_owned();
    let path = path_of(&url);
    assert!(path.starts_with("/api/reader/10/file?ticket="), "{url}");

    // All of it, with what a viewer needs to ask for parts, and nothing that needs a cookie.
    let a = ask(&r, "GET", &path, &[]).await;
    assert_eq!(a.status(), 200);
    let h = a.headers().clone();
    assert_eq!((h[header::CONTENT_TYPE].to_str().unwrap(), h[header::ACCEPT_RANGES].to_str().unwrap()), ("application/pdf", "bytes"));
    assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*", "a view has no origin to name");
    assert!(h[header::ACCESS_CONTROL_EXPOSE_HEADERS].to_str().unwrap().contains("Content-Range"));
    let whole = to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec();
    assert!(whole.len() == 605 && whole.starts_with(b"%PDF-"));

    // Parts of it.
    for (range, status, content, want) in [
        ("bytes=0-4", 206, "bytes 0-4/605", &whole[0..5]),
        ("bytes=600-", 206, "bytes 600-604/605", &whole[600..]),
        ("bytes=-5", 206, "bytes 600-604/605", &whole[600..]),
        ("bytes=10-9999", 206, "bytes 10-604/605", &whole[10..]),
        ("bytes=604-604", 206, "bytes 604-604/605", &whole[604..]),
    ] {
        let a = ask(&r, "GET", &path, &[("range", range)]).await;
        assert_eq!(a.status().as_u16(), status, "{range}");
        assert_eq!(a.headers()[header::CONTENT_RANGE], content, "{range}");
        assert_eq!(a.headers()[header::CONTENT_TYPE], "application/pdf");
        assert_eq!(to_bytes(a.into_body(), 1 << 20).await.unwrap().as_ref(), want, "{range}");
    }
    for range in ["bytes=605-", "bytes=700-800", "bytes=5-2"] {
        let a = ask(&r, "GET", &path, &[("range", range)]).await;
        assert_eq!(a.status().as_u16(), 416, "{range}");
        assert_eq!(a.headers()[header::CONTENT_RANGE], "bytes */605", "{range}");
    }
    // What isn't one range of bytes is the whole.
    for range in ["items=0-4", "bytes=0-1,3-4", "bytes=a-b", "bytes=", "bytes=-0"] {
        let a = ask(&r, "GET", &path, &[("range", range)]).await;
        assert_eq!(a.status().as_u16(), 200, "{range}");
        assert_eq!(to_bytes(a.into_body(), 1 << 20).await.unwrap().len(), 605, "{range}");
    }
    // Parts need the ticket just the same.
    let range = [("range", "bytes=0-4")];
    assert_eq!(ask(&r, "GET", "/api/reader/10/file", &range).await.status(), 404);
    assert_eq!(ask(&r, "GET", &format!("{path}x"), &range).await.status(), 404, "a ticket that was changed");
    assert_eq!(ask(&r, "GET", &path, &[("host", "evil.example.com")]).await.status(), 421);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_address_is_for_one_book_one_page_or_chapter_and_a_while() {
    let (_t, host, r) = live();
    let sam = witty_host::people()[1].clone();
    let ask_for = |item: &str, method: &str, params: Value| {
        let item = item.to_owned();
        let (r, method) = (r.clone(), method.to_owned());
        async move {
            let v = page_call(
                &r,
                "POST",
                "/api/reader",
                json!({"person": "2", "view": "read", "item": item, "method": method, "params": params}),
            )
            .await
            .1;
            path_of(v["url"].as_str().unwrap_or_else(|| panic!("{v}")))
        }
    };
    let page = ask_for("9", "reader.page", json!({"n": 1})).await;
    let chapter = ask_for("11", "reader.chapter", json!({"path": "text/two.xhtml"})).await;
    let file = ask_for("10", "reader.file", json!({})).await;
    assert!(page.starts_with("/api/reader/9/page/1?ticket="), "{page}");
    assert!(chapter.starts_with("/api/reader/11/chapter?path=text%2Ftwo.xhtml&ticket="), "{chapter}");

    let a = ask(&r, "GET", &page, &[]).await;
    assert_eq!((a.status().as_u16(), a.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/svg+xml"));
    let svg = String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap();
    assert!(svg.contains("<title>Page 2</title>"), "{svg}");
    let a = ask(&r, "GET", &chapter, &[]).await;
    assert_eq!(a.status(), 200);
    assert_eq!(a.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(a.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*", "a view reads a chapter with fetch");
    assert!(String::from_utf8(to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap().contains("long way home"));

    // Another item, page or chapter, another kind of address, none, or one that ran out: nothing.
    let (t_page, t_chapter, t_file) = (ticket_of(&page), ticket_of(&chapter), ticket_of(&file));
    let ran_out = host.reader_url_lasting("http://127.0.0.1:1", &sam, "9", &witty_host::Asset::Page(1), std::time::Duration::ZERO);
    for uri in [
        format!("/api/reader/10/page/1?ticket={t_page}"),
        format!("/api/reader/9/page/2?ticket={t_page}"),
        format!("/api/reader/9/page/1?ticket={t_chapter}"),
        format!("/api/reader/9/file?ticket={t_page}"),
        format!("/api/reader/10/file?ticket={t_chapter}"),
        format!("/api/reader/11/chapter?path=text%2Fone.xhtml&ticket={t_chapter}"),
        format!("/api/reader/11/chapter?ticket={t_chapter}"),
        format!("/api/reader/9/file?ticket={t_file}"),
        "/api/reader/9/page/1".to_owned(),
        path_of(&ran_out),
    ] {
        assert_eq!(ask(&r, "GET", &uri, &[]).await.status(), 404, "{uri}");
    }
    assert_eq!(ask(&r, "GET", &format!("/api/items/9/image?ticket={t_page}"), &[]).await.status(), 404, "not a picture's either");
    assert!(ask(&r, "GET", "/api/reader/9/page/x?ticket=a", &[]).await.status().is_client_error());
    assert_eq!(ask(&r, "GET", &format!("/api/reader/9/page/1?ticket={t_page}"), &[("host", "evil.example.com")]).await.status(), 421);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_reader_view_may_reach_the_readers_addresses() {
    let (_t, _h, r) = live();
    let part = |c: &str, name: &str| c.split("; ").find(|p| p.starts_with(name)).map(str::to_owned);
    let book = "http://127.0.0.1:1/api/reader/";
    let reader = csp(&ask(&r, "GET", "/view/v/read/index.html", &[]).await);
    // Exactly: the folder of readers' addresses, for fetch and for pictures, and nothing more.
    let sockets = "ws://127.0.0.1:1/api/socket/";
    assert_eq!(
        part(&reader, "connect-src").as_deref(),
        Some(&format!("connect-src http://127.0.0.1:1/view/v/read/ {sockets} {book}")[..]),
        "{reader}"
    );
    let img = part(&reader, "img-src").unwrap();
    assert_eq!(
        img.split(' ').filter(|s| s.starts_with("http")).collect::<Vec<_>>(),
        ["http://127.0.0.1:1/view/v/read/", "http://127.0.0.1:1/api/items/", "http://127.0.0.1:1/api/media/", book],
        "{img}"
    );
    assert_eq!(part(&reader, "default-src").as_deref(), Some("default-src 'none'"));
    assert!(reader.starts_with("sandbox allow-scripts; "), "still a sandbox: {reader}");
    assert!(
        !reader.contains('*') && !reader.contains("https:") && !reader.contains("http: ") && !reader.contains("'unsafe-eval'"),
        "{reader}"
    );
    assert!(
        part(&reader, "frame-src").is_none() && part(&reader, "child-src").is_none(),
        "a chapter is a frame of the view's own, not another address: {reader}"
    );
    // A view that isn't a reader gets none of it: it reaches only its own files and its module's sockets.
    for view in ["home", "plain"] {
        let c = csp(&ask(&r, "GET", &format!("/view/v/{view}/index.html"), &[]).await);
        assert!(!c.contains("/api/reader/"), "{view}: {c}");
        assert_eq!(
            part(&c, "connect-src").as_deref(),
            Some(&format!("connect-src http://127.0.0.1:1/view/v/{view}/ {sockets}")[..]),
            "{view}: {c}"
        );
    }
    // The rest of a reader's rules are a plain view's.
    let plain = csp(&ask(&r, "GET", "/view/v/plain/index.html", &[]).await);
    let strip = |c: &str| {
        c.split("; ")
            .filter(|p| !p.starts_with("connect-src"))
            .map(|p| p.replace(&format!(" {book}"), "").replace("/view/v/read/", "/view/v/plain/"))
            .collect::<Vec<_>>()
    };
    assert_eq!(strip(&reader), strip(&plain));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_may_play_the_server_clips_and_no_other_media() {
    let (_t, _h, r) = live();
    let media = |c: &str| c.split("; ").find(|p| p.starts_with("media-src")).unwrap().to_owned();
    for view in ["home", "plain"] {
        let m = media(&csp(&ask(&r, "GET", &format!("/view/v/{view}/index.html"), &[]).await));
        assert!(m.contains("http://127.0.0.1:1/api/items/"), "{m}");
        assert!(
            !m.contains("example") && !m.contains('*') && !m.contains("https:") && !m.contains("http: "),
            "only the view and the server: {m}"
        );
        assert!(m.contains("http://127.0.0.1:1/api/media/"), "a view plays what the module streams: {m}");
        assert_eq!(m.split(' ').filter(|p| p.starts_with("http")).count(), 3, "{m}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_may_open_sockets_to_the_server_and_nothing_else_may_connect() {
    let (_t, _h, r) = live();
    let c = csp(&ask(&r, "GET", "/view/v/home/index.html", &[]).await);
    let connect: Vec<&str> = c.split("; ").filter(|p| p.starts_with("connect-src")).collect();
    assert_eq!(connect, ["connect-src http://127.0.0.1:1/view/v/home/ ws://127.0.0.1:1/api/socket/"], "exactly those prefixes: {c}");

    // The module has no socket route, so it can't be asked for one; nor can a person who isn't there.
    for body in [
        json!({"person": "1", "view": "home", "operationId": "live", "path": {}, "query": {}}),
        json!({"person": "9", "view": "home", "operationId": "live", "path": {}, "query": {}}),
    ] {
        assert!(page_call(&r, "POST", "/api/socket", body.clone()).await.0 >= 400, "{body}");
    }
    // Media is asked for the same way: a route the module doesn't have, or a person who isn't there, gets nothing.
    for body in [
        json!({"person": "1", "view": "home", "operationId": "clip", "path": {}, "query": {}}),
        json!({"person": "9", "view": "home", "operationId": "clip"}),
    ] {
        assert!(page_call(&r, "POST", "/api/media", body.clone()).await.0 >= 400, "{body}");
    }
    assert_eq!(ask(&r, "GET", "/api/media/clip?ticket=x", &[]).await.status(), 403, "an address that wasn't made is no address");
    // A page of another site is turned away before anything else, and a request that isn't an upgrade is too.
    let ws = [("origin", "http://evil.example.com")];
    assert_eq!(ask(&r, "GET", "/api/socket/live?ticket=x", &ws).await.status(), 403);
    assert_eq!(ask(&r, "GET", "/api/socket/live?ticket=x", &[("origin", "null")]).await.status(), 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_loads_pictures_from_the_server_and_the_hosts_it_lists() {
    let (_t, _h, r) = live();
    let img = |c: &str| c.split("; ").find(|p| p.starts_with("img-src")).unwrap().to_owned();
    let listed = img(&csp(&ask(&r, "GET", "/view/v/home/index.html", &[]).await));
    assert!(listed.contains("http://127.0.0.1:1/api/items/"), "{listed}");
    assert!(listed.contains(" https://tiles.example.org https://maps.example.net:8443 "), "{listed}");
    let plain = img(&csp(&ask(&r, "GET", "/view/v/plain/index.html", &[]).await));
    assert!(plain.contains("/api/items/") && !plain.contains("example"), "{plain}");
    for other in ["default-src 'none'", "script-src", "style-src", "font-src", "media-src"] {
        let c = csp(&ask(&r, "GET", "/view/v/home/index.html", &[]).await);
        assert!(!c.split("; ").filter(|p| p.starts_with(other)).any(|p| p.contains("example.org")), "{other}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_shares_and_plays_only_what_the_host_lets_the_person() {
    let (_t, _h, r) = live();
    for (uri, body) in [
        ("/api/view/share", json!({"person": "1", "items": []})),
        ("/api/view/share", json!({"person": "1", "items": ["no-such-item"]})),
        ("/api/view/share", json!({"person": "nobody", "items": ["1"]})),
        ("/api/view/play", json!({"person": "1", "key": "nothing-plays-it"})),
        ("/api/view/play", json!({"person": "nobody", "key": "k"})),
    ] {
        let (status, said) = page_call(&r, "POST", uri, body.clone()).await;
        // 501: the module says nowhere that it plays keys.
        assert!((400..500).contains(&status) || (status, &said["code"]) == (501, &"WM3001".into()), "{uri} {body}: {status} {said}");
    }
}

#[tokio::test]
async fn a_view_has_the_settings_of_the_person_and_keeps_only_its_own_storage() {
    let (_t, _h, r) = live();
    let settings = |who: i64, values: Value| {
        let r = r.clone();
        async move {
            let body =
                if values.is_null() { json!({"person": who.to_string()}) } else { json!({"person": who.to_string(), "values": values}) };
            page_call(&r, "POST", "/api/view/settings", body).await
        }
    };
    assert_eq!(settings(2, Value::Null).await, (200, json!({"values": {"volume": 5}})));
    assert_eq!(settings(2, json!({"volume": 8})).await, (200, json!({"values": {"volume": 8}})));
    assert_eq!(settings(3, Value::Null).await.1, json!({"values": {"volume": 5}}), "another person's");
    assert_eq!(settings(2, json!({"greeting": "Hi"})).await.0, 400, "the server's setting isn't the person's");
    assert_eq!(settings(2, json!({"volume": 11})).await.0, 400);
    assert_eq!(settings(2, Value::Null).await.1, json!({"values": {"volume": 8}}), "a refusal keeps nothing");
    assert_eq!(settings(9, Value::Null).await.0, 400);

    let store = |who: i64, view: &str, op: &str, key: Value, value: Value| {
        let r = r.clone();
        let body = json!({"person": who.to_string(), "view": view, "op": op, "key": key, "value": value});
        async move { page_call(&r, "POST", "/api/view/storage", body).await }
    };
    assert_eq!(store(2, "home", "get", json!("a"), Value::Null).await, (200, json!({})));
    assert_eq!(store(2, "home", "set", json!("a"), json!({"n": [1]})).await.0, 200);
    assert_eq!(store(2, "home", "set", json!("b"), Value::Null).await.0, 200);
    assert_eq!(store(2, "home", "get", json!("a"), Value::Null).await.1, json!({"value": {"n": [1]}}));
    assert_eq!(store(2, "home", "get", json!("b"), Value::Null).await.1, json!({"value": null}));
    assert_eq!(store(2, "home", "keys", Value::Null, Value::Null).await.1, json!({"keys": ["a", "b"]}));
    // Scoped to the person, and shared by the module's views.
    assert_eq!(store(3, "home", "get", json!("a"), Value::Null).await.1, json!({}));
    assert_eq!(store(2, "plain", "get", json!("a"), Value::Null).await.1, json!({"value": {"n": [1]}}));
    // Limits: the key, and 64 KB a value, which changes nothing when it is gone over.
    assert_eq!(store(2, "home", "set", json!(""), json!(1)).await.0, 400);
    assert_eq!(store(2, "home", "set", json!("k".repeat(129)), json!(1)).await.0, 400);
    assert_eq!(store(2, "home", "set", json!("k".repeat(128)), json!(1)).await.0, 200);
    let (status, v) = store(2, "home", "set", json!("big"), json!("x".repeat(64 * 1024))).await;
    assert_eq!((status, v["code"].as_str()), (413, Some("WM4021")), "{v}");
    assert_eq!(store(2, "home", "get", json!("big"), Value::Null).await.1, json!({}));
    // 17 values of 60 KiB come to 1,044,480 bytes: with the small ones, just under 1 MiB.
    for i in 0..17 {
        assert_eq!(store(2, "home", "set", json!(format!("big{i}")), json!("x".repeat(60 * 1024))).await.0, 200);
    }
    assert_eq!(store(2, "home", "set", json!("more"), json!("x".repeat(60 * 1024))).await.0, 413, "1 MiB in all");
    assert_eq!(store(2, "home", "remove", json!("big0"), Value::Null).await.0, 200);
    assert_eq!(store(2, "home", "set", json!("more"), json!("x".repeat(60 * 1024))).await.0, 200);
    assert_eq!(store(9, "home", "keys", Value::Null, Value::Null).await.0, 400);
    assert_eq!(store(2, "home", "wipe", Value::Null, Value::Null).await.0, 400);
}

#[tokio::test]
async fn the_bridge_acts_only_for_the_people_the_host_has() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().canonicalize().unwrap();
    let manifest = json!({"id":"own","name":"Own","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","permissions":[{"capability":"library.read","why":"Shows the pictures of items."}]});
    std::fs::write(dir.join("witty.json"), manifest.to_string()).unwrap();
    let c = witty_manifest::check(&dir, None);
    let o = witty_host::Options::new(&dir, c.manifest.unwrap(), c.routes, BTreeMap::new()).owner_only("Pat");
    let h = WittyHost::start(o).unwrap();
    let r = router(h.clone(), Options { host: HOST.into(), key: "v".into() });
    let owner = h.people()[0].id.clone();
    let keys = |who: String| json!({"person": who, "op": "keys"});
    assert_eq!(page_call(&r, "POST", "/api/view/storage", keys(owner)).await, (200, json!({"keys": []})));
    let sam = witty_host::people()[1].id.clone();
    assert_eq!(page_call(&r, "POST", "/api/view/storage", keys(sam)).await.0, 400, "a made-up person isn't one of this host's");
    h.stop().await;
}

#[test]
fn the_kit_is_served_by_name_and_for_ever() {
    let files: &[(&str, &[u8])] = &[("hls.js", b"var a"), ("x.wasm", b"\0asm")];
    let r = kit_file(files, "hls.js");
    let h = r.headers();
    assert_eq!(r.status(), 200);
    assert_eq!(h[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
    assert_eq!(h[header::CACHE_CONTROL], "public, max-age=31536000, immutable");
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(kit_file(files, "x.wasm").headers()[header::CONTENT_TYPE], "application/wasm");
    for no in ["nope.js", "../hls.js", "", "README.md", "hls.js/"] {
        assert_eq!(kit_file(files, no).status(), 404, "{no}");
    }
    assert!(kit::KIT.iter().all(|(n, _)| !n.contains('/') && !n.starts_with("README")), "only scripts are embedded");
}

#[tokio::test]
async fn a_view_may_load_the_scripts_of_the_host_kit_and_no_others() {
    let (_t, _h, r) = live();
    let c = csp(&ask(&r, "GET", "/view/v/home/index.html", &[]).await);
    let script = c.split("; ").find(|p| p.starts_with("script-src")).unwrap();
    assert_eq!(script, "script-src http://127.0.0.1:1/view/v/home/ http://127.0.0.1:1/api/kit/ 'wasm-unsafe-eval'");
    // The kit is for a view, which has no cookie, and nothing in it is a secret.
    assert_eq!(ask(&r, "GET", "/api/kit/none.js", &[]).await.status(), 404);
    // Binary answers are shown from blob: addresses.
    for part in ["img-src", "media-src"] {
        let p = c.split("; ").find(|p| p.starts_with(part)).unwrap();
        assert!(p.split(' ').any(|x| x == "blob:"), "{part}: {p}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_views_keep_in_a_file_is_there_the_next_time_and_is_each_persons_own() {
    let (d, h, _) = live();
    let file = d.path().join("views.json");
    let at = || {
        let v = ViewHost::kept(Arc::new(h.clone()), Options { host: HOST.into(), key: "v".into() }, &file);
        v.here(v.bridge())
    };
    let keep = |person: &str, op: &str| json!({"person": person, "op": op, "key": "place", "value": 7});
    assert_eq!(page_call(&at(), "POST", "/api/view/storage", keep("1", "set")).await.0, 200);
    let next = at();
    assert_eq!(page_call(&next, "POST", "/api/view/storage", keep("1", "get")).await.1, json!({"value": 7}));
    assert_eq!(page_call(&next, "POST", "/api/view/storage", keep("2", "get")).await.1, json!({}), "another person's is theirs");
    h.stop().await;
}
