// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a TV module needs of the Host API: item details, transcoding, tickets, parental checks,
//! held libraries, play sessions, the audit trail and the contract of a shared feature.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use witty::{
    Cx, Module, Problem,
    host::{
        AllowedRequest, AuditEntry, Encoder, EncoderApi, GetItemParams, HistoryPut, ItemPage, ItemPatch, ItemReaction, LibraryEntry,
        LibraryNew, LibraryRename, ListAuditParams, ListFacetsParams, ListItemsParams, PlayChange, PlayStart, ReadItemFileParams,
        ReadScanFileParams, SettingsPut, StorePut, TaskNew, TaskPatch, TaskPatchState, TicketRequest, TranscodeRequest, VersionReport,
    },
    web::{HeaderMap, IntoResponse, Response, Router, StatusCode, get, header},
};
use witty_host::{Options, TaskState, WittyHost, people};
use witty_hostkit::process::State as ProcessState;

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty::env::PROCESS).is_err() {
        return;
    }
    /// A route that streams, honours Range and says who the ticket acts for.
    async fn hls(cx: Cx, headers: HeaderMap) -> Response {
        let all = b"0123456789";
        let who = cx.person().map_or("nobody".to_owned(), |p| p.name.clone());
        let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes="));
        let Some((from, to)) = range.and_then(|r| r.split_once('-')) else {
            let process = std::env::var(witty::env::PROCESS).unwrap_or_default();
            return ([("x-who", who), ("x-process", process)], all.to_vec()).into_response();
        };
        let (from, to): (usize, usize) = (from.parse().unwrap_or(0), to.parse().unwrap_or(9));
        (StatusCode::PARTIAL_CONTENT, [("content-range", format!("bytes {from}-{to}/10")), ("x-who", who)], all[from..=to].to_vec())
            .into_response()
    }
    let m = Module::new()
        .routes(Router::new().route("/hls/{name}", get(hls)).route("/other", get(hls)))
        .feature("example.echo", "echo", |_, v| async move {
            if v["text"] == "bad" {
                return Ok(json!({"nope": 1}));
            }
            let text = v["text"].as_str().unwrap_or_default().to_owned();
            Ok::<_, Problem>(json!({"text": text, "length": text.len()}))
        })
        .identify(|cx: Cx, f| async move {
            // Reads the first four bytes of the file it is asked about, and names it by them. The hashes it
            // was sent are the group, and a movie has its poster beside it.
            let group = f.hashes.as_ref().map(|h| serde_json::to_string(h).unwrap_or_default());
            let artwork =
                f.path.ends_with(".movie").then(|| witty::module::Artwork { poster: Some("cover.png".into()), ..Default::default() });
            let q = ReadScanFileParams { library: f.library, path: f.path, range: "bytes=0-3".into() };
            let part = cx.host().read_scan_file(&q, HeaderMap::new()).await?;
            let bytes = to_bytes(part.into_body(), 16).await.unwrap_or_default();
            let title = Some(String::from_utf8_lossy(&bytes).into_owned());
            Ok(witty::module::Identified { claim: true, title, group, artwork, ..Default::default() })
        })
        .scan_identify_batch(|_, b: witty::module::IdentifyBatch| async move {
            // Names each file by its path, and says in the group the folder, how many files came in the call
            // and the hashes it was sent. A library named short or long answers one result too few or too many.
            let (folder, count) = (b.folder.clone(), b.files.len());
            let mut results: Vec<witty::module::Identified> = b
                .files
                .iter()
                .map(|f| {
                    let hashes = f.hashes.as_ref().map(|h| serde_json::to_string(h).unwrap_or_default()).unwrap_or_default();
                    witty::module::Identified {
                        claim: true,
                        title: Some(f.path.clone()),
                        group: Some(format!("{folder}|{count}|{hashes}")),
                        ..Default::default()
                    }
                })
                .collect();
            match b.library.as_str() {
                "short" => drop(results.pop()),
                "long" => results.push(Default::default()),
                _ => {}
            }
            Ok(witty::module::IdentifiedBatch { results })
        })
        .doctor(|cx: Cx| async move {
            use witty::module::{DoctorAnswer, DoctorCheck, DoctorCheckStatus as S};
            let mode = cx.host().get_store("doctor").await.ok().and_then(|v| v.value.as_str().map(str::to_owned)).unwrap_or_default();
            let check = |i: usize, status| DoctorCheck { id: format!("c{i}"), title: format!("Check {i}"), status, ..Default::default() };
            match mode.as_str() {
                "slow" => {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    Ok(DoctorAnswer::default())
                }
                "many" => Ok(DoctorAnswer { checks: (0..33).map(|i| check(i, S::Pass)).collect() }),
                "most" => Ok(DoctorAnswer { checks: (0..32).map(|i| check(i, S::Pass)).collect() }),
                "broken" => Err(Problem::new(500, "WM3004", "Something went wrong", "the disc reader isn't there")),
                _ => Ok(DoctorAnswer {
                    checks: vec![
                        check(1, S::Pass),
                        DoctorCheck {
                            id: "keys".into(),
                            title: "The key database".into(),
                            status: S::Warn,
                            detail: Some("It is a year old.".into()),
                            fix: Some("Update it.".into()),
                        },
                    ],
                }),
            }
        })
        .event("session.stopped", |cx: Cx, e| async move {
            cx.host().put_store("stopped", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("transcode.ended", |cx: Cx, e| async move {
            cx.host().put_store("ended", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("example.weather.rain-started", |cx: Cx, e| async move {
            // Asks the feature that the event is about, and keeps both.
            let forecast = cx.host().call_feature("example.weather", "forecast", &json!({"city": "Sampleton"})).await?;
            cx.host()
                .put_store("weather", &Default::default(), &StorePut { value: json!({"event": e.data, "forecast": forecast}) })
                .await
                .map(drop)
        })
        .event("example.echo.echoed", |cx: Cx, e| async move {
            cx.host().put_store("echoed", &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("activity.changed", |cx: Cx, e| async move {
            let key = format!("activity-{}", e.data["playing"]);
            cx.host().put_store(&key, &Default::default(), &StorePut { value: e.data }).await.map(drop)
        })
        .event("item.reaction.changed", |_, _| async { Ok(()) })
        .event("library.scan.started", |_, _| async { Ok(()) })
        .event("library.scan.progress", |_, _| async { Ok(()) })
        .event("library.scan.finished", |_, _| async { Ok(()) })
        .event("task.cancelled", |cx: Cx, e| async move {
            // It must still end the task.
            let end = TaskPatch { state: Some(TaskPatchState::Failed), result: Some("cancelled".into()), ..Default::default() };
            cx.host().patch_task(e.data["id"].as_str().unwrap_or_default(), &end).await
        })
        .event("wake.due", |cx: Cx, e| async move {
            let key = format!("woke-{}", e.data["key"].as_str().unwrap_or_default());
            let process = std::env::var(witty::env::PROCESS).unwrap_or_default();
            cx.host().put_store(&key, &Default::default(), &StorePut { value: json!({"data": e.data, "process": process}) }).await.map(drop)
        });
    let _ = m.run().await;
}

fn start(permissions: &[Value], more: Value, change: impl FnOnce(&mut Options)) -> (tempfile::TempDir, WittyHost) {
    let dir = tempfile::tempdir().unwrap();
    let op = |id: &str, auth: &str, params: &str| {
        format!(r#"{{"operationId":"{id}","x-witty-auth":"{auth}",{params}"responses":{{"200":{{"description":"x"}}}}}}"#)
    };
    let name = r#""parameters":[{"name":"name","in":"path","required":true,"schema":{"type":"string"}}],"#;
    let routes = format!(
        r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/hls/{{name}}":{{"get":{}}},"/feed":{{"get":{}}},"/other":{{"get":{}}}}}}}"#,
        op("hls", "ticket", name),
        // For the host's own reads: never mounted for a person or a ticket.
        op("feed", "host", ""),
        // With a java process, /other is answered by it.
        op("other", "ticket", if more["processes"].get("java").is_some() { r#""x-witty-process":"java","# } else { "" })
    );
    let mut m = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
        "api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"100MB","cpu":1}}},
        "permissions": permissions,
        "provides":[{"name":"example.echo","version":"1.0.0","contract":"echo.json"}],
        "events":{"subscribe":["session.stopped","transcode.ended","wake.due","activity.changed"]}});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let settings = json!({"type":"object","properties":{"dvrFolder":{"type":"string","format":"folder","x-witty-access":"write","default":""},
        "photos":{"type":"string","format":"folder"},"nickname":{"type":"string","default":""}}});
    for (name, text) in [
        ("witty.json", m.to_string()),
        ("api.json", routes),
        ("echo.json", witty_schemas::EXAMPLE_FEATURE.to_owned()),
        ("settings.json", settings.to_string()),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    std::fs::create_dir_all(dir.path().join("data-in")).unwrap();
    let c = witty_manifest::check(dir.path(), None);
    // A switch the module only checks itself guards nothing the check can see.
    assert!(c.found.iter().all(|f| f.code == "WM1096"), "{}", c.found.iter().map(ToString::to_string).collect::<String>());
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let child: Vec<String> = [&exe, "--exact", "child", "--nocapture"].map(Into::into).into();
    let commands = BTreeMap::from([("main".to_owned(), child.clone()), ("java".to_owned(), child)]);
    let mut o = Options::new(dir.path(), c.manifest.unwrap(), c.routes, commands);
    change(&mut o);
    (dir, WittyHost::start(o).unwrap())
}

fn permission(c: &str) -> Value {
    json!({"capability": c, "why": "The test needs it."})
}

const ALL: [&str; 13] = [
    "jobs",
    "library.read",
    "media.read",
    "library.write",
    "history.read",
    "history.write",
    "transcode",
    "sessions",
    "audit",
    "data",
    "store",
    "features.provide",
    "features.use",
];

fn everything() -> Vec<Value> {
    let mut all: Vec<Value> = ALL.map(permission).into();
    all.push(json!({"capability": "network", "why": "Takes in streams.", "hosts": ["tv.example.com", "*.cdn.example.net"]}));
    all.push(permission("network.listen.lan"));
    all
}

fn with_files() -> Vec<Value> {
    let mut all = everything();
    all.extend([permission("files.write"), permission("files.read")]);
    all
}

fn caps(list: &[&str]) -> Vec<String> {
    list.iter().map(|c| (*c).to_owned()).collect()
}

/// What a refused call came to: its status and code.
fn refused<T: std::fmt::Debug>(r: Result<T, Problem>) -> (u16, String) {
    let p = r.expect_err("it should have been refused");
    (p.status, p.code)
}

fn tr(v: Value) -> TranscodeRequest {
    let mut v = v;
    v.as_object_mut().unwrap().entry("profile").or_insert(json!("auto"));
    serde_json::from_value(v).unwrap()
}

fn sam() -> witty::module::Person {
    people()[1].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn items_carry_details_and_what_a_person_watched() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let plain = c.get_item("2", &GetItemParams::default()).await.unwrap();
    assert!(plain.detail.is_none() && plain.watched.is_empty(), "details and history are only given when asked for");
    let all = c.list_items(&ListItemsParams { detail: Some(true), ..Default::default() }).await.unwrap();
    assert!(all.items.iter().all(|i| i.detail.is_some()));
    let film = c.get_item("2", &GetItemParams { detail: Some(true), watched_by: Some("2".into()) }).await.unwrap();
    let d = film.detail.unwrap();
    assert_eq!((d.min_age, d.certificate.as_deref(), d.show.is_none()), (Some(12), Some("PG-13"), true));
    assert_eq!(d.collections[0].id, "collection-0");
    assert_eq!(d.providers["sample-db"], "2");
    assert_eq!((d.brand.as_deref(), d.studio.as_deref()), (Some("Sample Brand"), Some("Sample Studio")));
    assert!(d.genres.len() == 1 && d.runtime.is_some() && d.markers.is_some_and(|m| m.intro.is_some() && m.credits.is_some()));
    assert_eq!((film.watched[0].person.as_str(), film.watched[0].done, film.watched[0].position), ("2", false, Some(1200.0)));
    let done = c.get_item("1", &GetItemParams { detail: None, watched_by: Some("2".into()) }).await.unwrap();
    assert_eq!(done.watched.iter().map(|w| w.done).collect::<Vec<_>>(), [true]);
    let disc = c.get_item("7", &GetItemParams { detail: Some(true), watched_by: None }).await.unwrap();
    let d = disc.detail.unwrap();
    assert_eq!(d.source, Some(witty::host::ItemDetailSource::DiscFolder));
    let disc = d.disc.unwrap();
    assert_eq!((disc.main_title, disc.chapters, disc.encrypted, disc.titles.len()), (Some(1), Some(12), false, 2));
    assert_eq!(disc.titles[0].id, 1);
    let ep = c.get_item("12", &GetItemParams { detail: Some(true), watched_by: None }).await.unwrap();
    assert!(ep.updated_at.is_some());
    let d = ep.detail.unwrap();
    let show = d.show.unwrap();
    assert_eq!((d.season, d.episode, d.episode_end), (Some(1), Some(3), Some(4)));
    assert_eq!(
        (show.title.as_str(), show.rating.as_deref(), show.collections[0].name.as_str(), show.providers["sample-db"].as_str()),
        ("Sample show", Some("TV-14"), "Sample collection 1", "show-1")
    );
    // Many people at once, in the order asked, each once.
    let two = c.get_item("1", &GetItemParams { detail: None, watched_by: Some("3,2,3".into()) }).await.unwrap();
    assert_eq!(two.watched.iter().map(|w| (w.person.as_str(), w.done)).collect::<Vec<_>>(), [("3", false), ("2", true)]);
    let many = (1..=51).map(|n| n.to_string()).collect::<Vec<_>>().join(",");
    assert_eq!(refused(c.get_item("1", &GetItemParams { detail: None, watched_by: Some(many) }).await).0, 400);
    assert_eq!(refused(c.get_item("1", &GetItemParams { detail: None, watched_by: Some("2,99".into()) }).await).0, 404);
    let listed =
        c.list_items(&ListItemsParams { ids: Some("1,2".into()), watched_by: Some("2".into()), ..Default::default() }).await.unwrap();
    assert_eq!(listed.items.iter().map(|i| i.watched[0].done).collect::<Vec<_>>(), [true, false]);

    // What a person watched is for modules that ask for history.read, and for known people.
    let without = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(without.get_item("1", &GetItemParams { detail: None, watched_by: Some("2".into()) }).await), (403, "WM2003".into()));
    assert_eq!(
        refused(without.list_items(&ListItemsParams { watched_by: Some("2".into()), ..Default::default() }).await),
        (403, "WM2003".into())
    );
    assert!(without.get_item("1", &GetItemParams { detail: Some(true), watched_by: None }).await.is_ok(), "details need no more");
    assert_eq!(refused(c.get_item("1", &GetItemParams { detail: None, watched_by: Some("99".into()) }).await).0, 404);
    assert_eq!(refused(h.client_with(None, &[]).get_item("1", &GetItemParams::default()).await), (403, "WM2003".into()));

    // The commercials kind is a library kind like any other.
    let libs = c.list_libraries().await.unwrap().libraries;
    assert!(libs.iter().any(|l| l.kind == "commercials"));
    let breaks = c.list_items(&ListItemsParams { library: Some("106".into()), ..Default::default() }).await.unwrap();
    assert_eq!(breaks.items.len(), 1);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_item_lists_its_files_by_path() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let disc = c.get_item("7", &GetItemParams::default()).await.unwrap();
    let paths: Vec<&str> = disc.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["BDMV/PLAYLIST/00001.mpls", "BDMV/STREAM/00001.m2ts", "BDMV/index.bdmv"]);
    assert!(c.get_item("1", &GetItemParams::default()).await.unwrap().files[0].path.ends_with(".bin"), "a single file's path is its name");
    let read = |path: Option<&str>, index: i64| {
        let c = c.clone();
        let q = ReadItemFileParams { path: path.map(Into::into), ..Default::default() };
        async move { c.read_item_file("7", index, &q, HeaderMap::new()).await }
    };
    assert_eq!(read(None, 1).await.unwrap().status(), 200);
    let r = read(Some("BDMV/STREAM/00001.m2ts"), 0).await.unwrap();
    assert_eq!(to_bytes(r.into_body(), 1 << 20).await.unwrap().len(), 64 << 10);
    // The path wins over the index.
    assert_eq!(read(Some("BDMV/index.bdmv"), 99).await.unwrap().status(), 200);
    assert_eq!(refused(read(None, 99).await).0, 404);
    assert_eq!(refused(read(Some("BDMV/nothing.bin"), 0).await).0, 404);
    for escape in [
        "../1/sample-1.bin",
        "/etc/passwd",
        "BDMV/../../x",
        "BDMV/../index.bdmv",
        "C:\\x",
        "BDMV\\index.bdmv",
        "",
        "BDMV//index.bdmv",
        "./BDMV/index.bdmv",
    ] {
        assert_eq!(refused(read(Some(escape), 0).await), (400, "WM4010".into()), "{escape:?}");
    }
    let mut range = HeaderMap::new();
    range.insert(header::RANGE, "bytes=0-9".parse().unwrap());
    let part =
        c.read_item_file("7", 0, &ReadItemFileParams { path: Some("BDMV/index.bdmv".into()), ..Default::default() }, range).await.unwrap();
    assert_eq!(part.status(), 206);
    h.stop().await;
}

/// readItemFile with and without Range, and the most it gives in one call.
#[tokio::test(flavor = "multi_thread")]
async fn item_files_read_in_ranges_of_at_most_four_mib() {
    let big: Vec<u8> = (0..=250u8).cycle().take(5 << 20).collect();
    let (_d, h) = start(&everything(), json!({}), |o| {
        *o = o.clone().item_files("22", "105", "book", "Sample book", vec![("big.bin".into(), big.clone())]);
    });
    let c = h.client(None);
    let get = |range: Option<&str>| {
        let c = c.clone();
        let q = ReadItemFileParams { range: range.map(Into::into), ..Default::default() };
        async move { c.read_item_file("22", 0, &q, HeaderMap::new()).await }
    };
    let body = |r: witty::web::Response| async move { to_bytes(r.into_body(), 8 << 20).await.unwrap().to_vec() };
    // A ranged read: 206, Content-Range and the right bytes.
    let r = get(Some("bytes=100-199")).await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_RANGE].to_str().unwrap()), (206, "bytes 100-199/5242880"));
    assert_eq!(body(r).await, big[100..200]);
    // Past the end is 416.
    assert_eq!(refused(get(Some("bytes=5242880-")).await).0, 416);
    assert_eq!(refused(get(Some("bytes=9999999-10000000")).await).0, 416);
    // A 5 MiB range is cut to 4 MiB, and Content-Range says what was given.
    let r = get(Some("bytes=0-")).await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_RANGE].to_str().unwrap()), (206, "bytes 0-4194303/5242880"));
    assert_eq!(body(r).await.len(), 4 << 20);
    let r = get(Some("bytes=1000-5242879")).await.unwrap();
    assert_eq!(r.headers()[header::CONTENT_RANGE], "bytes 1000-4195303/5242880");
    // No Range: 200, the whole file.
    let r = get(None).await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(body(r).await, big);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn people_are_limited_and_have_the_modules_parental_limits() {
    let more = json!({"declares": {"parental": [{"id": "dvr", "label": "Recording"}, {"id": "guide", "label": "Guide"}]}});
    let (_d, h) = start(&everything(), more, |_| {});
    let by = |n: &str| h.people().into_iter().find(|p| p.name.starts_with(n)).unwrap();
    let (alex, sam, robin) = (by("Alex"), by("Sam"), by("Robin"));
    assert_eq!((alex.limited, sam.limited, robin.limited), (false, true, true));
    assert_eq!(
        (alex.limits, sam.limits, robin.limits),
        (vec![], vec!["test.dvr".to_owned()], vec!["test.dvr".to_owned(), "test.guide".to_owned()])
    );
    assert_eq!(h.asked(Some(&people()[2]), "main", Duration::from_secs(1)).context.person.unwrap().limits.len(), 2);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_written_by_the_module_or_an_admin() {
    let (_d, h) = start(&with_files(), json!({"settings": "settings.json"}), |_| {});
    let values = |v: Value| SettingsPut { values: serde_json::from_value(v).unwrap() };
    // The module's own process.
    let c = h.client(None);
    c.put_settings(&values(json!({"photos": "/pics"}))).await.unwrap();
    assert_eq!(c.get_settings().await.unwrap().values["photos"], "/pics");
    // For an admin; not for anyone else.
    h.client(Some(&people()[0])).put_settings(&values(json!({"photos": "/more"}))).await.unwrap();
    assert_eq!(refused(h.client(Some(&people()[1])).put_settings(&values(json!({"photos": "/x"}))).await), (403, "WM2007".into()));
    assert_eq!(c.get_settings().await.unwrap().values["photos"], "/more");
    // What doesn't fit the schema, and what isn't there, changes nothing.
    assert_eq!(refused(c.put_settings(&values(json!({"photos": 3}))).await).0, 400);
    assert_eq!(refused(c.put_settings(&values(json!({"photos": "/ok", "dvrFolder": 4}))).await).0, 400);
    assert_eq!(c.get_settings().await.unwrap().values["photos"], "/more");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_folder_is_not_a_system_server_or_library_folder() {
    let (d, h) = start(&with_files(), json!({"settings": "settings.json"}), |_| {});
    let c = h.client(None);
    let put = |folder: String| {
        let c = c.clone();
        async move { c.put_settings(&SettingsPut { values: [("dvrFolder".to_owned(), json!(folder))].into() }).await }
    };
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    let mut bad: Vec<String> =
        ["/", "/etc", "/usr/local", "C:\\Windows", "C:\\Program Files\\x", "/media/films", "/media/films/dvr"].map(Into::into).into();
    bad.extend([path(h.data()), path(h.data().parent().unwrap()), path(d.path()), path(&d.path().join("sub"))]);
    for bad in bad {
        assert_eq!(refused(put(bad.clone()).await), (400, "WM4020".into()), "{bad}");
    }
    for fine in ["", "/recordings/tv", "D:\\Recordings"] {
        put(fine.to_owned()).await.unwrap();
    }
    // A folder that is only read isn't checked.
    c.put_settings(&SettingsPut { values: [("photos".to_owned(), json!("/etc"))].into() }).await.unwrap();
    assert_eq!(c.get_settings().await.unwrap().values["dvrFolder"], "D:\\Recordings");
    // The administrator's own call is checked the same way.
    assert_eq!(h.set_settings([("dvrFolder".to_owned(), json!("/usr"))].into()).unwrap_err().code, "WM4020");
    h.stop().await;
}

/// A copy-protected disc folder, with the bytes a test gave it.
#[tokio::test(flavor = "multi_thread")]
async fn item_files_serve_the_bytes_a_test_gives() {
    let files: Vec<(String, Vec<u8>)> = [
        ("BDMV/index.bdmv", b"INDX0200".to_vec()),
        ("BDMV/PLAYLIST/00001.mpls", b"MPLS0200 playlist".to_vec()),
        ("BDMV/STREAM/00001.m2ts", (0..=255u8).cycle().take(3000).collect()),
        ("AACS/Unit_Key_RO.inf", b"keys".to_vec()),
    ]
    .map(|(p, b)| (p.to_owned(), b))
    .into();
    let (_d, h) = start(&everything(), json!({}), |o| {
        *o = o.clone().item_files("21", "105", "disc", "Sample protected disc", files.clone()).item_files(
            "1",
            "101",
            "movie",
            "Ignored",
            vec![("one.bin".into(), b"abc".to_vec())],
        );
    });
    let c = h.client(None);
    let item = c.get_item("21", &GetItemParams::default()).await.unwrap();
    assert_eq!((item.title.as_str(), item.kind.as_str(), item.files.len()), ("Sample protected disc", "disc", 4));
    assert_eq!(
        (item.files[3].path.as_str(), item.files[3].name.as_str(), item.files[3].size),
        ("AACS/Unit_Key_RO.inf", "Unit_Key_RO.inf", 4)
    );
    assert!(c.list_libraries().await.unwrap().libraries.iter().any(|l| l.id == "105"));
    let body = |r: witty::web::Response| async move { to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec() };
    // By index, and by path, which wins.
    let r = c.read_item_file("21", 3, &ReadItemFileParams::default(), HeaderMap::new()).await.unwrap();
    assert_eq!(body(r).await, b"keys");
    let q = ReadItemFileParams { path: Some("BDMV/PLAYLIST/00001.mpls".into()), ..Default::default() };
    let r = c.read_item_file("21", 3, &q, HeaderMap::new()).await.unwrap();
    assert_eq!(body(r).await, b"MPLS0200 playlist");
    let mut range = HeaderMap::new();
    range.insert(header::RANGE, "bytes=250-259".parse().unwrap());
    let q = ReadItemFileParams { path: Some("BDMV/STREAM/00001.m2ts".into()), ..Default::default() };
    let r = c.read_item_file("21", 0, &q, range).await.unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()[header::CONTENT_RANGE], "bytes 250-259/3000");
    assert_eq!(body(r).await, (250..260).map(|n| n as u8).collect::<Vec<_>>());
    // A file that isn't there is 404, and an item that is replaced keeps its title and gets the files.
    assert_eq!(refused(c.read_item_file("21", 9, &ReadItemFileParams::default(), HeaderMap::new()).await).0, 404);
    let one = c.get_item("1", &GetItemParams::default()).await.unwrap();
    assert_eq!((one.title.as_str(), one.files.len()), ("Sample film one", 1));
    let r = c.read_item_file("1", 0, &ReadItemFileParams::default(), HeaderMap::new()).await.unwrap();
    assert_eq!(body(r).await, b"abc");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn transcode_checks_what_it_is_given() {
    let (_d, h) = start(&everything(), json!({}), |o| *o = o.clone().most_sessions(100));
    let c = h.client(None);
    std::fs::write(h.data().join("slate.png"), b"png").unwrap();
    let lib = c.create_library(&LibraryNew { name: "Channels".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    let held = c.put_library_items(&lib.id, &vec![entry("tv://slate", "Slate")]).await.unwrap();
    let shown = c.put_item_picture(&held[0].id, "poster", "image/png", png(10)).await.unwrap().id;

    // The shapes.
    let one = c.transcode(&tr(json!({"item": "1", "start": 5}))).await.unwrap();
    let session = one.session.clone().unwrap();
    assert_eq!(one.url, format!("/api/v2/playbacks/{session}/index.m3u8"));
    let playout = c
        .transcode(&tr(json!({"playout": [{"item": "1", "file": 0, "from": 10, "to": 20}, {"slate": {"text": "Back soon", "image": "slate.png", "next": {"title": "Late news", "picture": shown, "at": "2026-12-17T21:00:00Z"}}, "seconds": 5}, {"item": "2"}]})))
        .await
        .unwrap();
    assert!(playout.session.is_some());
    let live = c.transcode(&tr(json!({"item": "1", "live": {"window": 21600, "startOver": true}}))).await.unwrap();
    assert!(h.playlist(live.session.as_ref().unwrap()).unwrap().lines().all(|l| l != "#EXT-X-ENDLIST"), "a live playlist never ends");
    assert!(h.playlist(&session).unwrap().contains("#EXT-X-ENDLIST") && h.playlist(&session).unwrap().contains("segment-2.ts"));
    assert_eq!(h.segment(&session, 0).unwrap()[0], 0x47);
    assert_eq!(h.segment(&session, 3).unwrap_err().status, 404);

    // Exactly one source.
    for bad in [
        json!({}),
        json!({"item": "1", "input": "a.wav"}),
        json!({"item": "1", "playout": [{"item": "2"}]}),
        json!({"file": 0, "input": "a.wav"}),
    ] {
        assert_eq!(refused(c.transcode(&tr(bad.clone())).await), (400, "WM3002".into()), "{bad}");
    }
    assert_eq!(refused(c.transcode(&tr(json!({"item": "nope"}))).await).0, 404);

    // Which file of an item.
    assert!(c.transcode(&tr(json!({"item": "7", "file": 1}))).await.is_ok());
    assert!(c.transcode(&tr(json!({"item": "7", "file": "BDMV/STREAM/00001.m2ts"}))).await.is_ok());
    assert_eq!(refused(c.transcode(&tr(json!({"item": "7", "file": 9}))).await).0, 404);
    assert_eq!(refused(c.transcode(&tr(json!({"item": "7", "file": "../x"}))).await), (400, "WM4010".into()));
    assert_eq!(refused(c.transcode(&tr(json!({"item": "7", "file": true}))).await).0, 400);

    // A playout list.
    let many: Vec<Value> = (0..2001).map(|_| json!({"item": "1"})).collect();
    assert!(c.transcode(&tr(json!({"playout": many[..2000]}))).await.is_ok());
    assert_eq!(refused(c.transcode(&tr(json!({"playout": many}))).await).0, 400);
    for bad in [
        json!([{"item": "1", "slate": {"text": "x"}}]),
        json!([{}]),
        json!([{"item": "1", "seconds": 4}]),
        json!([{"item": "1", "from": 20, "to": 10}]),
        json!([{"item": "1", "from": -1}]),
        json!([{"slate": {"image": "slate.png"}}]),
        json!([{"slate": {"image": "slate.png"}, "seconds": 0}]),
        json!([{"slate": {"image": "slate.png"}, "seconds": 3601}]),
        json!([{"slate": {"image": "slate.png"}, "seconds": 5, "from": 1}]),
        json!([{"slate": {}, "seconds": 5}]),
        json!([{"slate": {"text": " "}, "seconds": 5}]),
        json!([{"slate": {"text": "a".repeat(201)}, "seconds": 5}]),
        json!([{"slate": {"text": "a", "next": {"title": ""}}, "seconds": 5}]),
        json!([{"slate": {"text": "a", "next": {"title": "a".repeat(201)}}, "seconds": 5}]),
    ] {
        assert_eq!(refused(c.transcode(&tr(json!({"playout": bad.clone()}))).await), (400, "WM3002".into()), "{bad}");
    }
    let slate = |s: Value| tr(json!({"playout": [{"slate": s, "seconds": 5}]}));
    assert!(c.transcode(&slate(json!({"text": "Back soon"}))).await.is_ok(), "text alone");
    assert!(c.transcode(&slate(json!({"text": "a".repeat(200), "next": {"title": "b".repeat(200)}}))).await.is_ok(), "the longest");
    assert!(c.transcode(&slate(json!({"picture": shown}))).await.is_ok(), "an item's picture, by its id");
    assert_eq!(refused(c.transcode(&slate(json!({"image": "missing.png"}))).await).0, 404);
    assert_eq!(refused(c.transcode(&slate(json!({"picture": "nope"}))).await).0, 404, "an unknown picture id");
    assert_eq!(
        refused(c.transcode(&slate(json!({"text": "a", "next": {"title": "b", "picture": "nope"}}))).await).0,
        404,
        "and in what comes next"
    );
    assert_eq!(refused(c.transcode(&slate(json!({"image": "items/1/poster"}))).await).0, 404, "an item's path is no image any more");
    assert_eq!(refused(c.transcode(&slate(json!({"text": "a", "next": {"title": "b", "image": "missing.png"}}))).await).0, 404);
    assert_eq!(refused(c.transcode(&slate(json!({"image": "../slate.png"}))).await), (400, "WM4010".into()));
    assert!(
        serde_json::from_value::<TranscodeRequest>(json!({"profile": "auto", "playout": [{"slate": "slate.png", "seconds": 5}]})).is_err(),
        "a path is no slate"
    );
    assert_eq!(refused(c.transcode(&tr(json!({"playout": [{"item": "nope"}]}))).await).0, 404);

    // A live window.
    for bad in [0, 21601] {
        assert_eq!(refused(c.transcode(&tr(json!({"item": "1", "live": {"window": bad}}))).await).0, 400, "{bad}");
    }

    // A picture of a moment is no session.
    let still = c.transcode(&tr(json!({"item": "1", "still": true}))).await.unwrap();
    assert!(still.session.is_none() && still.url.starts_with("/api/v2/stills/"));
    assert_eq!(refused(c.transcode(&tr(json!({"item": "1", "still": true, "live": {"window": 60}}))).await).0, 400);
    assert_eq!(refused(c.transcode(&tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "still": true}))).await).0, 400);

    // The module's own routes.
    assert!(c.transcode(&tr(json!({"route": {"operationId": "hls", "path": {"name": "news"}, "query": {"q": "1"}}}))).await.is_ok());
    for bad in
        [json!({"operationId": "hls"}), json!({"operationId": "hls", "path": {"name": "a", "extra": "b"}}), json!({"operationId": "nope"})]
    {
        assert!(c.transcode(&tr(json!({"route": bad.clone()}))).await.is_err(), "{bad}");
    }
    assert!(c.transcode(&tr(json!({"route": {"operationId": "other"}}))).await.is_ok());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_network_stream_is_one_the_module_may_reach() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let by = |url: &str| tr(json!({"stream": {"url": url}}));
    let c = h.client_with(None, &caps(&["transcode", "network"]));
    for ok in ["http://tv.example.com/a.ts", "https://tv.example.com:8443/hls/index.m3u8?x=1", "https://eu.cdn.example.net/live"] {
        assert!(c.transcode(&by(ok)).await.is_ok(), "{ok}");
    }
    for no in [
        "https://other.example.com/a.ts",
        "https://cdn.example.net/live",
        "https://evil-tv.example.com/a",
        "http://localhost:8080/a.ts",
        "http://127.0.0.1/a.ts",
        "http://192.168.1.20:7000/stream",
        "http://[::1]/a",
        "http://tv.example.com@evil.example.org/a",
        "http://user:pw@tv.example.com/a",
    ] {
        assert_eq!(refused(c.transcode(&by(no)).await), (403, "WM4011".into()), "{no}");
    }
    for bad in ["ftp://tv.example.com/a", "tv.example.com/a", "file:///etc/passwd", "http://"] {
        assert_eq!(refused(c.transcode(&by(bad)).await).0, 400, "{bad}");
    }
    // This network only with network.listen.lan; and nothing without the network.
    let lan = h.client_with(None, &caps(&["transcode", "network", "network.listen.lan"]));
    for ok in [
        "http://localhost:8080/a.ts",
        "http://192.168.1.20:7000/stream",
        "http://10.0.0.5/a",
        "http://[fd00::1]/a",
        "http://tv.example.com/a",
    ] {
        assert!(lan.transcode(&by(ok)).await.is_ok(), "{ok}");
    }
    assert_eq!(refused(lan.transcode(&by("https://other.example.com/a")).await).0, 403);
    let none = h.client_with(None, &caps(&["transcode"]));
    assert_eq!(refused(none.transcode(&by("https://tv.example.com/a")).await), (403, "WM4011".into()));
    // A module that may reach any host may reach this network too.
    let any = vec![
        json!({"capability": "transcode", "why": "The test needs it."}),
        json!({"capability": "network", "why": "Any host, to try.", "any": true}),
    ];
    let (_e, h2) = start(&any, json!({"provides": []}), |_| {});
    let c2 = h2.client(None);
    assert!(c2.transcode(&by("https://anything.example.org/a")).await.is_ok());
    assert!(c2.transcode(&by("http://192.168.1.2/a")).await.is_ok());
    h.stop().await;
    h2.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn copy_video_is_carried_on_the_session() {
    // The schema: a boolean, false when left out; not a string.
    let doc: Value = serde_json::from_str(witty_schemas::HOST_API).unwrap();
    let p = &doc["components"]["schemas"]["TranscodeRequest"]["properties"]["copyVideo"];
    assert_eq!((&p["type"], &p["default"]), (&json!("boolean"), &json!(false)));
    let typed = |v: Value| serde_json::from_value::<TranscodeRequest>(json!({"item": "1", "profile": "auto", "copyVideo": v}));
    assert_eq!(typed(json!(true)).unwrap().copy_video, Some(true));
    assert!(typed(json!("yes")).is_err(), "a string isn't a boolean");
    assert_eq!(tr(json!({"item": "1"})).copy_video, None);

    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let asked = c.transcode(&tr(json!({"item": "1", "copyVideo": true}))).await.unwrap().session.unwrap();
    assert_eq!(h.session_copies_video(&asked), Some(true));
    let plain = c.transcode(&tr(json!({"item": "1"}))).await.unwrap().session.unwrap();
    assert_eq!(h.session_copies_video(&plain), Some(false));
    assert_eq!(h.session_copies_video("nope"), None);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn length_stops_a_stream_where_it_says() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    // From item, input or media: the playlist stops at the cut and ends there.
    let media = json!({"type": "clip", "container": "mpeg", "files": ["BDMV/STREAM/00001.m2ts"], "extents": [[0, 0, 100]],
        "segments": [{"bytes": 100, "startSec": 0, "durationSec": 1}], "durationSec": 1});
    for ask in [
        json!({"item": "1", "start": 5, "length": 1.5}),
        json!({"input": "a.wav", "length": 1.5}),
        json!({"item": "7", "media": media, "start": 0, "length": 1.5}),
    ] {
        let s = c.transcode(&tr(ask.clone())).await.unwrap().session.unwrap();
        let list = h.playlist(&s).unwrap();
        let lines: Vec<&str> = list.lines().collect();
        assert_eq!(lines.last(), Some(&"#EXT-X-ENDLIST"), "{ask}");
        assert!(list.contains("#EXTINF:1.000,") && list.contains("#EXTINF:0.500,") && list.contains("segment-1.ts"), "{list}");
        assert!(!list.contains("segment-2.ts"), "nothing after the cut: {list}");
        assert!(h.segment(&s, 1).is_ok());
        assert_eq!(h.segment(&s, 2).unwrap_err().status, 404, "{ask}");
    }
    // Without length the whole of it plays.
    let whole = c.transcode(&tr(json!({"item": "1"}))).await.unwrap().session.unwrap();
    assert!(h.playlist(&whole).unwrap().contains("segment-2.ts"));
    // More than 0, and only with item, input or media.
    for bad in [
        json!({"item": "1", "length": 0}),
        json!({"item": "1", "length": -3}),
        json!({"item": "1", "length": 5, "live": {"window": 60}}),
        json!({"item": "1", "length": 5, "still": true}),
        json!({"playout": [{"item": "1"}], "length": 5}),
        json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "length": 5}),
    ] {
        assert_eq!(refused(c.transcode(&tr(bad.clone())).await), (400, "WM3002".into()), "{bad}");
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_is_played_from_ranges_of_its_files() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let media = |extents: Value| {
        json!({"type": "clip", "container": "mpeg", "files": ["BDMV/STREAM/00001.m2ts", "BDMV/index.bdmv"],
        "extents": extents, "segments": [{"bytes": 100, "startSec": 0, "durationSec": 1, "basePts": -1}], "audio": 4352, "durationSec": 1})
    };
    let ask = |media: Value, more: Value| {
        let mut b = json!({"item": "7", "media": media, "audio": "0x1100", "subtitle": "0x1200", "aspect": "16:9", "maxHeight": 576,
            "angle": 1, "deinterlace": true, "lowPower": true});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        tr(b)
    };
    let ok = c.transcode(&ask(media(json!([[0, 0, 1000], [1, 100, 200], [0, -1, 4096], [0, 65000, 536]])), json!({}))).await.unwrap();
    assert!(ok.session.is_some());
    assert!(c.transcode(&ask(media(json!([[0, 0, 65536]])), json!({"still": true}))).await.unwrap().session.is_none());
    // At most 65536 ranges (a multi-angle title interleaves units about a second long), each inside the item's files.
    let many: Vec<Value> = (0..65_536).map(|i| json!([0, i % 1000, 1])).collect();
    assert!(c.transcode(&ask(media(json!(many)), json!({}))).await.is_ok());
    let too_many: Vec<Value> = (0..65_537).map(|i| json!([0, i % 1000, 1])).collect();
    assert_eq!(refused(c.transcode(&ask(media(json!(too_many)), json!({}))).await).0, 400);
    for bad in [
        json!([[0, 65000, 537]]),
        json!([[0, 65536, 1]]),
        json!([[2, 0, 1]]),
        json!([[-1, 0, 1]]),
        json!([[0, 0, -1]]),
        json!([[0, -2, 1]]),
        json!([[0, 0]]),
        json!([[0, 0, 1, 1]]),
        json!([[0, i64::MAX, 1]]),
    ] {
        assert_eq!(refused(c.transcode(&ask(media(bad.clone()), json!({}))).await).0, 400, "{bad}");
    }
    let named = |files: Value| json!({"files": files, "extents": [[0, 0, 1]]});
    assert_eq!(refused(c.transcode(&ask(named(json!(["BDMV/STREAM/other.m2ts"])), json!({}))).await).0, 404, "not a file of the item");
    assert_eq!(refused(c.transcode(&ask(named(json!(["../x"])), json!({}))).await), (400, "WM4010".into()));
    // Media goes with an item, and the disc's choices go with media.
    assert_eq!(refused(c.transcode(&tr(json!({"item": "7", "media": media(json!([[0, 0, 1]])), "file": 0}))).await).0, 400);
    assert_eq!(refused(c.transcode(&tr(json!({"input": "a.wav", "media": media(json!([[0, 0, 1]]))}))).await).0, 400);
    for more in [json!({"audio": "0x80"}), json!({"subtitle": "0x21"}), json!({"aspect": "16:9"}), json!({"angle": 1})] {
        let mut b = json!({"item": "7"});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        assert_eq!(refused(c.transcode(&tr(b)).await).0, 400, "{more}");
    }
    assert!(c.transcode(&tr(json!({"item": "7", "maxHeight": 480, "deinterlace": true, "lowPower": true}))).await.is_ok());
    assert_eq!(refused(c.transcode(&ask(media(json!([[0, 0, 1]])), json!({"aspect": "21:9"}))).await).0, 400);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_is_made_to_a_stream_or_a_file_of_the_data_folder() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let out = |o: Value, more: Value| {
        let mut b = json!({"item": "4", "profile": "audio-file", "output": o});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        tr(b)
    };
    let file = c
        .transcode(&out(
            json!({"format": "flac", "bits": 24, "sampleRate": 48000, "channels": 2, "to": "data:rips/track-1.flac"}),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!((file.session, file.url.as_str()), (None, "data:rips/track-1.flac"));
    assert!(h.data().join("rips/track-1.flac").is_file(), "written when done");
    assert!(c.transcode(&out(json!({"format": "wav", "bits": 32}), json!({}))).await.unwrap().session.is_some());
    assert!(c.transcode(&out(json!({"format": "opus", "channels": 8, "sampleRate": 8000, "to": "stream"}), json!({}))).await.is_ok());
    assert!(c.transcode(&tr(json!({"item": "1", "output": {"format": "hls"}}))).await.is_ok());
    assert!(c.transcode(&tr(json!({"item": "1", "profile": "video-hls", "output": {"format": "hls", "to": "stream"}}))).await.is_ok());
    for (what, bad) in [
        ("bits of flac", out(json!({"format": "flac", "bits": 32}), json!({}))),
        ("bits of wav", out(json!({"format": "wav", "bits": 8}), json!({}))),
        ("bits of aac", out(json!({"format": "aac", "bits": 16}), json!({}))),
        ("rate", out(json!({"format": "aac", "sampleRate": 7999}), json!({}))),
        ("channels", out(json!({"format": "aac", "channels": 9}), json!({}))),
        ("hls with a rate", tr(json!({"item": "4", "output": {"format": "hls", "sampleRate": 44100}}))),
        ("hls to a file", tr(json!({"item": "4", "output": {"format": "hls", "to": "data:a.m3u8"}}))),
        ("audio with an hls profile", tr(json!({"item": "4", "profile": "audio-hls", "output": {"format": "aac"}}))),
        ("hls with a file profile", tr(json!({"item": "4", "profile": "audio-file", "output": {"format": "hls"}}))),
        ("a live file", out(json!({"format": "aac", "to": "data:a.aac"}), json!({"live": {"window": 60}}))),
        ("a still with an output", out(json!({"format": "aac"}), json!({"still": true}))),
        ("a picture that isn't a still", tr(json!({"item": "1", "output": {"format": "jpeg", "to": "data:a.jpg"}}))),
        ("a picture with a rate", tr(json!({"item": "1", "still": true, "output": {"format": "png", "sampleRate": 44100}}))),
        ("a destination", out(json!({"format": "aac", "to": "somewhere"}), json!({}))),
    ] {
        assert_eq!(refused(c.transcode(&bad).await).0, 400, "{what}");
    }
    for escape in ["data:../a.aac", "data:/a.aac", "data:a/../../b.aac", "data:", "data:C:\\a.aac"] {
        assert_eq!(refused(c.transcode(&out(json!({"format": "aac", "to": escape}), json!({}))).await), (400, "WM4010".into()), "{escape}");
    }
    // One picture of a frame, written for the module to serve itself (a chapter's picture).
    let pic = c
        .transcode(&tr(
            json!({"item": "1", "still": true, "start": 12.5, "maxHeight": 180, "output": {"format": "jpeg", "to": "data:thumbs/1-3.jpg"}}),
        ))
        .await
        .unwrap();
    assert_eq!((pic.session, pic.url.as_str()), (None, "data:thumbs/1-3.jpg"));
    assert!(h.data().join("thumbs/1-3.jpg").is_file());
    let at_host = c.transcode(&tr(json!({"item": "1", "still": true, "output": {"format": "png"}}))).await.unwrap();
    assert!(at_host.session.is_none() && at_host.url.starts_with("/api/v2/stills/"));
    // Writing to the data folder takes the data capability.
    let no_data = h.client_with(None, &caps(&["transcode", "library.read"]));
    assert_eq!(refused(no_data.transcode(&out(json!({"format": "aac", "to": "data:a.aac"}), json!({}))).await), (403, "WM2003".into()));
    assert!(no_data.transcode(&out(json!({"format": "aac"}), json!({}))).await.is_ok());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_ends_when_asked_or_when_nobody_wants_it() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let first = c.transcode(&tr(json!({"item": "1"}))).await.unwrap().session.unwrap();
    let second = c.transcode(&tr(json!({"item": "2"}))).await.unwrap().session.unwrap();
    assert_eq!(h.sessions().len(), 2);
    c.end_transcode(&first).await.unwrap();
    assert_eq!(refused(c.end_transcode(&first).await).0, 404, "it ended");
    assert_eq!(h.playlist(&first).unwrap_err().status, 404);
    assert_eq!(refused(c.end_transcode("nope").await).0, 404);
    // Not asked for in 59 seconds, and then asked for: it goes on. Nobody for 60: it ends.
    assert_eq!(h.end_idle_sessions(Instant::now() + Duration::from_secs(59)), 0);
    h.segment(&second, 1).unwrap();
    assert_eq!(h.end_idle_sessions(Instant::now() + Duration::from_secs(59)), 0);
    assert_eq!(h.end_idle_sessions(Instant::now() + Duration::from_secs(61)), 1);
    assert!(h.sessions().is_empty());
    assert_eq!(h.playlist(&second).unwrap_err().status, 404);
    assert_eq!(refused(c.end_transcode(&second).await).0, 404);
    assert_eq!(witty_host::SESSION_IDLE, Duration::from_secs(60));
    // It takes the capability.
    assert_eq!(refused(h.client_with(None, &[]).end_transcode("a").await), (403, "WM2003".into()));
    h.stop().await;
}

fn req(path: &str, range: Option<&str>) -> Request<Body> {
    let mut r = Request::get(path);
    if let Some(range) = range {
        r = r.header("range", range);
    }
    r.body(Body::empty()).unwrap()
}

async fn status(h: &WittyHost, who: Option<&witty::module::Person>, path: &str) -> u16 {
    h.request(who, req(path, None)).await.map_or_else(|p| p.status, |a| a.status().as_u16())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_opens_the_routes_under_its_prefix_until_it_runs_out() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let t = c.create_ticket(&TicketRequest { path: "/hls".into(), ttl: 3600, person: None }).await.unwrap();
    assert_eq!(t.query, format!("ticket={}", t.ticket));
    assert!(t.ticket.starts_with("wtk_"));
    assert_eq!(status(&h, None, "/hls/news").await, 401, "no ticket, no one");
    assert_eq!(status(&h, None, &format!("/hls/news?{}", t.query)).await, 200);
    assert_eq!(status(&h, None, &format!("/hls/news/../x?{}", t.query)).await, 404, "no route");
    assert_eq!(status(&h, None, &format!("/other?{}", t.query)).await, 401, "outside the prefix");
    let tight = c.create_ticket(&TicketRequest { path: "/hls/news".into(), ttl: 60, person: None }).await.unwrap();
    assert_eq!(status(&h, None, &format!("/hls/news?{}", tight.query)).await, 200, "the prefix itself");
    assert_eq!(status(&h, None, &format!("/hls/newsroom?{}", tight.query)).await, 401, "not a longer name");
    assert_eq!(status(&h, None, &format!("/hls/other?{}", tight.query)).await, 401, "not a sibling");
    assert_eq!(status(&h, None, &format!("/hls/news?ticket={}x", tight.ticket)).await, 401, "a ticket that was changed");
    let slash = h.mint_ticket("/", None, Duration::from_secs(60));
    assert_eq!(status(&h, None, &format!("/other?ticket={slash}")).await, 200, "/ is every route");
    assert_eq!(status(&h, None, &format!("/hls/a?ticket={}", h.mint_ticket("/other", None, Duration::from_secs(60)))).await, 401);
    // A ticket of another host, or a token that isn't one, doesn't work.
    let (_e, other) = start(&everything(), json!({}), |_| {});
    let foreign = other.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: None }).await.unwrap();
    assert_eq!(status(&h, None, &format!("/hls/a?{}", foreign.query)).await, 401, "another host's");
    assert_eq!(
        status(
            &h,
            None,
            &format!(
                "/hls/a?ticket={}",
                h.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 0, person: None }).await.is_err()
            )
        )
        .await,
        401
    );
    // It runs out.
    let short = h.mint_ticket("/hls", None, Duration::from_millis(300));
    assert_eq!(status(&h, None, &format!("/hls/a?ticket={short}")).await, 200);
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(status(&h, None, &format!("/hls/a?ticket={short}")).await, 401, "expired");
    // A signed-in person doesn't need one for a user route, and a ticket doesn't make an administrator.
    assert_eq!(status(&h, Some(&sam()), "/hls/a").await, 403, "a ticket route wants its ticket, whoever asks");
    // What it asks for.
    for (path, ttl) in [("hls", 60), ("/a?b", 60), ("/a#b", 60), ("/a/../b", 60), ("/a\\b", 60), ("/hls", 0), ("/hls", 21601), ("", 60)] {
        let r = c.create_ticket(&TicketRequest { path: path.into(), ttl, person: None }).await;
        assert_eq!(refused(r), (400, "WM3002".into()), "{path:?} {ttl}");
    }
    assert!(c.create_ticket(&TicketRequest { path: "/hls".into(), ttl: 21600, person: None }).await.is_ok());
    assert!(
        h.client_with(None, &[]).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: None }).await.is_ok(),
        "no capability is needed"
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ticket_acts_for_the_person_the_call_acts_for() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let who = |t: &str| {
        let t = t.to_owned();
        let h = h.clone();
        async move {
            let a = h.request(None, req(&format!("/hls/a?{t}"), None)).await.unwrap();
            a.headers()["x-who"].to_str().unwrap().to_owned()
        }
    };
    let (robin, sam) = (people()[2].clone(), people()[1].clone());
    let none = h.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: None }).await.unwrap();
    assert_eq!(who(&none.query).await, "nobody");
    // A call for a person makes a ticket for that person.
    let mine = h.client(Some(&sam)).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: None }).await.unwrap();
    assert_eq!(who(&mine.query).await, "Sam");
    let named =
        h.client(Some(&sam)).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: Some("2".into()) }).await.unwrap();
    assert_eq!(who(&named.query).await, "Sam");
    // It can't name someone else, and a call for nobody can name a known person.
    let r = h.client(Some(&sam)).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: Some("3".into()) }).await;
    assert_eq!(refused(r), (403, "WM2003".into()));
    let given =
        h.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: Some(robin.id.clone()) }).await.unwrap();
    assert_eq!(who(&given.query).await, "Robin");
    assert_eq!(
        refused(h.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: Some("99".into()) }).await).0,
        404
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_streams_and_answers_range_as_it_is() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let t = h.client(None).create_ticket(&TicketRequest { path: "/hls".into(), ttl: 60, person: None }).await.unwrap();
    let a = h.request(None, req(&format!("/hls/a?{}", t.query), Some("bytes=2-5"))).await.unwrap();
    assert_eq!(a.status().as_u16(), 206);
    assert_eq!(a.headers()["content-range"], "bytes 2-5/10");
    assert_eq!(to_bytes(a.into_body(), 1 << 20).await.unwrap().as_ref(), b"2345");
    let all = h.request(None, req(&format!("/hls/a?{}", t.query), None)).await.unwrap();
    assert_eq!((all.status().as_u16(), to_bytes(all.into_body(), 1 << 20).await.unwrap().len()), (200, 10));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_limits_decide_which_items_are_allowed() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let ids: Vec<String> = ["1", "2", "3", "nope", "4"].map(Into::into).into();
    let allowed = |person: String| {
        let (c, items) = (c.clone(), ids.clone());
        async move { c.items_allowed(&AllowedRequest { person, items }).await.unwrap().allowed }
    };
    assert_eq!(allowed("1".into()).await, [true, true, true, false, true], "an administrator has no ceiling");
    assert_eq!(allowed("2".into()).await, [true, true, false, false, true], "Sam is under 13: item 2 is from 12, item 3 from 16");
    assert_eq!(allowed("3".into()).await, [true, true, false, false, true], "Robin is under 16");
    let many = |n: usize| AllowedRequest { person: "2".into(), items: vec!["1".into(); n] };
    assert_eq!(c.items_allowed(&many(500)).await.unwrap().allowed.len(), 500);
    assert_eq!(refused(c.items_allowed(&many(501)).await), (400, "WM3002".into()));
    assert!(c.items_allowed(&many(0)).await.unwrap().allowed.is_empty());
    assert_eq!(refused(c.items_allowed(&AllowedRequest { person: "99".into(), items: vec![] }).await).0, 404);
    assert_eq!(refused(h.client_with(None, &caps(&["transcode"])).items_allowed(&many(1)).await), (403, "WM2003".into()));
    h.stop().await;
}

fn entry(path: &str, title: &str) -> LibraryEntry {
    LibraryEntry { path: path.into(), kind: "channel".into(), title: title.into(), ..Default::default() }
}

/// Pictures of items the scan hook identified, and what an administrator set by hand.
#[tokio::test(flavor = "multi_thread")]
async fn an_identified_item_takes_a_picture_and_an_administrators_stays() {
    let (_d, h) = start(&everything(), json!({}), |o| *o = o.clone().identified(&["7", "8"]).admin_picture("8", "poster"));
    let c = h.client(None);
    // An identified item takes a poster, shows it, and gives it up.
    let poster = c.put_item_picture("7", "poster", "image/png", png(10)).await.unwrap().id;
    let shown = c.get_item("7", &GetItemParams::default()).await.unwrap().pictures.unwrap();
    assert_eq!(shown.poster.as_deref(), Some(poster.as_str()));
    assert_eq!(c.get_picture(&poster, HeaderMap::new()).await.unwrap().status(), 200);
    c.delete_item_picture("7", "poster").await.unwrap();
    assert!(c.get_item("7", &GetItemParams::default()).await.unwrap().pictures.is_none());
    // An item that is neither held nor identified is 403, and one that isn't there is 404.
    assert_eq!(refused(c.put_item_picture("1", "poster", "image/png", png(10)).await), (403, "WM4009".into()));
    assert_eq!(refused(c.delete_item_picture("1", "poster").await), (403, "WM4009".into()));
    assert_eq!(refused(c.put_item_picture("nope", "poster", "image/png", png(10)).await).0, 404);
    // A picture an administrator set by hand stays: only that kind.
    assert_eq!(refused(c.put_item_picture("8", "poster", "image/png", png(10)).await), (409, "WM4025".into()));
    assert_eq!(refused(c.delete_item_picture("8", "poster").await), (409, "WM4025".into()));
    c.put_item_picture("8", "backdrop", "image/png", png(10)).await.unwrap();
    h.stop().await;
}

fn png(extra: usize) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    b.resize(8 + extra, 0);
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_holds_the_libraries_it_makes_and_only_those() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Channels".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    assert_eq!((lib.name.as_str(), lib.kind.as_str()), ("Channels", "channels"));
    assert!(c.list_libraries().await.unwrap().libraries.contains(&lib));
    let ads = c.create_library(&LibraryNew { name: "Ads".into(), kind: "commercials".into(), ..Default::default() }).await.unwrap();
    assert_eq!(ads.kind, "commercials");
    for bad in
        [("", "movies"), ("  ", "movies"), ("A", "Movies"), ("A", ""), ("A", "-x"), ("A", &"k".repeat(33)), (&"n".repeat(101), "movies")]
    {
        let r = c.create_library(&LibraryNew { name: bad.0.into(), kind: bad.1.into(), ..Default::default() }).await;
        assert_eq!(refused(r), (400, "WM3002".into()), "{bad:?}");
    }

    // Renaming and removing: only what it holds.
    let renamed = c.rename_library(&lib.id, &LibraryRename { name: "TV".into() }).await.unwrap();
    assert_eq!(renamed.name, "TV");
    assert_eq!(refused(c.rename_library(&lib.id, &LibraryRename { name: String::new() }).await).0, 400);
    assert_eq!(refused(c.rename_library("101", &LibraryRename { name: "X".into() }).await), (403, "WM4009".into()));
    assert_eq!(refused(c.delete_library("101").await), (403, "WM4009".into()));
    assert_eq!(refused(c.put_library_items("101", &vec![entry("a://1", "A")]).await), (403, "WM4009".into()));
    assert_eq!(refused(c.rename_library("nope", &LibraryRename { name: "X".into() }).await).0, 404);
    assert_eq!(refused(c.delete_library("nope").await).0, 404);
    assert_eq!(refused(c.put_library_items("nope", &vec![]).await).0, 404);

    // The whole set, matched by path.
    let first = c
        .put_library_items(&lib.id, &vec![entry("tv://one", "One"), entry("tv://two", "Two"), entry("tv://three", "Three")])
        .await
        .unwrap();
    assert_eq!(first.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["tv://one", "tv://two", "tv://three"]);
    let items = |lib: &str| {
        let c = c.clone();
        let lib = lib.to_owned();
        async move { c.list_items(&ListItemsParams { library: Some(lib), ..Default::default() }).await.unwrap().items }
    };
    assert_eq!(items(&lib.id).await.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["One", "Two", "Three"]);
    let mut again = entry("tv://two", "Two, renamed");
    again.tags = vec!["live".into()];
    again.fields.insert("test.slot".into(), json!(7));
    let second = c.put_library_items(&lib.id, &vec![entry("tv://four", "Four"), again, entry("tv://one", "One")]).await.unwrap();
    assert_eq!(second[1].id, first[1].id, "a path that was there keeps its id");
    assert_eq!(second[2].id, first[0].id);
    assert_ne!(second[0].id, first[2].id, "a new one gets a new id");
    let now = items(&lib.id).await;
    assert_eq!(
        now.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
        ["Four", "Two, renamed", "One"],
        "Three was left out, so it is gone"
    );
    assert_eq!((now[1].tags.clone(), now[1].fields["test.slot"].clone()), (vec!["live".to_owned()], json!(7)));
    assert_eq!(refused(c.get_item(&first[2].id, &GetItemParams::default()).await).0, 404);
    assert_eq!(c.put_library_items(&lib.id, &vec![]).await.unwrap().len(), 0);
    assert!(items(&lib.id).await.is_empty());
    assert!(items(&ads.id).await.is_empty(), "another held library is its own");

    // What an entry may be.
    for (what, bad) in [
        ("a file", entry("file:///etc/passwd", "A")),
        ("a web address", entry("https://example.com/a", "A")),
        ("no scheme", entry("tv", "A")),
        ("no rest", entry("tv://", "A")),
        ("capitals", entry("TV://a", "A")),
        ("a long path", entry(&format!("tv://{}", "a".repeat(2048)), "A")),
        ("no title", entry("tv://a", " ")),
        ("a long title", entry("tv://a", &"t".repeat(501))),
        ("a kind", LibraryEntry { kind: "Channel".into(), ..entry("tv://a", "A") }),
        ("many tags", LibraryEntry { tags: vec!["t".into(); 65], ..entry("tv://a", "A") }),
        ("a long tag", LibraryEntry { tags: vec!["t".repeat(65)], ..entry("tv://a", "A") }),
        ("another module's field", LibraryEntry { fields: [("other.x".to_owned(), json!(1))].into(), ..entry("tv://a", "A") }),
    ] {
        assert_eq!(refused(c.put_library_items(&lib.id, &vec![bad]).await), (400, "WM3002".into()), "{what}");
    }
    assert_eq!(
        refused(c.put_library_items(&lib.id, &vec![entry("tv://a", "A"), entry("tv://a", "B")]).await).0,
        400,
        "the same path twice"
    );
    assert!(items(&lib.id).await.is_empty(), "a refused set changes nothing");
    let most: Vec<LibraryEntry> = (0..20_000).map(|n| entry(&format!("tv://{n}"), "T")).collect();
    assert_eq!(c.put_library_items(&lib.id, &most).await.unwrap().len(), 20_000);
    let over: Vec<LibraryEntry> = (0..20_001).map(|n| entry(&format!("tv://{n}"), "T")).collect();
    assert_eq!(refused(c.put_library_items(&lib.id, &over).await).0, 400);
    c.put_library_items(&lib.id, &vec![entry("tv://one", "One")]).await.unwrap();

    // Items and pictures: only in a held library.
    let id = items(&lib.id).await[0].id.clone();
    assert_eq!(refused(c.delete_item("1").await), (403, "WM4009".into()));
    assert_eq!(refused(c.delete_item("nope").await).0, 404);
    assert_eq!(refused(c.put_item_picture("1", "poster", "image/png", png(10)).await), (403, "WM4009".into()));
    assert_eq!(refused(c.delete_item_picture("1", "poster").await), (403, "WM4009".into()));
    let poster = c.put_item_picture(&id, "poster", "image/png", png(10)).await.unwrap().id;
    assert!(poster.parse::<u64>().unwrap() >= 5000, "a picture's id starts at 5000");
    let pictures = c.get_item(&id, &GetItemParams::default()).await.unwrap().pictures.unwrap();
    assert_eq!((pictures.poster.as_deref(), pictures.backdrop), (Some(poster.as_str()), None));
    let got = c.get_picture(&poster, HeaderMap::new()).await.unwrap();
    assert_eq!(
        (got.headers()["content-type"].to_str().unwrap().to_owned(), to_bytes(got.into_body(), 1 << 20).await.unwrap().len()),
        ("image/png".into(), 18)
    );
    assert_eq!(refused(c.get_picture("nope", HeaderMap::new()).await).0, 404, "an unknown id");
    c.put_item_picture(&id, "backdrop", "image/png; charset=binary", png(1)).await.unwrap();
    let thumb = c.put_item_picture(&id, "thumbnail", "image/jpeg", vec![0xFF, 0xD8, 0xFF, 0xE0, 0]).await.unwrap().id;
    c.put_item_picture(&id, "logo", "image/png", png(4)).await.unwrap();
    c.delete_item_picture(&id, "logo").await.unwrap();
    assert_eq!(refused(c.delete_item_picture(&id, "logo").await).0, 404);
    let mut webp = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
    webp.extend([0; 8]);
    let again = c.put_item_picture(&id, "thumbnail", "image/webp", webp).await.unwrap().id;
    assert_ne!(again, thumb, "a new picture is a new id");
    let most = 2 << 20;
    c.put_item_picture(&id, "backdrop", "image/png", png(most - 8)).await.unwrap();
    assert_eq!(refused(c.put_item_picture(&id, "backdrop", "image/png", png(most - 7)).await).0, 413, "at most 2 MB");
    assert_eq!(
        refused(c.put_item_picture(&id, "backdrop", "image/png", b"GIF89a....".to_vec()).await).0,
        415,
        "not by its name but by its bytes"
    );
    assert_eq!(refused(c.put_item_picture(&id, "backdrop", "image/jpeg", png(10)).await).0, 415, "the type must agree");
    assert_eq!(refused(c.put_item_picture(&id, "backdrop", "image/svg+xml", b"<svg/>".to_vec()).await).0, 415);
    assert_eq!(refused(c.put_item_picture(&id, "primary", "image/png", png(10)).await).0, 400, "a bad kind");
    assert_eq!(refused(c.delete_item_picture(&id, "primary").await).0, 400, "a bad kind");
    assert_eq!(refused(c.put_item_picture("nope", "poster", "image/png", png(10)).await).0, 404);
    c.delete_item_picture(&id, "poster").await.unwrap();
    assert_eq!(refused(c.delete_item_picture(&id, "poster").await).0, 404);
    let pictures = c.get_item(&id, &GetItemParams::default()).await.unwrap().pictures.unwrap();
    assert_eq!(pictures.poster, None, "delete removes the id");
    assert!(pictures.backdrop.is_some() && pictures.thumbnail.is_some());
    c.delete_item(&id).await.unwrap();
    assert_eq!(refused(c.delete_item(&id).await).0, 404);

    // Removing the library takes its items.
    c.put_library_items(&lib.id, &vec![entry("tv://x", "X")]).await.unwrap();
    c.delete_library(&lib.id).await.unwrap();
    assert!(!c.list_libraries().await.unwrap().libraries.iter().any(|l| l.id == lib.id));
    assert!(items(&lib.id).await.is_empty());

    // It takes library.write, which a person who isn't an administrator doesn't have through the module.
    let reader = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(
        refused(reader.create_library(&LibraryNew { name: "A".into(), kind: "a".into(), ..Default::default() }).await),
        (403, "WM2003".into())
    );
    assert_eq!(
        refused(h.client(Some(&sam())).create_library(&LibraryNew { name: "A".into(), kind: "a".into(), ..Default::default() }).await),
        (403, "WM2003".into())
    );
    assert!(
        h.client(Some(&people()[0])).create_library(&LibraryNew { name: "A".into(), kind: "a".into(), ..Default::default() }).await.is_ok()
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn held_libraries_are_there_next_time() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(&everything(), json!({}), |o| o.keep = Some(k.clone()));
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Channels".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    let ids = c.put_library_items(&lib.id, &vec![entry("tv://one", "One")]).await.unwrap();
    h.stop().await;
    drop(h);
    let (_e, h) = start(&everything(), json!({}), |o| o.keep = Some(k.clone()));
    let c = h.client(None);
    let back = c.list_libraries().await.unwrap().libraries.into_iter().find(|l| l.id == lib.id).unwrap();
    assert_eq!((back.name.as_str(), back.kind.as_str(), back.created_at), (lib.name.as_str(), lib.kind.as_str(), lib.created_at));
    assert!(back.item_count > 0, "it counts its items");
    assert_eq!(c.get_item(&ids[0].id, &GetItemParams::default()).await.unwrap().title, "One");
    let again = c.put_library_items(&lib.id, &vec![entry("tv://one", "One")]).await.unwrap();
    assert_eq!(again[0].id, ids[0].id);
    let next = c.create_library(&LibraryNew { name: "More".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    assert_ne!(next.id, lib.id, "ids don't repeat");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_a_module_set_are_there_next_time() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(&everything(), json!({}), |o| o.keep = Some(k.clone()));
    let c = h.client(None);
    let lib = c.create_library(&LibraryNew { name: "Channels".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    let ids = c.put_library_items(&lib.id, &vec![entry("tv://one", "One"), entry("tv://two", "Two")]).await.unwrap();
    let poster = c.put_item_picture(&ids[0].id, "poster", "image/png", png(10)).await.unwrap().id;
    let gone = c.put_item_picture(&ids[1].id, "logo", "image/png", png(4)).await.unwrap().id;
    c.delete_item_picture(&ids[1].id, "logo").await.unwrap();
    h.stop().await;
    drop(h);
    let (_e, h) = start(&everything(), json!({}), |o| o.keep = Some(k.clone()));
    let c = h.client(None);
    let got = c.get_item(&ids[0].id, &GetItemParams::default()).await.unwrap().pictures.unwrap();
    assert_eq!(got.poster.as_deref(), Some(poster.as_str()), "the id is kept");
    let bytes = c.get_picture(&poster, HeaderMap::new()).await.unwrap();
    assert_eq!(bytes.headers()["content-type"], "image/png");
    assert_eq!(to_bytes(bytes.into_body(), 1 << 20).await.unwrap().len(), 18, "and so are the bytes");
    assert_eq!(refused(c.get_picture(&gone, HeaderMap::new()).await).0, 404, "a removed one stays removed");
    let next = c.put_item_picture(&ids[0].id, "backdrop", "image/png", png(1)).await.unwrap().id;
    assert!(next.parse::<u64>().unwrap() > poster.parse::<u64>().unwrap(), "ids don't repeat");
    c.delete_item(&ids[0].id).await.unwrap();
    assert!(!k.join("pictures").join(&poster).exists(), "an item that goes takes its pictures");
    h.stop().await;
}

async fn wait(h: &WittyHost, key: &str) {
    for _ in 0..250 {
        if h.stored().contains(&key.to_owned()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it never came: {:?}", h.record().since(0));
}

fn start_play(kind: &str, person: &str) -> PlayStart {
    serde_json::from_value(json!({"kind": kind, "title": "Something", "person": person})).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_refuses_and_stops_play_that_isnt_allowed() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let s = c.start_session(&PlayStart { item: Some("1".into()), ..start_play("video", "2") }).await.unwrap();
    assert!(!s.session.is_empty());
    c.change_session(&s.session, &PlayChange { position: Some(30.5), ..Default::default() }).await.unwrap();
    c.change_session(&s.session, &serde_json::from_value(json!({"state": "paused"})).unwrap()).await.unwrap();
    c.change_session(&s.session, &serde_json::from_value(json!({})).unwrap()).await.unwrap();
    assert_eq!(refused(c.change_session(&s.session, &PlayChange { position: Some(-1.0), ..Default::default() }).await).0, 400);
    assert_eq!(refused(c.change_session("nope", &PlayChange::default()).await).0, 404);
    c.end_session(&s.session).await.unwrap();
    assert_eq!(refused(c.end_session(&s.session).await).0, 404);
    assert_eq!(refused(c.change_session(&s.session, &PlayChange::default()).await).0, 404);
    assert_eq!(refused(c.start_session(&PlayStart { item: Some("nope".into()), ..start_play("video", "2") }).await).0, 404);
    assert_eq!(refused(c.start_session(&PlayStart { title: " ".into(), ..start_play("video", "2") }).await).0, 400);
    assert_eq!(refused(c.start_session(&start_play("video", "99")).await).0, 404);
    for kind in ["music", "read", "game"] {
        assert!(c.start_session(&start_play(kind, "2")).await.is_ok(), "{kind}");
    }
    assert_eq!(h.plays().len(), 3);

    // A person acts for themselves.
    let r = h.client(Some(&sam())).start_session(&start_play("video", "3")).await;
    assert_eq!(refused(r), (403, "WM2003".into()));
    assert!(h.client(Some(&sam())).start_session(&start_play("video", "2")).await.is_ok());

    // Robin: no games, and an hour of screen time.
    assert_eq!(refused(c.start_session(&start_play("game", "3")).await), (403, "WM4013".into()));
    let robin = c.start_session(&start_play("video", "3")).await.unwrap();
    h.spend_screen_time("3", 1800.0);
    assert!(h.plays().iter().any(|p| p.0 == robin.session), "half the time is left");
    h.spend_screen_time("3", 1800.0);
    wait(&h, "stopped").await;
    assert!(!h.plays().iter().any(|p| p.0 == robin.session), "the server ended it");
    let heard = delivered(&h, "session.stopped", 1).await;
    assert_eq!(heard[0], json!({"session": robin.session, "reason": "screen-time"}));
    assert_eq!(refused(c.start_session(&start_play("music", "3")).await), (403, "WM4012".into()));
    assert!(c.start_session(&start_play("music", "2")).await.is_ok(), "others are fine");

    // Signed out.
    let before = h.plays().len();
    h.sign_out("2");
    assert!(h.plays().len() < before && h.plays().iter().all(|p| p.1 != "2"));
    assert_eq!(refused(c.start_session(&start_play("video", "2")).await), (403, "WM4014".into()));
    assert_eq!(
        refused(h.client_with(None, &caps(&["library.read"])).start_session(&start_play("video", "1")).await),
        (403, "WM2003".into())
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_audit_trail_holds_the_modules_own_rows() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let add = |action: &str, target: Option<&str>, detail: Option<&str>, person: Option<&str>| {
        let b = AuditEntry {
            action: action.into(),
            target: target.map(Into::into),
            detail: detail.map(Into::into),
            person: person.map(Into::into),
        };
        let c = c.clone();
        async move { c.add_audit(&b).await }
    };
    add("channel.record", Some("channel-4"), Some("Started a recording"), Some("2")).await.unwrap();
    add("tuner.lock", None, None, None).await.unwrap();
    add("a", None, None, None).await.unwrap();
    add(&format!("a.{}", "b".repeat(62)), None, None, None).await.unwrap();
    add("x", None, Some(&"d".repeat(2048)), None).await.unwrap();
    for (what, r) in [
        ("capitals", add("Channel.record", None, None, None).await),
        ("a space", add("channel record", None, None, None).await),
        ("a dash", add("channel-record", None, None, None).await),
        ("an empty part", add("channel..record", None, None, None).await),
        ("a trailing dot", add("channel.", None, None, None).await),
        ("nothing", add("", None, None, None).await),
        ("a digit first", add("1a", None, None, None).await),
        ("65 characters", add(&format!("a.{}", "b".repeat(63)), None, None, None).await),
        ("a long detail", add("x", None, Some(&"d".repeat(2049)), None).await),
        ("a long target", add("x", Some(&"t".repeat(257)), None, None).await),
        ("an unknown person", add("x", None, None, Some("99")).await),
    ] {
        assert!(r.is_err(), "{what}");
    }
    let page = c.list_audit(&ListAuditParams { limit: Some(2), cursor: None }).await.unwrap();
    assert_eq!(page.rows.len(), 2);
    assert_eq!(page.rows[0].action, "x", "newest first");
    let rest = c.list_audit(&ListAuditParams { limit: Some(10), cursor: page.next.clone() }).await.unwrap();
    assert_eq!((rest.rows.len(), rest.next), (3, None));
    assert_eq!(rest.rows[2].action, "channel.record");
    assert_eq!((rest.rows[2].target.as_deref(), rest.rows[2].person.as_deref()), (Some("channel-4"), Some("2")));
    // A person's call is written with the person.
    h.client(Some(&sam())).add_audit(&AuditEntry { action: "who".into(), ..Default::default() }).await.unwrap();
    assert_eq!(c.list_audit(&ListAuditParams::default()).await.unwrap().rows[0].person.as_deref(), Some("2"));
    let r = h.client(Some(&sam())).add_audit(&AuditEntry { action: "who".into(), person: Some("3".into()), ..Default::default() }).await;
    assert_eq!(refused(r), (403, "WM2003".into()));
    assert_eq!(
        refused(h.client_with(None, &caps(&["library.read"])).add_audit(&AuditEntry { action: "a".into(), ..Default::default() }).await),
        (403, "WM2003".into())
    );
    assert_eq!(
        refused(h.client_with(None, &caps(&["library.read"])).list_audit(&ListAuditParams::default()).await),
        (403, "WM2003".into())
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_feature_answers_as_its_contract_says() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let say = |call: &str, body: Value| {
        let (c, call) = (c.clone(), call.to_owned());
        async move { c.call_feature("example.echo", &call, &body).await }
    };
    assert_eq!(say("echo", json!({"text": "hi"})).await.unwrap(), json!({"text": "hi", "length": 2}));
    assert_eq!(refused(say("nope", json!({})).await).0, 404, "not a call of the contract");
    assert_eq!(refused(say("echo", json!({"text": 1})).await), (400, "WM3002".into()));
    assert_eq!(refused(say("echo", json!({})).await), (400, "WM3002".into()));
    assert_eq!(refused(say("echo", json!({"text": "ok", "more": 1})).await).0, 400);
    assert_eq!(refused(say("echo", json!({"text": "bad"})).await), (502, "WM3006".into()), "an answer that doesn't fit");
    assert_eq!(refused(c.call_feature("other.thing", "echo", &json!({})).await).0, 404);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stream_is_recorded_to_a_file_until_it_ends() {
    let mut perms = everything();
    perms.push(permission("files.write"));
    perms.push(permission("files.read"));
    let (_d, h) = start(&perms, json!({"settings": "settings.json"}), |_| {});
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let rec = |to: &str| tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "output": {"format": "mpegts", "to": to}}));
    // Into the data folder, then into the folder an administrator picked.
    let one = c.transcode(&rec("data:recordings/1.ts")).await.unwrap();
    assert_eq!(one.url, "data:recordings/1.ts");
    assert!(h.data().join("recordings/1.ts").is_file());
    // Not inside the module's or the host's own folders.
    let elsewhere = tempfile::tempdir().unwrap();
    let picked = elsewhere.path().join("dvr");
    h.set_settings(BTreeMap::from([("dvrFolder".to_owned(), json!(picked.to_string_lossy()))])).unwrap();
    let two = c.transcode(&rec("folder:dvrFolder/news/2.ts")).await.unwrap();
    assert_eq!(two.url, "folder:dvrFolder/news/2.ts");
    assert!(picked.join("news/2.ts").is_file());
    assert_eq!(h.recordings().len(), 2);
    // Ended by the module: stopped. Ended by the stream: done.
    c.end_transcode(one.session.as_ref().unwrap()).await.unwrap();
    wait(&h, "ended").await;
    let ended = |h: &WittyHost| {
        h.record().since(0).into_iter().filter(|e| e.data["type"] == "transcode.ended").map(|e| e.data["data"].clone()).collect::<Vec<_>>()
    };
    // The record of the delivery is made just after the module answered.
    for _ in 0..250 {
        if !ended(&h).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(ended(&h), [json!({"session": one.session, "reason": "stopped"})]);
    assert!(h.end_recording(two.session.as_ref().unwrap(), "done"));
    assert!(!h.end_recording(two.session.as_ref().unwrap(), "done"), "once");
    assert!(h.recordings().is_empty());
    for (what, bad) in [
        ("to a stream", rec("stream")),
        ("not a stream source", tr(json!({"item": "1", "output": {"format": "mpegts", "to": "data:a.ts"}}))),
        (
            "live",
            tr(
                json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "live": {"window": 60}, "output": {"format": "mpegts", "to": "data:a.ts"}}),
            ),
        ),
        ("a read-only folder", rec("folder:photos/a.ts")),
        ("no such setting", rec("folder:nope/a.ts")),
        ("no path", rec("folder:dvrFolder")),
        (
            "with a rate",
            tr(
                json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "output": {"format": "mpegts", "sampleRate": 48000, "to": "data:a.ts"}}),
            ),
        ),
        (
            "audio to a folder",
            tr(json!({"item": "4", "profile": "audio-file", "output": {"format": "aac", "to": "folder:dvrFolder/a.aac"}})),
        ),
    ] {
        assert_eq!(refused(c.transcode(&bad).await).0, 400, "{what}");
    }
    assert_eq!(refused(c.transcode(&rec("folder:dvrFolder/../a.ts")).await), (400, "WM4010".into()));
    let no_write = h.client_with(None, &caps(&["transcode", "data", "network"]));
    assert_eq!(refused(no_write.transcode(&rec("folder:dvrFolder/a.ts")).await), (403, "WM2003".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_another_process_answers_starts_it_on_the_call() {
    let processes = json!({"processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}},
        "java": {"run": "on-demand", "limits": {"memory": "800MB", "cpu": 0.9}, "permissions": []}}});
    let (_d, h) = start(&everything(), processes, |_| {});
    let t = h.client(None).create_ticket(&TicketRequest { path: "/".into(), ttl: 60, person: None }).await.unwrap();
    let by = |a: &axum::response::Response| a.headers()["x-process"].to_str().unwrap().to_owned();
    let other = h.request(None, req(&format!("/other?{}", t.query), None)).await.unwrap();
    assert_eq!(by(&other), "java", "x-witty-process names who answers");
    let hls = h.request(None, req(&format!("/hls/a?{}", t.query), None)).await.unwrap();
    assert_eq!(by(&hls), "main", "the others stay with main");
    h.stop().await;
}

/// A module points an item at its own player: on items it holds or identified, with its own route.
#[tokio::test(flavor = "multi_thread")]
async fn a_play_route_is_the_modules_own_on_its_own_items() {
    use witty::host::PlayRoute;
    let (_d, h) = start(&everything(), json!({}), |o| *o = o.clone().identified(&["7"]));
    let c = h.client(None);
    let route = |r: &str| PlayRoute { route: r.into() };
    let shown = async |id: &str| c.get_item(id, &GetItemParams::default()).await.unwrap().play_route;
    // An identified item, from one of the server's libraries.
    c.set_play_route("7", &route("/play/disc/test/7?mode=title")).await.unwrap();
    assert_eq!(shown("7").await.as_deref(), Some("/play/disc/test/7?mode=title"));
    let listed = c.list_items(&ListItemsParams::default()).await.unwrap().items;
    assert_eq!(listed.iter().find(|i| i.id == "7").unwrap().play_route.as_deref(), Some("/play/disc/test/7?mode=title"));
    c.set_play_route("7", &route("")).await.unwrap();
    assert_eq!(shown("7").await, None, "an empty route clears it");
    // A held item.
    let lib = c.create_library(&LibraryNew { name: "Channels".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    c.put_library_items(&lib.id, &vec![entry("tv://one", "One")]).await.unwrap();
    let held = c.list_items(&ListItemsParams { library: Some(lib.id.clone()), ..Default::default() }).await.unwrap().items[0].id.clone();
    c.set_play_route(&held, &route("/play/channel/test/one")).await.unwrap();
    assert_eq!(shown(&held).await.as_deref(), Some("/play/channel/test/one"));
    // Anything else.
    assert_eq!(refused(c.set_play_route("1", &route("/play/disc/test/1")).await), (403, "WM4009".into()));
    assert_eq!(refused(c.set_play_route("nope", &route("/play/disc/test/1")).await).0, 404);
    for bad in [
        "/play/disc/other/7",
        "/play/disc/test",
        "/play/disc/test/",
        "/play/Disc/test/7",
        "/page/test/7",
        "https://example.com/play/disc/test/7",
        "//example.com/play/disc/test/7",
        "/play/disc/test/../7",
        "/play/disc/test/7#x",
        "/play/disc/test/7 x",
        "/play/disc/test/a\\b",
        &format!("/play/disc/test/{}", "a".repeat(500)),
    ] {
        assert_eq!(refused(c.set_play_route("7", &route(bad)).await), (400, "WM3002".into()), "{bad}");
    }
    assert_eq!(shown("7").await, None, "a refused route changes nothing");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn history_is_recorded_for_a_person_and_shows_as_watched() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let put = |person: &str, position: Option<f64>, done: Option<bool>| HistoryPut { person: person.into(), position, done };
    let watched = |item: &'static str, who: &'static str| {
        let c = h.client(None);
        async move {
            let i = c.get_item(item, &GetItemParams { detail: None, watched_by: Some(who.into()) }).await.unwrap();
            i.watched.iter().map(|w| (w.person.parse::<i64>().unwrap(), w.done, w.position)).collect::<Vec<_>>()
        }
    };
    assert_eq!(watched("3", "2,3").await, [(2, false, None), (3, false, None)]);
    c.put_history("3", &put("2", Some(90.5), None)).await.unwrap();
    assert_eq!(watched("3", "2,3").await, [(2, false, Some(90.5)), (3, false, None)], "only that person's");
    // What is left out stays: done is set and the position is kept.
    c.put_history("3", &put("2", None, Some(true))).await.unwrap();
    assert_eq!(watched("3", "2").await, [(2, true, Some(90.5))]);
    // It writes over what was made up.
    c.put_history("1", &put("2", None, Some(false))).await.unwrap();
    assert_eq!(watched("1", "2").await, [(2, false, None)]);

    assert_eq!(refused(c.put_history("3", &put("2", None, None)).await).0, 400);
    assert_eq!(refused(c.put_history("3", &put("2", Some(-1.0), None)).await).0, 400);
    assert_eq!(refused(c.put_history("no-such-item", &put("2", Some(1.0), None)).await).0, 404);
    assert_eq!(refused(c.put_history("3", &put("99", Some(1.0), None)).await).0, 404);
    // A module that may only read history can't write it.
    let reads = h.client_with(None, &caps(&["history.read", "library.read"]));
    assert_eq!(refused(reads.put_history("3", &put("2", Some(5.0), None)).await), (403, "WM2003".into()));
    assert_eq!(watched("3", "2").await, [(2, true, Some(90.5))]);
    h.stop().await;
}

/// A module that only described an item may set its route while no other module's route is there.
#[tokio::test(flavor = "multi_thread")]
async fn a_describing_module_leaves_another_modules_play_route() {
    use witty::host::PlayRoute;
    let (_d, h) = start(&everything(), json!({}), |o| {
        *o = o.clone().described(&["7", "8"]).identified(&["9"]).play_route_by("8", "other", "/play/disc/other/8").play_route_by(
            "9",
            "other",
            "/play/disc/other/9",
        );
    });
    let c = h.client(None);
    let route = |r: &str| PlayRoute { route: r.into() };
    let shown = async |id: &str| c.get_item(id, &GetItemParams::default()).await.unwrap().play_route;
    // None there: the describer may set it, and change and clear its own.
    c.set_play_route("7", &route("/play/disc/test/7")).await.unwrap();
    c.set_play_route("7", &route("/play/disc/test/7?mode=menu")).await.unwrap();
    assert_eq!(shown("7").await.as_deref(), Some("/play/disc/test/7?mode=menu"));
    c.set_play_route("7", &route("")).await.unwrap();
    assert_eq!(shown("7").await, None);
    // Another module's: refused, naming it, and left as it was.
    let p = c.set_play_route("8", &route("/play/disc/test/8")).await.unwrap_err();
    assert_eq!((p.status, p.code.as_str()), (403, "WM4009"));
    assert!(p.detail.contains("other"), "{}", p.detail);
    assert_eq!(refused(c.set_play_route("8", &route("")).await), (403, "WM4009".into()), "nor cleared");
    assert_eq!(shown("8").await.as_deref(), Some("/play/disc/other/8"));
    // The module that identified an item replaces anyone's.
    c.set_play_route("9", &route("/play/disc/test/9")).await.unwrap();
    assert_eq!(shown("9").await.as_deref(), Some("/play/disc/test/9"));
    h.stop().await;
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn put_wake(at: i64, process: Option<&str>) -> witty::host::WakePut {
    serde_json::from_value(json!({"at": at, "process": process})).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_starts_the_module_and_says_so() {
    let more = json!({"processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}},
        "java": {"run": "on-demand", "limits": {"memory": "800MB", "cpu": 0.9}, "permissions": []}}});
    let (_d, h) = start(&everything(), more, |_| {});
    let c = h.client(None);
    let at = now() + 3600;
    c.put_wake("start-recording", &put_wake(at, None)).await.unwrap();
    c.put_wake("other-one", &put_wake(at + 60, Some("java"))).await.unwrap();
    assert_eq!(h.wakes().len(), 2);
    // Putting a key again moves it.
    c.put_wake("start-recording", &put_wake(at + 5, None)).await.unwrap();
    assert_eq!(h.wakes()["start-recording"].at, at + 5);
    c.delete_wake("other-one").await.unwrap();
    assert_eq!(refused(c.delete_wake("other-one").await), (404, "WM4001".into()));
    // What isn't a wake.
    let far = now() + 366 * 86_400 + 60;
    for (what, key, body) in [
        ("in the past", "a", put_wake(now() - 5, None)),
        ("now", "a", put_wake(now(), None)),
        ("too far ahead", "a", put_wake(far, None)),
        ("an upper case key", "A", put_wake(at, None)),
        ("a key with a space", "a%20b", put_wake(at, None)),
        ("a key that is too long", &"a".repeat(65), put_wake(at, None)),
    ] {
        assert_eq!(refused(c.put_wake(key, &body).await), (400, "WM3002".into()), "{what}");
    }
    assert_eq!(refused(c.put_wake("a", &put_wake(at, Some("nope"))).await), (400, "WM1005".into()));
    let no_jobs = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(no_jobs.put_wake("a", &put_wake(at, None)).await), (403, "WM2003".into()));
    // At most 64.
    for n in 1..64 {
        c.put_wake(&format!("w{n}"), &put_wake(at, None)).await.unwrap();
    }
    assert_eq!(h.wakes().len(), 64);
    assert_eq!(refused(c.put_wake("one-too-many", &put_wake(at, None)).await), (409, "WM4022".into()));
    c.put_wake("w1", &put_wake(at + 1, None)).await.unwrap();
    for n in 1..64 {
        c.delete_wake(&format!("w{n}")).await.unwrap();
    }
    // Not yet due: nothing fires. Due: it starts the module, tells it, and is gone.
    assert_eq!(h.fire_wakes(at).await, 0);
    assert!(h.processes()["main"].state() != ProcessState::Running);
    c.put_wake("via-java", &put_wake(at + 10, Some("java"))).await.unwrap();
    assert_eq!(h.fire_wakes(at + 5).await, 1);
    wait(&h, "woke-start-recording").await;
    assert_eq!(h.wakes().keys().collect::<Vec<_>>(), ["via-java"]);
    assert_eq!(h.fire_wakes(at + 10).await, 1);
    wait(&h, "woke-via-java").await;
    assert!(h.wakes().is_empty());
    assert_eq!(h.processes()["java"].state(), ProcessState::Running, "the process the wake names was started");
    let heard = delivered(&h, "wake.due", 2).await;
    assert_eq!(heard, [json!({"key": "start-recording", "at": at + 5}), json!({"key": "via-java", "at": at + 10})]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wake_comes_by_itself_and_one_that_passed_while_the_host_was_off_comes_at_start() {
    let keep = tempfile::tempdir().unwrap();
    // The host was off when this one came due.
    std::fs::write(keep.path().join("host.json"), json!({"wakes": {"missed": {"at": 1, "process": ""}}}).to_string()).unwrap();
    let path = keep.path().to_path_buf();
    let (_d, h) = start(&everything(), json!({}), move |o| o.keep = Some(path));
    wait(&h, "woke-missed").await;
    assert!(h.wakes().is_empty());
    let kept: Value = serde_json::from_slice(&std::fs::read(keep.path().join("host.json")).unwrap()).unwrap();
    assert_eq!(kept["wakes"], json!({}), "it is gone from what is kept, too");
    // One set for two seconds on comes when it is time, with nobody to ring the timer.
    let c = h.client(None);
    let at = now() + 2;
    c.put_wake("soon", &put_wake(at, None)).await.unwrap();
    let kept: Value = serde_json::from_slice(&std::fs::read(keep.path().join("host.json")).unwrap()).unwrap();
    assert_eq!(kept["wakes"]["soon"]["at"], at, "a wake is kept");
    wait_for(&h, "woke-soon", 120).await;
    assert!(now() >= at);
    h.stop().await;
}

async fn wait_for(h: &WittyHost, key: &str, tries: usize) {
    for _ in 0..tries {
        if h.stored().contains(&key.to_owned()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("it never came: {:?}", h.record().since(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_from_a_feature_goes_to_a_folder_and_on_at_its_end() {
    let handler: witty_host::FeatureHandler = std::sync::Arc::new(|_, _| Ok(json!({"rain": true})));
    let more = json!({"settings": "settings.json", "uses": [{"name": "example.weather", "range": ">=1.0.0"}]});
    let route = vec![0x47, 9, 8, 7];
    let (_d, h) = start(&with_files(), more, |o| {
        *o = o.clone().provide("example.weather", weather(), handler).provide_route("example.weather", "/stream/1", route.clone());
    });
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let elsewhere = tempfile::tempdir().unwrap();
    let picked = elsewhere.path().join("dvr");
    h.set_settings(BTreeMap::from([("dvrFolder".to_owned(), json!(picked.to_string_lossy()))])).unwrap();
    let rec = |append: bool| {
        tr(
            json!({"feature": {"name": "example.weather", "route": "/stream/1"}, "output": {"format": "mpegts", "to": "folder:dvrFolder/show.ts", "append": append}}),
        )
    };
    let one = c.transcode(&rec(false)).await.unwrap();
    assert_eq!(one.url, "folder:dvrFolder/show.ts");
    c.end_transcode(one.session.as_ref().unwrap()).await.unwrap();
    assert_eq!(std::fs::read(picked.join("show.ts")).unwrap(), route);
    let two = c.transcode(&rec(true)).await.unwrap();
    assert_eq!(std::fs::read(picked.join("show.ts")).unwrap(), [route.clone(), route.clone()].concat(), "it went on at the end");
    c.end_transcode(two.session.as_ref().unwrap()).await.unwrap();
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_can_go_on_at_the_end_of_its_file() {
    let (_d, h) = start(&with_files(), json!({"settings": "settings.json"}), |_| {});
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let elsewhere = tempfile::tempdir().unwrap();
    let picked = elsewhere.path().join("dvr");
    h.set_settings(BTreeMap::from([("dvrFolder".to_owned(), json!(picked.to_string_lossy()))])).unwrap();
    let rec = |to: &str, append: Value| {
        tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "output": {"format": "mpegts", "to": to, "append": append}}))
    };
    // There is nothing to go on at yet.
    assert_eq!(refused(c.transcode(&rec("folder:dvrFolder/show.ts", json!(true))).await), (404, "WM4001".into()));
    assert!(!picked.join("show.ts").exists(), "and nothing was made");
    // Two sessions, one file.
    let one = c.transcode(&rec("folder:dvrFolder/show.ts", json!(false))).await.unwrap();
    c.end_transcode(one.session.as_ref().unwrap()).await.unwrap();
    let first = std::fs::read(picked.join("show.ts")).unwrap();
    let two = c.transcode(&rec("folder:dvrFolder/show.ts", json!(true))).await.unwrap();
    assert_eq!(two.url, "folder:dvrFolder/show.ts");
    let both = std::fs::read(picked.join("show.ts")).unwrap();
    assert!(both.starts_with(&first) && both.len() > first.len(), "the second went on at the end of the first");
    // Without append, it starts the file again.
    let three = c.transcode(&rec("folder:dvrFolder/show.ts", Value::Null)).await.unwrap();
    assert_eq!(std::fs::read(picked.join("show.ts")).unwrap(), first);
    drop((two, three));
    // append is for mpegts to a folder, and only that.
    for (what, bad) in [
        ("to the data folder", rec("data:a.ts", json!(true))),
        ("to a stream", rec("stream", json!(true))),
        (
            "audio",
            tr(json!({"item": "4", "profile": "audio-file", "output": {"format": "aac", "to": "folder:dvrFolder/a.aac", "append": true}})),
        ),
        ("a playlist", tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "output": {"format": "hls", "append": true}}))),
    ] {
        assert_eq!(refused(c.transcode(&bad).await), (400, "WM3002".into()), "{what}");
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_space_of_a_folders_volume_is_the_computers_own() {
    let (_d, h) = start(&with_files(), json!({"settings": "settings.json"}), |_| {});
    let c = h.client(None);
    // Unset (the data folder, as an empty value says), then set to a folder that isn't made yet.
    assert_eq!(refused(c.get_folder_space("dvrFolder").await), (404, "WM4001".into()));
    assert_eq!(refused(c.get_folder_space("photos").await).0, 404);
    let elsewhere = tempfile::tempdir().unwrap();
    let picked = elsewhere.path().join("dvr/not/made/yet");
    h.set_settings(BTreeMap::from([("dvrFolder".to_owned(), json!(picked.to_string_lossy()))])).unwrap();
    h.set_settings(BTreeMap::from([("photos".to_owned(), json!(elsewhere.path().to_string_lossy()))])).unwrap();
    let a = c.get_folder_space("dvrFolder").await.unwrap();
    assert!(a.total > 0 && a.free >= 0 && a.free <= a.total, "{a:?}");
    // The same volume gives the same total, whether the module may write the folder or only read it.
    let read_only = h.client_with(None, &caps(&["files.read"]));
    assert_eq!(read_only.get_folder_space("photos").await.unwrap().total, a.total);
    let write_only = h.client_with(None, &caps(&["files.write"]));
    assert_eq!(write_only.get_folder_space("dvrFolder").await.unwrap().total, a.total);
    // Not a folder setting, nor a setting at all.
    assert_eq!(refused(c.get_folder_space("nickname").await), (400, "WM3002".into()));
    assert_eq!(refused(c.get_folder_space("nope").await), (400, "WM3002".into()));
    let neither = h.client_with(None, &caps(&["library.read", "data"]));
    assert_eq!(refused(neither.get_folder_space("dvrFolder").await), (403, "WM2003".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_title_is_one_the_disc_has() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let disc = |title: Value| tr(json!({"item": "7", "title": title}));
    let one = c.transcode(&disc(json!(2))).await.unwrap();
    assert_eq!(h.session_titles(one.session.as_ref().unwrap()), Some(vec![2]));
    // Without one, the session has none.
    let plain = c.transcode(&tr(json!({"item": "7"}))).await.unwrap();
    assert_eq!(h.session_titles(plain.session.as_ref().unwrap()), Some(vec![]));
    // In a playout list, each entry has its own, or none.
    let list = tr(json!({"playout": [{"item": "7", "title": 1}, {"item": "1"}, {"item": "7", "title": 2}]}));
    let two = c.transcode(&list).await.unwrap();
    assert_eq!(h.session_titles(two.session.as_ref().unwrap()), Some(vec![1, 2]));
    // A title the disc doesn't have, none at all, a title of something that is no disc, or of no item.
    for (what, bad) in [
        ("no such title", disc(json!(3))),
        ("title 0", disc(json!(0))),
        ("negative", disc(json!(-1))),
        ("an item with no disc detail", tr(json!({"item": "1", "title": 1}))),
        ("a title of a stream", tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "title": 1}))),
        ("no such title in a playout list", tr(json!({"playout": [{"item": "7", "title": 9}]}))),
        ("a title of a non-disc in a playout list", tr(json!({"playout": [{"item": "1", "title": 1}]}))),
    ] {
        assert_eq!(refused(c.transcode(&bad).await), (400, "WM3002".into()), "{what}");
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_process_shows_on_the_tasks_page_goes_when_it_stops() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let put = |title: &str, progress: Option<f64>, detail: Option<&str>| -> witty::host::ActivityPut {
        serde_json::from_value(json!({"title": title, "progress": progress, "detail": detail})).unwrap()
    };
    c.put_activity("scan-guide", &put("Reading the guide", Some(0.25), Some("channel 4 of 16"))).await.unwrap();
    c.put_activity("clean-up", &put("Cleaning up", None, None)).await.unwrap();
    let all = h.activities();
    assert_eq!(all.len(), 2);
    let scan = all.iter().find(|a| a.key == "scan-guide").unwrap();
    assert_eq!(
        (scan.title.as_str(), scan.progress, scan.detail.as_deref(), scan.process.as_str()),
        ("Reading the guide", Some(0.25), Some("channel 4 of 16"), "main")
    );
    // Putting a key again changes it.
    c.put_activity("scan-guide", &put("Reading the guide", Some(0.5), None)).await.unwrap();
    assert_eq!(h.activities().iter().find(|a| a.key == "scan-guide").unwrap().progress, Some(0.5));
    assert_eq!(h.activities().len(), 2);
    c.delete_activity("clean-up").await.unwrap();
    c.delete_activity("clean-up").await.unwrap();
    assert_eq!(h.activities().len(), 1);
    // What doesn't fit.
    let long = "x".repeat(101);
    let longer = "x".repeat(201);
    for (what, key, body) in [
        ("no title", "a", put("", None, None)),
        ("a long title", "a", put(&long, None, None)),
        ("a long detail", "a", put("A", None, Some(&longer))),
        ("progress over 1", "a", put("A", Some(1.5), None)),
        ("progress under 0", "a", put("A", Some(-0.1), None)),
        ("a bad key", "A b", put("A", None, None)),
    ] {
        assert_eq!(refused(c.put_activity(key, &body).await), (400, "WM3002".into()), "{what}");
    }
    c.put_activity("edge", &put(&"A".repeat(100), Some(1.0), Some(&"y".repeat(200)))).await.unwrap();
    c.delete_activity("edge").await.unwrap();
    let no_jobs = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(no_jobs.put_activity("a", &put("A", None, None)).await), (403, "WM2003".into()));
    // At most 16.
    for n in 1..16 {
        c.put_activity(&format!("a{n}"), &put("Busy", None, None)).await.unwrap();
    }
    assert_eq!(h.activities().len(), 16);
    assert_eq!(refused(c.put_activity("one-too-many", &put("Busy", None, None)).await), (409, "WM4023".into()));
    c.put_activity("a1", &put("Still busy", None, None)).await.unwrap();
    // The process crashes: what it showed is gone.
    h.processes()["main"].crash();
    for _ in 0..100 {
        if h.activities().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(h.activities().is_empty(), "{:?}", h.activities());
    // Or is stopped.
    c.put_activity("again", &put("Again", None, None)).await.unwrap();
    assert_eq!(h.activities().len(), 1);
    h.processes()["main"].stop().await;
    assert!(h.activities().is_empty());
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_given_to_an_item_checks_its_titles() {
    let files = vec![("BDMV/index.bdmv".to_owned(), b"INDX0200".to_vec()), ("BDMV/STREAM/00001.m2ts".to_owned(), vec![1; 100])];
    let (_d, h) = start(&everything(), json!({}), |o| {
        *o = o
            .clone()
            .item_files("21", "105", "disc", "Sample added disc", files)
            .disc("21", &[(1, 5400.0), (3, 600.0)], true)
            // A made-up item gets one too.
            .disc("1", &[(2, 90.0)], false);
    });
    let c = h.client(None);
    let detail = |id: &str| {
        let (c, id) = (c.clone(), id.to_owned());
        async move { c.get_item(&id, &GetItemParams { detail: Some(true), watched_by: None }).await.unwrap().detail.unwrap().disc.unwrap() }
    };
    let d = detail("21").await;
    assert_eq!(
        (d.encrypted, d.main_title, d.titles.iter().map(|t| (t.id, t.duration)).collect::<Vec<_>>()),
        (true, Some(1), vec![(1, 5400.0), (3, 600.0)])
    );
    assert_eq!(detail("1").await.titles.len(), 1);
    let one = c.transcode(&tr(json!({"item": "21", "title": 3}))).await.unwrap();
    assert_eq!(h.session_titles(one.session.as_ref().unwrap()), Some(vec![3]));
    let list = c.transcode(&tr(json!({"playout": [{"item": "21", "title": 1}, {"item": "1", "title": 2}]}))).await.unwrap();
    assert_eq!(h.session_titles(list.session.as_ref().unwrap()), Some(vec![1, 2]));
    assert_eq!(refused(c.transcode(&tr(json!({"item": "21", "title": 2}))).await).0, 400, "the disc has no title 2");
    assert_eq!(refused(c.transcode(&tr(json!({"item": "2", "title": 1}))).await).0, 400, "a film has no disc detail");
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playout_title_is_a_title_id_not_a_position() {
    // Ids as a disc module gives them: not 0 to n, and not in order.
    let (_d, h) = start(&everything(), json!({}), |o| *o = o.clone().disc("1", &[(7, 5400.0), (3, 600.0), (0, 30.0)], false));
    let c = h.client(None);
    let list = |title: i64| tr(json!({"playout": [{"item": "1", "title": title}]}));
    for id in [7, 3, 0] {
        let s = c.transcode(&list(id)).await.unwrap();
        assert_eq!(h.session_titles(s.session.as_ref().unwrap()), Some(vec![id]), "title {id}");
    }
    // 1 and 2 would be positions in the list; neither is an id the disc has.
    for missing in [1, 2, 5] {
        assert_eq!(refused(c.transcode(&list(missing)).await), (400, "WM3002".into()), "title {missing}");
    }
    assert_eq!(refused(c.transcode(&tr(json!({"item": "1", "title": 2}))).await).0, 400, "the request's title is an id too");
    assert!(c.transcode(&tr(json!({"item": "1", "title": 7}))).await.is_ok());
    h.stop().await;
}

fn weather() -> Value {
    json!({"name": "example.weather", "version": "1.0.0",
        "calls": [{"name": "forecast",
            "request": {"type": "object", "required": ["city"], "additionalProperties": false, "properties": {"city": {"type": "string"}}},
            "response": {"type": "object", "required": ["rain"], "additionalProperties": false, "properties": {"rain": {"type": "boolean"}}},
            "examples": [{"request": {"city": "A"}, "response": {"rain": true}}]}],
        "events": [{"type": "rain-started", "data": {"type": "object", "required": ["city"], "properties": {"city": {"type": "string"}}}}]})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provided_feature_answers_the_module_and_sends_its_events() {
    assert_eq!(witty_schemas::check_feature(&weather()), []);
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    let handler: witty_host::FeatureHandler = std::sync::Arc::new(move |call, request| {
        log.lock().unwrap().push((call.to_owned(), request.clone()));
        match request["city"].as_str() {
            Some("Sampleton") => Ok(json!({"rain": true})),
            Some("Wrong") => Ok(json!({"rain": "yes"})),
            _ => Err(Problem::new(404, "WM3001", "Not found", "no such city")),
        }
    });
    let more =
        json!({"uses": [{"name": "example.weather", "range": ">=1.0.0"}], "events": {"subscribe": ["example.weather.rain-started"]}});
    let (_d, h) = start(&everything(), more, |o| *o = o.clone().provide("example.weather", weather(), handler));
    let c = h.client(None);
    let f = c.get_feature("example.weather").await.unwrap();
    assert_eq!((f.version.as_str(), f.provider.as_str()), ("1.0.0", witty_host::FAKE_PROVIDER));
    assert_eq!(c.call_feature("example.weather", "forecast", &json!({"city": "Sampleton"})).await.unwrap(), json!({"rain": true}));
    assert_eq!(refused(c.call_feature("example.weather", "forecast", &json!({"city": 1})).await).0, 400, "a request that doesn't fit");
    assert_eq!(refused(c.call_feature("example.weather", "nope", &json!({})).await).0, 404);
    assert_eq!(refused(c.call_feature("example.weather", "forecast", &json!({"city": "Wrong"})).await), (502, "WM3006".into()));
    assert_eq!(refused(c.call_feature("example.weather", "forecast", &json!({"city": "Nowhere"})).await).0, 404, "the handler's problem");
    assert_eq!(asked.lock().unwrap().len(), 3, "the bad request never got to it");
    // The event goes to the module, which asks the feature in turn.
    h.process("").unwrap().acquire().await.unwrap();
    assert!(h.emit("example.weather", "snow", json!({"city": "X"})).is_err(), "not in the contract");
    assert!(h.emit("example.weather", "rain-started", json!({"city": 1})).is_err(), "not the event's shape");
    assert!(h.emit("example.other", "rain-started", json!({})).is_err(), "not a provided feature");
    h.emit("example.weather", "rain-started", json!({"city": "Sampleton"})).unwrap();
    wait(&h, "weather").await;
    // The record of the delivery is made just after the module answered.
    let mut seen = None;
    for _ in 0..250 {
        seen = h.record().since(0).into_iter().find(|e| e.data["type"] == "example.weather.rain-started");
        if seen.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = seen.expect("the delivery was recorded");
    assert_eq!(seen.data["data"], json!({"city": "Sampleton"}));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_streams_limits_change_at_the_next_segment() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let one = c.transcode(&tr(json!({"item": "1", "maxHeight": 1080}))).await.unwrap().session.unwrap();
    assert_eq!(h.session_limits(&one), Some(witty_host::SessionLimits { max_height: Some(1080), max_kbps: None }));
    let limits = |height: Option<i64>, kbps: Option<i64>| witty::host::TranscodeLimits { max_height: height, max_kbps: kbps };
    c.change_transcode(&one, &limits(None, Some(2500))).await.unwrap();
    assert_eq!(
        h.session_limits(&one),
        Some(witty_host::SessionLimits { max_height: Some(1080), max_kbps: Some(2500) }),
        "what isn't given stays"
    );
    c.change_transcode(&one, &limits(Some(144), Some(100))).await.unwrap();
    c.change_transcode(&one, &limits(Some(4320), Some(200_000))).await.unwrap();
    assert_eq!(h.session_limits(&one), Some(witty_host::SessionLimits { max_height: Some(4320), max_kbps: Some(200_000) }));
    // One timeline and one playlist: the same session, the same segments.
    assert!(h.playlist(&one).unwrap().contains("segment-2.ts") && h.sessions() == [one.clone()]);
    for (what, bad) in [
        ("nothing", limits(None, None)),
        ("too short", limits(Some(143), None)),
        ("too tall", limits(Some(4321), None)),
        ("too little", limits(None, Some(99))),
        ("too much", limits(None, Some(200_001))),
    ] {
        assert_eq!(refused(c.change_transcode(&one, &bad).await), (400, "WM3002".into()), "{what}");
    }
    assert_eq!(
        h.session_limits(&one),
        Some(witty_host::SessionLimits { max_height: Some(4320), max_kbps: Some(200_000) }),
        "refused changes nothing"
    );
    assert_eq!(refused(c.change_transcode("nope", &limits(Some(720), None)).await).0, 404);
    // A recording, a file and an audio stream are not HLS.
    let rec = c
        .transcode(&tr(json!({"stream": {"url": "https://tv.example.com/a.m3u8"}, "output": {"format": "mpegts", "to": "data:r.ts"}})))
        .await
        .unwrap();
    assert_eq!(refused(c.change_transcode(rec.session.as_ref().unwrap(), &limits(Some(720), None)).await), (400, "WM3002".into()));
    let audio = c.transcode(&tr(json!({"item": "4", "profile": "audio-file", "output": {"format": "aac"}}))).await.unwrap();
    assert_eq!(refused(c.change_transcode(audio.session.as_ref().unwrap(), &limits(None, Some(500))).await).0, 400);
    let file =
        c.transcode(&tr(json!({"item": "4", "profile": "audio-file", "output": {"format": "aac", "to": "data:a.aac"}}))).await.unwrap();
    assert!(file.session.is_none(), "a file has no session to change");
    // An ended session is gone; the capability is transcode.
    c.end_transcode(&one).await.unwrap();
    assert_eq!(refused(c.change_transcode(&one, &limits(Some(720), None)).await).0, 404);
    assert_eq!(h.session_limits(&one), None);
    assert_eq!(
        refused(h.client_with(None, &caps(&["jobs"])).change_transcode("a", &limits(Some(720), None)).await),
        (403, "WM2003".into())
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_limits_decide_which_ratings_are_allowed() {
    let mut perms = everything();
    perms.push(permission("users.read"));
    let (_d, h) = start(&perms, json!({}), |_| {});
    let c = h.client(None);
    let rating = |system: &str, value: &str| witty::host::RatingValue { system: system.into(), value: value.into() };
    let ask = |person: i64, ratings: Vec<witty::host::RatingValue>| {
        let c = c.clone();
        async move { c.ratings_allowed(&witty::host::RatingsAllowedRequest { person: person.to_string(), ratings }).await.map(|a| a.allowed) }
    };
    let all = vec![
        rating("us-tv", "TV-Y"),
        rating("us-tv", "TV-Y7"),
        rating("us-tv", "TV-G"),
        rating("us-tv", "TV-PG"),
        rating("us-tv", "TV-14"),
        rating("us-tv", "TV-MA"),
        rating("mpaa", "G"),
        rating("mpaa", "PG"),
        rating("mpaa", "PG-13"),
        rating("mpaa", "R"),
        rating("mpaa", "NC-17"),
        rating("age", "12"),
        rating("age", "13"),
        rating("age", "16"),
    ];
    assert_eq!(ask(1, all.clone()).await.unwrap(), vec![true; all.len()], "an administrator has no ceiling");
    // Sam is under 13 (up to 12), Robin under 16 (up to 15).
    let sam = [true, true, true, true, false, false, true, true, false, false, false, true, false, false];
    assert_eq!(ask(2, all.clone()).await.unwrap(), sam);
    let robin = [true, true, true, true, true, false, true, true, true, false, false, true, true, false];
    assert_eq!(ask(3, all).await.unwrap(), robin);
    // Case doesn't matter; unknown systems and values are for people who aren't limited.
    let odd = vec![
        rating("US-TV", "tv-14"),
        rating("nope", "1"),
        rating("us-tv", "TV-X"),
        rating("age", "twelve"),
        rating("age", "+12"),
        rating("mpaa", ""),
    ];
    assert_eq!(ask(2, odd.clone()).await.unwrap(), [false; 6]);
    assert_eq!(ask(1, odd).await.unwrap(), [true; 6]);
    assert_eq!(ask(3, vec![rating("age", "15"), rating("age", "16")]).await.unwrap(), [true, false], "the order asked");
    // The limits of the request.
    let many = |n: usize| vec![rating("age", "1"); n];
    assert_eq!(ask(2, many(200)).await.unwrap().len(), 200);
    assert_eq!(refused(ask(2, many(201)).await), (400, "WM3002".into()));
    assert_eq!(refused(ask(2, vec![]).await), (400, "WM3002".into()));
    assert_eq!(refused(ask(2, vec![rating(&"a".repeat(33), "1")]).await).0, 400);
    assert_eq!(refused(ask(2, vec![rating("age", &"1".repeat(33))]).await).0, 400);
    assert_eq!(ask(2, vec![rating(&"a".repeat(32), &"1".repeat(32))]).await.unwrap().len(), 1);
    assert_eq!(refused(ask(99, many(1)).await), (404, "WM4001".into()));
    assert_eq!(
        refused(
            h.client_with(None, &caps(&["library.read"]))
                .ratings_allowed(&witty::host::RatingsAllowedRequest { person: "2".into(), ratings: many(1) })
                .await
        ),
        (403, "WM2003".into())
    );
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_says_where_it_is_and_what() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let s = h.client_with(None, &[]).get_server().await.unwrap();
    assert_eq!((s.name.as_str(), s.version.as_str()), ("witty-host", env!("CARGO_PKG_VERSION")));
    assert!(s.address.starts_with("witty-host://") && !s.address.contains(['\\', ' ']), "{}", s.address);
    assert!(!s.logo_consent, "a new server hasn't agreed to download logos");
    h.stop().await;
    let (_d, h) = start(&everything(), json!({}), |o| o.logo_consent = true);
    assert!(h.client_with(None, &[]).get_server().await.unwrap().logo_consent);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_feature_event_is_delivered_as_feature_and_type() {
    let mut perms = everything();
    perms.push(permission("events.emit"));
    let (_d, h) = start(&perms, json!({"events": {"subscribe": ["example.echo.echoed", "transcode.ended"]}}), |_| {});
    h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let emit = |kind: &str, data: Value| witty::host::EmitEvent { r#type: kind.into(), data };
    c.emit_event(&emit("echoed", json!({"length": 3}))).await.unwrap();
    wait(&h, "echoed").await;
    let sent: Vec<Value> = h.record().since(0).into_iter().filter(|e| e.data["type"] == "example.echo.echoed").map(|e| e.data).collect();
    assert!(sent.iter().any(|d| d["data"] == json!({"length": 3})), "{sent:?}");
    // The contract's schema, and the contract's types only.
    assert_eq!(refused(c.emit_event(&emit("echoed", json!({"length": "x"}))).await), (400, "WM3002".into()));
    assert_eq!(refused(c.emit_event(&emit("nope", json!({}))).await), (400, "WM3002".into()));
    h.stop().await;
}

/// The data of the events of one type the host has recorded delivering, once there are at least
/// `n`: the record gets its row just after the module answered, so a test waits for it.
async fn delivered(h: &WittyHost, kind: &str, n: usize) -> Vec<Value> {
    let seen = || h.record().since(0).into_iter().filter(|e| e.data["type"] == kind).map(|e| e.data["data"].clone()).collect::<Vec<_>>();
    for _ in 0..250 {
        if seen().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    seen()
}

#[tokio::test(flavor = "multi_thread")]
async fn activity_is_asked_once_and_changes_are_told_only_between_nobody_and_somebody() {
    let (_d, h) = start(&everything(), json!({}), |o| *o = o.clone().playing(2));
    // The module is running, as one that rests its job while people watch is.
    let _running = h.process("").unwrap().acquire().await.unwrap();
    // No capability is needed to ask.
    let c = h.client_with(None, &[]);
    assert_eq!(c.get_activity().await.unwrap().playing, 2);
    h.set_playing(5);
    assert_eq!(c.get_activity().await.unwrap().playing, 5, "more than 0 to more than 0 tells nothing");
    let told = || -> Vec<Value> {
        h.record().since(0).into_iter().filter(|e| e.data["type"] == "activity.changed").map(|e| e.data["data"].clone()).collect()
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(told().is_empty(), "{:?}", h.record().since(0));
    h.set_playing(0);
    wait(&h, "activity-0").await;
    h.set_playing(0);
    h.set_playing(1);
    wait(&h, "activity-1").await;
    h.set_playing(2);
    h.set_playing(3);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(c.get_activity().await.unwrap().playing, 3);
    h.set_playing(0);
    for _ in 0..250 {
        if told().len() == 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(told(), [json!({"playing": 0}), json!({"playing": 1}), json!({"playing": 0})]);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_transcode_reads_a_feature_providers_route() {
    let handler: witty_host::FeatureHandler = std::sync::Arc::new(|_, _| Ok(json!({"rain": true})));
    let more = json!({"uses": [{"name": "example.weather", "range": ">=1.0.0"}, {"name": "example.news", "range": ">=1.0.0"}]});
    let route = vec![0x47, 1, 2, 3];
    let (_d, h) = start(&everything(), more, |o| {
        *o = o
            .clone()
            .provide("example.weather", weather(), handler)
            .provide_route("example.weather", "/stream/3", route.clone())
            .provide_route("example.weather", "/feed", vec![0x47]);
    });
    let c = h.client(None);
    let feature = |name: &str, route: &str| tr(json!({"feature": {"name": name, "route": route}}));

    // It reads the route, and ends with the session.
    let one = c.transcode(&feature("example.weather", "/stream/3")).await.unwrap();
    let session = one.session.unwrap();
    let read = h.session_feature_read(&session).unwrap();
    assert_eq!((read.feature.as_str(), read.route.as_str(), read.bytes.clone()), ("example.weather", "/stream/3", route));
    assert!(h.playlist(&session).unwrap().contains("segment-0.ts"));
    c.end_transcode(&session).await.unwrap();
    assert_eq!(h.session_feature_read(&session), None, "ending the session drops the read");

    // A route that isn't there, a feature nothing provides and one the module doesn't use.
    assert_eq!(refused(c.transcode(&feature("example.weather", "/stream/4")).await).0, 404);
    let own = h.manifest().provides[0].name.clone();
    assert_eq!(
        refused(c.transcode(&feature("example.news", "/stream/3")).await),
        (404, "WM4001".into()),
        "in uses, but nothing provides it"
    );
    assert_eq!(refused(c.transcode(&feature("example.other", "/stream/3")).await), (403, "WM2003".into()), "not in uses");
    assert_eq!(refused(c.transcode(&feature(&own, "/stream/3")).await), (403, "WM2003".into()), "not in uses, though its own");
    assert_eq!(refused(h.client_with(None, &caps(&["transcode"])).transcode(&feature("example.weather", "/stream/3")).await).0, 403);

    // The path.
    for bad in ["stream/3", "", "/stream/3?ticket=abc", "/a/../b", "/..", "/a/%2e%2e/b", "/a\\b", "/a#b", &format!("/{}", "a".repeat(512))]
    {
        assert_eq!(refused(c.transcode(&feature("example.weather", bad)).await), (400, "WM3002".into()), "{bad}");
    }
    assert!(
        c.transcode(&feature("example.weather", &format!("/{}", "a".repeat(511)))).await.is_err_and(|p| p.status == 404),
        "512 is allowed"
    );
    assert_eq!(refused(c.transcode(&feature("Bad Name", "/stream/3")).await), (400, "WM3002".into()));
    assert_eq!(refused(c.transcode(&tr(json!({"item": "1", "feature": {"name": "example.weather", "route": "/stream/3"}}))).await).0, 400);
    assert!(serde_json::from_value::<TranscodeRequest>(json!({"profile": "auto", "feature": {"name": "example.weather"}})).is_err());

    // A recording reads it too: what it writes is what the route gave, and append goes on at its end.
    let rec = |to: &str, append: bool| {
        tr(
            json!({"feature": {"name": "example.weather", "route": "/stream/3"}, "output": {"format": "mpegts", "to": to, "append": append}}),
        )
    };
    let one = c.transcode(&rec("data:rec/a.ts", false)).await.unwrap();
    let session = one.session.unwrap();
    assert_eq!(h.session_feature_read(&session).map(|r| r.route), Some("/stream/3".into()));
    assert_eq!(std::fs::read(h.data().join("rec/a.ts")).unwrap(), [0x47, 1, 2, 3]);
    c.end_transcode(&session).await.unwrap();
    let live = tr(
        json!({"feature": {"name": "example.weather", "route": "/stream/3"}, "live": {"window": 60}, "output": {"format": "mpegts", "to": "data:b.ts"}}),
    );
    assert_eq!(refused(c.transcode(&live).await), (400, "WM3002".into()), "a recording isn't live");

    // A route marked host is read through the feature source, and is not there for a person or a ticket.
    assert!(c.transcode(&feature("example.weather", "/feed")).await.is_ok());
    let get = |uri: &str| Request::builder().uri(uri.to_owned()).body(Body::empty()).unwrap();
    let ticket = h.ticket("/feed");
    for (who, uri) in
        [(Some(sam()), "/feed".to_owned()), (None, format!("/feed?ticket={ticket}")), (Some(people()[0].clone()), "/feed".into())]
    {
        let p = h.request(who.as_ref(), get(&uri)).await.unwrap_err();
        assert_eq!((p.status, p.code.as_str()), (404, "WM3007"), "{uri}");
    }
    h.stop().await;
}

fn scan_read(library: &str, path: &str, range: &str) -> ReadScanFileParams {
    ReadScanFileParams { library: library.into(), path: path.into(), range: range.into() }
}

async fn scan_part(c: &witty::host::HostClient, q: &ReadScanFileParams) -> Result<(u16, String, Vec<u8>), Problem> {
    let r = c.read_scan_file(q, HeaderMap::new()).await?;
    let at = r.headers().get(header::CONTENT_RANGE).map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
    Ok((r.status().as_u16(), at, to_bytes(r.into_body(), 4 << 20).await.unwrap().to_vec()))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_reads_by_range_only_the_files_it_was_asked_about() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let big: Vec<u8> = (0..(3 << 20)).map(|i| (i % 251) as u8).collect();
    let small = b"RIFF0123456789".to_vec();
    // The module reads the file it is asked about while it identifies it.
    let named = h.scan_identify("games", "games", &[("a/small.bin", &small), ("big.bin", &big)]).await.unwrap();
    assert_eq!(named[0].title.as_deref(), Some("RIFF"));

    let (status, at, bytes) = scan_part(&c, &scan_read("games", "a/small.bin", "bytes=4-7")).await.unwrap();
    assert_eq!((status, at.as_str(), bytes.as_slice()), (206, "bytes 4-7/14", &b"0123"[..]));
    let (status, at, bytes) = scan_part(&c, &scan_read("games", "a/small.bin", "bytes=10-")).await.unwrap();
    assert_eq!((status, at.as_str(), bytes.as_slice()), (206, "bytes 10-13/14", &b"6789"[..]));
    // An end past the file's end is cut to it.
    let (_, at, bytes) = scan_part(&c, &scan_read("games", "a/small.bin", "bytes=12-99")).await.unwrap();
    assert_eq!((at.as_str(), bytes.len()), ("bytes 12-13/14", 2));

    // A longer range is cut to 1 MiB, and Content-Range says what was given.
    let (status, at, bytes) = scan_part(&c, &scan_read("games", "big.bin", "bytes=5-")).await.unwrap();
    assert_eq!((status, at.as_str(), bytes.len()), (206, "bytes 5-1048580/3145728", 1 << 20));
    assert_eq!(bytes, big[5..5 + (1 << 20)]);
    let (_, at, bytes) = scan_part(&c, &scan_read("games", "big.bin", "bytes=0-3145727")).await.unwrap();
    assert_eq!((at.as_str(), bytes.len()), ("bytes 0-1048575/3145728", 1 << 20));

    // No Range, a Range that can't be read and a range past the end are refused.
    let no_range = c.read_scan_file(&scan_read("games", "a/small.bin", ""), HeaderMap::new()).await;
    assert_eq!(refused(no_range), (400, "WM3002".into()));
    for bad in ["bytes=-4", "bytes=0-1,3-4", "bytes=5-2", "items=0-1", "bytes=a-b", "0-1"] {
        assert_eq!(refused(scan_part(&c, &scan_read("games", "a/small.bin", bad)).await), (400, "WM3002".into()), "{bad}");
    }
    assert_eq!(refused(scan_part(&c, &scan_read("games", "a/small.bin", "bytes=14-")).await), (416, "WM3002".into()));
    // A request with the header missing altogether, not just empty.
    let call = c.0.call(&witty::host::READ_SCAN_FILE, &[]).query("library", "games").query("path", "big.bin");
    assert_eq!(refused(call.stream(None::<&()>).await), (400, "WM3002".into()));

    // Nothing else is there: a path never sent, one that only looks like one, another library.
    for (library, path) in [
        ("games", "never.bin"),
        ("games", "a/../big.bin"),
        ("games", "/big.bin"),
        ("games", "a/small.bin/"),
        ("other", "big.bin"),
        ("", ""),
    ] {
        let r = scan_part(&c, &scan_read(library, path, "bytes=0-3")).await;
        assert_eq!(refused(r), (404, "WM4001".into()), "{library:?} {path:?}");
    }

    // Ten minutes after it was sent, a file can't be read; one sent again can.
    h.advance(Duration::from_secs(580));
    assert_eq!(scan_part(&c, &scan_read("games", "big.bin", "bytes=0-3")).await.unwrap().0, 206);
    h.advance(Duration::from_secs(40));
    assert_eq!(refused(scan_part(&c, &scan_read("games", "big.bin", "bytes=0-3")).await), (404, "WM4001".into()));
    h.scan_identify("games", "games", &[("big.bin", &big)]).await.unwrap();
    assert_eq!(scan_part(&c, &scan_read("games", "big.bin", "bytes=0-3")).await.unwrap().0, 206);
    assert_eq!(refused(scan_part(&c, &scan_read("games", "a/small.bin", "bytes=0-3")).await), (404, "WM4001".into()));

    // It needs media.read.
    let without = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(scan_part(&without, &scan_read("games", "big.bin", "bytes=0-3")).await), (403, "WM2003".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_reads_the_files_beside_a_sheet_it_was_asked_about() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let part = |path: &str| scan_read("discs", path, "bytes=0-3");
    h.scan_folder_file("discs", "game/disc.bin", b"DATA0123");
    h.scan_folder_file("discs", "game/sub/deep.bin", b"DEEP");
    h.scan_folder_file("discs", "other/disc.bin", b"OTHR");
    h.scan_folder_file("discs", "top.bin", b"TOP!");
    // Nothing is readable before a sheet is sent.
    assert_eq!(refused(scan_part(&c, &part("game/disc.bin")).await), (404, "WM4001".into()));

    h.scan_identify("discs", "discs", &[("game/disc.cue", b"FILE disc.bin")]).await.unwrap();
    let (status, at, bytes) = scan_part(&c, &part("game/disc.bin")).await.unwrap();
    assert_eq!((status, at.as_str(), bytes.as_slice()), (206, "bytes 0-3/8", &b"DATA"[..]));
    // A subfolder, a way out, another folder, a library that isn't the sheet's, a name that isn't plain.
    for (library, path) in [
        ("discs", "game/sub/deep.bin"),
        ("discs", "game/../other/disc.bin"),
        ("discs", "other/disc.bin"),
        ("discs", "../game/disc.bin"),
        ("discs", "top.bin"),
        ("discs", "game/missing.bin"),
        ("discs", "game/"),
        ("discs", "game/.."),
        ("discs", "game\\disc.bin"),
        ("elsewhere", "game/disc.bin"),
    ] {
        let r = scan_part(&c, &scan_read(library, path, "bytes=0-3")).await;
        assert_eq!(refused(r), (404, "WM4001".into()), "{library:?} {path:?}");
    }

    // The window is the sent file's: a sibling is readable until it ends, and not after.
    h.advance(Duration::from_secs(580));
    assert_eq!(scan_part(&c, &part("game/disc.bin")).await.unwrap().0, 206);
    h.advance(Duration::from_secs(40));
    assert_eq!(refused(scan_part(&c, &part("game/disc.bin")).await), (404, "WM4001".into()));
    // Sending another file of the folder opens it again.
    h.scan_identify("discs", "discs", &[("game/other.cue", b"x")]).await.unwrap();
    assert_eq!(scan_part(&c, &part("game/disc.bin")).await.unwrap().0, 206);

    // A name in another case finds the one file it can mean, and none when two differ only so.
    assert_eq!(scan_part(&c, &part("game/DISC.BIN")).await.unwrap().2, b"DATA");
    h.scan_folder_file("discs", "game/Twin.bin", b"ONE!");
    h.scan_folder_file("discs", "game/TWIN.bin", b"TWO!");
    assert_eq!(scan_part(&c, &part("game/Twin.bin")).await.unwrap().2, b"ONE!", "the exact name first");
    assert_eq!(refused(scan_part(&c, &part("game/twin.BIN")).await), (404, "WM4001".into()), "two could be meant");
    assert_eq!(refused(scan_part(&c, &part("GAME/disc.bin")).await), (404, "WM4001".into()), "only the name, not the folder");
    h.stop().await;
}

fn with_scans() -> Vec<Value> {
    let mut all = everything();
    all.extend([permission("scans.read"), permission("tasks")]);
    all
}

/// The events of a module that follows scans and tasks.
fn hears_scans() -> Value {
    json!({"events": {"subscribe": ["library.scan.started", "library.scan.progress", "library.scan.finished", "task.cancelled"]}})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_is_told_as_it_goes_and_asked_after() {
    let (_d, h) = start(&with_scans(), hears_scans(), |_| {});
    let _running = h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let idle = c.get_library_scan("101").await.unwrap();
    assert_eq!((idle.running, idle.scan, idle.done, idle.found, idle.started_at), (false, None, 0, 0, None));
    assert_eq!(refused(c.get_library_scan("nope").await), (404, "WM4001".into()));
    assert!(c.list_libraries().await.unwrap().libraries.iter().all(|l| !l.read_nfo), "a library reads no .nfo unless it is turned on");

    let scan = h.scan_started("101").unwrap();
    let now = c.get_library_scan("101").await.unwrap();
    assert_eq!((now.running, now.scan.as_deref(), now.done, now.found), (true, Some(scan.as_str()), 0, 0));
    assert!(now.started_at.is_some());
    assert_eq!(delivered(&h, "library.scan.started", 1).await, [json!({"library": "101", "scan": scan})]);
    assert!(h.scan_started("101").is_err(), "one scan at a time in a library");
    assert_eq!(h.scan_started("nope").unwrap_err().code, "WM4001");

    // At most one progress a second for each scan: the numbers are always there to ask for.
    h.scan_progress("101", 10, 2).unwrap();
    h.scan_progress("101", 20, 4).unwrap();
    let now = c.get_library_scan("101").await.unwrap();
    assert_eq!((now.done, now.found), (20, 4));
    assert_eq!(delivered(&h, "library.scan.progress", 1).await, [json!({"library": "101", "scan": scan, "done": 10, "found": 2})]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(delivered(&h, "library.scan.progress", 1).await.len(), 1, "the second came within the second");
    h.advance(Duration::from_secs(1));
    h.scan_progress("101", 30, 6).unwrap();
    let told = delivered(&h, "library.scan.progress", 2).await;
    assert_eq!(told[1], json!({"library": "101", "scan": scan, "done": 30, "found": 6}));
    assert_eq!(h.scan_progress("102", 1, 1).unwrap_err().code, "WM4001", "no scan is running there");

    // It ends with its id, and then nothing runs.
    h.scan_finished("101").unwrap();
    let ended = delivered(&h, "library.scan.finished", 1).await;
    assert_eq!(ended, [json!({"library": "101", "scan": scan, "added": 6, "changed": 0, "removed": 0})]);
    assert!(!c.get_library_scan("101").await.unwrap().running);
    assert_eq!(h.scan_finished("101").unwrap_err().code, "WM4001");

    // The library says so too: its folders to a module that may write libraries, and when it was last scanned.
    let libs = c.list_libraries().await.unwrap().libraries;
    let films = libs.iter().find(|l| l.id == "101").unwrap();
    assert_eq!(films.paths, ["/media/films"]);
    assert!(!films.scanning && films.last_scan_at.is_some() && films.created_at.as_second() > 0);
    assert!(libs.iter().any(|l| l.item_count > 0));
    assert!(libs.iter().find(|l| l.id == "102").unwrap().last_scan_at.is_none(), "never scanned");
    h.scan_started("102").unwrap();
    assert!(c.list_libraries().await.unwrap().libraries.iter().find(|l| l.id == "102").unwrap().scanning);
    let reader = h.client_with(None, &caps(&["library.read"]));
    assert!(reader.list_libraries().await.unwrap().libraries.iter().all(|l| l.paths.is_empty()), "no folders without library.write");

    // Asking needs library.read.
    let without = h.client_with(None, &caps(&["tasks"]));
    assert_eq!(refused(without.get_library_scan("101").await), (403, "WM2003".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_cancels_the_scan_of_a_library_it_holds_and_no_other() {
    let (_d, h) = start(&with_scans(), hears_scans(), |_| {});
    let _running = h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let mine = c.create_library(&LibraryNew { name: "Mine".into(), kind: "channels".into(), ..Default::default() }).await.unwrap();
    let scan = h.scan_started(&mine.id).unwrap();
    h.scan_started("101").unwrap();
    // Not for a library of the server's own, which goes on; not for one that isn't there.
    assert_eq!(refused(c.cancel_library_scan("101").await), (403, "WM4009".into()));
    assert!(c.get_library_scan("101").await.unwrap().running);
    assert_eq!(refused(c.cancel_library_scan("nope").await), (404, "WM4001".into()));
    // It needs library.write.
    let reader = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(reader.cancel_library_scan(&mine.id).await), (403, "WM2003".into()));
    assert!(c.get_library_scan(&mine.id).await.unwrap().running);

    c.cancel_library_scan(&mine.id).await.unwrap();
    assert!(!c.get_library_scan(&mine.id).await.unwrap().running);
    let ended = delivered(&h, "library.scan.finished", 1).await;
    assert_eq!((ended[0]["library"].as_str(), ended[0]["scan"].as_str()), (Some(mine.id.as_str()), Some(scan.as_str())));
    // With nothing running there is nothing to cancel.
    assert_eq!(refused(c.cancel_library_scan(&mine.id).await), (404, "WM4001".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_goes_in_one_batch_with_the_hashes_asked_for() {
    let scan = json!({"libraryKinds": ["games"], "process": "main", "identify": true, "batch": true, "hashes": ["crc32", "md5", "sha1"]});
    let (_d, h) = start(&everything(), json!({"extends": {"scan": scan}}), |_| {});
    // What a batch's group says: the folder, how many files came in the call, and the hashes sent.
    let group = |g: &str| {
        let mut p = g.splitn(3, '|');
        (
            p.next().unwrap().to_owned(),
            p.next().unwrap().to_owned(),
            serde_json::from_str::<Value>(p.next().unwrap()).unwrap_or(Value::Null),
        )
    };
    let abc = json!({"crc32": "352441c2", "md5": "900150983cd24fb0d6963f7d28e17f72", "sha1": "a9993e364706816aba3e25717850c26c9cd0d89d"});
    let nothing =
        json!({"crc32": "00000000", "md5": "d41d8cd98f00b204e9800998ecf8427e", "sha1": "da39a3ee5e6b4b0d3255bfef95601890afd80709"});
    // One call for each folder, and the answers come back in the order the files were given.
    let files: [(&str, &[u8]); 3] = [("a/1.bin", b"abc"), ("b/2.bin", b"abc"), ("a/3.bin", b"")];
    let named = h.scan_identify("games", "games", &files).await.unwrap();
    let titles: Vec<_> = named.iter().map(|i| i.title.as_deref().unwrap()).collect();
    assert_eq!(titles, ["a/1.bin", "b/2.bin", "a/3.bin"]);
    let groups: Vec<_> = named.iter().map(|i| group(i.group.as_deref().unwrap())).collect();
    assert_eq!(groups[0], ("a".to_owned(), "2".to_owned(), abc.clone()), "a/1.bin and a/3.bin came together");
    assert_eq!(groups[1], ("b".to_owned(), "1".to_owned(), abc), "b/2.bin came alone");
    assert_eq!(groups[2], ("a".to_owned(), "2".to_owned(), nothing), "a file of no bytes has hashes too");

    // At most 512 files in a call: a larger folder comes in several.
    let many: Vec<(String, Vec<u8>)> = (0..600).map(|n| (format!("big/{n}.bin"), vec![(n % 251) as u8])).collect();
    let many: Vec<(&str, &[u8])> = many.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let named = h.scan_identify("games", "games", &many).await.unwrap();
    let counts: Vec<String> = named.iter().map(|i| group(i.group.as_deref().unwrap()).1).collect();
    assert_eq!(
        (named.len(), counts[0].as_str(), counts[511].as_str(), counts[512].as_str(), counts[599].as_str()),
        (600, "512", "512", "88", "88")
    );
    assert_eq!(named[599].title.as_deref(), Some("big/599.bin"));

    // One result for each file, or the host refuses the answer.
    for library in ["short", "long"] {
        let p = h.scan_identify(library, "games", &files).await.unwrap_err();
        assert_eq!((p.status, p.code.as_str()), (400, "WM3002"), "{library}");
        assert!(p.detail.contains("one answer for each file"), "{}", p.detail);
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_hashes_a_scan_asks_for_are_sent_with_each_file() {
    let hashes = |g: Option<&str>| -> Value { g.map_or(json!("none"), |g| serde_json::from_str(g).unwrap()) };
    // Without batch: one scanIdentify call for each file, with just the md5.
    let scan = json!({"libraryKinds": ["games"], "process": "main", "identify": true, "hashes": ["md5"]});
    let (_d, h) = start(&everything(), json!({"extends": {"scan": scan}}), |_| {});
    let named = h.scan_identify("games", "games", &[("a.bin", b"abc"), ("b.bin", b"a")]).await.unwrap();
    assert_eq!(hashes(named[0].group.as_deref()), json!({"md5": "900150983cd24fb0d6963f7d28e17f72"}));
    assert_eq!(hashes(named[1].group.as_deref()), json!({"md5": "0cc175b9c0f1b6a831c399e269772661"}));
    h.stop().await;
    // With none asked for, none are sent.
    let scan = json!({"libraryKinds": ["games"], "process": "main", "identify": true});
    let (_d, h) = start(&everything(), json!({"extends": {"scan": scan}}), |_| {});
    let named = h.scan_identify("games", "games", &[("a.bin", b"abc")]).await.unwrap();
    assert_eq!(named[0].group, None);
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_an_identified_file_names_is_taken_in_when_it_is_there() {
    let scan = json!({"libraryKinds": ["shows"], "process": "main", "identify": true});
    let (_d, h) = start(&everything(), json!({"extends": {"scan": scan}}), |_| {});
    // The poster is named in lower case, and lies beside the file in capitals: the one file that differs only so.
    h.scan_folder_file("shows", "show/COVER.PNG", &png(10));
    h.scan_identify("shows", "shows", &[("show/a.movie", b"MOVIE")]).await.unwrap();
    let taken = h.artwork();
    assert_eq!(taken.len(), 1, "{taken:?}");
    let a = &taken[0];
    assert_eq!(
        (a.library.as_str(), a.path.as_str(), a.kind.as_str(), a.file.as_str(), a.size),
        ("shows", "show/a.movie", "poster", "show/COVER.PNG", 18)
    );

    // A picture that isn't beside it, and one that isn't a picture, are skipped without a word.
    h.scan_folder_file("shows", "text/cover.png", b"not a picture at all");
    h.scan_identify("shows", "shows", &[("other/b.movie", b"MOVIE"), ("text/c.movie", b"MOVIE")]).await.unwrap();
    assert_eq!(h.artwork(), taken);
    h.stop().await;
}

/// Waits until a task is no longer running.
async fn ended(h: &WittyHost, id: &str) -> witty_host::Task {
    for _ in 0..250 {
        let t = h.tasks().into_iter().find(|t| t.id == id).unwrap();
        if t.state != TaskState::Running {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("it never ended: {:?}", h.record().since(0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_runs_is_told_to_stop_and_ends_with_a_result() {
    let (_d, h) = start(&with_scans(), hears_scans(), |_| {});
    let _running = h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let new = |title: &str, cancellable: bool| TaskNew { title: title.into(), detail: None, cancellable: Some(cancellable) };
    let patch = |v: Value| -> TaskPatch { serde_json::from_value(v).unwrap() };

    let id = c.create_task(&TaskNew { detail: Some("starting".into()), ..new("Importing", true) }).await.unwrap().id;
    let t = h.tasks().into_iter().find(|t| t.id == id).unwrap();
    assert_eq!(
        (t.title.as_str(), t.detail.as_deref(), t.cancellable, t.state, t.progress, t.process.as_str()),
        ("Importing", Some("starting"), true, TaskState::Running, None, "main")
    );
    c.patch_task(&id, &patch(json!({"progress": 0.5, "detail": "half"}))).await.unwrap();
    let t = &h.tasks()[0];
    assert_eq!((t.progress, t.detail.as_deref(), t.state), (Some(0.5), Some("half"), TaskState::Running));
    c.patch_task(&id, &patch(json!({"state": "running"}))).await.unwrap();
    assert_eq!(h.tasks()[0].state, TaskState::Running);

    // What doesn't fit.
    let (long, longer) = ("x".repeat(81), "x".repeat(201));
    for (what, bad) in [("no title", new("", false)), ("a long title", new(&long, false))] {
        assert_eq!(refused(c.create_task(&bad).await), (400, "WM3002".into()), "{what}");
    }
    assert_eq!(refused(c.create_task(&TaskNew { detail: Some(longer.clone()), ..new("A", false) }).await), (400, "WM3002".into()));
    for (what, bad) in [
        ("progress over 1", json!({"progress": 1.5})),
        ("progress under 0", json!({"progress": -0.5})),
        ("a long detail", json!({"detail": longer})),
        ("a long result", json!({"result": "x".repeat(201)})),
    ] {
        assert_eq!(refused(c.patch_task(&id, &patch(bad)).await), (400, "WM3002".into()), "{what}");
    }
    c.create_task(&new(&"T".repeat(80), false)).await.unwrap();
    assert_eq!(h.tasks().len(), 2);

    // It ends, and then it can't be changed.
    c.patch_task(&id, &patch(json!({"state": "done", "result": "Imported 3 files"}))).await.unwrap();
    let t = &h.tasks()[0];
    assert_eq!((t.state, t.result.as_deref()), (TaskState::Done, Some("Imported 3 files")));
    assert_eq!(refused(c.patch_task(&id, &patch(json!({"progress": 1.0}))).await), (404, "WM4001".into()));
    assert_eq!(refused(c.patch_task("task-99", &patch(json!({"progress": 1.0}))).await), (404, "WM4001".into()));

    // Another module's tasks aren't this one's to see or change, and don't count against its 16.
    let other = h.client_as_module("other", &caps(&["tasks"]));
    let theirs = other.create_task(&new("Theirs", false)).await.unwrap().id;
    assert_eq!(refused(c.patch_task(&theirs, &patch(json!({"state": "done"}))).await), (404, "WM4001".into()));
    assert_eq!(h.tasks().into_iter().find(|t| t.id == theirs).unwrap().state, TaskState::Running);
    assert_eq!(refused(other.patch_task(&id, &patch(json!({"progress": 0.1}))).await), (404, "WM4001".into()));

    // It needs the capability.
    let without = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(without.create_task(&new("A", false)).await), (403, "WM2003".into()));
    assert_eq!(refused(without.patch_task(&id, &patch(json!({"progress": 0.1}))).await), (403, "WM2003".into()));

    // At most 16 open: one more is refused, and a task that ended frees its place.
    let open = h.tasks().iter().filter(|t| t.module == "test" && t.state == TaskState::Running).count();
    let mut ids = vec![];
    for _ in open..16 {
        ids.push(c.create_task(&new("Busy", false)).await.unwrap().id);
    }
    assert_eq!(refused(c.create_task(&new("One too many", false)).await), (429, "WM4033".into()));
    c.patch_task(&ids[0], &patch(json!({"state": "failed", "result": "No luck"}))).await.unwrap();
    ids.push(c.create_task(&new("Room again", false)).await.unwrap().id);
    assert_eq!(refused(c.create_task(&new("One too many", false)).await), (429, "WM4033".into()));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_from_the_tasks_page_tells_the_module_which_still_ends_the_task() {
    let (_d, h) = start(&with_scans(), hears_scans(), |_| {});
    let _running = h.process("").unwrap().acquire().await.unwrap();
    let c = h.client(None);
    let id = c.create_task(&TaskNew { title: "Importing".into(), detail: None, cancellable: Some(true) }).await.unwrap().id;
    let fixed = c.create_task(&TaskNew { title: "Can't stop".into(), detail: None, cancellable: None }).await.unwrap().id;
    assert_eq!(h.cancel_task(&fixed).unwrap_err().status, 400, "a task that wasn't made cancellable");
    assert_eq!(h.cancel_task("task-99").unwrap_err().code, "WM4001");

    h.cancel_task(&id).unwrap();
    assert_eq!(delivered(&h, "task.cancelled", 1).await, [json!({"id": id})]);
    // The module, told, ended the task itself: the host doesn't.
    let t = ended(&h, &id).await;
    assert_eq!((t.state, t.result.as_deref()), (TaskState::Failed, Some("cancelled")));
    assert_eq!(h.cancel_task(&id).unwrap_err().code, "WM4001", "it has ended");

    // What the process left open fails when it stops.
    assert_eq!(h.tasks().iter().find(|t| t.id == fixed).unwrap().state, TaskState::Running);
    h.processes()["main"].stop().await;
    let t = h.tasks().into_iter().find(|t| t.id == fixed).unwrap();
    assert_eq!((t.state, t.result.as_deref()), (TaskState::Failed, Some("the module stopped")));
    h.stop().await;
}

/// The test module offers a feature, which needs this capability.
fn with_provide(mut p: Vec<Value>) -> Vec<Value> {
    p.push(permission("features.provide"));
    p
}

fn beside_permission(list: &[&str]) -> Value {
    json!({"capability": "files.writeBeside", "why": "The test needs it.", "beside": list})
}

async fn beside_bytes(c: &witty::host::HostClient, id: &str, name: &str) -> Result<Vec<u8>, Problem> {
    let r = c.read_beside(id, name, HeaderMap::new()).await?;
    Ok(to_bytes(r.into_body(), usize::MAX).await.unwrap().to_vec())
}

async fn put_beside(c: &witty::host::HostClient, id: &str, name: &str, bytes: &[u8]) -> Result<(), Problem> {
    c.write_beside(id, name, "application/octet-stream", bytes.to_vec()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_writes_beside_an_item_only_under_names_it_lists() {
    let (_d, h) = start(&with_provide(vec![beside_permission(&["*.nfo", "cover.jpg"])]), json!({}), |_| {});
    let c = h.client(None);
    let folder = h.item_folder("2").unwrap();
    // It is written in the item's folder, read back, and replaced by the module's next write.
    put_beside(&c, "2", "movie.nfo", b"<one/>").await.unwrap();
    assert_eq!(std::fs::read(folder.join("movie.nfo")).unwrap(), b"<one/>");
    assert_eq!(beside_bytes(&c, "2", "movie.nfo").await.unwrap(), b"<one/>");
    put_beside(&c, "2", "movie.nfo", b"<two/>").await.unwrap();
    assert_eq!(beside_bytes(&c, "2", "movie.nfo").await.unwrap(), b"<two/>");
    put_beside(&c, "2", "cover.jpg", b"jpeg").await.unwrap();
    put_beside(&c, "2", "a.b.nfo", b"").await.unwrap();
    assert_eq!(beside_bytes(&c, "2", "a.b.nfo").await.unwrap(), b"");
    // Another item has its own folder.
    put_beside(&c, "1", "movie.nfo", b"<other/>").await.unwrap();
    assert_eq!(beside_bytes(&c, "2", "movie.nfo").await.unwrap(), b"<two/>");
    assert_eq!(std::fs::read(h.item_folder("1").unwrap().join("movie.nfo")).unwrap(), b"<other/>");
    // A name the list doesn't give is 403, for a write and for a delete.
    for name in ["movie.txt", "cover.jpeg", "xcover.jpg", ".nfo", "movie.nfo.exe", "poster.png"] {
        assert_eq!(refused(put_beside(&c, "2", name, b"x").await), (403, "WM2010".into()), "{name}");
        assert_eq!(refused(c.delete_beside("2", name).await), (403, "WM2010".into()), "{name}");
        assert!(!folder.join(name).exists(), "{name}");
    }
    // A name that isn't a plain file name is 400: a path, a dot, a stream, a control character, too long.
    let long = format!("{}.nfo", "a".repeat(252));
    for name in ["a/b.nfo", "../x.nfo", "a\\b.nfo", "..", ".", "movie.nfo:stream", "a\u{1}.nfo", long.as_str()] {
        assert_eq!(refused(put_beside(&c, "2", name, b"x").await), (400, "WM4034".into()), "{name:?}");
        assert_eq!(refused(c.delete_beside("2", name).await), (400, "WM4034".into()), "{name:?}");
        assert_eq!(refused(beside_bytes(&c, "2", name).await), (400, "WM4034".into()), "{name:?}");
    }
    let most = format!("{}.nfo", "a".repeat(251));
    put_beside(&c, "2", &most, b"255 bytes").await.unwrap();
    // An item that isn't there.
    assert_eq!(refused(put_beside(&c, "nope", "a.nfo", b"x").await), (404, "WM4001".into()));
    assert_eq!(refused(beside_bytes(&c, "nope", "a.nfo").await), (404, "WM4001".into()));
    // Without the capability nothing is possible.
    let none = h.client_with(None, &caps(&["library.read"]));
    assert_eq!(refused(put_beside(&none, "2", "movie.nfo", b"x").await), (403, "WM2003".into()));
    assert_eq!(refused(beside_bytes(&none, "2", "movie.nfo").await), (403, "WM2003".into()));
    assert_eq!(refused(none.delete_beside("2", "movie.nfo").await), (403, "WM2003".into()));
    assert_eq!(beside_bytes(&c, "2", "movie.nfo").await.unwrap(), b"<two/>");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_changes_only_the_files_it_wrote() {
    let (_d, h) = start(&with_provide(vec![beside_permission(&["*.nfo", "cover.jpg"])]), json!({}), |_| {});
    let c = h.client(None);
    let folder = h.item_folder("2").unwrap();
    // A file a person has there is neither overwritten, deleted nor read.
    std::fs::write(folder.join("theirs.nfo"), b"mine").unwrap();
    assert_eq!(refused(put_beside(&c, "2", "theirs.nfo", b"x").await), (409, "WM4035".into()));
    assert_eq!(refused(c.delete_beside("2", "theirs.nfo").await), (409, "WM4035".into()));
    assert_eq!(refused(beside_bytes(&c, "2", "theirs.nfo").await), (404, "WM4001".into()));
    assert_eq!(std::fs::read(folder.join("theirs.nfo")).unwrap(), b"mine");
    // Nor is a folder of that name, or a file the module wrote for another item.
    std::fs::create_dir(folder.join("dir.nfo")).unwrap();
    assert_eq!(refused(put_beside(&c, "2", "dir.nfo", b"x").await), (409, "WM4035".into()));
    assert_eq!(refused(c.delete_beside("2", "dir.nfo").await), (409, "WM4035".into()));
    put_beside(&c, "1", "cover.jpg", b"one").await.unwrap();
    std::fs::write(folder.join("cover.jpg"), b"theirs").unwrap();
    assert_eq!(refused(put_beside(&c, "2", "cover.jpg", b"x").await), (409, "WM4035".into()));
    assert_eq!(std::fs::read(folder.join("cover.jpg")).unwrap(), b"theirs");
    // Only a file it wrote is read; a name nothing is at is 404.
    assert_eq!(refused(beside_bytes(&c, "2", "cover.jpg").await), (404, "WM4001".into()));
    assert_eq!(refused(beside_bytes(&c, "2", "none.nfo").await), (404, "WM4001".into()));
    assert_eq!(refused(c.delete_beside("2", "none.nfo").await), (404, "WM4001".into()));
    // Its own it deletes, once; the file is gone and the record with it.
    put_beside(&c, "2", "mine.nfo", b"x").await.unwrap();
    c.delete_beside("2", "mine.nfo").await.unwrap();
    assert!(!folder.join("mine.nfo").exists());
    assert_eq!(refused(beside_bytes(&c, "2", "mine.nfo").await), (404, "WM4001".into()));
    assert_eq!(refused(c.delete_beside("2", "mine.nfo").await), (404, "WM4001".into()));
    // A file taken away behind its back is made again by the next write.
    put_beside(&c, "2", "mine.nfo", b"x").await.unwrap();
    std::fs::remove_file(folder.join("mine.nfo")).unwrap();
    assert_eq!(refused(beside_bytes(&c, "2", "mine.nfo").await), (404, "WM4001".into()));
    put_beside(&c, "2", "mine.nfo", b"again").await.unwrap();
    assert_eq!(beside_bytes(&c, "2", "mine.nfo").await.unwrap(), b"again");
    // Where a person's file was taken away, and the module hadn't written it, a write makes it.
    std::fs::remove_file(folder.join("theirs.nfo")).unwrap();
    put_beside(&c, "2", "theirs.nfo", b"now the module's").await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_beside_an_item_is_at_most_8_mib() {
    let (_d, h) = start(&with_provide(vec![beside_permission(&["*.nfo"])]), json!({}), |_| {});
    let c = h.client(None);
    let most = 8usize << 20;
    put_beside(&c, "2", "big.nfo", &vec![7; most]).await.unwrap();
    assert_eq!(beside_bytes(&c, "2", "big.nfo").await.unwrap().len(), most);
    let over = refused(put_beside(&c, "2", "bigger.nfo", &vec![7; most + 1]).await);
    assert_eq!(over.0, 413, "more than 8 MiB");
    assert!(!h.item_folder("2").unwrap().join("bigger.nfo").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_lists_the_encoders_it_can_open() {
    let (_d, h) = start(&with_provide(vec![permission("transcode")]), json!({}), |_| {});
    let one = Encoder { name: "libx264".into(), codec: "h264".into(), api: EncoderApi::Software, hardware: false };
    assert_eq!(h.client(None).get_encoders().await.unwrap().encoders, vec![one.clone()], "software h264 by default");
    assert_eq!(refused(h.client_with(None, &caps(&["library.read"])).get_encoders().await), (403, "WM2003".into()));
    let nvenc = Encoder { name: "h264_nvenc".into(), codec: "h264".into(), api: EncoderApi::Nvenc, hardware: true };
    let hevc = Encoder { name: "hevc_videotoolbox".into(), codec: "hevc".into(), api: EncoderApi::Videotoolbox, hardware: true };
    let made = vec![nvenc.clone(), hevc.clone(), one];
    let given = made.clone();
    let (_d, h) = start(&with_provide(vec![permission("transcode")]), json!({}), move |o| *o = o.clone().encoders(given));
    assert_eq!(h.client(None).get_encoders().await.unwrap().encoders, made);
    let (_d, h) = start(&with_provide(vec![permission("transcode")]), json!({}), |o| o.encoders = vec![]);
    assert_eq!(h.client(None).get_encoders().await.unwrap().encoders, vec![], "none is an answer too");
    let v = serde_json::to_value(&nvenc).unwrap();
    assert_eq!(v, json!({"name": "h264_nvenc", "codec": "h264", "api": "nvenc", "hardware": true}));
    for (api, name) in [
        (EncoderApi::Qsv, "qsv"),
        (EncoderApi::Vaapi, "vaapi"),
        (EncoderApi::Amf, "amf"),
        (EncoderApi::V4l2m2m, "v4l2m2m"),
        (EncoderApi::Software, "software"),
    ] {
        assert_eq!(serde_json::to_value(api).unwrap(), json!(name));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_helper_with_direct_reads_asks_where_an_item_is() {
    let (_d, h) = start(&with_provide(vec![permission("media.read.direct"), beside_permission(&["*.nfo"])]), json!({}), |_| {});
    let c = h.client(None);
    let at = c.get_item_location("2").await.unwrap().path;
    let path = std::path::Path::new(&at);
    assert!(path.is_absolute() && path.is_dir(), "{at}");
    assert_eq!(path, h.item_folder("2").unwrap());
    assert_ne!(at, c.get_item_location("1").await.unwrap().path, "each item has its own");
    // What the module writes beside the item is at that path.
    put_beside(&c, "2", "movie.nfo", b"here").await.unwrap();
    assert_eq!(std::fs::read(path.join("movie.nfo")).unwrap(), b"here");
    assert_eq!(refused(c.get_item_location("nope").await), (404, "WM4001".into()));
    // Only with the capability: another doesn't do.
    for have in [caps(&[]), caps(&["media.read", "library.read", "files.writeBeside"])] {
        assert_eq!(refused(h.client_with(None, &have).get_item_location("2").await), (403, "WM2003".into()), "{have:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_asks_the_module_for_its_checks() {
    use witty::module::DoctorCheckStatus as S;
    let (_d, h) =
        start(&with_provide(vec![permission("store")]), json!({"extends": {"doctor": true}}), |o| o.doctor_within = Duration::from_secs(4));
    let a = h.doctor().await.unwrap();
    assert_eq!(a.checks.len(), 2);
    assert_eq!((a.checks[0].id.as_str(), a.checks[0].status), ("c1", S::Pass));
    assert_eq!(
        (a.checks[1].status, a.checks[1].detail.as_deref(), a.checks[1].fix.as_deref()),
        (S::Warn, Some("It is a year old."), Some("Update it."))
    );
    let put = |v: &str| {
        let c = h.client(None);
        let v = json!(v);
        async move { c.put_store("doctor", &Default::default(), &StorePut { value: v }).await.unwrap() }
    };
    // 32 checks are the most.
    put("most").await;
    assert_eq!(h.doctor().await.unwrap().checks.len(), 32);
    // More than that, a problem, and a module that doesn't answer in time are each one failed check.
    for (mode, says) in [("many", "33 checks"), ("broken", "the disc reader isn't there"), ("slow", "within 4 seconds")] {
        put(mode).await;
        let a = h.doctor().await.unwrap();
        assert_eq!(a.checks.len(), 1, "{mode}");
        assert_eq!((a.checks[0].id.as_str(), a.checks[0].status), ("doctor", S::Fail), "{mode}");
        assert!(a.checks[0].detail.as_deref().is_some_and(|d| d.contains(says)), "{mode}: {:?}", a.checks[0].detail);
        assert!(a.checks[0].fix.is_some(), "{mode}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_without_extends_doctor_has_no_doctor() {
    let (_d, h) = start(&with_provide(vec![permission("store")]), json!({}), |_| {});
    assert_eq!(refused(h.doctor().await), (404, "WM3007".into()));
}

fn with_reactions() -> Vec<Value> {
    let mut all = everything();
    all.extend([permission("reactions.read"), permission("reactions.write")]);
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_likes_and_dislikes_items_and_a_module_that_reads_them_hears_it() {
    let (_d, h) = start(&with_reactions(), json!({"events": {"subscribe": ["item.reaction.changed"]}}), |_| {});
    let _running = h.process("").unwrap().acquire().await.unwrap();
    let (sam, robin) = (people()[1].clone(), people()[2].clone());
    let (me, nobody) = (h.client(Some(&sam)), h.client(None));
    let reaction = |c: &witty::host::HostClient, id: &'static str| {
        let c = c.clone();
        async move { c.get_item(id, &GetItemParams::default()).await.unwrap().reaction }
    };
    let ids = |p: ItemPage| p.items.into_iter().map(|i| i.id).collect::<Vec<_>>();
    let liked = |v: i64| ListItemsParams { reaction: Some(v), ..Default::default() };

    // Nothing at first: 0 for a person, and nothing at all for a call that acts for nobody.
    assert_eq!(reaction(&me, "1").await, Some(0));
    assert_eq!(reaction(&nobody, "1").await, None);
    me.put_item_reaction("1", &ItemReaction { value: 1 }).await.unwrap();
    me.put_item_reaction("2", &ItemReaction { value: -1 }).await.unwrap();
    me.put_item_reaction("2", &ItemReaction { value: -1 }).await.unwrap(); // the same again changes nothing
    assert_eq!((reaction(&me, "1").await, reaction(&me, "2").await, reaction(&me, "5").await), (Some(1), Some(-1), Some(0)));
    assert_eq!(reaction(&h.client(Some(&robin)), "1").await, Some(0), "it is Sam's, not Robin's");
    assert_eq!(reaction(&nobody, "1").await, None);

    // Listing by it: the person's own.
    assert_eq!(ids(me.list_items(&liked(1)).await.unwrap()), ["1"]);
    assert_eq!(ids(me.list_items(&liked(-1)).await.unwrap()), ["2"]);
    assert!(ids(h.client(Some(&robin)).list_items(&liked(1)).await.unwrap()).is_empty());
    let shown = me.list_items(&ListItemsParams { ids: Some("2,1".into()), ..Default::default() }).await.unwrap();
    assert_eq!(shown.items.iter().map(|i| i.reaction).collect::<Vec<_>>(), [Some(-1), Some(1)]);

    // It is taken away with 0, and what is refused changes nothing.
    me.put_item_reaction("1", &ItemReaction { value: 0 }).await.unwrap();
    assert_eq!(reaction(&me, "1").await, Some(0));
    assert_eq!(refused(nobody.put_item_reaction("1", &ItemReaction { value: 1 }).await), (400, "WM4050".into()));
    assert_eq!(refused(nobody.list_items(&liked(1)).await), (400, "WM4050".into()));
    assert_eq!(refused(me.put_item_reaction("1", &ItemReaction { value: 2 }).await), (400, "WM4051".into()));
    assert_eq!(refused(me.put_item_reaction("1", &ItemReaction { value: -2 }).await), (400, "WM4051".into()));
    assert_eq!(refused(me.list_items(&liked(0)).await), (400, "WM4051".into()));
    assert_eq!(refused(me.put_item_reaction("nope", &ItemReaction { value: 1 }).await), (404, "WM4001".into()));
    assert_eq!(reaction(&me, "1").await, Some(0));

    // The capabilities: reading shows it and filters by it, writing sets it.
    let reads = h.client_with(Some(&sam), &caps(&["library.read", "reactions.read"]));
    let writes = h.client_with(Some(&sam), &caps(&["library.read", "reactions.write"]));
    assert_eq!(reaction(&reads, "2").await, Some(-1));
    assert_eq!(reaction(&writes, "2").await, None, "without reactions.read the item doesn't say");
    assert_eq!(refused(reads.put_item_reaction("1", &ItemReaction { value: 1 }).await), (403, "WM2003".into()));
    assert_eq!(refused(writes.list_items(&liked(-1)).await), (403, "WM2003".into()));
    writes.put_item_reaction("5", &ItemReaction { value: 1 }).await.unwrap();
    assert_eq!(reaction(&me, "5").await, Some(1));

    // The host's own react does what the person's call does; an unknown item, person or value is refused.
    h.react("3", "3", -1).unwrap();
    assert_eq!(reaction(&h.client(None), "3").await, None);
    assert_eq!(h.react("nope", "3", 1).unwrap_err().code, "WM4001");
    assert_eq!(h.react("3", "99", 1).unwrap_err().code, "WM4001");
    assert_eq!(h.react("3", "3", 7).unwrap_err().code, "WM4051");

    // The module hears each change, once, with who and what.
    let told = delivered(&h, "item.reaction.changed", 5).await;
    let want = [
        json!({"item": "1", "person": "2", "value": 1}),
        json!({"item": "2", "person": "2", "value": -1}),
        json!({"item": "1", "person": "2", "value": 0}),
        json!({"item": "5", "person": "2", "value": 1}),
        json!({"item": "3", "person": "3", "value": -1}),
    ];
    assert_eq!(told.len(), want.len(), "{told:?}");
    for w in &want {
        assert!(told.contains(w), "{w} in {told:?}");
    }
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reaction_is_kept_with_the_host_for_the_next_time() {
    let keep = tempfile::tempdir().unwrap();
    let k = keep.path().to_owned();
    let (_d, h) = start(&with_reactions(), json!({}), |o| o.keep = Some(k.clone()));
    h.react("1", "2", 1).unwrap();
    h.stop().await;
    let (_d, h) = start(&with_reactions(), json!({}), |o| o.keep = Some(k));
    let sam = people()[1].clone();
    assert_eq!(h.client(Some(&sam)).get_item("1", &GetItemParams::default()).await.unwrap().reaction, Some(1));
    h.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn items_are_filtered_sorted_and_counted_by_what_they_have_in_common() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let ids = |p: ItemPage| p.items.into_iter().map(|i| i.id).collect::<Vec<_>>();
    let all = c.list_items(&ListItemsParams { detail: Some(true), limit: Some(500), ..Default::default() }).await.unwrap().items;
    let field = |v: Value| ItemPatch { fields: [("test.console".to_owned(), v)].into(), ..Default::default() };
    c.update_item("1", &field(json!("snes"))).await.unwrap();
    c.update_item("2", &field(json!(["nes", "snes"]))).await.unwrap();
    let wanted = |w: Value| ListItemsParams { r#where: Some(w.to_string()), ..Default::default() };

    // By a module's own field, by several values of it, and by several facets at once.
    assert_eq!(ids(c.list_items(&wanted(json!({"test.console": "snes"}))).await.unwrap()), ["1", "2"]);
    assert_eq!(ids(c.list_items(&wanted(json!({"test.console": ["nes", "gb"]}))).await.unwrap()), ["2"]);
    let genre = all.iter().find(|i| i.id == "1").and_then(|i| i.detail.clone()).unwrap().genres[0].clone();
    assert_eq!(ids(c.list_items(&wanted(json!({"test.console": "snes", "genre": genre}))).await.unwrap()), ["1"]);
    assert_eq!(refused(c.list_items(&wanted(json!({"colour": "red"}))).await), (400, "WM4052".into()));
    assert_eq!(refused(c.list_items(&wanted(json!(["genre"]))).await).0, 400);

    // By score, best first, from any place in the list.
    let best = |p: ListItemsParams| ListItemsParams { sort: Some("score".into()), desc: Some(true), min_score: Some(6.0), ..p };
    let scored = c.list_items(&ListItemsParams { detail: Some(true), ..best(Default::default()) }).await.unwrap().items;
    let scores: Vec<f64> = scored.iter().map(|i| i.detail.as_ref().unwrap().score.unwrap()).collect();
    assert!(!scores.is_empty() && scores.iter().all(|s| *s >= 6.0) && scores.is_sorted_by(|a, b| a >= b), "{scores:?}");
    let second = c.list_items(&best(ListItemsParams { offset: Some(1), limit: Some(1), ..Default::default() })).await.unwrap();
    assert_eq!(second.items[0].id, scored[1].id);
    // One without a year comes last both ways round.
    let undated = all.iter().filter(|i| i.year.is_none()).count();
    for desc in [false, true] {
        let by_year = ListItemsParams { sort: Some("year".into()), desc: Some(desc), limit: Some(500), ..Default::default() };
        let years: Vec<_> = c.list_items(&by_year).await.unwrap().items.iter().map(|i| i.year).collect();
        assert!(years[..years.len() - undated].iter().all(Option::is_some), "{years:?}");
        assert!(years[..years.len() - undated].is_sorted_by(|a, b| if desc { a >= b } else { a <= b }), "{years:?}");
    }
    assert_eq!(refused(c.list_items(&ListItemsParams { desc: Some(true), ..Default::default() }).await).0, 400);
    assert_eq!(refused(c.list_items(&ListItemsParams { sort: Some("colour".into()), ..Default::default() }).await).0, 400);
    let both = ListItemsParams { offset: Some(1), cursor: Some("1".into()), ..Default::default() };
    assert_eq!(refused(c.list_items(&both).await).0, 400);

    // By the kind of the library an item is in.
    let library = c.list_libraries().await.unwrap().libraries.remove(0);
    let of_kind = ListItemsParams { library_kind: Some(library.kind.clone()), limit: Some(500), ..Default::default() };
    let found = c.list_items(&of_kind).await.unwrap().items;
    assert!(!found.is_empty() && found.len() < all.len() && found.iter().any(|i| i.library == library.id));

    // Counting: the most common first, an item with two values counts for both.
    let by = |by: &str| ListFacetsParams { by: by.into(), ..Default::default() };
    let f = c.list_facets(&by("test.console,kind")).await.unwrap();
    assert_eq!(f.count as usize, all.len());
    assert_eq!(
        json!(f.facets[0]),
        json!({"name": "test.console", "values": [{"value": "snes", "count": 2}, {"value": "nes", "count": 1}]})
    );
    assert_eq!(f.facets[1].values.iter().map(|v| v.count).sum::<i64>() as usize, all.len());
    let f = c.list_facets(&ListFacetsParams { r#where: Some(json!({"test.console": "nes"}).to_string()), ..by("decade") }).await.unwrap();
    assert_eq!(f.count, 1);
    assert_eq!(refused(c.list_facets(&by("colour")).await), (400, "WM4052".into()));
    assert_eq!(refused(c.list_facets(&by("")).await).0, 400);
    assert_eq!(refused(h.client_with(None, &caps(&["audit"])).list_facets(&by("genre")).await).0, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_says_whether_its_version_works() {
    let (_d, h) = start(&everything(), json!({}), |_| {});
    let c = h.client(None);
    let failed = VersionReport { works: false, reason: Some("the emulator doesn't start".into()) };
    c.report_version(&VersionReport { works: true, reason: None }).await.unwrap();
    c.report_version(&failed).await.unwrap();
    assert_eq!(refused(c.report_version(&VersionReport { works: false, reason: None }).await).0, 400);
    assert_eq!(h.version_reports(), [VersionReport { works: true, reason: None }, failed]);
}
