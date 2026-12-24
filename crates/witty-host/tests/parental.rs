// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The host refuses what a parental switch guards before the module is asked: nothing here starts a
//! process. Sam (`2`) has the module's first switch off, and the administrator (`1`) none.

use serde_json::json;
use std::collections::BTreeMap;
use witty_api::module::{CommandRequest, SourceRequest};
use witty_host::{Options, SocketWanted, WittyHost, people};
use witty_manifest::parental::Part;

fn host() -> (tempfile::TempDir, WittyHost) {
    let d = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": "tv", "name": "TV", "version": "1.0.0", "api": "7",
        "declares": {"parental": [{"id": "dvr", "label": "Recording"}]},
        "processes": {"main": {"run": "native"}},
        "routes": "api.json",
        "views": {"record": {"root": "r", "parental": "dvr"}, "watch": {"root": "w"}}
    });
    let routes = json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1.0.0"}, "paths": {
        "/rec": {"get": {"operationId": "recordings", "x-witty-auth": "user", "x-witty-parental": "dvr", "responses": {"204": {}}}},
        "/live": {"get": {"operationId": "live", "x-witty-auth": "user", "x-witty-socket": true, "responses": {"101": {}}}},
        "/tape": {"get": {"operationId": "tape", "x-witty-auth": "user", "x-witty-parental": "dvr", "x-witty-socket": true, "responses": {"101": {}}}},
        "/rule": {"get": {"operationId": "rule", "x-witty-auth": "admin", "x-witty-socket": true, "responses": {"101": {}}}}
    }});
    std::fs::write(
        d.path().join("screens.json"),
        r#"{"sources":[{"type":"tv.recordings","parental":"dvr"}],"commands":[{"op":"tv:record","parental":"dvr"}]}"#,
    )
    .unwrap();
    let manifest = serde_json::from_value(manifest).unwrap();
    let routes = witty_doc::Doc::load(&routes.to_string()).unwrap();
    let h = WittyHost::start(Options::new(d.path(), manifest, Some(routes), BTreeMap::new())).unwrap();
    (d, h)
}

fn wanted(view: &str) -> SocketWanted {
    SocketWanted { view: view.into(), operation: "live".into(), path: BTreeMap::new(), query: BTreeMap::new() }
}

#[tokio::test]
async fn a_route_answers_403_and_a_source_and_command_are_not_there() {
    let (_d, h) = host();
    let sam = people()[1].clone();
    let r = axum::http::Request::get("/rec").body(axum::body::Body::empty()).unwrap();
    assert_eq!(h.request(Some(&sam), r).await.unwrap_err().code, "WM2012");
    let ask = SourceRequest { params: BTreeMap::new(), cursor: None, limit: None };
    let off = h.source(Some(&sam), "recordings", &ask).await.unwrap_err();
    assert_eq!(off.code, "WM3001");
    let off = h.command(Some(&sam), "record", &CommandRequest::default()).await.unwrap_err();
    assert_eq!((off.status, off.code.as_str()), (404, "WM4001"));
}

#[tokio::test]
async fn an_address_is_checked_when_it_is_signed_and_when_it_is_used() {
    let (_d, h) = host();
    let (admin, sam) = (people()[0].clone(), people()[1].clone());
    assert!(h.socket_url("http://127.0.0.1:1", &sam, &wanted("record")).is_err());
    assert!(h.socket_url("http://127.0.0.1:1", &sam, &wanted("watch")).is_ok());
    // Signed while it was on, used after it was turned off.
    let url = h.socket_url("http://127.0.0.1:1", &admin, &wanted("record")).unwrap();
    let ticket = url.split_once("ticket=").unwrap().1.to_owned();
    h.change_limits(&admin.id, |p| p.limits = vec!["tv.dvr".into()]).unwrap();
    assert!(h.open_socket(&ticket, "live", None).await.is_err());
    // The same for someone who signed in before the change.
    assert!(h.hidden(Some(&admin), Part::View, "record"));
}

#[tokio::test]
async fn a_socket_with_no_view_is_refused_by_the_routes_switch_and_permission() {
    let (_d, h) = host();
    let sam = people()[1].clone();
    let ask = |operation: &str| SocketWanted { operation: operation.into(), ..wanted("") };
    assert_eq!(h.socket_for(&sam, &ask("tape")).await.unwrap_err().code, "WM2012");
    assert_eq!(h.socket_for(&sam, &ask("rule")).await.unwrap_err().code, "WM2007");
}

#[tokio::test]
async fn lists_leave_it_out_and_a_call_with_no_person_is_not_guarded() {
    let (_d, h) = host();
    let sam = people()[1].clone();
    assert_eq!(h.manifest_for(&sam).views.keys().collect::<Vec<_>>(), ["watch"]);
    assert!(!h.hidden(None, Part::View, "record"));
    let stranger = witty_api::module::Person { id: "nobody".into(), ..Default::default() };
    assert!(h.hidden(Some(&stranger), Part::View, "record"), "someone the host doesn't know has it off");
}

#[tokio::test]
async fn what_is_open_ends_when_its_switch_goes_off() {
    use axum::body::Body;
    let pending = || Body::from_stream(futures_util::stream::pending::<Result<Vec<u8>, std::io::Error>>());
    let (on, turn) = tokio::sync::oneshot::channel::<()>();
    let body = witty_hostkit::routes::cut(pending(), Box::pin(async move { drop(turn.await) }));
    let read = tokio::spawn(axum::body::to_bytes(body, 1024));
    drop(on);
    assert!(read.await.unwrap().is_err(), "a stream that is on its way stops");
}

#[tokio::test]
async fn what_is_for_games_is_refused_to_someone_with_games_off() {
    let d = tempfile::tempdir().unwrap();
    let manifest = serde_json::from_value(json!({
        "id": "pc", "name": "PC", "version": "1.0.0", "api": "7",
        "processes": {"main": {"run": "native"}},
        "views": {"pad": {"root": "p"}},
        "extends": {
            "players": [{"mediaKinds": ["game"], "kinds": ["games"], "view": "pad"}],
            "menus": [{"id": "pads", "label": "Pads", "menu": "account", "kinds": ["game"], "run": {"view": "pad"}}]
        }
    }))
    .unwrap();
    let h = WittyHost::start(Options::new(d.path(), manifest, None, BTreeMap::new())).unwrap();
    let (admin, robin) = (people()[0].clone(), people()[2].clone());
    assert!(h.may_open(&admin, "pad").is_ok());
    assert!(h.may_open(&robin, "pad").is_err());
    assert!(h.manifest_for(&robin).extends.menus.is_empty() && h.manifest_for(&robin).extends.players.is_empty());
}
