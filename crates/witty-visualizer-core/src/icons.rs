// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The controls' icons: SVG path data on a 24 x 24 field, filled with one colour.
//!
//! Those that WittyScreens' catalogue has too (`shuffle`, `heart`, `settings`, `close`, `plus`,
//! `check`, `warning`, `music`) have its names and shapes; the others are the visualizer's own.

use serde::Serialize;

/// One icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Icon {
    /// Its name.
    pub name: &'static str,
    /// Its outline, to be filled (non-zero winding).
    pub path: &'static str,
}

/// The visualizer itself: the button in a player that turns it on.
pub const VISUALIZER: Icon = Icon { name: "visualizer", path: "M4 11h3v9H4zM10.5 4h3v16h-3zM17 14h3v6h-3z" };
/// The effect before.
pub const PREVIOUS: Icon = Icon { name: "previous", path: "M15.41 7.41L14 6l-6 6 6 6 1.41-1.41L10.83 12z" };
/// The effect after.
pub const NEXT: Icon = Icon { name: "next", path: "M10 6L8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z" };
/// Opens a list.
pub const OPEN: Icon = Icon { name: "open", path: "M7.41 15.41L12 10.83l4.59 4.58L18 14l-6-6-6 6z" };
/// Random order.
pub const SHUFFLE: Icon = Icon {
    name: "shuffle",
    path: "M10.59 9.17L5.41 4 4 5.41l5.17 5.17zM14.5 4l2.04 2.04L4 18.59 5.41 20 17.96 7.46 20 9.5V4zm.33 9.41l-1.41 1.41 3.13 3.13L14.5 20H20v-5.5l-2.04 2.04z",
};
/// A favourite.
pub const HEART: Icon = Icon {
    name: "heart",
    path: "M12 21.35l-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54z",
};
/// Settings.
pub const SETTINGS: Icon = Icon {
    name: "settings",
    path: "M19.4 13a7.9 7.9 0 000-2l2.1-1.6-2-3.5-2.5 1a8 8 0 00-1.7-1L15 3H9l-.3 2.9a8 8 0 00-1.7 1l-2.5-1-2 3.5L4.6 11a7.9 7.9 0 000 2l-2.1 1.6 2 3.5 2.5-1a8 8 0 001.7 1L9 21h6l.3-2.9a8 8 0 001.7-1l2.5 1 2-3.5zM12 15.5a3.5 3.5 0 110-7 3.5 3.5 0 010 7z",
};
/// To the whole screen.
pub const FULL: Icon = Icon { name: "full-screen", path: "M7 14H5v5h5v-2H7zM5 10h2V7h3V5H5zm12 7h-3v2h5v-5h-2zM14 5v2h3v3h2V5z" };
/// Out of the whole screen.
pub const LEAVE_FULL: Icon =
    Icon { name: "leave-full-screen", path: "M5 16h3v3h2v-5H5zm3-8H5v2h5V5H8zm6 11h2v-3h3v-2h-5zm2-11V5h-2v5h5V8z" };
/// Turns the visualizer off.
pub const OFF: Icon = Icon {
    name: "off",
    path: "M13 3h-2v10h2zm4.83 2.17l-1.42 1.42A6.92 6.92 0 0119 12a7 7 0 11-11.41-5.42L6.17 5.17A8.93 8.93 0 003 12a9 9 0 0018 0c0-2.74-1.23-5.18-3.17-6.83z",
};
/// Closes a sheet.
pub const CLOSE: Icon =
    Icon { name: "close", path: "M19 6.41L17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z" };
/// Adds something.
pub const PLUS: Icon = Icon { name: "plus", path: "M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6z" };
/// Takes something away.
pub const REMOVE: Icon = Icon { name: "remove", path: "M6 19a2 2 0 002 2h8a2 2 0 002-2V7H6zM19 4h-3.5l-1-1h-5l-1 1H5v2h14z" };
/// The one in use.
pub const CHECK: Icon = Icon { name: "check", path: "M9 16.2l-3.5-3.5L4 14.2 9 19.2 20 8.2l-1.4-1.4z" };
/// A warning.
pub const WARNING: Icon = Icon { name: "warning", path: "M1 21h22L12 2zm12-3h-2v-2h2zm0-4h-2v-4h2z" };
/// Sound.
pub const MUSIC: Icon = Icon { name: "music", path: "M12 3v10.6A4 4 0 1014 17V7h4V3z" };

/// Every icon there is.
pub const ALL: [Icon; 16] =
    [VISUALIZER, PREVIOUS, NEXT, OPEN, SHUFFLE, HEART, SETTINGS, FULL, LEAVE_FULL, OFF, CLOSE, PLUS, REMOVE, CHECK, WARNING, MUSIC];
