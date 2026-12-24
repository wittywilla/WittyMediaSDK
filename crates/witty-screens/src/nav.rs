// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The main menu, rendered for one profile on one device.

use crate::catalogue::{catalogue, page_kind};
use crate::words;
use crate::{
    EnumOption, NavItem, Navigation, Page, Personal, PersonalInfo, PersonalSection, RenderContext, RequiredPart, Shell, VERSION, evaluate,
};
use std::collections::BTreeMap;

wire! {
    /// The main menu as an app is sent it.
    Menu {
        /// The version of SDUI.
        version: u32,
        /// The device the placements were chosen for.
        form_factor: String,
        /// The entries, in order.
        items: Vec<MenuEntry>,
        /// What happens to entries past what fits: more (under a More entry) or scroll (a scrolling
        /// list).
        overflow: String,
        ;
        /// What the profile may change about the menu, and every entry it could have.
        personal: Option<PersonalInfo>,
        /// How the app draws its frame.
        shell: Option<Shell>,
        /// The looks the profile may choose from.
        experiences: Option<ExperienceChoice>,
        /// The language its words are in, when it is not English, as a page's `meta.language` says it. The frame
        /// says its own words ("More", the key legend) in it.
        language: String,
        /// The same for two menus that are the same.
        etag: String,
    }
}

wire! {
    /// The looks a profile may choose from on a device.
    ExperienceChoice {
        /// The one in force.
        current: String,
        /// The choices.
        options: Vec<EnumOption>,
        /// Where the choice is written.
        url: String,
        ;
        /// The profile's own choice; "" when it follows the server.
        chosen: String,
        /// An administrator requires the one in force.
        required: Option<RequiredPart>,
    }
}

wire! {
    /// One entry of the menu.
    MenuEntry {
        /// Its name.
        id: String,
        /// What it says.
        label: String,
        /// Its icon.
        icon: String,
        /// page (ask for `page` with `params`) or native (the app draws `screen`).
        kind: String,
        /// Its place in the app.
        route: String,
        /// primary (in the bar), more (behind More) or end (at the bar's far end).
        placement: String,
        ;
        /// The page it opens.
        page: String,
        /// What the page is opened with.
        params: BTreeMap<String, String>,
        /// The screen of the app's own.
        screen: String,
        /// The heading it sits under, when the profile chose grouped entries. Entries of a group
        /// follow each other.
        group: String,
        /// The second column a library opens beside a rail.
        drawer: Option<MenuDrawer>,
    }
}

wire! {
    /// A library's second column: its name and the views of it.
    MenuDrawer {
        /// The library's name.
        title: String,
        /// Its icon.
        icon: String,
        /// Its views.
        views: Vec<MenuView>,
        ;
        /// How many titles it holds; 0: not known.
        count: i64,
    }
}

wire! {
    /// One view of a library.
    MenuView {
        /// Its name.
        id: String,
        /// What it says.
        label: String,
        /// Its icon.
        icon: String,
        /// Its place in the app.
        route: String,
        ;
        /// What the library's page is opened with.
        params: BTreeMap<String, String>,
    }
}

/// A library the profile can open.
#[derive(Debug, Clone, Default)]
pub struct MenuLibrary {
    /// Its ID.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// How many titles it holds; 0: not known.
    pub count: i64,
}

/// The icon of a kind of library.
pub fn library_icon(kind: &str) -> &'static str {
    match kind {
        "movies" => "movie",
        "shows" | "anime" => "show",
        "music" | "radio" => "music",
        "musicvideos" | "videos" | "shorts" | "channels" | "commercials" => "video",
        "audiobooks" => "audiobook",
        "podcasts" => "podcast",
        "books" => "book",
        "photos" => "photo",
        "games" => "game",
        "discs" => "disc",
        _ => "library",
    }
}

/// How many entries a device's bar holds. A sidebar and a television's menu scroll.
fn bar_holds(form_factor: &str) -> usize {
    match form_factor {
        "phone" => 5,
        "tv" => 7,
        "tablet" | "headset" => 8,
        _ => 24,
    }
}

/// What a kind of library's page shows by its own parameters.
fn views(loc: &str, l: &MenuLibrary) -> Vec<MenuView> {
    let list: &[(&str, &str, &str, &str, &str)] = match l.kind.as_str() {
        "music" | "audiobooks" | "podcasts" => &[
            ("recent", "libraryRecent", "plus", "sort", "added"),
            ("albums", "libraryAlbums", "album", "tab", "albums"),
            ("artists", "libraryArtists", "artist", "tab", "artists"),
            ("all", "libraryAll", "list", "", ""),
        ],
        "photos" | "books" | "games" | "channels" => {
            &[("recent", "libraryRecent", "plus", "sort", "added"), ("all", "libraryAll", "list", "", "")]
        }
        _ => &[
            ("recent", "libraryRecent", "plus", "sort", "added"),
            ("rating", "libraryTopRated", "star", "sort", "rating"),
            ("newest", "libraryNewest", "calendar", "sort", "released"),
            ("all", "libraryAll", "list", "sort", "title"),
        ],
    };
    let view = |(id, label, icon, key, value): &(&str, &str, &str, &str, &str)| {
        let mut params = BTreeMap::from([("library".to_owned(), l.id.to_string())]);
        let mut route = format!("/library/{}", l.id);
        if !key.is_empty() {
            params.insert((*key).into(), (*value).into());
            route += &format!("?{key}={value}");
        }
        MenuView { id: (*id).into(), label: words::word(loc, label).into(), icon: (*icon).into(), route, params }
    };
    list.iter().map(view).collect()
}

fn or<'s>(first: &'s str, second: &'s str) -> &'s str {
    if first.is_empty() { second } else { first }
}

/// Renders the menu: entries whose conditions don't hold go, "libraries" becomes one entry for
/// each, pages lend their own title and icon, and the profile's order and hidden entries apply.
/// Settings is always there.
pub fn render_navigation<'p>(
    nav: &Navigation,
    page: &dyn Fn(&str) -> Option<&'p Page>,
    libraries: &[MenuLibrary],
    ctx: &RenderContext<'_>,
) -> Menu {
    let ff = ctx.profile.form_factor.as_str();
    let place = |it: &NavItem, usual: &str| {
        let own = it.placement.get(ff).or_else(|| it.placement.get("desktop").filter(|_| ff == "web"));
        own.filter(|p| !p.is_empty()).map_or(usual, String::as_str).to_owned()
    };
    let drawer = ctx.experience.is_some_and(|l| l.nav_expand == "drawer");
    let library = |id: String, it: &NavItem, l: &MenuLibrary, placement: String| MenuEntry {
        id,
        label: or(&it.label, &l.name).into(),
        icon: or(&it.icon, library_icon(&l.kind)).into(),
        kind: "page".into(),
        page: "library".into(),
        params: BTreeMap::from([("library".into(), l.id.to_string())]),
        route: format!("/library/{}", l.id),
        placement,
        drawer: drawer.then(|| MenuDrawer {
            title: l.name.clone(),
            icon: library_icon(&l.kind).into(),
            count: l.count,
            views: views(&ctx.locale, l),
        }),
        ..MenuEntry::default()
    };
    // Entries that fold a kind of library into themselves, while they are shown: those libraries
    // have no entries of their own.
    let hidden = |it: &NavItem| ctx.personal.as_ref().is_some_and(|p| p.hidden.contains(&it.id));
    let shown = |it: &NavItem| place(it, "primary") != "hidden" && it.when.as_ref().is_none_or(|c| evaluate(c, ctx)) && !hidden(it);
    let folded: Vec<&str> = nav.items.iter().filter(|it| shown(it)).flat_map(|it| it.folds.iter().map(String::as_str)).collect();
    let libraries: Vec<MenuLibrary> = libraries.iter().filter(|l| !folded.contains(&l.kind.as_str())).cloned().collect();
    let libraries = libraries.as_slice();
    let mut items: Vec<MenuEntry> = Vec::new();
    for it in &nav.items {
        let settings = it.kind == "native" && it.screen == "settings";
        let placement = place(it, "primary");
        if placement == "hidden" || !(settings || it.when.as_ref().is_none_or(|c| evaluate(c, ctx))) {
            continue;
        }
        let entry = |label: &str, icon: &str, kind: &str, route: String| MenuEntry {
            id: it.id.clone(),
            label: or(&it.label, label).into(),
            icon: or(&it.icon, or(icon, "grid")).into(),
            kind: kind.into(),
            route,
            placement: placement.clone(),
            ..MenuEntry::default()
        };
        match it.kind.as_str() {
            "page" => {
                let Some(p) = page(&it.page) else { continue };
                let own = page_kind(&p.kind).filter(|k| !matches!(k.kind.as_str(), "custom" | "library" | "detail"));
                let route = own.map_or_else(|| format!("/page/{}", p.id), |k| k.route.clone());
                items.push(MenuEntry { page: p.id.clone(), ..entry(&p.title, &p.icon, "page", route) });
            }
            "libraries" => {
                let one = |l: &MenuLibrary| library(format!("lib-{}", l.id), &NavItem::default(), l, place(it, "more"));
                items.extend(libraries.iter().map(one));
            }
            "library" => {
                items.extend(libraries.iter().filter(|l| l.id == it.library).map(|l| library(it.id.clone(), it, l, placement.clone())))
            }
            "native" => {
                let Some(s) = catalogue().native_screens.iter().find(|s| s.screen == it.screen) else { continue };
                items.push(MenuEntry { screen: s.screen.clone(), ..entry(&s.label, &s.icon, "native", s.route.clone()) });
            }
            "route" => items.push(entry("", "", "page", it.route.clone())),
            _ => {}
        }
    }
    if !items.iter().any(|e| e.screen == "settings") {
        items.push(MenuEntry {
            id: "settings".into(),
            label: words::word(&ctx.locale, "settings").into(),
            icon: "settings".into(),
            kind: "native".into(),
            route: "/settings".into(),
            placement: "end".into(),
            screen: "settings".into(),
            ..MenuEntry::default()
        });
    }
    let own = ctx.personal.as_ref();
    // A television's own libraries come after the menu's: those the profile can see, once each.
    if ff == "tv" {
        for l in own.into_iter().flat_map(|p| &p.top).filter_map(|id| libraries.iter().find(|l| l.id.to_string() == *id)) {
            let id = format!("lib-{}", l.id);
            if !items.iter().any(|e| e.id == id || e.params.get("library").is_some_and(|x| *x == l.id.to_string())) {
                items.push(library(id, &NavItem::default(), l, "primary".into()));
            }
        }
    }
    let arranged = arrange(&mut items, own, ff, &ctx.base_path);
    let personal = ctx.can_personalise.then_some(arranged);
    let overflow = own.map_or("", |p| p.overflow.as_str());
    let overflow = if overflow == "scroll" { "scroll" } else { "more" };
    if overflow == "more" {
        let bar = bar_holds(ff);
        items.iter_mut().filter(|e| e.placement == "primary").skip(bar).for_each(|e| e.placement = "more".into());
    }
    if own.is_some_and(|p| p.grouped) {
        group(&mut items, libraries);
    }
    let language = words::language(&ctx.locale).into();
    let mut menu =
        Menu { version: VERSION, form_factor: ff.into(), items, overflow: overflow.into(), personal, language, ..Menu::default() };
    menu.etag = menu_etag(&menu);
    menu
}

/// Puts the entries in the profile's order and takes out those it hid. Answers the list to
/// arrange, hidden ones marked.
fn arrange(items: &mut Vec<MenuEntry>, own: Option<&Personal>, form_factor: &str, base: &str) -> PersonalInfo {
    let nothing = Personal::default();
    let own = own.unwrap_or(&nothing);
    items.sort_by_key(|e| own.order.iter().position(|id| *id == e.id).unwrap_or(usize::MAX));
    let hidden = |e: &MenuEntry| e.screen != "settings" && own.hidden.contains(&e.id);
    let row = |e: &MenuEntry| PersonalSection { id: e.id.clone(), title: e.label.clone(), hidden: hidden(e), ..PersonalSection::default() };
    let sections = items.iter().map(row).collect();
    items.retain(|e| !hidden(e));
    PersonalInfo {
        editable: true,
        allow: ["reorder", "hide", "group", "overflow"]
            .into_iter()
            .chain((form_factor == "tv").then_some("top"))
            .map(String::from)
            .collect(),
        sections,
        url: format!("{base}/menu/personal"),
        ..PersonalInfo::default()
    }
}

/// The heading a kind of library sits under.
fn kind_heading(kind: &str) -> &'static str {
    match kind {
        "movies" => "Movies",
        "shows" => "Shows",
        "anime" => "Anime",
        "music" => "Music",
        "audiobooks" => "Audiobooks",
        "podcasts" => "Podcasts",
        "books" => "Books",
        "photos" => "Photos",
        "games" => "Games",
        "discs" => "Discs",
        _ => "Libraries",
    }
}

/// Puts entries under headings: each kind of library, then pages, then the app's own screens such as
/// Settings. The catalogue's menu has no headings of its own. Groups keep the order their first entry
/// had, and entries keep theirs within a group.
fn group(items: &mut [MenuEntry], libraries: &[MenuLibrary]) {
    for e in items.iter_mut() {
        let library = e.params.get("library").and_then(|id| libraries.iter().find(|l| l.id.to_string() == *id));
        let heading = match (library, e.kind.as_str()) {
            (Some(l), _) => kind_heading(&l.kind),
            (None, "native") => "Settings",
            _ => "Pages",
        };
        e.group = heading.into();
    }
    let mut seen: Vec<String> = Vec::new();
    for e in items.iter() {
        if !seen.contains(&e.group) {
            seen.push(e.group.clone());
        }
    }
    items.sort_by_key(|e| seen.iter().position(|g| *g == e.group));
}

/// The menu's entity tag. Work it out again after setting `shell` or `experiences`.
pub fn menu_etag(menu: &Menu) -> String {
    let bare = Menu { etag: String::new(), ..menu.clone() };
    format!("W/\"nav-{}\"", crate::diff::fingerprint(&[&bare]))
}

/// The page for a request, among every page of its kind: the one for the library, else for the
/// kind of title, else for the kind of library, else the one for all. Among equals the first
/// wins, so list an administrator's pages before the built-in ones.
pub fn select_page<'p>(
    pages: impl IntoIterator<Item = &'p Page>,
    kind: &str,
    library: i64,
    library_kind: &str,
    media_kind: &str,
) -> Option<&'p Page> {
    let score = |p: &Page| -> Option<i32> {
        let Some(m) = &p.matches else { return Some(0) };
        let fits = (m.library == 0 || m.library == library)
            && (m.library_kind.is_empty() || m.library_kind == library_kind)
            && (m.media_kind.is_empty() || m.media_kind == media_kind);
        fits.then(|| 4 * i32::from(m.library != 0) + 2 * i32::from(!m.media_kind.is_empty()) + i32::from(!m.library_kind.is_empty()))
    };
    let mut best = None;
    for p in pages.into_iter().filter(|p| p.kind == kind) {
        if let Some(s) = score(p).filter(|s| best.is_none_or(|(b, _)| *s > b)) {
            best = Some((s, p));
        }
    }
    best.map(|(_, p)| p)
}
