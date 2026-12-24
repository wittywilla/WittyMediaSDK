// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What every host needs of the rules: the limits, what an issue is, and the checks rendering
//! makes of what it is given. The validator itself ([`crate::validate_page`] and the rest) comes
//! with the `tools` feature.

use crate::Personal;
use crate::catalogue::catalogue;
use crate::render::safe_id;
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
    /// Buttons in a page's title row.
    pub const TITLE_BUTTONS: usize = 4;
    /// The pages of one configuration.
    pub const PAGES: usize = 200;
    pub const ID: usize = 64;
    /// A rendered node's ID is a section's and an item's joined.
    pub const NODE_ID: usize = 128;
    pub const PERSONAL_BYTES: usize = 8 << 10;
    /// The most characters of a field with more than one line, such as a pasted playlist.
    pub const LONG_TEXT: usize = 256 << 10;
    /// The most characters of a field of one line, and of one with more when it says none.
    pub const TEXT: usize = 2000;
    /// The largest document an app accepts.
    pub const DOCUMENT_BYTES: usize = 2 << 20;
    /// A module's screens file.
    pub const MODULE_BYTES: usize = 1 << 20;
    /// The pages one module adds. A store lists them all ([`crate::SUMMARY_PAGES`]).
    pub const MODULE_PAGES: usize = 96;
    /// The commands one module adds.
    pub const MODULE_COMMANDS: usize = 256;
    /// The data sources one module adds.
    pub const MODULE_SOURCES: usize = 128;
    /// The worlds one module has, the entries of a world's menu, its themes, and a theme's values.
    pub const WORLDS: usize = 4;
    pub const WORLD_MENU: usize = 8;
    pub const WORLD_THEMES: usize = 16;
    pub const WORLD_VALUES: usize = 40;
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

/// Issues as they are found.
#[derive(Default)]
struct Issues(Vec<Issue>);

impl Issues {
    fn err(&mut self, path: impl Into<String>, fix: impl Into<String>, message: impl Into<String>) {
        self.0.push(Issue { path: path.into(), severity: Severity::Error, message: message.into(), fix: fix.into() });
    }

    fn choice(&mut self, path: impl Into<String>, what: &str, value: &str, allowed: &[String]) {
        if !value.is_empty() && !allowed.iter().any(|a| a == value) {
            let message = format!("{value:?} is not a choice for {what}; the choices are {}", allowed.join(", "));
            self.err(path, suggest(value, allowed), message);
        }
    }
}

/// Checks the spacing a profile chose for every page: empty, or one of the catalogue's densities.
pub fn validate_density(density: &str) -> Vec<Issue> {
    let mut v = Issues::default();
    v.choice("/density", "density", density, &catalogue().lists.densities);
    v.0
}

/// Checks what a profile sent about its own arrangement of a page.
pub fn validate_personal(p: &Personal) -> Vec<Issue> {
    let mut v = Issues::default();
    let safe = |id: &str| !id.is_empty() && id.len() <= limits::NODE_ID && (id.len() > 48 || safe_id(id) == id);
    for (field, list) in [("order", &p.order), ("hidden", &p.hidden), ("pinned", &p.pinned)] {
        let most = limits::CHILDREN * 2;
        if list.len() > most {
            v.err(format!("/{field}"), "", format!("{field} names at most {most} sections"));
        }
        for (i, id) in list.iter().enumerate().filter(|(_, id)| !safe(id)) {
            v.err(format!("/{field}/{i}"), "", format!("{id:?} is not a section's ID"));
        }
    }
    v.choice("/density", "density", &p.density, &catalogue().lists.densities);
    for (field, n) in [("cardSize", p.card_size.len()), ("defaultTab", p.default_tab.len()), ("view", p.view.len())] {
        if n > limits::CHILDREN {
            v.err(format!("/{field}"), "", "too many sections");
        }
    }
    for (id, _) in p.card_size.iter().filter(|(id, size)| !safe(id) || !catalogue().lists.card_sizes.contains(size)) {
        v.err(format!("/cardSize/{id}"), "", "a card size is s, m or l, for a section's ID");
    }
    for (id, _) in p.default_tab.iter().filter(|(id, tab)| !safe(id) || !safe(tab)) {
        v.err(format!("/defaultTab/{id}"), "", "a default tab is a tab's ID, for a Tabs section's ID");
    }
    if p.top.len() > limits::NAV_ITEMS {
        v.err("/top", "", format!("the top menu has at most {} libraries", limits::NAV_ITEMS));
    }
    for (i, id) in p.top.iter().enumerate().filter(|(_, id)| !safe(id)) {
        v.err(format!("/top/{i}"), "", format!("{id:?} is not a library's ID"));
    }
    if !matches!(p.overflow.as_str(), "" | "more" | "scroll") {
        v.err(
            "/overflow",
            "Choose more or scroll.",
            format!("{:?} is not a choice for overflow; the choices are more, scroll", p.overflow),
        );
    }
    for (id, _) in
        p.view.iter().filter(|(id, way)| !safe(id) || !matches!(way.as_str(), "grid" | "list" | "cards" | "cases" | "carts" | "spines"))
    {
        v.err(format!("/view/{id}"), "", "a view is grid, list, cards, cases, carts or spines, for a section's ID");
    }
    v.0
}
