// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's own routes: who may call each, and passing a request on.

use crate::process::{Asked, Lease};
use axum::{
    body::Body,
    http::{HeaderMap, HeaderName, Request, Response, header},
};
use std::time::Duration;
use witty_api::{Problem, module::Person};
use witty_doc::{Doc, Op};

/// Who may call a route, from its `x-witty-auth`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    /// Anyone signed in.
    User,
    /// Administrators.
    Admin,
    /// Whoever holds a ticket the host made for it, such as a player that can't sign in.
    Ticket,
    /// The host itself, in-process, for its own reads of the module (a feature's byte route, as a
    /// transcode source). The server never mounts it for apps or sessions: to them it isn't there.
    Host,
}

/// A module's routes.
#[derive(Debug, Clone)]
pub struct Routes(Doc);

impl Routes {
    /// Those of a routes document.
    pub fn new(d: Doc) -> Self {
        Self(d)
    }

    /// Every operation.
    pub fn all(&self) -> &[Op] {
        &self.0.ops
    }

    /// Finds an operation by its id.
    pub fn named(&self, id: &str) -> Option<&Op> {
        self.0.ops.iter().find(|o| o.id == id)
    }

    /// Finds the operation a request is for. Where two fit, the one with more of its path spelled
    /// out is meant.
    pub fn find(&self, method: &str, path: &str) -> Option<&Op> {
        let fits = |o: &&Op| {
            let (mut a, mut b) = (o.path.split('/'), path.split('/'));
            loop {
                match (a.next(), b.next()) {
                    (None, None) => return true,
                    (Some(t), Some(v)) if t == v || (t.starts_with('{') && !v.is_empty()) => {}
                    _ => return false,
                }
            }
        };
        self.0.ops.iter().filter(|o| o.method == method).filter(fits).min_by_key(|o| o.path.matches('{').count())
    }

    /// Finds a request's operation, if this person may call it. `None` is nobody, and `ticket`
    /// says the request came with a good ticket for this operation.
    pub fn allow(&self, method: &str, path: &str, person: Option<&Person>, ticket: impl FnOnce(&Op) -> bool) -> Result<&Op, Problem> {
        let op =
            self.find(method, path).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("{method} {path}")))?;
        let ok = match auth(op) {
            // The host reads these itself: for anybody else there is no such route.
            Auth::Host => return Err(Problem::new(404, "WM3007", "There is no such operation", format!("{method} {path}"))),
            Auth::Ticket => ticket(op),
            Auth::User => person.is_some(),
            Auth::Admin => person.is_some_and(|p| p.admin),
        };
        match ok {
            true => Ok(op),
            false if person.is_none() => Err(Problem::new(401, "WM2006", "Sign in first", op.id.clone())),
            false => Err(Problem::new(403, "WM2007", "This account may not do that", op.id.clone())),
        }
    }
}

/// The process that answers an operation (`x-witty-process`): empty for the main one.
pub fn process(op: &Op) -> &str {
    op.ext.get("x-witty-process").and_then(|v| v.as_str()).unwrap_or("")
}

/// Who may call an operation. One that doesn't say is for administrators.
pub fn auth(op: &Op) -> Auth {
    match op.ext.get("x-witty-auth").and_then(|v| v.as_str()) {
        Some("user") => Auth::User,
        Some("ticket") => Auth::Ticket,
        Some("host") => Auth::Host,
        _ => Auth::Admin,
    }
}

/// Headers that are between the caller and the host, and that a module must never see or set.
const OURS: [HeaderName; 9] = [
    header::AUTHORIZATION,
    header::COOKIE,
    header::SET_COOKIE,
    header::CONNECTION,
    header::UPGRADE,
    header::TRANSFER_ENCODING,
    header::TE,
    header::TRAILER,
    header::HOST,
];

/// The headers a person's password comes in, for a route that says `x-witty-confirm`. The host
/// checks them and drops them: a module never sees a password.
pub const CONFIRM_PASSWORD: &str = "x-wms-confirm-password";
/// The two-factor code that goes with [`CONFIRM_PASSWORD`].
pub const CONFIRM_CODE: &str = "x-wms-confirm-code";

fn clean(h: &mut HeaderMap) {
    let ours = ["witty-", "proxy-", "x-wms-confirm-"];
    let own: Vec<HeaderName> = h.keys().filter(|k| ours.iter().any(|p| k.as_str().starts_with(p))).cloned().collect();
    for k in OURS.iter().chain(&own) {
        h.remove(k);
    }
}

/// How much of a request body a route takes when it says nothing: 1 MB.
pub const DEFAULT_BODY: u64 = 1 << 20;

/// The most any route may take: 4 GB.
pub const MOST_BODY: u64 = 4 << 30;

/// The most a route's request body may be, in bytes: its `x-witty-max-body`, or [`DEFAULT_BODY`].
pub fn max_body(op: &Op) -> u64 {
    op.max_body.unwrap_or(DEFAULT_BODY).min(MOST_BODY)
}

/// Holds a request's body to what the route takes. One that says it is longer is refused at
/// once; one that goes on past it is cut off, so the module's read fails. The body is not read
/// here: it goes on as a stream. A route that says `x-witty-body: stream` takes any length, so its
/// body goes on as it is.
pub fn limit(op: &Op, mut r: Request<Body>) -> Result<Request<Body>, Problem> {
    // What the route says about its answer goes with the request to [`forward`].
    r.extensions_mut().insert(Said::of(op));
    if op.stream_body {
        return Ok(r);
    }
    let max = max_body(op);
    let said = r.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if said.is_some_and(|n| n > max) {
        return Err(Problem::new(413, "WM5011", "The body is more than the route takes", format!("{} takes at most {max} bytes", op.id))
            .fix("Send less, or in pieces."));
    }
    let (parts, body) = r.into_parts();
    Ok(Request::from_parts(parts, Body::new(http_body_util::Limited::new(body, usize::try_from(max).unwrap_or(usize::MAX)))))
}

/// Whether a route asks for the person's password with the request (`x-witty-confirm`). The host
/// checks it, refuses the request without it or with a wrong one ([`confirmed`]), and tells the module
/// only that it was right.
pub fn confirms(op: &Op) -> bool {
    op.ext.get("x-witty-confirm").is_some_and(|v| *v == true)
}

/// Whether the person confirmed a request, for the module to hear (`RequestContext.confirmed`): true
/// only when it needs their password and the host checked the one they gave. `given` is whether that was
/// right, and `None` when there was none.
///
/// # Errors
/// It needs the password, and none was given (WM4062) or a wrong one (WM2011). The module isn't called.
pub fn confirmed(needs: bool, given: Option<bool>) -> Result<bool, Problem> {
    match given {
        _ if !needs => Ok(false),
        Some(true) => Ok(true),
        Some(false) => Err(Problem::new(403, "WM2011", "That password isn't right", "give the password of the account that is signed in")),
        None => Err(unconfirmed()),
    }
}

/// What is answered to a request that needs the person's password and came without it. An app asks for
/// the password then, and sends the request again with it.
pub fn unconfirmed() -> Problem {
    Problem::new(403, "WM4062", "It needs your password", "this runs only when the person has just given their password")
        .fix("Ask the person for their password in the app, and send the request again with it.")
}

/// The most time a route may take, from `x-witty-timeout`.
pub fn timeout(op: &Op) -> Option<Duration> {
    op.ext.get("x-witty-timeout").and_then(|v| v.as_str()).and_then(witty_manifest::duration)
}

/// The most bytes a route may answer, from `x-witty-max-answer`.
pub fn max_answer(op: &Op) -> Option<u64> {
    op.ext.get("x-witty-max-answer").and_then(|v| v.as_str()).and_then(witty_manifest::size)
}

/// What a route says about its answer.
#[derive(Debug, Clone, Copy, Default)]
struct Said {
    time: Option<Duration>,
    most: Option<u64>,
    sandbox: bool,
}

impl Said {
    fn of(op: &Op) -> Self {
        let sandbox = op.ext.get("x-witty-csp").is_some_and(|v| v == "sandboxed-page");
        Self { time: timeout(op), most: max_answer(op), sandbox }
    }
}

fn too_slow(time: Duration) -> Problem {
    Problem::new(504, "WM5013", "A route took longer than it may", format!("it may take {time:?}"))
}

fn too_long(most: u64) -> Problem {
    Problem::new(502, "WM5014", "A route answered more than it may", format!("it may answer {most} bytes"))
}

/// Passes a request on to the module's route at the same path, and its answer back as it comes.
/// The process stays up until the answer has been read.
pub async fn forward(lease: Lease, asked: &Asked, mut r: Request<Body>) -> Result<Response<Body>, Problem> {
    clean(r.headers_mut());
    r.headers_mut().extend(lease.headers(asked)?);
    let said = r.extensions_mut().remove::<Said>().unwrap_or_default();
    let target = r.uri().path_and_query().map_or("/", |p| p.as_str());
    *r.uri_mut() = format!("http://witty/http{target}").parse().map_err(|_| Problem::mismatch("the address can't be read"))?;
    *r.version_mut() = axum::http::Version::HTTP_11;
    let until = said.time.map(|t| tokio::time::Instant::now() + t);
    let mut a = match said.time {
        Some(t) => tokio::time::timeout(t, lease.http().send(r)).await.map_err(|_| too_slow(t))??,
        None => lease.http().send(r).await?,
    };
    clean(a.headers_mut());
    a.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    if said.sandbox {
        a.headers_mut().append(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("sandbox allow-scripts allow-forms"));
    }
    let (parts, body) = a.into_parts();
    let mut body = Body::new(body);
    if let Some(most) = said.most {
        let length = parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        if length.is_some_and(|n| n > most) {
            return Err(too_long(most));
        }
        // One that doesn't say its length is cut off where it goes past.
        body = Body::new(http_body_util::Limited::new(body, usize::try_from(most).unwrap_or(usize::MAX)));
    }
    let ends = until.map(|at| Box::pin(tokio::time::sleep_until(at)));
    Ok(Response::from_parts(parts, Body::new(Held { body, ends, _lease: lease })))
}

/// A body that stops, with an error, as soon as `over` resolves: a stream the person may no longer
/// have. It is woken for it even while the module sends nothing.
pub fn cut(body: Body, over: crate::socket::Over) -> Body {
    Body::new(Cut { body, over: std::sync::Mutex::new(Some(over)) })
}

struct Cut {
    body: Body,
    /// In a lock only so that the body may be shared between threads, as a body has to be.
    over: std::sync::Mutex<Option<crate::socket::Over>>,
}

impl axum::body::HttpBody for Cut {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        let slot = self.over.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        // None is one that already resolved: it stays cut.
        if slot.as_mut().is_none_or(|o| o.as_mut().poll(cx).is_ready()) {
            *slot = None;
            return std::task::Poll::Ready(Some(Err(axum::Error::new("turned off for this profile"))));
        }
        std::pin::Pin::new(&mut self.body).poll_frame(cx)
    }
    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
    }
}

/// A body that keeps its process from being stopped.
struct Held {
    body: Body,
    /// When a route with a time limit has to be done.
    ends: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    _lease: Lease,
}

impl axum::body::HttpBody for Held {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        if self.ends.as_mut().is_some_and(|s| std::future::Future::poll(s.as_mut(), cx).is_ready()) {
            return std::task::Poll::Ready(Some(Err(axum::Error::new("the route took longer than it may"))));
        }
        std::pin::Pin::new(&mut self.body).poll_frame(cx)
    }
    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }
    fn size_hint(&self) -> http_body::SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routes() -> Routes {
        let op = |id: &str, auth: &str| format!(r#"{{"get":{{"operationId":"{id}","x-witty-auth":"{auth}","responses":{{"204":{{}}}}"#);
        let with = |id: &str, auth: &str| {
            op(id, auth) + r#","parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]}}"#
        };
        let text = format!(
            r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/a/{{id}}":{},"/a/new":{}}}}},"/b":{}}}}},"/c/{{id}}":{},"/h":{}}}}}}}}}"#,
            with("one", "user"),
            op("new", "admin"),
            op("b", "nobody"),
            with("file", "ticket"),
            op("hostOnly", "host")
        );
        Routes::new(Doc::load(&text).unwrap())
    }

    #[test]
    fn finds_the_closest() {
        let r = routes();
        for (path, want) in
            [("/a/1", Some("one")), ("/a/new", Some("new")), ("/a/", None), ("/a", None), ("/a/1/2", None), ("/b", Some("b"))]
        {
            assert_eq!(r.find("GET", path).map(|o| o.id.as_str()), want, "{path}");
        }
        assert!(r.find("POST", "/b").is_none());
    }

    #[test]
    fn lets_in_whom_it_should() {
        let r = routes();
        let who = |admin| Person { id: "1".into(), admin, ..Default::default() };
        for (path, person, ticket, want) in [
            ("/a/1", Some(who(false)), false, 200),
            ("/a/1", None, true, 401),
            ("/a/new", Some(who(false)), false, 403),
            ("/a/new", Some(who(true)), false, 200),
            ("/b", Some(who(false)), false, 403), // it doesn't say who, so only administrators
            ("/c/1", Some(who(true)), false, 403),
            ("/c/1", None, true, 200),
            ("/d", None, false, 404),
            ("/h", Some(who(true)), true, 404), // for the host only: not there for anybody else
            ("/h", None, true, 404),
        ] {
            let got = r.allow("GET", path, person.as_ref(), |_| ticket).map_or_else(|p| p.status, |_| 200);
            assert_eq!(got, want, "{path}");
        }
    }
}
