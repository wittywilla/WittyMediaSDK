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
pub mod files;
mod server;
mod sockets;

pub use context::{Cx, HostToken};
pub use server::{Module, boxed};
pub use sockets::{HostSockets, Message, Sender, Socket};
pub use witty_api::wire::{Boot, MAX_MESSAGE, Opened, env, headers};
pub use witty_api::{
    Problem, Timestamp,
    host::{self, HostClient, events},
    module, rt, socket,
};
/// The SDUI types, for what a page command builds beyond an Answer, its Action and its Nodes, so a
/// module needs only this crate.
pub use witty_screens as screens;
pub use witty_screens::{Action, Answer, Node};

/// What a module's routes are made of: the parts of `axum` they need.
pub mod web {
    pub use crate::body::{Json, Query};
    pub use axum::{
        Router,
        body::Body,
        extract::{Path, State, ws},
        http::{HeaderMap, StatusCode, header},
        response::{IntoResponse, Response},
        routing::{delete, get, patch, post, put},
    };
}

/// The module's data folder, which it has with the `data` capability.
pub fn data() -> Option<std::path::PathBuf> {
    std::env::var_os(env::DATA).filter(|v| !v.is_empty()).map(Into::into)
}
