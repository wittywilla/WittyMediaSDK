// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a file a person uploaded for one of the module's page commands, as a stream: what
//! `readUpload` answers, with its name and type read for the module.

use crate::{Problem, host::HostClient};
use axum::{
    body::{Body, Bytes, HttpBody},
    http::{HeaderMap, HeaderValue, header},
};
use percent_encoding::percent_decode_str;

/// The header that carries an upload's original name, sanitised and percent-encoded as UTF-8.
pub const NAME_HEADER: &str = "witty-upload-name";

/// An upload being read: its name, type and length, and its bytes as they come.
#[derive(Debug)]
pub struct Upload {
    /// The file's original name, sanitised by the host: no folders, no control characters.
    pub name: String,
    /// What the app said the file is, such as `video/mp4`.
    pub content_type: String,
    /// How many bytes come, when the host said.
    pub length: Option<u64>,
    body: Body,
}

impl Upload {
    /// The next piece of it, or `None` at the end.
    pub async fn next(&mut self) -> Option<Result<Bytes, Problem>> {
        loop {
            let frame = std::future::poll_fn(|cx| std::pin::Pin::new(&mut self.body).poll_frame(cx)).await?;
            match frame {
                Err(e) => return Some(Err(Problem::unreachable(format!("the upload stopped coming: {e}")))),
                Ok(f) => {
                    if let Ok(piece) = f.into_data() {
                        return Some(Ok(piece));
                    }
                }
            }
        }
    }

    /// Its bytes as a body, to pass on as they come.
    pub fn into_body(self) -> Body {
        self.body
    }

    fn of(a: axum::response::Response) -> Self {
        let text = |k: &str| a.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let name = percent_decode_str(&text(NAME_HEADER)).decode_utf8_lossy().into_owned();
        let content_type = text(header::CONTENT_TYPE.as_str());
        let length = text(header::CONTENT_LENGTH.as_str()).parse().ok();
        Self { name, content_type, length, body: a.into_body() }
    }
}

impl HostClient {
    /// Reads an upload the module's page command was given in `params.upload`, as it comes. Only
    /// that module may read it, until 10 minutes after the command answered and never more than an
    /// hour after the upload: anything else is 404 with WM4001.
    pub async fn upload(&self, id: &str) -> Result<Upload, Problem> {
        self.read_upload(id, HeaderMap::new()).await.map(Upload::of)
    }

    /// Reads part of an upload: from byte `from` to byte `to`, both counted in, or to the end.
    pub async fn upload_part(&self, id: &str, from: u64, to: Option<u64>) -> Result<Upload, Problem> {
        let range = format!("bytes={from}-{}", to.map_or(String::new(), |t| t.to_string()));
        let mut h = HeaderMap::new();
        h.insert(header::RANGE, HeaderValue::from_str(&range).map_err(|_| Problem::mismatch("the range can't be sent"))?);
        self.read_upload(id, h).await.map(Upload::of)
    }
}
