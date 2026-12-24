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
mod limits;
mod parental;
mod server;
mod sockets;
mod trace;

pub use context::{Cx, HostToken};
pub use limits::Limits;
pub use server::{Module, boxed};
pub use sockets::{HostSockets, Message, Sender, Socket};
pub use witty_api::wire::{Boot, MAX_MESSAGE, Opened, env, headers};
pub use witty_api::{
    Problem, Timestamp, Upload,
    host::{self, HostClient, events},
    module, rt,
    rt::Failure,
    socket,
};
/// The SDUI types, for what a page command builds beyond an Answer, its Action and its Nodes, so a
/// module needs only this crate.
pub use witty_screens as screens;
pub use witty_screens::{Action, Answer, Node};

/// What a module's routes are made of: the parts of `axum` they need.
pub mod web {
    pub use crate::body::{BodyStream, Json, Query};
    pub use axum::{
        Router,
        body::{Body, Bytes},
        extract::{DefaultBodyLimit, Path, State, ws},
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

/// The log topics that are on.
static TOPICS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub(crate) fn set_topics(on: Vec<String>) {
    *TOPICS.write().unwrap_or_else(std::sync::PoisonError::into_inner) = on;
}

/// Whether an administrator has turned one of the manifest's `declares.logTopics` on. The host says it
/// when the process starts and each time it changes. Ask it before work that is only for the log.
pub fn logs(topic: &str) -> bool {
    TOPICS.read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|t| t == topic)
}

/// Writes a line of the module's log, as an administrator reads it: `level` is error, warn, info or debug,
/// and `topic` one of the manifest's `declares.logTopics`, or empty. A line with a topic that is off isn't
/// written, unless it is an error or a warning. It is one JSON object on standard error, so a program that
/// logs in another way only has to do the same, with `topic` beside `message`.
pub fn log(level: &str, topic: &str, message: impl std::fmt::Display) {
    if !topic.is_empty() && !matches!(level, "error" | "warn") && !logs(topic) {
        return;
    }
    let mut line = serde_json::json!({"level": level, "message": message.to_string()});
    if !topic.is_empty() {
        line["topic"] = topic.into();
    }
    eprintln!("{line}");
}

/// The module's data folder, which it has with the `data` capability.
pub fn data() -> Option<std::path::PathBuf> {
    std::env::var_os(env::DATA).filter(|v| !v.is_empty()).map(Into::into)
}

/// The module's cache folder, which it has with the `data` capability: for files it can make
/// again, such as unpacked pages. It is never in a backup, it goes when the module is removed, and
/// the host may empty it whenever the module isn't running. Keep it small: nothing trims it while
/// the module runs.
pub fn cache() -> Option<std::path::PathBuf> {
    std::env::var_os(env::CACHE).filter(|v| !v.is_empty()).map(Into::into)
}

/// What a helper process (`helper: true` in `witty.json`) loads: the module's bundled native files
/// and the library an administrator supplied. Only a helper gets these; the module's other
/// programs reach a helper over a socket between its processes, and never load native code.
pub mod bundled {
    use super::env;
    use std::path::PathBuf;

    /// A file of the package's `bundled/<platform>/`, by its name, such as `libexample.so.2`:
    /// its absolute path, to load. `None` outside a helper, for a name with a path separator or
    /// that is `.` or `..`, and for a file that isn't there. It never looks anywhere else.
    pub fn path(name: &str) -> Option<PathBuf> {
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.contains('\0') {
            return None;
        }
        let dir = PathBuf::from(std::env::var_os(env::BUNDLED).filter(|v| !v.is_empty())?);
        let file = dir.join(name);
        file.is_file().then_some(file)
    }

    /// The one library file an administrator supplied, for a helper granted
    /// `native.userLibrary`: an absolute path the host checked when it started the process.
    pub fn user_library() -> Option<PathBuf> {
        std::env::var_os(env::USER_LIBRARY).filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn names_with_a_path_are_refused_before_anything_is_read() {
            for bad in ["", ".", "..", "../x.so", "a/b.so", "a\\b.dll", "/etc/x.so"] {
                assert_eq!(super::path(bad), None, "{bad:?}");
            }
        }
    }
}
