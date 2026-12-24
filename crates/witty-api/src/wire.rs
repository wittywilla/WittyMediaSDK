// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a host and a module's process agree on outside the two APIs: the environment a process
//! starts with, the headers of a host's calls, the line a host writes to its standard input, and
//! what is said when a socket opens. Both sides read it here, so a host doesn't link a module's
//! runtime to read it.

use crate::Timestamp;
use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The environment a host starts a process with.
pub mod env {
    /// The address of the Host API's socket.
    pub const HOST_SOCKET: &str = "WITTY_HOST_SOCKET";
    /// The address this process must listen on.
    pub const MODULE_SOCKET: &str = "WITTY_MODULE_SOCKET";
    /// Which of the manifest's processes it is.
    pub const PROCESS: &str = "WITTY_PROCESS";
    /// The module's id, as its manifest says.
    pub const MODULE: &str = "WITTY_MODULE";
    /// The module's data folder, with the `data` capability.
    pub const DATA: &str = "WITTY_DATA";
    /// The module's cache folder, with the `data` capability: for files it can make again. It is
    /// never in a backup, and the host may empty it whenever the module isn't running.
    pub const CACHE: &str = "WITTY_CACHE";
    /// The module's native folder, with the `native.run` capability: the only folder whose files
    /// may be run or loaded.
    pub const NATIVE: &str = "WITTY_NATIVE";
    /// For a helper process (`helper: true`) only: the package's folder of bundled native files
    /// for this platform, `bundled/<os>-<arch>/`. On Linux it is also all of `LD_LIBRARY_PATH`.
    pub const BUNDLED: &str = "WITTY_BUNDLED";
    /// For a helper process with `native.userLibrary` only: the absolute path of the one library
    /// file an administrator supplied, when it is there.
    pub const USER_LIBRARY: &str = "WITTY_USER_LIBRARY";
}

/// The headers of a host's calls.
pub mod headers {
    /// Who asked, as base64url JSON: a [`RequestContext`](crate::module::RequestContext).
    pub const CONTEXT: &str = "witty-context";
    /// The token for host calls made while answering.
    pub const TOKEN: &str = "witty-token";
    /// On the opening of a socket: which route, and what stands in its path and query, as
    /// base64url JSON ([`Opened`](crate::wire::Opened)).
    pub const SOCKET: &str = "witty-socket";
}

/// The line of JSON a host writes to a process's standard input when it starts it. The input then
/// stays open: on lines of their own come later tokens ([`Token`](crate::host::Token)), before the last one runs out or
/// once the computer woke, and when it closes, the host is gone, and the process stops.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Boot {
    /// The process token for the Host API.
    pub token: String,
    /// When it runs out.
    pub expires: Timestamp,
    /// What the host's own calls carry, so nobody else's are answered.
    pub secret: String,
    /// The log topics that are on (`declares.logTopics`); `setLogTopics` says when that changes.
    #[serde(default, rename = "logTopics", skip_serializing_if = "Vec::is_empty")]
    pub log_topics: Vec<String>,
}

/// The most one message may hold, in bytes. A host holds it to the same.
pub const MAX_MESSAGE: usize = 1 << 20;

/// What a host says about the route a socket was opened for, in the header
/// [`headers::SOCKET`], as base64url JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// The route's `operationId`.
    pub operation: String,
    /// What stands in the route's path, by name.
    #[serde(default)]
    pub path: BTreeMap<String, String>,
    /// The query the view gave, by name.
    #[serde(default)]
    pub query: BTreeMap<String, String>,
}

impl Opened {
    /// The text of the header.
    pub fn header(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).expect("it is JSON"))
    }

    /// Reads the text of the header.
    pub fn parse(v: &str) -> Option<Self> {
        serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(v).ok()?).ok()
    }
}
