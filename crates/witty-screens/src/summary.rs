// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a store shows about a module's screens before anything is installed. It goes into the
//! catalogue for every version of every module, so it is small and cut to fixed limits.

use std::collections::BTreeSet;

use crate::ModuleUi;

/// The most pages a summary lists: all a module may add.
pub const SUMMARY_PAGES: usize = crate::limits::MODULE_PAGES;
/// The most menu entries a summary lists.
pub const SUMMARY_NAVIGATION: usize = 16;
/// The most presets a summary lists.
pub const SUMMARY_PRESETS: usize = 32;
/// The most data sources a summary counts: all a module may add.
pub const SUMMARY_SOURCES: usize = crate::limits::MODULE_SOURCES;
/// The most inserts a summary counts.
pub const SUMMARY_INSERTS: usize = 32;
/// The most characters of a page's title.
pub const SUMMARY_TITLE: usize = 120;
/// The most characters of a menu entry's or a preset's label.
pub const SUMMARY_LABEL: usize = 40;

wire! {
    /// What a module's screens add to the apps, as a store lists it.
    Summary {
        ;
        /// Its pages.
        pages: Vec<SummaryPage>,
        /// Its menu entries' labels, in order.
        navigation: Vec<String>,
        /// The labels of the sections it offers in the page editor.
        presets: Vec<String>,
        /// The kinds of library its pages are for, such as games.
        library_kinds: Vec<String>,
        /// The kinds of title its pages are for, such as game.
        media_kinds: Vec<String>,
        /// It has settings of its own.
        settings: bool,
        /// How many data sources it answers.
        sources: usize,
        /// How many sections it puts on built-in pages.
        inserts: usize,
    }
}

wire! {
    /// One page of a module, as a store lists it.
    SummaryPage {
        /// Its name.
        id: String,
        /// What it is for: library, detail, custom.
        kind: String,
        /// Its heading, or its name when it has none.
        title: String,
        ;
    }
}

/// One summary of a module's several screens files.
pub fn summary_of(uis: impl IntoIterator<Item = ModuleUi>) -> Summary {
    let mut all = ModuleUi::default();
    for ui in uis {
        all.pages.extend(ui.pages);
        all.navigation.extend(ui.navigation);
        all.presets.extend(ui.presets);
        all.settings.extend(ui.settings);
        all.sources.extend(ui.sources);
        all.inserts.extend(ui.inserts);
    }
    summary(&all)
}

/// Sums up a module's screens file, within the limits.
pub fn summary(ui: &ModuleUi) -> Summary {
    let page_title = |id: &str| ui.pages.iter().find(|p| p.id == id).map(|p| cut(&p.title, SUMMARY_LABEL)).unwrap_or_default();
    let (mut library_kinds, mut media_kinds) = (BTreeSet::new(), BTreeSet::new());
    for m in ui.pages.iter().filter_map(|p| p.matches.as_ref()) {
        if !m.library_kind.is_empty() {
            library_kinds.insert(cut(&m.library_kind, SUMMARY_LABEL));
        }
        if !m.media_kind.is_empty() {
            media_kinds.insert(cut(&m.media_kind, SUMMARY_LABEL));
        }
    }
    Summary {
        pages: ui
            .pages
            .iter()
            .take(SUMMARY_PAGES)
            .map(|p| SummaryPage {
                id: p.id.clone(),
                kind: p.kind.clone(),
                title: Some(cut(&p.title, SUMMARY_TITLE)).filter(|t| !t.is_empty()).unwrap_or_else(|| p.id.clone()),
            })
            .collect(),
        // An entry without a label takes its page's title, as the menu does, else its name.
        navigation: ui
            .navigation
            .iter()
            .take(SUMMARY_NAVIGATION)
            .map(|n| {
                [cut(&n.label, SUMMARY_LABEL), page_title(&n.page), cut(&n.id, SUMMARY_LABEL)]
                    .into_iter()
                    .find(|l| !l.is_empty())
                    .unwrap_or_default()
            })
            .collect(),
        presets: ui
            .presets
            .iter()
            .take(SUMMARY_PRESETS)
            .map(|p| Some(cut(&p.label, SUMMARY_LABEL)).filter(|l| !l.is_empty()).unwrap_or_else(|| cut(&p.id, SUMMARY_LABEL)))
            .collect(),
        library_kinds: library_kinds.into_iter().take(SUMMARY_NAVIGATION).collect(),
        media_kinds: media_kinds.into_iter().take(SUMMARY_NAVIGATION).collect(),
        settings: !ui.settings.is_empty(),
        sources: ui.sources.len().min(SUMMARY_SOURCES),
        inserts: ui.inserts.len().min(SUMMARY_INSERTS),
    }
}

/// One line of at most `most` characters, without control characters.
fn cut(s: &str, most: usize) -> String {
    let line = s.split(char::is_control).filter(|p| !p.trim().is_empty()).map(str::trim).collect::<Vec<_>>().join(" ");
    line.chars().take(most).collect::<String>().trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_says_what_a_store_shows_and_stays_small() {
        let ui: ModuleUi = serde_json::from_value(serde_json::json!({
            "sdui": crate::VERSION, "module": "made.up",
            "pages": [
                {"id": "shelf", "kind": "library", "title": "Game\nshelf", "match": {"libraryKind": "games"}},
                {"id": "game", "kind": "detail", "title": "", "match": {"mediaKind": "game"}},
                {"id": "long", "kind": "custom", "title": "x".repeat(500)}
            ],
            "navigation": [{"id": "play", "type": "page", "page": "shelf"}, {"id": "solo", "type": "route", "route": "/x"}],
            "presets": [{"id": "recent", "label": "Recently played", "section": {"id": "r", "component": "Shelf"}}]
        }))
        .unwrap();
        let s = summary(&ui);
        let titles: Vec<_> = s.pages.iter().map(|p| (p.kind.as_str(), p.title.len())).collect();
        assert_eq!(titles, [("library", 10), ("detail", 4), ("custom", SUMMARY_TITLE)]);
        assert_eq!(s.pages[0].title, "Game shelf");
        assert_eq!(s.navigation, ["Game shelf", "solo"]);
        assert_eq!(s.presets, ["Recently played"]);
        assert_eq!((s.library_kinds, s.media_kinds), (vec!["games".to_owned()], vec!["game".to_owned()]));
        assert!(!s.settings && s.sources == 0);
        let many = serde_json::json!({"sdui": crate::VERSION, "module": "made.up",
            "inserts": vec![serde_json::json!({"page": "home", "section": {"id": "r", "component": "Shelf"}}); SUMMARY_INSERTS + 1]});
        let many: ModuleUi = serde_json::from_value(many).unwrap();
        let both = summary_of([ui.clone(), many]);
        assert_eq!((both.pages.len(), both.inserts), (3, SUMMARY_INSERTS));
        // As many pages as a module may add are all listed, and still take little of a catalogue.
        let page = serde_json::json!({"id": "a".repeat(64), "kind": "custom", "title": "x".repeat(200)});
        let full = serde_json::json!({"sdui": crate::VERSION, "module": "made.up", "pages": vec![page; crate::limits::MODULE_PAGES]});
        let full = summary(&serde_json::from_value(full).unwrap());
        assert_eq!(full.pages.len(), crate::limits::MODULE_PAGES);
        assert!(serde_json::to_vec(&full).unwrap().len() < 32 << 10);
        let wire = serde_json::to_string(&summary(&ModuleUi::default())).unwrap();
        assert_eq!(wire, "{}", "an empty summary costs the catalogue nothing");
    }
}
