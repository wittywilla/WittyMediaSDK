// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The bridge to the way out. A program finds its proxy at a port of this computer, and in an
//! AppContainer, or a network namespace of its own on Linux, it reaches no port of the host's. It
//! does reach the ports of programs in the same sandbox, so the host starts a bridge beside it, which passes each connection on to the
//! proxy's pipe or socket. The bridge is in the same sandbox and knows no secret, so it can do nothing the
//! program can't. It isn't safe from the program either, so what it uses counts as the program's.

use std::{
    io::{self, Write},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy, split},
    net::{TcpListener, TcpStream},
    sync::{Notify, Semaphore},
};

/// What the line that says the port starts with.
const SAYS: &str = "witty-bridge ";

/// How long a connection whose program has said all it will is kept with nothing coming back. It
/// takes one of the way out's places until then, and most programs that say no more are gone.
const QUIET: Duration = Duration::from_secs(10);

/// How many connections it passes on at once: as many as the way out takes. More wait their turn
/// before they are accepted, and cost nothing here.
const MOST: usize = 64;

/// Runs the bridge to the pipe (or, but for Windows, the socket) at `address`, for as long as this process runs. The first line it
/// writes to its standard output says its port: [`bridge_port`] reads it.
pub fn bridge(address: &str) -> io::Result<()> {
    let all = tokio::task::LocalSet::new();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    all.block_on(&runtime, async {
        let l = TcpListener::bind("127.0.0.1:0").await?;
        let mut out = io::stdout();
        writeln!(out, "{SAYS}{}", l.local_addr()?.port())?;
        out.flush()?;
        let places = Arc::new(Semaphore::new(MOST));
        loop {
            let place = places.clone().acquire_owned().await.map_err(io::Error::other)?;
            match l.accept().await {
                Ok((c, _)) => {
                    let address = address.to_owned();
                    tokio::task::spawn_local(async move {
                        let _ = pass(c, &address).await;
                        drop(place);
                    });
                }
                // Out of handles, most likely: wait for some to close.
                Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    })
}

/// The port of a bridge, when this is the line that says it.
pub fn bridge_port(line: &str) -> Option<u16> {
    line.trim().strip_prefix(SAYS)?.parse().ok()
}

#[cfg(unix)]
async fn open(address: &str) -> io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(address).await
}

#[cfg(windows)]
async fn open(address: &str) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const BUSY: i32 = 231; // ERROR_PIPE_BUSY: every instance is taken, and another is coming
    for _ in 0..500 {
        match ClientOptions::new().open(address) {
            Err(e) if e.raw_os_error() == Some(BUSY) => tokio::time::sleep(Duration::from_millis(20)).await,
            other => return other,
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

async fn pass(program: TcpStream, address: &str) -> io::Result<()> {
    let (mut from_proxy, mut to_proxy) = split(open(address).await?);
    let (mut from_program, mut to_program) = program.into_split();
    // A pipe can't say that nothing more comes. So once the program has said that, what comes back
    // is passed on until the proxy closes the pipe, or nothing has come for a while.
    let said_all = Notify::new();
    let there = async {
        let r = copy(&mut from_program, &mut to_proxy).await;
        said_all.notify_one();
        r
    };
    let back = async {
        let (mut b, mut last) = (vec![0; 16 << 10], false);
        loop {
            tokio::select! {
                n = from_proxy.read(&mut b) => match n? {
                    0 => break,
                    n => to_program.write_all(&b[..n]).await?,
                },
                () = said_all.notified(), if !last => last = true,
                () = tokio::time::sleep(QUIET), if last => break,
            }
        }
        to_program.shutdown().await
    };
    tokio::pin!(there, back);
    tokio::select! {
        r = &mut back => r,
        r = &mut there => {
            r?;
            back.await
        }
    }
}
