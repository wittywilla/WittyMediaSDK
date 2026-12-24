// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks: how the app's frame is drawn and what a look changes about every page. A look is data
//! (`schemas/sdui/9/catalogue/experiences.json`); this applies it.

use crate::catalogue::{self, lists};
use crate::{Condition, Page, Props, PropsExt, Section};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

wire! {
    /// Where one region of the app's frame is.
    Placement {
        ;
        /// One of the region's positions.
        position: String,
        /// Whether it shows.
        visible: Option<bool>,
        /// One of the region's styles.
        style: String,
    }
}

/// Placements by region.
pub type RegionPlacements = BTreeMap<String, Placement>;

wire! {
    /// One region of the app's frame.
    Region {
        /// Its name.
        id: String,
        /// What an editor calls it.
        label: String,
        ;
        /// Where it may be; empty: there is no choice.
        positions: Vec<String>,
        /// It can't be hidden.
        locked: bool,
        /// Its styles.
        styles: Vec<String>,
        /// Hidden until something turns it on.
        off: bool,
    }
}

wire! {
    /// How an app draws its frame on one device.
    Shell {
        /// The look.
        experience: String,
        /// How the menu is drawn.
        nav: String,
        /// The menu's breadth: a side menu's width, a bar's height.
        size: i64,
        ;
        /// The menu lies over the page.
        overlay: bool,
        /// How wide the menu is while it is open.
        open: i64,
        /// How wide its library drawer is.
        drawer: i64,
        /// Where every region is.
        placements: RegionPlacements,
        /// The module's world the page is in: the frame is that world's, and not the server's.
        world: Option<crate::WorldShell>,
    }
}

wire! {
    /// What a look changes about pages.
    PageStyle {
        ;
        /// Grids become rows, but not one a filter bar drives.
        grids_as_rows: bool,
        /// Rows and grids become lists.
        rows_as_lists: bool,
        /// The spotlight's style: billboard, banner, carousel or row.
        hero: String,
        /// The size of cards whose section doesn't say.
        card_size: String,
        /// The style of the cards of films, shows and episodes whose section doesn't say.
        card_style: String,
        /// How headings are drawn: band or underline.
        section_style: String,
        /// See all is the last card of a row.
        see_all_card: bool,
        /// Home is a cross bar of its rows.
        crossbar: bool,
        /// Home is a grid of widgets.
        widgets: bool,
        /// The spacing when the profile chose none.
        density: String,
    }
}

wire! {
    /// A look.
    Experience {
        /// Its name.
        id: String,
        /// Its place among the looks.
        order: i64,
        /// What it is called.
        name: String,
        /// A few words about it.
        tagline: String,
        /// What it is like.
        description: String,
        /// Its icon.
        icon: String,
        /// The colours a picker draws it in.
        preview: Value,
        /// How the menu is drawn on each form factor.
        nav: BTreeMap<String, String>,
        /// What it changes about pages.
        pages: PageStyle,
        /// Its theme, unless another is chosen.
        theme: String,
        /// The live TV look it suggests.
        tv_theme: String,
        /// Glass, gloss, glow, texture and bevel.
        effects: Value,
        /// Its corners and cards.
        shape: Value,
        /// Its type set.
        #[serde(rename = "type")]
        type_set: String,
        /// Its density.
        density: String,
        /// How it moves.
        motion: Value,
        /// The shape of its Home.
        home: Value,
        /// How a picker draws it on each form factor.
        wire: Value,
        ;
        /// "drawer": a rail opens into a library drawer.
        nav_expand: String,
        /// The menu lies over the page.
        overlay: bool,
        /// Where it puts the regions of the frame.
        placements: RegionPlacements,
    }
}

/// A menu's breadth on a form factor, how wide it opens and how wide its drawer is.
fn nav_size(nav: &str, ff: &str) -> (i64, i64, i64) {
    let by = |web: i64, tablet: i64, phone: i64, tv: i64, headset: i64| match ff {
        "tablet" => tablet,
        "phone" => phone,
        "tv" => tv,
        "headset" => headset,
        _ => web,
    };
    match nav {
        "sidebar" => (by(240, 220, 240, 400, 240), 0, 0),
        "rail" => (by(80, 72, 72, 120, 80), 0, 0),
        "railDrawer" => (by(76, 72, 72, 120, 76), by(240, 220, 0, 400, 240), by(360, 300, 0, 480, 360)),
        "bottomTabs" => (by(56, 64, 56, 100, 64), 0, 0),
        "topTabs" => (by(64, 56, 48, 100, 64), 0, 0),
        "floatingGlassBar" | "cableBar" | "bevelBar" => (by(64, 56, 48, 88, 64), 0, 0),
        "teleKeys" => (by(48, 48, 44, 88, 56), 0, 0),
        "crossbar" => (by(72, 64, 56, 96, 72), 0, 0),
        "ornamentTabs" => (by(0, 0, 0, 0, 72), 0, 0),
        "tvTopMenu" => (by(0, 0, 0, 88, 0), 0, 0),
        "tvSideMenu" => (by(0, 0, 0, 120, 0), by(0, 0, 0, 400, 0), by(0, 0, 0, 480, 0)),
        _ => (0, 0, 0),
    }
}

/// The frame a look makes on a form factor.
pub fn shell_for(look: &Experience, form_factor: &str) -> Shell {
    let nav = look.nav.get(form_factor).filter(|n| !n.is_empty()).or_else(|| look.nav.get("web")).cloned().unwrap_or_default();
    let (size, open, drawer) = nav_size(&nav, form_factor);
    Shell {
        experience: look.id.clone(),
        size: if size > 0 { size } else { nav_size(&nav, "web").0 },
        overlay: look.overlay && form_factor != "tv",
        open,
        drawer: if look.nav_expand == "drawer" { drawer } else { 0 },
        placements: merge_placements(&[&look.placements]),
        nav,
        world: None,
    }
}

impl Shell {
    /// The frame with its regions where someone put them. A menu at the side has its names beside its icons, or its
    /// icons alone, as they chose.
    pub fn arranged(mut self, placements: &RegionPlacements, form_factor: &str) -> Shell {
        self.placements = merge_placements(&[&self.placements, placements]);
        let nav = match (self.nav.as_str(), self.placements.get("nav").map_or("", |p| p.style.as_str())) {
            ("sidebar", "icons") => "rail",
            ("rail" | "railDrawer", "names") => "sidebar",
            _ => return self,
        };
        (self.size, self.open, self.drawer) = nav_size(nav, form_factor);
        self.nav = nav.into();
        self
    }
}

/// Lays each set of placements over the one before. The result has every region.
pub fn merge_placements(layers: &[&RegionPlacements]) -> RegionPlacements {
    let place = |r: &Region| {
        let mut out = Placement { visible: Some(!r.off), ..Placement::default() };
        for p in layers.iter().filter_map(|l| l.get(&r.id)) {
            if !p.position.is_empty() {
                out.position.clone_from(&p.position);
            }
            if !p.style.is_empty() {
                out.style.clone_from(&p.style);
            }
            out.visible = p.visible.or(out.visible);
        }
        (r.id.clone(), out)
    };
    lists().regions.iter().map(place).collect()
}

/// A page changed for a look, made of the catalogue's own components, so an app draws it like
/// any other. The spotlight is as someone arranged it, or else as the look has it.
pub(crate) fn styled(mut page: Page, look: Option<&Experience>, placements: &RegionPlacements) -> Page {
    let spotlight = placements.get("hero");
    if spotlight.is_some_and(|p| p.visible == Some(false)) {
        page.sections.retain(|s| s.component != "Hero");
        page.variants.iter_mut().for_each(|v| v.sections.retain(|s| s.component != "Hero"));
    }
    let mut st = look.map(|l| l.pages.clone()).unwrap_or_default();
    if let Some(style) = spotlight.map(|p| &p.style).filter(|s| !s.is_empty()) {
        st.hero.clone_from(style);
    }
    if st == PageStyle::default() {
        return page;
    }
    let st = &st;
    let kind = page.kind.clone();
    let lists = std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections));
    for list in lists {
        let keep = filter_targets(list);
        *list = restructure(std::mem::take(list), &kind, st);
        style_list(list, st, &keep);
    }
    page
}

/// Turns Home into a cross bar of its rows, or puts a grid of widgets before them. Notices and
/// banners stay on top, and no row of the page is lost.
fn restructure(list: Vec<Section>, kind: &str, st: &PageStyle) -> Vec<Section> {
    if kind != "home" || !(st.crossbar || st.widgets) {
        return list;
    }
    let top = |s: &Section| matches!(s.component.as_str(), "Notice" | "Banner");
    let mut keep: Vec<Section> = list.iter().filter(|s| top(s)).cloned().collect();
    if st.widgets {
        // The tiles, then every row of the page in its order, but the one a tile already shows.
        keep.push(widgets());
        keep.extend(list.into_iter().filter(|s| !top(s) && s.source_type() != "continueWatching"));
        return keep;
    }
    let row = |s: &Section| matches!(s.component.as_str(), "Shelf" | "Grid" | "Hero") && !s.source_type().is_empty();
    let rows: Vec<&Section> = list.iter().filter(|s| row(s)).collect();
    if rows.is_empty() {
        return list;
    }
    let listed = |s: &Section, titled: bool| {
        let mut out = s.clone();
        as_list(&mut out);
        out.props.remove("title");
        if titled {
            out.props.insert("title".into(), tab_label(s).into());
        }
        out
    };
    let tab = |s: &Section| Section {
        id: format!("{}-tab", s.id),
        component: "Tab".into(),
        when: s.when.clone(),
        props: object(json!({"label": tab_label(s), "icon": tab_icon(s)})),
        children: vec![listed(s, false)],
        ..Section::default()
    };
    // A bar has room for eight words: with more rows than that, the eighth holds all the rest,
    // each under its own name.
    let own = if rows.len() > CROSS_TABS { CROSS_TABS - 1 } else { rows.len() };
    let mut tabs: Vec<Section> = rows[..own].iter().map(|s| tab(s)).collect();
    if own < rows.len() {
        tabs.push(Section {
            id: "crossbar-more-tab".into(),
            component: "Tab".into(),
            props: object(json!({"label": "More", "icon": "more"})),
            children: rows[own..].iter().map(|s| listed(s, true)).collect(),
            ..Section::default()
        });
    }
    keep.push(Section { id: "crossbar".into(), component: "CrossBar".into(), children: tabs, ..Section::default() });
    // What isn't a row of titles (a module's table, a text) stays under the bar.
    keep.extend(list.into_iter().filter(|s| !top(s) && !row(s)));
    keep
}

/// How many tabs a cross bar made of Home's rows has at the most.
const CROSS_TABS: usize = 8;

fn widgets() -> Section {
    let widget = |id: &str, kind: &str, w: i64, when: Option<Condition>| Section {
        id: format!("widget-{id}"),
        component: "Widget".into(),
        when,
        props: object(json!({"kind": kind, "w": w, "h": 1})),
        ..Section::default()
    };
    Section {
        id: "widgets".into(),
        component: "WidgetGrid".into(),
        props: object(json!({"columns": 4, "flow": true})),
        children: vec![
            widget("continue", "continue", 2, None),
            widget("stats", "stats", 2, None),
            widget("status", "serverStatus", 1, Some(Condition { admin: Some(true), ..Condition::default() })),
            widget("clock", "clock", 1, None),
        ],
        ..Section::default()
    }
}

fn pinned_views(s: &Section) -> bool {
    s.repeat.as_ref().is_some_and(|r| r.over == "pinnedViews")
}

/// The icon of the category a row becomes: each source has its own, so they can be told apart.
fn tab_icon(s: &Section) -> &'static str {
    if pinned_views(s) {
        return "filter";
    }
    match s.source_type() {
        "featured" => "star",
        "libraries" => "library",
        "continueWatching" => "play",
        "nextUp" => "history",
        "recommended" => "sparkles",
        "savedView" | "browse" => "filter",
        "recentlyAdded" => "plus",
        "recentlyReleased" => "calendar",
        "topRated" => "fire",
        "random" => "shuffle",
        "watchLater" => "clock",
        "liked" => "heart",
        "genres" | "genre" => "grid",
        "collections" | "collection" => "collection",
        "studio" => "tv",
        "books" => "book",
        "statistics" => "chart",
        "serverStatus" => "devices",
        _ => "list",
    }
}

/// The name of the category a row becomes: its title without what a repeated row puts in it,
/// since the tab stands for every copy; else what its source is called.
fn tab_label(s: &Section) -> String {
    let title = s.props.text("title").replace(" in {each}", "").replace("{each}", "");
    match catalogue::source(s.source_type()) {
        _ if !title.trim().is_empty() => title.trim().into(),
        Some(_) if pinned_views(s) => "Saved views".into(),
        Some(spec) if !spec.label.is_empty() => spec.label.clone(),
        _ => "Featured".into(),
    }
}

/// The grids filter bars drive, which stay grids.
fn filter_targets(list: &[Section]) -> HashSet<String> {
    let own = list.iter().filter(|s| s.component == "FilterBar").map(|s| s.props.text("target").to_owned());
    own.chain(list.iter().flat_map(|s| filter_targets(&s.children))).filter(|t| !t.is_empty()).collect()
}

fn style_list(list: &mut [Section], st: &PageStyle, keep: &HashSet<String>) {
    for s in list {
        match s.component.as_str() {
            "Grid" if keep.contains(&s.id) => {}
            "Grid" | "Shelf" if st.rows_as_lists => to_list(s),
            "Grid" if st.grids_as_rows => {
                s.component = "Shelf".into();
                s.props.remove("columns");
                s.props.entry("seeAll").or_insert("auto".into());
            }
            "Hero" => {
                let title = s.props.text_or("title", "Featured").to_owned();
                match st.hero.as_str() {
                    "billboard" | "banner" => {
                        s.props.insert("style".into(), st.hero.clone().into());
                    }
                    "carousel" => {
                        s.component = "Carousel".into();
                        s.props = object(json!({"title": title, "cardSize": "l"}));
                    }
                    "row" => {
                        s.component = "Shelf".into();
                        s.props = object(json!({"title": title, "seeAll": "never"}));
                        if st.rows_as_lists {
                            to_list(s);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        // A look of flat bands takes no wash of colour behind a header.
        if st.section_style == "band" && matches!(s.component.as_str(), "DetailHeader" | "Banner") {
            s.props.remove("ambient");
        }
        let mut usual = |key: &str, value: &str| {
            if !value.is_empty() {
                s.props.entry(key).or_insert(value.into());
            }
        };
        if matches!(s.component.as_str(), "Shelf" | "Grid" | "Carousel") {
            usual("cardSize", &st.card_size);
        }
        if matches!(s.component.as_str(), "Shelf" | "Grid" | "List" | "Carousel" | "NumberedRow") {
            usual("headingStyle", &st.section_style);
        }
        style_list(&mut s.children, st, keep);
    }
}

fn to_list(s: &mut Section) {
    as_list(s);
    if s.props.text("title").is_empty() {
        s.props.remove("title");
    }
}

/// Makes a row a dense list. Of its own properties it keeps those a list has too, such as what it says when it is
/// empty.
fn as_list(s: &mut Section) {
    s.component = "List".into();
    if let Some(list) = crate::catalogue::component("List") {
        s.props.retain(|name, _| list.props.iter().any(|p| p.name == *name));
    }
    s.props.insert("dense".into(), true.into());
}

/// A television's page with a filter bar over a grid gets a Dock: sort, filters, view and jump to
/// a letter in one row at the foot of the screen, unless the page has one.
pub(crate) fn zoned(mut page: Page, form_factor: &str) -> Page {
    if form_factor == "tv" {
        with_dock(&mut page.sections);
        page.variants.iter_mut().for_each(|v| with_dock(&mut v.sections));
    }
    page
}

fn with_dock(list: &mut Vec<Section>) {
    fn flatten<'a>(list: &'a [Section], out: &mut Vec<&'a Section>) {
        for s in list {
            out.push(s);
            flatten(&s.children, out);
        }
    }
    let mut all = Vec::new();
    flatten(list, &mut all);
    let target = all.iter().filter(|s| s.component == "FilterBar").map(|s| s.props.text("target")).find(|t| !t.is_empty());
    let Some(target) = target.map(str::to_owned) else { return };
    if all.iter().any(|s| s.component == "Dock") || list.last().is_some_and(|s| s.component == "NativeView") {
        return;
    }
    let mut id = "dock".to_owned();
    while all.iter().any(|s| s.id == id) {
        id += "-zone";
    }
    let props = object(json!({"target": target, "controls": ["sort", "filter", "view", "jump"]}));
    list.push(Section { id, component: "Dock".into(), locked: true, props, ..Section::default() });
}

/// The properties written in a `json!` object.
pub(crate) fn object(v: Value) -> Props {
    match v {
        Value::Object(m) => m,
        _ => Props::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_menu_shows_names_or_icons_as_someone_chose() {
        let shell = |nav: &str| Shell { nav: nav.into(), ..Shell::default() };
        let style = |s: &str| RegionPlacements::from([("nav".to_owned(), Placement { style: s.into(), ..Placement::default() })]);
        let of = |nav: &str, s: &str| {
            let out = shell(nav).arranged(&style(s), "desktop");
            (out.nav.clone(), out.size)
        };
        assert_eq!(of("sidebar", "icons"), ("rail".into(), 80));
        assert_eq!(of("railDrawer", "names"), ("sidebar".into(), 240));
        assert_eq!(of("sidebar", "names"), ("sidebar".into(), 0), "as it was");
        assert_eq!(of("topTabs", "icons"), ("topTabs".into(), 0), "a menu on top has no such choice");
    }

    #[test]
    fn the_spotlight_is_as_someone_arranged_it() {
        let section = |c: &str| Section { component: c.into(), ..Section::default() };
        let page = Page { sections: vec![section("Hero"), section("Shelf")], ..Page::default() };
        let placed = |p: Placement| RegionPlacements::from([("hero".to_owned(), p)]);
        let of = |page: Page| page.sections.iter().map(|s| s.component.clone()).collect::<Vec<_>>();

        assert_eq!(styled(page.clone(), None, &RegionPlacements::new()), page);
        let hidden = placed(Placement { visible: Some(false), ..Placement::default() });
        assert_eq!(of(styled(page.clone(), None, &hidden)), ["Shelf"]);
        let row = placed(Placement { style: "row".into(), ..Placement::default() });
        assert_eq!(of(styled(page.clone(), None, &row)), ["Shelf", "Shelf"]);
        let banner = placed(Placement { style: "banner".into(), ..Placement::default() });
        assert_eq!(styled(page, None, &banner).sections[0].props.text("style"), "banner");
    }
}
