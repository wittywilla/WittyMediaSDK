// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module on WittyHost: this test program, started again as the module.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, time::Duration};
use witty::{
    Cx, Message, Module, Problem,
    host::{
        EmitEvent, GetStatsHistoryParams, GetStatsNowParams, ItemPatch, ListFolderParams, ListItemsParams, NativeFile, Notification,
        PersonSettings, PutStoreParams, StorePut,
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
            "grants" => json!(h.grants().await?),
            "device" => json!(cx.device()),
            "who" => json!([cx.kind(), cx.away(), cx.sign_in(), cx.confirmed()]),
            "native-dir" => json!(std::env::var(witty::env::NATIVE).ok()),
            "bundled-env" => json!([std::env::var(witty::env::BUNDLED).ok(), std::env::var(witty::env::USER_LIBRARY).ok()]),
            // upload-<id>, or upload-<id>-<from>-<to>: what the module reads of an upload.
            w if w.starts_with("upload-") => {
                let p: Vec<&str> = w[7..].split('~').collect();
                let mut u = match p.as_slice() {
                    [id, from, to] => h.upload_part(id, from.parse().unwrap(), to.parse().ok()).await?,
                    _ => h.upload(p[0]).await?,
                };
                let mut bytes = vec![];
                while let Some(piece) = u.next().await {
                    bytes.extend_from_slice(&piece?);
                }
                json!({"name": u.name, "type": u.content_type, "length": u.length, "bytes": bytes})
            }
            "tools" => json!(h.list_tools().await?),
            "folders" => json!([witty::data(), witty::cache()]),
            "module-id" => json!([cx.module_id(), witty::module_id(), witty::routes_base(), std::env::var(witty::env::MODULE).ok()]),
            w if w.starts_with("native-verify-") => json!(h.verify_native(&NativeFile { file: hex(&w[14..]) }).await?),
            w if w.starts_with("native-remove-") => json!(h.remove_native(&hex(&w[14..])).await?),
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
            "change" => json!(h.update_item("1", &patch).await?),
            "change-as-module" => json!(cx.host_as_module().update_item("1", &patch).await?),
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
    /// A clip of 1000 bytes that answers a Range as a file does.
    async fn clip(h: axum::http::HeaderMap) -> axum::response::Response {
        use axum::http::{StatusCode, header};
        let all: Vec<u8> = (0..1000_u32).map(|i| (i % 251) as u8).collect();
        let base = |s: StatusCode| {
            axum::response::Response::builder().status(s).header(header::ACCEPT_RANGES, "bytes").header(header::CONTENT_TYPE, "video/mp4")
        };
        let Some(r) = h.get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")) else {
            return base(StatusCode::OK).body(Body::from(all)).unwrap();
        };
        let (a, b) = r.split_once('-').unwrap_or_default();
        let (from, to) = match (a.parse::<usize>(), b.parse::<usize>()) {
            (Ok(a), Ok(b)) => (a, b.min(999)),
            (Ok(a), Err(_)) => (a, 999),
            (Err(_), Ok(n)) => (1000usize.saturating_sub(n), 999),
            _ => (1, 0),
        };
        if from > to || from >= 1000 {
            return base(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, "bytes */1000").body(Body::empty()).unwrap();
        }
        base(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {from}-{to}/1000"))
            .body(Body::from(all[from..=to].to_vec()))
            .unwrap()
    }
    /// Says whether the password came with the request, whether a header of it did, and how often it ran.
    async fn sure(cx: Cx, h: axum::http::HeaderMap) -> Json<Value> {
        static RAN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let ran = RAN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        Json(json!([cx.confirmed(), h.contains_key("x-wms-confirm-password"), ran]))
    }
    /// Takes `?ms=` to answer, and answers `?bytes=` of them.
    async fn slow(witty::web::Query(q): witty::web::Query<BTreeMap<String, u64>>) -> Vec<u8> {
        tokio::time::sleep(Duration::from_millis(q.get("ms").copied().unwrap_or(0))).await;
        vec![b'x'; usize::try_from(q.get("bytes").copied().unwrap_or(0)).unwrap()]
    }
    /// Counts the bytes of a request body and the pieces they came in, as they arrive.
    async fn upload(body: Body) -> Result<Json<Value>, Problem> {
        use futures_util::StreamExt;
        let (mut bytes, mut pieces, mut stream) = (0, 0, body.into_data_stream());
        while let Some(piece) = stream.next().await {
            bytes += piece.map_err(|e| Problem::mismatch(e.to_string()))?.len();
            pieces += 1;
        }
        Ok(Json(json!({"bytes": bytes, "pieces": pieces})))
    }
    /// Counts a body of any length, read piece by piece.
    async fn big(mut body: witty::web::BodyStream) -> Result<Json<Value>, Problem> {
        let (mut bytes, mut pieces) = (0_u64, 0_u64);
        while let Some(piece) = body.next().await {
            bytes += piece?.len() as u64;
            pieces += 1;
        }
        Ok(Json(json!({"bytes": bytes, "pieces": pieces})))
    }
    let m = Module::new()
        .routes(
            Router::new()
                .route("/upload", post(upload))
                .route("/big", post(big))
                .route("/export", get(export))
                .route("/clip", get(clip))
                .route("/sure", post(sure))
                .route("/slow", get(slow))
                .route("/ask/{what}", get(ask))
                .route("/admin", post(|| async {}))
                .route("/file", get(|| async { "bytes" })),
        )
        .socket("echo", |_, mut s| async move {
            while let Some(m) = s.recv().await {
                match m {
                    Message::Text(t) => s.send(format!("echo {t}")).await?,
                    Message::Binary(mut b) => {
                        b.reverse();
                        s.send(b).await?
                    }
                }
            }
            Ok(())
        })
        .socket("room", |cx, s| async move {
            if s.query("x") == Some("where") {
                return s.send(json!([cx.away(), cx.reached()]).to_string()).await;
            }
            let who = cx.person().map_or("nobody".to_owned(), |p| p.name.clone());
            s.send(format!("{who} id={:?} x={:?}", s.path("id"), s.query("x"))).await?;
            Ok(())
        })
        .socket("peer", |cx, mut s| async move {
            let me = std::env::var(witty::env::PROCESS).unwrap_or_default();
            while let Some(Message::Text(t)) = s.recv().await {
                if t == "settings" {
                    let got = cx.host_as_module().get_settings().await;
                    s.send(got.map_or_else(|p| p.to_string(), |v| v.values["colour"].to_string())).await?;
                    continue;
                }
                s.send(format!("{me} heard {t} id={:?} x={:?}", s.path("id"), s.query("x"))).await?;
            }
            Ok(())
        })
        .socket("flood", |_, s| async move { s.send(vec![7_u8; 5000]).await })
        .job("tidy", |cx, run| async move { cx.progress(&run, 0.5, "half").await })
        .diagnose(|cx, r| async move {
            use witty::host::{DiagnoseCheck, DiagnoseCheckStatus as S, DiagnoseReport};
            let check = |id: &str, status| DiagnoseCheck { id: id.into(), title: id.to_uppercase(), status, detail: None };
            match r.kind.as_str() {
                "dvd" => {
                    cx.task_progress(&r.task, 0.5, "Looking for VIDEO_TS").await?;
                    let has = std::path::Path::new(&r.path).join("VIDEO_TS").is_dir();
                    let summary = format!("{} {}", if has { "fine" } else { "no VIDEO_TS" }, serde_json::to_string(&r.options).unwrap());
                    Ok(DiagnoseReport { summary, checks: vec![check("video-ts", if has { S::Ok } else { S::Fail })] })
                }
                // Says how it goes until it is stopped.
                "slow" => loop {
                    cx.task_progress(&r.task, 0.1, "Slow").await?;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                },
                // Says nothing, ever.
                "quiet" => std::future::pending::<Result<DiagnoseReport, Problem>>().await,
                "big" => {
                    Ok(DiagnoseReport { summary: "Many".into(), checks: (0..501).map(|i| check(&format!("c{i}"), S::Warn)).collect() })
                }
                _ => Err(Problem::new(500, "WM3004", "It broke", "on purpose")),
            }
        })
        .command("take", |cx, r| async move {
            // A file a person uploaded for the page's action, read as it comes.
            let mut u = cx.upload(&r).await?;
            let mut n = 0;
            while let Some(piece) = u.next().await {
                n += piece?.len();
            }
            Ok(witty::Answer::message(format!("{} {} {n}", u.name, u.content_type), "success"))
        })
        .check("up", |_| async {
            Ok(witty::module::CheckResult { ok: false, detail: Some("nothing answered".into()), fix: Some("Start it.".into()) })
        })
        .event("user.deleted", |cx: Cx, e| async move {
            cx.host().put_store("deleted", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("library.removed", |cx: Cx, e| async move {
            cx.host().put_store("removed", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("library.item.added", |_, _| async { Ok(()) })
        .event("library.items.changed", |_, _| async { Ok(()) });
    let _ = m.run().await;
}

/// What byte `i` of an export is: a pattern a test can check anywhere without keeping it.
fn byte_at(i: u64) -> u8 {
    (i % 251) as u8
}

/// The pattern from byte 0, a little over 1 MiB, so any piece of up to 1 MiB is a slice of it.
fn pattern() -> &'static [u8] {
    static P: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    P.get_or_init(|| (0..(1 << 20) + 251).map(byte_at).collect())
}

/// An export of `size` bytes, made a piece at a time as it is sent and never held whole, that
/// answers a Range as a file does.
async fn export(witty::web::Query(q): witty::web::Query<BTreeMap<String, u64>>, h: axum::http::HeaderMap) -> axum::response::Response {
    use axum::http::{StatusCode, header};
    let size = q.get("size").copied().unwrap_or(0);
    let asked = h.get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")).and_then(|r| {
        let (a, b) = r.split_once('-')?;
        Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok().unwrap_or(u64::MAX)))
    });
    let mut r =
        axum::response::Response::builder().header(header::ACCEPT_RANGES, "bytes").header(header::CONTENT_TYPE, "application/octet-stream");
    let (from, to) = match asked {
        Some((a, _)) if a >= size => {
            return r.status(416).header(header::CONTENT_RANGE, format!("bytes */{size}")).body(Body::empty()).unwrap();
        }
        Some((a, b)) => {
            let b = b.min(size - 1);
            r = r.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {a}-{b}/{size}"));
            (a, b + 1)
        }
        None => (0, size),
    };
    let pieces = futures_util::stream::unfold(from, move |at| async move {
        (at < to).then(|| {
            let n = (to - at).min(1 << 20);
            let start = (at % 251) as usize;
            (Ok::<_, std::io::Error>(axum::body::Bytes::copy_from_slice(&pattern()[start..start + n as usize])), at + n)
        })
    });
    r.header(header::CONTENT_LENGTH, to - from).body(Body::from_stream(pieces)).unwrap()
}

fn mine(values: Value) -> PersonSettings {
    PersonSettings { values: serde_json::from_value(values).unwrap() }
}

fn start(more: Value, change: impl FnOnce(&mut Options)) -> (tempfile::TempDir, WittyHost) {
    start_with(more, &[], change)
}

/// A module whose screens file a server would refuse for its size isn't started, and is told which it is.
#[tokio::test]
async fn a_module_with_too_large_a_screens_file_is_not_started() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("screens.json"), " ".repeat(witty_screens::limits::MODULE_BYTES + 1)).unwrap();
    let manifest = serde_json::from_value(json!({"id": "test", "name": "Test", "version": "1.0.0-alpha", "publisher": "someone",
        "license": "MIT", "status": "stable", "api": "7", "server": ">=0.10.0-alpha", "ui": {"documents": ["screens.json"]}}));
    let started = WittyHost::start(Options::new(dir.path(), manifest.unwrap(), None, BTreeMap::new()));
    let refused = started.err().expect("it is refused");
    assert_eq!(refused.code, "WM5015");
    assert!(refused.detail.contains("screens.json"));
}

/// Starts it with more files in its folder. A `native.json` makes the module ask for native.run.
fn start_with(more: Value, files: &[(&str, String)], change: impl FnOnce(&mut Options)) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let op =
        |id: &str, auth: &str, more: &str| format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}",{more}"responses":{{"204":{{}}}}}}"#);
    let param = r#""parameters":[{"name":"what","in":"path","required":true,"schema":{"type":"string"}}],"#;
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/ask/{{what}}":{{"get":{}}},"/admin":{{"post":{}}},"/file":{{"get":{}}},"/echo":{{"get":{}}},"/room/{{id}}":{{"get":{}}},"/flood":{{"get":{}}},"/peer/{{id}}":{{"get":{}}},"/clip":{{"get":{}}},"/sure":{{"post":{}}},"/slow":{{"get":{}}},"/upload":{{"post":{}}},"/big":{{"post":{}}},"/export":{{"get":{}}}}}}}"#,
        op("ask", "user", param),
        op("admin", "admin", ""),
        op("file", "ticket", ""),
        op("echo", "user", r#""x-witty-socket":true,"#),
        op("room", "user", r#""x-witty-socket":true,"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"#),
        op("flood", "ticket", r#""x-witty-socket":true,"#),
        op(
            "peer",
            "user",
            r#""x-witty-socket":true,"x-witty-process":"bdj","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}],"#
        ),
        op("clip", "user", ""),
        op("sure", "user", r#""x-witty-confirm":true,"#),
        op("slow", "user", r#""x-witty-timeout":"1s","x-witty-max-answer":"1KB","#),
        op(
            "upload",
            "user",
            r#""requestBody":{"content":{"application/octet-stream":{"schema":{"type":"string","format":"binary"}}}},"x-witty-max-body":1000,"#
        ),
        op(
            "big",
            "user",
            r#""requestBody":{"content":{"application/octet-stream":{"schema":{"type":"string","format":"binary"}}}},"x-witty-body":"stream","#
        ),
        op("export", "user", r#""parameters":[{"name":"size","in":"query","required":true,"schema":{"type":"integer"}}],"#)
    );
    let ask = |c: &str| json!({"capability": c, "why": "The test needs it.", "optional": c == "secrets"});
    let all =
        ["library.read", "library.write", "users.read", "store", "notify", "jobs", "events.emit", "secrets", "files.browse", "stats.read"];
    let native = files.iter().any(|(n, _)| *n == "native.json");
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","routes":"api.json","settings":"settings.json","views":{"home":{"root":"web","fallback":false}},
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}},
            "bdj":{"run":"on-demand","limits":{"memory":"400MB","cpu":0.5},"permissions":[]}},
        "permissions": all.map(ask),
        "extends":{"jobs":[{"id":"tidy","label":"Tidy","process":"main","byHand":true}],
            "checks":[{"id":"up","label":"Is it up","process":"main"}]},
        "events":{"subscribe":["user.deleted"],"emit":[{"type":"done","schema":"done.json"}]}});
    // "+permissions" are added to the test's own; anything else replaces what is there.
    let mut more = more.as_object().unwrap().clone();
    if let Some(Value::Array(extra)) = more.remove("+permissions") {
        m["permissions"].as_array_mut().unwrap().extend(extra);
    }
    m.as_object_mut().unwrap().extend(more);
    // A helper process answers the socket nat, and may be given the library an administrator supplies.
    let helper = m["processes"].get("helper").is_some();
    let mut routes: Value = serde_json::from_str(&routes).unwrap();
    if helper {
        m["permissions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"capability": "native.userLibrary", "why": "The test needs it.", "optional": true}));
        routes["paths"]["/nat"] = json!({"get": {"operationId": "nat", "x-witty-auth": "user", "x-witty-socket": true, "x-witty-process": "helper", "responses": {"204": {}}}});
    }
    let routes = routes.to_string();
    if native {
        m["native"] = json!("native.json");
        m["permissions"].as_array_mut().unwrap().push(ask("native.run"));
    }
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    std::fs::create_dir_all(dir.path().join("web")).unwrap();
    std::fs::write(dir.path().join("web/index.html"), "<p>hi").unwrap();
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
    let commands = ["main", "bdj"]
        .map(|n| (n.to_owned(), [&exe, "--exact", "child", "--nocapture"].map(Into::into).into()))
        .into_iter()
        .collect::<BTreeMap<String, Vec<String>>>();
    let mut o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, commands);
    change(&mut o);
    (dir, WittyHost::start(o).unwrap())
}

async fn ask(h: &WittyHost, person: usize, what: &str) -> (u16, Value) {
    let r = Request::get(format!("/ask/{what}")).header("cookie", "secret=1").body(Body::empty()).unwrap();
    let a = h.request(people().get(person), r).await.unwrap();
    let status = a.status().as_u16();
    // An upload read back is a list of numbers, a few times its size.
    (status, serde_json::from_slice(&to_bytes(a.into_body(), 4 << 20).await.unwrap()).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_api() {
    let (_d, h) = start(json!({}), |o| o.refuse = vec!["secrets".into(), "store".into()]);
    let (admin, sam) = (0, 1);
    assert_eq!(ask(&h, sam, "hello").await.1["module"], "test");
    // The process knows its module's id, and where the server serves its routes.
    assert_eq!(ask(&h, sam, "module-id").await.1, json!(["test", "test", "/api/v2/modules/test", "test"]));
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
    // The key an administrator set is in set, and only it: the defaults aren't.
    assert_eq!(ask(&h, sam, "settings").await.1["set"], json!(["colour"]));
    assert_eq!(h.person_settings("2")["volume"], 5, "a person's default");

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

    h.delete_person("2");
    wait(&h, "deleted").await;
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_finds_its_own_programs_and_its_cache_folder() {
    let programs = json!({"+permissions": [
        {"capability": "programs", "why": "Starts its workers.", "programs": ["main", "runner", "gone", "tool:no-such-tool"]},
        {"capability": "data", "why": "Keeps its files."}]});
    let me = std::env::current_exe().unwrap();
    let (_d, h) = start(programs, |o| drop(o.programs.insert("runner".into(), me.clone())));
    let (_, v) = ask(&h, 1, "tools").await;
    let found: Vec<_> = v["tools"].as_array().unwrap().iter().map(|t| (t["name"].as_str().unwrap(), t["path"].as_str().unwrap())).collect();
    let me = me.to_str().unwrap();
    assert_eq!(found, [("main", me), ("runner", me)], "one that isn't there isn't listed");
    let (_, v) = ask(&h, 1, "folders").await;
    assert_eq!(v, json!([h.data(), h.cache()]));
    assert!(h.cache().is_dir() && !h.cache().starts_with(h.data()), "a copy of the data folder has none of it");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_of_items_come_together_and_only_of_the_kinds_asked_for() {
    let subscribe = json!({"events": {"subscribe": [
        {"type": "library.items.changed", "wake": true, "kinds": ["comic"]}, {"type": "library.item.added", "wake": true, "kinds": ["comic"]}]}});
    let gather = Duration::from_millis(300);
    let (_d, h) = start(subscribe, |o| o.durations = witty_host::Durations { gather, ..Default::default() });
    let heard = || -> Vec<Value> {
        h.record().since(0).into_iter().filter(|e| e.kind == Kind::Event).map(|e| json!([e.data["type"], e.data["data"]])).collect()
    };
    for i in 0..3 {
        h.send("library.item.added", json!({"item": format!("song-{i}"), "library": "2", "kind": "song"}));
    }
    tokio::time::sleep(gather * 3).await;
    assert!(heard().is_empty() && h.record().since(0).iter().all(|e| e.kind != Kind::State), "songs don't start it: {:?}", heard());
    h.send("library.item.removed", json!({"item": "old", "library": "1", "kind": "comic"}));
    for i in ["a", "b"] {
        h.send("library.item.added", json!({"item": i, "library": "1", "kind": "comic"}));
    }
    for _ in 0..250 {
        if heard().len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let one = |i: &str| json!(["library.item.added", {"item": i, "library": "1", "kind": "comic"}]);
    let all = json!(["library.items.changed", {"library": "1", "kind": "comic", "added": ["a", "b"], "changed": [], "removed": ["old"]}]);
    assert_eq!(heard(), [one("a"), one("b"), all]);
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
    assert_eq!(h.person_settings(&people().get(sam).unwrap().id)["volume"], 9);
    // Which keys were really set: Sam's own volume is, the default colour and the admin's volume are not.
    assert_eq!(ask(&h, sam, "settings").await.1["personSet"], json!(["volume"]));
    assert!(ask(&h, admin, "settings").await.1.get("personSet").is_none(), "the admin set none of their own");
    assert_eq!(ask(&h, sam, "settings").await.1["set"], json!([]), "no administrator set anything yet");

    // Null takes it away, so the default applies again.
    assert_eq!(ask(&h, sam, "mine-clear").await.0, 200);
    assert_eq!(ask(&h, sam, "settings").await.1["person"]["volume"], 5);
    assert!(ask(&h, sam, "settings").await.1.get("personSet").is_none(), "null puts the default back, so it is no longer set");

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
async fn the_host_has_the_made_up_people_or_the_ones_a_test_gives() {
    use witty::module::{Person, PersonKindsOff};
    // The made-up ones have string ids, an age ceiling and the kinds that are off.
    let [alex, sam, robin] = people();
    assert_eq!((alex.id.as_str(), alex.admin, alex.limited, alex.max_age, alex.kinds_off.is_empty()), ("1", true, false, None, true));
    assert_eq!((sam.id.as_str(), sam.limited, sam.max_age, sam.kinds_off.is_empty()), ("2", true, Some(12), true));
    assert_eq!((robin.id.as_str(), robin.limited, robin.max_age, robin.kinds_off), ("3", true, Some(15), vec![PersonKindsOff::Game]));

    // A test may give others, each with settings of their own.
    let adult = Person { id: "adult".into(), name: "Adult".into(), ..Default::default() };
    let kid = Person {
        id: "kid".into(),
        name: "Kid".into(),
        max_age: Some(12),
        kinds_off: vec![PersonKindsOff::Game, PersonKindsOff::Music],
        ..Default::default()
    };
    let (_d, h) = start(json!({}), |o| o.people = vec![adult.clone(), kid.clone()]);
    let got = h.people();
    assert_eq!(got.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["adult", "kid"]);
    assert_eq!((got[0].limited, got[1].limited), (false, true), "a kid is limited by the ceiling and the kinds");
    assert_eq!((got[1].max_age, got[1].kinds_off.clone()), (Some(12), vec![PersonKindsOff::Game, PersonKindsOff::Music]));
    h.set_person_settings("kid", [("volume".to_owned(), json!(2))].into()).unwrap();
    assert_eq!((h.person_settings("kid")["volume"].clone(), h.person_settings("adult")["volume"].clone()), (json!(2), json!(5)));
    // The module sees the person as the host knows them, even when the test passed a bare one.
    let bare = Person { id: "kid".into(), ..Default::default() };
    let told = h.asked(Some(&bare), "main", Duration::from_secs(1)).context.person.unwrap();
    assert_eq!((told.max_age, told.kinds_off.len(), told.limited), (Some(12), 2, true));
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
    h.delete_person("2");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h.record().since(0).iter().all(|e| e.kind != Kind::State), "the event doesn't ask to start the module");
    h.stop().await;

    let (_d, h) = start(json!({}), |o| o.keep = Some(k.clone()));
    ask(&h, 1, "hello").await;
    wait(&h, "deleted").await;
    h.stop().await;

    // One that says so does start it.
    let (_d, h) = start(json!({"events":{"subscribe":[{"type":"user.deleted","wake":true}]}}), |_| {});
    h.delete_person("2");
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
    // The internet alone is a way out too, to public addresses only (the proxy's own tests hold it to that).
    let internet = json!([{"capability":"network.internet","why":"The test needs it.","optional":true}]);
    let (_d, h) = start(json!({ "permissions": internet, "events": {}, "extends": {} }), |_| {});
    let url = ask(&h, 1, "way-out").await.1.as_str().unwrap().to_owned();
    assert!(tokio::net::TcpStream::connect(url.rsplit('@').next().unwrap()).await.is_ok());
    h.stop().await;
    let (_d, h) = start(json!({ "permissions": internet, "events": {}, "extends": {} }), |o| o.refuse = vec!["network.internet".into()]);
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
    let (status, v) = ask(&h, 0, "ids=3,1,nope,5").await;
    assert_eq!((status, ids(&v)), (200, ["3", "1", "5"].map(String::from).to_vec()), "in the order asked, unknown ones left out");
    assert_eq!(ids(&ask(&h, 1, "ids=nope").await.1), Vec::<String>::new());
    assert_eq!(ids(&ask(&h, 1, "ids=1,1").await.1).len(), 2, "what is asked twice comes twice");
    let many = (0..501).map(|i| format!("{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(ask(&h, 1, &format!("ids={many}")).await.0, 400, "at most 500");
    let ok = (0..500).map(|i| format!("{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(ask(&h, 1, &format!("ids={ok}")).await.0, 200);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscribed_module_hears_that_a_library_was_removed() {
    let subscribe = json!({"events":{"subscribe":["user.deleted","library.removed"]}});
    let (_d, h) = start(json!({"events": subscribe["events"]}), |_| {});
    ask(&h, 1, "hello").await;
    assert_eq!(ask(&h, 1, "libraries").await.1["libraries"].as_array().unwrap().len(), 7);
    h.remove_library("101").unwrap();
    wait(&h, "removed").await;
    // The record of a delivery is made just after the module answers.
    let find = || h.record().since(0).into_iter().find(|e| e.kind == Kind::Event && e.data["type"] == "library.removed");
    for _ in 0..250 {
        if find().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let heard = find().unwrap();
    assert_eq!(heard.data["data"], json!({"library": "101", "kind": "movies"}));
    assert_eq!(ask(&h, 1, "libraries").await.1["libraries"].as_array().unwrap().len(), 6);
    assert_eq!(ask(&h, 1, "ids=1,4").await.1["items"].as_array().unwrap().len(), 1, "its items went with it");
    assert_eq!(h.remove_library("101").unwrap_err().status, 404);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_address_serves_one_item_for_ten_minutes() {
    let (_d, h) = start(json!({}), |_| {});
    let sam = people()[1].clone();
    let url = h.image_url("http://127.0.0.1:1", &sam, "1", "poster", Some(300)).unwrap();
    let ticket = url.split("ticket=").nth(1).unwrap();
    assert!(url.starts_with("http://127.0.0.1:1/api/items/1/image?ticket="));
    let (kind, bytes) = h.picture("1", ticket).unwrap();
    let svg = String::from_utf8(bytes).unwrap();
    assert!(
        kind == "image/svg+xml" && svg.contains("Sample film one") && svg.contains("for Sam") && svg.contains("width=\"300\""),
        "{svg}"
    );
    assert!(h.picture("2", ticket).is_err(), "another item");
    assert!(h.picture("1", &format!("{ticket}x")).is_err(), "a ticket that was changed");
    let gone = h.image_url_lasting("http://h", &sam, "1", "thumbnail", None, Duration::ZERO).unwrap();
    assert!(h.picture("1", gone.split("ticket=").nth(1).unwrap()).is_err(), "after it ran out");
    assert!(h.image_url("http://h", &sam, "1", "logo", Some(400)).is_ok(), "the bridge's image takes logo");
    assert_eq!(h.image_url("http://h", &sam, "nope", "poster", None).unwrap_err().status, 404);
    assert_eq!(h.image_url("http://h", &sam, "1", "huge", None).unwrap_err().status, 400);
    assert_eq!(h.image_url("http://h", &sam, "1", "poster", Some(4097)).unwrap_err().status, 400);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_motion_address_serves_the_clip_of_one_item_for_ten_minutes() {
    let (_d, h) = start(json!({}), |_| {});
    let sam = people()[1].clone();
    let url = h.motion_url("http://127.0.0.1:1", &sam, "5").unwrap();
    let ticket = url.split("ticket=").nth(1).unwrap();
    assert!(url.starts_with("http://127.0.0.1:1/api/items/5/motion?ticket="));
    let (kind, bytes) = h.motion("5", ticket).unwrap();
    assert_eq!(kind, "video/mp4");
    assert_eq!(&bytes[4..8], b"ftyp", "an MP4");
    assert!(h.motion("1", ticket).is_err(), "another item");
    assert!(h.motion("5", &format!("{ticket}x")).is_err(), "a ticket that was changed");
    let picture = h.image_url("http://h", &sam, "5", "poster", None).unwrap();
    assert!(h.motion("5", picture.split("ticket=").nth(1).unwrap()).is_err(), "a picture's address isn't a clip's");
    assert!(h.picture("5", ticket).is_err(), "nor the other way round");
    let gone = h.motion_url_lasting("http://h", &sam, "5", Duration::ZERO).unwrap();
    assert!(h.motion("5", gone.split("ticket=").nth(1).unwrap()).is_err(), "after it ran out");
    let none = h.motion_url("http://h", &sam, "1").unwrap_err();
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

// ---- sockets

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as Ws;
use witty_host::{SocketLimits, SocketWanted};

type Client = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

/// What a host's own web server does for a socket: the address is `/api/socket/{operation}`.
async fn web(h: &WittyHost) -> String {
    use axum::{extract::ws::WebSocketUpgrade, response::Response};
    use witty::web::Query;
    let h = h.clone();
    let app = Router::new().route(
        "/api/socket/{op}",
        get(move |Path(op): Path<String>, Query(q): Query<BTreeMap<String, String>>, ws: WebSocketUpgrade| {
            let h = h.clone();
            async move {
                let from = q.get("as").map(String::as_str);
                let r: Response = h.accept_socket(ws, &op, q.get("ticket").map_or("", String::as_str), from).await;
                r
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(l, app).await });
    at
}

fn wanted(op: &str, path: &[(&str, &str)], query: &[(&str, &str)]) -> SocketWanted {
    let map = |l: &[(&str, &str)]| l.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    SocketWanted { view: "home".into(), operation: op.into(), path: map(path), query: map(query) }
}

/// Connects to an address the host made, as a view's browser would.
async fn connect(url: &str) -> Result<Client, tokio_tungstenite::tungstenite::Error> {
    let at = url.strip_prefix("ws://").unwrap().split('/').next().unwrap();
    let stream = tokio::net::TcpStream::connect(at).await.unwrap();
    tokio_tungstenite::client_async(url, stream).await.map(|(c, _)| c)
}

async fn next(c: &mut Client) -> Option<Ws> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match c.next().await? {
                Ok(Ws::Ping(_) | Ws::Pong(_)) => {}
                Ok(m) => return Some(m),
                Err(_) => return None,
            }
        }
    })
    .await
    .expect("it answers in time")
}

fn code(m: Option<Ws>) -> (u16, String) {
    match m {
        Some(Ws::Close(Some(f))) => (f.code.into(), f.reason.to_string()),
        other => panic!("not a close: {other:?}"),
    }
}

fn address(h: &WittyHost, at: &str, who: usize, w: &SocketWanted) -> String {
    h.socket_url(&format!("http://{at}"), &people()[who], w).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_carries_text_and_bytes_both_ways_for_the_person() {
    let (_d, h) = start(json!({}), |_| {});
    let at = web(&h).await;
    let url = address(&h, &at, 1, &wanted("echo", &[], &[]));
    assert!(url.starts_with(&format!("ws://{at}/api/socket/echo?ticket=wtk_")), "{url}");
    let mut c = connect(&url).await.unwrap();
    c.send(Ws::text("hi")).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::text("echo hi")));
    c.send(Ws::binary(vec![1, 2, 3])).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::binary(vec![3, 2, 1])));
    c.send(Ws::text("a".repeat((1 << 20) - 5))).await.unwrap();
    assert!(matches!(next(&mut c).await, Some(Ws::Text(t)) if t.len() == 1 << 20), "a message of exactly 1 MB goes");
    assert_eq!(h.open_sockets(), 1);
    drop(c);
    let mut left = 100;
    while h.open_sockets() > 0 && left > 0 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        left -= 1;
    }
    assert_eq!(h.open_sockets(), 0, "closing gives the place back");

    // The module hears who, and what stood in the path and the query.
    let url = address(&h, &at, 2, &wanted("room", &[("id", "a b")], &[("x", "1&2")]));
    let mut c = connect(&url).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::text("Robin id=Some(\"a b\") x=Some(\"1&2\")")));
    assert_eq!(code(next(&mut c).await).0, 1000, "the handler ended, so the socket closes");

    // And from where, as a request does.
    h.set_away(true);
    h.set_reached(Some(("media.example.org", 8443))).unwrap();
    let ask = || address(&h, &at, 1, &wanted("room", &[("id", "1")], &[("x", "where")]));
    let mut c = connect(&ask()).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::text(r#"[true,{"host":"media.example.org","port":8443}]"#)));
    h.set_away(false);
    h.set_reached(None).unwrap();
    let mut c = connect(&ask()).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::text("[false,null]")));
    for (name, port) in [("", 80), ("a/b", 80), ("a:1", 80), ("a b", 80), ("x@y", 80), ("a", 0)] {
        assert!(h.set_reached(Some((name, port))).is_err(), "{name:?} {port}");
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_address_is_for_one_route_one_person_and_a_minute() {
    let (_d, h) = start(json!({}), |_| {});
    let at = web(&h).await;
    let sam = people()[1].clone();
    let ticket = |u: &str| u.split("ticket=").nth(1).unwrap().to_owned();
    let url = address(&h, &at, 1, &wanted("echo", &[], &[]));
    let t = ticket(&url);
    let refused = |r: Result<Client, _>| match r {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => r.status().as_u16(),
        other => panic!("opened: {:?}", other.map(|_| ())),
    };
    // Another route's.
    assert_eq!(refused(connect(&format!("ws://{at}/api/socket/room?ticket={t}")).await), 403);
    // A changed one.
    assert_eq!(refused(connect(&format!("{url}x")).await), 403);
    assert_eq!(refused(connect(&format!("ws://{at}/api/socket/echo?ticket=")).await), 403);
    // Another person's, when the host knows who connects.
    assert_eq!(refused(connect(&format!("{url}&as=3")).await), 403);
    connect(&format!("{url}&as={}", sam.id)).await.unwrap();
    // One that has run out.
    let lasting = SocketLimits { connect: Duration::ZERO, ..SocketLimits::default() };
    let (_d2, short) = start(json!({}), |o| o.sockets = lasting);
    let at2 = web(&short).await;
    let old = address(&short, &at2, 1, &wanted("echo", &[], &[]));
    assert_eq!(refused(connect(&old).await), 403);
    short.stop().await;
    // Another module's host can't read it either.
    let (_d3, other) = start(json!({}), |_| {});
    let at3 = web(&other).await;
    assert_eq!(refused(connect(&format!("ws://{at3}/api/socket/echo?ticket={t}")).await), 403);
    other.stop().await;

    // Nothing is made for what isn't a socket, a view that isn't there, a missing path name, or a route for others.
    let bad = |w: SocketWanted| h.socket_url("http://h", &sam, &w).unwrap_err().status;
    assert_eq!(bad(wanted("ask", &[("what", "x")], &[])), 400, "not a socket");
    assert_eq!(bad(wanted("nope", &[], &[])), 404);
    assert_eq!(bad(wanted("room", &[], &[])), 400, "its path name is missing");
    assert_eq!(bad(wanted("room", &[("id", "1"), ("more", "2")], &[])), 400);
    assert_eq!(bad(SocketWanted { view: "nope".into(), ..wanted("echo", &[], &[]) }), 400);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_holds_messages_to_the_limit_both_ways() {
    let (_d, h) = start(json!({}), |o| o.sockets = SocketLimits { message: 1000, ..SocketLimits::default() });
    let at = web(&h).await;
    let mut c = connect(&address(&h, &at, 1, &wanted("echo", &[], &[]))).await.unwrap();
    c.send(Ws::text("a".repeat(900))).await.unwrap();
    assert!(matches!(next(&mut c).await, Some(Ws::Text(_))), "under the limit");
    c.send(Ws::binary(vec![0; 1001])).await.unwrap();
    let (n, why) = code(next(&mut c).await);
    assert_eq!(n, 1009);
    assert!(why.starts_with("WM5008"), "{why}");
    // The module's own over the limit, as it comes from the module.
    let mut c = connect(&address(&h, &at, 0, &wanted("flood", &[], &[]))).await.unwrap();
    assert_eq!(code(next(&mut c).await).0, 1009);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_may_have_only_so_many_sockets_open() {
    let (_d, h) = start(json!({}), |o| o.sockets = SocketLimits { open: 2, ..SocketLimits::default() });
    let at = web(&h).await;
    let url = |_: usize| address(&h, &at, 1, &wanted("echo", &[], &[]));
    let (a, mut b) = (connect(&url(0)).await.unwrap(), connect(&url(1)).await.unwrap());
    b.send(Ws::text("x")).await.unwrap();
    next(&mut b).await;
    match connect(&url(2)).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => assert_eq!(r.status().as_u16(), 429),
        other => panic!("opened a third: {:?}", other.map(|_| ())),
    }
    drop(a);
    let mut again = None;
    for _ in 0..100 {
        match connect(&url(3)).await {
            Ok(c) => {
                again = Some(c);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    assert!(again.is_some(), "a closed one gives its place to the next");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sockets_close_when_the_module_stops_and_hold_off_an_idle_stop() {
    let (_d, h) = start(json!({}), |o| o.adjust = |p| p.idle = Some(Duration::from_millis(300)));
    let at = web(&h).await;
    let mut c = connect(&address(&h, &at, 1, &wanted("echo", &[], &[]))).await.unwrap();
    c.send(Ws::text("a")).await.unwrap();
    next(&mut c).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let p = &h.processes()["main"];
    assert_eq!(p.state(), witty_hostkit::process::State::Running, "an open socket is busy, so it isn't stopped for being idle");
    c.send(Ws::text("still here")).await.unwrap();
    assert_eq!(next(&mut c).await, Some(Ws::text("echo still here")));
    // A crash closes it.
    p.crash();
    let (n, why) = code(next(&mut c).await);
    assert_eq!(n, 1011);
    assert!(why.starts_with("WM5002"), "{why}");
    // And closed, the process is idle like any other, and stops.
    let mut c = connect(&address(&h, &at, 1, &wanted("echo", &[], &[]))).await.unwrap();
    c.send(Ws::text("a")).await.unwrap();
    next(&mut c).await;
    drop(c);
    for _ in 0..100 {
        if h.processes()["main"].state() == witty_hostkit::process::State::Stopped {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(h.processes()["main"].state(), witty_hostkit::process::State::Stopped);
    h.stop().await;
}

/// An app that shows the module itself has a socket with no view, no address and no connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_socket_of_this_program_carries_text_and_bytes_and_is_held_to_the_same() {
    use witty_hostkit::socket::Message as M;
    let (_d, h) = start(json!({}), |o| {
        o.sockets = SocketLimits { message: 1000, open: 1, idle: Duration::from_millis(300), ..SocketLimits::default() };
    });
    let (admin, sam) = (people()[0].clone(), people()[1].clone());
    let own = |op: &str, path: &[(&str, &str)]| SocketWanted { view: String::new(), ..wanted(op, path, &[]) };
    let mut s = h.socket_for(&sam, &own("echo", &[])).await.unwrap().here();
    s.send("hi").await.unwrap();
    assert_eq!(s.next().await, Some(M::Text("echo hi".into())));
    s.send(vec![1, 2, 3]).await.unwrap();
    assert_eq!(s.next().await, Some(M::Binary(vec![3, 2, 1].into())));
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(s.closed(), None, "a quiet one stays open: this program can't be lost");

    let refused = |r: Result<witty_hostkit::socket::Opened, Problem>| r.unwrap_err().status;
    assert_eq!(refused(h.socket_for(&sam, &own("echo", &[])).await), 429, "one is open, and no more may be");
    assert_eq!(refused(h.socket_for(&sam, &own("ask", &[("what", "x")])).await), 400, "not a socket");
    assert_eq!(refused(h.socket_for(&sam, &own("nope", &[])).await), 404);
    assert_eq!(refused(h.socket_for(&sam, &own("room", &[])).await), 400, "its path name is missing");

    // Over the limit, from this side and from the module's.
    let (to, mut from) = s.split();
    to.send("a".repeat(1001)).await.unwrap();
    assert_eq!(from.next().await, None);
    let why = from.closed().unwrap();
    assert!(why.code == 1009 && why.reason.starts_with("WM5008"), "{why:?}");
    assert!(to.send("more").await.unwrap_err().detail.starts_with("WM5008"));
    let mut left = 100;
    while h.open_sockets() > 0 && left > 0 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        left -= 1;
    }
    let mut s = h.socket_for(&admin, &own("flood", &[])).await.unwrap().here();
    assert_eq!(s.next().await, None);
    assert_eq!(s.closed().map(|c| c.code), Some(1009));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_can_not_set_the_hosts_variables() {
    let dir = tempfile::tempdir().unwrap();
    let m: witty_manifest::Manifest =
        serde_json::from_value(json!({"id": "test", "name": "Test", "version": "1.0.0", "publisher": "someone",
        "license": "MIT"}))
        .unwrap();
    let start = |name: &str| {
        let mut o = Options::new(dir.path(), m.clone(), None, BTreeMap::new());
        o.env = [(name.to_owned(), "x".to_owned())].into();
        WittyHost::start(o)
    };
    for name in ["WITTY_DATA", "PATH", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES"] {
        let p = start(name).unwrap_err();
        assert!(p.detail.contains(name), "{p}");
    }
    start("SAMPLE_COLOUR").unwrap().stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_socket_that_goes_quiet_is_closed() {
    let (_d, h) = start(json!({}), |o| o.sockets = SocketLimits { idle: Duration::from_millis(600), ..SocketLimits::default() });
    let at = web(&h).await;
    let mut c = connect(&address(&h, &at, 1, &wanted("echo", &[], &[]))).await.unwrap();
    // A client that doesn't read answers no ping.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (n, why) = code(next(&mut c).await);
    assert_eq!(n, 1001);
    assert!(why.starts_with("WM5009"), "{why}");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_opens_a_socket_to_another_process_of_the_module() {
    use witty::HostSockets;
    let (_d, h) = start(json!({}), |o| o.adjust = |p| p.idle = Some(Duration::from_millis(300)));
    let c = h.client(None);
    assert_eq!(h.processes()["bdj"].state(), witty_hostkit::process::State::Stopped);
    let mut s = c.socket("peer", &[("id", "a b")], &[("x", "1")]).await.unwrap();
    assert_eq!((s.operation(), s.path("id"), s.query("x")), ("peer", Some("a b"), Some("1")));
    s.send("hi").await.unwrap();
    assert_eq!(s.recv().await, Some(Message::Text("bdj heard hi id=Some(\"a b\") x=Some(\"1\")".into())));
    s.send("again").await.unwrap();
    assert!(matches!(s.recv().await, Some(Message::Text(t)) if t.starts_with("bdj heard again")), "both ways, more than once");
    assert_eq!(h.open_sockets(), 1);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(h.processes()["bdj"].state(), witty_hostkit::process::State::Running, "an open socket keeps it from an idle stop");
    s.send("still").await.unwrap();
    assert!(s.recv().await.is_some());
    drop(s);
    for _ in 0..100 {
        if h.processes()["bdj"].state() == witty_hostkit::process::State::Stopped {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(h.processes()["bdj"].state(), witty_hostkit::process::State::Stopped, "closed, it is idle like any other");
    assert_eq!(h.open_sockets(), 0);

    // Refusals: the caller's own process, a route that isn't a socket, one nobody has, a missing path name.
    let code = |r: Result<witty::Socket, Problem>| {
        let p = r.unwrap_err();
        (p.status, p.code)
    };
    assert_eq!(code(c.socket("echo", &[], &[]).await), (400, "WM3002".into()), "main to main");
    assert_eq!(code(c.socket("ask", &[("what", "x")], &[]).await), (400, "WM3002".into()), "not a socket");
    assert_eq!(code(c.socket("nope", &[], &[]).await).0, 404);
    assert_eq!(code(c.socket("peer", &[], &[]).await), (400, "WM3002".into()), "id is missing");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_runs_on_an_opt_in_is_never_started_without_it() {
    use witty::HostSockets;
    let processes = json!({"processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}},
        "bdj": {"optIn": "secrets", "permissions": ["secrets"], "limits": {"memory": "400MB", "cpu": 0.5}}}});
    // Refused: the socket and any other call to it answer 403, and the process never starts.
    let (_d, h) = start(processes.clone(), |o| o.refuse = vec!["secrets".into()]);
    let p = h.client(None).socket("peer", &[("id", "a")], &[]).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (403, "WM2003"));
    let p = h.process("bdj").unwrap().acquire().await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (403, "WM2003"));
    assert_eq!(h.processes()["bdj"].state(), witty_hostkit::process::State::Stopped);
    h.stop().await;
    // Granted: it runs as any process does.
    let (_d, h) = start(processes, |_| {});
    let mut s = h.client(None).socket("peer", &[("id", "a")], &[]).await.unwrap();
    s.send("hi").await.unwrap();
    assert!(s.recv().await.is_some());
    drop(s);
    h.stop().await;
}

// ---- helpers and bundled native code

/// The helper program `cargo test` built from examples/test_helper.rs.
fn test_helper() -> std::path::PathBuf {
    let name = format!("examples/test_helper{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().unwrap();
    let exe = test.ancestors().skip(1).map(|d| d.join(&name)).find(|p| p.is_file()).unwrap_or_else(|| test.with_file_name(name));
    assert!(
        exe.is_file(),
        "{} isn't built: cargo test --workspace builds it, or cargo build -p witty-host --example test_helper",
        exe.display()
    );
    exe
}

/// Puts the helper program in a folder, as `helper`.
fn put_helper(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::copy(test_helper(), dir.join(if cfg!(windows) { "helper.exe" } else { "helper" })).unwrap();
}

async fn ask_helper(h: &WittyHost, name: &str) -> Value {
    use witty::HostSockets;
    let mut s = h.client(None).socket("nat", &[], &[]).await.unwrap();
    s.send(name).await.unwrap();
    let Some(Message::Text(t)) = s.recv().await else { panic!("the helper said nothing") };
    serde_json::from_str(&t).unwrap()
}

fn with_helper(user_library_capability: bool) -> Value {
    let permissions = if user_library_capability { json!(["native.userLibrary"]) } else { json!([]) };
    json!({"processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}},
        "bdj": {"limits": {"memory": "400MB", "cpu": 0.5}, "permissions": []},
        "helper": {"helper": true, "limits": {"memory": "100MB", "cpu": 0.5}, "permissions": permissions}}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_starts_from_the_bundled_folder_and_alone_gets_it() {
    let lib_dir = tempfile::tempdir().unwrap();
    let lib = lib_dir.path().join(if cfg!(windows) { "theirs.dll" } else { "libtheirs.so" });
    std::fs::write(&lib, b"a library").unwrap();
    let platform = witty_hostkit::process::platform();
    let mut bundled = std::path::PathBuf::new();
    let (_d, h) = start(with_helper(true), |o| {
        bundled = o.dir.join("bundled").join(&platform);
        put_helper(&bundled);
        std::fs::write(bundled.join("libpart.so.2"), b"part").unwrap();
        o.user_library = Some(lib.clone());
    });
    let said = ask_helper(&h, "libpart.so.2").await;
    let dir = bundled.to_string_lossy().into_owned();
    assert_eq!(said["process"], "helper");
    assert_eq!(said["bundled"], dir.as_str());
    assert_eq!(said["userLibrary"], lib.to_string_lossy().as_ref());
    assert_eq!(said["path"], bundled.join("libpart.so.2").to_string_lossy().as_ref());
    let ld = if cfg!(target_os = "linux") { json!(dir) } else { json!(null) };
    assert_eq!(said["ldLibraryPath"], ld, "on Linux the bundled folder, and nothing else");
    for outside in ["../witty.json", "libnone.so", "..", "sub/libpart.so.2"] {
        assert_eq!(ask_helper(&h, outside).await["path"], json!(null), "{outside}");
    }
    // The module's other processes get none of it.
    assert_eq!(ask(&h, 1, "bundled-env").await.1, json!([null, null]));
    h.stop().await;

    // Refused, or not the helper's to have: no user library.
    let (_d, h) = start(with_helper(true), |o| {
        put_helper(&o.dir.join("bundled").join(&platform));
        o.user_library = Some(lib.clone());
        o.refuse = vec!["native.userLibrary".into()];
    });
    assert_eq!(ask_helper(&h, "x").await["userLibrary"], json!(null), "refused");
    h.stop().await;
    let (_d, h) = start(with_helper(false), |o| {
        put_helper(&o.dir.join("bundled").join(&platform));
        o.user_library = Some(lib.clone());
    });
    assert_eq!(ask_helper(&h, "x").await["userLibrary"], json!(null), "the helper doesn't list it");
    h.stop().await;

    // A library that isn't there is never given.
    let (_d, h) = start(with_helper(true), |o| {
        put_helper(&o.dir.join("bundled").join(&platform));
        o.user_library = Some(lib_dir.path().join("gone.so"));
    });
    assert_eq!(ask_helper(&h, "x").await["userLibrary"], json!(null), "not there");
    h.stop().await;

    // Options::bundled_dir puts the folder elsewhere, and the helper is started from there.
    let elsewhere = tempfile::tempdir().unwrap();
    put_helper(elsewhere.path());
    let (_d, h) = start(with_helper(true), |o| o.bundled_dir = Some(elsewhere.path().into()));
    assert_eq!(ask_helper(&h, "x").await["bundled"], elsewhere.path().to_string_lossy().as_ref());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_runs_from_a_path_in_the_bundled_folder_with_its_args() {
    let platform = witty_hostkit::process::platform();
    let more = json!({"processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}},
        "bdj": {"limits": {"memory": "400MB", "cpu": 0.5}, "permissions": []},
        "helper": {"helper": true, "entry": "jre/bin/helper", "permissions": [],
            "args": ["-x", "--home=$WITTY_BUNDLED/jre", "$WITTY_DATA", "$WITTY_BUNDLEDX", "${WITTY_BUNDLED}", "a$WITTY_BUNDLED:b"],
            "limits": {"memory": "100MB", "cpu": 0.5}}}});
    let mut bundled = std::path::PathBuf::new();
    let (_d, h) = start(more, |o| {
        bundled = o.dir.join("bundled").join(&platform);
        put_helper(&bundled.join("jre/bin"));
    });
    let said = ask_helper(&h, "x").await;
    let dir = bundled.to_string_lossy().into_owned();
    assert_eq!(said["bundled"], dir.as_str());
    assert_eq!(
        said["args"],
        json!(["-x", format!("--home={dir}/jre"), "$WITTY_DATA", "$WITTY_BUNDLEDX", "${WITTY_BUNDLED}", format!("a{dir}:b")]),
        "the exact tokens only, and no data folder for a process without the capability"
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_handler_sees_the_device_of_the_app_behind_the_call() {
    use witty_api::module::{DeviceKind, DevicePlatform};
    let (_d, h) = start(json!({}), |_| {});
    assert_eq!(ask(&h, 1, "device").await.1, json!(null), "no app, no device");
    h.stop().await;
    let (_d, h) =
        start(json!({}), |o| o.device = Some(witty_api::module::Device { kind: DeviceKind::Tv, platform: DevicePlatform::Androidtv }));
    assert_eq!(ask(&h, 1, "device").await.1, json!({"kind": "tv", "platform": "androidtv"}));
    h.stop().await;
}

// ---- ports and native code

#[tokio::test(flavor = "multi_thread")]
async fn the_ports_a_module_asked_for_are_granted() {
    let why = "Listens for the stream.";
    let ports = json!([{"protocol":"udp","from":47998,"to":48000,"why":why},{"protocol":"tcp","from":47984,"to":47984,"why":why}]);
    let lan = json!([{"capability":"network.listen.lan","why":why,"ports":ports}]);
    let (_d, h) = start(json!({"permissions": lan, "events": {}, "extends": {}}), |_| {});
    let g = ask(&h, 1, "grants").await.1;
    assert_eq!(
        g["grants"][0],
        json!({"capability":"network.listen.lan","granted":true,"ports":[
            {"protocol":"udp","from":47998,"to":48000},{"protocol":"tcp","from":47984,"to":47984}]})
    );
    h.stop().await;
    let (_d, h) = start(json!({}), |_| {});
    assert!(
        ask(&h, 1, "grants").await.1["grants"].as_array().unwrap().iter().all(|g| g.get("ports").is_none()),
        "left out when there are none"
    );
    h.stop().await;
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

fn os_arch() -> (&'static str, &'static str) {
    (std::env::consts::OS, std::env::consts::ARCH)
}

fn entry(name: &str, bytes: &[u8], os: &str, arch: &str, kind: &str) -> Value {
    json!({"name":name,"sha256":sha(bytes),"os":os,"arch":arch,"kind":kind,"size":bytes.len()})
}

fn native(list: Value) -> (tempfile::TempDir, WittyHost) {
    start_with(json!({}), &[("native.json", list.to_string())], |_| {})
}

fn download(h: &WittyHost, rel: &str, bytes: &[u8]) -> std::path::PathBuf {
    let f = h.data().join(rel);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, bytes).unwrap();
    f
}

fn verify(rel: &str) -> String {
    format!("native-verify-{}", hex(rel))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_downloaded_file_that_matches_the_list_becomes_runnable() {
    let (os, arch) = os_arch();
    let bytes = b"a program that does things";
    let (_d, h) = native(json!([entry("core", bytes, os, arch, "program"), entry("lib.so", b"x", os, arch, "library")]));
    let dir = h.native_dir().unwrap().to_owned();
    assert_eq!(ask(&h, 1, "native-dir").await.1, json!(dir.to_string_lossy()), "the module is told where, in WITTY_NATIVE");
    let from = download(&h, "dl/core", bytes);
    let (status, v) = ask(&h, 1, &verify("dl/core")).await;
    assert_eq!((status, v["path"].as_str()), (200, Some(&*dir.join("core").to_string_lossy())), "{v}");
    assert_eq!(std::fs::read(dir.join("core")).unwrap(), bytes);
    assert!(!from.exists(), "it moved");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no half-made file is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.join("core")).unwrap().permissions().mode() & 0o777, 0o755);
        download(&h, "lib.so", b"x");
        ask(&h, 1, &verify("lib.so")).await;
        assert_eq!(std::fs::metadata(dir.join("lib.so")).unwrap().permissions().mode() & 0o777, 0o644);
    }
    // And it can be taken away; one that isn't there is already gone.
    assert_eq!(ask(&h, 1, &format!("native-remove-{}", hex("core"))).await.0, 200);
    assert!(!dir.join("core").exists());
    assert_eq!(ask(&h, 1, &format!("native-remove-{}", hex("core"))).await.0, 200);
    assert_eq!(ask(&h, 1, &format!("native-remove-{}", hex("../x"))).await.0, 400);
    assert_eq!(ask(&h, 1, &format!("native-remove-{}", hex("a/b"))).await.0, 400);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_isnt_what_the_list_says_is_refused_and_nothing_is_deleted() {
    let (os, arch) = os_arch();
    let other_os = if os == "linux" { "macos" } else { "linux" };
    let other_arch = if arch == "aarch64" { "x86_64" } else { "aarch64" };
    let bytes = b"real bytes";
    let (_d, h) = native(json!([
        entry("good", bytes, os, arch, "library"),
        entry("hash", b"other bytes", os, arch, "library"),
        {"name":"size","sha256":sha(bytes),"os":os,"arch":arch,"kind":"library","size":bytes.len() + 1},
        entry("elsewhere", bytes, other_os, arch, "library"),
        entry("slower", bytes, os, other_arch, "library"),
    ]));
    let dir = h.native_dir().unwrap().to_owned();
    let code = |v: &Value| v["code"].as_str().unwrap_or_default().to_owned();
    for (name, want) in [("hash", "WM4031"), ("size", "WM4031"), ("elsewhere", "WM4030"), ("slower", "WM4030"), ("unlisted", "WM4030")] {
        let f = download(&h, &format!("dl/{name}"), bytes);
        let (status, v) = ask(&h, 1, &verify(&format!("dl/{name}"))).await;
        assert_eq!((status, code(&v)), (403, want.to_owned()), "{name}: {v}");
        assert!(f.exists(), "{name}: the file stays");
        assert_eq!(std::fs::read(&f).unwrap(), bytes);
    }
    assert_eq!(std::fs::read_dir(&dir).map_or(0, Iterator::count), 0, "nothing became runnable, and nothing half-made is left");
    // The same bytes under the name that is listed are fine.
    download(&h, "dl/good", bytes);
    assert_eq!(ask(&h, 1, &verify("dl/good")).await.0, 200);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_plain_file_of_the_data_folder_can_be_verified() {
    let (os, arch) = os_arch();
    let bytes = b"bytes";
    let (_d, h) = native(json!([entry("core", bytes, os, arch, "library"), entry("passwd", bytes, os, arch, "library")]));
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("core"), bytes).unwrap();
    std::fs::write(h.data().parent().unwrap().join("core"), bytes).unwrap();
    download(&h, "dir/inner/x", b"y");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path().join("core"), h.data().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path(), h.data().join("folder")).unwrap();
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut bad = vec![
        "../core".to_owned(),
        "dir/../../core".into(),
        "/etc/passwd".into(),
        outside.path().join("core").to_string_lossy().into_owned(),
        String::new(),
        "dir".into(),
        "missing".into(),
        "dir\\..\\core".into(),
        "C:core".into(),
        "./core".into(),
        "dir//core".into(),
    ];
    #[cfg(unix)]
    bad.extend(["link".to_owned(), "folder/core".into()]);
    for rel in bad {
        let (status, v) = ask(&h, 1, &verify(&rel)).await;
        assert_eq!((status, v["code"].as_str()), (400, Some("WM4032")), "{rel:?}: {v}");
    }
    assert!(outside.path().join("core").exists(), "nothing outside was touched");
    assert_eq!(std::fs::read_dir(h.native_dir().unwrap()).map_or(0, Iterator::count), 0);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_without_native_run_has_no_native_calls() {
    let (_d, h) = start(json!({}), |_| {});
    assert!(h.native_dir().is_none());
    assert_eq!(ask(&h, 1, "native-dir").await.1, json!(null));
    let (status, v) = ask(&h, 1, &verify("x")).await;
    assert_eq!((status, v["code"].as_str()), (403, Some("WM2003")), "{v}");
    h.stop().await;
}

// ---- media

async fn media(
    h: &WittyHost,
    ticket: &str,
    op: &str,
    from: Option<&str>,
    range: Option<&str>,
) -> Result<(u16, axum::http::HeaderMap, Vec<u8>), Problem> {
    let mut m = axum::http::HeaderMap::new();
    if let Some(r) = range {
        m.insert("range", r.parse().unwrap());
    }
    let a = h.serve_media(ticket, op, from, &m).await?;
    let (status, headers) = (a.status().as_u16(), a.headers().clone());
    Ok((status, headers, to_bytes(a.into_body(), 1 << 20).await.unwrap().to_vec()))
}

fn ticket_of(url: &str) -> String {
    url.split("ticket=").nth(1).unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_plays_a_route_with_ranges_from_a_signed_address() {
    let (_d, h) = start(json!({}), |_| {});
    let sam = people().get(1).unwrap().clone();
    let url = h.media_url("http://127.0.0.1:9", &sam, &wanted("clip", &[], &[])).unwrap();
    assert!(url.starts_with("http://127.0.0.1:9/api/media/clip?ticket="), "{url}");
    let t = ticket_of(&url);
    let want: Vec<u8> = (0..1000_u32).map(|i| (i % 251) as u8).collect();

    let (status, head, body) = media(&h, &t, "clip", Some(&sam.id), None).await.unwrap();
    assert_eq!((status, body.len(), head["accept-ranges"].to_str().unwrap()), (200, 1000, "bytes"));
    assert_eq!(head["content-type"], "video/mp4");
    // A range goes through to the module, and its 206 and Content-Range come back.
    let (status, head, body) = media(&h, &t, "clip", Some(&sam.id), Some("bytes=100-199")).await.unwrap();
    assert_eq!((status, head["content-range"].to_str().unwrap(), &body[..]), (206, "bytes 100-199/1000", &want[100..200]));
    let (status, head, body) = media(&h, &t, "clip", None, Some("bytes=990-")).await.unwrap();
    assert_eq!((status, head["content-range"].to_str().unwrap(), &body[..]), (206, "bytes 990-999/1000", &want[990..]));
    let (status, _, body) = media(&h, &t, "clip", None, Some("bytes=-5")).await.unwrap();
    assert_eq!((status, &body[..]), (206, &want[995..]));
    let (status, head, _) = media(&h, &t, "clip", None, Some("bytes=5000-6000")).await.unwrap();
    assert_eq!((status, head["content-range"].to_str().unwrap()), (416, "bytes */1000"));
    assert_eq!(h.record().since(0).iter().filter(|e| e.kind == Kind::RouteCall).count(), 5, "each shows in the record");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_media_address_is_for_one_route_one_person_and_ten_minutes() {
    let (_d, h) = start(json!({}), |_| {});
    let (admin, sam) = (people().first().unwrap().clone(), people().get(1).unwrap().clone());
    let t = ticket_of(&h.media_url("http://x", &sam, &wanted("clip", &[], &[])).unwrap());
    let code = |r: Result<_, Problem>| r.map(|_: (u16, _, Vec<u8>)| ()).unwrap_err().code;
    // Another route, another person, a socket's address, and nonsense are all turned away.
    assert_eq!(code(media(&h, &t, "ask", None, None).await), "WM2009");
    assert_eq!(code(media(&h, &t, "clip", Some(&admin.id), None).await), "WM2009");
    assert!(media(&h, "nonsense", "clip", None, None).await.is_err());
    let socket = ticket_of(&h.socket_url("http://x", &sam, &wanted("echo", &[], &[])).unwrap());
    assert_eq!(code(media(&h, &socket, "echo", None, None).await), "WM2009");
    // A route that isn't GET, a socket route, one nobody has, and a view that isn't there can't be asked for.
    for op in ["admin", "echo", "nope"] {
        assert!(h.media_url("http://x", &admin, &wanted(op, &[], &[])).is_err(), "{op}");
    }
    let mut w = wanted("clip", &[], &[]);
    w.view = "gone".into();
    assert!(h.media_url("http://x", &sam, &w).is_err());
    // A media address doesn't open a socket.
    assert!(h.open_socket(&t, "clip", None).await.is_err());
    h.stop().await;
}

// ---- binary request bodies

async fn upload(h: &WittyHost, who: usize, length: Option<usize>, pieces: &[usize]) -> Result<(u16, Value), Problem> {
    use futures_util::StreamExt;
    let chunks: Vec<Result<Vec<u8>, std::io::Error>> = pieces.iter().map(|n| Ok(vec![9_u8; *n])).collect();
    let slow = futures_util::stream::iter(chunks).then(|c| async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        c
    });
    let mut r = Request::post("/upload").header("cookie", "secret=1").header("content-type", "application/octet-stream");
    if let Some(n) = length {
        r = r.header("content-length", n);
    }
    let a = h.request(people().get(who), r.body(Body::from_stream(slow)).unwrap()).await?;
    let status = a.status().as_u16();
    let b = to_bytes(a.into_body(), 1 << 20).await.unwrap();
    Ok((status, serde_json::from_slice(&b).unwrap_or(Value::Null)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_binary_body_is_streamed_to_the_module_up_to_the_routes_limit() {
    let (_d, h) = start(json!({}), |_| {});
    // It goes through in the pieces it came in, without being held whole first.
    let (status, v) = upload(&h, 1, None, &[300, 300, 400]).await.unwrap();
    assert_eq!((status, v["bytes"].as_u64(), v["pieces"].as_u64().unwrap() >= 2), (200, Some(1000), true), "{v}");
    let (_, v) = upload(&h, 1, Some(0), &[]).await.unwrap();
    assert_eq!(v["bytes"], 0);
    // One that says it is too long is stopped before the module sees any.
    let (status, v) = upload(&h, 1, Some(1001), &[1001]).await.unwrap_or_else(|p| (p.status, json!({"code": p.code})));
    assert_eq!((status, v["code"].as_str()), (413, Some("WM5011")), "{v}");
    // One that says nothing, or lies, and goes on past it is cut off while it streams.
    for (said, pieces) in [(None, vec![600, 600]), (Some(10), vec![600, 600])] {
        let a = upload(&h, 1, said, &pieces).await;
        assert!(a.as_ref().map_or(true, |(status, v)| *status >= 400 || v["bytes"].as_u64().unwrap_or(0) <= 1000), "{a:?}");
        assert!(a.as_ref().map_or(true, |(_, v)| v["bytes"] != json!(1200)), "the module never gets more than the route takes: {a:?}");
    }
    // A route that says nothing takes 1 MB; the limit is the route's, in the document the host reads.
    let routes = h.routes().unwrap();
    assert_eq!(witty_hostkit::routes::max_body(routes.named("upload").unwrap()), 1000);
    assert_eq!(witty_hostkit::routes::max_body(routes.named("ask").unwrap()), 1 << 20);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_streamed_body_has_no_cap() {
    let (_d, h) = start(json!({}), |_| {});
    // 3 GiB, made in 1 MiB pieces as they are sent, and never held whole, by the test or the host.
    static PIECE: [u8; 1 << 20] = [9; 1 << 20];
    const PIECES: u64 = 3 << 10;
    let pieces = futures_util::stream::iter((0..PIECES).map(|_| Ok::<_, std::io::Error>(axum::body::Bytes::from_static(&PIECE))));
    let r = Request::post("/big").header("content-type", "application/octet-stream").body(Body::from_stream(pieces)).unwrap();
    let a = h.request(people().get(1), r).await.unwrap();
    assert_eq!(a.status(), 200);
    let v: Value = serde_json::from_slice(&to_bytes(a.into_body(), 1 << 16).await.unwrap()).unwrap();
    assert_eq!(v["bytes"].as_u64(), Some(PIECES << 20), "{v}");
    assert!(v["pieces"].as_u64().unwrap() > 1, "it came in pieces: {v}");
    // One that says its length is never refused for it: there is no cap to refuse it by.
    let said = Request::post("/big").header("content-length", 5_000_000_000_u64).body(Body::empty()).unwrap();
    assert!(witty_hostkit::routes::limit(h.routes().unwrap().named("big").unwrap(), said).is_ok());
    assert!(h.routes().unwrap().named("big").unwrap().stream_body);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_answer_is_streamed_with_its_range() {
    let (_d, h) = start(json!({}), |_| {});
    // 64 MiB through the host, a range in the middle of it.
    let size: u64 = 64 << 20;
    let (from, to) = (size / 2 - 1000, size / 2 + 3_000_000);
    let r = Request::get(format!("/export?size={size}")).header("range", format!("bytes={from}-{to}")).body(Body::empty()).unwrap();
    let a = h.request(people().get(1), r).await.unwrap();
    assert_eq!(a.status(), 206);
    assert_eq!(a.headers()["content-range"], format!("bytes {from}-{to}/{size}"));
    assert_eq!(a.headers()["content-length"], (to - from + 1).to_string());
    assert_eq!(a.headers()["content-type"], "application/octet-stream");
    let got = to_bytes(a.into_body(), 4 << 20).await.unwrap();
    assert!(got.iter().enumerate().all(|(i, b)| *b == byte_at(from + i as u64)), "the bytes of the range");
    // The whole, as it comes, with its length.
    let r = Request::get(format!("/export?size={size}")).body(Body::empty()).unwrap();
    let a = h.request(people().get(1), r).await.unwrap();
    assert_eq!((a.status().as_u16(), a.headers()["content-length"].to_str().unwrap()), (200, size.to_string().as_str()));
    assert_eq!(to_bytes(a.into_body(), usize::MAX).await.unwrap().len() as u64, size);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_streams_a_route_to_disk_with_no_cap_and_resumes() {
    use std::io::{Read, Seek, SeekFrom};
    let (d, h) = start(json!({}), |_| {});
    let sam = people()[1].clone();
    let none = BTreeMap::new();
    // 3 GiB, written as it comes.
    let size: u64 = 3 << 30;
    let to = d.path().join("saved.bin");
    let query = BTreeMap::from([("size".to_owned(), size.to_string())]);
    assert_eq!(h.save(Some(&sam), "export", &none, &query, &to).await.unwrap(), size);
    assert_eq!(std::fs::metadata(&to).unwrap().len(), size);
    let mut f = std::fs::File::open(&to).unwrap();
    for at in [0, 1 << 20, size / 2 + 7, size - 3] {
        let mut b = [0; 3];
        f.seek(SeekFrom::Start(at)).unwrap();
        f.read_exact(&mut b).unwrap();
        assert_eq!(b, [byte_at(at), byte_at(at + 1), byte_at(at + 2)], "at {at}");
    }
    drop(f);
    std::fs::remove_file(&to).unwrap();
    // A save that stopped goes on where it was, with a Range.
    let small = BTreeMap::from([("size".to_owned(), "5000000".to_owned())]);
    let part: Vec<u8> = (0..1_234_567).map(byte_at).collect();
    std::fs::write(&to, &part).unwrap();
    assert_eq!(h.save(Some(&sam), "export", &none, &small, &to).await.unwrap(), 5_000_000);
    let all = std::fs::read(&to).unwrap();
    assert!(all.len() == 5_000_000 && all.iter().enumerate().all(|(i, b)| *b == byte_at(i as u64)));
    // One that is whole already stays as it is.
    assert_eq!(h.save(Some(&sam), "export", &none, &small, &to).await.unwrap(), 5_000_000);
    // Only from a GET route, for someone who may call it.
    assert_eq!(h.save(Some(&sam), "big", &none, &none, &to).await.unwrap_err().status, 400);
    assert_eq!(h.save(Some(&sam), "nope", &none, &none, &to).await.unwrap_err().status, 404);
    assert_eq!(h.save(None, "export", &none, &small, &to).await.unwrap_err().status, 401);
    h.stop().await;
}

// ---- Diagnose

#[tokio::test(flavor = "multi_thread")]
async fn a_diagnose_reports_stops_when_cancelled_and_fails_when_it_goes_quiet() {
    use witty::host::{DiagnoseCheckStatus, TaskPatch, TaskPatchState};
    use witty_host::{Durations, TaskState};
    let why = "The test needs it.";
    let kinds: Vec<Value> = ["slow", "quiet", "bad", "big"].iter().map(|k| json!({"name": k, "title": k})).collect();
    let mut all = vec![json!({"name": "dvd", "title": "DVD folder", "markers": ["VIDEO_TS"]})];
    all.extend(kinds);
    let more = json!({"+permissions": [{"capability": "diagnose", "why": why}],
        "events": {"subscribe": ["user.deleted", "task.cancelled"], "emit": [{"type": "done", "schema": "done.json"}]},
        "extends": {"diagnose": {"kinds": all}}});
    let (d, h) = start(more, |o| o.durations = Durations { diagnose_stall: Duration::from_secs(2), ..Durations::default() });
    let _running = h.process("").unwrap().acquire().await.unwrap();

    // A report, with the path and options the module was given.
    let disc = d.path().join("disc");
    std::fs::create_dir_all(disc.join("VIDEO_TS")).unwrap();
    let r = h.diagnose("dvd", &disc, json!({"deep": true})).await.unwrap();
    assert_eq!(r.summary, r#"fine {"deep":true}"#);
    assert_eq!((r.checks.len(), r.checks[0].status), (1, DiagnoseCheckStatus::Ok));
    let t = h.tasks().into_iter().last().unwrap();
    assert_eq!((t.state, t.diagnose, t.progress, t.title.as_str()), (TaskState::Done, true, Some(0.5), "Diagnose: DVD folder"));
    let r = h.diagnose("dvd", d.path(), Value::Null).await.unwrap();
    assert_eq!((r.summary.as_str(), r.checks[0].status), ("no VIDEO_TS {}", DiagnoseCheckStatus::Fail));
    // A failure, a report with more than 500 checks, and a kind the manifest doesn't have.
    let p = h.diagnose("bad", d.path(), Value::Null).await.unwrap_err();
    assert!(p.status == 502 && p.detail.contains("on purpose"), "{p:?}");
    let p = h.diagnose("big", d.path(), Value::Null).await.unwrap_err();
    assert!(p.status == 502 && p.detail.contains("500"), "{p:?}");
    assert_eq!(h.diagnose("nope", d.path(), Value::Null).await.unwrap_err().status, 404);

    // Cancelled: the module stops, and ends the task as cancelled within 10 seconds.
    let slow = h.start_diagnose("slow", d.path(), Value::Null).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    // A diagnose ends done only with its report.
    let done = TaskPatch { state: Some(TaskPatchState::Done), ..Default::default() };
    assert_eq!(h.client(None).patch_task(&slow, &done).await.unwrap_err().status, 400);
    h.cancel_task(&slow).unwrap();
    let t = h.wait_task(&slow, Duration::from_secs(10)).await.unwrap();
    assert_eq!(t.state, TaskState::Cancelled, "{t:?}");
    assert!(!t.stalled);

    // Quiet for longer than the host waits: failed with WM4060, and a later patch is 409.
    let quiet = h.start_diagnose("quiet", d.path(), Value::Null).await.unwrap();
    let t = h.wait_task(&quiet, Duration::from_secs(10)).await.unwrap();
    assert!(t.state == TaskState::Failed && t.stalled && t.result.as_deref().is_some_and(|r| r.contains("WM4060")), "{t:?}");
    let late = TaskPatch { progress: Some(0.9), ..Default::default() };
    let p = h.client(None).patch_task(&quiet, &late).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (409, "WM4060"));
    let p = h.diagnose("quiet", d.path(), Value::Null).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (504, "WM4060"));
    h.stop().await;
}

// ---- Uploads

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_is_read_only_by_the_module_its_command_got_it_and_only_for_a_while() {
    use witty_host::Durations;
    let (_d, h) = start(json!({}), |o| {
        o.durations =
            Durations { upload_after_answer: Duration::from_secs(200), upload_most: Duration::from_secs(800), ..Durations::default() }
    });
    let sam = 1;
    let bytes: Vec<u8> = (0..300_000_u32).map(|i| (i % 253) as u8).collect();
    let id = h.upload(bytes.clone(), "C:\\Users\\sam/clips/Bóat\u{7}trip.mp4", "video/mp4");
    // Not before a command of the module got it.
    assert_eq!(ask(&h, sam, &format!("upload-{id}")).await.1["code"], "WM4001");
    // The command reads it as it comes, with its sanitised name and its type.
    let a = h.upload_command(people().get(sam), "take", "clips", &id).await.unwrap();
    assert_eq!(serde_json::to_value(&a).unwrap()["message"], "Bóattrip.mp4 video/mp4 300000");
    // And the module may read it after the command answered: the whole, with its length,
    let (status, v) = ask(&h, sam, &format!("upload-{id}")).await;
    assert_eq!(
        (status, v["name"].as_str(), v["type"].as_str(), v["length"].as_u64()),
        (200, Some("Bóattrip.mp4"), Some("video/mp4"), Some(300_000))
    );
    assert_eq!(serde_json::from_value::<Vec<u8>>(v["bytes"].clone()).unwrap(), bytes);
    // or a range of it.
    let v = ask(&h, sam, &format!("upload-{id}~1000~1999")).await.1;
    assert_eq!(
        (v["length"].as_u64(), serde_json::from_value::<Vec<u8>>(v["bytes"].clone()).unwrap()),
        (Some(1000), bytes[1000..2000].to_vec())
    );
    let v = ask(&h, sam, &format!("upload-{id}~299990~x")).await.1;
    assert_eq!(serde_json::from_value::<Vec<u8>>(v["bytes"].clone()).unwrap(), bytes[299_990..].to_vec());
    assert_eq!(ask(&h, sam, &format!("upload-{id}~400000~x")).await.0, 416);
    // The name header, as the module gets it from the host itself.
    let r = h.client(None).read_upload(&id, Default::default()).await.unwrap();
    assert_eq!(r.headers()["witty-upload-name"], "B%C3%B3attrip.mp4");
    assert_eq!(r.headers()["content-type"], "video/mp4");
    // Another module may not, and it looks the same as one that isn't there.
    let other = h.client_as_module("other", &[]);
    assert_eq!(other.upload(&id).await.unwrap_err().code, "WM4001");
    assert_eq!(other.upload(&id).await.unwrap_err().status, 404);
    assert_eq!(h.client(None).upload("upload-nope").await.unwrap_err().code, "WM4001");
    // A while after the command answered, it is gone. (The host's clock is moved on, here and below:
    // waiting for real makes a busy machine fail.)
    h.advance(Duration::from_secs(201));
    assert_eq!(ask(&h, sam, &format!("upload-{id}")).await.1["code"], "WM4001");
    // And never more than its most after it came, however lately a command answered.
    let late = h.upload(b"late".to_vec(), "late.txt", "text/plain");
    h.advance(Duration::from_secs(700));
    h.upload_command(people().get(sam), "take", "clips", &late).await.unwrap();
    assert_eq!(ask(&h, sam, &format!("upload-{late}")).await.0, 200);
    h.advance(Duration::from_secs(101));
    assert_eq!(ask(&h, sam, &format!("upload-{late}")).await.1["code"], "WM4001", "801 s after it came, 101 s after the answer");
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
    for (item, format) in [("9", "cbz"), ("10", "pdf"), ("11", "epub")] {
        let params = h.reader_open(&sam, "read", item).unwrap();
        assert_eq!(witty_schemas::check_reader_params(&params), [], "{params}");
        assert_eq!((params["item"].as_str(), params["format"].as_str(), params["start"].as_f64()), (Some(item), Some(format), Some(0.0)));
        assert!(params["book"]["title"].as_str().unwrap().starts_with("Sample"), "{params}");
    }
    assert_eq!(h.reader_open(&sam, "read", "9").unwrap()["reading"], "ltr");
    assert!(h.reader_open(&sam, "read", "11").unwrap().get("reading").is_none(), "only comics have a way of reading");

    // A comic: five pages drawn by code, each its own address.
    assert_eq!(ok("9", "reader.info", json!({})), json!({"pages": 5}));
    let url = ok("9", "reader.page", json!({"n": 2}))["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:1/api/reader/9/page/2?ticket="), "{url}");
    let (kind, bytes) = h.reader_page("9", 2, ticket(&url)).await.unwrap();
    assert!(kind == "image/svg+xml" && String::from_utf8(bytes).unwrap().contains("<title>Page 3</title>"));
    assert!(h.reader_page("9", 3, ticket(&url)).await.is_err(), "the address is for page 2 only");
    assert_eq!(call(&h, 1, "read", Some("9"), "reader.page", json!({"n": 5})).unwrap_err().code, "WM4001");

    // A PDF: the bytes of a small, valid file.
    let file = ok("10", "reader.file", json!({}));
    assert_eq!(file["size"], 605, "its size");
    let (kind, bytes) = h.reader_file("10", ticket(file["url"].as_str().unwrap())).unwrap();
    assert!(kind == "application/pdf" && bytes.starts_with(b"%PDF-") && bytes.len() == 605 && bytes.ends_with(b"%%EOF\n"));
    assert!(h.reader_file("9", ticket(file["url"].as_str().unwrap())).is_err(), "another item");

    // An EPUB: a spine, a chapter without what runs code, and a search.
    let info = ok("11", "reader.info", json!({}));
    assert_eq!(info["spine"], json!(["text/one.xhtml", "text/two.xhtml"]));
    assert_eq!(info["toc"][1], json!({"title": "The long way home", "href": "text/two.xhtml"}));
    assert!(info["words"].as_array().unwrap().iter().all(|w| w.as_u64().unwrap() > 10), "{info}");
    let url = ok("11", "reader.chapter", json!({"path": "text/one.xhtml"}))["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://127.0.0.1:1/api/reader/11/chapter?path=text%2Fone.xhtml&ticket="), "{url}");
    let (kind, bytes) = h.reader_chapter("11", "text/one.xhtml", ticket(&url)).await.unwrap();
    let html = String::from_utf8(bytes).unwrap();
    assert_eq!(kind, "text/html; charset=utf-8");
    assert!(html.contains("The keeper lit the lantern"), "{html}");
    for gone in ["script", "steal", "onclick", "onload", "iframe", "javascript:", "example.com"] {
        assert!(!html.contains(gone), "{gone} in {html}");
    }
    assert!(h.reader_chapter("11", "text/two.xhtml", ticket(&url)).await.is_err(), "the address is for one chapter");
    assert_eq!(call(&h, 1, "read", Some("11"), "reader.chapter", json!({"path": "../etc/passwd"})).unwrap_err().code, "WM4001");
    let hits = ok("11", "reader.search", json!({"q": "LANTERN"}))["hits"].as_array().unwrap().clone();
    assert_eq!(hits.iter().map(|x| x["chapter"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 0, 0, 1], "{hits:?}");
    assert_eq!(hits[0]["quote"], "lantern");
    assert!(hits[1]["snippet"].as_str().unwrap().contains("lit the lantern at dusk"), "{hits:?}");
    assert!(hits.iter().all(|x| !x["snippet"].as_str().unwrap().contains("margin")), "a style isn't text: {hits:?}");
    assert_eq!(ok("11", "reader.search", json!({"q": "zebra"}))["hits"], json!([]));
    let ran_out = h.reader_url_lasting(BASE, &sam, "11", &Asset::File, Duration::ZERO);
    assert!(h.reader_file("11", ticket(&ran_out)).is_err(), "an address that ran out");

    // Pictures of one format aren't there for another.
    for (item, method, params) in [
        ("10", "reader.page", json!({"n": 0})),
        ("11", "reader.page", json!({"n": 0})),
        ("9", "reader.file", json!({})),
        ("9", "reader.chapter", json!({"path": "a"})),
        ("10", "reader.search", json!({"q": "a"})),
    ] {
        assert_eq!(call(&h, 1, "read", Some(item), method, params).unwrap_err().code, "WM4016", "{item} {method}");
    }

    // The rest: progress and a report.
    ok("11", "reader.progress", json!({"position": 1.5, "total": 2}));
    assert_eq!(h.reader_open(&sam, "read", "11").unwrap()["start"], 1.5, "it starts where the person stopped");
    assert_eq!(h.readers().progress("2", "11"), Some((1.5, 2.0)));
    ok("11", "reader.report", json!({"level": "warn", "message": "a chapter could not be loaded", "detail": {"page": "2"}}));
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
        "reader.progress" => json!({"position": 0, "total": 1}),
        "reader.report" => json!({"level": "info", "message": "a"}),
        _ => json!({}),
    };
    for m in witty_schemas::READER_METHODS {
        // A view that no extends.readers names, however it was opened.
        let e = call(&h, 1, "plain", Some("9"), m, params(m)).unwrap_err();
        assert_eq!((e.status, e.code.as_str()), (403, "WM4015"), "{m} in a view that isn't a reader");
        let e = call(&h, 1, "nope", Some("9"), m, params(m)).unwrap_err();
        assert_eq!(e.code, "WM4015", "{m} in a view the module doesn't have");
        // A reader view that wasn't opened for an item.
        let e = call(&h, 1, "read", None, m, params(m)).unwrap_err();
        assert_eq!(e.code, "WM4015", "{m} with no item");
        // An item the view doesn't read, an item that isn't a book and one that isn't there.
        assert_eq!(call(&h, 1, "read", Some("11"), m, params(m)).unwrap_err().code, "WM4019", "{m} for an EPUB the view doesn't claim");
        assert_eq!(call(&h, 1, "read", Some("6"), m, params(m)).unwrap_err().code, "WM4019", "{m} for an item that isn't a book");
        assert_eq!(call(&h, 1, "read", Some("nope"), m, params(m)).unwrap_err().code, "WM4001", "{m} for no item");
    }
    assert_eq!(h.reader_open(&sam, "plain", "9").unwrap_err().code, "WM4015");
    assert_eq!(h.reader_open(&sam, "read", "11").unwrap_err().code, "WM4019");
    assert!(call(&h, 1, "read", Some("9"), "reader.thing", json!({})).is_err());

    // Not even with a good method and bad parameters.
    for (m, bad) in
        [("reader.page", json!({"n": -1})), ("reader.progress", json!({"position": "a", "total": 1})), ("reader.search", json!({}))]
    {
        assert_eq!(call(&h, 1, "read", Some("9"), m, bad).unwrap_err().status, 400, "{m}");
    }

    // An address made for one book doesn't serve another, however it is asked for.
    let page = h.reader_url_lasting(BASE, &sam, "9", &Asset::Page(0), std::time::Duration::from_secs(60));
    let file = h.reader_url_lasting(BASE, &sam, "10", &Asset::File, std::time::Duration::from_secs(60));
    assert!(h.reader_page("9", 0, ticket(&page)).await.is_ok());
    assert!(h.reader_page("10", 0, ticket(&page)).await.is_err());
    assert!(h.reader_file("10", ticket(&page)).is_err(), "a page's address isn't a file's");
    assert!(h.reader_file("9", ticket(&file)).is_err());
    assert!(h.reader_file("10", ticket(&file)).is_ok());
    assert!(h.reader_file("10", &format!("{}x", ticket(&file))).is_err(), "a ticket that was changed");
    let image = h.image_url(BASE, &sam, "10", "poster", None).unwrap();
    assert!(h.reader_file("10", ticket(&image)).is_err(), "a picture's address isn't a file's");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_belongs_to_one_person_and_book() {
    let (_d, h) = reader_module("reader", &["cbz", "pdf", "epub"], &Readers::default());
    // Where each person stopped is theirs, and a book's.
    call(&h, 1, "read", Some("10"), "reader.progress", json!({"position": 0, "total": 1})).unwrap();
    call(&h, 1, "read", Some("11"), "reader.progress", json!({"position": 1.25, "total": 2})).unwrap();
    call(&h, 2, "read", Some("11"), "reader.progress", json!({"position": 0.5, "total": 2})).unwrap();
    let r = h.readers();
    assert_eq!(
        (r.progress("2", "11"), r.progress("3", "11"), r.progress("4", "11"), r.progress("2", "10")),
        (Some((1.25, 2.0)), Some((0.5, 2.0)), None, Some((0.0, 1.0)))
    );
    let start = |p: usize| h.reader_open(&people()[p], "read", "11").unwrap()["start"].clone();
    assert_eq!((start(1), start(2), start(0)), (json!(1.25), json!(0.5), json!(0.0)));
    h.stop().await;
}

/// The first call of a process started on demand is answered at once, with several hosts starting
/// at the same time on a busy computer and few threads: measuring what a module uses and starting
/// it must never hold up the runtime that answers the calls.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_call_of_a_started_process() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    };
    use witty::HostSockets;
    let stop = Arc::new(AtomicBool::new(false));
    for _ in 0..8 {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut x = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
            }
        });
    }
    // The longest a plain thread was kept waiting: a busy or shared machine stands still by itself.
    let machine = Arc::new(AtomicU64::new(0));
    {
        let (machine, stop) = (machine.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let last = std::time::Instant::now();
                std::thread::sleep(Duration::from_millis(50));
                machine.fetch_max(last.elapsed().as_millis() as u64, Ordering::Relaxed);
            }
        });
    }
    // The longest this runtime went without running a timer.
    let worst = Arc::new(AtomicU64::new(0));
    let ticker = {
        let worst = worst.clone();
        tokio::spawn(async move {
            let mut last = std::time::Instant::now();
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                worst.fetch_max(last.elapsed().as_millis() as u64, Ordering::Relaxed);
                last = std::time::Instant::now();
            }
        })
    };
    for round in 0..2 {
        let mut all = vec![];
        for _ in 0..3 {
            all.push(tokio::spawn(async move {
                // Making the module's folder is the test's own work, so its files don't hold up what is measured.
                let (_d, h) = tokio::task::spawn_blocking(|| start(json!({}), |_| {})).await.unwrap();
                let first = tokio::time::timeout(Duration::from_secs(5), async {
                    let mut s = h.client(None).socket("peer", &[("id", "a")], &[]).await.map_err(|p| p.to_string())?;
                    s.send("settings").await.map_err(|p| p.to_string())?;
                    Ok::<_, String>(s.recv().await)
                })
                .await;
                h.stop().await;
                first
            }));
        }
        for a in all {
            let first = a.await.unwrap();
            assert!(matches!(first, Ok(Ok(Some(_)))), "round {round}: the first call of a started process: {first:?}");
        }
    }
    ticker.abort();
    stop.store(true, Ordering::Relaxed);
    let (worst, machine) = (worst.load(Ordering::Relaxed), machine.load(Ordering::Relaxed));
    assert!(worst < machine + 3000, "the runtime stood still for {worst} ms, a plain thread for {machine} ms");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_hears_who_is_asking_and_whether_they_gave_their_password() {
    let (_dir, h) = start(json!({}), |_| {});
    let everyone = people();
    assert_eq!(ask(&h, 1, "who").await, (200, json!(["kids", false, "signin-2", false])));
    h.set_away(true);
    assert_eq!(ask(&h, 0, "who").await, (200, json!(["adult", true, "signin-1", false])));
    let post = |password: Option<&str>| {
        let mut r = Request::post("/sure").header("x-wms-confirm-code", "123456");
        if let Some(p) = password {
            r = r.header("x-wms-confirm-password", p);
        }
        r.body(Body::empty()).unwrap()
    };
    assert_eq!(h.request(everyone.first(), post(None)).await.unwrap_err().code, "WM4062");
    assert_eq!(h.request(everyone.first(), post(Some("guess"))).await.unwrap_err().code, "WM2011");
    let a = h.request(everyone.first(), post(Some(witty_host::PASSWORD))).await.unwrap();
    let said: Value = serde_json::from_slice(&to_bytes(a.into_body(), 1 << 10).await.unwrap()).unwrap();
    assert_eq!(said, json!([true, false, 1]), "the module never sees the password, and wasn't called before the right one");
    let without = h.request(everyone.first(), post(None)).await.unwrap_err();
    assert_eq!((without.status, without.code.as_str()), (403, "WM4062"), "the module isn't asked without it");
    let wrong = h.request(everyone.first(), post(Some("guess"))).await.unwrap_err();
    assert_eq!((wrong.status, wrong.code.as_str()), (403, "WM2011"));
    // Guesses are counted, and a route that asks for no password tells nothing about one.
    for _ in 0..4 {
        assert_eq!(h.request(everyone.first(), post(Some("guess"))).await.unwrap_err().code, "WM2011");
    }
    let soon = h.request(everyone.first(), post(Some(witty_host::PASSWORD))).await.unwrap_err();
    assert_eq!((soon.status, soon.code.as_str(), soon.retry_after.is_some()), (429, "WM2013", true));
    // The wait ends, and the module was called for nothing in between.
    let mut after = Value::Null;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Ok(a) = h.request(everyone.first(), post(Some(witty_host::PASSWORD))).await {
            after = serde_json::from_slice(&to_bytes(a.into_body(), 1 << 10).await.unwrap()).unwrap();
            break;
        }
    }
    assert_eq!(after, json!([true, false, 2]));
    let r = Request::get("/ask/who").header("x-wms-confirm-password", "guess").body(Body::empty()).unwrap();
    assert_eq!(h.request(everyone.first(), r).await.unwrap().status(), 200);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_is_held_to_its_time_and_answer_limits() {
    let (_dir, h) = start(json!({}), |_| {});
    let everyone = people();
    let get = async |query: &str| {
        let r = Request::get(format!("/slow?{query}")).body(Body::empty()).unwrap();
        match h.request(everyone.first(), r).await {
            Ok(a) => {
                let status = a.status().as_u16();
                (status, to_bytes(a.into_body(), 1 << 20).await.map(|b| b.len()).ok(), String::new())
            }
            Err(p) => (p.status, None, p.code),
        }
    };
    assert_eq!(get("bytes=100").await, (200, Some(100), String::new()));
    assert_eq!(get("bytes=2000").await, (502, None, "WM5014".into()));
    assert_eq!(get("ms=5000").await, (504, None, "WM5013".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_granted_module_reads_the_secret_it_was_given() {
    let (_dir, h) = start(json!({}), |_| {});
    h.set_secret("key", "s3cret").unwrap();
    let (status, v) = ask(&h, 0, "secret").await;
    assert_eq!(status, 200, "{v}");
    assert!(v.to_string().contains("s3cret"), "{v}");
    h.stop().await;
}
