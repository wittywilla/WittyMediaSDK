// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How much of each screen a television offers (`schemas/sdui/9/catalogue/tvLevels.json`). A remote
//! suits browsing, playing and games; editors with many fields, drag handles or typing do not, so
//! on a television those show a card that says to use a computer. This reads the table as types
//! and answers, for an address or a part of a screen, what a television may do there.

use crate::catalogue::catalogue;

/// How much of a screen or a part of one a television offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TvLevel {
    /// Everything works with a remote or a controller.
    #[default]
    Full,
    /// The values are shown, nothing can be changed.
    View,
    /// A card in its place says to change this on a computer.
    DesktopOnly,
}

wire! {
    /// One screen's level, found by its address.
    TvScreen {
        /// Its name.
        id: String,
        /// Its address as a pattern: `:name` is one part of an address, and a `*` at the end is the
        /// rest of it, or nothing.
        path: String,
        /// How much of it a television offers.
        level: TvLevel,
        /// What a card calls it.
        title: String,
        ;
        /// What `GET /api/sdui/tv-summary/{summary}` says is set now.
        summary: String,
    }
}

wire! {
    /// A part of a screen that is otherwise usable on a television, such as the theme maker in
    /// Appearance, found by its ID.
    TvPart {
        /// Its name: the area it is in, a dot, and what it is.
        id: String,
        /// How much of it a television offers.
        level: TvLevel,
        /// What a card calls it.
        title: String,
        ;
    }
}

wire! {
    /// The table of what a television offers.
    TvLevels {
        /// The levels, in order.
        levels: Vec<TvLevel>,
        /// The level of what the table doesn't name.
        default: TvLevel,
        /// What a television device says: the address and a QR code follow it.
        note: String,
        /// What a computer in TV mode says, with a button to leave TV mode.
        note_desktop: String,
        /// The screens that aren't full, by address; the first that fits wins, so a narrower
        /// address comes before a wider one.
        screens: Vec<TvScreen>,
        /// The parts of screens that aren't full.
        parts: Vec<TvPart>,
        ;
    }
}

/// The segments of an address, without the empty ones at its ends.
fn segments(path: &str) -> impl Iterator<Item = &str> {
    let path = path.trim_matches('/');
    (!path.is_empty()).then(|| path.split('/')).into_iter().flatten()
}

/// Whether an address fits a screen's pattern.
fn fits(pattern: &str, path: &str) -> bool {
    let mut want = segments(pattern).peekable();
    let mut have = segments(path);
    while let Some(w) = want.next() {
        if w == "*" && want.peek().is_none() {
            return true;
        }
        let Some(h) = have.next() else { return false };
        if w.starts_with(':') {
            if h.is_empty() {
                return false;
            }
        } else if w != h {
            return false;
        }
    }
    have.next().is_none()
}

impl TvLevels {
    /// The screen an address is: its query and fragment don't count. `None`: the table doesn't
    /// name it, so it is at the table's default level.
    pub fn screen_for(&self, path: &str) -> Option<&TvScreen> {
        let path = path.split(['?', '#']).next().unwrap_or_default();
        self.screens.iter().find(|s| fits(&s.path, path))
    }

    /// A screen by its name.
    pub fn screen(&self, id: &str) -> Option<&TvScreen> {
        self.screens.iter().find(|s| s.id == id)
    }

    /// How much of an address a television offers.
    pub fn level_of(&self, path: &str) -> TvLevel {
        self.screen_for(path).map_or(self.default, |s| s.level)
    }

    /// A part of a screen by its name.
    pub fn part(&self, id: &str) -> Option<&TvPart> {
        self.parts.iter().find(|p| p.id == id)
    }

    /// How much of a part a television offers: the table's default when it doesn't name it.
    pub fn part_level(&self, id: &str) -> TvLevel {
        self.part(id).map_or(self.default, |p| p.level)
    }

    /// The parts in an area: the ones whose name begins `area.`.
    pub fn parts_in<'a>(&'a self, area: &'a str) -> impl Iterator<Item = &'a TvPart> {
        self.parts.iter().filter(move |p| p.id.split_once('.').is_some_and(|(a, _)| a == area))
    }
}

/// The screen an address is, in the catalogue's table.
pub fn tv_screen_for(path: &str) -> Option<&'static TvScreen> {
    catalogue().tv_levels.screen_for(path)
}

/// How much of an address a television offers, in the catalogue's table.
pub fn tv_level_of(path: &str) -> TvLevel {
    catalogue().tv_levels.level_of(path)
}

/// How much of a part of a screen a television offers, in the catalogue's table.
pub fn tv_part_level(id: &str) -> TvLevel {
    catalogue().tv_levels.part_level(id)
}
