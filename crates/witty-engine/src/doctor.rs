// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checks that this computer can make modules.

use crate::build::PLATFORMS;
use serde::Serialize;
use std::process::Command;

/// One thing that was looked at.
#[derive(Debug, Serialize)]
pub struct Finding {
    /// What.
    pub what: String,
    /// Whether it is fine.
    pub ok: bool,
    /// Nothing works without it.
    pub needed: bool,
    /// What was found, or what to do.
    pub detail: String,
}

fn version(program: &str) -> Option<String> {
    let o = Command::new(program).arg("--version").output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or_default().to_owned())
}

/// Looks at everything.
pub async fn doctor() -> Vec<Finding> {
    let tool = |program: &str, needed, fix: &str| {
        let v = version(program);
        Finding { what: program.into(), ok: v.is_some(), needed, detail: v.unwrap_or_else(|| fix.into()) }
    };
    let mut out = vec![
        tool("cargo", true, "Install Rust from https://rustup.rs"),
        tool("rustup", false, "Install it from https://rustup.rs to build for other platforms"),
        tool("git", false, "Install git to fetch the SDK"),
        sockets().await,
    ];
    let installed = Command::new("rustup").args(["target", "list", "--installed"]).output().map(|o| o.stdout).unwrap_or_default();
    let installed = String::from_utf8_lossy(&installed).into_owned();
    for p in PLATFORMS {
        let ok = installed.lines().any(|l| l == p.target);
        let detail = if ok { p.target.into() } else { format!("rustup target add {}", p.target) };
        out.push(Finding { what: format!("build for {p}"), ok, needed: false, detail });
    }
    out
}

async fn sockets() -> Finding {
    let what = "local sockets".to_owned();
    let tried = async {
        let dir = tempfile::tempdir()?;
        let at = witty_api::socket::address(std::path::Path::new(&dir.path()), "d");
        let l = witty_api::socket::Listener::bind(&at)?;
        tokio::spawn(async move { axum::serve(l, axum::Router::new()).await });
        witty_api::socket::connect(&at).await.map(drop)
    };
    match tried.await {
        Ok(()) => Finding { what, ok: true, needed: true, detail: "they work".into() },
        Err(e) => Finding { what, ok: false, needed: true, detail: e.to_string() },
    }
}
