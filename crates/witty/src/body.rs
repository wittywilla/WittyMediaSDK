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
