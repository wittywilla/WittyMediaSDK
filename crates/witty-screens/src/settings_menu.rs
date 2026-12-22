// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The settings menu every app draws (`schemas/sdui/9/catalogue/settingsMenu.json`): its groups and
//! the rows of each, in order. An app shows a row when every condition in `when` holds and it can
//! open the row: its own screen, named by `native`, or the server's page at `path`.

use crate::catalogue::catalogue;

wire! {
    /// The symbol of a row on each kind of app.
    MenuIcons {
        /// A Material Symbols name.
        android: String,
        /// An SF Symbols name.
        apple: String,
        /// The web's own icon.
        web: String,
        ;
    }
}

wire! {
    /// One row of the settings menu.
    MenuRow {
        /// Its name in code.
        id: String,
        /// The apps' word for it.
        key: String,
        /// Its English words.
        title: String,
        /// Its symbol on each kind of app.
        icon: MenuIcons,
        /// The colour of its icon's tile: a colour, or `danger`.
        tint: String,
        ;
        /// An app's own screen for it.
        native: String,
        /// The server's page for it, opened where an app has no screen of its own; also where a
        /// television's QR code leads.
        path: String,
        /// The page is a server-drawn page every app draws itself.
        sdui: bool,
        /// An app's own editor in the television table (`tvLevels` parts).
        part: String,
        /// Conditions that all must hold for it to show; one an app doesn't know keeps it out.
        when: Vec<String>,
        /// What it shows on its right: one of the menu's `values`.
        value: String,
        /// What a television shows on a row it can't change; else the page's in the television table.
        summary: String,
    }
}

wire! {
    /// One group of rows.
    MenuGroup {
        /// Its name in code.
        id: String,
        /// The apps' word for it.
        key: String,
        /// Its English words.
        title: String,
        /// Its rows, in order.
        rows: Vec<MenuRow>,
        ;
    }
}

wire! {
    /// The settings menu.
    SettingsMenu {
        /// What it is.
        note: String,
        /// The conditions a row may ask.
        conditions: Vec<String>,
        /// What a row may show on its right.
        values: Vec<String>,
        /// The groups, in order.
        groups: Vec<MenuGroup>,
        ;
    }
}

impl SettingsMenu {
    /// Every row of every group, in order.
    pub fn rows(&self) -> impl Iterator<Item = &MenuRow> {
        self.groups.iter().flat_map(|g| g.rows.iter())
    }

    /// A group by its name.
    pub fn group(&self, id: &str) -> Option<&MenuGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// A row by its name, and the group it is in.
    pub fn row(&self, id: &str) -> Option<(&MenuGroup, &MenuRow)> {
        self.groups.iter().find_map(|g| g.rows.iter().find(|r| r.id == id).map(|r| (g, r)))
    }
}

/// The settings menu of the catalogue.
pub fn settings_menu() -> &'static SettingsMenu {
    &catalogue().settings_menu
}
