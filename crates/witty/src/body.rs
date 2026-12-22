// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `Json` and `Query`, for a module's routes: what axum's own are, without the machinery that names
//! the field a mistake is in. A request that can't be read is refused with a [`Problem`], the same
//! shape every other refusal has.

use axum::{
    body::{Body, Bytes},
    extract::{FromRequest, FromRequestParts, Request},
    http::{HeaderValue, StatusCode, header::CONTENT_TYPE, request::Parts},
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use witty_api::Problem;

/// JSON, as a route's answer or its body.
///
/// As a body it wants `Content-Type: application/json`; as an answer it is `200` with JSON.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        match serde_json::to_vec(&self.0) {
            Ok(b) => (StatusCode::OK, [(CONTENT_TYPE, HeaderValue::from_static("application/json"))], Body::from(b)).into_response(),
            Err(e) => Problem::new(500, "WM3004", "Something went wrong", e.to_string()).into_response(),
        }
    }
}

fn is_json(parts: &Parts) -> bool {
    let Some(v) = parts.headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let essence = v.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    essence == "application/json" || (essence.starts_with("application/") && essence.ends_with("+json"))
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Json<T> {
    type Rejection = Problem;

    async fn from_request(req: Request, state: &S) -> Result<Self, Problem> {
        let (parts, body) = req.into_parts();
        if !is_json(&parts) {
            return Err(Problem::new(
                415,
                "WM3002",
                "The request doesn't match the contract",
                "the body must be JSON: send Content-Type: application/json",
            ));
        }
        let bytes = Bytes::from_request(Request::from_parts(parts, body), state)
            .await
            .map_err(|e| Problem::mismatch(format!("the body couldn't be read: {e}")))?;
        let v = serde_json::from_slice(&bytes).map_err(|e| Problem::mismatch(format!("the body isn't what this route takes: {e}")))?;
        Ok(Self(v))
    }
}

/// A request body of bytes, read piece by piece as it comes: for a route that says
/// `x-witty-body: stream`, whose body has no cap and may be far larger than memory, or one with
/// `x-witty-max-body` that is better not held whole. The host stops a capped body at its cap as it
/// reads, and the read then fails.
///
/// ```no_run
/// # use witty::{Problem, web::{BodyStream, Json}};
/// async fn put_clip(mut body: BodyStream) -> Result<Json<u64>, Problem> {
///     let mut bytes = 0;
///     while let Some(piece) = body.next().await {
///         bytes += piece?.len() as u64;
///     }
///     Ok(Json(bytes))
/// }
/// ```
#[derive(Debug)]
pub struct BodyStream(axum::body::BodyDataStream);

impl BodyStream {
    /// The next piece, or `None` at the end. A piece that can't be read, such as one past the
    /// route's cap or of a request the caller gave up on, is a [`Problem`].
    pub async fn next(&mut self) -> Option<Result<Bytes, Problem>> {
        use futures_util::StreamExt;
        let piece = self.0.next().await?;
        Some(piece.map_err(|e| Problem::mismatch(format!("the body couldn't be read: {e}"))))
    }
}

impl<S: Send + Sync> FromRequest<S> for BodyStream {
    type Rejection = Problem;

    async fn from_request(req: Request, _: &S) -> Result<Self, Problem> {
        Ok(Self(req.into_body().into_data_stream()))
    }
}

/// The query of the address, read into `T`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Query<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Problem> {
        let q = parts.uri.query().unwrap_or("");
        serde_urlencoded::from_str(q).map(Self).map_err(|e| Problem::mismatch(format!("the query isn't what this route takes: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::post};
    use tower::ServiceExt;

    #[derive(serde::Deserialize, Serialize)]
    struct Pair {
        a: u32,
    }

    async fn echo(Json(p): Json<Pair>) -> Json<Pair> {
        Json(p)
    }

    async fn q(Query(p): Query<Pair>) -> Json<u32> {
        Json(p.a)
    }

    async fn call(app: Router, uri: &str, ct: Option<&str>, body: &str) -> (u16, String) {
        let mut r = Request::builder().method("POST").uri(uri);
        if let Some(ct) = ct {
            r = r.header(CONTENT_TYPE, ct);
        }
        let res = app.oneshot(r.body(Body::from(body.to_owned())).unwrap()).await.unwrap();
        let status = res.status().as_u16();
        let b = axum::body::to_bytes(res.into_body(), 1 << 16).await.unwrap();
        (status, String::from_utf8(b.to_vec()).unwrap())
    }

    async fn count(mut b: BodyStream) -> Result<Json<(u64, u32)>, Problem> {
        let (mut bytes, mut pieces) = (0, 0);
        while let Some(p) = b.next().await {
            bytes += p?.len() as u64;
            pieces += 1;
        }
        Ok(Json((bytes, pieces)))
    }

    #[tokio::test]
    async fn a_body_comes_piece_by_piece() {
        use futures_util::stream;
        let app = Router::new().route("/", post(count));
        // 64 MiB in 1 MiB pieces, made as they are read and never held whole.
        static PIECE: [u8; 1 << 20] = [7; 1 << 20];
        let pieces = stream::iter((0..64).map(|_| Ok::<_, std::io::Error>(Bytes::from_static(&PIECE))));
        let r = Request::builder().method("POST").uri("/").body(Body::from_stream(pieces)).unwrap();
        let res = app.oneshot(r).await.unwrap();
        let b = axum::body::to_bytes(res.into_body(), 1 << 16).await.unwrap();
        let (bytes, pieces): (u64, u32) = serde_json::from_slice(&b).unwrap();
        assert_eq!(bytes, 64 << 20);
        assert!(pieces >= 64, "{pieces}");
    }

    #[tokio::test]
    async fn json_in_and_out() {
        let app = Router::new().route("/", post(echo)).route("/q", post(q));
        assert_eq!(call(app.clone(), "/", Some("application/json; charset=utf-8"), r#"{"a":3}"#).await, (200, r#"{"a":3}"#.into()));
        assert_eq!(call(app.clone(), "/", Some("application/json"), r#"{"a":"x"}"#).await.0, 400);
        assert_eq!(call(app.clone(), "/", None, r#"{"a":3}"#).await.0, 415);
        assert_eq!(call(app.clone(), "/q?a=7", None, "").await, (200, "7".into()));
        let (s, b) = call(app, "/q?a=x", None, "").await;
        assert_eq!(s, 400);
        assert!(b.contains("WM3002"), "{b}");
    }
}
