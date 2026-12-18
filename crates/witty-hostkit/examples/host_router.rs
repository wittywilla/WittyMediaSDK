// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Links the generated Host API router, the way a server serves it, so what it adds to a release
//! binary can be measured against the `size` example:
//! `cargo build --release --example host_router --config 'profile.release.opt-level="s"' ...`.
//! Every operation answers that nothing does: what is measured is the router itself.

use std::sync::Arc;
use witty_api::{Problem, host};

struct Stub;

impl host::HostApi for Stub {
    type Ctx = String;
}

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let at = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:0".into());
    let served = rt.block_on(async {
        let l = tokio::net::TcpListener::bind(&at).await?;
        let guard = |op: &'static witty_api::Operation, p: &axum::http::request::Parts| match p.headers.get("authorization") {
            Some(v) => Ok(format!("{} {}", op.id, v.len())),
            None => Err(Problem::new(401, "WM2001", "Who is calling?", op.id)),
        };
        axum::serve(l, host::router(Arc::new(Stub), guard)).await
    });
    println!("{}", served.is_ok());
}
