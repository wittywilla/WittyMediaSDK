// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Books of the person's own WittyMediaServer, by its client API (`/api/v2`).
//!
//! The app never asks for a password: the server gives a code, and somebody who is signed in approves it
//! there. What the app gets is a [`Token`], which goes to the system's own store for secrets ([`Keys`]) and
//! nowhere else. The server's key is remembered when it is first found, and a token is only sent to a machine
//! that proves it has that key. A connection without encryption is made on the person's own network only.
//!
//! A copy of a book is kept here for as long as the server lets it: [`Server::renew`] says until when, and
//! which copies have to go.

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use jiff::Timestamp;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use ureq::{
    Agent, Body,
    http::{Request, Response, Uri},
};

/// The port a server has unless its owner chose another.
const PORT: u16 = 9797;
/// Where the client API is.
const API: &str = "/api/v2";
/// The most of an answer that is read. A book isn't an answer.
const MOST: u64 = 16 << 20;
/// How long a proof of who a server is counts.
const PROVEN: Duration = Duration::from_secs(60);

/// Why something of a server can't be had, in words to show with [`fmt::Display`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerError {
    /// It isn't an address.
    Address(String),
    /// Nothing answers there now.
    Away,
    /// Something answers, and it isn't a WittyMediaServer.
    Other,
    /// The connection isn't encrypted, and it would cross the internet.
    Plain,
    /// The certificate isn't good.
    Certificate(String),
    /// Another machine answers than the one the person signed in to.
    Changed,
    /// Nobody made an account there yet.
    NotSetUp,
    /// The sign-in ended: the person has to connect again.
    SignedOut,
    /// The server said no: its HTTP status, and its own words.
    Refused(u16, String),
    /// The file couldn't be kept here.
    Disk(String),
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Address(a) => return write!(f, "“{a}” isn't an address. It looks like 192.168.1.20 or books.example.org."),
            Self::Away => "The server can't be reached. Check the address, and that the server is running.",
            Self::Other => "That isn't a WittyMediaServer this app can talk to.",
            Self::Plain => "That address is on the internet and isn't encrypted, so the app won't sign in to it. Use one that starts with https.",
            Self::Certificate(why) => return write!(f, "The server's certificate isn't good, so the app doesn't connect: {why}"),
            Self::Changed => {
                "Another machine answers at that address than the one you signed in to. Nothing was sent to it. If your server was set up anew, disconnect and connect again."
            }
            Self::NotSetUp => "That server has no account yet. Set it up in a browser first.",
            Self::SignedOut => "You are signed out of the server. Connect again.",
            Self::Refused(_, words) | Self::Disk(words) => words,
        })
    }
}

impl std::error::Error for ServerError {}

type Answer<T> = Result<T, ServerError>;

/// What proves a sign-in. It is never shown, logged or written to a file.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(…)")
    }
}

/// The system's own store for secrets.
#[derive(Debug, Clone)]
pub struct Keys {
    service: String,
}

impl Keys {
    /// What an app keeps there, under a name of its own, such as `com.example.reader`.
    pub fn of(service: impl Into<String>) -> Self {
        Self { service: service.into() }
    }

    fn entry(&self, server: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, server).map_err(|e| e.to_string())
    }

    /// The token of a server. None: there is none, or the store is locked.
    pub fn get(&self, server: &str) -> Option<Token> {
        self.entry(server).ok()?.get_password().ok().filter(|t| !t.is_empty()).map(Token)
    }

    /// Keeps the token of a server. A store that won't take it is an error, and the token is then good for as
    /// long as the app runs: it isn't written anywhere else.
    pub fn set(&self, server: &str, token: &Token) -> Result<(), String> {
        self.entry(server)?.set_password(&token.0).map_err(|e| e.to_string())
    }

    /// Takes a server's token out.
    pub fn remove(&self, server: &str) -> Result<(), String> {
        match self.entry(server)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A server that was found, or that the person is signed in to. It has no secret, so an app writes it with
/// its other things.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Known {
    /// Where it is, such as `http://192.168.1.20:9797`.
    pub address: String,
    /// Its name for itself, which stays.
    pub id: String,
    /// What its owner called it.
    pub name: String,
    /// The key it proves itself with, in base64.
    pub key: String,
    /// The short form of the key, for people to compare by eye.
    pub fingerprint: String,
    /// The account that is signed in, by its id. Empty: none is.
    pub account: String,
    /// What to call the person.
    pub person: String,
}

/// A code somebody approves at the server.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    /// The code to show.
    pub code: String,
    /// The PIN to show beside it, when the server wants one. It changes: [`Claim::Waiting`] has the next.
    pub pin: Option<String>,
    /// When the code runs out.
    pub ends: Option<Timestamp>,
    id: String,
    secret: String,
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing").field("id", &self.id).field("ends", &self.ends).finish_non_exhaustive()
    }
}

/// How a code stands. Ask every three seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// Nobody answered yet. The PIN to show now.
    Waiting(Option<String>),
    /// It was approved: the server with the person's account, and the token.
    In(Known, Token),
    /// The code ran out, or somebody said no.
    Gone,
}

/// A book of a server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Remote {
    /// Its id there.
    pub id: String,
    /// `book` or `comic`.
    pub kind: String,
    /// Its title.
    pub title: String,
    /// When it came out.
    pub year: Option<i64>,
    /// What [`Server::picture`] takes for its cover. Empty: it has none.
    pub cover: String,
    /// How far the account is in it, in thousandths of a page or chapter.
    pub reached: u64,
    /// The account read it to its end.
    pub read: bool,
}

/// Some books of a server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Books {
    /// The books.
    pub books: Vec<Remote>,
    /// How many there are in all.
    pub total: u64,
    /// What [`Server::books`] takes for the next ones.
    pub next: Option<String>,
}

/// What a book is, as the server's module that reads it says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct About {
    /// Its file's ending, such as `epub`.
    pub format: String,
    /// Its title.
    pub title: String,
    /// Who wrote it.
    pub author: String,
}

/// A copy the server has ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// How large it is.
    pub bytes: u64,
    /// When it may no longer be read, unless it is renewed.
    pub ends: Timestamp,
}

/// Whether a copy may stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Renewed {
    /// Until then.
    Until(Timestamp),
    /// It has to be deleted.
    Gone,
}

/// Where an account is in a book.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reached {
    /// In thousandths of a page or chapter.
    #[serde(rename = "positionMs")]
    pub at: u64,
    /// They read it to its end.
    #[serde(rename = "watched")]
    pub done: bool,
}

// Addresses.

/// An address as the person typed it, as the app keeps it: with its scheme and port, and nothing after them.
fn tidy(typed: &str) -> Answer<String> {
    let bad = || ServerError::Address(typed.trim().to_owned());
    let typed_ = typed.trim();
    let (scheme, rest) = match typed_.split_once("://") {
        Some((s, rest)) => (Some(s.to_lowercase()), rest),
        None => (None, typed_),
    };
    if scheme.as_deref().is_some_and(|s| s != "http" && s != "https") {
        return Err(bad());
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || host.contains(['@', ' ', '\\']) {
        return Err(bad());
    }
    let ported = host
        .rsplit_once(':')
        .is_some_and(|(h, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && !(h.contains(':') && !h.ends_with(']')));
    let host = if host.parse::<Ipv6Addr>().is_ok() { format!("[{host}]") } else { host.to_lowercase() };
    let ported = ported && !host.ends_with(']');
    let port = if scheme.is_none() && !ported { format!(":{PORT}") } else { String::new() };
    let whole = format!("{}://{host}{port}", scheme.as_deref().unwrap_or("http"));
    let uri: Uri = whole.parse().map_err(|_| bad())?;
    if uri.host().is_none_or(str::is_empty) { Err(bad()) } else { Ok(whole) }
}

/// An address only machines near this one have, so what goes there doesn't cross the internet.
fn near(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_lowercase();
    let four = |a: Ipv4Addr| {
        let [a0, a1, ..] = a.octets();
        // 100.64.0.0/10 is what private networks over the internet use, which encrypt by themselves.
        a.is_private() || a.is_loopback() || a.is_link_local() || (a0 == 100 && (64..128).contains(&a1))
    };
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => four(a),
        Ok(IpAddr::V6(a)) => a.to_ipv4_mapped().map_or_else(|| a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(), four),
        Err(_) => {
            host == "localhost" || !host.contains('.') || [".local", ".localhost", ".home.arpa"].iter().any(|end| host.ends_with(end))
        }
    }
}

/// A token or a code may go to this address.
fn safe(address: &str) -> Answer<()> {
    let uri: Uri = address.parse().map_err(|_| ServerError::Address(address.to_owned()))?;
    if uri.scheme_str() == Some("https") || uri.host().is_some_and(near) { Ok(()) } else { Err(ServerError::Plain) }
}

fn part(id: &str) -> String {
    utf8_percent_encode(id, NON_ALPHANUMERIC).to_string()
}

// Asking.

fn agent() -> Agent {
    Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        // A token never goes where a redirect says.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .user_agent(concat!("witty-app/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn wrong(e: &ureq::Error) -> ServerError {
    match e {
        ureq::Error::Rustls(e) => ServerError::Certificate(e.to_string()),
        ureq::Error::Tls(e) => ServerError::Certificate((*e).to_owned()),
        // What rustls finds wrong while it reads comes as an error of reading.
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::InvalidData => ServerError::Certificate(e.to_string()),
        _ => ServerError::Away,
    }
}

struct Ask<'a> {
    method: &'a str,
    path: String,
    token: Option<&'a Token>,
    body: Option<Value>,
    from: u64,
}

impl<'a> Ask<'a> {
    fn new(method: &'a str, path: impl Into<String>) -> Self {
        Self { method, path: path.into(), token: None, body: None, from: 0 }
    }

    fn body(self, body: Value) -> Self {
        Self { body: Some(body), ..self }
    }

    fn send(self, agent: &Agent, address: &str) -> Answer<Response<Body>> {
        let mut r = Request::builder().method(self.method).uri(format!("{address}{API}{}", self.path)).header("accept", "application/json");
        if let Some(t) = self.token {
            safe(address)?;
            r = r.header("authorization", format!("Bearer {}", t.0));
        }
        if self.from > 0 {
            r = r.header("range", format!("bytes={}-", self.from));
        }
        let odd = |_| ServerError::Other;
        let sent = match self.body {
            Some(b) => agent.run(r.header("content-type", "application/json").body(b.to_string()).map_err(odd)?),
            None => agent.run(r.body(()).map_err(odd)?),
        };
        sent.map_err(|e| wrong(&e))
    }

    /// The answer, or what the server says is wrong.
    fn good(self, agent: &Agent, address: &str) -> Answer<Response<Body>> {
        let signed = self.token.is_some();
        let mut got = self.send(agent, address)?;
        let status = got.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(got);
        }
        if status == 401 && signed {
            return Err(ServerError::SignedOut);
        }
        let said: Value = read(&mut got).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let text = |k: &str| said[k].as_str().unwrap_or_default().trim().to_owned();
        let words = [text("title"), text("detail"), text("fix")];
        let words: Vec<String> = words.into_iter().filter(|w| !w.is_empty()).map(|w| format!("{}.", w.trim_end_matches('.'))).collect();
        if words.is_empty() { Err(ServerError::Other) } else { Err(ServerError::Refused(status, words.join(" "))) }
    }

    fn json<T: DeserializeOwned>(self, agent: &Agent, address: &str) -> Answer<T> {
        let mut got = self.good(agent, address)?;
        serde_json::from_slice(&read(&mut got)?).map_err(|_| ServerError::Other)
    }
}

fn read(got: &mut Response<Body>) -> Answer<Vec<u8>> {
    got.body_mut().with_config().limit(MOST).read_to_vec().map_err(|e| wrong(&e))
}

/// Does what waits for the network beside the app's own work.
async fn beside<T: Send + 'static>(what: impl FnOnce() -> Answer<T> + Send + 'static) -> Answer<T> {
    tokio::task::spawn_blocking(what).await.unwrap_or_else(|e| Err(ServerError::Disk(e.to_string())))
}

// Who a server is.

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proof {
    server_id: String,
    public_key: String,
    fingerprint: String,
    signature: String,
}

/// Whether a proof is good: signed over this server's name and what was just asked, with the key it says.
fn proves(p: &Proof, nonce: &str) -> bool {
    let bytes = |s: &str| STANDARD.decode(s).ok();
    let key = bytes(&p.public_key).and_then(|k| <[u8; 32]>::try_from(k).ok()).and_then(|k| VerifyingKey::from_bytes(&k).ok());
    let signature = bytes(&p.signature).and_then(|s| Signature::from_slice(&s).ok());
    let said = format!("WittyMediaServer identity v1\n{}\n{nonce}", p.server_id);
    key.zip(signature).is_some_and(|(k, s)| k.verify_strict(said.as_bytes(), &s).is_ok())
}

fn proof(agent: &Agent, address: &str) -> Answer<Proof> {
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).map_err(|e| ServerError::Disk(e.to_string()))?;
    let nonce = STANDARD.encode(nonce);
    let p: Proof = Ask::new("POST", "/identity").body(json!({"nonce": nonce})).json(agent, address)?;
    if proves(&p, &nonce) { Ok(p) } else { Err(ServerError::Other) }
}

/// Finds the server at an address the person typed, and has it prove itself. Nothing about the person is sent.
pub async fn find(typed: &str) -> Answer<Known> {
    let mut address = tidy(typed)?;
    beside(move || {
        let agent = agent();
        let mut got = Ask::new("GET", "/server").send(&agent, &address)?;
        // From http to https on the same machine is the one way a server may send the app.
        if got.status().is_redirection() {
            let to = got.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or_default().to_owned();
            let host = |a: &str| a.parse::<Uri>().ok().and_then(|u| u.host().map(str::to_lowercase));
            if !to.starts_with("https://") || host(&to) != host(&address) {
                return Err(ServerError::Other);
            }
            address = tidy(&to)?;
            got = Ask::new("GET", "/server").send(&agent, &address)?;
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Info {
            product: String,
            name: String,
            id: String,
            setup_required: bool,
        }
        let info: Info = serde_json::from_slice(&read(&mut got)?).map_err(|_| ServerError::Other)?;
        if info.product != "WittyMediaServer" {
            return Err(ServerError::Other);
        }
        if info.setup_required {
            return Err(ServerError::NotSetUp);
        }
        safe(&address)?;
        let p = proof(&agent, &address)?;
        if p.server_id != info.id {
            return Err(ServerError::Other);
        }
        Ok(Known { address, id: info.id, name: info.name, key: p.public_key, fingerprint: p.fingerprint, ..Known::default() })
    })
    .await
}

/// The machine at a known server's address is that server.
fn same(agent: &Agent, known: &Known) -> Answer<()> {
    let p = proof(agent, &known.address)?;
    if !known.key.is_empty() && p.public_key == known.key && p.server_id == known.id { Ok(()) } else { Err(ServerError::Changed) }
}

impl Known {
    /// Asks for a code to sign in with. `device` is what the person will see it called at the server.
    pub async fn pair(&self, device: &str, platform: &str) -> Answer<Pairing> {
        let known = self.clone();
        let cut = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
        let body = json!({"device": cut(device, 100), "platform": cut(platform, 40)});
        beside(move || {
            safe(&known.address)?;
            let agent = agent();
            same(&agent, &known)?;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Got {
                id: String,
                code: String,
                secret: String,
                pin: Option<String>,
                expires_at: Option<Timestamp>,
            }
            let g: Got = Ask::new("POST", "/pairings").body(body).json(&agent, &known.address)?;
            Ok(Pairing { code: g.code, pin: g.pin, ends: g.expires_at, id: g.id, secret: g.secret })
        })
        .await
    }

    /// Asks whether the code was approved.
    pub async fn claim(&self, p: &Pairing) -> Answer<Claim> {
        let (mut known, p) = (self.clone(), p.clone());
        beside(move || {
            safe(&known.address)?;
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Got {
                approved: bool,
                pin: Option<String>,
                signed_in: Option<In>,
            }
            #[derive(Deserialize)]
            struct In {
                token: String,
                account: Account,
            }
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Account {
                id: String,
                name: String,
                #[serde(default)]
                display_name: String,
            }
            let ask = Ask::new("POST", format!("/pairings/{}/claim", part(&p.id))).body(json!({"secret": p.secret}));
            let got: Got = match ask.json(&agent(), &known.address) {
                Err(ServerError::Refused(404 | 410, _)) => return Ok(Claim::Gone),
                got => got?,
            };
            Ok(match got.signed_in {
                Some(s) if got.approved && !s.token.is_empty() => {
                    known.account = s.account.id;
                    known.person = if s.account.display_name.is_empty() { s.account.name } else { s.account.display_name };
                    Claim::In(known, Token(s.token))
                }
                _ => Claim::Waiting(got.pin),
            })
        })
        .await
    }
}

struct Inside {
    known: Known,
    token: Token,
    agent: Agent,
    /// When it last proved who it is.
    proven: Mutex<Option<Instant>>,
}

/// A server the person is signed in to. Clones are the same one.
#[derive(Clone)]
pub struct Server(Arc<Inside>);

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Server").field(&self.0.known).finish()
    }
}

impl Inside {
    /// The token, once the machine there proved lately that it is the server the token is for.
    fn token(&self) -> Answer<&Token> {
        let mut proven = self.proven.lock().unwrap_or_else(|p| p.into_inner());
        if proven.is_none_or(|t| t.elapsed() > PROVEN) {
            *proven = None;
            safe(&self.known.address)?;
            same(&self.agent, &self.known)?;
            *proven = Some(Instant::now());
        }
        Ok(&self.token)
    }

    fn ask<'a>(&'a self, method: &'a str, path: impl Into<String>) -> Answer<Ask<'a>> {
        Ok(Ask { token: Some(self.token()?), ..Ask::new(method, path) })
    }

    fn json<T: DeserializeOwned>(&self, ask: Ask<'_>) -> Answer<T> {
        ask.json(&self.agent, &self.known.address)
    }
}

impl Server {
    /// The server a token is for.
    pub fn of(known: Known, token: Token) -> Self {
        Self(Arc::new(Inside { known, token, agent: agent(), proven: Mutex::default() }))
    }

    /// Which one it is.
    pub fn known(&self) -> &Known {
        &self.0.known
    }

    async fn with<T: Send + 'static>(&self, what: impl FnOnce(&Inside) -> Answer<T> + Send + 'static) -> Answer<T> {
        let me = self.0.clone();
        beside(move || what(&me)).await
    }

    /// The account's books of a kind, `book` or `comic`, by title: all, or those with some words in them.
    pub async fn books(&self, kind: &str, words: &str, from: Option<&str>) -> Answer<Books> {
        let mut path = format!("/items?kind={}&sort=title&limit=100", part(kind));
        for (name, value) in [("search", words.trim()), ("cursor", from.unwrap_or_default())] {
            if !value.is_empty() {
                path += &format!("&{name}={}", part(value));
            }
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            items: Vec<Item>,
            total: u64,
            next_cursor: Option<String>,
        }
        self.with(move |s| {
            let page: Page = s.json(s.ask("GET", path)?)?;
            Ok(Books { books: page.items.into_iter().map(Remote::from).collect(), total: page.total, next: page.next_cursor })
        })
        .await
    }

    /// What a book is.
    pub async fn about(&self, id: &str) -> Answer<About> {
        let path = format!("/items/{}/reader", part(id));
        self.with(move |s| s.json(s.ask("GET", path)?)).await
    }

    /// A cover, no wider than this many pixels.
    pub async fn picture(&self, id: &str, wide: u32) -> Answer<Vec<u8>> {
        let path = format!("/pictures/{}?w={wide}", part(id));
        self.with(move |s| read(&mut s.ask("GET", path)?.good(&s.agent, &s.known.address)?)).await
    }

    /// Asks for a copy of a book as it is. None: the server gets it ready first, so ask again later.
    pub async fn copy(&self, id: &str) -> Answer<Option<Copy>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Got {
            state: String,
            bytes: Option<u64>,
            licence_ends_at: Option<Timestamp>,
        }
        let path = format!("/offline/items/{}", part(id));
        self.with(move |s| {
            let got: Got = s.json(s.ask("POST", path)?.body(json!({"quality": "original"})))?;
            match (got.state.as_str(), got.bytes, got.licence_ends_at) {
                ("ready", Some(bytes), Some(ends)) => Ok(Some(Copy { bytes, ends })),
                ("ready", ..) => Err(ServerError::Other),
                _ => Ok(None),
            }
        })
        .await
    }

    /// Fetches a copy into a file, which is there only once it is whole. A download that was cut short goes on
    /// where it stopped. `told` hears how much is here, and says whether to go on.
    pub async fn fetch(&self, id: &str, copy: &Copy, to: &Path, told: impl Fn(u64) -> bool + Send + 'static) -> Answer<()> {
        let (path, to, bytes) = (format!("/offline/items/{}/copies/original", part(id)), to.to_owned(), copy.bytes);
        self.with(move |s| {
            let half = half(&to);
            let from = std::fs::metadata(&half).map_or(0, |m| m.len());
            let from = if from >= bytes { 0 } else { from };
            let mut got = Ask { from, ..s.ask("GET", path)? }.good(&s.agent, &s.known.address)?;
            // A server that sends all of it again is taken from the start.
            let on = from > 0 && got.status().as_u16() == 206;
            let mut file = into(&half, on)?;
            let mut here = if on { from } else { 0 };
            let mut reader = got.body_mut().as_reader();
            let mut some = vec![0; 256 << 10];
            loop {
                let n = reader.read(&mut some).map_err(|_| ServerError::Away)?;
                if n == 0 {
                    break;
                }
                here += n as u64;
                if here > bytes {
                    drop(std::fs::remove_file(&half));
                    return Err(ServerError::Other);
                }
                file.write_all(&some[..n]).map_err(|e| disk(&e))?;
                if !told(here) {
                    drop(std::fs::remove_file(&half));
                    return Err(ServerError::Disk("It was stopped.".into()));
                }
            }
            if here != bytes {
                return Err(ServerError::Away);
            }
            file.sync_all().and_then(|()| std::fs::rename(&half, &to)).map_err(|e| disk(&e))
        })
        .await
    }

    /// Asks which of the copies here may stay, and until when. A book the server says nothing of has to go: no
    /// answer isn't a yes.
    pub async fn renew(&self, ids: &[String]) -> Answer<Vec<(String, Renewed)>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct One {
            item_id: String,
            licence_ends_at: Option<Timestamp>,
            revoked: bool,
        }
        #[derive(Deserialize)]
        struct All {
            items: Vec<One>,
        }
        let ids = ids.to_vec();
        self.with(move |s| {
            let mut out = Vec::new();
            for some in ids.chunks(500) {
                let all: All = s.json(s.ask("POST", "/offline/renew")?.body(json!({"items": some})))?;
                out.extend(some.iter().map(|id| {
                    let until = all.items.iter().find(|o| o.item_id == *id).filter(|o| !o.revoked).and_then(|o| o.licence_ends_at);
                    (id.clone(), until.map_or(Renewed::Gone, Renewed::Until))
                }));
            }
            Ok(out)
        })
        .await
    }

    /// Where the account is in a book.
    pub async fn reached(&self, id: &str) -> Answer<Reached> {
        let path = format!("/items/{}/progress", part(id));
        self.with(move |s| s.json(s.ask("GET", path)?)).await
    }

    /// Keeps where the account is in a book.
    pub async fn reach(&self, id: &str, now: Reached) -> Answer<()> {
        let path = format!("/items/{}/progress", part(id));
        self.with(move |s| {
            // The server takes a book that was read to its end back to its start by itself.
            let body = if now.done { json!({"positionMs": now.at, "watched": true}) } else { json!({"positionMs": now.at}) };
            s.ask("PUT", path)?.body(body).good(&s.agent, &s.known.address).map(|_| ())
        })
        .await
    }

    /// Ends the sign-in at the server.
    pub async fn sign_out(&self) -> Answer<()> {
        #[derive(Deserialize)]
        struct One {
            id: String,
            current: bool,
        }
        #[derive(Deserialize)]
        struct All {
            sessions: Vec<One>,
        }
        self.with(|s| {
            let all: All = s.json(s.ask("GET", "/sessions")?)?;
            let Some(own) = all.sessions.into_iter().find(|o| o.current) else { return Ok(()) };
            s.ask("DELETE", format!("/sessions/{}", part(&own.id)))?.good(&s.agent, &s.known.address).map(|_| ())
        })
        .await
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    kind: String,
    title: String,
    year: Option<i64>,
    progress: Option<Reached>,
    #[serde(default)]
    pictures: Pictures,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Pictures {
    poster: String,
}

impl From<Item> for Remote {
    fn from(i: Item) -> Self {
        let p = i.progress.unwrap_or_default();
        Self { id: i.id, kind: i.kind, title: i.title, year: i.year, cover: i.pictures.poster, reached: p.at, read: p.done }
    }
}

/// Where a file is while only a part of it is here.
fn half(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

fn into(file: &Path, on: bool) -> Answer<File> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| disk(&e))?;
    }
    OpenOptions::new().create(true).write(true).append(on).truncate(!on).open(file).map_err(|e| disk(&e))
}

fn disk(e: &std::io::Error) -> ServerError {
    ServerError::Disk(format!("The book can't be kept on this device: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn an_address_is_tidied_and_nothing_else_is_one() {
        for (typed, whole) in [
            (" 192.168.1.20 ", "http://192.168.1.20:9797"),
            ("nas:8080/web/", "http://nas:8080"),
            ("https://Books.example.org/x?y", "https://books.example.org"),
            ("http://nas", "http://nas"),
            ("::1", "http://[::1]:9797"),
            ("[::1]:80", "http://[::1]:80"),
        ] {
            assert_eq!(tidy(typed).as_deref(), Ok(whole), "{typed}");
        }
        for typed in ["", "ftp://nas", "http://", "me:secret@nas", "a b", "file:///etc"] {
            assert!(tidy(typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn a_secret_crosses_the_internet_only_encrypted() {
        for near in [
            "http://192.168.1.2:9797",
            "http://10.0.0.1",
            "http://100.64.0.1",
            "http://[fd00::1]",
            "http://nas.local",
            "http://nas",
            "https://books.example.org",
        ] {
            assert_eq!(safe(near), Ok(()), "{near}");
        }
        for far in [
            "http://books.example.org",
            "http://8.8.8.8",
            "http://172.32.0.1",
            "http://100.128.0.1",
            "http://[2001:db8::1]",
            "http://[::ffff:8.8.8.8]",
            "http://local.example.org",
        ] {
            assert_eq!(safe(far), Err(ServerError::Plain), "{far}");
        }
    }

    #[test]
    fn a_proof_is_for_one_server_and_one_question() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let sign = |id: &str, nonce: &str| Proof {
            server_id: id.into(),
            public_key: STANDARD.encode(key.verifying_key().as_bytes()),
            fingerprint: String::new(),
            signature: STANDARD.encode(key.sign(format!("WittyMediaServer identity v1\n{id}\n{nonce}").as_bytes()).to_bytes()),
        };
        assert!(proves(&sign("one", "asked"), "asked"));
        assert!(!proves(&sign("one", "asked"), "asked later"), "an old proof is none");
        assert!(!proves(&Proof { server_id: "two".into(), ..sign("one", "asked") }, "asked"));
        let other = STANDARD.encode(SigningKey::from_bytes(&[8; 32]).verifying_key().as_bytes());
        assert!(!proves(&Proof { public_key: other, ..sign("one", "asked") }, "asked"));
        assert!(!proves(&Proof { signature: String::new(), ..sign("one", "asked") }, "asked"));
    }

    #[test]
    fn a_secret_is_never_printed() {
        let token = Token("made-up-token".into());
        let p = Pairing { code: "ABCD".into(), pin: None, ends: None, id: "1".into(), secret: "made-up-secret".into() };
        let s = Server::of(Known::default(), token.clone());
        let said = format!("{token:?} {p:?} {s:?} {:?}", Claim::In(Known::default(), token.clone()));
        assert!(!said.contains("made-up"), "{said}");
    }

    /// A machine that answers the way it is told to, once for each question, and says what it was asked.
    fn answers(all: Vec<(&'static str, String)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", l.local_addr().unwrap());
        let run = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, body) in all {
                let (mut c, _) = l.accept().unwrap();
                let mut got = Vec::new();
                let mut some = [0; 4096];
                let whole = |got: &[u8]| {
                    let text = String::from_utf8_lossy(got).to_lowercase();
                    let head = text.find("\r\n\r\n")?;
                    let long = text.lines().find_map(|l| l.strip_prefix("content-length: ")?.trim().parse::<usize>().ok()).unwrap_or(0);
                    (got.len() >= head + 4 + long).then_some(())
                };
                while whole(&got).is_none() {
                    let n = c.read(&mut some).unwrap();
                    assert!(n > 0, "the question was cut short");
                    got.extend_from_slice(&some[..n]);
                }
                asked.push(String::from_utf8_lossy(&got).into_owned());
                write!(c, "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
            asked
        });
        (address, run)
    }

    #[tokio::test]
    async fn a_token_never_goes_to_another_machine() {
        // It says it is the server, and can't prove it.
        let lie =
            json!({"serverId": "one", "publicKey": STANDARD.encode([9; 32]), "fingerprint": "", "signature": STANDARD.encode([0; 64])});
        let (address, run) = answers(vec![("200 OK", lie.to_string())]);
        let known = Known { address, id: "one".into(), key: STANDARD.encode([1; 32]), ..Known::default() };
        let got = Server::of(known, Token("made-up-token".into())).books("book", "", None).await;
        assert!(got.is_err());
        let asked = run.join().unwrap().concat();
        assert!(asked.starts_with("POST /api/v2/identity"), "{asked}");
        assert!(!asked.contains("made-up-token") && !asked.to_lowercase().contains("authorization"), "{asked}");
    }
}
