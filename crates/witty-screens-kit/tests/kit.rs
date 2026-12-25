// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The linter, the editor and the conformance runner.

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tower::ServiceExt;
use witty_screens::{
    Stage,
    scene::{RoughMeasure, Theme, View},
};
use witty_screens_kit::{check, conform, draw, editor, lint, unreachable};

fn page(sections: Value) -> Value {
    json!({"id": "demo", "kind": "custom", "title": "Demo", "sections": sections})
}

fn codes(v: &Value, tool: fn(&Path, &str) -> Vec<witty_diag::Diagnostic>) -> Vec<String> {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("page.json"), v.to_string()).unwrap();
    let mut all: Vec<String> = tool(d.path(), "page.json").iter().map(|d| d.code.to_string()).collect();
    all.dedup();
    all
}

#[test]
fn each_mistake_has_its_code() {
    let shelf =
        |id: &str, title: &str| json!({"id": id, "component": "Shelf", "props": {"title": title}, "source": {"type": "recommended"}});
    let text = json!({"id": "t", "component": "Text", "props": {"text": "Hello"}});
    let button = json!({"id": "go", "component": "Button", "props": {"label": "Go", "to": "/"}});
    assert_eq!(codes(&page(json!([text, button])), lint), Vec::<String>::new(), "a good page is fine");
    for (code, sections, tool) in [
        ("SD1100", json!([{"id": "a", "component": "Shelff"}]), check as fn(&Path, &str) -> Vec<witty_diag::Diagnostic>),
        ("SD1010", json!([{"id": "a", "component": "Text", "props": {"text": "x"}, "colour": "red"}]), check),
        ("SD1011", json!([{"id": 5, "component": "Text", "props": {"text": "x"}}]), check),
        ("SD3001", json!([text]), lint),
        ("SD2003", json!([shelf("a", "")]), lint),
        ("SD4002", json!([shelf("a", "Ideas")]), lint),
    ] {
        let found = codes(&page(sections), tool);
        assert!(found.iter().any(|c| c == code), "{code} isn't among {found:?}");
    }
    assert_eq!(codes(&json!({"hello": 1}), check).len(), 1);
    let d = tempfile::tempdir().unwrap();
    assert_eq!(check(d.path(), "gone.json").len(), 1, "a file that isn't there is a problem, not a crash");
    std::fs::write(d.path().join("bad.json"), "{\n  oops").unwrap();
    assert_eq!(check(d.path(), "bad.json")[0].line, 2);
}

#[test]
fn a_page_that_is_too_much_for_a_small_computer_is_found() {
    let many: Vec<Value> = (0..40)
        .map(|i| json!({"id": format!("s{i}"), "component": "Shelf", "props": {"title": "Ideas"}, "source": {"type": "recommended", "limit": 40}}))
        .collect();
    let found = codes(&page(json!(many)), lint);
    assert!(found.iter().any(|c| c.starts_with("SD40")), "{found:?}");
}

async fn ask(r: &Router, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let r = r.clone().oneshot(
        Request::builder().method(method).uri(path).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap(),
    );
    let r = r.await.unwrap();
    let status = r.status();
    let body = r.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

#[tokio::test]
async fn the_editor_draws_and_saves_and_never_writes_over_anothers_change() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("page.json");
    let first = page(json!([{"id": "go", "component": "Button", "props": {"label": "Go <b>", "to": "/"}}])).to_string();
    std::fs::write(&file, &first).unwrap();
    let r = editor::routes(d.path(), "page.json");
    let (status, opened) = ask(&r, "GET", "/api/open", Value::Null).await;
    assert_eq!((status, opened["text"].as_str()), (StatusCode::OK, Some(first.as_str())));
    for frame in ["phone", "tablet", "tv", "desktop"] {
        let (status, drawn) = ask(
            &r,
            "POST",
            "/api/draw",
            json!({"text": first, "page": "demo", "frame": frame, "options": {}, "scroll": 0, "rows": {}, "largeText": true, "rightToLeft": true, "boldText": true, "highContrast": true, "reduceMotion": true}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{drawn}");
        let svg = drawn["svg"].as_str().unwrap();
        assert!(!svg.contains("<b>") && svg.contains("&lt;b&gt;"), "text is never markup");
        assert_eq!(drawn["stops"].as_array().unwrap().len(), 1);
    }
    let (status, _) = ask(&r, "PUT", "/api/file", json!({"text": "{", "was": first})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    std::fs::write(&file, "{\"theirs\": 1}").unwrap();
    let (status, _) = ask(&r, "PUT", "/api/file", json!({"text": first, "was": first})).await;
    assert_eq!((status, std::fs::read_to_string(&file).unwrap().as_str()), (StatusCode::CONFLICT, "{\"theirs\": 1}"));
    let (status, _) = ask(&r, "PUT", "/api/file", json!({"text": first, "was": "{\"theirs\": 1}"})).await;
    assert_eq!(status, StatusCode::OK);
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, serde_json::from_str::<Value>(&first).unwrap());
}

#[tokio::test]
async fn only_the_browser_with_the_key_gets_in() {
    let d = tempfile::tempdir().unwrap();
    let s = editor::serve(d.path(), "page.json", 0).await.unwrap();
    let (host, key) = s.url.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let say = async |text: String| {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut c = tokio::net::TcpStream::connect(host).await.unwrap();
        c.write_all(text.as_bytes()).await.unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).await.unwrap();
        out
    };
    let get = |path: &str, named: &str, more: &str| format!("GET /{path} HTTP/1.1\r\nHost: {named}\r\nConnection: close\r\n{more}\r\n");
    assert!(say(get("api/open", host, "")).await.starts_with("HTTP/1.1 401"));
    assert!(say(get(key, "evil.example", "")).await.starts_with("HTTP/1.1 421"));
    let first = say(get(key, host, "")).await;
    let cookie = first.lines().find_map(|l| l.strip_prefix("set-cookie: ")).unwrap().split(';').next().unwrap().to_owned();
    let cookie = format!("Cookie: {cookie}\r\n");
    assert!(say(get("api/open", host, &cookie)).await.starts_with("HTTP/1.1 200"));
    let write = |origin: &str| {
        format!(
            "PUT /api/file HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{cookie}Origin: {origin}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        )
    };
    assert!(say(write("http://evil.example")).await.starts_with("HTTP/1.1 401"), "another site can't save");
}

#[test]
fn conformance_notices_a_renderer_that_drifts() {
    let golden = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9"));
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir(d.path().join("cases")).unwrap();
    std::fs::copy(golden.join("cases/home-phone.json"), d.path().join("cases/home-phone.json")).unwrap();
    std::fs::copy(golden.join("scenes.json"), d.path().join("scenes.json")).unwrap();
    assert!(conform::run(d.path(), false).unwrap()[0].problems.is_empty());
    let mut case: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("cases/home-phone.json")).unwrap()).unwrap();
    let layouts = d.path().join("layouts");
    std::fs::create_dir(&layouts).unwrap();
    let write = |v: &Value| std::fs::write(layouts.join("home-phone.json"), v.to_string()).unwrap();
    write(&case["expected"]["layout"]);
    assert!(conform::compare(d.path(), &layouts).unwrap()[0].problems.is_empty(), "the same layout passes");
    case["expected"]["layout"]["drift"] = json!(1);
    write(&case["expected"]["layout"]);
    assert_eq!(conform::compare(d.path(), &layouts).unwrap()[0].problems.len(), 1);
}

#[test]
fn the_screens_file_is_the_one_the_module_names() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(witty_screens_kit::cli::screens_file(d.path()), "screens.json");
    std::fs::write(d.path().join("witty.json"), r#"{"ui": {"documents": ["ui/pages.json"]}}"#).unwrap();
    assert_eq!(witty_screens_kit::cli::screens_file(d.path()), "ui/pages.json");
}

#[test]
fn a_module_view_needs_sections_for_apps_without_web_views() {
    let module = |children: Value| {
        json!({"sdui": witty_screens::VERSION, "module": "madeup", "pages": [{"id": "madeup-shelf", "kind": "library", "title": "Shelf", "match": {"libraryKind": "photos"},
            "sections": [{"id": "v", "component": "NativeView", "props": {"view": "madeup.timeline"}, "children": children}]}]})
        .to_string()
    };
    let views = || witty_screens_kit::Declared { views: vec![("timeline".to_owned(), "Timeline".to_owned())], ..Default::default() };
    let lint = |text: String| {
        let (file, found) = witty_screens_kit::read("screens.json", &text, views());
        assert!(found.is_empty(), "{found:?}");
        witty_screens_kit::lint_file(&file.unwrap(), None).iter().map(|d| d.code.to_string()).collect::<Vec<_>>()
    };
    assert!(lint(module(json!([]))).iter().any(|c| c == "SD3007"));
    let grid = json!([{"id": "g", "component": "Grid", "source": {"type": "browse"}}]);
    assert!(!lint(module(grid)).iter().any(|c| c == "SD3007"));
    let (_, found) = witty_screens_kit::read("screens.json", &module(json!([])), Default::default());
    assert!(!found.is_empty(), "a view the module's manifest doesn't declare is refused");
}

/// A screens file a server would refuse for its size is refused here first, and one that just fits isn't.
#[test]
fn a_screens_file_has_a_largest_size() {
    let module = json!({"sdui": witty_screens::VERSION, "module": "madeup"}).to_string();
    let most = witty_screens::limits::MODULE_BYTES;
    let fits = format!("{module}{}", " ".repeat(most - module.len()));
    let (file, _) = witty_screens_kit::read("screens.json", &fits, Default::default());
    assert!(file.is_some());
    let (file, found) = witty_screens_kit::read("screens.json", &format!("{fits} "), Default::default());
    assert!(file.is_none());
    assert_eq!(found.iter().map(|d| d.code.to_string()).collect::<Vec<_>>(), ["SD1020"]);
}

#[test]
fn a_renderer_lays_its_frame_out_as_the_golden_frames_say() {
    let golden = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9"));
    let known: Value = serde_json::from_str(&std::fs::read_to_string(golden.join("frames.json")).unwrap()).unwrap();
    let d = tempfile::tempdir().unwrap();
    for (id, frame) in known.as_object().unwrap() {
        std::fs::write(d.path().join(format!("{id}.frame.json")), frame["layout"].to_string()).unwrap();
    }
    let frames = |dir: &Path| -> Vec<usize> {
        conform::compare(&golden, dir).unwrap().into_iter().filter(|o| o.id.starts_with("frame ")).map(|o| o.problems.len()).collect()
    };
    let all = frames(d.path());
    assert_eq!(all.len(), known.as_object().unwrap().len());
    assert!(all.iter().all(|n| *n == 0), "the same layouts pass");
    let mut drifted = known["lumen-phone-more"]["layout"].clone();
    drifted["entries"][5]["group"] = json!("nav");
    std::fs::write(d.path().join("lumen-phone-more.frame.json"), drifted.to_string()).unwrap();
    assert_eq!(frames(d.path()).iter().sum::<usize>(), 1, "an entry in the bar that belongs under More is found");
}

#[test]
fn a_remote_reaches_every_button_modules_add_to_a_title() {
    let cases = conform::cases(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/sdui/9")).unwrap();
    let case = cases.iter().find(|c| c.id == "detail-module-actions-tv").unwrap();
    let doc = case.expected.document.as_ref().unwrap();
    let window = draw::frame("tv").unwrap().window();
    let stage = Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure);
    let view = View::default();
    let scene = stage.scene(&view, &mut RoughMeasure);
    let header = scene.stops.iter().find(|s| s.part == "discs:settings").unwrap().node;
    let buttons = scene.stops.iter().filter(|s| s.node == header).count();
    assert_eq!(buttons, 16, "four of the page and twelve of modules");
    let lost: Vec<_> = unreachable(&scene, &view).into_iter().map(|i| (scene.stops[i].node, scene.stops[i].part)).collect();
    assert!(lost.is_empty(), "no press leads to {lost:?}");
}

/// A world's settings and pictures are in the module's other files.
#[test]
fn a_world_names_settings_and_pictures_that_are_there() {
    let docs = include_str!("../../../docs/screens/README.md");
    let text = docs.split_once("```json world\n").and_then(|(_, rest)| rest.split_once("```")).unwrap().0;
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    let dir = std::env::temp_dir().join(format!("witty-kit-world-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("art")).unwrap();
    std::fs::write(dir.join("art/night.webp"), "a picture").unwrap();
    let declared = || witty_screens_kit::Declared {
        settings: [("mine".to_owned(), true), ("everyones".to_owned(), false)].into(),
        dir: Some(dir.clone()),
        ..Default::default()
    };
    let mut said = |setting: &str, picture: &str| {
        v["worlds"][0]["accentSetting"] = setting.into();
        v["worlds"][0]["themes"][0]["background"] = serde_json::json!({"kind": "picture", "picture": picture});
        let (_, found) = witty_screens_kit::read("screens.json", &v.to_string(), declared());
        found.into_iter().map(|d| d.pointer).collect::<Vec<_>>()
    };
    assert_eq!(said("mine", "art/night.webp"), [""; 0]);
    assert_eq!(said("worldAccent", "art/night.webp"), [""; 0], "a row of the screens file is one too");
    assert_eq!(said("everyones", "art/day.webp"), ["/worlds/0/accentSetting", "/worlds/0/themes/0/background/picture"]);
    assert_eq!(said("gone", "art/night.webp"), ["/worlds/0/accentSetting"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
