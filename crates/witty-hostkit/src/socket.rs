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
    body::Bytes,
    extract::ws::{CloseFrame, Message as Frame, WebSocket, WebSocketUpgrade},
    http::{HeaderValue, Request},
};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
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

/// Refuses a person the route is not for, and what can't be a call of it.
fn allowed(op: &Op, person: &Person, w: &Wanted) -> Result<(), Problem> {
    match routes::auth(op) {
        Auth::Host => return Err(Problem::new(404, "WM3007", "There is no such operation", text(&w.operation))),
        Auth::Admin if !person.admin => return Err(Problem::new(403, "WM2007", "This account may not do that", op.id.clone())),
        _ => {}
    }
    Sockets::address(op, w).map(drop)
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

    /// The route a socket is asked for: one that is a socket, which this person may open with what
    /// was given for its path and query. It refuses a person the route's `x-witty-auth` keeps out.
    pub fn may<'a>(routes: &'a Routes, person: &Person, w: &Wanted) -> Result<&'a Op, Problem> {
        let op = routes.named(&w.operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)))?;
        if !is_socket(op) {
            return Err(Problem::mismatch(format!("{} isn't a socket: its route doesn't say x-witty-socket, or isn't GET", op.id)));
        }
        allowed(op, person, w)?;
        Ok(op)
    }

    /// Makes the signed address part: a ticket for this person, view and route, good for
    /// [`Limits::connect`]. It refuses a route that isn't a socket, and a person the route's
    /// `x-witty-auth` keeps out.
    pub fn ticket(&self, signer: &Signer, module: &str, routes: &Routes, person: &Person, w: &Wanted) -> Result<String, Problem> {
        Self::may(routes, person, w)?;
        Ok(Self::mint("socket", self.limits.connect, signer, module, person, w))
    }

    /// The same for the bridge's `media`: a signed address for a GET route of the module that
    /// streams audio or video, good for [`MEDIA`]. A socket route isn't one.
    pub fn media_ticket(&self, signer: &Signer, module: &str, routes: &Routes, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let op = routes.named(&w.operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", text(&w.operation)))?;
        if op.method != "GET" || is_socket(op) {
            return Err(Problem::mismatch(format!("{} can't be played: media needs a GET route that isn't a socket", op.id)));
        }
        allowed(op, person, w)?;
        Ok(Self::mint("media", MEDIA, signer, module, person, w))
    }

    fn mint(kind: &str, lasts: Duration, signer: &Signer, module: &str, person: &Person, w: &Wanted) -> String {
        let what = serde_json::json!({"view": w.view, "path": w.path, "query": w.query});
        let capabilities = vec![format!("{kind}:{}", w.operation), what.to_string()];
        let claims = Claims { module: module.into(), process: String::new(), person: Some(person.clone()), capabilities };
        signer.mint(claims, lasts).0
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

/// A connection to the module's route, made and not yet joined to whoever asked for it.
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

/// How long the host waits for the view to take its Close and to answer it.
const CLOSING: Duration = Duration::from_secs(3);

fn close(code: u16, why: &str) -> CloseFrame {
    CloseFrame { code, reason: why.to_owned().into() }
}

fn to_module(f: Frame) -> Option<ws::Message> {
    Some(match f {
        Frame::Text(t) => ws::Message::Text(t.as_str().into()),
        Frame::Binary(b) => ws::Message::Binary(b),
        _ => return None,
    })
}

fn to_view_frame(f: ws::Message) -> Option<Frame> {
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
    pub async fn relay(mut self, view: WebSocket) {
        let (mut to_view, mut from_view) = view.split();
        if let Some(f) = self.pass(&mut to_view, &mut from_view, true).await {
            // The closing handshake: wait a little for the view's own Close before the connection
            // goes. Dropped at once, a connection with frames still unread is reset on Windows,
            // and the view may never see why it was closed.
            let _ = tokio::time::timeout(CLOSING, async {
                let _ = to_view.send(Frame::Close(Some(f))).await;
                while let Some(Ok(f)) = from_view.next().await {
                    if matches!(f, Frame::Close(_)) {
                        break;
                    }
                }
            })
            .await;
        }
        let _ = tokio::time::timeout(CLOSING, to_view.close()).await;
        self.end().await;
    }

    /// The socket for this program itself, with no connection between: what an app that shows the
    /// module without a browser holds. It is held to all that [`relay`](Self::relay) holds a view
    /// to, but for the pings. Call it in a tokio runtime.
    pub fn here(mut self) -> Socket {
        let (to, sent) = mpsc::channel(WAITING);
        let (heard, from) = mpsc::channel(WAITING);
        let why = Arc::new(OnceLock::new());
        let said = why.clone();
        tokio::spawn(async move {
            let mut from_view = std::pin::pin!(futures_util::stream::unfold(sent, |mut sent: mpsc::Receiver<Message>| async {
                sent.recv().await.map(|m| (Ok::<_, std::convert::Infallible>(m.into()), sent))
            }));
            let mut to_view = std::pin::pin!(futures_util::sink::unfold(heard, |heard: mpsc::Sender<Message>, f| async {
                if let Some(m) = Message::of(f) {
                    heard.send(m).await?;
                }
                Ok::<_, mpsc::error::SendError<Message>>(heard)
            }));
            // Said before both ends go, so whoever finds the socket closed finds why.
            if let Some(f) = self.pass(&mut to_view, &mut from_view, false).await {
                let _ = said.set(SocketClosed { code: f.code, reason: f.reason.to_string() });
            }
            self.end().await;
        });
        Socket { to: SocketSender { to: to.clone(), why: why.clone() }, from: SocketReceiver { from, why, _open: to } }
    }

    /// Passes frames both ways until something ends it, and gives the closing frame the view is
    /// due: none when the view is gone. `pings` is for a view behind a connection, which may be
    /// lost without a word.
    async fn pass<E: std::fmt::Display>(
        &mut self,
        to_view: &mut (impl Sink<Frame> + Unpin),
        from_view: &mut (impl Stream<Item = Result<Frame, E>> + Unpin),
        pings: bool,
    ) -> Option<CloseFrame> {
        let mut over: Over = self.until.take().unwrap_or_else(|| Box::pin(std::future::pending()));
        // Around all of it, so a side that is slow to read doesn't hold up the end.
        tokio::select! {
            biased;
            () = &mut over => Some(close(1008, "WM2012 turned off for this profile")),
            last = self.frames(to_view, from_view, pings) => last,
        }
    }

    async fn frames<E: std::fmt::Display>(
        &mut self,
        to_view: &mut (impl Sink<Frame> + Unpin),
        from_view: &mut (impl Stream<Item = Result<Frame, E>> + Unpin),
        pings: bool,
    ) -> Option<CloseFrame> {
        let limits = &self.limits;
        let every = (limits.idle / 3).max(Duration::from_millis(5));
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        let mut heard = Instant::now();
        let big = || Some(close(1009, "WM5008 a message is more than the limit"));
        let stopped = || Some(close(1011, "WM5002 the module stopped"));
        loop {
            tokio::select! {
                f = from_view.next() => {
                    heard = Instant::now();
                    match f {
                        Some(Ok(Frame::Close(_))) | None => return None,
                        Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => {}
                        Some(Ok(f)) => {
                            if len(&f) > limits.message {
                                return big();
                            }
                            if let Some(m) = to_module(f) && self.module.send(m).await.is_err() {
                                return stopped();
                            }
                        }
                        Some(Err(e)) => return if e.to_string().contains("too long") { big() } else { Some(close(1002, "")) },
                    }
                }
                f = self.module.next() => {
                    heard = Instant::now();
                    match f {
                        Some(Ok(ws::Message::Close(_))) => return Some(close(1000, "")),
                        Some(Ok(ws::Message::Ping(_) | ws::Message::Pong(_) | ws::Message::Frame(_))) => {}
                        Some(Ok(m)) => {
                            let Some(f) = to_view_frame(m) else { continue };
                            if len(&f) > limits.message {
                                return big();
                            }
                            if to_view.send(f).await.is_err() {
                                return None;
                            }
                        }
                        // Gone, or broken: the module ended, as when it crashed or was stopped.
                        Some(Err(e)) if e.to_string().contains("too long") => return big(),
                        Some(Err(_)) | None => return stopped(),
                    }
                }
                _ = tick.tick(), if pings => {
                    if heard.elapsed() >= limits.idle {
                        return Some(close(1001, "WM5009 nothing was heard"));
                    }
                    if to_view.send(Frame::Ping(Default::default())).await.is_err() {
                        return None;
                    }
                }
            }
        }
    }

    /// Tells the module the socket is closed.
    async fn end(mut self) {
        let _ = tokio::time::timeout(CLOSING, self.module.send(ws::Message::Close(None))).await;
    }
}

fn len(f: &Frame) -> usize {
    match f {
        Frame::Text(t) => t.as_str().len(),
        Frame::Binary(b) => b.len(),
        _ => 0,
    }
}

/// How many messages wait on each side of a [`Socket`] before the other side waits too.
const WAITING: usize = 16;

/// One message of a [`Socket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Text.
    Text(String),
    /// Bytes.
    Binary(Bytes),
}

impl Message {
    fn of(f: Frame) -> Option<Self> {
        match f {
            Frame::Text(t) => Some(Self::Text(t.as_str().to_owned())),
            Frame::Binary(b) => Some(Self::Binary(b)),
            _ => None,
        }
    }
}

impl From<Message> for Frame {
    fn from(m: Message) -> Self {
        match m {
            Message::Text(t) => Self::Text(t.into()),
            Message::Binary(b) => Self::Binary(b),
        }
    }
}

impl From<&str> for Message {
    fn from(t: &str) -> Self {
        Self::Text(t.to_owned())
    }
}

impl From<String> for Message {
    fn from(t: String) -> Self {
        Self::Text(t)
    }
}

impl From<Bytes> for Message {
    fn from(b: Bytes) -> Self {
        Self::Binary(b)
    }
}

impl From<Vec<u8>> for Message {
    fn from(b: Vec<u8>) -> Self {
        Self::Binary(b.into())
    }
}

/// Why a [`Socket`] closed: the closing words a view would get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketClosed {
    /// 1000 when the module was done, 1008 when it was turned off, 1009 for a message over the
    /// limit, and 1011 when the module stopped.
    pub code: u16,
    /// The WM code and a few words, empty when nothing was wrong.
    pub reason: String,
}

/// An open socket to a route of the module, held by this program ([`Opened::here`]). It closes when
/// it is dropped. A message over the limit, from either side, closes it.
///
/// A few messages wait for whoever is slow to read. A module that answers has to be read while it is
/// sent to: [`split`](Self::split) it for that.
#[derive(Debug)]
pub struct Socket {
    to: SocketSender,
    from: SocketReceiver,
}

impl Socket {
    /// Sends a message. It waits while the module is slow to read, and fails when the socket is
    /// closed.
    pub async fn send(&self, m: impl Into<Message>) -> Result<(), Problem> {
        self.to.send(m).await
    }

    /// The next message, or `None` when the socket has closed: [`closed`](Self::closed) says why.
    pub async fn next(&mut self) -> Option<Message> {
        self.from.next().await
    }

    /// Why the socket closed, once it has.
    pub fn closed(&self) -> Option<&SocketClosed> {
        self.from.closed()
    }

    /// The two ends, for two tasks. The socket closes when both are dropped, or at the next message
    /// after the receiving one is.
    pub fn split(self) -> (SocketSender, SocketReceiver) {
        (self.to, self.from)
    }
}

/// The sending end of a [`Socket`]. Clones send into the same one.
#[derive(Debug, Clone)]
pub struct SocketSender {
    to: mpsc::Sender<Message>,
    why: Arc<OnceLock<SocketClosed>>,
}

impl SocketSender {
    /// Sends a message. It waits while the module is slow to read, and fails when the socket is
    /// closed.
    pub async fn send(&self, m: impl Into<Message>) -> Result<(), Problem> {
        let closed = || {
            let why = self.why.get().map(|c| c.reason.as_str()).filter(|r| !r.is_empty());
            Problem::new(499, "WM3005", "The socket is closed", why.unwrap_or("the module closed it"))
        };
        // The reason is there a moment before this end goes: a message sent in between would be lost without a word.
        if self.why.get().is_some() {
            return Err(closed());
        }
        self.to.send(m.into()).await.map_err(|_| closed())
    }
}

/// The receiving end of a [`Socket`].
#[derive(Debug)]
pub struct SocketReceiver {
    from: mpsc::Receiver<Message>,
    why: Arc<OnceLock<SocketClosed>>,
    /// Keeps the socket open for one that only listens.
    _open: mpsc::Sender<Message>,
}

impl SocketReceiver {
    /// The next message, or `None` when the socket has closed: [`closed`](Self::closed) says why.
    pub async fn next(&mut self) -> Option<Message> {
        self.from.recv().await
    }

    /// Why the socket closed, once it has.
    pub fn closed(&self) -> Option<&SocketClosed> {
        self.why.get()
    }
}
