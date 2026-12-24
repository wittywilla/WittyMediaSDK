// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::{HostClient, Problem, Timestamp, headers, host, host::Token, module};
use axum::{extract::FromRequestParts, http::request::Parts};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::sync::{Mutex, mpsc, watch};
use witty_api::{
    Operation,
    rt::{self, Caller, Http},
};

/// What a handler is given: who asked, and the host.
#[derive(Debug, Clone)]
pub struct Cx {
    pub(crate) http: Http,
    pub(crate) module: HostClient,
    pub(crate) request: Arc<module::RequestContext>,
    pub(crate) delegated: Option<HostClient>,
}

impl Cx {
    /// The host, as the person who asked: it sees and does what both they and the module may. In
    /// a job, an event or a route anyone may call there is no person, and it is the module.
    pub fn host(&self) -> &HostClient {
        self.delegated.as_ref().unwrap_or(&self.module)
    }

    /// The host, as the module itself, with everything it was granted. Don't show a person what
    /// it finds unless they may see it.
    pub fn host_as_module(&self) -> &HostClient {
        &self.module
    }

    /// The module's id, as its manifest says (`WITTY_MODULE`). [`crate::routes_base`] is where the
    /// server serves its routes.
    pub fn module_id(&self) -> &'static str {
        crate::module_id()
    }

    /// Who asked.
    pub fn person(&self) -> Option<&module::Person> {
        self.request.person.as_ref()
    }

    /// The language to answer in, as a BCP 47 tag, when the host knows it.
    pub fn locale(&self) -> Option<&str> {
        self.request.locale.as_deref()
    }

    /// The calling app's device, when an app session is behind the call. Jobs, events and the
    /// host's own calls have none.
    pub fn device(&self) -> Option<&module::Device> {
        self.request.device.as_ref()
    }

    /// What kind of profile asks: an adult's, a child's or a guest's. `None` without a person.
    pub fn kind(&self) -> Option<module::RequestContextKind> {
        self.request.kind
    }

    /// Whether the person gave their password with this request, on a route that says
    /// `x-witty-confirm`. The module never sees the password.
    pub fn confirmed(&self) -> bool {
        self.request.confirmed == Some(true)
    }

    /// Whether the request came from outside the server's own network.
    pub fn away(&self) -> bool {
        self.request.away == Some(true)
    }

    /// The host and port the device used to reach the server, on a request and in a socket's handler, when the
    /// server knows it: for an address to give the same device. Never decide with it what somebody may do.
    pub fn reached(&self) -> Option<&module::Reached> {
        self.request.reached.as_ref()
    }

    /// The time zone the person goes by, as an IANA name such as `Europe/London`. `None` when the server doesn't know
    /// it: then the server's own is the best guess.
    pub fn time_zone(&self) -> Option<&str> {
        self.request.time_zone.as_deref()
    }

    /// Whether the person reads times on a 12-hour or a 24-hour clock. `None` when it isn't known: then as is usual
    /// for the locale.
    pub fn clock(&self) -> Option<module::RequestContextClock> {
        self.request.clock
    }

    /// A name for the sign-in behind the request, the same until the person signs out, to keep
    /// things per sign-in. It isn't a token and opens nothing.
    pub fn sign_in(&self) -> Option<&str> {
        self.request.sign_in.as_deref()
    }

    /// The id of the request, which the host's log has too.
    pub fn request_id(&self) -> &str {
        &self.request.request
    }

    /// When the host stops waiting.
    pub fn deadline(&self) -> Option<Timestamp> {
        self.request.deadline
    }

    /// Reads the file a person uploaded for a page command, which the command was given in
    /// `params.upload`, as it comes. A request with no upload is a 400.
    pub async fn upload(&self, r: &module::CommandRequest) -> Result<witty_api::Upload, Problem> {
        let id = r.params.get("upload").and_then(serde_json::Value::as_str).ok_or_else(|| Problem::missing("params.upload"))?;
        self.module.upload(id).await
    }

    /// Reports how far a task has got, from 0 to 1, with a line of what is going on: for a diagnose
    /// (`DiagnoseRequest::task`), or a task the module made. A diagnose that says nothing for a
    /// minute is failed by the host.
    pub async fn task_progress(&self, task: &str, done: f64, detail: &str) -> Result<(), Problem> {
        let p = host::TaskPatch {
            progress: Some(done.clamp(0.0, 1.0)),
            detail: Some(detail.chars().take(200).collect()).filter(|d: &String| !d.is_empty()),
            ..Default::default()
        };
        self.module.patch_task(task, &p).await
    }

    /// Reports how far a job has got, from 0 to 1.
    pub async fn progress(&self, run: &module::JobRun, done: f64, note: &str) -> Result<(), Problem> {
        let p = host::Progress {
            run: run.run.clone(),
            done: Some(done.clamp(0.0, 1.0)),
            note: Some(note.into()).filter(|n: &String| !n.is_empty()),
        };
        self.module.job_progress(&p).await
    }

    pub(crate) fn of(&self, h: &axum::http::HeaderMap) -> Result<Self, Problem> {
        let text = |name| h.get(name).map(|v| v.to_str().map_err(|_| Problem::mismatch(format!("{name} isn't text")))).transpose();
        let mut cx = self.clone();
        if let Some(c) = text(headers::CONTEXT)? {
            let json = BASE64_URL_SAFE_NO_PAD.decode(c).ok();
            let read = json.and_then(|b| serde_json::from_slice(&b).ok());
            cx.request = Arc::new(read.ok_or_else(|| Problem::mismatch(format!("{} can't be read", headers::CONTEXT)))?);
        }
        if let Some(t) = text(headers::TOKEN)? {
            cx.delegated = Some(HostClient(Caller::new(self.http.clone(), rt::bearer(t)?)));
        }
        // Without it `host()` would be the module, which may see more than the person who asks.
        if cx.request.person.is_some() && cx.delegated.is_none() {
            return Err(Problem::mismatch(format!("a call for a person has no {}", headers::TOKEN)));
        }
        Ok(cx)
    }
}

/// A route takes a `Cx` like any other part of a request.
impl<S: Send + Sync> FromRequestParts<S> for Cx {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Problem> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(|| Problem::new(500, "WM3004", "Something went wrong", "the route isn't one of a module's"))
    }
}

/// A process token that renews itself.
#[derive(Debug, Clone)]
pub struct HostToken {
    http: Http,
    now: Arc<watch::Sender<Token>>,
    /// Held by the one call that renews it.
    renewing: Arc<Mutex<()>>,
}

/// How long before it runs out a token is renewed.
const EARLY: Duration = Duration::from_secs(60);

/// How long a call waits for the host to give a token, when the last one ran out. The host looks twice a minute.
const GIVEN: Duration = Duration::from_secs(35);

impl HostToken {
    /// Starts with the token a process is given.
    pub fn new(http: Http, token: String, expires: Timestamp) -> Self {
        Self { http, now: Arc::new(watch::Sender::new(Token { token, expires })), renewing: Arc::default() }
    }

    /// A client of the host that uses it.
    pub fn client(self) -> HostClient {
        HostClient(Caller::new(self.http.clone(), self))
    }

    /// Renews it while the module has nothing to ask the host: one that ran out can't be used to ask for the next. The
    /// host gives another when that was missed, as after a sleep of the computer. It never ends.
    pub(crate) async fn keep(self, mut given: mpsc::Receiver<Token>) {
        let mut open = true;
        loop {
            let left = self.left().saturating_sub(EARLY).max(Duration::from_secs(1));
            tokio::select! {
                next = given.recv(), if open => match next {
                    Some(t) => self.take(t),
                    None => open = false,
                },
                () = async {
                    tokio::time::sleep(left).await;
                    // A host that doesn't answer is asked again in a while.
                    if self.current().await.is_err() {
                        tokio::time::sleep(EARLY).await;
                    }
                } => {}
            }
        }
    }

    /// Goes on with this token, if it lasts longer than the one there is.
    fn take(&self, t: Token) {
        self.now.send_if_modified(|now| {
            let longer = t.expires > now.expires;
            if longer {
                *now = t;
            }
            longer
        });
    }

    fn left(&self) -> Duration {
        Duration::try_from(self.now.borrow().expires.duration_since(Timestamp::now())).unwrap_or_default()
    }

    async fn current(&self) -> Result<String, Problem> {
        if self.left() < EARLY {
            // Calls that come during a renewal wait for it here, so there is only ever one.
            let _one = self.renewing.lock().await;
            let left = self.left();
            if left.is_zero() {
                let mut now = self.now.subscribe();
                let given = now.wait_for(|t| t.expires > Timestamp::now());
                if !matches!(tokio::time::timeout(GIVEN, given).await, Ok(Ok(_))) {
                    return Err(Problem::unreachable("this module's token ran out, and the host gave it no other yet"));
                }
            } else if left < EARLY {
                let old = self.now.borrow().token.clone();
                let c = HostClient(Caller::new(self.http.clone(), rt::bearer(&old)?).within(Duration::from_secs(10)));
                match c.renew_token().await {
                    Ok(t) => self.take(t),
                    // The one there is may still do.
                    Err(e) if self.left().is_zero() => return Err(e),
                    Err(_) => {}
                }
            }
        }
        Ok(self.now.borrow().token.clone())
    }
}

impl rt::Authorize for HostToken {
    fn headers(&self, _: &'static Operation) -> Pin<Box<dyn Future<Output = Result<axum::http::HeaderMap, Problem>> + Send>> {
        let t = self.clone();
        Box::pin(async move { rt::bearer(&t.current().await?) })
    }
}
