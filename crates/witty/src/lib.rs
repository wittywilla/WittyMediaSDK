// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The SDK for WittyMediaServer modules.
//!
//! A module says what it answers, and runs:
//!
//! ```no_run
//! use witty::{Cx, Module, Problem, events, module::{Event, JobRun}, web::{Json, Router, get}};
//!
//! async fn hello(cx: Cx) -> Result<Json<String>, Problem> {
//!     let name = cx.person().map_or("you", |p| &p.name);
//!     Ok(Json(format!("Hello, {name}")))
//! }
//!
//! async fn tidy(cx: Cx, run: JobRun) -> Result<(), Problem> {
//!     cx.progress(&run, 0.5, "Halfway").await
//! }
//!
//! async fn forget(cx: Cx, event: Event) -> Result<(), Problem> {
//!     Ok(())
//! }
//!
//! #[tokio::main]
//! async fn main() -> std::process::ExitCode {
//!     Module::new()
//!         .routes(Router::new().route("/hello", get(hello)))
//!         .job("tidy", tidy)
//!         .event(events::USER_DELETED, forget)
//!         .run()
//!         .await
//! }
//! ```
//!
//! Every handler gets a [`Cx`]: who asked, and the host to ask in return. [`Cx::host`] acts for
//! that person and sees what they may see; [`Cx::host_as_module`] acts for the module itself.

mod context;
mod server;
mod sockets;

pub use context::{Cx, HostToken};
pub use server::{Module, boxed};
pub use sockets::{HostSockets, MAX_MESSAGE, Message, Opened, Sender, Socket};
pub use witty_api::{
    Problem, Timestamp,
    host::{self, HostClient, events},
    module, rt, socket,
};

/// What a module's routes are made of: the parts of `axum` they need.
pub mod web {
    pub use axum::{
        Json, Router,
        body::Body,
        extract::{Path, Query, State, ws},
        http::{HeaderMap, StatusCode, header},
        response::{IntoResponse, Response},
        routing::{delete, get, patch, post, put},
    };
}

/// The environment a host starts a process with.
pub mod env {
    /// The address of the Host API's socket.
    pub const HOST_SOCKET: &str = "WITTY_HOST_SOCKET";
    /// The address this process must listen on.
    pub const MODULE_SOCKET: &str = "WITTY_MODULE_SOCKET";
    /// Which of the manifest's processes it is.
    pub const PROCESS: &str = "WITTY_PROCESS";
    /// The module's data folder, with the `data` capability.
    pub const DATA: &str = "WITTY_DATA";
    /// The module's native folder, with the `native.run` capability: the only folder whose files
    /// may be run or loaded.
    pub const NATIVE: &str = "WITTY_NATIVE";
}

/// The headers of a host's calls.
pub mod headers {
    /// Who asked, as base64url JSON: a [`RequestContext`](crate::module::RequestContext).
    pub const CONTEXT: &str = "witty-context";
    /// The token for host calls made while answering.
    pub const TOKEN: &str = "witty-token";
    /// On the opening of a socket: which route, and what stands in its path and query, as
    /// base64url JSON ([`Opened`](crate::Opened)).
    pub const SOCKET: &str = "witty-socket";
}

/// The line of JSON a host writes to a process's standard input when it starts it. The input then
/// stays open: when it closes, the host is gone, and the process stops.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Boot {
    /// The process token for the Host API.
    pub token: String,
    /// When it runs out.
    pub expires: Timestamp,
    /// What the host's own calls carry, so nobody else's are answered.
    pub secret: String,
}

/// The module's data folder, which it has with the `data` capability.
pub fn data() -> Option<std::path::PathBuf> {
    std::env::var_os(env::DATA).filter(|v| !v.is_empty()).map(Into::into)
}
