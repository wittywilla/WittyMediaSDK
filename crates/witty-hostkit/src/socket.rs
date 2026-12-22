// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WebSockets from a person's view to a module's route that says `"x-witty-socket": true`.
//!
//! A view asks the host for an address (the bridge's `socket`), and gets a short-lived signed one
//! for that person, view and route. The browser connects to it, and the host passes the frames
//! both ways to the module's process: it opens an HTTP/1.1 upgrade of its own over the module's
//! local socket (a Unix socket, or a named pipe on Windows) and keeps the process busy until the
//! connection ends. WittyHost and the media server use the same code, so both hold the same
//! limits.

use crate::{
    process::{Asked, Lease},
    routes::{self, Auth, Routes},
    token::{Claims, Signer},
};
use axum::{
    extract::ws::{CloseFrame, Message as Frame, WebSocket, WebSocketUpgrade},
    http::{HeaderValue, Request},
};
use futures_util::{SinkExt, StreamExt};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio_tungstenite::{WebSocketStream, tungstenite as ws};
use witty_api::wire::headers;
use witty_api::{Problem, module::Person};
use witty_doc::Op;

/// How long the address a view is given works for connecting. An open connection lasts on.
pub const CONNECT: Duration = Duration::from_secs(60);

/// How long the address a view is given for media works: a film is played for longer than a
/// socket takes to connect, and the player asks again for each range.
pub const MEDIA: Duration = Duration::from_secs(600);

/// What a host holds sockets to.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The most one message may hold, in bytes.
    pub message: usize,
    /// The most sockets one module may have open.
    pub open: usize,
    /// How long a socket may be quiet, with no frame and no answer to a ping, before it is closed.
    /// Pings go three times in that time.
    pub idle: Duration,
    /// How long the address works for connecting.
    pub connect: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { message: witty_api::wire::MAX_MESSAGE, open: 64, idle: Duration::from_secs(30), connect: CONNECT }
    }
}

/// What a view asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The view that asked.
    pub view: String,
    /// The route's `operationId`.
    pub operation: String,
    /// What stands in the route's path.
    pub path: BTreeMap<String, String>,
    /// The query.
    pub query: BTreeMap<String, String>,
}

/// A module's sockets: its limits, and how many are open.
#[derive(Debug, Clone, Default)]
pub struct Sockets {
    limits: Limits,
    open: Arc<AtomicUsize>,
}

/// One open socket, counted until this is dropped.
#[derive(Debug)]
pub struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn refused(why: &str) -> Problem {
    Problem::new(403, "WM2009", "This address doesn't open that socket", why)
        .fix("Ask the bridge for a new one with socket() or media(), and use it soon: a socket address works for a minute to connect, a media address for ten.")
}

/// Whether a route is one a view may open a socket to.
pub fn is_socket(op: &Op) -> bool {
    op.method == "GET" && op.ext.get("x-witty-socket").is_some_and(|v| *v == true)
}

fn text(v: &str) -> String {
    v.to_owned()
}

impl Sockets {
    /// Sockets held to these limits.
    pub fn new(limits: Limits) -> Self {
        Self { limits, open: Arc::default() }
    }

    /// The limits.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// How many are open.
    pub fn count(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    /// Counts a new one, unless the module has as many open as it may.
    pub fn slot(&self) -> Result<Slot, Problem> {
        let n = self.open.fetch_add(1, Ordering::SeqCst);
        let slot = Slot(self.open.clone());
        if n >= self.limits.open {
            return Err(Problem::new(
                429,
                "WM5007",
                "Too many open sockets",
                format!("the module has {n} open, and may have {}", self.limits.open),
            )
            .fix("Close the ones that aren't used, then try again."));
        }
        Ok(slot)
    }

    /// The path and query of the module's own route that a request is for: the path with its
    /// names filled in, so the route that answers can be found as for any call.
    pub fn address(op: &Op, w: &Wanted) -> Result<String, Problem> {
        let mut path = op.path.clone();
        for p in op.params.iter().filter(|p| p.place == witty_doc::Place::Path) {
            let v = w.path.get(&p.name).ok_or_else(|| Problem::mismatch(format!("path.{} is missing", p.name)))?;
            path = path.replace(&format!("{{{}}}", p.name), &witty_api::rt::escape(v));
        }
        if let Some(extra) = w.path.keys().find(|k| !op.params.iter().any(|p| p.place == witty_doc::Place::Path && &p.name == *k)) {
            return Err(Problem::mismatch(format!("{} has no path parameter {extra}", op.id)));
        }
        let query: Vec<String> =
            w.query.iter().map(|(k, v)| format!("{}={}", witty_api::rt::escape(k), witty_api::rt::escape(v))).collect();
        Ok(if query.is_empty() { path } else { format!("{path}?{}", query.join("&")) })
    }

    /// Makes the signed address part: a ticket for this person, view and route, good for
    /// [`Limits::connect`]. It refuses a route that isn't a socket, and a person the route's
    /// `x-witty-auth` keeps out.
    pub fn ticket(&self, signer: &Signer, module: &str, routes: &Routes, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let op = routes.named(&w.operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)))?;
        if !is_socket(op) {
            return Err(Problem::mismatch(format!("{} isn't a socket: its route doesn't say x-witty-socket, or isn't GET", op.id)));
        }
        self.mint("socket", self.limits.connect, signer, module, routes, person, w)
    }

    /// The same for the bridge's `media`: a signed address for a GET route of the module that
    /// streams audio or video, good for [`MEDIA`]. A socket route isn't one.
    pub fn media_ticket(&self, signer: &Signer, module: &str, routes: &Routes, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let op = routes.named(&w.operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)))?;
        if op.method != "GET" || is_socket(op) {
            return Err(Problem::mismatch(format!("{} can't be played: media needs a GET route that isn't a socket", op.id)));
        }
        self.mint("media", MEDIA, signer, module, routes, person, w)
    }

    #[allow(clippy::too_many_arguments)]
    fn mint(
        &self,
        kind: &str,
        lasts: Duration,
        signer: &Signer,
        module: &str,
        routes: &Routes,
        person: &Person,
        w: &Wanted,
    ) -> Result<String, Problem> {
        let op = routes.named(&w.operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)))?;
        if routes::auth(op) == Auth::Host {
            return Err(Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)));
        }
        if routes::auth(op) == Auth::Admin && !person.admin {
            return Err(Problem::new(403, "WM2007", "This account may not do that", op.id.clone()));
        }
        Self::address(op, w)?; // refuses what can't be a call of it
        let what = serde_json::json!({"view": w.view, "path": w.path, "query": w.query});
        let capabilities = vec![format!("{kind}:{}", w.operation), what.to_string()];
        let claims = Claims { module: module.into(), process: String::new(), person: Some(person.clone()), capabilities };
        Ok(signer.mint(claims, lasts).0)
    }

    /// Reads a ticket that came to open `operation`. `from` is the person the connection is known
    /// to be from, when the host knows (a server's own session): another person's is refused.
    pub fn read(
        &self,
        signer: &Signer,
        module: &str,
        ticket: &str,
        operation: &str,
        from: Option<&str>,
    ) -> Result<(Person, Wanted), Problem> {
        self.open("socket", signer, module, ticket, operation, from)
    }

    /// The same for an address from [`media_ticket`](Self::media_ticket).
    pub fn read_media(
        &self,
        signer: &Signer,
        module: &str,
        ticket: &str,
        operation: &str,
        from: Option<&str>,
    ) -> Result<(Person, Wanted), Problem> {
        self.open("media", signer, module, ticket, operation, from)
    }

    fn open(
        &self,
        want: &str,
        signer: &Signer,
        module: &str,
        ticket: &str,
        operation: &str,
        from: Option<&str>,
    ) -> Result<(Person, Wanted), Problem> {
        let c = signer.verify(ticket).map_err(|p| refused(&p.detail))?;
        if c.module != module {
            return Err(refused("it was made for another module"));
        }
        let [kind, what] = c.capabilities.as_slice() else { return Err(refused("it isn't for this")) };
        let made = kind.strip_prefix(&format!("{want}:")).ok_or_else(|| refused(&format!("it isn't for {want}")))?;
        if made != operation {
            return Err(refused("it was made for another route"));
        }
        let person = c.person.ok_or_else(|| refused("it was made for nobody"))?;
        if from.is_some_and(|f| f != person.id) {
            return Err(refused("it was made for another person"));
        }
        let what: serde_json::Value = serde_json::from_str(what).map_err(|_| refused("it can't be read"))?;
        let map = |k: &str| serde_json::from_value::<BTreeMap<String, String>>(what[k].clone()).unwrap_or_default();
        let wanted = Wanted {
            view: what["view"].as_str().unwrap_or_default().to_owned(),
            operation: made.into(),
            path: map("path"),
            query: map("query"),
        };
        Ok((person, wanted))
    }
}

/// A connection to the module's route, made and not yet joined to the view's.
pub struct Opened {
    module: WebSocketStream<witty_api::socket::Stream>,
    _lease: Lease,
    _slot: Slot,
    limits: Limits,
    until: Option<Over>,
}

/// Resolves when a connection or a stream may not go on: the person's limits changed, say.
pub type Over = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

impl std::fmt::Debug for Opened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Opened").finish_non_exhaustive()
    }
}

/// Opens the module's side: the HTTP/1.1 upgrade of `/socket/{operation}` over its local socket,
/// asked for the person. The process is kept from being stopped for being idle for as long as the
/// result lives.
pub async fn open(mut lease: Lease, slot: Slot, asked: &Asked, op: &Op, w: &Wanted, limits: &Limits) -> Result<Opened, Problem> {
    // A process that just went away may still count as running for a moment, until its supervisor
    // sees it: its socket is gone then (at once on Windows), so ask again for one that runs.
    let mut tries = 0;
    let stream = loop {
        match lease.http().connect().await {
            Ok(s) => break s,
            Err(e) if tries >= 20 => return Err(Problem::unreachable(e)),
            Err(_) => {
                tries += 1;
                let p = lease.process().clone();
                drop(lease);
                tokio::time::sleep(Duration::from_millis(100)).await;
                lease = p.acquire().await?;
            }
        }
    };
    let info = witty_api::wire::Opened { operation: op.id.clone(), path: w.path.clone(), query: w.query.clone() };
    use ws::client::IntoClientRequest;
    let mut request: Request<()> = format!("ws://witty/socket/{}", witty_api::rt::escape(&op.id))
        .into_client_request()
        .map_err(|e| Problem::mismatch(e.to_string()))?;
    request.headers_mut().extend(lease.headers(asked)?);
    request.headers_mut().insert(
        headers::SOCKET,
        HeaderValue::from_str(&info.header()).map_err(|_| Problem::mismatch("the socket's header can't hold it"))?,
    );
    let config =
        ws::protocol::WebSocketConfig::default().max_message_size(Some(limits.message * 2)).max_frame_size(Some(limits.message * 2));
    let (module, _) = tokio_tungstenite::client_async_with_config(request, stream, Some(config)).await.map_err(|e| {
        let why = match &e {
            ws::Error::Http(r) => format!("the module answered {}", r.status()),
            e => e.to_string(),
        };
        Problem::new(502, "WM3005", "The module wouldn't open the socket", why)
    })?;
    Ok(Opened { module, _lease: lease, _slot: slot, limits: limits.clone(), until: None })
}

/// Makes the view's side of an upgrade hold the same limits.
pub fn hold(ws: WebSocketUpgrade, limits: &Limits) -> WebSocketUpgrade {
    ws.max_message_size(limits.message * 2).max_frame_size(limits.message * 2)
}

/// How long the host waits for the view's answer to its Close.
const CLOSING: Duration = Duration::from_secs(3);

fn close(code: u16, why: &str) -> Frame {
    Frame::Close(Some(CloseFrame { code, reason: why.to_owned().into() }))
}

fn to_module(f: Frame) -> Option<ws::Message> {
    Some(match f {
        Frame::Text(t) => ws::Message::Text(t.as_str().into()),
        Frame::Binary(b) => ws::Message::Binary(b),
        _ => return None,
    })
}

fn to_view(f: ws::Message) -> Option<Frame> {
    Some(match f {
        ws::Message::Text(t) => Frame::Text(t.as_str().into()),
        ws::Message::Binary(b) => Frame::Binary(b),
        _ => return None,
    })
}

impl Opened {
    /// Ends the socket when `over` resolves, telling the view it was turned off (1008, WM2012).
    #[must_use]
    pub fn until(mut self, over: Over) -> Self {
        self.until = Some(over);
        self
    }

    /// Passes frames between the view and the module until either ends. Anything wrong ends
    /// both, and the view is told why in the closing frame: 1009 for a message over the limit
    /// (WM5008), 1001 for a connection that went quiet (WM5009), and 1011 when the module stopped
    /// or failed.
    pub async fn relay(self, view: WebSocket) {
        let limits = self.limits.clone();
        let (mut to_view_side, mut from_view) = view.split();
        let (mut to_module_side, mut from_module) = self.module.split();
        let every = (limits.idle / 3).max(Duration::from_millis(5));
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        let mut heard = Instant::now();
        let mut over: Over = self.until.unwrap_or_else(|| Box::pin(std::future::pending()));
        let last = loop {
            tokio::select! {
                () = &mut over => break Some(close(1008, "WM2012 turned off for this profile")),
                f = from_view.next() => {
                    heard = Instant::now();
                    match f {
                        Some(Ok(Frame::Close(_))) | None => break None,
                        Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => {}
                        Some(Ok(f)) => {
                            if len(&f) > limits.message {
                                break Some(close(1009, "WM5008 a message is more than the limit"));
                            }
                            if let Some(m) = to_module(f) && to_module_side.send(m).await.is_err() {
                                break Some(close(1011, "WM5002 the module stopped"));
                            }
                        }
                        Some(Err(e)) => {
                            let big = e.to_string().contains("too long");
                            break Some(if big { close(1009, "WM5008 a message is more than the limit") } else { close(1002, "") });
                        }
                    }
                }
                f = from_module.next() => {
                    heard = Instant::now();
                    match f {
                        Some(Ok(ws::Message::Close(_))) => break Some(close(1000, "")),
                        Some(Ok(ws::Message::Ping(_) | ws::Message::Pong(_) | ws::Message::Frame(_))) => {}
                        Some(Ok(m)) => {
                            let Some(f) = to_view(m) else { continue };
                            if len(&f) > limits.message {
                                break Some(close(1009, "WM5008 a message is more than the limit"));
                            }
                            if to_view_side.send(f).await.is_err() {
                                break None;
                            }
                        }
                        // Gone, or broken: the module ended, as when it crashed or was stopped.
                        Some(Err(e)) if e.to_string().contains("too long") => {
                            break Some(close(1009, "WM5008 a message is more than the limit"));
                        }
                        Some(Err(_)) | None => break Some(close(1011, "WM5002 the module stopped")),
                    }
                }
                _ = tick.tick() => {
                    if heard.elapsed() >= limits.idle {
                        break Some(close(1001, "WM5009 nothing was heard"));
                    }
                    if to_view_side.send(Frame::Ping(Default::default())).await.is_err() {
                        break None;
                    }
                }
            }
        };
        if let Some(f) = last {
            let _ = to_view_side.send(f).await;
            // The closing handshake: wait a little for the view's own Close before the connection
            // goes. Dropped at once, a connection with frames still unread is reset on Windows,
            // and the view may never see why it was closed.
            let _ = tokio::time::timeout(CLOSING, async {
                while let Some(Ok(f)) = from_view.next().await {
                    if matches!(f, Frame::Close(_)) {
                        break;
                    }
                }
            })
            .await;
        }
        let _ = to_view_side.close().await;
        let _ = to_module_side.send(ws::Message::Close(None)).await;
    }
}

fn len(f: &Frame) -> usize {
    match f {
        Frame::Text(t) => t.as_str().len(),
        Frame::Binary(b) => b.len(),
        _ => 0,
    }
}
