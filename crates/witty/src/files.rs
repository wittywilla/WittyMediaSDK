// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Writing files into a library's folder, with the capability `library.files.write`
//! (`putLibraryFile`): a file is sent as a stream with its length, so a large one never sits in
//! memory, and the host says no to one that is too big or won't fit before it takes any of it.
//!
//! ```no_run
//! # async fn run(cx: witty::Cx) -> Result<(), witty::Problem> {
//! use witty::files::{Written, write_from};
//! match write_from(cx.host_as_module(), "1042", "albums/one/track-01.flac", "/tmp/track-01.flac".as_ref()).await? {
//!     Written::Added(item) => println!("the host made {}", item.id),
//!     Written::Pending => println!("the host is still scanning it"),
//! }
//! # Ok(()) }
//! ```

use crate::{
    Problem,
    host::{HostClient, Item, LibraryFileWritten, PutLibraryFileParams, RatingValue},
};
use axum::body::{Body, Bytes};
use std::path::Path;
use tokio::io::AsyncReadExt;

/// What the host made of a file it was given.
#[derive(Debug, Clone, PartialEq)]
pub enum Written {
    /// The scan took 30 seconds or less: the item it made of the file.
    Added(Box<Item>),
    /// The scan takes longer: the event `library.item.added` follows when it is done.
    Pending,
}

fn read(a: LibraryFileWritten) -> Result<Written, Problem> {
    match (a.item, a.pending) {
        (Some(item), _) => Ok(Written::Added(Box::new(item))),
        (None, Some(true)) => Ok(Written::Pending),
        _ => Err(Problem::new(502, "WM3006", "The answer doesn't match the contract", "putLibraryFile gave neither an item nor pending")),
    }
}

/// Writes a new file from bytes in memory. `path` is the file's place in the library's folder, with
/// `/` between up to 8 names; the client writes it as the one segment the route takes.
pub async fn write(host: &HostClient, library: &str, path: &str, bytes: Vec<u8>) -> Result<Written, Problem> {
    let length = bytes.len() as u64;
    write_body(host, library, path, length, Body::from(bytes)).await
}

/// Writes a new file from a file on disk, streamed as it is read.
pub async fn write_from(host: &HostClient, library: &str, path: &str, file: &Path) -> Result<Written, Problem> {
    let (length, body) = open(file).await?;
    write_body(host, library, path, length, body).await
}

/// Writes a new file from a file on disk, with its content rating, which its item has from its first
/// moment: nobody whose limit it is over ever sees it.
pub async fn write_from_rated(host: &HostClient, library: &str, path: &str, file: &Path, rating: &RatingValue) -> Result<Written, Problem> {
    let (length, body) = open(file).await?;
    write_body_rated(host, library, path, length, body, rating).await
}

/// A file on disk as a body, with its length.
async fn open(file: &Path) -> Result<(u64, Body), Problem> {
    let unreadable = |e: std::io::Error| Problem::mismatch(format!("{}: {e}", file.display()));
    let f = tokio::fs::File::open(file).await.map_err(unreadable)?;
    let length = f.metadata().await.map_err(unreadable)?.len();
    let pieces = futures_util::stream::unfold(f, |mut f| async move {
        let mut buf = vec![0u8; 64 << 10];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });
    Ok((length, Body::from_stream(pieces)))
}

/// Writes a new file from any body of exactly `length` bytes. A body that is shorter or longer is
/// refused by the host, and what it wrote is taken away.
pub async fn write_body(host: &HostClient, library: &str, path: &str, length: u64, body: Body) -> Result<Written, Problem> {
    read(host.put_library_file(library, path, &PutLibraryFileParams::default(), length, body).await?)
}

/// Like [`write_body`], with the file's content rating (see [`write_from_rated`]).
pub async fn write_body_rated(
    host: &HostClient,
    library: &str,
    path: &str,
    length: u64,
    body: Body,
    rating: &RatingValue,
) -> Result<Written, Problem> {
    let q = PutLibraryFileParams { rating_system: Some(rating.system.clone()), rating: Some(rating.value.clone()) };
    read(host.put_library_file(library, path, &q, length, body).await?)
}
