// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A book's own letters, from a module that takes books apart: the fonts its chapter names are fetched from it.

use axum::response::IntoResponse;
use std::{collections::BTreeMap, path::Path};
use witty::{
    Module,
    web::{Json, Path as At, Query, Response, Router, get, header},
};
use witty_app::{App, BookStyle, Letters, Look, Setup};
use witty_screens::scene::{Family, Paint, RoughMeasure};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    async fn info() -> Json<serde_json::Value> {
        Json(serde_json::json!({"spine": ["a.xhtml", "cover.xhtml", "end.xhtml"], "toc": [], "words": [3, 0, 1]}))
    }
    async fn chapter(At(item): At<String>, Query(q): Query<BTreeMap<String, String>>) -> Response {
        let _ = item;
        let of = |kind: &'static str, bytes: Vec<u8>| ([(header::CONTENT_TYPE, kind)], bytes).into_response();
        match q.get("path").map(String::as_str) {
            Some("a.xhtml") => of(
                "text/html; charset=utf-8",
                b"<style>@font-face{font-family:Own;src:url(wkres:fonts/own%20letters.ttf)}\
                  @font-face{font-family:Lost;src:url(wkres:gone.ttf)}:host{font-family:Own}.l{font-family:Lost}</style>\
                  <p>Lantern</p><p class=l>House</p>\
                  <img alt=Map src='wkres:art/a%20map.gif'><img src='wkres:a.xhtml'>"
                    .to_vec(),
            ),
            Some("cover.xhtml") => of("text/html; charset=utf-8", b"<img alt=Cover src='wkres:art/a%20map.gif'>".to_vec()),
            Some("end.xhtml") => of("text/html; charset=utf-8", b"<p>End.</p>".to_vec()),
            Some("art/a map.gif") => of("image/gif", b"GIF89a\x3c\0\x1e\0\0\0\0".to_vec()),
            Some("fonts/own letters.ttf") => of("font/ttf", witty_screens_assets::MONO.to_vec()),
            _ => axum::http::StatusCode::NOT_FOUND.into_response(),
        }
    }
    let routes = Router::new().route("/reader/{item}/info", get(info)).route("/reader/{item}/chapter", get(chapter));
    let _ = Module::new().routes(routes).run().await;
}

fn app(dir: &Path, data: &Path) -> App {
    let op = |id: &str, path: &str, query: &str| {
        format!(
            r#""{path}":{{"get":{{"operationId":"{id}","x-witty-auth":"host","parameters":[{query}{{"name":"item","in":"path","required":true,"schema":{{"type":"string"}}}}],"responses":{{"200":{{"description":"x"}}}}}}}}"#
        )
    };
    let path = r#"{"name":"path","in":"query","schema":{"type":"string"}},"#;
    let n = r#"{"name":"n","in":"path","required":true,"schema":{"type":"integer"}},"#;
    let q = r#"{"name":"q","in":"query","schema":{"type":"string"}},"#;
    let paths = [
        op("readerInfo", "/reader/{item}/info", ""),
        op("readerPage", "/reader/{item}/pages/{n}", n),
        op("readerChapter", "/reader/{item}/chapter", path),
        op("readerSearch", "/reader/{item}/search", q),
    ]
    .join(",");
    let routes = format!(r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{{paths}}}}}"#);
    let mut m = serde_json::json!({"id":"books","name":"Books","version":"1.0.0-alpha","publisher":"someone","license":"MIT",
        "status":"stable","api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},"views":{"read":{"root":"web","fallback":false}},
        "declares":{"mediaKinds":[{"id":"book","label":"Book"}]},
        "extends":{"readers":[{"formats":["epub"],"view":"read","book":true}]}});
    std::fs::create_dir_all(dir.join("web")).unwrap();
    std::fs::write(dir.join("web/index.html"), "<!doctype html>").unwrap();
    std::fs::write(dir.join("witty.json"), m.to_string()).unwrap();
    std::fs::write(dir.join("api.json"), routes).unwrap();
    let c = witty_manifest::check(dir, None);
    assert!(c.found.is_empty(), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
    // The app finds the files by their ending itself.
    m["extends"]["scan"] = serde_json::json!({"libraryKinds":["books"],"extensions":[".epub"],"identify":false,"describe":false});
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let child: Vec<String> = [&exe, "--exact", "child", "--nocapture"].map(Into::into).into();
    let commands = BTreeMap::from([("main".to_owned(), child)]);
    let setup = Setup::with(dir.to_owned(), serde_json::from_value(m).unwrap(), c.routes, commands, BTreeMap::new(), Some(data.to_owned()));
    App::start(setup.unwrap()).unwrap()
}

/// An app reads a book on whichever thread is free. Checked where it is compiled: it never runs.
#[allow(dead_code, reason = "it only has to compile")]
fn a_book_is_read_on_any_thread(place: &witty_app::Place, book: &witty_app::Book) {
    fn any(_: impl Future + Send) {}
    any(place.book());
    any(book.go(0.5));
    any(book.turn(witty_app::Turn::Next));
    any(book.follow("a.xhtml"));
    any(book.search("words"));
    any(book.toggle_bookmark());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_that_brings_fonts_can_be_read_in_them() {
    let t = tempfile::tempdir().unwrap();
    let a = app(&t.path().join("module"), &t.path().join("data"));
    let file = t.path().join("one.epub");
    std::fs::write(&file, "not read by this module").unwrap();
    let look = Look { width: 600.0, height: 800.0, text_scale: 1.0, ..Look::default() };
    let route = a.open(&file).await.unwrap();
    let book = a.visit(&route, &look).await.unwrap().book().await.unwrap().expect("drawn by the app");
    assert!(book.own_letters());
    let set = |letters| {
        let look = Look { books: BookStyle { letters, ..BookStyle::default() }, ..look.clone() };
        book.draw(&look, &mut RoughMeasure, |scene| {
            let words = scene.pieces.iter().filter_map(|p| match &p.paint {
                Paint::Text { text, style, .. } => Some((text.to_string(), style.family)),
                _ => None,
            });
            words.collect::<Vec<_>>()
        })
    };
    let own = set(Letters::Own);
    assert!(matches!(own[0].1, Family::Book(_)), "{own:?}");
    assert_eq!(own[1], ("House".into(), Family::Serif), "a font that isn't there leaves the usual letters");
    assert_eq!(set(Letters::Serif)[0], ("Lantern".into(), Family::Serif));

    // Its pictures come from the book too, in their own size, and nothing but a picture is given as one.
    let pictures: Vec<(String, f32, f32)> = book.draw(&look, &mut RoughMeasure, |scene| {
        let of = |p: &witty_screens::scene::Piece| match &p.paint {
            Paint::Picture { url, .. } => Some((url.to_string(), p.rect.w, p.rect.h)),
            _ => None,
        };
        scene.pieces.iter().filter_map(of).collect()
    });
    assert_eq!((pictures[0].1, pictures[0].2), (60.0, 30.0), "{pictures:?}");
    let get = async |url: &str| a.get(url, &Default::default()).await.map(|r| r.headers()["content-type"].clone());
    assert_eq!(get(&pictures[0].0).await.unwrap(), "image/gif");
    assert!(get(&pictures[1].0).await.is_err(), "a chapter is no picture");

    // The middle of a chapter that is one picture is still in that chapter.
    book.go(1.7).await.unwrap();
    assert_eq!(book.place(), (1.0, 3));
    a.stop().await;
}
