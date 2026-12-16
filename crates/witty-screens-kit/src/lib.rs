// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The tools for making WittyMediaServer screens: what `witty screens` runs and WittyStudio
//! shows, and what a module's own tests can call.
//!
//! ```
//! # let dir = tempfile::tempdir().unwrap();
//! # let dir = dir.path();
//! let problems = witty_screens_kit::check(dir, "screens.json"); // would a server take it?
//! let problems = witty_screens_kit::lint(dir, "screens.json"); // is it good on every device?
//! ```
//!
//! Pages are rendered and laid out by `witty-screens`, the library servers and apps use, so what
//! these tools say about a page is what happens to it.

pub mod cli;
pub mod codes;
pub mod conform;
pub mod draw;
pub mod editor;
mod file;
pub mod generate;
mod lint;
mod reference;
pub mod svg;
pub mod text;

pub use codes::CODES;
pub use file::{Content, File, open, read};
pub use lint::{WEIGHT, Weight, lint, lint_file, picture_bytes, unreachable};

use std::path::Path;
use witty_diag::Diagnostic;

/// What is wrong with an SDUI file: whether a server would take it.
pub fn check(dir: &Path, path: &str) -> Vec<Diagnostic> {
    open(dir, path).1
}
