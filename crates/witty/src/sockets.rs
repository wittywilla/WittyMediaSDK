// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WebSockets from a view to the module: a route of the routes document that says
//! `"x-witty-socket": true`, answered by [`Module::socket`](crate::Module::socket).

use crate::{Cx, HostClient, Problem, headers};
use axum::{
    extract::{
        Path, State,
        ws::{CloseFrame, Message as Frame, WebSocket, WebSocketUpgrade},
    },
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, collections::HashMap, future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot, watch};
use witty_api::host::OPEN_SOCKET;

/// The most one message may hold, in bytes. A host holds it to the same.
pub const MAX_MESSAGE: usize = 1 << 20;

/// What a host says about the route a socket was opened for, in the header
/// [`headers::SOCKET`](crate::headers::SOCKET), as base64url JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// The route's `operationId`.
    pub operation: String,
    /// What stands in the route's path, by name.
    #[serde(default)]
    pub path: BTreeMap<String, String>,
    /// The query the view gave, by name.
    #[serde(default)]
    pub query: BTreeMap<String, String>,
}

impl Opened {
    /// The text of the header.
    pub fn header(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).expect("it is JSON"))
    }

    /// Reads the text of the header.
    pub fn parse(header: &str) -> Option<Self> {
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(header).ok()?).ok()
    }

    fn read(h: &HeaderMap) -> Option<Self> {
        Self::parse(h.get(headers::SOCKET)?.to_str().ok()?)
    }
}

/// One message: text, or bytes. Pings and closing are the SDK's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Text.
    Text(String),
    /// Bytes.
    Binary(Vec<u8>),
}

impl From<String> for Message {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}
impl From<&str> for Message {
    fn from(s: &str) -> Self {
        Self::Text(s.into())
    }
}
impl From<Vec<u8>> for Message {
    fn from(b: Vec<u8>) -> Self {
        Self::Binary(b)
    }
}
impl From<&[u8]> for Message {
    fn from(b: &[u8]) -> Self {
        Self::Binary(b.into())
    }
}

/// The sending end of a socket. Clones send to the same one, from any task.
#[derive(Debug, Clone)]
pub struct Sender(mpsc::Sender<Message>);

impl Sender {
    /// Sends a message. It waits while the view is slow to read, and fails when the socket is
    /// closed.
    pub async fn send(&self, m: impl Into<Message>) -> Result<(), Problem> {
        self.0.send(m.into()).await.map_err(|_| closed())
    }
}

fn closed() -> Problem {
    Problem::new(499, "WM3005", "The socket is closed", "the view closed it, or the host did")
}

/// A socket: one a view opened, which a handler of [`Module::socket`](crate::Module::socket) gets
/// and which closes when the handler returns, or one this process opened to another process of
/// the module with [`HostSockets::socket`], which closes when the last end of it is dropped.
#[derive(Debug)]
pub struct Socket {
    opened: Opened,
    from: mpsc::Receiver<Message>,
    to: Sender,
}

impl Socket {
    /// The next message, or `None` when the socket has closed.
    pub async fn recv(&mut self) -> Option<Message> {
        self.from.recv().await
    }

    /// Sends a message.
    pub async fn send(&self, m: impl Into<Message>) -> Result<(), Problem> {
        self.to.send(m).await
    }

    /// A sending end that can go to another task.
    pub fn sender(&self) -> Sender {
        self.to.clone()
    }

    /// The route's `operationId`.
    pub fn operation(&self) -> &str {
        &self.opened.operation
    }

    /// What stood in the route's path, such as `id` of `/rooms/{id}/socket`.
    pub fn path(&self, name: &str) -> Option<&str> {
        self.opened.path.get(name).map(String::as_str)
    }

    /// What the view gave in the query.
    pub fn query(&self, name: &str) -> Option<&str> {
        self.opened.query.get(name).map(String::as_str)
    }
}

type Answer = Pin<Box<dyn Future<Output = Result<(), Problem>> + Send>>;
pub(crate) type Handler = Arc<dyn Fn(Cx, Socket) -> Answer + Send + Sync>;

pub(crate) struct Sockets {
    pub handlers: HashMap<String, Handler>,
    pub ended: watch::Receiver<bool>,
}

/// Where the host opens a socket: the operation is in the path.
pub(crate) const PATH: &str = "/socket/{op}";

pub(crate) async fn open(
    State(s): State<Arc<Sockets>>,
    Path(op): Path<String>,
    axum::Extension(cx): axum::Extension<Cx>,
    h: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(handler) = s.handlers.get(&op).cloned() else {
        return Problem::not_answered(&format!("the socket {op}")).into_response();
    };
    let opened = Opened::read(&h).unwrap_or(Opened { operation: op, ..Opened::default() });
    let ended = s.ended.clone();
    ws.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE).on_upgrade(move |socket| async move {
        let (into, from) = mpsc::channel(16);
        let (out, to) = mpsc::channel(16);
        let socket_for_handler = Socket { opened, from, to: Sender(out) };
        let (done, finished) = oneshot::channel();
        tokio::spawn(async move {
            let _ = done.send(handler(cx, socket_for_handler).await);
        });
        pump(socket, into, to, finished, ended).await;
    })
}

/// Carries messages between the connection and the handler until either is done.
async fn pump(
    mut ws: WebSocket,
    into: mpsc::Sender<Message>,
    mut out: mpsc::Receiver<Message>,
    mut finished: oneshot::Receiver<Result<(), Problem>>,
    mut ended: watch::Receiver<bool>,
) {
    let close = |code: u16, why: &str| Frame::Close(Some(CloseFrame { code, reason: why.to_owned().into() }));
    let last = loop {
        tokio::select! {
            m = ws.recv() => match m {
                Some(Ok(Frame::Text(t))) => {
                    if into.send(Message::Text(t.as_str().to_owned())).await.is_err() {
                        break close(1000, "");
                    }
                }
                Some(Ok(Frame::Binary(b))) => {
                    if into.send(Message::Binary(b.to_vec())).await.is_err() {
                        break close(1000, "");
                    }
                }
                Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => {}
                _ => return, // closed, or broken
            },
            m = out.recv() => match m {
                Some(m) => {
                    let f = match m {
                        Message::Text(t) => Frame::Text(t.into()),
                        Message::Binary(b) => Frame::Binary(b.into()),
                    };
                    if ws.send(f).await.is_err() {
                        return;
                    }
                }
                None => break close(1000, ""),
            },
            r = &mut finished => {
                // What the handler sent before it ended still goes.
                while let Ok(m) = out.try_recv() {
                    let f = match m {
                        Message::Text(t) => Frame::Text(t.into()),
                        Message::Binary(b) => Frame::Binary(b.into()),
                    };
                    if ws.send(f).await.is_err() {
                        return;
                    }
                }
                break match r {
                    Ok(Err(p)) => close(1011, &p.to_string().chars().take(120).collect::<String>()),
                    _ => close(1000, ""),
                };
            }
            () = async { drop(ended.wait_for(|e| *e).await) } => break close(1001, "the module is stopping"),
        }
    };
    let _ = ws.send(last).await;
}

// ---- A socket to another process of the module

/// How long the host has to answer the opening of a socket.
const OPENING: Duration = Duration::from_secs(30);

/// How long the host has to answer a Close.
const CLOSING: Duration = Duration::from_secs(3);

/// Opens a socket from this process to another of the module's processes, through the host.
pub trait HostSockets {
    /// Opens a socket to the route `operation` of the module's routes document: one that says
    /// `x-witty-socket`, and that another process answers (`x-witty-process`; the main process
    /// when it says none). The host starts that process when it isn't running, and keeps it from
    /// being stopped for being idle while the socket is open. `path` is what stands in the route's
    /// path, and `query` its query, as for a view's socket. The other process hears it as it hears
    /// a view's: in the handler of [`Module::socket`](crate::Module::socket).
    ///
    /// It is for the module's own processes: a socket to the calling process itself is refused
    /// (400, WM3002), and so is a route that isn't a socket (400, WM3002). A process that won't
    /// open it is 502 and WM3005. The socket is held to the limits of a view's: messages of at most
    /// [`MAX_MESSAGE`], 64 open at once, closed after 30 quiet seconds.
    fn socket(
        &self,
        operation: &str,
        path: &[(&str, &str)],
        query: &[(&str, &str)],
    ) -> impl Future<Output = Result<Socket, Problem>> + Send;
}

impl HostSockets for HostClient {
    async fn socket(&self, operation: &str, path: &[(&str, &str)], query: &[(&str, &str)]) -> Result<Socket, Problem> {
        use tokio_tungstenite::tungstenite as ws;
        use ws::client::IntoClientRequest;
        let opened = Opened {
            operation: operation.to_owned(),
            path: path.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            query: query.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        };
        let mut call = self.0.call(&OPEN_SOCKET, &[operation]);
        if !(opened.path.is_empty() && opened.query.is_empty()) {
            call = call.header(headers::SOCKET, &opened.header());
        }
        let (stream, uri, more) = call.upgrade().await?;
        let mut request = uri.into_client_request().map_err(|e| Problem::mismatch(e.to_string()))?;
        request.headers_mut().extend(more);
        let config = ws::protocol::WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE * 2)).max_frame_size(Some(MAX_MESSAGE * 2));
        let handshake = tokio_tungstenite::client_async_with_config(request, stream, Some(config));
        let (socket, _) = match tokio::time::timeout(OPENING, handshake).await {
            Err(_) => return Err(Problem::unreachable(format!("the host took more than {OPENING:?} to open {operation}"))),
            Ok(Err(ws::Error::Http(r))) => {
                let status = r.status().as_u16();
                let given = r.body().as_deref().and_then(|b| serde_json::from_slice::<Problem>(b).ok());
                return Err(given.map_or_else(
                    || Problem::new(status, "WM3000", "The other side failed without saying why", format!("{operation}: {status}")),
                    |p| Problem { status, ..p },
                ));
            }
            Ok(Err(e)) => return Err(Problem::unreachable(e)),
            Ok(Ok(a)) => a,
        };
        let (into, from) = mpsc::channel(16);
        let (to, out) = mpsc::channel(16);
        tokio::spawn(carry(socket, into, out));
        Ok(Socket { opened, from, to: Sender(to) })
    }
}

/// Carries messages between the connection to the host and the [`Socket`] until either is done,
/// then closes with the closing handshake.
async fn carry(
    mut ws: tokio_tungstenite::WebSocketStream<witty_api::socket::Stream>,
    into: mpsc::Sender<Message>,
    mut out: mpsc::Receiver<Message>,
) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as Frame;
    loop {
        tokio::select! {
            f = ws.next() => match f {
                Some(Ok(Frame::Text(t))) => {
                    if into.send(Message::Text(t.as_str().to_owned())).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Frame::Binary(b))) => {
                    if into.send(Message::Binary(b.to_vec())).await.is_err() {
                        break;
                    }
                }
                // A ping is answered with the next thing written: write it now.
                Some(Ok(Frame::Ping(_))) => {
                    if ws.flush().await.is_err() {
                        return;
                    }
                }
                Some(Ok(Frame::Pong(_) | Frame::Frame(_))) => {}
                _ => return, // closed by the other end, or broken
            },
            m = out.recv() => match m {
                Some(m) => {
                    let f = match m {
                        Message::Text(t) => Frame::text(t),
                        Message::Binary(b) => Frame::binary(b),
                    };
                    if ws.send(f).await.is_err() {
                        return;
                    }
                }
                None => break,
            },
        }
    }
    // Ours to end: say so, and wait a little for the host's own Close before the connection goes.
    if ws.close(None).await.is_ok() {
        let _ = tokio::time::timeout(CLOSING, async { while ws.next().await.is_some_and(|f| f.is_ok()) {} }).await;
    }
}
