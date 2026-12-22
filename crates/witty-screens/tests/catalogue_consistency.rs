// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The catalogue agrees with itself: every built-in page, preset and example is valid, and every
//! source, command, icon, route and page it names is there. The television table and the
//! settings menu are read as types, and what they name exists.

use serde_json::Value;
use std::collections::BTreeSet;
use witty_screens::catalogue::{self, catalogue, command, component, stock_page, stock_page_ids, takes_command};
use witty_screens::{
    ModuleSet, Page, Props, RenderContext, Section, Severity, TvLevel, profile_for, render, settings_menu, tv_level_of, tv_part_level,
    tv_screen_for, validate_page,
};

/// A section and every section inside it.
fn all<'a>(list: &'a [Section], out: &mut Vec<&'a Section>) {
    for s in list {
        out.push(s);
        all(&s.children, out);
    }
}

/// Every section of a page: its own, and its variants'.
fn sections(page: &Page) -> Vec<&Section> {
    let mut out = Vec::new();
    all(&page.sections, &mut out);
    page.variants.iter().for_each(|v| all(&v.sections, &mut out));
    out
}

/// What is built in, by name: the stock pages, the presets' pages and sections, and the components' examples.
fn built_in() -> Vec<(String, Page)> {
    let mut out: Vec<(String, Page)> = stock_page_ids().map(|id| (format!("stock page {id}"), stock_page(id).unwrap().clone())).collect();
    for p in &catalogue().presets {
        let name = format!("preset {}", p.id);
        if let Some(page) = &p.page {
            out.push((name.clone(), page.clone()));
        }
        if let Some(section) = &p.section {
            let kind = p.page_kinds.first().map_or("custom", String::as_str);
            let page =
                Page { id: "preset".into(), kind: kind.into(), title: "Preset".into(), sections: vec![section.clone()], ..Page::default() };
            out.push((name, page));
        }
    }
    for c in &catalogue().components {
        let Some(example) = &c.example else { continue };
        let section: Section = serde_json::from_value(example.clone()).unwrap_or_else(|e| panic!("the example of {}: {e}", c.kind));
        let kind = c.page_kinds.first().map_or("custom", String::as_str);
        let page = Page { id: "example".into(), kind: kind.into(), title: "Example".into(), sections: vec![section], ..Page::default() };
        out.push((format!("example of {}", c.kind), page));
    }
    out
}

/// Every string a key holds, anywhere in some properties.
fn strings_under<'a>(p: &'a Props, keys: &[&str], out: &mut Vec<&'a str>) {
    fn value<'a>(v: &'a Value, keys: &[&str], out: &mut Vec<&'a str>) {
        match v {
            Value::Object(m) => strings_under(m, keys, out),
            Value::Array(l) => l.iter().for_each(|v| value(v, keys, out)),
            _ => {}
        }
    }
    for (k, v) in p {
        match v.as_str() {
            Some(s) if keys.contains(&k.as_str()) && !s.is_empty() => out.push(s),
            _ => value(v, keys, out),
        }
    }
}

fn section_strings<'a>(page: &'a Page, keys: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for s in sections(page) {
        strings_under(&s.props, keys, &mut out);
    }
    out
}

/// What's wrong with a page. An example is one section, for the kinds of page it belongs on, so it is right when some
/// kind of page takes it.
fn issues_on(page: &Page, example: bool, check: impl Fn(&Page) -> Vec<witty_screens::Issue>) -> Vec<witty_screens::Issue> {
    let first = check(page);
    if !example || first.is_empty() {
        return first;
    }
    let mut page = page.clone();
    // What it filters or steers.
    if page.sections[0].props.get("target").is_some_and(|t| t == "all") {
        let example = |c: &str| serde_json::from_value(component(c).and_then(|c| c.example.clone()).expect("it has an example")).unwrap();
        // A dock is the last thing on a page, below the filter bar and its grid.
        if page.sections[0].component == "Dock" {
            page.sections.insert(0, example("FilterBar"));
            page.sections.insert(1, example("Grid"));
        } else {
            page.sections.push(example("Grid"));
        }
    }
    let mut best = first;
    for kind in &catalogue().page_kinds {
        page.kind = kind.kind.clone();
        let issues = check(&page);
        if issues.len() <= best.len() {
            best = issues;
        }
    }
    best
}

/// LAY-118: every stock page, preset and component example is a valid page.
#[test]
fn every_stock_page_preset_and_example_validates_cleanly() {
    let (built, mut wrong) = (built_in(), Vec::new());
    assert!(built.len() > 60, "there are pages, presets and examples to check: {}", built.len());
    for (name, page) in &built {
        // A command the server doesn't answer yet is told, and may stay.
        let waits = |i: &witty_screens::Issue| i.severity != Severity::Error && i.message.contains("doesn't serve");
        let issues = |page: &Page| validate_page(page, &ModuleSet::default()).into_iter().filter(|i| !waits(i)).collect::<Vec<_>>();
        let mut issues = issues_on(page, name.starts_with("example"), issues);
        issues.retain(|i| !i.message.contains("made-up."));
        if !issues.is_empty() {
            wrong.push(format!("{name}: {}", issues.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")));
        }
    }
    assert!(wrong.is_empty(), "{} of {} don't validate cleanly:\n{}", wrong.len(), built.len(), wrong.join("\n"));
}

/// LAY-118: each of the components a page can use is in the catalogue, with the things the row says.
#[test]
fn the_row_components_are_in_the_catalogue() {
    for name in [
        "Shelf",
        "Grid",
        "Carousel",
        "Hero",
        "Tabs",
        "Tab",
        "CrossBar",
        "WidgetGrid",
        "Widget",
        "NumberedRow",
        "FilterBar",
        "Dock",
        "KeyLegend",
        "DetailHeader",
        "SeasonList",
        "TrackList",
        "Credits",
        "Banner",
        "Text",
        "Notice",
        "Divider",
        "Spacer",
        "Stack",
        "Split",
        "Button",
        "Image",
        "SearchBox",
        "List",
        "ListItem",
        "Form",
        "QR",
        "NativeView",
    ] {
        assert!(component(name).is_some(), "the catalogue has no {name}");
    }
}

/// LAY-118, 119, 120, 121: every component a page names is there, and every source.
#[test]
fn every_component_and_source_a_page_names_exists() {
    let mut wrong = BTreeSet::new();
    for (name, page) in built_in() {
        for s in sections(&page) {
            if component(&s.component).is_none() {
                wrong.insert(format!("{name}: component {:?} isn't in the catalogue", s.component));
            }
            let source = s.source_type();
            // A source with a dot is a module's, and $each stands for those modules offer for Home.
            if !source.is_empty() && !source.contains('.') && source != "$each" && catalogue::source(source).is_none() {
                wrong.insert(format!("{name}: source {source:?} isn't in the catalogue"));
            }
            if let Some(r) = &s.repeat
                && !catalogue().lists.repeats.iter().any(|o| o.value == r.over)
            {
                wrong.insert(format!("{name}: it repeats over {:?}", r.over));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// LAY-119, 120, 121: the sources the rows list are in the catalogue, each says what it gives, and
/// the choices the rows name (periods, how often random picks change) are the sources' own.
#[test]
fn the_sources_of_rows_are_in_the_catalogue() {
    let personal = ["continueWatching", "nextUp", "recommended", "watchLater", "liked", "statistics", "savedView"];
    let library = [
        "recentlyAdded",
        "recentlyReleased",
        "topRated",
        "random",
        "browse",
        "genre",
        "studio",
        "tag",
        "collection",
        "collections",
        "featured",
        "libraries",
        "genres",
        "books",
        "albums",
        "artists",
        "tracks",
        "episodes",
    ];
    let server = [
        "serverStatus",
        "continuePlaying",
        "credits",
        "filmography",
        "similar",
        "versions",
        "listsFor",
        "search",
        "recentSearches",
        "devices",
    ];
    for name in personal.iter().chain(&library).chain(&server) {
        let s = catalogue::source(name).unwrap_or_else(|| panic!("the catalogue has no source {name}"));
        assert!(!s.label.is_empty() && !s.yields.is_empty(), "the source {name} says what it gives");
    }
    let choices = |source: &str, param: &str| -> Vec<String> {
        let p =
            catalogue::source(source).unwrap().params.iter().find(|p| p.name == param).unwrap_or_else(|| panic!("{source} has no {param}"));
        p.options.iter().map(|o| o.value.clone()).collect()
    };
    assert_eq!(choices("statistics", "period"), ["week", "month", "year", "all"]);
    assert_eq!(choices("random", "reshuffle"), ["hourly", "daily", "weekly"]);
    for s in &catalogue().sources {
        assert!(!s.label.is_empty() && !s.yields.is_empty(), "the source {} says what it gives", s.kind);
    }
}

/// LAY-118 to 121: every command a page, an example or a component's option names exists.
#[test]
fn every_command_that_is_named_exists() {
    let mut wrong = BTreeSet::new();
    for (name, page) in built_in() {
        for op in section_strings(&page, &["op", "dismissOp"]) {
            if command(op).is_none() {
                wrong.insert(format!("{name}: the command {op:?} isn't in the catalogue"));
            }
        }
    }
    for c in &catalogue().components {
        for p in c.props.iter().filter(|p| takes_command(p)) {
            let named = p.default.iter().filter_map(Value::as_str).chain(p.options.iter().map(|o| o.value.as_str()));
            for op in named.filter(|op| !op.is_empty()) {
                if command(op).is_none() {
                    wrong.insert(format!("{}.{}: the command {op:?} isn't in the catalogue", c.kind, p.name));
                }
            }
        }
    }
    for p in &catalogue().presets {
        let mut sections = Vec::new();
        p.page.iter().for_each(|page| sections.extend(self::sections(page)));
        p.section.iter().for_each(|s| all(std::slice::from_ref(s), &mut sections));
        for s in sections {
            let mut ops = Vec::new();
            strings_under(&s.props, &["op", "dismissOp"], &mut ops);
            for op in ops.into_iter().filter(|op| command(op).is_none()) {
                wrong.insert(format!("preset {}: the command {op:?} isn't in the catalogue", p.id));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(!catalogue().commands.is_empty());
}

/// Every icon a page, a menu, a component, a source or a look names is in the catalogue's icons.
#[test]
fn every_icon_that_is_named_exists() {
    let mut wrong = BTreeSet::new();
    let mut check = |at: String, icon: &str| {
        if !icon.is_empty() && catalogue::icon(icon).is_none() {
            wrong.insert(format!("{at}: the icon {icon:?} isn't in the catalogue"));
        }
    };
    for (name, page) in built_in() {
        check(format!("{name} (its own icon)"), &page.icon);
        for icon in section_strings(&page, &["icon", "trailing"]) {
            check(name.clone(), icon);
        }
    }
    catalogue().components.iter().for_each(|c| check(format!("component {}", c.kind), &c.icon));
    catalogue().sources.iter().for_each(|s| check(format!("source {}", s.kind), &s.icon));
    catalogue().native_screens.iter().for_each(|s| check(format!("native screen {}", s.screen), &s.icon));
    catalogue().experiences.iter().for_each(|e| check(format!("look {}", e.id), &e.icon));
    catalogue().presets.iter().for_each(|p| check(format!("preset {}", p.id), &p.icon));
    catalogue().stock_navigation.items.iter().for_each(|i| check(format!("menu entry {}", i.id), &i.icon));
    for c in &catalogue().components {
        for p in c.props.iter().filter(|p| p.kind == "icon") {
            check(format!("{}.{}", c.kind, p.name), p.default.as_ref().and_then(Value::as_str).unwrap_or_default());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(catalogue().icons.icons.iter().all(|i| !i.path.is_empty()), "every icon has a shape");
}

/// The rest of the catalogue's cross-references: what one part names is in another.
#[test]
fn the_parts_of_the_catalogue_name_what_exists() {
    let c = catalogue();
    let mut wrong = BTreeSet::new();
    let kinds: BTreeSet<&str> = c.page_kinds.iter().map(|k| k.kind.as_str()).collect();
    for comp in &c.components {
        for k in &comp.page_kinds {
            if !kinds.contains(k.as_str()) {
                wrong.insert(format!("component {}: the page kind {k:?}", comp.kind));
            }
        }
        for s in &comp.accepts {
            if catalogue::source(s).is_none() {
                wrong.insert(format!("component {}: accepts the source {s:?}", comp.kind));
            }
        }
        for child in &comp.children {
            if component(child).is_none() {
                wrong.insert(format!("component {}: holds {child:?}", comp.kind));
            }
        }
    }
    for s in &c.sources {
        for k in &s.page_kinds {
            if !kinds.contains(k.as_str()) {
                wrong.insert(format!("source {}: the page kind {k:?}", s.kind));
            }
        }
        if !s.card_style.is_empty() && s.card_style != "auto" && catalogue::card_style(&s.card_style).is_none() {
            wrong.insert(format!("source {}: the card style {:?}", s.kind, s.card_style));
        }
    }
    for p in &c.presets {
        for k in &p.page_kinds {
            if !kinds.contains(k.as_str()) {
                wrong.insert(format!("preset {}: the page kind {k:?}", p.id));
            }
        }
    }
    for r in &c.routes {
        // {id} is whichever page the address names.
        if !r.page.is_empty() && !r.page.contains('{') && stock_page(&r.page).is_none() {
            wrong.insert(format!("route {}: the page {:?}", r.pattern, r.page));
        }
        if !r.native.is_empty() && !c.native_screens.iter().any(|n| n.screen == r.native) {
            wrong.insert(format!("route {}: the screen {:?}", r.pattern, r.native));
        }
    }
    for i in &c.stock_navigation.items {
        match i.kind.as_str() {
            "page" if stock_page(&i.page).is_none() => {
                wrong.insert(format!("menu entry {}: the page {:?}", i.id, i.page));
            }
            "native" if !c.native_screens.iter().any(|n| n.screen == i.screen) => {
                wrong.insert(format!("menu entry {}: the screen {:?}", i.id, i.screen));
            }
            _ => {}
        }
    }
    for (name, page) in built_in() {
        for style in section_strings(&page, &["cardStyle"]) {
            if style != "auto" && catalogue::card_style(style).is_none() {
                wrong.insert(format!("{name}: the card style {style:?}"));
            }
        }
        if !matches!(page.tv.as_str(), "" | "full" | "view" | "desktopOnly") {
            wrong.insert(format!("{name}: the television level {:?}", page.tv));
        }
    }
    for e in &c.experiences {
        if !c.lists.densities.contains(&e.density) {
            wrong.insert(format!("look {}: the density {:?}", e.id, e.density));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// The television table (LAY-180, 181, TVM-016).

/// A concrete address a screen's pattern fits.
fn concrete(pattern: &str) -> String {
    pattern.replace(":item", "7").replace(":id", "7").replace("/*", "/anything/below")
}

#[test]
fn the_television_table_has_its_screens_and_parts() {
    let t = &catalogue().tv_levels;
    assert_eq!((t.screens.len(), t.parts.len()), (30, 17), "the table's screens and parts");
    assert_eq!(t.levels, [TvLevel::Full, TvLevel::View, TvLevel::DesktopOnly]);
    assert_eq!(t.default, TvLevel::Full);
    assert!(t.note.contains("computer") && !t.note_desktop.is_empty());
    let ids: BTreeSet<_> = t.screens.iter().map(|s| &s.id).collect();
    assert_eq!(ids.len(), t.screens.len(), "a screen's ID is its own");
    let part_ids: BTreeSet<_> = t.parts.iter().map(|p| &p.id).collect();
    assert_eq!(part_ids.len(), t.parts.len(), "a part's ID is its own");
    assert!(t.screens.iter().all(|s| s.level != TvLevel::Full), "the table names only what isn't full");
    assert!(t.parts.iter().all(|p| p.level == TvLevel::DesktopOnly && p.id.contains('.') && !p.title.is_empty()));
}

/// TVM-016: playback, profiles, sign-in and security and sharing are view; every
/// other screen in the table is desktopOnly.
#[test]
fn only_a_few_screens_are_view_and_the_rest_need_a_computer() {
    let view: BTreeSet<&str> = catalogue().tv_levels.screens.iter().filter(|s| s.level == TvLevel::View).map(|s| s.id.as_str()).collect();
    assert_eq!(
        view,
        BTreeSet::from(["settings.playback", "settings.users", "settings.security", "settings.sharing"]),
        "the screens a television shows and doesn't change"
    );
    for id in [
        "settings.libraries",
        "settings.pages",
        "settings.metadata",
        "settings.transcoding",
        "settings.library-transcoding",
        "settings.network",
        "settings.data-folder",
        "settings.remote",
        "settings.channels",
        "settings.modules",
        "settings.backup",
        "settings.repair",
        "settings.health",
        "settings.reset",
        "settings.logs",
        "settings.general",
        "settings.language",
        "settings.formats",
        "settings.tasks",
        "settings.diagnoser",
        "manage",
        "fix-matches",
        "markers",
        "canvas",
        "smart-list",
        "settings.game-metadata",
    ] {
        let s = catalogue().tv_levels.screen(id).unwrap_or_else(|| panic!("the table has {id}"));
        assert_eq!(s.level, TvLevel::DesktopOnly, "{id}");
    }
}

/// LAY-180: an address finds its screen, whatever is written after it.
#[test]
fn an_address_finds_its_screen() {
    let id = |path: &str| tv_screen_for(path).map(|s| s.id.as_str());
    assert_eq!(id("/settings/libraries"), Some("settings.libraries"));
    assert_eq!(id("/settings/libraries/"), Some("settings.libraries"), "a slash at the end is nothing");
    assert_eq!(id("/settings/libraries?tab=2#top"), Some("settings.libraries"), "a query or a fragment is nothing");
    assert_eq!(id("/settings/pages"), Some("settings.pages"), "a * is the rest of the address, or nothing");
    assert_eq!(id("/settings/pages/home/edit"), Some("settings.pages"));
    assert_eq!(id("/markers/42"), Some("markers"), ":name is one part");
    assert_eq!(id("/markers"), None);
    assert_eq!(id("/markers/42/more"), None);
    assert_eq!(id("/manage/library/3"), Some("manage"));
    assert_eq!(id("/settings/appearance"), None, "what the table doesn't name is full");
    assert_eq!(id("/"), None);
    assert_eq!(id(""), None);
    assert_eq!(tv_level_of("/settings/playback"), TvLevel::View);
    assert_eq!(tv_level_of("/settings/backup"), TvLevel::DesktopOnly);
    assert_eq!(tv_level_of("/library/3"), TvLevel::Full);
    assert_eq!(tv_level_of("/settings/appearance"), TvLevel::Full);
}

/// LAY-180: every screen's own address finds that screen: nothing is hidden behind an earlier one.
#[test]
fn no_screen_is_hidden_behind_another() {
    for s in &catalogue().tv_levels.screens {
        let path = concrete(&s.path);
        assert_eq!(tv_screen_for(&path).map(|f| &f.id), Some(&s.id), "{} at {path}", s.id);
        assert!(s.path.starts_with('/') && !s.path.contains("//"), "{}: {}", s.id, s.path);
        assert!(!s.title.is_empty(), "{} says what a card calls it", s.id);
        let stars = s.path.matches('*').count();
        assert!(stars == 0 || stars == 1 && s.path.ends_with("/*"), "{}: a * is only at the end", s.id);
    }
}

/// LAY-181: a part is found by its name, and one the table doesn't name is full.
#[test]
fn a_part_that_needs_a_computer_is_found_by_its_name() {
    for id in [
        "appearance.colours",
        "appearance.import",
        "appearance.layout",
        "appearance.brand",
        "page.customise",
        "music.canvas-studio",
        "app.layout-editor",
    ] {
        assert_eq!(tv_part_level(id), TvLevel::DesktopOnly, "{id}");
    }
    assert_eq!(tv_part_level("appearance.nothing"), TvLevel::Full);
    assert_eq!(tv_part_level(""), TvLevel::Full);
    let t = &catalogue().tv_levels;
    assert_eq!(t.parts_in("appearance").count(), 6);
    assert_eq!(t.parts_in("wittyplay").map(|p| p.id.as_str()).collect::<Vec<_>>(), ["wittyplay.custom-cores", "wittyplay.picture-import"]);
    assert_eq!(t.parts_in("appear").count(), 0, "an area is whole");
    assert_eq!(t.part("title.canvas").map(|p| p.title.as_str()), Some("Making a canvas"));
}

/// The table, read as types, is the table that is written.
#[test]
fn the_television_table_reads_and_writes_as_it_is_written() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/catalogue/tvLevels.json")).unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_value(&*catalogue().tv_levels).unwrap(), written);
    assert_eq!(serde_json::to_value(&*catalogue().settings_menu).unwrap(), {
        let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/catalogue/settingsMenu.json")).unwrap();
        serde_json::from_str::<Value>(&t).unwrap()
    });
}

// The settings menu (WEB-358, WEB-364).

#[test]
fn the_settings_menu_has_the_groups_of_the_row() {
    let menu = settings_menu();
    let groups: Vec<(&str, &str, usize)> = menu.groups.iter().map(|g| (g.id.as_str(), g.title.as_str(), g.rows.len())).collect();
    assert_eq!(
        groups,
        [
            ("account", "Account", 4),
            ("household", "Household", 3),
            ("yours", "Yours", 10),
            ("modules", "Modules", 3),
            ("device", "On this device", 7),
            ("server", "Server", 20),
            ("maintenance", "Maintenance", 5),
            ("help", "Help and about", 5),
        ]
    );
    // WEB-364: the Account group's rows, in order.
    let account = menu.group("account").expect("an Account group");
    assert_eq!(account.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["names", "password", "twoStep", "devices"]);
    let (group, row) = menu.row("twoStep").expect("the two-step row");
    assert_eq!(
        (group.id.as_str(), row.native.as_str(), row.path.as_str(), row.value.as_str()),
        ("account", "twoStep", "/settings/security", "twoStep")
    );
    assert_eq!(row.when, ["adult", "twoStep"]);
    assert!(menu.row("nothing").is_none() && menu.group("nothing").is_none());
}

/// WEB-358, WEB-364: every row opens something that exists, and asks and shows only what is declared.
#[test]
fn every_row_of_the_settings_menu_resolves_to_something_that_exists() {
    let menu = settings_menu();
    let (mut wrong, mut ids, mut keys) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let summaries: BTreeSet<&str> = catalogue().tv_levels.screens.iter().map(|s| s.summary.as_str()).filter(|s| !s.is_empty()).collect();
    for g in &menu.groups {
        assert!(!g.rows.is_empty() && !g.title.is_empty() && g.key.starts_with("group"), "the group {}", g.id);
        for r in &g.rows {
            let at = format!("{}/{}", g.id, r.id);
            if !ids.insert(&r.id) {
                wrong.insert(format!("{at}: the ID is used twice"));
            }
            if !keys.insert(&r.key) || !r.key.starts_with("row") {
                wrong.insert(format!("{at}: the key {:?}", r.key));
            }
            if r.title.is_empty() {
                wrong.insert(format!("{at}: no title"));
            }
            if [&r.icon.android, &r.icon.apple, &r.icon.web].iter().any(|i| i.is_empty()) {
                wrong.insert(format!("{at}: an icon is missing for a kind of app"));
            }
            if !(r.tint == "danger" || r.tint.len() == 7 && r.tint.starts_with('#')) {
                wrong.insert(format!("{at}: the tint {:?}", r.tint));
            }
            if r.native.is_empty() && r.path.is_empty() {
                wrong.insert(format!("{at}: it opens nothing"));
            }
            if !r.path.is_empty() && !witty_screens::valid_route(&r.path) {
                wrong.insert(format!("{at}: the path {:?} isn't an address in the app", r.path));
            }
            for w in &r.when {
                if !menu.conditions.contains(w) {
                    wrong.insert(format!("{at}: the condition {w:?} isn't declared"));
                }
            }
            if !r.value.is_empty() && !menu.values.contains(&r.value) {
                wrong.insert(format!("{at}: the value {:?} isn't declared", r.value));
            }
            if !r.part.is_empty() && catalogue().tv_levels.part(&r.part).is_none() {
                wrong.insert(format!("{at}: the part {:?} isn't in the television table", r.part));
            }
            if !r.summary.is_empty() && !summaries.contains(r.summary.as_str()) {
                wrong.insert(format!("{at}: the summary {:?} isn't one a television screen has", r.summary));
            }
            if r.sdui {
                let found =
                    catalogue::stock_page(&r.id).is_some() || ModuleSet::default().route(&r.path).is_some_and(|f| !f.page.is_empty());
                if !found {
                    wrong.insert(format!("{at}: a page every app draws, and there is none at {:?}", r.path));
                }
            }
        }
    }
    for c in &menu.conditions {
        assert!(menu.rows().any(|r| r.when.contains(c)), "the condition {c} is asked by a row");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(menu.rows().count(), 57);
}

/// A row whose page a television can't change says so by the table, by its path or its part.
#[test]
fn a_row_a_television_cannot_change_is_found_in_the_table() {
    let menu = settings_menu();
    let level = |id: &str| {
        let (_, r) = menu.row(id).unwrap();
        if r.part.is_empty() { tv_level_of(&r.path) } else { tv_part_level(&r.part) }
    };
    assert_eq!(level("editLayout"), TvLevel::DesktopOnly, "an editor of the app's own is a part");
    assert_eq!(level("nameAndLogo"), TvLevel::DesktopOnly);
    assert_eq!(level("backup"), TvLevel::DesktopOnly);
    assert_eq!(level("network"), TvLevel::DesktopOnly);
    assert_eq!(level("playback"), TvLevel::View);
    assert_eq!(level("profiles"), TvLevel::View);
    assert_eq!(level("twoStep"), TvLevel::View);
    assert_eq!(level("appearance"), TvLevel::Full);
    assert_eq!(level("help"), TvLevel::Full);
}

// LAY-180, 181: the level takes effect when a page renders on a television.

fn level_page(tv: &str) -> Page {
    serde_json::from_value(serde_json::json!({
        "id": "backups", "kind": "custom", "title": "Backups", "tv": tv,
        "sections": [
            {"id": "about", "component": "Text", "props": {"text": "Nightly copies."}},
            {"id": "now", "component": "Button", "props": {"label": "Copy now", "op": "watched.set", "item": "1"}},
            {"id": "go", "component": "Button", "props": {"label": "Open", "to": "/libraries"}}
        ]
    }))
    .unwrap()
}

fn rendered(tv: &str, form_factor: &str) -> Vec<(String, String)> {
    let ctx = RenderContext { profile: profile_for(form_factor, ""), ..RenderContext::default() };
    let doc = render(&level_page(tv), &ctx).expect("it renders");
    doc.root.children.iter().map(|n| (n.id.clone(), n.component.clone())).collect()
}

#[test]
fn a_full_page_is_unchanged_on_a_television_and_a_view_page_loses_what_changes_things() {
    let all = ["about", "now", "go"].map(|id| id.to_owned());
    // A television's page gets a bar of its remote's keys, whatever is on it.
    let ids = |v: Vec<(String, String)>| v.into_iter().filter(|(_, c)| c != "Dock").map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(ids(rendered("full", "tv")), all);
    assert_eq!(ids(rendered("", "tv")), all);
    assert_eq!(ids(rendered("view", "tv")), ["about", "go"], "a command button is left out, a link stays");
    for ff in ["phone", "web", "tablet"] {
        for tv in ["view", "desktopOnly"] {
            assert_eq!(ids(rendered(tv, ff)), all, "off a television nothing changes ({ff}, {tv})");
        }
    }
}

#[test]
fn a_desktop_only_page_is_one_card_that_says_to_use_a_computer() {
    let ctx = RenderContext { profile: profile_for("tv", ""), ..RenderContext::default() };
    let doc = render(&level_page("desktopOnly"), &ctx).unwrap();
    assert_eq!(doc.root.children.len(), 1);
    let card = &doc.root.children[0];
    assert_eq!((card.component.as_str(), card.id.as_str()), ("Notice", "on-a-computer"));
    assert_eq!(card.props.get("title").and_then(Value::as_str), Some("Backups"));
    assert_eq!(card.props.get("text").and_then(Value::as_str), Some(catalogue().tv_levels.note.as_str()));
    assert!(card.action.as_ref().is_some_and(|a| a.kind == "back"), "the remote can leave it");
}

/// Every screen the television table names is something there is: a place the catalogue routes
/// to, or a settings menu row's page.
#[test]
fn every_screen_in_the_television_table_exists() {
    let menu = settings_menu();
    let none = ModuleSet::default();
    let mut missing = Vec::new();
    for s in &catalogue().tv_levels.screens {
        let path = concrete(&s.path);
        let routed = none.route(&path).is_some();
        let by_menu = menu.rows().any(|r| !r.path.is_empty() && tv_screen_for(&r.path).is_some_and(|f| f.id == s.id));
        let by_prefix = menu.rows().any(|r| !r.path.is_empty() && path.starts_with(r.path.split('#').next().unwrap_or_default()));
        if !(routed || by_menu || by_prefix) {
            missing.push(format!("{} at {}", s.id, s.path));
        }
    }
    assert!(missing.is_empty(), "no route, menu row or page for {missing:?}");
}
