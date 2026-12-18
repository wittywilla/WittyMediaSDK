// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What every host needs of the rules: the limits, what an issue is, and the checks rendering
//! makes of what it is given. The validator itself ([`crate::validate_page`] and the rest) comes
//! with the `tools` feature.

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Limits on what is written, so that one edit can't make a page no small device can hold.
#[allow(missing_docs)] // each is named for what it bounds
pub mod limits {
    pub const PAGE_BYTES: usize = 256 << 10;
    /// The sections of one page, nested ones and every variant's included.
    pub const SECTIONS: usize = 200;
    /// A top-level section is at depth 1.
    pub const DEPTH: usize = 6;
    /// The sections directly inside one container, or at the top of a page.
    pub const CHILDREN: usize = 60;
    pub const VARIANTS: usize = 8;
    pub const NAV_ITEMS: usize = 40;
    /// The pages of one configuration.
    pub const PAGES: usize = 200;
    pub const ID: usize = 64;
    /// A rendered node's ID is a section's and an item's joined.
    pub const NODE_ID: usize = 128;
    pub const PERSONAL_BYTES: usize = 8 << 10;
    /// The largest document an app accepts.
    pub const DOCUMENT_BYTES: usize = 2 << 20;
    /// A module's screens file.
    pub const MODULE_BYTES: usize = 1 << 20;
}

/// How much an [`Issue`] matters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// It can't be saved.
    #[default]
    Error,
    /// It can, but probably isn't what was meant.
    Warning,
}

wire! {
    /// One thing wrong with something that was written.
    Issue {
        /// Where: /sections/2/props/cardStyle.
        path: String,
        /// How much it matters.
        severity: Severity,
        /// What is wrong.
        message: String,
        ;
        /// What to do about it.
        fix: String,
    }
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)?;
        if self.fix.is_empty() { Ok(()) } else { write!(f, " ({})", self.fix) }
    }
}

/// Whether any issue is an error.
pub fn has_errors(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.severity == Severity::Error)
}

/// Whether `s` can be a page's or section's ID.
pub fn valid_id(s: &str) -> bool {
    s.len() <= limits::ID
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

/// Whether `s` is a place in the app: a path beginning with exactly one slash.
pub fn valid_route(s: &str) -> bool {
    s.len() <= 600 && s.starts_with('/') && !s.starts_with("//") && !s.contains(['\\', '\0', '\r', '\n', '\t', ' '])
}

/// Whether `s` is an http or https address.
pub fn valid_url(s: &str) -> bool {
    let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"));
    s.len() <= 2000
        && !s.contains(['\0', '\r', '\n', '\t', ' '])
        && rest.is_some_and(|r| !r.is_empty() && !r.starts_with(['/', '?', '#', ':']))
}

/// Whether `s` is a colour a theme scope can set: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`.
pub fn valid_colour(s: &str) -> bool {
    static COLOUR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(#([0-9A-Fa-f]{3}|[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(,\s*(0|1|0?\.\d+)\s*)?\))$").expect("it is a pattern")
    });
    COLOUR.is_match(s)
}

pub(crate) fn valid_tv(s: &str) -> bool {
    matches!(s, "" | "full" | "view" | "desktopOnly")
}

/// "Did you mean …?" for the name nearest to `s`; "" when none is near.
pub fn suggest(s: &str, list: &[String]) -> String {
    let lower = s.to_lowercase();
    let distance = |c: &String| {
        let c = c.to_lowercase();
        let d = edit_distance(&lower, &c);
        if !lower.is_empty() && c.starts_with(&lower) { d.min(1) } else { d }
    };
    let best = list.iter().map(|c| (distance(c), c)).min_by_key(|(d, _)| *d);
    best.filter(|(d, _)| *d < 4 && *d <= (s.len() / 2).max(1)).map_or_else(String::new, |(_, c)| format!("Did you mean {c:?}?"))
}

pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().take(65).collect(), b.chars().take(65).collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (row[j + 1] + 1).min(row[j] + 1).min(diagonal + usize::from(x != y));
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}
