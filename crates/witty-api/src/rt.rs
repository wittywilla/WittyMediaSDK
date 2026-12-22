// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the generated code stands on: problems, making calls and answering them.

use crate::socket;
use axum::{
    body::Body,
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, Uri,
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, RETRY_AFTER},
        request::Parts,
    },
    response::{IntoResponse, Response},
    routing::{MethodFilter, MethodRouter},
};
use http_body_util::{BodyExt, Limited};
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioIo},
};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    borrow::Cow,
    fmt,
    future::Future,
    num::NonZeroU32,
    pin::Pin,
    str::FromStr,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

pub use jiff::Timestamp;

/// The most one JSON body may be, in either direction. Anything larger is a stream.
pub const MAX_BODY: usize = 8 << 20;

/// How long a call may take, for one that isn't a stream.
pub const CALL_TIME: Duration = Duration::from_secs(30);

/// An error on the wire (RFC 9457), and every failure of a call.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// A URI naming the kind of problem, if it has one.
    #[serde(rename = "type", default, skip_serializing_if = "str::is_empty")]
    pub kind: Box<str>,
    /// What went wrong, in a few words.
    pub title: String,
    /// The HTTP status.
    pub status: u16,
    /// What went wrong this time.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// `WM####`, or a module's own code.
    pub code: String,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
    /// Seconds after which it is worth trying again. `Retry-After` says it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<NonZeroU32>,
}

/// Why a module can't do something now, in a way every host can put in its own words. Each has a
/// code that never changes; what the [`Problem`] made of it says in `detail` is for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// It is doing something else (a scan, an update, another person's game): WM4053, 503. The
    /// host tries what nobody waits for, such as a job or an event, again after this long.
    Busy(Duration),
    /// That part of it is turned off, by its settings or for this person: WM4054, 403.
    Off,
    /// An administrator hasn't set it up yet: WM4055, 409.
    NotSetUp,
    /// It lacks something, named in words an administrator reads: a program, a container engine,
    /// a device, a file: WM4056, 424.
    Lacks(String),
}

/// The longest a busy module may ask to be left alone: a day.
pub const LONGEST_RETRY: u32 = 86_400;

impl From<Failure> for Problem {
    fn from(f: Failure) -> Self {
        match f {
            Failure::Busy(wait) => {
                let s = u32::try_from(wait.as_secs()).unwrap_or(LONGEST_RETRY).clamp(1, LONGEST_RETRY);
                let mut p = Self::new(503, "WM4053", "It is busy", format!("the module is busy; try again in {s} s"));
                p.retry_after = NonZeroU32::new(s);
                p
            }
            Failure::Off => Self::new(403, "WM4054", "It is turned off", "this part of the module is turned off"),
            Failure::NotSetUp => Self::new(409, "WM4055", "It isn't set up", "the module isn't set up yet")
                .fix("An administrator finishes the module's setup in its settings."),
            Failure::Lacks(what) => Self::new(424, "WM4056", "Something it needs isn't there", what),
        }
    }
}

impl Problem {
    /// Makes a problem.
    pub fn new(status: u16, code: &str, title: &str, detail: impl Into<String>) -> Self {
        Self { title: title.into(), status, code: code.into(), detail: detail.into(), ..Self::default() }
    }

    /// Says what to do about it.
    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = fix.into();
        self
    }

    /// Says what went wrong this time, in place of what is there.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Why the module can't do it now, when this is one of the four [`Failure`]s. A busy module
    /// that gives no time is asked again after a minute.
    pub fn failure(&self) -> Option<Failure> {
        Some(match self.code.as_str() {
            "WM4053" => Failure::Busy(Duration::from_secs(self.retry_after.map_or(60, |s| u64::from(s.get().min(LONGEST_RETRY))))),
            "WM4054" => Failure::Off,
            "WM4055" => Failure::NotSetUp,
            "WM4056" => Failure::Lacks(self.detail.clone()),
            _ => return None,
        })
    }

    /// Nothing answers an operation.
    pub fn not_answered(what: &str) -> Self {
        Self::new(501, "WM3001", "Not answered here", format!("nothing answers {what}"))
    }

    /// A request doesn't match the contract.
    pub fn mismatch(detail: impl Into<String>) -> Self {
        Self::new(400, "WM3002", "The request doesn't match the contract", detail)
    }

    /// A request lacks a parameter it needs.
    pub fn missing(name: &str) -> Self {
        Self::mismatch(format!("{name} is missing"))
    }

    /// The other side couldn't be reached, or didn't answer in time.
    pub fn unreachable(detail: impl fmt::Display) -> Self {
        Self::new(503, "WM3005", "The other side didn't answer", detail.to_string())
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.title)?;
        if !self.detail.is_empty() {
            write!(f, ": {}", self.detail)?;
        }
        write!(f, " ({}, {})", self.code, self.status)
    }
}

impl std::error::Error for Problem {}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).ok().filter(|s| s.as_u16() >= 400).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let body = serde_json::to_vec(&self).unwrap_or_default();
        let headers =
            [(CONTENT_TYPE, HeaderValue::from_static("application/problem+json")), (CACHE_CONTROL, HeaderValue::from_static("no-store"))];
        let mut r = (status, headers, body).into_response();
        if let Some(s) = self.retry_after {
            r.headers_mut().insert(RETRY_AFTER, s.get().into());
        }
        r
    }
}

/// One operation of an API.
#[derive(Debug, PartialEq, Eq)]
pub struct Operation {
    /// Its `operationId`.
    pub id: &'static str,
    /// `GET`, `POST`…
    pub method: &'static str,
    /// With its parameters in braces.
    pub path: &'static str,
    /// What the caller's token must carry, or an empty string.
    pub capability: &'static str,
    /// The API minor it came in.
    pub since: &'static str,
    /// The status of a good answer.
    pub status: u16,
}

// ---- Making calls

/// What a path segment may not hold as it is.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// Writes text so that it can stand in one segment of a path, or in a query.
pub fn escape(s: &str) -> String {
    utf8_percent_encode(s, SEGMENT).to_string()
}

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Adds to a call what says who makes it.
pub trait Authorize: Send + Sync + fmt::Debug {
    /// The headers for one call.
    fn headers(&self, op: &'static Operation) -> Later<Result<HeaderMap, Problem>>;
}

/// The same headers for every call.
impl Authorize for HeaderMap {
    fn headers(&self, _: &'static Operation) -> Later<Result<HeaderMap, Problem>> {
        let h = self.clone();
        Box::pin(async { Ok(h) })
    }
}

/// `Authorization: Bearer …`.
pub fn bearer(token: &str) -> Result<HeaderMap, Problem> {
    let mut v = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| Problem::mismatch("the token isn't one"))?;
    v.set_sensitive(true);
    Ok(HeaderMap::from_iter([(AUTHORIZATION, v)]))
}

/// The HTTP client of one local socket. Clones share its connections.
#[derive(Clone)]
pub struct Http(Client<Connector, Body>, Arc<str>);

impl Http {
    /// A client of the socket at an address. Nothing connects until the first call.
    pub fn new(address: &str) -> Self {
        let mut b = Client::builder(TokioExecutor::new());
        b.pool_idle_timeout(Duration::from_secs(30)).pool_timer(hyper_util::rt::TokioTimer::new());
        Self(b.build(Connector(address.into())), address.into())
    }

    /// A connection of its own to the socket, for what takes the connection over, such as a
    /// WebSocket's upgrade.
    pub async fn connect(&self) -> std::io::Result<socket::Stream> {
        socket::connect(&self.1).await
    }

    /// Sends any request. Its URI needs a host, which is ignored.
    pub async fn send(&self, r: Request<Body>) -> Result<Response, Problem> {
        match self.0.request(r).await {
            Ok(a) => Ok(a.map(Body::new)),
            Err(e) => {
                let why = std::error::Error::source(&e).map_or_else(|| e.to_string(), ToString::to_string);
                Err(Problem::unreachable(why))
            }
        }
    }
}

impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Http")
    }
}

#[derive(Clone)]
struct Connector(Arc<str>);

impl tower::Service<Uri> for Connector {
    type Response = TokioIo<socket::Stream>;
    type Error = std::io::Error;
    type Future = Later<Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: Uri) -> Self::Future {
        let address = self.0.clone();
        Box::pin(async move { socket::connect(&address).await.map(TokioIo::new) })
    }
}

/// Makes the calls of a generated client.
#[derive(Debug, Clone)]
pub struct Caller {
    http: Http,
    auth: Arc<dyn Authorize>,
    time: Duration,
}

impl Caller {
    /// Calls the API at a socket.
    pub fn new(http: Http, auth: impl Authorize + 'static) -> Self {
        Self { http, auth: Arc::new(auth), time: CALL_TIME }
    }

    /// Gives each call this long, in place of [`CALL_TIME`].
    pub fn within(mut self, time: Duration) -> Self {
        self.time = time;
        self
    }

    /// Starts one call.
    pub fn call(&self, op: &'static Operation, path: &[&str]) -> Outgoing<'_> {
        let mut values = path.iter();
        let mut uri = String::from("http://witty");
        for segment in op.path.split('/').skip(1) {
            uri.push('/');
            match segment.starts_with('{').then(|| values.next()).flatten() {
                Some(v) => uri.extend(utf8_percent_encode(v, SEGMENT)),
                None => uri.push_str(segment),
            }
        }
        Outgoing { caller: self, op, uri, headers: Ok(HeaderMap::new()), raw: None, upload: None }
    }
}

/// A call being made.
#[must_use]
#[derive(Debug)]
pub struct Outgoing<'a> {
    caller: &'a Caller,
    op: &'static Operation,
    uri: String,
    headers: Result<HeaderMap, Problem>,
    raw: Option<(String, Vec<u8>)>,
    upload: Option<(u64, Body)>,
}

impl Outgoing<'_> {
    /// Adds to the query.
    pub fn query(mut self, name: &str, value: &str) -> Self {
        self.uri.push(if self.uri.contains('?') { '&' } else { '?' });
        self.uri.extend(utf8_percent_encode(name, SEGMENT));
        self.uri.push('=');
        self.uri.extend(utf8_percent_encode(value, SEGMENT));
        self
    }

    /// Adds a header.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        if let Ok(h) = &mut self.headers {
            match (HeaderName::from_str(name), HeaderValue::from_str(value)) {
                (Ok(n), Ok(v)) => drop(h.insert(n, v)),
                _ => self.headers = Err(Problem::mismatch(format!("{name} can't hold {value:?}"))),
            }
        }
        self
    }

    /// Gives the body as bytes of this content type, in place of JSON.
    pub fn raw(mut self, content_type: &str, data: Vec<u8>) -> Self {
        self.raw = Some((content_type.to_owned(), data));
        self
    }

    /// Gives the body as a stream of exactly this many bytes of `application/octet-stream`, sent as
    /// they are read, with `Content-Length`. Such a call has no time limit of its own: a file can
    /// take as long as it takes, and the caller ends it by dropping it.
    pub fn upload(mut self, length: u64, data: Body) -> Self {
        self.upload = Some((length, data));
        self
    }

    /// Adds headers.
    pub fn headers(mut self, more: HeaderMap) -> Self {
        if let Ok(h) = &mut self.headers {
            h.extend(more);
        }
        self
    }

    /// Sends it, and gives a good answer as it comes.
    pub async fn stream<B: Serialize>(mut self, body: Option<&B>) -> Result<Response, Problem> {
        let mut headers = self.headers?;
        headers.extend(self.caller.auth.headers(self.op).await?);
        let body = match (body, self.raw) {
            _ if self.upload.is_some() => {
                let (length, data) = self.upload.take().unwrap_or_default();
                headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
                headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
                data
            }
            (None, Some((kind, data))) => {
                headers.insert(CONTENT_TYPE, HeaderValue::from_str(&kind).map_err(|_| Problem::mismatch("the content type isn't one"))?);
                data.into()
            }
            (b, _) => match b {
                None => Body::empty(),
                Some(b) => {
                    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
                    serde_json::to_vec(b).map_err(|e| Problem::mismatch(e.to_string()))?.into()
                }
            },
        };
        let mut r = Request::new(body);
        *r.method_mut() = Method::from_bytes(self.op.method.as_bytes()).map_err(|e| Problem::mismatch(e.to_string()))?;
        *r.uri_mut() = self.uri.parse().map_err(|_| Problem::mismatch(format!("{} isn't an address", self.uri)))?;
        *r.headers_mut() = headers;
        let a = self.caller.http.send(r).await?;
        if a.status().is_success() {
            return Ok(a);
        }
        let status = a.status();
        let is_problem = a.headers().get(CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"application/problem+json"));
        let text = read(a.into_body(), 64 << 10).await.unwrap_or_default();
        let given = is_problem.then(|| serde_json::from_slice::<Problem>(&text).ok()).flatten();
        Err(given.map(|p| Problem { status: status.as_u16(), ..p }).unwrap_or_else(|| {
            let said: String = String::from_utf8_lossy(&text).chars().take(200).collect();
            Problem::new(status.as_u16(), "WM3000", "The other side failed without saying why", format!("{}: {status} {said}", self.op.id))
        }))
    }

    /// Opens a connection of its own to the host for a WebSocket's upgrade, and gives it with the
    /// `ws://` address and the headers of the call, with who makes it. The caller does the handshake.
    pub async fn upgrade(self) -> Result<(socket::Stream, String, HeaderMap), Problem> {
        let mut headers = self.headers?;
        headers.extend(self.caller.auth.headers(self.op).await?);
        let uri = format!("ws{}", self.uri.strip_prefix("http").unwrap_or(&self.uri));
        let stream = self.caller.http.connect().await.map_err(Problem::unreachable)?;
        Ok((stream, uri, headers))
    }

    async fn whole<B: Serialize>(self, body: Option<&B>) -> Result<Vec<u8>, Problem> {
        let (op, time, uploads) = (self.op, self.caller.time, self.upload.is_some());
        let all = async { read(self.stream(body).await?.into_body(), MAX_BODY).await };
        if uploads {
            return all.await;
        }
        tokio::time::timeout(time, all).await.map_err(|_| Problem::unreachable(format!("{} took more than {time:?}", op.id)))?
    }

    /// Sends it, and reads the answer.
    pub async fn json<B: Serialize, A: DeserializeOwned>(self, body: Option<&B>) -> Result<A, Problem> {
        let op = self.op;
        let b = self.whole(body).await?;
        serde_json::from_slice(&b)
            .map_err(|e| Problem::new(502, "WM3006", "The answer doesn't match the contract", format!("{}: {e}", op.id)))
    }

    /// Sends it, for an answer with nothing in it.
    pub async fn empty<B: Serialize>(self, body: Option<&B>) -> Result<(), Problem> {
        self.whole(body).await.map(drop)
    }
}

async fn read(body: Body, most: usize) -> Result<Vec<u8>, Problem> {
    match Limited::new(body, most).collect().await {
        Ok(b) => Ok(b.to_bytes().to_vec()),
        Err(e) if e.is::<http_body_util::LengthLimitError>() => Err(Problem::new(
            413,
            "WM3003",
            "The body is too large",
            if most >= 1 << 20 { format!("at most {} MB", most >> 20) } else { format!("at most {} KB", most >> 10) },
        )),
        Err(e) => Err(Problem::unreachable(e)),
    }
}

// ---- Answering them

/// A call being answered.
#[derive(Debug)]
pub struct Call {
    op: &'static Operation,
    parts: Parts,
    body: Body,
}

impl Call {
    /// A part of the path.
    pub fn path<T: FromStr>(&self, i: usize, name: &str) -> Result<T, Problem> {
        value(name, &self.path_text(i, name)?)
    }

    #[inline(never)]
    fn path_text(&self, i: usize, name: &str) -> Result<String, Problem> {
        let raw = self.op.path.split('/').zip(self.parts.uri.path().split('/')).filter(|(t, _)| t.starts_with('{')).nth(i).map(|(_, v)| v);
        match percent_decode_str(raw.unwrap_or_default()).decode_utf8() {
            Ok(v) => Ok(v.into_owned()),
            Err(_) => Err(not_utf8(name)),
        }
    }

    /// A part of the query, if it is there.
    pub fn query<T: FromStr>(&self, name: &str) -> Result<Option<T>, Problem> {
        match self.query_text(name)? {
            Some(v) => value(name, &v).map(Some),
            None => Ok(None),
        }
    }

    #[inline(never)]
    fn query_text(&self, name: &str) -> Result<Option<String>, Problem> {
        for pair in self.parts.uri.query().unwrap_or_default().split('&') {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if k == name {
                let v = v.replace('+', " ");
                let v: Cow<'_, str> = percent_decode_str(&v).decode_utf8().map_err(|_| not_utf8(name))?;
                return Ok(Some(v.into_owned()));
            }
        }
        Ok(None)
    }

    /// A header, if it is there.
    pub fn header<T: FromStr>(&self, name: &str) -> Result<Option<T>, Problem> {
        match self.header_text(name)? {
            Some(v) => value(name, v).map(Some),
            None => Ok(None),
        }
    }

    #[inline(never)]
    fn header_text(&self, name: &str) -> Result<Option<&str>, Problem> {
        let Some(v) = self.parts.headers.get(name) else { return Ok(None) };
        v.to_str().map(Some).map_err(|_| Problem::mismatch(format!("{name} isn't text")))
    }

    /// Every header.
    pub fn headers(self) -> HeaderMap {
        self.parts.headers
    }

    /// The body as bytes, with the headers, at most this many.
    pub fn raw(self, most: usize) -> Later<Result<(HeaderMap, Vec<u8>), Problem>> {
        Box::pin(async move {
            let data = read(self.body, most).await?;
            Ok((self.parts.headers, data))
        })
    }

    /// The body as it arrives, with the headers: for a call whose body is a stream (a file), which
    /// the code that answers it reads a piece at a time.
    pub fn upload(self) -> (HeaderMap, Body) {
        (self.parts.headers, self.body)
    }

    /// The WebSocket upgrade the call asks for.
    pub fn upgrade(self) -> Later<Result<axum::extract::ws::WebSocketUpgrade, Problem>> {
        use axum::extract::FromRequestParts;
        let mut parts = self.parts;
        Box::pin(async move {
            axum::extract::ws::WebSocketUpgrade::from_request_parts(&mut parts, &())
                .await
                .map_err(|e| Problem::mismatch(format!("this call opens a WebSocket: {e}")))
        })
    }

    /// The body's bytes, at most [`MAX_BODY`], for [`decode`]. Not generic: every route shares it.
    pub fn bytes(self) -> Later<Result<Vec<u8>, Problem>> {
        Box::pin(read(self.body, MAX_BODY))
    }
}

#[inline(never)]
fn not_utf8(name: &str) -> Problem {
    Problem::mismatch(format!("{name} isn't UTF-8"))
}

/// A JSON body read with [`Call::bytes`].
#[inline(never)]
pub fn decode<T: DeserializeOwned>(b: &[u8]) -> Result<T, Problem> {
    serde_json::from_slice(b).map_err(bad_json)
}

#[inline(never)]
fn bad_json(e: serde_json::Error) -> Problem {
    Problem::mismatch(e.to_string())
}

fn value<T: FromStr>(name: &str, v: &str) -> Result<T, Problem> {
    v.parse().map_err(|_| cannot_be(name, v))
}

#[inline(never)]
fn cannot_be(name: &str, v: &str) -> Problem {
    Problem::mismatch(format!("{name} can't be {v:?}"))
}

/// The check of every call of a router, which learns who makes it. [`on`] takes it shared, so that
/// it is compiled once for the router and not once for each route.
pub type Guard<C> = Arc<dyn Fn(&'static Operation, &Parts) -> Result<C, Problem> + Send + Sync>;

/// The answer to one call, on its way.
pub type Answering = Later<Result<Response, Problem>>;

/// One operation of a router, for [`router`]: its own code behind one pointer.
pub struct Route(&'static Operation, Arc<dyn Fn(Parts, Body) -> Result<Answering, Problem> + Send + Sync>);

/// Routes an operation: the guard first, then the answer. Only what is the route's own is generic:
/// reading its parameters, then a future that reads its body, calls the API and writes the answer.
pub fn on<A, C, F>(op: &'static Operation, api: &Arc<A>, guard: &Guard<C>, answer: F) -> Route
where
    A: Send + Sync + 'static,
    C: Send + 'static,
    F: Fn(Arc<A>, C, Call) -> Result<Answering, Problem> + Send + Sync + 'static,
{
    let (api, guard) = (api.clone(), guard.clone());
    Route(op, Arc::new(move |parts: Parts, body: Body| answer(api.clone(), guard(op, &parts)?, Call { op, parts, body })))
}

/// Serves routes: one handler for all of them, and what isn't one of them is [`unknown`].
pub fn router(routes: Vec<Route>) -> axum::Router {
    let mut r = axum::Router::new();
    for Route(op, answer) in routes {
        let method = Method::from_bytes(op.method.as_bytes())
            .ok()
            .and_then(|m| MethodFilter::try_from(m).ok())
            .expect("a method of the generator's");
        let handler = move |r: Request<Body>| async move {
            let (parts, body) = r.into_parts();
            match answer(parts, body) {
                Ok(answering) => answering.await.unwrap_or_else(IntoResponse::into_response),
                Err(p) => p.into_response(),
            }
        };
        r = r.route(op.path, MethodRouter::new().on(method, handler));
    }
    r.fallback(unknown)
}

/// A good answer with JSON.
#[inline(never)]
pub fn json<T: Serialize>(op: &'static Operation, v: &T) -> Result<Response, Problem> {
    let b = serde_json::to_vec(v).map_err(|e| Problem::new(500, "WM3004", "Something went wrong", e.to_string()))?;
    Ok(json_bytes(op, b))
}

fn json_bytes(op: &'static Operation, b: Vec<u8>) -> Response {
    (status(op), [(CONTENT_TYPE, HeaderValue::from_static("application/json"))], b).into_response()
}

/// A good answer with JSON, with the status the answering code chose from the operation's own: for
/// an operation that says `x-witty-chosen-status`. A status that isn't a 2xx is a failure of the code.
#[inline(never)]
pub fn json_at<T: Serialize>(op: &'static Operation, status: u16, v: &T) -> Result<Response, Problem> {
    let b = serde_json::to_vec(v).map_err(|e| Problem::new(500, "WM3004", "Something went wrong", e.to_string()))?;
    let code = StatusCode::from_u16(status).ok().filter(|c| c.is_success()).ok_or_else(|| {
        Problem::new(500, "WM3004", "Something went wrong", format!("{} answered with {status}, which isn't a good answer", op.id))
    })?;
    Ok((code, [(CONTENT_TYPE, HeaderValue::from_static("application/json"))], b).into_response())
}

/// A good answer with nothing in it.
#[inline(never)]
pub fn empty(op: &'static Operation) -> Result<Response, Problem> {
    Ok(status(op).into_response())
}

fn status(op: &'static Operation) -> StatusCode {
    StatusCode::from_u16(op.status).unwrap_or(StatusCode::OK)
}

/// The answer to what isn't in the API.
pub async fn unknown(method: Method, uri: Uri) -> Problem {
    Problem::new(404, "WM3007", "There is no such operation", format!("{method} {}", uri.path()))
}

#[cfg(test)]
mod failure_tests {
    use super::*;

    #[test]
    fn why_a_module_can_t_goes_there_and_back() {
        for (f, status, code) in [
            (Failure::Busy(Duration::from_secs(90)), 503, "WM4053"),
            (Failure::Off, 403, "WM4054"),
            (Failure::NotSetUp, 409, "WM4055"),
            (Failure::Lacks("a container engine".into()), 424, "WM4056"),
        ] {
            let p = Problem::from(f.clone());
            assert_eq!((p.status, p.code.as_str()), (status, code));
            let sent: Problem = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
            assert_eq!(sent.failure(), Some(f));
        }
        let long = Problem::from(Failure::Busy(Duration::from_secs(u64::MAX)));
        assert_eq!(long.retry_after.map(NonZeroU32::get), Some(LONGEST_RETRY));
        assert_eq!(long.into_response().headers()[RETRY_AFTER], "86400");
        assert!(serde_json::to_string(&Problem::from(Failure::Busy(Duration::ZERO))).unwrap().contains("\"retryAfter\":1"));
        assert_eq!(Problem::unreachable("x").failure(), None);
    }
}
