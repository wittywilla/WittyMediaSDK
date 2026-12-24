// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module made with the SDK, called as a host calls it, with a host for it to call back.

use axum::{
    body::Body,
    http::{Request, request::Parts},
};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use witty::{
    Boot, Cx, Module, Problem, Timestamp, headers, host,
    module::{
        CommandRequest, Describe, Described, Event, Identified, IdentifiedBatch, Identify, IdentifyBatch, JobRun, Migrate, ModuleClient,
        Person, RequestContext, SourceAnswer, SourceRequest,
    },
    rt::{self, Caller, Http},
    socket,
    web::{Json, Path, Router, get},
};

/// Answers with the token it was called with.
struct Host(Arc<AtomicUsize>);
impl host::HostApi for Host {
    type Ctx = String;
    async fn get_settings(&self, token: String) -> Result<host::Settings, Problem> {
        // Only a person's token has a person's own values.
        let person = if token == "sams" { [("volume".to_owned(), 8.into())].into() } else { Default::default() };
        Ok(host::Settings {
            values: [("token".to_owned(), token.into()), ("volume".to_owned(), 5.into())].into(),
            person,
            ..Default::default()
        })
    }
    async fn renew_token(&self, _: String) -> Result<host::Token, Problem> {
        self.0.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(20)).await;
        Ok(host::Token { token: "renewed".into(), expires: Timestamp::now() + Duration::from_secs(900) })
    }
}

async fn who(cx: Cx, Path(n): Path<u32>) -> Result<Json<Vec<String>>, Problem> {
    let token = |s: host::Settings| s.values["token"].as_str().unwrap().to_owned();
    Ok(Json(vec![
        n.to_string(),
        cx.person().map(|p| p.name.clone()).unwrap_or_default(),
        token(cx.host().get_settings().await?),
        token(cx.host_as_module().get_settings().await?),
    ]))
}

/// A setting each person sets, as the person who asked has it, else the server's.
async fn volume(cx: Cx) -> Result<Json<serde_json::Value>, Problem> {
    Ok(Json(cx.host().get_settings().await?.get("volume").cloned().unwrap_or_default()))
}

struct Running {
    http: Http,
    client: ModuleClient,
    give: mpsc::Sender<host::Token>,
    end: Option<oneshot::Sender<()>>,
    done: tokio::task::JoinHandle<Result<(), Problem>>,
    renewals: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

async fn start(m: Module, lasts: Duration) -> Running {
    let dir = tempfile::tempdir().unwrap();
    let (h, at) = (socket::address(dir.path(), "host"), socket::address(dir.path(), "main"));
    let renewals = Arc::new(AtomicUsize::new(0));
    let guard = |_: &'static witty_api::Operation, p: &Parts| {
        Ok(p.headers["authorization"].to_str().unwrap().trim_start_matches("Bearer ").to_owned())
    };
    tokio::spawn(axum::serve(socket::Listener::bind(&h).unwrap(), host::router(Arc::new(Host(renewals.clone())), guard)).into_future());
    let (boot, booted) = oneshot::channel();
    let (end, ended) = oneshot::channel();
    let (give, given) = mpsc::channel(4);
    boot.send(Boot { token: "first".into(), expires: Timestamp::now() + lasts, secret: "s3cret".into(), log_topics: vec![] }).unwrap();
    let to = at.clone();
    let done = tokio::spawn(async move { m.serve(&h, &to, (booted, given, ended)).await });
    let http = Http::new(&at);
    let client = ModuleClient(Caller::new(http.clone(), rt::bearer("s3cret").unwrap()));
    for _ in 0..200 {
        if client.ready().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Running { http, client, give, end: Some(end), done, renewals, _dir: dir }
}

fn asked(path: &str, token: Option<&str>) -> Request<Body> {
    let cx = RequestContext {
        request: "r1".into(),
        person: Some(Person { id: "1".into(), name: "Sam".into(), ..Default::default() }),
        ..Default::default()
    };
    let mut r = Request::builder().uri(format!("http://m{path}")).header("authorization", "Bearer s3cret");
    if let Some(t) = token {
        r = r.header(headers::TOKEN, t).header(headers::CONTEXT, BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(&cx).unwrap()));
    }
    r.body(Body::empty()).unwrap()
}

async fn text(r: axum::response::Response) -> String {
    String::from_utf8(axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap()
}

#[tokio::test]
async fn a_route_acts_for_the_person_who_asked() {
    let r = start(Module::new().routes(Router::new().route("/who/{n}", get(who))), Duration::from_secs(900)).await;
    let a = r.http.send(asked("/http/who/7", Some("sams"))).await.unwrap();
    assert_eq!(text(a).await, r#"["7","Sam","sams","first"]"#);
    let a = r.http.send(asked("/http/who/7", None)).await.unwrap();
    assert_eq!(text(a).await, r#"["7","","first","first"]"#, "without a person it is the module");
}

/// The module may see more than the person, so it never answers a person as itself by mistake.
#[tokio::test]
async fn a_person_without_a_token_is_not_answered() {
    let r = start(Module::new().routes(Router::new().route("/who/{n}", get(who))), Duration::from_secs(900)).await;
    let mut q = asked("/http/who/7", Some("sams"));
    q.headers_mut().remove(headers::TOKEN);
    let a = r.http.send(q).await.unwrap();
    assert!(a.status().is_client_error() || a.status().is_server_error(), "{}", a.status());
    assert!(!text(a).await.contains("Sam"));
}

#[tokio::test]
async fn a_setting_is_the_persons_when_the_call_has_one_else_the_servers() {
    let r = start(Module::new().routes(Router::new().route("/volume", get(volume))), Duration::from_secs(900)).await;
    assert_eq!(text(r.http.send(asked("/http/volume", Some("sams"))).await.unwrap()).await, "8");
    assert_eq!(text(r.http.send(asked("/http/volume", None)).await.unwrap()).await, "5", "a call without a person");
}

#[tokio::test]
async fn only_the_host_is_answered() {
    let r = start(Module::new().routes(Router::new().route("/who/{n}", get(who))), Duration::from_secs(900)).await;
    for path in ["/http/who/7", "/v1/jobs/x", "/.well-known/witty/health"] {
        let mut q = asked(path, Some("sams"));
        q.headers_mut().insert("authorization", "Bearer guess".parse().unwrap());
        assert_eq!(r.http.send(q).await.unwrap().status(), 401, "{path}");
    }
}

#[tokio::test]
async fn the_token_is_renewed_once_for_everyone() {
    let r = start(Module::new().routes(Router::new().route("/who/{n}", get(who))), Duration::from_secs(5)).await;
    let call = || {
        let http = r.http.clone();
        tokio::spawn(async move { text(http.send(asked("/http/who/7", None)).await.unwrap()).await })
    };
    let calls: Vec<_> = (0..8).map(|_| call()).collect();
    for c in calls {
        assert_eq!(c.await.unwrap(), r#"["7","","renewed","renewed"]"#);
    }
    assert_eq!(r.renewals.load(Ordering::SeqCst), 1);
}

/// Nobody calls the module and it asks the host nothing: its token is renewed all the same, and only once.
#[tokio::test]
async fn an_idle_module_keeps_its_token() {
    let r = start(Module::new(), Duration::from_secs(3)).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(r.renewals.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn one_whose_token_ran_out_goes_on_with_the_one_it_is_given() {
    let r = start(Module::new().routes(Router::new().route("/who/{n}", get(who))), Duration::ZERO).await;
    let http = r.http.clone();
    let waiting = tokio::spawn(async move { text(http.send(asked("/http/who/7", None)).await.unwrap()).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished(), "it waits for the host");
    r.give.send(host::Token { token: "given".into(), expires: Timestamp::now() + Duration::from_secs(900) }).await.unwrap();
    assert_eq!(waiting.await.unwrap(), r#"["7","","given","given"]"#);
    assert_eq!(r.renewals.load(Ordering::SeqCst), 0, "one that ran out isn't used to ask for another");
}

#[tokio::test]
async fn events_are_handled_once_unless_they_fail() {
    let n = Arc::new(AtomicUsize::new(0));
    let count = n.clone();
    let m = Module::new().event("user.deleted", move |_, _| {
        let first = count.fetch_add(1, Ordering::SeqCst) == 0;
        async move { if first { Err(Problem::new(500, "X1", "Not now", "")) } else { Ok(()) } }
    });
    let r = start(m, Duration::from_secs(900)).await;
    let e = Event { id: "e1".into(), r#type: "user.deleted".into(), ..Default::default() };
    assert_eq!(r.client.deliver_event(&e).await.unwrap_err().code, "X1");
    for _ in 0..3 {
        r.client.deliver_event(&e).await.unwrap();
    }
    assert_eq!(n.load(Ordering::SeqCst), 2);
    let other = Event { r#type: "other".into(), ..e };
    assert_eq!(r.client.deliver_event(&other).await.unwrap_err().code, "WM3001");
}

#[tokio::test]
async fn a_source_answers_the_request_the_host_asks() {
    let m = Module::new().source("people", |_, q: SourceRequest| async move {
        // A page of what was asked: from the cursor, as many as the limit says, for the params' kind.
        let kind = q.params.get("kind").and_then(|k| k.as_str()).unwrap_or_default().to_owned();
        let from: usize = q.cursor.as_deref().unwrap_or("0").parse().unwrap();
        let limit = q.limit.unwrap_or(50) as usize;
        let one = |n: i64| BTreeMap::from([("id".to_owned(), n.into()), ("kind".to_owned(), kind.clone().into())]);
        let all: Vec<_> = (0..5).map(one).collect();
        let items: Vec<_> = all.iter().skip(from).take(limit).cloned().collect();
        let next = (from + limit < all.len()).then(|| (from + limit).to_string());
        Ok(SourceAnswer { items, next, total: Some(all.len() as i64), refresh_sec: Some(2), ..Default::default() })
    });
    let r = start(m, Duration::from_secs(900)).await;
    let ask = SourceRequest { params: [("kind".to_owned(), "admin".into())].into(), cursor: None, limit: Some(2) };
    let first = r.client.ui_source("people", &ask).await.unwrap();
    let ids: Vec<_> = first.items.iter().map(|i| (i["id"].clone(), i["kind"].clone())).collect();
    assert_eq!(ids, [(0.into(), "admin".into()), (1.into(), "admin".into())]);
    assert_eq!((first.next.as_deref(), first.total), (Some("2"), Some(5)));
    assert_eq!(first.refresh_sec, Some(2), "what is changing now is asked for again");
    let last = r.client.ui_source("people", &SourceRequest { cursor: Some("4".into()), ..ask.clone() }).await.unwrap();
    assert_eq!((last.items.len(), last.next), (1, None), "the end has no next page");
    let none = r.client.ui_source("nobody", &ask).await.unwrap_err();
    assert_eq!(none.code, "WM3001", "a source nothing answers");
    let wrong = r.client.ui_source("people", &SourceRequest { limit: Some(0), ..ask }).await;
    assert!(wrong.is_ok(), "the module's own handler decides what a limit of 0 is");
}

#[tokio::test]
async fn a_command_answers_the_page_command_the_app_sent() {
    use serde::Deserialize;
    use serde_json::Value;
    use witty::Answer;
    let m = Module::new()
        .command("rename", |_, q: CommandRequest| async move {
            let name = q.params.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_owned();
            if name == "taken" {
                // A form's wrong fields are the Answer's `errors`: 200, and the form stays open.
                return Ok(Answer::errors([("name", "is taken")]));
            }
            if q.screen != "settings" || q.section.as_deref() != Some("form") || q.item.as_deref() != Some("tv:7") {
                return Err(Problem::mismatch("not what the app sent"));
            }
            Ok(Answer::refresh().with_message("Renamed", "success"))
        })
        .command("fail", |_, _: CommandRequest| async move { Err(Problem::new(409, "WM4009", "Busy", "try later")) });
    let r = start(m, Duration::from_secs(900)).await;
    let ask = CommandRequest {
        screen: "settings".into(),
        section: Some("form".into()),
        item: Some("tv:7".into()),
        params: [("name".to_owned(), "new".into())].into(),
    };
    let done = r.client.ui_command("rename", &ask).await.unwrap();
    let done = Answer::deserialize(Value::Object(done.into_iter().collect())).unwrap();
    assert_eq!(done, Answer::refresh().with_message("Renamed", "success"), "screen, section, item and params arrive");
    assert_eq!(done.message, "Renamed");
    let taken = CommandRequest { params: [("name".to_owned(), "taken".into())].into(), ..ask.clone() };
    let form = r.client.ui_command("rename", &taken).await.unwrap();
    let form = Answer::deserialize(Value::Object(form.into_iter().collect())).unwrap();
    assert_eq!(form.errors.get("name").map(String::as_str), Some("is taken"), "field errors come through intact");
    let none = r.client.ui_command("nobody", &ask).await.unwrap_err();
    assert_eq!((none.status, none.code.as_str()), (404, "WM4001"), "a command the module doesn't have");
    let failed = r.client.ui_command("fail", &ask).await.unwrap_err();
    assert_eq!((failed.status, failed.code.as_str()), (409, "WM4009"), "a failure is a Problem");
}

#[tokio::test]
async fn what_a_module_leaves_out() {
    let r = start(Module::new(), Duration::from_secs(900)).await;
    r.client.lifecycle_enable().await.unwrap();
    r.client.lifecycle_backup().await.unwrap();
    assert_eq!(r.client.run_job("tidy", &JobRun::default()).await.unwrap_err().code, "WM3001");
    assert_eq!(r.client.lifecycle_migrate(&Migrate { from: 1, to: 2 }).await.unwrap_err().code, "WM3001", "a migration can't be skipped");
}

#[tokio::test]
async fn the_doctor_answers_its_checks_and_is_missing_when_left_out() {
    use witty::module::{DoctorAnswer, DoctorCheck, DoctorCheckStatus};
    let m = Module::new().doctor(|_| async {
        Ok(DoctorAnswer {
            checks: vec![
                DoctorCheck {
                    id: "disc-reader".into(),
                    title: "The disc reader".into(),
                    status: DoctorCheckStatus::Pass,
                    ..Default::default()
                },
                DoctorCheck {
                    id: "keys".into(),
                    title: "The key database".into(),
                    status: DoctorCheckStatus::Warn,
                    detail: Some("It is a year old.".into()),
                    fix: Some("Update it.".into()),
                },
            ],
        })
    });
    let r = start(m, Duration::from_secs(900)).await;
    let a = r.client.doctor().await.unwrap();
    assert_eq!(a.checks.len(), 2);
    assert_eq!(
        (a.checks[1].id.as_str(), a.checks[1].status, a.checks[1].fix.as_deref()),
        ("keys", DoctorCheckStatus::Warn, Some("Update it."))
    );
    let r = start(Module::new(), Duration::from_secs(900)).await;
    assert_eq!(r.client.doctor().await.unwrap_err().code, "WM3001");
}

#[tokio::test]
async fn scan_hooks_and_checks_answer_and_are_missing_when_left_out() {
    let m = Module::new()
        .check("up", |_| async { Ok(witty::module::CheckResult { ok: true, ..Default::default() }) })
        .identify(|_, f: Identify| async move { Ok(Identified { claim: f.path.ends_with(".rom"), ..Default::default() }) })
        .scan_identify_batch(|_, b: IdentifyBatch| async move {
            let results = b.files.iter().map(|f| Identified { claim: f.path.ends_with(".rom"), ..Default::default() }).collect();
            Ok(IdentifiedBatch { results })
        })
        .describe(|_, _: Describe| async {
            Ok(Described { fields: [("console".to_owned(), serde_json::json!("x"))].into(), ..Default::default() })
        });
    let r = start(m, Duration::from_secs(900)).await;
    let file = Identify { library: "l".into(), kind: "games".into(), path: "a.rom".into(), ..Default::default() };
    assert!(r.client.scan_identify(&file).await.unwrap().claim);
    let two = IdentifyBatch {
        library: "l".into(),
        kind: "games".into(),
        folder: String::new(),
        files: vec![file.clone(), Identify { path: "b.txt".into(), ..file.clone() }],
    };
    let claims: Vec<bool> = r.client.scan_identify_batch(&two).await.unwrap().results.iter().map(|i| i.claim).collect();
    assert_eq!(claims, [true, false], "one answer for each file, in order");
    assert!(r.client.run_check("up").await.unwrap().ok);
    assert_eq!(r.client.run_check("down").await.unwrap_err().code, "WM3001");
    let item = Describe { item: "i".into(), library: "l".into(), kind: "games".into(), module_kind: None, path: "a.rom".into() };
    assert!(r.client.scan_describe(&item).await.unwrap().fields.contains_key("console"));

    let r = start(Module::new(), Duration::from_secs(900)).await;
    assert_eq!(r.client.run_check("up").await.unwrap_err().code, "WM3001");
    assert_eq!(r.client.scan_identify(&file).await.unwrap_err().code, "WM3001");
    assert_eq!(r.client.scan_identify_batch(&two).await.unwrap_err().code, "WM3001");
}

#[tokio::test]
async fn a_panic_is_one_failed_answer() {
    async fn bad() -> &'static str {
        panic!("on purpose")
    }
    let r = start(Module::new().routes(Router::new().route("/bad", get(bad))), Duration::from_secs(900)).await;
    let a = r.http.send(asked("/http/bad", None)).await.unwrap();
    assert_eq!(a.status(), 500);
    assert!(!text(a).await.contains("on purpose"));
    r.client.health().await.unwrap();
}

#[tokio::test]
async fn it_stops_when_the_host_is_gone_and_finishes_what_it_was_doing() {
    let stopped = Arc::new(AtomicUsize::new(0));
    let s = stopped.clone();
    let m = Module::new()
        .job("slow", |_, _| async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(())
        })
        .stop(move |_| {
            s.fetch_add(1, Ordering::SeqCst);
            async { Ok(()) }
        });
    let mut r = start(m, Duration::from_secs(900)).await;
    let c = r.client.clone();
    let job = tokio::spawn(async move { c.run_job("slow", &JobRun::default()).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(r.end.take());
    job.await.unwrap().expect("a job under way is finished");
    tokio::time::timeout(Duration::from_secs(5), r.done).await.unwrap().unwrap().unwrap();
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn every_lifecycle_call_reaches_its_handler_and_start_runs_once_first() {
    use witty::module::{Install, Uninstall, Upgrade};
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let note = |what: &str| {
        let (seen, what) = (seen.clone(), what.to_owned());
        move || seen.lock().unwrap().push(what.clone())
    };
    let (start_, stop, enable, disable) = (note("start"), note("stop"), note("enable"), note("disable"));
    let (install, upgrade, uninstall) = (seen.clone(), seen.clone(), seen.clone());
    let m = Module::new()
        .start(move |_| {
            start_();
            async { Ok(()) }
        })
        .stop(move |_| {
            stop();
            async { Ok(()) }
        })
        .enable(move |_| {
            enable();
            async { Ok(()) }
        })
        .disable(move |_| {
            disable();
            async { Ok(()) }
        })
        .install(move |_, a: Install| {
            install.lock().unwrap().push(format!("install {}", a.version));
            async { Ok(()) }
        })
        .upgrade(move |_, a: Upgrade| {
            upgrade.lock().unwrap().push(format!("upgrade {} {}", a.from, a.to));
            async { Ok(()) }
        })
        .uninstall(move |_, a: Uninstall| {
            uninstall.lock().unwrap().push(format!("uninstall {}", a.remove_data));
            async { Err(Problem::new(409, "WM4009", "Not now", "a disc is being read")) }
        });
    let mut r = start(m, Duration::from_secs(900)).await;
    r.client.ready().await.unwrap();
    r.client.lifecycle_install(&Install { version: "1.0.0".into() }).await.unwrap();
    r.client.lifecycle_upgrade(&Upgrade { from: "1.0.0".into(), to: "1.1.0".into() }).await.unwrap();
    r.client.lifecycle_enable().await.unwrap();
    r.client.lifecycle_disable().await.unwrap();
    let refused = r.client.lifecycle_uninstall(&Uninstall { remove_data: true }).await.unwrap_err();
    assert_eq!((refused.status, refused.code.as_str()), (409, "WM4009"), "an error keeps its code");
    r.end.take();
    r.done.await.unwrap().unwrap();
    let all = seen.lock().unwrap().clone();
    assert_eq!(all, ["start", "install 1.0.0", "upgrade 1.0.0 1.1.0", "enable", "disable", "uninstall true", "stop"]);
}

/// Without the host's variables there is nothing to serve: it says so and exits, as a program that
/// was run by hand does.
#[tokio::test]
async fn a_module_run_by_hand_exits_with_a_usage_code() {
    assert!(std::env::var_os("WITTY_HOST_SOCKET").is_none());
    let code = Module::new().run().await;
    assert_eq!(format!("{code:?}"), format!("{:?}", std::process::ExitCode::from(2)));
}
