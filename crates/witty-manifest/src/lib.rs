// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads `witty.json`, the one manifest of a module, and checks a whole module against it: the
//! schema first, then everything the manifest names (files, operations, processes, views and
//! capabilities).

mod check;
mod types;

pub use check::{CODES, CheckOptions, Checked, UiCheck, check, check_with, files, parse};
pub use check::{
    CODES, Checked, UiCheck, beside_name, beside_pattern, check, copyleft, files, is_library, is_refused, needs_vc_runtime, packed, parse,
    pe_imports, plain_name, refuse, vc_runtime,
};
pub use check::{CODES, Checked, UiCheck, beside_name, beside_pattern, check, files, parse, plain_name};
pub use types::*;

/// The manifest's name, at the root of a module and of its package.
pub const FILE: &str = "witty.json";
