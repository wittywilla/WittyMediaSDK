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
//! A page command answers with an [`Answer`], which says what the app shows next:
//! `Module::new().command("save", |_, _| async { Ok(Answer::refresh().with_message("Saved", "success")) })`.
//!
//! Every handler gets a [`Cx`]: who asked, and the host to ask in return. [`Cx::host`] acts for
//! that person and sees what they may see; [`Cx::host_as_module`] acts for the module itself.

mod body;
mod context;
mod server;
mod sockets;

pub use context::{Cx, HostToken};
pub use server::{Module, boxed};
pub use sockets::{HostSockets, Message, Sender, Socket};
pub use witty_api::wire::{Boot, MAX_MESSAGE, Opened, env, headers};
pub use witty_api::{
    Problem, Timestamp, Upload,
    host::{self, HostClient, events},
    module, rt, socket,
};
pub use witty_screens::Answer;

/// What a module's routes are made of: the parts of `axum` they need.
pub mod web {
    pub use crate::body::{BodyStream, Json, Query};
    pub use axum::{
        Router,
        body::{Body, Bytes},
        extract::{Path, State, ws},
        http::{HeaderMap, StatusCode, header},
        response::{IntoResponse, Response},
        routing::{delete, get, patch, post, put},
    };
}

/// The module's id, as its manifest says: what the host gives in `WITTY_MODULE`. Empty when the
/// program wasn't started by a host.
pub fn module_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| std::env::var(env::MODULE).unwrap_or_default())
}

/// Where the server serves the module's own routes: `/api/v2/modules/<id>`, with no `/` at the end.
/// A route `/hello` of the routes document is `{routes_base()}/hello` to an app or a view.
pub fn routes_base() -> String {
    format!("/api/v2/modules/{}", module_id())
}

/// The module's data folder, which it has with the `data` capability.
pub fn data() -> Option<std::path::PathBuf> {
    std::env::var_os(env::DATA).filter(|v| !v.is_empty()).map(Into::into)
}
