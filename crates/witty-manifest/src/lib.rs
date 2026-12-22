// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads `witty.json`, the one manifest of a module, and checks a whole module against it: the
//! schema first, then everything the manifest names (files, operations, processes, views and
//! capabilities).

mod check;
pub mod release;
mod types;

pub use check::{
    CODES, CheckOptions, Checked, MOST_TEMPLATE_NAMES, UiCheck, address_template, beside_name, beside_pattern, check, check_with, copyleft,
    files, is_library, is_refused, lacks_vc_runtime, needs_vc_runtime, packed, parse, pe_imports, picture_origin, picture_origins,
    plain_name, refuse, vc_runtime,
};
pub use types::*;

pub mod parental;

/// The manifest's name, at the root of a module and of its package.
pub const FILE: &str = "witty.json";

/// What a person's limits call the kind of an item, one of a server's own: `video` or `music`. `None` for a
/// kind the server doesn't have, such as one a module declares.
pub fn media_group(kind: &str) -> Option<&'static str> {
    match kind {
        "movie" | "show" | "season" | "episode" | "video" | "extra" => Some("video"),
        "artist" | "album" | "track" => Some("music"),
        _ => None,
    }
}
