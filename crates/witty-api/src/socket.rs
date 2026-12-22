// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Local sockets: Unix domain sockets, and named pipes on Windows. Only programs on this machine
//! can reach one, and a process needs no network permission to use it.

use std::io;

#[cfg(unix)]
pub use unix::{Listener, Stream, connect};
#[cfg(windows)]
pub use windows::{Listener, Stream, connect};

/// The address of a new socket called `name`, in a folder only this account can open. On Windows
/// the folder only makes the pipe's name unique.
pub fn address(folder: &std::path::Path, name: &str) -> String {
    if cfg!(windows) {
        let unique = folder.file_name().unwrap_or_default().to_string_lossy();
        format!(r"\\.\pipe\witty-{unique}-{name}")
    } else {
        folder.join(format!("{name}.sock")).to_string_lossy().into_owned()
    }
}

/// Longest address every system takes (macOS allows 104 bytes with the ending zero).
pub const MAX_ADDRESS: usize = 103;

fn check(address: &str) -> io::Result<()> {
    if address.len() > MAX_ADDRESS {
        let e = format!("the socket's address is {} bytes, and may be at most {MAX_ADDRESS}: {address}", address.len());
        return Err(io::Error::new(io::ErrorKind::InvalidInput, e));
    }
    Ok(())
}

#[cfg(unix)]
mod unix {
    use std::io;
    use tokio::net::{UnixListener, UnixStream};

    /// One connection.
    pub type Stream = UnixStream;

    /// Opens a connection.
    pub async fn connect(address: &str) -> io::Result<Stream> {
        UnixStream::connect(address).await
    }

    /// Takes connections.
    #[derive(Debug)]
    pub struct Listener(UnixListener);

    impl Listener {
        /// Starts to listen, in place of a socket left by a process that is gone.
        pub fn bind(address: &str) -> io::Result<Self> {
            super::check(address)?;
            match std::fs::remove_file(address) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => UnixListener::bind(address).map(Self),
            }
        }
    }

    impl axum::serve::Listener for Listener {
        type Io = Stream;
        type Addr = ();

        async fn accept(&mut self) -> (Stream, ()) {
            loop {
                match self.0.accept().await {
                    Ok((s, _)) => return (s, ()),
                    // Out of open files, most likely: wait for some to close.
                    Err(_) => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
                }
            }
        }

        fn local_addr(&self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{io, time::Duration};
    use tokio::{
        io::{AsyncRead, AsyncWrite, ReadBuf},
        net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions},
    };

    /// One connection.
    pub type Stream = NamedPipeClient;

    /// Opens a connection.
    pub async fn connect(address: &str) -> io::Result<Stream> {
        const BUSY: i32 = 231; // ERROR_PIPE_BUSY: every instance is taken, and another is coming
        for _ in 0..100 {
            match ClientOptions::new().open(address) {
                Err(e) if e.raw_os_error() == Some(BUSY) => tokio::time::sleep(Duration::from_millis(20)).await,
                other => return other,
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    type Make = dyn Fn(&ServerOptions, &str) -> io::Result<NamedPipeServer> + Send + Sync;

    /// Takes connections.
    pub struct Listener {
        address: String,
        next: NamedPipeServer,
        make: Box<Make>,
    }

    impl std::fmt::Debug for Listener {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Listener").field("address", &self.address).finish_non_exhaustive()
        }
    }

    impl Listener {
        /// Starts to listen. It fails when another process has the name already.
        pub fn bind(address: &str) -> io::Result<Self> {
            Self::bind_with(address, |o, a| o.create(a))
        }

        /// The same, with each instance of the pipe made by `make`: a sandbox says so who may open
        /// it.
        pub fn bind_with(
            address: &str,
            make: impl Fn(&ServerOptions, &str) -> io::Result<NamedPipeServer> + Send + Sync + 'static,
        ) -> io::Result<Self> {
            super::check(address)?;
            let next = make(ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true), address)?;
            Ok(Self { address: address.into(), next, make: Box::new(make) })
        }
    }

    /// The server's end of a connection.
    #[derive(Debug)]
    pub struct Accepted(NamedPipeServer);

    impl axum::serve::Listener for Listener {
        type Io = Accepted;
        type Addr = ();

        async fn accept(&mut self) -> (Accepted, ()) {
            loop {
                let connected = self.next.connect().await;
                match (self.make)(ServerOptions::new().reject_remote_clients(true), &self.address) {
                    Ok(next) => {
                        let taken = std::mem::replace(&mut self.next, next);
                        if connected.is_ok() {
                            return (Accepted(taken), ());
                        }
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        }

        fn local_addr(&self) -> io::Result<()> {
            Ok(())
        }
    }

    use std::{
        pin::Pin,
        task::{Context, Poll},
    };

    impl AsyncRead for Accepted {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
            match Pin::new(&mut self.0).poll_read(cx, buf) {
                // The other side closing its end is the end of the stream, not a failure.
                Poll::Ready(Err(e)) if e.kind() == io::ErrorKind::BrokenPipe => Poll::Ready(Ok(())),
                other => other,
            }
        }
    }

    impl AsyncWrite for Accepted {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
            Pin::new(&mut self.0).poll_write(cx, buf)
        }
        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_flush(cx)
        }
        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.0).poll_shutdown(cx)
        }
    }
}
