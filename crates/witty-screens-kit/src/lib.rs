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
pub mod frames;
pub mod generate;
mod lint;
mod reference;
pub mod svg;
pub mod text;

pub use codes::CODES;
pub use file::{Content, Declared, File, declared, open, read};
pub use lint::{WEIGHT, Weight, lint, lint_file, picture_bytes, unreachable};

use std::path::Path;
use witty_diag::Diagnostic;

/// What is wrong with an SDUI file: whether a server would take it.
pub fn check(dir: &Path, path: &str) -> Vec<Diagnostic> {
    open(dir, path).1
}

/// What the editor and `witty screens draw` measure text with: the apps' own letters, or with the
/// `text` feature off, an estimate.
#[cfg(feature = "text")]
pub type Measure = witty_screens_text::Text;
/// What the editor and `witty screens draw` measure text with: the apps' own letters, or with the
/// `text` feature off, an estimate.
#[cfg(not(feature = "text"))]
pub type Measure = witty_screens::scene::RoughMeasure;

/// The lines a text is painted as, at most `lines`, the last ending in an ellipsis when it was cut.
#[cfg(feature = "text")]
pub(crate) fn shown(m: &mut Measure, text: &str, style: &witty_screens::scene::TextStyle, width: f32, lines: u32) -> Vec<String> {
    m.layout(text, style, width, lines).lines().map(str::to_owned).collect()
}

/// The lines a text is painted as, at most `lines`, the last ending in an ellipsis when it was cut.
#[cfg(not(feature = "text"))]
pub(crate) fn shown(_: &mut Measure, text: &str, style: &witty_screens::scene::TextStyle, width: f32, lines: u32) -> Vec<String> {
    use witty_screens::scene::RoughMeasure;
    let mut all: Vec<String> = Vec::new();
    RoughMeasure::lines(text, style, width + 0.5, |l, _| all.push(l.to_owned()));
    let more = all.len() > lines as usize;
    all.truncate(lines.max(1) as usize);
    if let Some(last) = all.last_mut().filter(|l| more || RoughMeasure::width(l, style) > width + 1.0) {
        while !last.is_empty() && RoughMeasure::width(last, style) + style.size * 0.9 > width {
            last.pop();
        }
        *last = format!("{}…", last.trim_end());
    }
    all
}
