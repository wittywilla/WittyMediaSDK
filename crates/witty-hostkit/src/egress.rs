// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The way out to the network for one module: an HTTP proxy that only connects to the hosts an
//! administrator agreed to. HTTP clients use it because the host sets `HTTPS_PROXY` and
//! `HTTP_PROXY`.
//!
//! By itself it stops no module that opens its own sockets: the sandbox does that, and leaves this
//! as the only way out. A sandbox that can't allow one port of this computer alone gives the module
//! no network at all, and reaches the proxy through a local socket instead: see
//! [`serve`](Egress::serve). It looks at names, so it can't tell apart sites that share an address.

use base64::prelude::{BASE64_STANDARD, Engine};
use std::{
    fmt, io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy, split},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::{JoinHandle, JoinSet},
};

/// The hosts a module may reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowed {
    /// These, where `*.example.com` is every name below example.com. One that turns out to be at a
    /// private address is refused, so a name can't be pointed into the home network.
    Hosts(Vec<String>),
    /// These names too, but at an address in the home network as well (`network.listen.lan`): an
    /// address an administrator typed may be a computer there. Never this computer itself.
    Lan(Vec<String>),
    /// Any, in the home network too, but not this computer itself.
    Any,
    /// Any host on the internet and nothing else (`network.internet`): a name is looked up, and one
    /// that is at a private, loopback, link-local, shared (100.64.0.0/10), unique-local, multicast
    /// or unspecified address is refused. A connection is checked whenever it is made, so an
    /// address a redirect leads to is held to it as the first was.
    Internet,
}

/// The host of an address an administrator typed in a setting (`format: uri`, `x-witty-egress`),
/// in lower case with no brackets or trailing dot. Only `http` and `https` addresses with no user
/// name are accepted, so what is allowed is what was written.
pub fn host_of(address: &str) -> Option<String> {
    let rest = address.trim().strip_prefix("https://").or_else(|| address.trim().strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.contains('@') || authority.is_empty() {
        return None;
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.0,
        None => {
            authority.rsplit_once(':').map_or(authority, |(h, port)| if port.bytes().all(|b| b.is_ascii_digit()) { h } else { authority })
        }
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let ok = !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b));
    ok.then_some(host)
}

impl Allowed {
    /// What a module may reach: the hosts of its `network` permission (`any` for any), and the
    /// hosts of the addresses an administrator typed into its settings. With `lan` (the module has
    /// `network.listen.lan`) a name may be at an address in the home network; without it a private
    /// address is refused, so a typed name can't be pointed into the home network. With `internet`
    /// (`network.internet`) any name may be reached at a public address, unless it is more than
    /// that: `any` is any host, and a module that is allowed `lan` keeps what it has.
    pub fn for_module(hosts: &[String], any: bool, lan: bool, internet: bool, typed: &[String]) -> Self {
        if any {
            return Self::Any;
        }
        if internet && !lan {
            return Self::Internet;
        }
        let mut all = hosts.to_vec();
        for h in typed.iter().filter_map(|a| host_of(a)) {
            if !all.contains(&h) {
                all.push(h);
            }
        }
        if lan { Self::Lan(all) } else { Self::Hosts(all) }
    }

    fn name(&self, host: &str) -> bool {
        let one = |p: &String| match p.strip_prefix("*.") {
            Some(end) => host.strip_suffix(end).is_some_and(|h| h.len() > 1 && h.ends_with('.')),
            None => host == p,
        };
        match self {
            Self::Any | Self::Internet => true,
            Self::Hosts(all) | Self::Lan(all) => all.iter().any(one),
        }
    }

    fn address(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        let own = ip.is_loopback() || ip.is_unspecified() || ip.is_multicast();
        match (self, ip) {
            _ if own => false,
            (_, IpAddr::V4(a)) if a.is_link_local() || a.is_broadcast() => false,
            (_, IpAddr::V6(a)) if a.is_unicast_link_local() => false,
            (Self::Any | Self::Lan(_), _) => true,
            (_, IpAddr::V4(a)) => public(a),
            (_, IpAddr::V6(a)) => {
                let s = a.segments();
                let v4 = |hi: u16, lo: u16| Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo));
                match s[0] {
                    // Addresses with an IPv4 address inside are as that one is.
                    0x64 if s[1] == 0xff9b => public(v4(s[6], s[7])),
                    0x2002 => public(v4(s[1], s[2])),
                    // Documentation (2001:db8::/32) and benchmarking (2001:2::/48).
                    0x2001 if s[1] == 0xdb8 || (s[1] == 2 && s[2] == 0) => false,
                    _ => !a.is_unique_local() && s[..6] != [0; 6],
                }
            }
        }
    }
}

/// Whether an address is on the public internet, as `network.internet` means it: not private,
/// loopback, link-local, shared (100.64.0.0/10), unique-local, multicast, unspecified, reserved, nor
/// one of the ranges set aside for documentation and benchmarks. An IPv4 address written as IPv6
/// (`::ffff:a.b.c.d`, NAT64, 6to4) is judged as the IPv4 address inside it.
pub fn is_internet(ip: IpAddr) -> bool {
    Allowed::Internet.address(ip)
}

/// Resolves a name for a connection to the internet, and fails unless **every** address it has is
/// on the internet, so a name can't mix a private address in with public ones. Connect to the
/// addresses this gives, never to the name again, so a second lookup can't give another answer.
/// Call it again for every redirect.
///
/// # Errors
/// The name doesn't resolve (`NotFound`), or an address is not the internet's (`PermissionDenied`).
pub async fn resolve_internet(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    let found: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    if found.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{host} has no address")));
    }
    if let Some(bad) = found.iter().find(|a| !is_internet(a.ip())) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{host} is at {}, which is not on the internet", bad.ip())));
    }
    Ok(found)
}

/// Checks the address an administrator gives a setting that a view loads pictures from
/// (`views.<name>.imageSettings`), and gives the origins the view's `img-src` gets, more than one for a
/// template (a setting of format `address-template`) with an `{s:…}` list: https, a host name
/// and never an address in the home network or on this computer, by its name nor by where the name
/// leads now. A name that doesn't resolve is fine: nothing loads from it.
///
/// # Errors
/// Why the address can't be one.
pub async fn picture_hosts(address: &str, template: bool) -> Result<Vec<String>, String> {
    let origins = witty_manifest::picture_origins(address, template)?;
    for origin in &origins {
        let host = origin.trim_start_matches("https://");
        let (name, port) = host.rsplit_once(':').map_or((host, 443), |(n, p)| (n, p.parse().unwrap_or(443)));
        if let Err(e) = resolve_internet(name, port).await
            && e.kind() == io::ErrorKind::PermissionDenied
        {
            return Err(e.to_string());
        }
    }
    Ok(origins)
}

fn public(a: Ipv4Addr) -> bool {
    let [x, y, ..] = a.octets();
    let shared = x == 100 && (64..128).contains(&y);
    let testing = x == 198 && (y == 18 || y == 19);
    let docs = matches!(a.octets(), [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] | [192, 0, 0, _]);
    !(a.is_private() || a.is_loopback() || a.is_link_local() || x == 0 || x >= 224 || shared || testing || docs)
}

/// One way out that was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The host.
    pub host: String,
    /// Its port.
    pub port: u16,
    /// Why it was refused, if it was.
    pub refused: Option<String>,
}

/// A running proxy. It ends, with every connection through it, when this is dropped.
pub struct Egress {
    url: String,
    port: u16,
    way: Arc<Way>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl fmt::Debug for Egress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Egress").finish_non_exhaustive() // the address has a secret
    }
}

impl Drop for Egress {
    fn drop(&mut self) {
        self.tasks.lock().expect("never held over a panic").iter().for_each(JoinHandle::abort);
    }
}

struct Way {
    allowed: Allowed,
    auth: String,
    told: Box<dyn Fn(Asked) + Send + Sync>,
    /// Places for connections, however they come.
    room: Arc<Semaphore>,
    /// The tests' servers are on this computer.
    #[cfg(test)]
    local: bool,
    /// With `local`, only this port of this computer: a connection to any other is checked.
    #[cfg(test)]
    only: Option<u16>,
}

/// The most connections of a module at once.
const MOST: usize = 64;
/// How long a module may take to say what it wants, and a server to be reached.
const PATIENCE: Duration = Duration::from_secs(15);
/// How long a connection is kept once the server has sent everything. A named pipe can't say that
/// nothing more comes, so it is closed, and the module needs a moment to read the last of it.
const LAST: Duration = Duration::from_secs(5);
/// The longest start of a request.
const HEAD: usize = 32 << 10;

impl Egress {
    /// Starts one. `told` hears of every connection asked for.
    pub fn start(allowed: Allowed, told: impl Fn(Asked) + Send + Sync + 'static) -> io::Result<Self> {
        Self::with(Way {
            allowed,
            auth: String::new(),
            told: Box::new(told),
            room: Arc::new(Semaphore::new(MOST)),
            #[cfg(test)]
            local: false,
            #[cfg(test)]
            only: None,
        })
    }

    fn with(mut way: Way) -> io::Result<Self> {
        let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        l.set_nonblocking(true)?;
        let l = TcpListener::from_std(l)?;
        let secret = crate::secret();
        // Anything on this computer can reach the port, so the module proves who it is.
        way.auth = format!("Basic {}", BASE64_STANDARD.encode(format!("module:{secret}")));
        let port = l.local_addr()?.port();
        let url = format!("http://module:{secret}@127.0.0.1:{port}");
        let e = Self { url, port, way: Arc::new(way), tasks: Mutex::default() };
        e.serve(l);
        Ok(e)
    }

    /// Takes connections from another listener too, such as a local socket
    /// ([`witty_api::socket::Listener`]) or a pipe the sandbox made. They are held to the same hosts
    /// and the same secret, and share the same number of places.
    pub fn serve<L>(&self, mut l: L)
    where
        L: axum::serve::Listener,
        L::Io: AsyncRead + AsyncWrite,
    {
        let way = self.way.clone();
        let task = tokio::spawn(async move {
            // They end with this task, as a set of tasks does when it is dropped.
            let mut all = JoinSet::new();
            loop {
                while all.try_join_next().is_some() {}
                let place = way.room.clone().acquire_owned().await.expect("it is never closed");
                let (c, _) = l.accept().await;
                let way = way.clone();
                all.spawn(async move {
                    let _place = place;
                    drop(way.serve(c).await);
                });
            }
        });
        self.tasks.lock().expect("never held over a panic").push(task);
    }

    /// Its port on this computer. A sandbox that can't reach it is led here through a pipe or a
    /// socket ([`contained`](crate::contained)), which puts its own port in [`env`](Self::env).
    pub fn port(&self) -> u16 {
        self.port
    }

    /// What a module's environment needs to use it. The address holds a secret.
    pub fn env(&self) -> Vec<(String, String)> {
        ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"].map(|n| (n.to_owned(), self.url.clone())).into()
    }
}

/// A host and port, with `port` when it names none.
fn target(s: &str, port: Option<u16>) -> Option<(String, u16)> {
    let (host, rest) = match s.strip_prefix('[') {
        Some(s) => s.split_once(']')?,
        None => s.split_at(s.find(':').unwrap_or(s.len())),
    };
    let port = match rest.strip_prefix(':') {
        Some(p) => p.parse().ok()?,
        None if rest.is_empty() => port?,
        None => return None,
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b))).then_some((host, port))
}

impl Way {
    async fn serve(&self, mut c: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
        let mut b = Vec::with_capacity(1024);
        let read = async {
            loop {
                if let Some(end) = b.windows(4).position(|w| w == b"\r\n\r\n") {
                    return Ok(end);
                }
                if b.len() > HEAD || c.read_buf(&mut b).await? == 0 {
                    return Err(io::Error::from(io::ErrorKind::InvalidData));
                }
            }
        };
        let end = tokio::time::timeout(PATIENCE, read).await??;
        let body = b.split_off(end + 4);
        let Ok(head) = std::str::from_utf8(&b[..end]) else { return answer(&mut c, "400 Bad Request", "").await };
        let mut lines = head.split("\r\n");
        let first: Vec<&str> = lines.next().unwrap_or_default().split(' ').collect();
        let &[method, to, version] = first.as_slice() else { return answer(&mut c, "400 Bad Request", "").await };
        let headers: Vec<(&str, &str)> = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n, v.trim())).collect();
        let auth = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("proxy-authorization")).map_or("", |h| h.1);
        if !bool::from(auth.as_bytes().ct_eq(self.auth.as_bytes())) {
            let h = "Proxy-Authenticate: Basic realm=\"witty\"\r\n";
            return answer(&mut c, "407 Proxy Authentication Required", h).await;
        }

        let tunnel = method == "CONNECT";
        let plain = to.strip_prefix("http://").map(|r| r.split_at(r.find(['/', '?']).unwrap_or(r.len())));
        let (at, path) = if tunnel { (to, "") } else { plain.unwrap_or_default() };
        let Some((host, port)) = target(at, (!tunnel).then_some(80)) else { return answer(&mut c, "400 Bad Request", "").await };
        let reached = match tokio::time::timeout(PATIENCE, self.reach(&host, port)).await {
            Ok(r) => r,
            Err(_) => Err(("504 Gateway Timeout", None)),
        };
        let refused = reached.as_ref().err().and_then(|e| e.1.clone());
        (self.told)(Asked { host, port, refused });
        let mut s = match reached {
            Ok(s) => s,
            Err((status, _)) => return answer(&mut c, status, "").await,
        };
        if tunnel {
            c.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await?;
        } else {
            // One request for each connection: the next could be for another host.
            let slash = if path.starts_with('/') { "" } else { "/" };
            let mut out = format!("{method} {slash}{path} {version}\r\nHost: {at}\r\nConnection: close\r\n");
            for (n, v) in &headers {
                let l = n.to_ascii_lowercase();
                if !l.starts_with("proxy-") && !["host", "connection", "keep-alive", "upgrade", "te"].contains(&l.as_str()) {
                    out += &format!("{n}: {v}\r\n");
                }
            }
            s.write_all((out + "\r\n").as_bytes()).await?;
        }
        s.write_all(&body).await?;
        let (mut from_c, mut to_c) = split(c);
        let (mut from_s, mut to_s) = s.split();
        let up = async {
            drop(copy(&mut from_c, &mut to_s).await);
            drop(to_s.shutdown().await);
        };
        let down = async {
            drop(copy(&mut from_s, &mut to_c).await);
            drop(to_c.shutdown().await);
        };
        tokio::pin!(up);
        tokio::pin!(down);
        // The module may be done sending long before the server is. Once the server is done, it's over.
        tokio::select! {
            () = &mut up => down.await,
            () = &mut down => drop(tokio::time::timeout(LAST, up).await),
        }
        Ok(())
    }

    /// Whether a connection is one a test lets through to the test's own server.
    fn is_local_test(&self, _port: u16) -> bool {
        #[cfg(test)]
        return self.local && self.only.is_none_or(|p| p == _port);
        #[cfg(not(test))]
        false
    }

    /// Connects to a host, if it may be reached: to the very address that was checked.
    async fn reach(&self, host: &str, port: u16) -> Result<TcpStream, (&'static str, Option<String>)> {
        const NO: &str = "403 Forbidden";
        if !self.allowed.name(host) {
            return Err((NO, Some("witty.json doesn't list it for network".into())));
        }
        if matches!(self.allowed, Allowed::Internet) && !self.is_local_test(port) {
            let may = resolve_internet(host, port).await.map_err(|e| match e.kind() {
                io::ErrorKind::PermissionDenied => (NO, Some("it is at an address that is not on the internet".into())),
                _ => ("502 Bad Gateway", None),
            })?;
            return TcpStream::connect(may.as_slice()).await.map_err(|_| ("502 Bad Gateway", None));
        }
        let found: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await.map_err(|_| ("502 Bad Gateway", None))?.collect();
        let good = |a: &&SocketAddr| {
            #[cfg(test)]
            if self.local && self.only.is_none_or(|p| p == port) {
                return true;
            }
            self.allowed.address(a.ip())
        };
        let may: Vec<SocketAddr> = found.iter().filter(good).copied().collect();
        if may.is_empty() {
            return Err((NO, Some("it is at an address in this computer or the home network".into())));
        }
        TcpStream::connect(may.as_slice()).await.map_err(|_| ("502 Bad Gateway", None))
    }
}

async fn answer(c: &mut (impl AsyncWrite + Unpin), status: &str, headers: &str) -> io::Result<()> {
    c.write_all(format!("HTTP/1.1 {status}\r\n{headers}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
    c.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_api::socket;

    #[test]
    fn an_address_an_administrator_typed_allows_its_host_and_no_private_address_without_the_lan() {
        for (a, host) in [
            ("https://tv.example.com/stream?x=1", Some("tv.example.com")),
            ("http://Tv.Example.com.:8080", Some("tv.example.com")),
            ("http://192.168.1.5:80/a", Some("192.168.1.5")),
            ("https://[fd00::1]:443/", Some("fd00::1")),
            ("https://user@tv.example.com", None),
            ("ftp://tv.example.com", None),
            ("tv.example.com", None),
            ("https://", None),
            ("https://a b", None),
            ("https://tv.example.com#@evil.net", Some("tv.example.com")),
        ] {
            assert_eq!(host_of(a).as_deref(), host, "{a}");
        }
        let hosts = vec!["api.example.com".to_owned()];
        let typed = vec!["https://tv.example.com/x".to_owned(), "http://192.168.1.5:8080".into(), "nonsense".into()];
        let without = Allowed::for_module(&hosts, false, false, false, &typed);
        assert_eq!(without, Allowed::Hosts(vec!["api.example.com".into(), "tv.example.com".into(), "192.168.1.5".into()]));
        assert!(without.name("tv.example.com") && without.name("api.example.com") && without.name("192.168.1.5"));
        assert!(!without.name("evil.example.com") && !without.name("sub.tv.example.com"), "only the host that was typed");
        assert!(without.address("93.184.215.14".parse().unwrap()));
        for ip in ["192.168.1.5", "10.0.0.1", "fd00::1", "100.64.0.1"] {
            assert!(!without.address(ip.parse().unwrap()), "{ip}: a typed name can't be pointed into the home network");
        }
        let lan = Allowed::for_module(&hosts, false, true, false, &typed);
        assert!(lan.name("tv.example.com") && !lan.name("evil.example.com"));
        for ip in ["192.168.1.5", "10.0.0.1", "fd00::1", "93.184.215.14"] {
            assert!(lan.address(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["127.0.0.1", "::1", "169.254.169.254", "0.0.0.0", "224.0.0.1"] {
            assert!(!lan.address(ip.parse().unwrap()), "{ip}: never this computer or the link");
        }
        assert_eq!(Allowed::for_module(&hosts, true, false, false, &typed), Allowed::Any);
        assert_eq!(Allowed::for_module(&hosts, false, false, true, &typed), Allowed::Internet);
        assert_eq!(Allowed::for_module(&hosts, true, false, true, &typed), Allowed::Any, "any host is more");
        assert!(matches!(Allowed::for_module(&hosts, false, true, true, &typed), Allowed::Lan(_)), "the home network is more");
    }

    #[test]
    fn names_and_addresses() {
        let a = Allowed::Hosts(vec!["api.example.com".into(), "*.cdn.example.org".into()]);
        for h in ["api.example.com", "a.cdn.example.org", "a.b.cdn.example.org"] {
            assert!(a.name(h), "{h}");
        }
        for h in
            ["example.com", "x.api.example.com", "cdn.example.org", ".cdn.example.org", "evilcdn.example.org", "api.example.com.evil.net"]
        {
            assert!(!a.name(h), "{h}");
        }
        let home = ["192.168.1.2", "10.0.0.1", "172.16.0.1", "100.64.0.1", "fd00::1", "::ffff:10.0.0.1", "64:ff9b::a00:1", "2002:a00:1::"];
        let never = ["127.0.0.1", "::1", "0.0.0.0", "::", "169.254.169.254", "fe80::1", "224.0.0.1", "::ffff:127.0.0.1", "255.255.255.255"];
        for ip in ["93.184.215.14", "2606:2800:21f:cb07::1", "64:ff9b::5db8:d70e"] {
            assert!(a.address(ip.parse().unwrap()) && Allowed::Any.address(ip.parse().unwrap()), "{ip}");
        }
        for ip in home {
            assert!(!a.address(ip.parse().unwrap()), "{ip}");
        }
        for ip in never {
            assert!(!a.address(ip.parse().unwrap()) && !Allowed::Any.address(ip.parse().unwrap()), "{ip}");
        }
        assert!(Allowed::Any.address("192.168.1.2".parse().unwrap()));
        assert_eq!(target("A.example.com.:443", None), Some(("a.example.com".into(), 443)));
        assert_eq!(target("[::1]:80", None), Some(("::1".into(), 80)));
        for bad in ["a", ":80", "a:b", "a@b:80", "a:99999", "[::1"] {
            assert_eq!(target(bad, None), None, "{bad}");
        }
    }

    /// A server that answers with what it was sent.
    async fn echo() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut b = vec![0; 4096];
                    while let Ok(n @ 1..) = s.read(&mut b).await {
                        if s.write_all(&b[..n]).await.is_err() || b[..n].ends_with(b"end") {
                            break;
                        }
                    }
                });
            }
        });
        port
    }

    async fn say(e: &Egress, auth: bool, text: &str) -> String {
        talk(e, auth, text, TcpStream::connect((Ipv4Addr::LOCALHOST, e.port())).await.unwrap()).await
    }

    async fn talk(e: &Egress, auth: bool, text: &str, mut c: impl AsyncRead + AsyncWrite + Unpin) -> String {
        let secret = e.url["http://".len()..].split('@').next().unwrap();
        let auth = if auth { format!("Proxy-Authorization: Basic {}\r\n", BASE64_STANDARD.encode(secret)) } else { String::new() };
        c.write_all(text.replace("AUTH", &auth).as_bytes()).await.unwrap();
        let mut out = vec![];
        // A pipe ends with an error, and a socket with nothing.
        let all = async { while let Ok(1..) = c.read_buf(&mut out).await {} };
        let ended = tokio::time::timeout(LAST * 2, all).await.is_ok();
        let out = String::from_utf8(out).unwrap();
        assert!(ended, "it never ended: {out}");
        out
    }

    #[tokio::test]
    async fn only_the_module_gets_out_and_only_where_it_may() {
        let port = echo().await;
        let told = Arc::new(Mutex::new(vec![]));
        let (t, allowed) = (told.clone(), Allowed::Hosts(vec!["localhost".into()]));
        let e = Egress::with(Way {
            allowed: allowed.clone(),
            auth: String::new(),
            told: Box::new(move |a| t.lock().unwrap().push((a.host, a.refused.is_some()))),
            room: Arc::new(Semaphore::new(MOST)),
            local: true,
            only: None,
        })
        .unwrap();
        let connect = |host: &str| format!("CONNECT {host}:{port} HTTP/1.1\r\nAUTH\r\nhello end");
        assert!(say(&e, false, &connect("localhost")).await.starts_with("HTTP/1.1 407"));
        assert!(say(&e, true, &connect("other.example.com")).await.starts_with("HTTP/1.1 403"));
        assert!(say(&e, true, "GET / HTTP/1.1\r\nAUTH\r\n").await.starts_with("HTTP/1.1 400"));
        let a = say(&e, true, &connect("localhost")).await;
        assert!(a.starts_with("HTTP/1.1 200") && a.ends_with("\r\n\r\nhello end"), "{a}");
        let get = format!("POST http://localhost:{port}/a?b HTTP/1.1\r\nHost: evil\r\nAUTHConnection: keep-alive\r\nX-A: 1\r\n\r\nend");
        let a = say(&e, true, &get).await;
        let want = format!("POST /a?b HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\nX-A: 1\r\n\r\nend");
        assert_eq!(a, want);
        let want = [("other.example.com", true), ("localhost", false), ("localhost", false)].map(|(h, r)| (h.to_owned(), r));
        assert_eq!(*told.lock().unwrap(), want);

        // Through a local socket, as from a sandbox without a network, it is all the same.
        let d = tempfile::tempdir().unwrap();
        let at = socket::address(d.path(), "egress");
        e.serve(socket::Listener::bind(&at).unwrap());
        let a = talk(&e, true, &connect("localhost"), socket::connect(&at).await.unwrap()).await;
        assert!(a.starts_with("HTTP/1.1 200") && a.ends_with("\r\n\r\nhello end"), "{a}");
        let a = talk(&e, false, &connect("localhost"), socket::connect(&at).await.unwrap()).await;
        assert!(a.starts_with("HTTP/1.1 407"), "{a}");
        drop(e);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(socket::connect(&at).await.is_err(), "both ways in end with it");

        // A name that is allowed and leads to this computer.
        let e = Egress::start(allowed, |_| {}).unwrap();
        assert!(say(&e, true, &connect("localhost")).await.starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn the_internet_is_every_public_address_and_no_other() {
        let internet = Allowed::Internet;
        assert!(internet.name("anything.example.com") && internet.name("93.184.215.14") && internet.name("fd00::1"));
        for ip in [
            "93.184.215.14",
            "8.8.8.8",
            "198.51.101.1",
            "203.0.114.1",
            "192.0.3.1",
            "2001:db9::1",
            "2001:3::1",
            "2606:2800:21f:cb07::1",
            "64:ff9b::5db8:d70e",
            "100.63.255.255",
            "100.128.0.1",
        ] {
            assert!(internet.address(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            // private, loopback, link-local
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.2",
            "127.0.0.1",
            "127.1.2.3",
            "::1",
            "169.254.169.254",
            "fe80::1",
            // shared address space (CGNAT), 100.64.0.0/10
            "100.64.0.1",
            "100.127.255.255",
            // unique local, fc00::/7
            "fc00::1",
            "fd12:3456::1",
            // multicast, unspecified, broadcast
            "224.0.0.1",
            "239.255.255.250",
            "ff02::1",
            "0.0.0.0",
            "::",
            "255.255.255.255",
            // reserved, documentation and benchmark ranges
            "240.0.0.1",
            "192.0.2.1",
            "198.51.100.7",
            "203.0.113.9",
            "192.0.0.8",
            "198.18.0.1",
            "198.19.255.255",
            "2001:db8::1",
            "2001:2::1",
            // an IPv4 address written as IPv6, or inside one
            "::ffff:10.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:100.64.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
            "::ffff:192.168.0.1",
            "::ffff:169.254.169.254",
            "::ffff:0.0.0.0",
            "::ffff:224.0.0.1",
            "::ffff:203.0.113.9",
        ] {
            assert!(!internet.address(ip.parse().unwrap()), "{ip}");
            assert!(!is_internet(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_internet("::ffff:8.8.8.8".parse().unwrap()), "an IPv4 address written as IPv6 is judged as the IPv4");
    }

    #[tokio::test]
    async fn a_name_is_resolved_for_the_internet_only_if_every_address_of_it_is() {
        for host in ["localhost", "127.0.0.1", "::1", "10.1.2.3", "192.168.0.9", "169.254.169.254", "::ffff:127.0.0.1", "[::ffff:10.0.0.1]"]
        {
            let e = resolve_internet(host.trim_matches(['[', ']']), 80).await.expect_err(host);
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{host}");
        }
        let ok = resolve_internet("8.8.8.8", 443).await.unwrap();
        assert_eq!(ok, ["8.8.8.8:443".parse::<SocketAddr>().unwrap()]);
        assert!(resolve_internet("no-such-name.invalid", 80).await.is_err());
    }

    #[tokio::test]
    async fn the_internet_only_module_is_refused_every_private_address_at_every_connection() {
        let port = echo().await;
        let other = port.wrapping_add(1).max(1024);
        let told = Arc::new(Mutex::new(vec![]));
        let t = told.clone();
        // The echo server is on this computer, so this one port is let through to try a way out
        // that works: every other address is held to the rule.
        let e = Egress::with(Way {
            allowed: Allowed::Internet,
            auth: String::new(),
            told: Box::new(move |a| t.lock().unwrap().push((a.host, a.port, a.refused.is_some()))),
            room: Arc::new(Semaphore::new(MOST)),
            local: true,
            only: Some(port),
        })
        .unwrap();
        let connect = |host: &str, port: u16| format!("CONNECT {host}:{port} HTTP/1.1\r\nAUTH\r\nhello end");
        // The first connection goes through: any name is fine.
        let a = say(&e, true, &connect("localhost", port)).await;
        assert!(a.starts_with("HTTP/1.1 200") && a.ends_with("\r\n\r\nhello end"), "{a}");
        // What a redirect leads to is a new connection through the proxy, and is held to the rule.
        let mut refused = vec![];
        for host in [
            "127.0.0.1",
            "localhost",
            "10.0.0.1",
            "192.168.1.5",
            "172.16.0.9",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.251",
            "[::1]",
            "[fd00::1]",
            "[fc00::1]",
            "[fe80::1]",
            "[ff02::1]",
            "[::]",
            "[::ffff:10.0.0.1]",
        ] {
            let a = say(&e, true, &connect(host, other)).await;
            assert!(a.starts_with("HTTP/1.1 403"), "{host}: {a}");
            refused.push(host.trim_matches(['[', ']']).to_owned());
        }
        let plain = format!("GET http://localhost:{other}/a HTTP/1.1\r\nAUTH\r\n");
        assert!(say(&e, true, &plain).await.starts_with("HTTP/1.1 403"), "a plain request is held to it too");
        {
            let told = told.lock().unwrap();
            assert_eq!(told.len(), 1 + refused.len() + 1);
            assert!(!told[0].2, "the first connection was let through");
            assert!(told[1..].iter().all(|t| t.2), "every other was refused, and said so: {told:?}");
            assert_eq!(told[1..=refused.len()].iter().map(|t| t.0.clone()).collect::<Vec<_>>(), refused);
        }

        // Without the test's way in, a name that leads to this computer is refused as well.
        let e = Egress::start(Allowed::Internet, |_| {}).unwrap();
        assert!(say(&e, true, &connect("localhost", port)).await.starts_with("HTTP/1.1 403"));
        assert!(say(&e, true, &connect("127.0.0.1", port)).await.starts_with("HTTP/1.1 403"));
    }
}
