// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The app's frame: the menu and the other regions around a page (the server's name, search,
//! You, the clock, the key legend, the status bar and the system dock), laid out here so every
//! app puts them in the same place, as [`crate::Stage`] does the page.
//!
//! [`Frame::new`] measures and places everything once for a menu, a look, a window and a theme.
//! [`Frame::scene`] only paints what is there for the state the app is in: which entry is
//! current, whether a menu, a drawer or a list is open. Places are in points from the top left of
//! the screen, the same points as the page's, which is laid out in [`Frame::page`]: the whole
//! screen, with insets where the frame is.

use crate::scene::{
    Access, Align, Colour, HINTS, HINTS_FADE, HINTS_FOOT, Paint, Piece, Rect, Scene, Scroller, Stop, TextMeasure, TextStyle, Theme,
    Towards, View, When, Window,
};
use crate::{Action, Document, Focus, Layout, Menu, MenuEntry, Placement, Shell, catalogue, profile_for};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use unicode_bidi::{BidiInfo, Level};

mod world;
pub(crate) use world::band_of;

/// WittyMediaServer's logo, as every server gives it: what a badge shows that nobody chose anything for.
/// An app that has the logo itself draws that for this address, so it is there with no server too.
pub const LOGO: &str = "/icon.svg";

wire! {
    /// The server's name as the server sends it: its parts ready to draw, each in its own colour,
    /// so an owner's colouring survives every look and theme.
    ServerName {
        /// The whole name, as it is read out.
        name: String,
        ;
        /// Its parts, in order. None: the whole name in the text colour.
        parts: Vec<NamePart>,
        /// The letters its badge shows, where the owner chose letters. None: its picture.
        mark: String,
        /// The address of the picture its badge shows; WittyMediaServer's own logo when empty.
        picture: String,
    }
}

wire! {
    /// One part of the server's name, in one colour.
    NamePart {
        /// What it says.
        text: String,
        ;
        /// It is in the theme's colour for the name (`brandAccent`).
        accent: bool,
        /// Its own colour; none: the text colour, or the accent.
        color: Option<NameColour>,
        /// It is bold.
        bold: bool,
    }
}

wire! {
    /// The colour of a part of the server's name.
    NameColour {
        /// fg (the text colour), accent (the theme's `brandAccent`), token (a colour of the
        /// theme), static (a colour of its own) or gradient.
        kind: String,
        ;
        /// The theme's colour, for token.
        token: String,
        /// `#rrggbb`, for static.
        hex: String,
        /// The colours from start to end, for gradient.
        stops: Vec<String>,
    }
}

impl ServerName {
    /// A name in the text colour.
    pub fn plain(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// The name run by run, each in one colour: each part, and each letter of a gradient. The
    /// frame draws these, and an editor's preview shows them, so the two can't differ. `Text` and
    /// `Accent` are the theme's `Frame` colours `name` and `brand` (see [`NameHue::colour`]).
    pub fn runs(&self, theme: &Theme) -> Vec<NameRun<'_>> {
        if self.parts.is_empty() {
            return vec![NameRun { text: self.name.as_str(), colour: NameHue::Text, bold: false }];
        }
        let own = |c: &NameColour| match c.kind.as_str() {
            "accent" => NameHue::Accent,
            "token" => NameHue::Own(theme.colour(&c.token)),
            "static" => Colour::parse(&c.hex).map_or(NameHue::Text, NameHue::Own),
            _ => NameHue::Text,
        };
        let mut out = Vec::new();
        for p in &self.parts {
            match p.color.as_ref().filter(|c| c.kind == "gradient" && c.stops.len() > 1) {
                Some(g) => {
                    let stops: Vec<Colour> = g.stops.iter().filter_map(|s| Colour::parse(s)).collect();
                    let last = (p.text.chars().count().max(2) - 1) as f32;
                    for (k, (from, ch)) in p.text.char_indices().enumerate() {
                        let t = k as f32 / last * (stops.len().max(2) - 1) as f32;
                        let a = stops.get(t as usize).copied().unwrap_or_default();
                        let b = stops.get(t as usize + 1).or(stops.last()).copied().unwrap_or_default();
                        let text = &p.text[from..from + ch.len_utf8()];
                        out.push(NameRun { text, colour: NameHue::Own(mix(b, a, t.fract())), bold: p.bold });
                    }
                }
                None => {
                    let colour = match &p.color {
                        Some(c) => own(c),
                        None if p.accent => NameHue::Accent,
                        None => NameHue::Text,
                    };
                    out.push(NameRun { text: p.text.as_str(), colour, bold: p.bold });
                }
            }
        }
        out
    }
}

/// A run of the server's name in one colour, as [`ServerName::runs`] gives it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NameRun<'d> {
    /// What it says.
    pub text: &'d str,
    /// Its colour.
    pub colour: NameHue,
    /// It is bold.
    pub bold: bool,
}

/// A colour of the server's name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NameHue {
    /// The theme's colour for the name: its `Frame` colour `name`.
    Text,
    /// The theme's colour for the name's accent: its `Frame` colour `brand`.
    Accent,
    /// A colour of its own.
    Own(Colour),
}

impl NameHue {
    /// The colour it is in this theme, on a plain bar.
    pub fn colour(self, theme: &Theme) -> Colour {
        match self {
            Self::Text => theme.role("Frame", "name"),
            Self::Accent => theme.role("Frame", "brand"),
            Self::Own(c) => c,
        }
    }
}

/// What the frame is showing now. An app keeps it and changes it as it is used.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct FrameState {
    /// The language the frame says its own words in, where it is not the menu's ([`Menu::language`]): the
    /// app's locale. Empty: the menu's.
    pub language: String,
    /// The ID of the menu entry the page that is open belongs under.
    pub current: String,
    /// The address of the page that is open, which marks the view of a library's drawer it is.
    pub route: String,
    /// An expandable menu (a rail, a television's side menu) is open: while focus or a pointer is
    /// in it.
    pub open: bool,
    /// The library whose drawer is open.
    pub drawer: Option<i64>,
    /// The More list is open.
    pub more: bool,
    /// The group whose list is open, on a bar.
    pub group: String,
    /// The time, as the app writes it in the person's language. Empty: no clock.
    pub clock: String,
    /// The page is scrolled under a bar that lies over it, which then has its own surface.
    pub scrolled: bool,
    /// A module's view that keeps playing in a corner after its page is left. Selecting it
    /// opens its page; closing it clears this, and the app stops the view.
    pub corner: Option<FrameCorner>,
    /// How high the page's dock is when it is at the foot (its [`crate::DockScene`]'s height), so
    /// the corner stands above it. 0: no dock there.
    pub dock: f32,
}

/// A view that keeps playing in a corner of the screen, as a module's `corner` declares it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct FrameCorner {
    /// What plays there, such as "Live TV".
    pub label: String,
    /// The page it plays on, which expanding it opens.
    pub to: String,
    /// Where the person put it: how far from the start edge and from the top of the room it may be
    /// in, each 0 to 1. None: at the foot of the end edge. The app keeps it for the next time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[f32; 2]>,
    /// Its Move button was pressed: the arrow keys move it ([`Frame::nudge_corner`]) until the
    /// button is pressed again, or Back is.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub moving: bool,
}

/// Where the corner is on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerAt {
    /// The whole card: the view, and the row under it with its name and buttons.
    pub card: Rect,
    /// The 16:9 part the app draws the view in, after it paints the frame's scene.
    pub view: Rect,
}

/// How the menu is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A column down one side: sidebar, rail, railDrawer, tvSideMenu.
    Column,
    /// A bar across: topTabs and the top bars of the other looks, tvTopMenu.
    Bar,
    /// A phone's bar of tabs, floating at the foot.
    Tabs,
    /// A headset's pill of tabs under the window.
    Ornament,
}

/// Where the menu is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
    Top,
    Bottom,
}

/// How the tabs of a bar are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finish {
    /// The chosen tab is a tinted pill.
    Pill,
    /// The chosen tab is underlined.
    Under,
    /// A floating pane of glass.
    Gloss,
    /// A cable box's bar: boxed tabs, the chosen one filled.
    Cable,
    /// A satellite box's brushed bar: dark words, bevelled tabs.
    Bevel,
    /// Teletext: capitals over coloured keys.
    Tele,
    /// Words across the middle, the chosen one underlined.
    Cross,
    /// A television's pills.
    Tv,
}

/// Where a region that may be in the menu is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// In the menu, as an entry.
    Nav,
    /// At the end of the bar along the top.
    Top,
    /// A round button over the page.
    Floating,
    /// Not shown.
    Hidden,
}

/// What a place in the frame holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// A menu entry, by its place in the menu.
    Entry(usize),
    /// More, which opens the entries that don't fit.
    More,
    /// A group of entries on a bar, by its first entry.
    Group(usize),
    /// A heading in a column: Libraries, More, or a group's name by its first entry.
    Heading(Head),
    /// The server's name.
    Brand,
    /// The name alone, over the page: beside a closed side menu, which has room for the badge only.
    Name,
    /// The time.
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Head {
    Libraries,
    More,
    Group(usize),
}

/// One thing in the frame and where it is, read from the left.
#[derive(Debug, Clone, Copy)]
struct Slot {
    what: What,
    rect: Rect,
    /// In the menu's column, whose width changes as it opens.
    column: bool,
    /// In the menu's scrolling part.
    scrolls: bool,
    /// Its place among the tabs of a bar, for the colours of teletext keys.
    k: usize,
    /// It is drawn as an icon alone.
    bare: bool,
}

/// The frame laid out for the status bar being there or not.
#[derive(Debug, Clone, Default)]
struct Geom {
    /// The page's insets, read from the left: top, end, bottom, start.
    insets: [f32; 4],
    /// The regions, read from the left.
    parts: Vec<(&'static str, Rect)>,
    status: Option<Rect>,
    strip: Option<Rect>,
    nav: Rect,
    slots: Vec<Slot>,
    /// The entries under More, in order.
    more: Vec<usize>,
    /// The menu's scrolling part and how long its content is.
    scroll: Option<(Rect, f32)>,
    /// Where things at the foot stand on: the top of a bar at the foot, or the safe area.
    foot: f32,
    legend: Option<Rect>,
    float: Option<Rect>,
    /// Where the clock goes when it isn't in a bar.
    clock: Option<Rect>,
}

/// The colours the frame is drawn in.
#[derive(Debug, Clone, Copy, Default)]
struct Ink {
    background: Colour,
    /// What the page itself stands on.
    ground: Colour,
    /// The ground of a page's own bar of buttons.
    dock: Colour,
    surface: Colour,
    text: Colour,
    hint: Colour,
    icon: Colour,
    selected: Colour,
    selected_text: Colour,
    accent: Colour,
    on_accent: Colour,
    border: Colour,
    outline: Colour,
    field: Colour,
    focus: Colour,
    hover: Colour,
    pressed: Colour,
    scrim: Colour,
    on_image: Colour,
    name: Colour,
    brand: Colour,
    danger: Colour,
    success: Colour,
    warning: Colour,
    /// The icon of the current entry on its tint: the accent where that can be told from the tint
    /// (3:1), the current entry's text colour where it can't.
    mark: Colour,
    /// The same on the bar itself, for the looks that underline the current entry.
    mark_plain: Colour,
}

/// What one entry is painted with where it stands.
#[derive(Debug, Clone, Copy)]
struct Tones {
    /// Its name while it isn't the current one.
    text: Colour,
    /// Its name while it is.
    strong: Colour,
    /// Its icon while it isn't.
    icon: Colour,
    /// What is behind the current one.
    tint: Colour,
    /// The current one's icon.
    mark: Colour,
}

/// The type the frame is set in.
#[derive(Debug, Clone, Copy, Default)]
struct Type {
    label: TextStyle,
    small: TextStyle,
    name: TextStyle,
    heading: TextStyle,
    title: TextStyle,
    /// The name under a phone's tab, and how large the icon over it is.
    tab: TextStyle,
    tab_icon: f32,
}

/// A run of the server's name, measured.
#[derive(Debug, Clone)]
struct Run<'d> {
    text: &'d str,
    /// How far from the name's start it is.
    at: f32,
    w: f32,
    /// Its width without the spaces it ends in: what a line that ends with it takes.
    ink: f32,
    /// Its width measured alone, without those spaces.
    own: f32,
    colour: NameHue,
    bold: bool,
    /// Which way it runs within the name.
    level: Level,
}

/// The focus groups of the frame, each `frame.<region>`.
const GROUPS: [&str; 9] = [
    "frame.nav",
    "frame.nav.more",
    "frame.nav.group",
    "frame.nav.drawer",
    "frame.brand",
    "frame.search",
    "frame.profile",
    "frame.systemDock",
    "frame.corner",
];
const NAV: usize = 0;
const MORE: usize = 1;
const GROUP: usize = 2;
const DRAWER: usize = 3;
const BRAND: usize = 4;
const SEARCH: usize = 5;
const PROFILE: usize = 6;
const SYSTEM: usize = 7;
const CORNER: usize = 8;

/// The most columns a list under More stands in.
const COLUMNS: usize = 4;

/// The column each step of a list goes in, and the height of the highest: the fewest columns, `most` of them, in
/// which it fits `room`, and as even as they can be.
fn columns(steps: &[f32], room: f32, most: usize) -> (Vec<usize>, f32) {
    let flow = |limit: f32| {
        let (mut at, mut y, mut high) = (0, 0.0, 0.0f32);
        let of = steps
            .iter()
            .map(|s| {
                if y > 0.0 && y + s > limit + 0.5 {
                    (at, y) = (at + 1, 0.0);
                }
                y += s;
                high = high.max(y);
                at
            })
            .collect::<Vec<usize>>();
        (of, high)
    };
    let all: f32 = steps.iter().sum();
    let count = |of: &[usize]| of.last().map_or(1, |c| c + 1);
    let want = count(&flow(room).0).min(most);
    // The limits worth trying are the heights of every run of steps; growing by the smallest step finds the first that will do.
    let by = steps.iter().copied().fold(f32::INFINITY, f32::min).max(1.0) / 4.0;
    let mut limit = all / want as f32;
    loop {
        let (of, high) = flow(limit);
        if count(&of) <= want || limit >= all {
            return (of, high);
        }
        limit += by;
    }
}

/// The menu and the regions around a page, laid out for one window.
pub struct Frame<'d> {
    menu: &'d Menu,
    /// "More" in the menu's language, as this look writes it.
    more: String,
    server: &'d ServerName,
    window: Window,
    l: Layout,
    ink: Ink,
    ty: Type,
    kind: Kind,
    edge: Edge,
    finish: Finish,
    overlay: bool,
    tv: bool,
    /// A column shows its entries' names while closed.
    named: bool,
    /// The width of the column while it is open, and of a library's drawer: 0 when it has none.
    open_w: f32,
    drawer_w: f32,
    bh: f32,
    pad: f32,
    gap: f32,
    corner: f32,
    ring: (f32, f32),
    /// The room between two rows of a column or a list.
    row_gap: f32,
    /// A television's buttons at the end of its bar are icons alone: the bar is too short for their names.
    bare_cluster: bool,
    /// Search at the end of a bar is a button, not a field: there is no room for one.
    bare_search: bool,
    /// A phone's tab for the notifications says "Alerts": its own name is too long for it.
    alerts: bool,
    search: (Spot, Option<usize>),
    profile: (Spot, Option<usize>),
    legend: bool,
    /// Where the page's dock goes; `None`: it is hidden.
    dock: Option<&'static str>,
    status_on: bool,
    /// The system dock goes at the side, not the foot.
    system_side: bool,
    /// The clock is at the foot, with the key legend.
    clock_dock: bool,
    /// The menu's breadth, as the look gives it.
    size: f32,
    /// How wide each entry's label is.
    widths: Vec<f32>,
    /// Each entry's label, in capitals for teletext keys.
    shout: Vec<String>,
    actions: Vec<Action>,
    views: Vec<Vec<Action>>,
    counts: Vec<String>,
    more_w: f32,
    clock_w: f32,
    name: Vec<Run<'d>>,
    name_w: f32,
    /// Its ground is what the keys at a television's foot stand on, unless a page brings its own.
    theme: Theme,
    mark: String,
    focus: Vec<Vec<Focus>>,
    geoms: [Geom; 2],
    /// The module's world the page is in, whose frame is drawn in place of all the rest.
    world: Option<Box<world::WorldFrame>>,
}

/// The text style of a type role, as a page sets it.
fn style(l: &Layout, theme: &Theme, window: &Window, role: &str, bold: bool) -> TextStyle {
    let size = l.text.get(role).copied().unwrap_or(16) as f32 * window.text_scale;
    let heading = matches!(role, "display" | "heading" | "pageTitle");
    let weight = if bold { "strong" } else { catalogue::theme()["typeRoles"][role]["weight"].as_str().unwrap_or("body") };
    TextStyle {
        size,
        line: (size * if heading { 1.2 } else { 1.35 }).round(),
        weight: theme
            .weights
            .get(weight)
            .copied()
            .unwrap_or(if bold { 600 } else { 400 })
            .saturating_add(if window.bold_text { 200 } else { 0 })
            .min(900),
        family: theme.family(heading),
        italic: false,
    }
}

/// The style of a menu entry while it is the current one, which is what every entry is measured in.
fn heavy(style: &TextStyle, ty: &Type) -> TextStyle {
    TextStyle { weight: ty.name.weight.max(style.weight), ..*style }
}

/// How high what is pressed in the frame is.
fn target(form_factor: &str, line: f32, control: f32, window: &Window) -> f32 {
    let least = match form_factor {
        "tv" => 66.0,
        "phone" | "tablet" | "headset" => 44.0,
        _ => 36.0,
    };
    ((line + 14.0).max(least) * control).round().max(window.min_target)
}

/// One colour laid over another by a share of it, 0 to 1.
fn mix(a: Colour, b: Colour, share: f32) -> Colour {
    let ([r, g, bl, al], [r2, g2, b2, a2]) = (a.parts(), b.parts());
    let m = |x: u8, y: u8| (f32::from(x) * share + f32::from(y) * (1.0 - share)).round() as u32;
    Colour(m(r, r2) << 24 | m(g, g2) << 16 | m(bl, b2) << 8 | m(al, a2))
}

/// A colour that lets some of what is under it through, as it looks on an opaque one.
fn over(top: Colour, under: Colour) -> Colour {
    let share = f32::from(top.parts()[3]) / 255.0;
    Colour(mix(Colour(top.0 | 255), under, share).0 | 255)
}

/// A colour with only this share of itself seen.
fn faint(c: Colour, share: f32) -> Colour {
    Colour(c.0 & !255 | (f32::from(c.parts()[3]) * share).round() as u32)
}

fn clear(c: Colour) -> Colour {
    Colour(c.0 & !255)
}

fn opaque(c: Colour) -> bool {
    c.parts()[3] > 0
}

impl<'d> Frame<'d> {
    /// Lays the frame out once for a menu, the shell of the look (`Menu::shell` or a document's
    /// `layout.shell`), a window, a theme and the server's name.
    pub fn new(
        menu: &'d Menu,
        shell: &Shell,
        window: &Window,
        theme: &Theme,
        server: &'d ServerName,
        measure: &mut dyn TextMeasure,
    ) -> Self {
        let ff = if menu.form_factor.is_empty() { "web" } else { menu.form_factor.as_str() };
        let l = profile_for(ff, "");
        let tv = ff == "tv";
        let role = |r: &str| theme.role("Frame", r);
        let ink = Ink {
            background: role("background"),
            ground: theme.colour("bg"),
            dock: if tv { theme.colour("bg") } else { theme.role("Dock", "background") },
            surface: role("surface"),
            text: role("text"),
            hint: role("hintText"),
            icon: role("icon"),
            selected: role("selected"),
            selected_text: role("selectedText"),
            accent: role("accent"),
            on_accent: role("onAccent"),
            border: role("border"),
            outline: role("outline"),
            field: role("fieldOutline"),
            focus: role("focus"),
            hover: role("hover"),
            pressed: role("pressed"),
            scrim: role("scrim"),
            on_image: role("onImage"),
            name: role("name"),
            brand: role("brand"),
            danger: role("danger"),
            success: role("success"),
            warning: role("warning"),
            mark: Colour::default(),
            mark_plain: Colour::default(),
        };
        let mut ink = ink;
        if window.high_contrast {
            // More contrast: every word as strong as the current one, and hairlines as strong as outlines.
            ink.text = ink.selected_text;
            ink.icon = ink.selected_text;
            ink.hint = role("text");
            ink.border = ink.outline;
        }
        let told = |c: Colour, on: Colour| if c.contrast(on) >= 3.0 { c } else { ink.selected_text };
        ink.mark = told(ink.accent, over(ink.selected, ink.background));
        ink.mark_plain = told(ink.accent, ink.background);
        // A spacious look (Big picture, Paper) sets its menu a size larger and gives it taller targets:
        // the design's density steps, the same the pages are spaced by.
        let roomy = catalogue::density(&shell.experience) == "spacious";
        let control = if roomy { 1.125 } else { 1.0 };
        let (body, title) = (style(&l, theme, window, "body", false), style(&l, theme, window, "title", false));
        // A phone's tabs stand side by side in a fixed width, so their words grow less than the rest.
        let capped = Window { text_scale: window.text_scale.min(1.3), ..window.clone() };
        let ty = Type {
            label: if roomy { TextStyle { weight: body.weight, ..title } } else { body },
            small: style(&l, theme, window, "caption", false),
            name: style(&l, theme, window, "title", true),
            heading: style(&l, theme, window, "heading", false),
            title,
            tab: style(&l, theme, &capped, "caption", false),
            tab_icon: style(&l, theme, &capped, "body", false).line,
        };
        let wire = catalogue::wire(&shell.experience).map(|x| &x[ff]);
        let wired = |key: &str| wire.and_then(|w| w[key].as_str()).unwrap_or("");
        let (kind, finish) = match shell.nav.as_str() {
            "sidebar" | "rail" | "railDrawer" | "tvSideMenu" => (Kind::Column, Finish::Pill),
            "bottomTabs" => (Kind::Tabs, Finish::Pill),
            "ornamentTabs" => (Kind::Ornament, Finish::Pill),
            "floatingGlassBar" => (Kind::Bar, Finish::Gloss),
            "cableBar" => (Kind::Bar, Finish::Cable),
            "bevelBar" => (Kind::Bar, Finish::Bevel),
            "teleKeys" => (Kind::Bar, Finish::Tele),
            "crossbar" => (Kind::Bar, Finish::Cross),
            "tvTopMenu" => (Kind::Bar, Finish::Tv),
            _ if wired("style") == "under" => (Kind::Bar, Finish::Under),
            _ => (Kind::Bar, Finish::Pill),
        };
        let placed =
            |id: &str| shell.placements.get(id).cloned().unwrap_or_else(|| Placement { visible: Some(true), ..Placement::default() });
        let shows = |p: &Placement| p.visible != Some(false);
        let nav_at = placed("nav").position;
        let edge = match kind {
            Kind::Column if nav_at == "end" => Edge::End,
            Kind::Column => Edge::Start,
            Kind::Bar if nav_at == "bottom" => Edge::Bottom,
            Kind::Bar => Edge::Top,
            _ if nav_at == "top" => Edge::Top,
            _ => Edge::Bottom,
        };
        let spot = |id: &str| {
            let p = placed(id);
            match p.position.as_str() {
                _ if !shows(&p) => Spot::Hidden,
                "top" => Spot::Top,
                "floating" => Spot::Floating,
                _ => Spot::Nav,
            }
        };
        let entry = |f: &dyn Fn(&MenuEntry) -> bool| menu.items.iter().position(f);
        let search = (spot("search"), entry(&|e| e.page == "search" || e.id == "search"));
        let profile = (spot("profile"), entry(&|e| e.screen == "profiles"));
        let brand = placed("brand");
        let brand_at = match brand.position.as_str() {
            _ if !shows(&brand) => "",
            "" => match wired("brand") {
                "centre" => "center",
                "top" => "top",
                _ => "start",
            },
            p => p,
        };
        let clock = placed("clock");
        // A games world covers a handheld's own status bar in all but name: its row at the top has the time.
        let handheld_games = matches!(ff, "phone" | "tablet") && shell.world.as_ref().is_some_and(|world| world.id == "games");
        let clock_at = if handheld_games {
            "top"
        } else if shows(&clock) && matches!(ff, "tv" | "headset") {
            if clock.position == "dock" { "dock" } else { "top" }
        } else {
            ""
        };
        let dock = placed("dock");
        let dock_at = match dock.position.as_str() {
            _ if !shows(&dock) => None,
            "top" => Some("top"),
            "side" => Some("side"),
            _ => Some("bottom"),
        };
        let status = placed("statusBar");
        let system = placed("systemDock");
        let pad = l.space("s") as f32;
        let gap = l.space("m") as f32;
        let bh = target(ff, ty.label.line, control, window);
        let size = (shell.size as f32 * control).round();
        let xs = l.space("xs") as f32;
        let ts = window.text_scale.max(1.0);
        let most = window.width * 0.45;
        let named = shell.nav == "sidebar";
        let expands = matches!(shell.nav.as_str(), "rail" | "railDrawer" | "tvSideMenu");
        let open_w = if expands { (if shell.open > 0 { shell.open as f32 } else { size * 3.0 } * ts).min(most) } else { 0.0 };
        let drawer_w = if shell.drawer > 0 { (shell.drawer as f32 * ts).min(most) } else { 0.0 };
        let wide = |m: &mut dyn TextMeasure, text: &str, s: &TextStyle| m.measure(text, s, f32::INFINITY, 1).width.ceil();
        let shout: Vec<String> =
            menu.items.iter().map(|e| if finish == Finish::Tele { e.label.to_uppercase() } else { String::new() }).collect();
        // An entry is drawn heavier while it is the current one, so each has the room of that.
        let label_style = heavy(if finish == Finish::Cross { &ty.title } else { &ty.label }, &ty);
        let widths: Vec<f32> =
            menu.items.iter().zip(&shout).map(|(e, up)| wide(measure, if up.is_empty() { &e.label } else { up }, &label_style)).collect();
        let group_w: Vec<f32> = menu
            .items
            .iter()
            .enumerate()
            .map(|(i, e)| {
                if !e.group.is_empty() && (i == 0 || menu.items[i - 1].group != e.group) {
                    wide(measure, &e.group, &label_style)
                } else {
                    0.0
                }
            })
            .collect();
        let more = crate::words::word(&menu.language, "more");
        let more = if finish == Finish::Tele { more.to_uppercase() } else { more.to_owned() };
        let more_label = wide(measure, &more, &label_style);
        // The server's name, run by run, measured.
        let mut name = Vec::new();
        let mut at = 0.0;
        let runs = server.runs(theme);
        let whole: String = runs.iter().map(|r| r.text).collect();
        let bidi = BidiInfo::new(&whole, None);
        let name_level = bidi.paragraphs.first().map_or(Level::ltr(), |p| p.level);
        let mut from = 0;
        // The name is set as one line: a part is where the line has got to after all that is before it, and not after
        // the widths of the parts, each rounded up. A line begins anew where the weight changes.
        let (mut line, mut line_at, mut bold) = (0, 0.0, None);
        for r in runs {
            if bold.replace(r.bold) != Some(r.bold) {
                (line, line_at) = (from, at);
            }
            let style = if r.bold { TextStyle { weight: ty.name.weight.max(700), ..ty.name } } else { ty.name };
            // Cut where the direction changes: the space before a Latin word in a Hebrew name belongs to the name.
            // And after each word, so a name too long for its room breaks or ends between words.
            let level_at = |k: usize| bidi.levels.get(from + k).copied().unwrap_or(name_level);
            let mut start = 0;
            for (k, ch) in r.text.char_indices() {
                let next = k + ch.len_utf8();
                let level = level_at(start);
                let word_ends = ch == ' ' && !r.text[next..].starts_with(' ');
                if next < r.text.len() && level_at(next) == level && !word_ends {
                    continue;
                }
                let text = &r.text[start..next];
                let mut to = |k: usize| (line_at + measure.measure(&whole[line..from + k], &style, f32::INFINITY, 1).width).max(at);
                let end = to(next);
                let ink = to(start + text.trim_end_matches(' ').len()) - at;
                let own = wide(measure, text.trim_end_matches(' '), &style);
                name.push(Run { text, at, w: end - at, ink: ink.max(own), own, colour: r.colour, bold: r.bold, level });
                at = end;
                start = next;
            }
            from += r.text.len();
        }
        let name_w = name.last().map_or(0.0, |last| at.max(last.at + last.ink));
        let action = |e: &MenuEntry| {
            if e.kind == "native" && !e.screen.is_empty() { Action::native(e.screen.clone()) } else { Action::navigate(e.route.clone()) }
        };
        let actions = menu.items.iter().map(action).collect();
        let views = menu
            .items
            .iter()
            .map(|e| e.drawer.iter().flat_map(|d| &d.views).map(|v| Action::navigate(v.route.clone())).collect())
            .collect();
        let counts = menu
            .items
            .iter()
            .map(|e| match e.drawer.as_ref().map_or(0, |d| d.count) {
                0 => String::new(),
                1 => "1 title".into(),
                n => format!("{n} titles"),
            })
            .collect();
        let most_views = menu.items.iter().map(|e| e.drawer.as_ref().map_or(0, |d| d.views.len())).max().unwrap_or(0);
        let sizes = [menu.items.len() + 3, menu.items.len(), menu.items.len(), most_views, 1, 1, 1, 7, 3];
        let focus = sizes
            .iter()
            .zip(GROUPS)
            .map(|(n, g)| (1..=*n as u32).map(|order| Focus { order, group: g.into(), default: false }).collect())
            .collect();
        // The widest a time gets, in digits and in halves of the day, and a little over: a clock that is cut
        // off says nothing.
        // A handheld's may have how full it is after it.
        let after = if handheld_games { " · 100%" } else { "" };
        let clock_w = ["00:00 PM", "00:00 AM", "04:44 AM"]
            .iter()
            .map(|s| wide(measure, &format!("{s}{after}"), &ty.label))
            .fold(0.0, f32::max)
            .ceil()
            + 2.0;
        let mut f = Self {
            menu,
            more,
            server,
            window: window.clone(),
            ink,
            ty,
            kind,
            edge,
            finish,
            overlay: shell.overlay,
            tv,
            named,
            open_w,
            drawer_w: if expands { drawer_w } else { 0.0 },
            bh,
            pad,
            gap,
            corner: theme.corner("button"),
            ring: theme.focus_ring(tv, window),
            row_gap: xs,
            bare_cluster: false,
            bare_search: false,
            alerts: false,
            search,
            profile,
            legend: tv && shows(&placed("legend")),
            dock: dock_at,
            status_on: status.visible == Some(true),
            system_side: system.position == "side",
            clock_dock: clock_at == "dock",
            size,
            widths: Vec::new(),
            shout,
            actions,
            views,
            counts,
            more_w: 0.0,
            clock_w: if clock_at.is_empty() { 0.0 } else { clock_w },
            name,
            name_w,
            theme: theme.clone(),
            mark: server.mark.clone(),
            focus,
            geoms: [Geom::default(), Geom::default()],
            world: None,
            l,
        };
        if let Some(world) = &shell.world {
            f.world = Some(Box::new(f.world_frame(world, &shell.nav, measure)));
            return f;
        }
        f.widths = widths;
        let plan = Plan { brand_at, clock_at, group_w, more_label, overflow_scroll: menu.overflow == "scroll" };
        f.geoms = [f.geom(false, &plan), f.geom(true, &plan)];
        f.fit_tabs(measure);
        let more_w = f.geoms.iter().flat_map(|g| &g.more).map(|i| f.widths[*i]).fold(more_label, f32::max);
        f.more_w = (more_w + f.bh * 2.0).min(f.window.width - 2.0 * f.gap);
        f
    }
}

impl Frame<'_> {
    /// No name in a phone's tabs is cut: where the longest doesn't fit, all are written one step smaller, and where that
    /// isn't enough "Notifications" is "Alerts".
    fn fit_tabs(&mut self, measure: &mut dyn TextMeasure) {
        if self.kind != Kind::Tabs {
            return;
        }
        let slots = &self.geoms[0].slots;
        let tabs = || slots.iter().filter(|s| !s.bare && matches!(s.what, What::Entry(_) | What::More));
        let room = tabs().map(|s| s.rect.w).fold(f32::MAX, f32::min) - 4.0;
        let names: Vec<(bool, &str)> = tabs()
            .map(|s| match s.what {
                What::Entry(i) => {
                    let e = &self.menu.items[i];
                    let name = if self.shout[i].is_empty() { &e.label } else { &self.shout[i] };
                    (is_alerts(e), name.as_str())
                }
                _ => (false, self.word("more")),
            })
            .collect();
        let mut longest = |style: &TextStyle, but_alerts: bool| {
            names.iter().filter(|(a, _)| !(but_alerts && *a)).map(|(_, n)| wide(measure, n, style)).fold(0.0, f32::max)
        };
        if longest(&self.ty.tab, false) <= room {
            return;
        }
        let small = TextStyle { size: self.ty.tab.size * 0.86, ..self.ty.tab.clone() };
        let alerts = longest(&small, false) > room;
        self.ty.tab = small;
        self.alerts = alerts;
    }
}

/// How wide words are on one line.
fn wide(measure: &mut dyn TextMeasure, text: &str, style: &TextStyle) -> f32 {
    measure.measure(text, style, f32::INFINITY, 1).width.ceil()
}

/// Whether an entry is the page of what the server has to say.
fn is_alerts(e: &MenuEntry) -> bool {
    e.id == "notifications" || e.page == "notifications"
}

/// What the layout is worked out from.
struct Plan<'a> {
    brand_at: &'a str,
    clock_at: &'a str,
    group_w: Vec<f32>,
    more_label: f32,
    overflow_scroll: bool,
}

impl<'d> Frame<'d> {
    /// One of the frame's own words, in the menu's language.
    fn word(&self, id: &str) -> &'static str {
        crate::words::word(&self.menu.language, id)
    }

    /// The safe area, read from the left: top, end, bottom, start.
    fn safe(&self) -> [f32; 4] {
        let s = &self.l.safe_area;
        let own = [s.top, s.right, s.bottom, s.left].map(|v| v as f32);
        let [t, r, b, l] = std::array::from_fn::<f32, 4, _>(|i| own[i].max(self.window.insets[i]));
        if self.window.right_to_left { [t, l, b, r] } else { [t, r, b, l] }
    }

    fn is_search(&self, i: usize) -> bool {
        self.search.1 == Some(i)
    }

    fn kept(&self, i: usize) -> bool {
        self.is_search(i) || self.menu.items[i].id == "home"
    }

    fn is_profile(&self, i: usize) -> bool {
        self.profile.1 == Some(i)
    }

    /// Whether an entry is drawn in the menu itself, not moved out of it to the top or hidden.
    fn in_nav(&self, i: usize) -> bool {
        !(self.is_search(i) && self.search.0 != Spot::Nav || self.is_profile(i) && self.profile.0 != Spot::Nav)
    }

    /// The width of a tab with a label.
    fn tab_w(&self, label: f32, icon: bool) -> f32 {
        let side = (self.bh * 0.4).round();
        let wide = match self.finish {
            Finish::Tele | Finish::Cross => (label + 2.0 * side).ceil(),
            _ => (label + 2.0 * side + if icon { self.ty.label.line + self.bh * 0.2 } else { 0.0 }).ceil(),
        };
        wide.max(self.window.min_target)
    }

    /// Lays the frame out, with the status bar or without.
    fn geom(&mut self, status: bool, p: &Plan<'_>) -> Geom {
        let (w, h) = (self.window.width, self.window.height);
        let [st, se, sb, ss] = self.safe();
        let mut g = Geom::default();
        let mut top = 0.0;
        let mut safe_top = st;
        if status {
            let r = Rect::new(0.0, 0.0, w, st + self.bh.max(self.ty.name.line) + 2.0 * self.pad);
            g.status = Some(r);
            g.parts.push(("statusBar", r));
            top = r.h;
            safe_top = 0.0;
        }
        let strip_h = self.bh.max(self.ty.name.line) + 2.0 * self.pad;
        let brand = p.brand_at;
        let tops: Vec<usize> = [self.search, self.profile].iter().filter(|(s, _)| *s == Spot::Top).filter_map(|(_, i)| *i).collect();
        // The entries in the menu itself: main, at its end, and under More.
        let mut main = Vec::new();
        let mut end = Vec::new();
        let mut more = Vec::new();
        for (i, e) in self.menu.items.iter().enumerate().filter(|(i, _)| self.in_nav(*i)) {
            let library = e.params.contains_key("library") || e.id == "collections";
            match e.placement.as_str() {
                "more" if self.kind == Kind::Column && library || self.kept(i) => main.push(i),
                "more" => more.push(i),
                "end" if self.kind != Kind::Tabs => end.push(i),
                _ => main.push(i),
            }
        }
        let mut foot = h - sb;
        let mut insets = [st, se, sb, ss];
        match self.kind {
            Kind::Column => {
                // The page starts under a module's status row.
                insets[0] = insets[0].max(top);
                let inner = if self.named { (self.window.width * 0.45).min(self.named_w()) } else { self.rail_w() };
                let side = if self.edge == Edge::Start { ss } else { se };
                let cw = side + inner;
                let x = if self.edge == Edge::Start { 0.0 } else { w - cw };
                let col = Rect::new(x, top, cw, h - top);
                g.nav = col;
                g.parts.push(("nav", col));
                let (cx, cwi) = (if self.edge == Edge::Start { side } else { x }, inner);
                let row = |y: f32, what: What, scrolls: bool| Slot {
                    what,
                    rect: Rect::new(cx + self.pad, y, cwi - 2.0 * self.pad, self.bh),
                    column: true,
                    scrolls,
                    k: 0,
                    bare: false,
                };
                let mut y = top + safe_top + self.pad;
                if !brand.is_empty() {
                    // The row is as high as the name is where the menu shows it: as it stands, or opened.
                    let shown = if self.named { inner } else { self.open_w.max(inner) };
                    let (_, high) = self.brand_size(shown - 2.0 * self.pad, strip_h - 2.0 * self.pad);
                    g.slots.push(Slot { rect: Rect::new(cx + self.pad, y, cwi - 2.0 * self.pad, high), ..row(y, What::Brand, false) });
                    y += high + 2.0 * self.pad;
                }
                // The end entries stand at the foot; the rest scroll above them when they don't fit.
                let foot_top = h - sb - self.pad - end.len() as f32 * (self.bh + self.row_gap);
                let start = y;
                let heading_h = self.ty.small.line + self.gap;
                let mut rows = Vec::new();
                let mut seen_group = "";
                let mut libraries = false;
                for &i in &main {
                    let e = &self.menu.items[i];
                    if !e.group.is_empty() && e.group != seen_group {
                        seen_group = &e.group;
                        rows.push((What::Heading(Head::Group(i)), y));
                        y += heading_h;
                    } else if e.group.is_empty() && !libraries && e.params.contains_key("library") {
                        libraries = true;
                        rows.push((What::Heading(Head::Libraries), y));
                        y += heading_h;
                    }
                    rows.push((What::Entry(i), y));
                    y += self.bh + self.row_gap;
                }
                if self.tv && !more.is_empty() {
                    // A remote goes through few of them: the rest is one press away, in a list beside the menu.
                    rows.push((What::More, y));
                    y += self.bh + self.row_gap;
                } else if !more.is_empty() {
                    rows.push((What::Heading(Head::More), y));
                    y += heading_h;
                    for &i in &more {
                        rows.push((What::Entry(i), y));
                        y += self.bh + self.row_gap;
                    }
                }
                let scrolls = y > foot_top;
                if scrolls {
                    // It begins and ends a little beyond its rows, so that the ring of the first and the last isn't cut.
                    let room = self.pad;
                    g.scroll = Some((Rect::new(x, start - room, cw, foot_top - start + room), y - start + 2.0 * room));
                }
                for (what, y) in rows {
                    let mut s = row(y, what, scrolls);
                    if let What::Heading(_) = what {
                        s.rect.h = heading_h;
                    }
                    g.slots.push(s);
                }
                for (k, &i) in end.iter().enumerate() {
                    g.slots.push(row(foot_top + k as f32 * (self.bh + self.row_gap), What::Entry(i), false));
                }
                // Where pages keep no margin of their own (a television's safe area), the frame keeps one.
                let room = cw + if self.l.safe_area.left > 0 { self.gap } else { 0.0 };
                if self.edge == Edge::Start {
                    insets[3] = insets[3].max(room);
                } else {
                    insets[1] = insets[1].max(room);
                }
                // Search and You, moved to the top, are at the end of a bar over the page.
                // So is the server's name while the menu has no room for it: it is always there, whole.
                let named_top = !self.named && !brand.is_empty();
                if !tops.is_empty() || named_top {
                    let sx = if self.edge == Edge::Start { cw } else { 0.0 };
                    let from = sx + (if self.edge == Edge::Start { 0.0 } else { ss }) + self.gap;
                    let clock = if p.clock_at == "top" { self.clock_w + self.gap } else { 0.0 };
                    // The name has what the buttons and the clock leave, on two lines if one won't do.
                    let right = sx + w - cw - (if self.edge == Edge::Start { se } else { 0.0 }) - self.gap;
                    let left_of = right - tops.iter().map(|i| self.cluster_w(*i) + self.pad).sum::<f32>();
                    let room = (left_of - clock - from).max(0.0);
                    let mut name_h = self.bh;
                    let mut name_w = 0.0;
                    if named_top {
                        (name_w, name_h) = self.name_size(room, self.bh);
                    }
                    let strip = Rect::new(sx, top, w - cw, safe_top + strip_h + name_h - self.bh);
                    g.strip = Some(strip);
                    g.parts.push(("brand", strip));
                    let mut ex = strip.x + strip.w - (if self.edge == Edge::Start { se } else { 0.0 }) - self.gap;
                    for &i in tops.iter().rev() {
                        let bw = self.cluster_w(i);
                        ex -= bw;
                        g.slots.push(Slot {
                            what: What::Entry(i),
                            rect: Rect::new(ex, top + safe_top + self.pad, bw, self.bh),
                            column: false,
                            scrolls: false,
                            k: 0,
                            bare: !self.tv,
                        });
                        ex -= self.pad;
                    }
                    if named_top {
                        g.slots.push(Slot {
                            what: What::Name,
                            rect: Rect::new(from, top + safe_top + self.pad, name_w, name_h),
                            column: false,
                            scrolls: false,
                            k: 0,
                            bare: false,
                        });
                    }
                    insets[0] = insets[0].max(strip.y + strip.h);
                }
                if p.clock_at == "top" {
                    let r = Rect::new(
                        w - se - self.clock_w - self.gap,
                        top + (st.max(self.ty.label.line) - self.ty.label.line) / 2.0,
                        self.clock_w,
                        self.ty.label.line,
                    );
                    g.clock = Some(r);
                }
                g.more = more;
            }
            Kind::Bar => {
                let bar_h = self.size.max(self.bh + 2.0 * self.l.space("xs") as f32);
                // The server's name in a row of its own above the bar: at the top, in the middle,
                // or always when the bar is at the foot. Also where the bar can't hold it whole: on a
                // phone when it needs more than its three tenths.
                let beside: usize = end.len() + tops.iter().filter(|i| !end.contains(i)).count();
                let clock = if p.clock_at == "top" { self.clock_w + self.gap } else { 0.0 };
                // Home and Search are never under More: at the least each is its icon.
                let icon_w = self.bh.max(self.window.min_target);
                // A television's name goes on a line of its own last: before that You alone stands at the end, and More is
                // its icon.
                let (beside, more_w) = if self.tv { (beside.min(1), icon_w) } else { (beside, self.tab_w(p.more_label, true)) };
                let room = w - ss - se - 5.0 * self.gap - beside as f32 * (self.bh + self.pad) - clock - more_w;
                let keeps: Vec<usize> = main.iter().copied().filter(|i| self.kept(*i)).collect();
                let kept_least = keeps.len() as f32 * (icon_w + self.pad);
                let short = w < 600.0 && self.brand_w() > w * 0.3 || self.fit_name(room - kept_least - self.brand_extra(), self.bh).2;
                let strip = !brand.is_empty() && (brand != "start" || self.edge == Edge::Bottom || short);
                let mut y = top;
                if strip {
                    let (bw, high) = self.brand_size(w - ss - se - 2.0 * self.gap, strip_h - 2.0 * self.pad);
                    let r = Rect::new(0.0, top, w, safe_top + high + 2.0 * self.pad);
                    g.strip = Some(r);
                    g.parts.push(("brand", r));
                    let bx = if brand == "center" { (w - bw) / 2.0 } else { ss + self.gap };
                    g.slots.push(Slot {
                        what: What::Brand,
                        rect: Rect::new(bx, top + safe_top + self.pad, bw, high),
                        column: false,
                        scrolls: false,
                        k: 0,
                        bare: false,
                    });
                    y = r.y + r.h;
                    safe_top = 0.0;
                }
                let bar = if self.edge == Edge::Bottom {
                    let r = Rect::new(0.0, h - sb - bar_h, w, bar_h + sb);
                    foot = r.y;
                    r
                } else if self.finish == Finish::Gloss {
                    Rect::new(ss + self.gap, y + safe_top + self.pad, w - ss - se - 2.0 * self.gap, bar_h)
                } else {
                    Rect::new(0.0, y, w, safe_top + bar_h)
                };
                g.nav = bar;
                g.parts.push(("nav", bar));
                let row_y = if self.edge == Edge::Bottom || self.finish == Finish::Gloss { bar.y } else { y + safe_top };
                let ty = row_y + (bar_h - self.bh) / 2.0;
                let gloss = self.finish == Finish::Gloss;
                let mut x = if gloss { bar.x + self.gap } else { ss + self.gap };
                let mut ex = if gloss { bar.x + bar.w - self.gap } else { w - se - self.gap };
                // The end of the bar: the clock in the corner, You next to it, then the other end entries and search.
                let mut cluster: Vec<usize> = end.clone();
                for i in tops.iter().copied() {
                    if !cluster.contains(&i) {
                        cluster.push(i);
                    }
                }
                cluster.sort_by_key(|i| (self.is_profile(*i), *i));
                let mut more_tab = self.tab_w(p.more_label, true);
                // What the tabs need at the least: one of them and More.
                let named: f32 = keeps.iter().map(|i| self.tab_w(self.widths[*i], true) + self.pad).sum();
                let first_tab = main.first().map_or(0.0, |i| self.tab_w(self.widths[*i], true)).max(named);
                let least_tabs = first_tab + more_tab + 2.0 * self.pad + self.gap;
                let has_brand = !strip && !brand.is_empty();
                let brand_least = if has_brand { self.brand_w() + self.gap } else { 0.0 };
                let clock_w = if p.clock_at == "top" { self.clock_w + self.gap } else { 0.0 };
                // The server's name is whole before anything else is beside it but Home, Search and More: what else stands
                // at the end goes under More too, You last. A menu that scrolls takes them in.
                self.bare_cluster = self.tv;
                self.bare_search = false;
                let first = if has_brand { self.brand_w() + self.gap } else { 0.0 };
                let mut bare_more = false;
                loop {
                    let ends: f32 = cluster.iter().map(|i| self.cluster_w(*i) + self.pad).sum();
                    if first + kept_least + more_tab + self.gap <= ex - x - clock_w - ends {
                        break;
                    }
                    if !self.bare_search && !self.tv && cluster.iter().any(|i| self.is_search(*i)) {
                        self.bare_search = true;
                        continue;
                    }
                    let last = (0..cluster.len()).rev().filter(|k| !self.is_search(cluster[*k]));
                    if let Some(k) = last.min_by_key(|k| self.is_profile(cluster[*k])) {
                        if self.tv && !bare_more && self.is_profile(cluster[k]) {
                            bare_more = true;
                            more_tab = icon_w;
                            continue;
                        }
                        let i = cluster.remove(k);
                        if p.overflow_scroll {
                            main.push(i)
                        } else {
                            more.push(i)
                        }
                        continue;
                    }
                    // Then More is its icon, and the name is written smaller or in two lines.
                    bare_more = true;
                    more_tab = icon_w;
                    break;
                }
                more.sort_unstable();
                // Judged with their names, whatever the layout before this one found.
                self.bare_cluster = false;
                let named_end: f32 = cluster.iter().map(|i| self.cluster_w(*i) + self.pad).sum();
                // A television names its buttons at the end while the name and a tab still fit beside them.
                self.bare_cluster = self.tv && ex - x - named_end - clock_w < brand_least + least_tabs;
                if p.clock_at == "top" {
                    ex -= self.clock_w;
                    g.slots.push(Slot {
                        what: What::Clock,
                        rect: Rect::new(ex, ty, self.clock_w, self.bh),
                        column: false,
                        scrolls: false,
                        k: 0,
                        bare: false,
                    });
                    ex -= self.gap;
                }
                for &i in cluster.iter().rev() {
                    let bw = self.cluster_w(i);
                    ex -= bw;
                    g.slots.push(Slot {
                        what: What::Entry(i),
                        rect: Rect::new(ex, ty, bw, self.bh),
                        column: false,
                        scrolls: false,
                        k: 0,
                        bare: !self.tv || self.bare_cluster,
                    });
                    ex -= self.pad;
                }
                if has_brand {
                    // The name comes before the tabs: it has all the room but a tab's and More's. Where it can't be
                    // whole beside those, they are icons.
                    let whole = self.brand_w();
                    let free = ex - x - self.gap;
                    let bw = if whole <= free - least_tabs { whole } else { whole.min(free - kept_least - more_tab) }.max(0.0);
                    g.slots.push(Slot {
                        what: What::Brand,
                        rect: Rect::new(x, ty, bw, self.bh),
                        column: false,
                        scrolls: false,
                        k: 0,
                        bare: false,
                    });
                    x += bw + self.gap;
                }
                // The tabs: as many as fit, the rest under More; or all of them, scrolling.
                let room = (ex - x).max(0.0);
                let tabs = self.collapse(&main);
                // Which of the tabs that always stay are icons alone: none, Search, or Home too.
                let is_bare =
                    |t: &What, bare: usize| matches!(*t, What::Entry(i) if self.kept(i) && (bare > 1 || bare > 0 && self.is_search(i)));
                let mut bare = 0;
                let tab_w = |t: &What, bare: usize| match *t {
                    What::Entry(_) if is_bare(t, bare) => icon_w,
                    What::Entry(i) => self.tab_w(self.widths[i], true),
                    What::Group(i) => self.tab_w(p.group_w[i], false),
                    _ => 0.0,
                };
                let all: f32 = tabs.iter().map(|t| tab_w(t, 0) + self.pad).sum::<f32>() - self.pad;
                let mut shown = tabs.clone();
                let mut scroll = false;
                if p.overflow_scroll && all > room {
                    scroll = true;
                } else if all > room || !more.is_empty() {
                    let stays = |t: &What| matches!(*t, What::Entry(i) if self.kept(i));
                    let least = |bare: usize| tabs.iter().filter(|t| stays(t)).map(|t| tab_w(t, bare) + self.pad).sum::<f32>();
                    while bare < 2 && least(bare) + more_tab > room {
                        bare += 1;
                    }
                    // Their room is kept whatever stands before them.
                    let mut used = least(bare);
                    let mut full = false;
                    let mut left = Vec::new();
                    shown.clear();
                    for t in &tabs {
                        let tw = tab_w(t, bare) + self.pad;
                        if stays(t) {
                            shown.push(*t);
                        } else if full || used + tw + more_tab > room {
                            full = true;
                            left.push(*t);
                        } else {
                            used += tw;
                            shown.push(*t);
                        }
                    }
                    if !left.is_empty() {
                        for t in &left {
                            match *t {
                                What::Entry(i) => more.push(i),
                                What::Group(first) => {
                                    let group = &self.menu.items[first].group;
                                    for (i, e) in self.menu.items.iter().enumerate() {
                                        if e.group == *group && main.contains(&i) {
                                            more.push(i);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        more.sort_by_key(|i| *i);
                    }
                }
                let total: f32 =
                    shown.iter().map(|t| tab_w(t, bare) + self.pad).sum::<f32>() + if more.is_empty() { 0.0 } else { more_tab + self.pad };
                // A cross bar's words are in the middle of the screen, under the name, while they are clear of the ends.
                let across = total - self.pad;
                let middle = (w - across) / 2.0;
                let mut tx = match self.finish {
                    Finish::Cross if middle >= x && middle + across <= ex => middle,
                    Finish::Cross => x + ((room - across).max(0.0) / 2.0),
                    _ => x,
                };
                let start_x = tx;
                for (k, t) in shown.iter().enumerate() {
                    let tw = tab_w(t, bare);
                    let bare = is_bare(t, bare);
                    g.slots.push(Slot { what: *t, rect: Rect::new(tx, ty, tw, self.bh), column: false, scrolls: scroll, k, bare });
                    tx += tw + self.pad;
                }
                if scroll {
                    g.scroll = Some((Rect::new(start_x, bar.y, room, bar.h), tx - start_x - self.pad));
                }
                if !more.is_empty() {
                    g.slots.push(Slot {
                        what: What::More,
                        rect: Rect::new(tx, ty, more_tab, self.bh),
                        column: false,
                        scrolls: false,
                        k: shown.len(),
                        bare: bare_more,
                    });
                }
                if self.edge == Edge::Bottom {
                    insets[2] = insets[2].max(h - bar.y);
                } else {
                    insets[0] = insets[0].max(bar.y + bar.h);
                }
                if let Some(s) = g.strip {
                    insets[0] = insets[0].max(s.y + s.h);
                }
                g.more = more;
            }
            Kind::Tabs | Kind::Ornament => {
                // The server's name, search and You in a row at the top.
                let strip = !brand.is_empty() || !tops.is_empty() || p.clock_at == "top";
                if strip {
                    let taken: f32 = tops.iter().map(|i| self.cluster_w(*i) + self.pad).sum::<f32>()
                        + if p.clock_at == "top" { self.clock_w + self.gap } else { 0.0 };
                    let free = w - ss - se - 2.0 * self.gap - if taken > 0.0 { taken + self.gap } else { 0.0 };
                    // In the middle it keeps clear of the buttons at the end on both sides.
                    let room = if brand == "center" && self.brand_w() <= free - taken { free - taken } else { free };
                    let (bw, high) = self.brand_size(room.max(0.0), strip_h - 2.0 * self.pad);
                    let r = Rect::new(0.0, top, w, safe_top + high + 2.0 * self.pad);
                    g.strip = Some(r);
                    g.parts.push(("brand", r));
                    let row_y = top + safe_top + self.pad;
                    if !brand.is_empty() {
                        let bx = if brand == "center" && bw <= free - taken { (w - bw) / 2.0 } else { ss + self.gap };
                        g.slots.push(Slot {
                            what: What::Brand,
                            rect: Rect::new(bx, row_y, bw, high),
                            column: false,
                            scrolls: false,
                            k: 0,
                            bare: false,
                        });
                    }
                    let mut ex = w - se - self.gap;
                    for &i in tops.iter().rev() {
                        let bw = self.cluster_w(i);
                        ex -= bw;
                        g.slots.push(Slot {
                            what: What::Entry(i),
                            rect: Rect::new(ex, row_y, bw, self.bh),
                            column: false,
                            scrolls: false,
                            k: 0,
                            bare: true,
                        });
                        ex -= self.pad;
                    }
                    if p.clock_at == "top" {
                        ex -= self.clock_w;
                        g.slots.push(Slot {
                            what: What::Clock,
                            rect: Rect::new(ex, row_y, self.clock_w, self.bh),
                            column: false,
                            scrolls: false,
                            k: 0,
                            bare: false,
                        });
                    }
                    insets[0] = insets[0].max(r.y + r.h);
                    if self.edge == Edge::Top {
                        safe_top = 0.0;
                    }
                }
                let at_top = self.edge == Edge::Top;
                let you = main.iter().copied().find(|i| self.is_profile(*i));
                let tabs: Vec<usize> = main.iter().copied().filter(|i| Some(*i) != you).collect();
                if self.kind == Kind::Tabs {
                    let bar_h = self.size.max(self.ty.tab_icon + self.ty.tab.line + 2.0 * self.pad).max(self.window.min_target);
                    let margin = if at_top { 0.0 } else { self.gap };
                    let bw = w - ss - se - 2.0 * margin;
                    let by = if at_top { g.strip.map_or(top + safe_top, |s| s.y + s.h) } else { h - sb - self.pad - bar_h };
                    let bar = Rect::new(ss + margin, by, bw, bar_h);
                    g.nav = bar;
                    g.parts.push(("nav", bar));
                    let min_tab = (self.bh * 1.4).max(64.0);
                    let fixed = usize::from(you.is_some());
                    let fit = ((bw / min_tab) as usize).max(2);
                    let mut shown = tabs.clone();
                    if shown.len() + fixed + usize::from(!more.is_empty()) > fit {
                        // Home and Search first, then the others in their order.
                        let must = |i: &usize| self.kept(*i);
                        let musts = shown.iter().filter(|i| must(i)).count();
                        let mut others = fit.saturating_sub(fixed + 1 + musts);
                        let mut rest = Vec::new();
                        shown.retain(|i| {
                            let stays = must(i) || others > 0;
                            if !must(i) {
                                others = others.saturating_sub(1);
                            }
                            if !stays {
                                rest.push(*i);
                            }
                            stays
                        });
                        more.splice(0..0, rest);
                    }
                    let n = shown.len() + fixed + usize::from(!more.is_empty());
                    let slot_w = bw / n.max(1) as f32;
                    let mut whats: Vec<What> = shown.iter().map(|i| What::Entry(*i)).collect();
                    if !more.is_empty() {
                        whats.push(What::More);
                    }
                    if let Some(i) = you {
                        whats.push(What::Entry(i));
                    }
                    for (k, what) in whats.into_iter().enumerate() {
                        g.slots.push(Slot {
                            what,
                            rect: Rect::new(bar.x + k as f32 * slot_w, bar.y, slot_w, bar_h),
                            column: false,
                            scrolls: false,
                            k,
                            bare: false,
                        });
                    }
                    if at_top {
                        insets[0] = insets[0].max(bar.y + bar.h);
                    } else {
                        foot = bar.y - self.pad;
                        insets[2] = insets[2].max(h - foot);
                    }
                } else {
                    // A pill as wide as its tabs, in the middle.
                    let mut whats: Vec<What> = tabs.iter().chain(&end).chain(you.iter()).map(|i| What::Entry(*i)).collect();
                    let widths: Vec<f32> =
                        whats.iter().map(|t| if let What::Entry(i) = t { self.tab_w(self.widths[*i], true) } else { 0.0 }).collect();
                    let room = w - ss - se - 4.0 * self.gap;
                    let more_tab = self.tab_w(p.more_label, true);
                    // Home and Search keep their place; of the others as many as fit beside them.
                    let must = |t: &What| matches!(*t, What::Entry(i) if self.kept(i));
                    let all: f32 = widths.iter().map(|w| w + self.pad).sum();
                    let mut used = all;
                    if all + if more.is_empty() { 0.0 } else { more_tab } > room {
                        used = whats.iter().zip(&widths).filter(|(t, _)| must(t)).map(|(_, w)| w + self.pad).sum();
                        let mut full = false;
                        let mut rest = Vec::new();
                        let mut stay = Vec::new();
                        for (t, tw) in whats.iter().zip(&widths) {
                            if must(t) {
                                stay.push(*t);
                            } else if full || used + tw + self.pad + more_tab > room {
                                full = true;
                                if let What::Entry(i) = *t {
                                    rest.push(i);
                                }
                            } else {
                                used += tw + self.pad;
                                stay.push(*t);
                            }
                        }
                        whats = stay;
                        more.splice(0..0, rest);
                    }
                    if !more.is_empty() {
                        whats.push(What::More);
                        used += more_tab + self.pad;
                    }
                    let bar_h = self.size.max(self.bh + 2.0 * self.pad);
                    let pw = used - self.pad + 2.0 * self.gap;
                    let by = if at_top {
                        g.strip.map_or(top + safe_top + self.pad, |s| s.y + s.h + self.pad)
                    } else {
                        h - sb - self.pad - bar_h
                    };
                    let bar = Rect::new((w - pw) / 2.0, by, pw, bar_h);
                    g.nav = bar;
                    g.parts.push(("nav", bar));
                    let mut tx = bar.x + self.gap;
                    for (k, what) in whats.into_iter().enumerate() {
                        let tw = match what {
                            What::Entry(i) => self.tab_w(self.widths[i], true),
                            _ => more_tab,
                        };
                        g.slots.push(Slot {
                            what,
                            rect: Rect::new(tx, by + (bar_h - self.bh) / 2.0, tw, self.bh),
                            column: false,
                            scrolls: false,
                            k,
                            bare: false,
                        });
                        tx += tw + self.pad;
                    }
                    if at_top {
                        insets[0] = insets[0].max(bar.y + bar.h);
                    } else {
                        foot = bar.y - self.pad;
                        insets[2] = insets[2].max(h - foot);
                    }
                }
                g.more = more;
            }
        }
        // Search as a round button over the page, at the foot on the end side.
        if self.search.0 == Spot::Floating && self.search.1.is_some() {
            let d = (self.bh * 1.25).round();
            let r = Rect::new(
                w - se - self.gap - d - if self.kind == Kind::Column && self.edge == Edge::End { g.nav.w } else { 0.0 },
                foot - self.gap - d,
                d,
                d,
            );
            g.float = Some(r);
            g.parts.push(("search", r));
        }
        if self.legend || p.clock_at == "dock" {
            let line = self.ty.small.line.max(self.ty.label.line);
            let r = Rect::new(w / 2.0, h - sb + ((sb - line) / 2.0).max(0.0), w / 2.0 - se, line);
            let r = if sb < line { Rect { y: foot - line - self.pad, ..r } } else { r };
            g.foot = foot;
            let hints = self.hints(&g);
            let r = if self.legend { Rect { y: hints.y + (hints.h - line) / 2.0, ..r } } else { r };
            g.legend = Some(r);
            g.parts.push(("legend", r));
        }
        g.foot = foot;
        g.insets = insets;
        g
    }

    /// A sidebar's breadth, grown with the text.
    fn named_w(&self) -> f32 {
        self.size * self.window.text_scale.max(1.0)
    }

    /// A rail's breadth: room for an icon whatever the text.
    fn rail_w(&self) -> f32 {
        self.size.max(self.bh + 2.0 * self.pad)
    }

    /// How wide the server's name is drawn: its badge and the name.
    fn brand_w(&self) -> f32 {
        let badge = self.badge();
        // A brushed bar's name is in a window of its own, with room around it.
        let plate = if self.finish == Finish::Bevel && self.kind == Kind::Bar { 2.0 * self.pad } else { 0.0 };
        if self.kind == Kind::Column && !self.named { badge } else { badge + self.pad + self.name_w + plate }
    }

    fn badge(&self) -> f32 {
        (self.bh * 0.8).round()
    }

    /// What a row with the server's name holds beside the name itself: the badge and the room about it.
    fn brand_extra(&self) -> f32 {
        let plate = if self.finish == Finish::Bevel && self.kind == Kind::Bar { 2.0 * self.pad } else { 0.0 };
        self.badge() + self.pad + plate
    }

    /// How wide the name is drawn in a room, and how high its row is: `high`, or two lines where
    /// one can't hold it.
    fn name_size(&self, room: f32, high: f32) -> (f32, f32) {
        let two = 2.0 * (self.ty.name.size * 0.9 * 1.2).round();
        let high = if self.fit_name(room, 0.0).2 || self.name_w * 0.9 > room { high.max(two) } else { high };
        let (scale, lines, _) = self.fit_name(room, high);
        let wide = lines.iter().map(|&(from, to)| self.line_w(from, to) * scale).fold(0.0, f32::max);
        (wide.ceil().min(room.max(0.0)), high)
    }

    /// [`Frame::name_size`] with the badge beside the name.
    fn brand_size(&self, room: f32, high: f32) -> (f32, f32) {
        let extra = self.brand_extra();
        let (wide, high) = self.name_size((room - extra).max(0.0), high);
        ((wide + extra).min(room.max(0.0)), high)
    }

    /// How wide a button at the end of a bar is.
    fn cluster_w(&self, i: usize) -> f32 {
        if self.tv && !self.bare_cluster {
            return self.tab_w(self.widths[i], true);
        }
        if self.is_search(i) && self.search.0 == Spot::Top && !matches!(self.kind, Kind::Tabs | Kind::Ornament) {
            return if self.bare_search { self.bh } else { (self.window.width * 0.22).clamp(self.bh * 3.0, 320.0) };
        }
        self.bh
    }

    /// The tabs of a bar: an entry, or a group of two or more of them.
    fn collapse(&self, main: &[usize]) -> Vec<What> {
        let mut out = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for &i in main {
            let g = self.menu.items[i].group.as_str();
            let members = main.iter().filter(|j| self.menu.items[**j].group == g).count();
            if g.is_empty() || members < 2 {
                out.push(What::Entry(i));
            } else if !seen.contains(&g) {
                seen.push(g);
                out.push(What::Group(i));
            }
        }
        out
    }

    fn geom_for(&self, doc: Option<&Document>) -> &Geom {
        let page = doc.and_then(|d| d.regions.as_ref()).is_some_and(|r| !r.status_bar.is_empty());
        &self.geoms[usize::from(self.status_on || page)]
    }

    /// The window the page is laid out in: the whole screen, with insets where the frame is,
    /// both where it takes room (a side menu, a bar) and where it lies over the page (an overlay
    /// look's bar, a phone's bar at the foot, the system dock). Lay the page out in it and paint
    /// it first, from the screen's top left; then paint [`Frame::scene`] over it. A page whose
    /// document has no `layout.shell` (a full-screen page) has no frame: give it the screen.
    pub fn page(&self, doc: Option<&Document>) -> Window {
        let [t, e, b, s] = self.page_insets(doc);
        let insets = if self.window.right_to_left { [t, s, b, e] } else { [t, e, b, s] };
        Window { insets, ..self.window.clone() }
    }

    /// The page's insets, read from the left: top, end, bottom, start.
    fn page_insets(&self, doc: Option<&Document>) -> [f32; 4] {
        if let Some(world) = &self.world {
            return world.insets();
        }
        let mut ins = self.frame_insets(doc);
        if self.side_dock(doc) {
            ins[1] += crate::stage::side_dock_width(&self.l);
        }
        // Where the frame has the keys itself, what is on the page can come up above them.
        if self.legend && doc.is_some_and(|d| d.dock().is_none()) {
            ins[2] = ins[2].max(self.window.height - self.hints(self.geom_for(doc)).y + HINTS_FADE);
        }
        ins
    }

    /// The line of a television's keys: its foot on the safe margin, or above a menu at the foot.
    fn hints(&self, g: &Geom) -> Rect {
        let (h, high) = (self.window.height, (self.ty.small.line + 12.0).max(HINTS));
        let foot = if g.foot < h - self.safe()[2] { g.foot } else { h * (1.0 - HINTS_FOOT) };
        Rect::new(0.0, foot - high, self.window.width, high)
    }

    /// Whether the page has a dock that is a column at the end edge: one with buttons, as a dock
    /// with only a key legend is a bar.
    fn side_dock(&self, doc: Option<&Document>) -> bool {
        self.world.is_none()
            && self.dock == Some("side")
            && self.l.dock.placement == "bottom"
            && doc.is_some_and(Document::dock_has_buttons)
    }

    /// The insets of the frame's own parts, without the page's dock: top, end, bottom, start.
    fn frame_insets(&self, doc: Option<&Document>) -> [f32; 4] {
        let g = self.geom_for(doc);
        let mut ins = g.insets;
        if let Some(r) = self.system_rect(doc, g) {
            if self.system_side {
                ins[1] = ins[1].max(self.window.width - r.x + self.gap);
            } else {
                ins[2] = ins[2].max(self.window.height - r.y + self.gap);
            }
        }
        ins
    }

    /// Where the corner view is, when `state` has one: at the end edge, clear of a side menu
    /// there, and above a bar at the foot, the system dock and the page's dock.
    pub fn corner_at(&self, doc: Option<&Document>, state: &FrameState) -> Option<CornerAt> {
        let place = state.corner.as_ref()?.place.unwrap_or([1.0, 1.0]);
        let (room, card, vh) = self.corner_room(doc, state);
        let at = |from: f32, all: f32, own: f32, share: f32| from + (all - own).max(0.0) * share.clamp(0.0, 1.0);
        let card = Rect { x: at(room.x, room.w, card.w, place[0]), y: at(room.y, room.h, card.h, place[1]), ..card };
        let view = Rect { h: vh, ..card };
        Some(CornerAt { card: self.turned(card), view: self.turned(view) })
    }

    /// Moves the corner view by what a pointer dragged it, in points on the screen. It stays inside
    /// its room. Answers whether there is one to move.
    pub fn move_corner(&self, doc: Option<&Document>, state: &mut FrameState, by: [f32; 2]) -> bool {
        let (room, card, _) = self.corner_room(doc, state);
        let across = if self.window.right_to_left { -by[0] } else { by[0] };
        let Some(c) = state.corner.as_mut() else { return false };
        let [x, y] = c.place.unwrap_or([1.0, 1.0]);
        let to = |share: f32, by: f32, free: f32| if free > 0.0 { (share + by / free).clamp(0.0, 1.0) } else { share };
        c.place = Some([to(x, across, room.w - card.w), to(y, by[1], room.h - card.h)]);
        true
    }

    /// Moves the corner view a step with an arrow key, while its Move button is on. Answers whether
    /// it took the key; focus moves with it otherwise.
    pub fn nudge_corner(&self, doc: Option<&Document>, state: &mut FrameState, towards: Towards) -> bool {
        if !state.corner.as_ref().is_some_and(|c| c.moving) {
            return false;
        }
        let step = (self.window.width / 24.0).max(16.0);
        let by = match towards {
            Towards::Left => [-step, 0.0],
            Towards::Right => [step, 0.0],
            Towards::Up => [0.0, -step],
            Towards::Down => [0.0, step],
        };
        self.move_corner(doc, state, by)
    }

    /// The room the corner view may be anywhere in, how large its card is, and how high the view.
    fn corner_room(&self, doc: Option<&Document>, state: &FrameState) -> (Rect, Rect, f32) {
        let (w, h) = (self.window.width, self.window.height);
        let g = self.geom_for(doc);
        let [top, end, bottom, start] = self.page_insets(doc);
        let mut floor = h - bottom;
        if let Some(world) = &self.world {
            floor = world.floor(h);
        } else if state.dock > 0.0 && self.dock == Some("bottom") {
            floor = floor.min(g.foot - state.dock);
        }
        let share = if self.tv {
            0.26
        } else if w < 600.0 {
            0.5
        } else {
            0.3
        };
        let cw = (w * share).clamp(160.0, 480.0).min(w - end - 2.0 * self.gap).round();
        let vh = (cw * 9.0 / 16.0).round();
        let room = Rect::new(start + self.gap, top + self.gap, w - start - end - 2.0 * self.gap, floor - top - 2.0 * self.gap);
        (room, Rect::new(0.0, 0.0, cw, vh + self.bh), vh)
    }

    /// The regions of the frame and where they are on the screen: statusBar, brand (the row at
    /// the top), nav, search (when it floats), legend, dock (the column a dock at the side has). A region that isn't drawn isn't here.
    pub fn parts(&self, doc: Option<&Document>) -> Vec<(&'static str, Rect)> {
        if let Some(world) = &self.world {
            return world.parts().into_iter().map(|(n, r)| (n, self.turned(r))).collect();
        }
        let g = self.geom_for(doc);
        let mut out: Vec<_> = g.parts.iter().map(|(n, r)| (*n, self.turned(*r))).collect();
        if self.side_dock(doc) {
            // The column the page leaves for its dock, between the bars.
            let [top, end, _, _] = self.frame_insets(doc);
            let w = crate::stage::side_dock_width(&self.l);
            out.push(("dock", self.turned(Rect::new(self.window.width - end - w, top, w, g.foot - top))));
        }
        if let Some(r) = self.system_rect(doc, g) {
            out.push(("systemDock", self.turned(r)));
        }
        out
    }

    /// Whether the menu lies over the page rather than taking room beside it.
    pub fn overlays(&self) -> bool {
        self.world.is_some() || self.overlay || matches!(self.kind, Kind::Tabs | Kind::Ornament)
    }

    /// The direction from the page into the menu: Up to a bar at the top, Down to one at the
    /// foot, Left or Right to a side menu (mirrored for a language read from the right).
    pub fn edge(&self) -> Option<Towards> {
        let rtl = self.window.right_to_left;
        if let Some(world) = &self.world {
            return world.edge(rtl);
        }
        Some(match self.edge {
            Edge::Top => Towards::Up,
            Edge::Bottom => Towards::Down,
            Edge::Start if rtl => Towards::Right,
            Edge::Start => Towards::Left,
            Edge::End if rtl => Towards::Left,
            Edge::End => Towards::Right,
        })
    }

    /// Whether focus that can't go further this way on the page goes into the frame: towards the menu
    /// ([`Frame::edge`]), and in a module's world also up, to the way back to the server.
    pub fn leads(&self, towards: Towards) -> bool {
        self.edge() == Some(towards) || (towards == Towards::Up && self.world.as_ref().is_some_and(|w| w.has_back()))
    }

    /// Whether focus goes this way from one of the frame's stops onto the page, though the frame has a stop further
    /// on: in a module's world the page lies between the way back and the menu. Ask it before [`Scene::next`], and
    /// go on with that when the page has nothing to focus.
    pub fn leaves(&self, scene: &Scene<'_>, stop: usize, towards: Towards) -> bool {
        let (Some(world), Some(stop)) = (&self.world, scene.stops.get(stop)) else { return false };
        world.leaves(stop.part, towards, self.window.right_to_left)
    }

    /// Whether Back on a page goes to the menu first, before it goes back: on a television. In a
    /// module's world it goes one step back, and from the world's first page to the server.
    pub fn back_to_menu(&self) -> bool {
        self.tv && self.world.is_none()
    }

    /// [`Frame::enter`] for focus that comes this way, where [`Frame::leads`] says it may.
    pub fn enter_towards(&self, scene: &Scene<'_>, state: &FrameState, from: Rect, towards: Towards, view: &View) -> Option<usize> {
        match &self.world {
            Some(world) => world.enter(scene, from, Some(towards), self.window.right_to_left, view),
            None => self.enter(scene, state, from, view),
        }
    }

    /// The stop focus goes to when it comes into the frame from the page: the current entry,
    /// else the one nearest `from` (a place on the screen) that way, else the first.
    pub fn enter(&self, scene: &Scene<'_>, state: &FrameState, from: Rect, view: &View) -> Option<usize> {
        if let Some(world) = &self.world {
            return world.enter(scene, from, None, self.window.right_to_left, view);
        }
        let current = scene
            .stops
            .iter()
            .position(|s| s.part.is_empty() && s.node == state.current && s.focus.is_some_and(|f| f.group == GROUPS[NAV]));
        current.or_else(|| scene.towards(from, self.edge()?, view)).or_else(|| (!scene.stops.is_empty()).then_some(0))
    }

    /// Where the page's dock goes, as big as its [`crate::DockScene`] says: at the foot, above a
    /// bar there; under the bar at the top; or a column at the end edge, in the room the page
    /// leaves it, centred between the bars, as the dock's region says. `None`: the dock is hidden.
    pub fn dock_at(&self, doc: Option<&Document>, width: f32, height: f32) -> Option<Rect> {
        if let Some(world) = &self.world {
            return Some(Rect::new(0.0, world.dock_top(self, doc, height), self.window.width, height));
        }
        let g = self.geom_for(doc);
        let at = self.dock?;
        if at == "side" {
            let [top, end, _, _] = self.frame_insets(doc);
            let y = (top + (g.foot - top - height) / 2.0).max(top);
            return Some(self.turned(Rect::new(self.window.width - end - width, y, width, height)));
        }
        let y = if at == "top" { g.insets[0] } else { g.foot - height };
        Some(Rect::new(0.0, y, self.window.width, height))
    }

    /// What selecting a stop of the frame's scene does. Opening More, a group, a menu or a
    /// library's drawer changes `state` and answers `None`; an entry or a view answers the
    /// action to carry out, and closes what was open.
    pub fn pick<'s>(&'s self, scene: &Scene<'_>, stop: usize, state: &mut FrameState) -> Option<Cow<'s, Action>> {
        let s = scene.stops.get(stop)?;
        if let Some(action) = self.world.as_ref().and_then(|w| w.pick(s.node, s.part)) {
            return Some(Cow::Borrowed(action));
        }
        let close = |state: &mut FrameState| {
            state.more = false;
            state.group.clear();
        };
        match s.part {
            "more" => {
                state.more = !state.more;
                state.group.clear();
                None
            }
            "group" => {
                state.group = if state.group == s.node { String::new() } else { s.node.to_owned() };
                state.more = false;
                None
            }
            "view" => {
                let i = self
                    .menu
                    .items
                    .iter()
                    .position(|e| e.drawer.is_some() && e.params.get("library").and_then(|l| l.parse().ok()) == state.drawer)?;
                let v = self.menu.items[i].drawer.as_ref()?.views.iter().position(|v| v.id == s.node)?;
                state.drawer = None;
                close(state);
                Some(Cow::Borrowed(&self.views[i][v]))
            }
            "brand" => Some(Cow::Owned(Action::navigate("/"))),
            "cornerExpand" => state.corner.take().map(|c| Cow::Owned(Action::navigate(c.to))),
            "cornerMove" => {
                if let Some(c) = &mut state.corner {
                    c.moving = !c.moving;
                }
                None
            }
            "cornerClose" => {
                state.corner = None;
                None
            }
            _ => {
                let i = self.menu.items.iter().position(|e| e.id == s.node)?;
                close(state);
                let library = self.menu.items[i].params.get("library").and_then(|l| l.parse().ok());
                state.drawer = if self.drawer_w > 0.0 && self.menu.items[i].drawer.is_some() { library } else { None };
                Some(Cow::Borrowed(&self.actions[i]))
            }
        }
    }

    /// The same place as it is for a language read from the right.
    fn turned(&self, r: Rect) -> Rect {
        if self.window.right_to_left { Rect { x: self.window.width - r.x - r.w, ..r } } else { r }
    }

    /// Where the system dock is for a page that has one, read from the left.
    fn system_rect(&self, doc: Option<&Document>, g: &Geom) -> Option<Rect> {
        let n = doc.and_then(|d| d.regions.as_ref()).map_or(0, |r| r.system_dock.len());
        if n == 0 {
            return None;
        }
        let d = (self.bh * 1.25).round();
        let big = (d * 1.3).round();
        let along = (n - 1) as f32 * (d + self.gap) + big;
        let label = self.ty.small.line;
        let [_, se, _, _] = self.safe();
        Some(if self.system_side {
            let x =
                self.window.width - se - self.gap - big - if self.kind == Kind::Column && self.edge == Edge::End { g.nav.w } else { 0.0 };
            Rect::new(x, (self.window.height - along) / 2.0, big, along)
        } else {
            Rect::new((self.window.width - along) / 2.0, g.foot - self.gap - big - label, along, big + label)
        })
    }
}

/// Paints into a scene, turning places round for a language read from the right.
struct Brush<'a, 's> {
    out: &'a mut Scene<'s>,
    width: f32,
    rtl: bool,
    scroller: Option<usize>,
    inside: Option<usize>,
    ring: (f32, f32, Colour),
    hover: (Colour, Colour),
    /// What is painted now lies on a picture, under a scrim, not on a surface of the theme.
    lit: bool,
}

impl<'s> Brush<'_, 's> {
    fn turned(&self, r: Rect) -> Rect {
        if self.rtl { Rect { x: self.width - r.x - r.w, ..r } } else { r }
    }

    fn put(&mut self, node: &'s str, part: &'s str, rect: Rect, when: When, paint: Paint<'s>) {
        let rect = self.turned(rect);
        self.out.pieces.push(Piece { node, part, rect, scroller: self.scroller, when, paint });
    }

    fn fill(&mut self, node: &'s str, rect: Rect, fill: Colour, corner: f32) {
        if opaque(fill) {
            self.put(node, "", rect, When::Always, Paint::Box { fill, line: Colour::default(), thick: 0.0, corner });
        }
    }

    fn outline(&mut self, node: &'s str, rect: Rect, line: Colour, thick: f32, corner: f32) {
        self.put(node, "", rect, When::Always, Paint::Box { fill: Colour::default(), line, thick, corner });
    }

    fn text(&mut self, node: &'s str, text: Cow<'s, str>, style: TextStyle, colour: Colour, r: Rect, align: Align) {
        if !text.is_empty() {
            let r = Rect { y: r.y + (r.h - style.line) / 2.0, h: style.line, ..r };
            self.put(node, "", r, When::Always, Paint::Text { text, style, colour, lines: 1, align });
        }
    }

    fn icon(&mut self, node: &'s str, name: &'s str, r: Rect, colour: Colour) {
        if !name.is_empty() {
            self.put(node, "", r, When::Always, Paint::Icon { name, colour });
        }
    }

    fn tints(&mut self, node: &'s str, part: &'s str, r: Rect, corner: f32) {
        let (hover, pressed) = self.hover;
        for (fill, when) in [(hover, When::Hovered), (pressed, When::Pressed)] {
            if opaque(fill) {
                self.put(node, part, r, when, Paint::Box { fill, line: Colour::default(), thick: 0.0, corner });
            }
        }
    }

    fn stop(&mut self, node: &'s str, part: &'s str, r: Rect, corner: f32, focus: Option<&'s Focus>, action: Option<Cow<'s, Action>>) {
        let (thick, off, colour) = self.ring;
        let ring = Paint::Box { fill: Colour::default(), line: colour, thick, corner: corner + thick + off };
        self.put(node, part, r.inset(-thick - off), When::Focused, ring);
        self.tints(node, part, r, corner);
        let rect = self.turned(r);
        self.out.stops.push(Stop { node, part, rect, scroller: self.scroller, focus, action });
    }

    #[allow(clippy::too_many_arguments)]
    fn say(&mut self, node: &'s str, part: &'s str, role: &str, label: &str, r: Rect, selected: bool, expanded: Option<bool>) -> usize {
        let rect = self.turned(r);
        let (scroller, parent) = (self.scroller, self.inside);
        self.out.access.push(Access {
            node,
            part,
            rect,
            scroller,
            parent,
            role: role.into(),
            label: label.into(),
            place: None,
            progress: None,
            selected,
            expanded,
            checked: None,
            mixed: false,
            disabled: false,
            input: "",
            secret: false,
            reveal: false,
            multiline: false,
            range: None,
        });
        self.out.access.len() - 1
    }
}

impl<'d> Frame<'d> {
    fn group_focus(&self, group: usize, i: usize) -> Option<&Focus> {
        self.focus.get(group).and_then(|g| g.get(i))
    }

    /// The colour of the server's name: on a surface of the theme, or `lit`, over a picture under
    /// a scrim. A colour the owner gave a part is never changed; the theme's two are the ones that
    /// can be read where the name stands.
    fn hue(&self, h: NameHue, lit: bool) -> Colour {
        match h {
            NameHue::Text if lit => self.ink.on_image,
            NameHue::Text => self.ink.name,
            NameHue::Accent if lit => {
                // The scrim is dark, whatever the theme: a light theme's accent is lifted until it can be read on it.
                let on = over(self.ink.scrim, Colour(0x0000_00ff));
                (0..=4)
                    .map(|k| mix(self.ink.on_image, self.ink.brand, k as f32 * 0.2))
                    .find(|c| c.contrast(on) >= 4.5)
                    .unwrap_or(self.ink.on_image)
            }
            NameHue::Accent => self.ink.brand,
            NameHue::Own(c) => c,
        }
    }

    /// What an entry is painted with: on the theme's own surface, or `lit`, over a picture.
    fn paint(&self, lit: bool) -> Tones {
        if lit {
            let white = self.ink.on_image;
            Tones { text: faint(white, 0.88), strong: white, icon: faint(white, 0.88), tint: faint(white, 0.2), mark: white }
        } else {
            Tones { text: self.ink.text, strong: self.ink.selected_text, icon: self.ink.icon, tint: self.ink.selected, mark: self.ink.mark }
        }
    }

    /// A brushed bar's colours: its top, its foot and its words.
    fn bevel(&self) -> (Colour, Colour) {
        (mix(self.ink.on_image, self.ink.hint, 0.9), mix(self.ink.on_image, self.ink.hint, 0.62))
    }

    fn bevel_words(&self) -> Colour {
        let (a, b) = self.bevel();
        let middle = mix(a, b, 0.5);
        let dark = Colour(0x1a1c_20ff);
        if dark.contrast(middle) >= self.ink.on_image.contrast(middle) { dark } else { self.ink.on_image }
    }

    /// Paints what is in the frame now, and says what can be selected in it. A page's status bar
    /// and system dock come from its document (`regions`).
    pub fn scene<'s>(&'s self, state: &FrameState, doc: Option<&'s Document>, measure: &mut dyn TextMeasure) -> Scene<'s> {
        let g = self.geom_for(doc);
        let (w, h) = (self.window.width, self.window.height);
        let mut out = Scene { height: h, covers: [0.0, h], ..Scene::default() };
        out.pieces.reserve(g.slots.len() * 6 + 16);
        let mut b = Brush {
            out: &mut out,
            width: w,
            rtl: self.window.right_to_left,
            scroller: None,
            inside: None,
            ring: (self.ring.0, self.ring.1, self.ink.focus),
            hover: (self.ink.hover, self.ink.pressed),
            lit: false,
        };
        if let Some(world) = &self.world {
            self.world_scene(world, &mut b, state, doc, measure);
            return out;
        }
        let own = doc.and_then(|doc| crate::guide::page_look(doc, &self.theme));
        let bevel = self.finish == Finish::Bevel;
        // A bar that lies over the page has no surface of its own until the page is scrolled under it.
        let see_through = self.overlay && !state.scrolled;
        let lit_bar = see_through && self.kind == Kind::Bar && matches!(self.finish, Finish::Pill | Finish::Under);
        if let Some(r) = g.status {
            self.status(&mut b, r, state, doc, measure);
        }
        if let Some(r) = g.strip {
            if see_through {
                b.put(
                    "frame.brand",
                    "",
                    r,
                    When::Always,
                    Paint::Fade { from: self.ink.scrim, to: clear(self.ink.scrim), down: true, corner: 0.0 },
                );
            } else {
                b.fill("frame.brand", r, self.ink.background, 0.0);
            }
        }
        // The menu's own surface.
        let nav = g.nav;
        let root = b.say("frame.nav", "", "navigation", self.word("mainNavigation"), nav, false, None);
        match (self.kind, self.finish) {
            (Kind::Column, _) => {
                b.fill("frame.nav", nav, self.ink.background, 0.0);
                let line = if self.edge == Edge::Start {
                    Rect::new(nav.x + nav.w - 1.0, nav.y, 1.0, nav.h)
                } else {
                    Rect::new(nav.x, nav.y, 1.0, nav.h)
                };
                b.fill("frame.nav", line, self.ink.border, 0.0);
            }
            (Kind::Tabs | Kind::Ornament, _) => {
                let corner = nav.h / 2.0;
                // The page's ground reaches the screen's edge under a phone's tabs, so nothing shows beside them.
                if self.kind == Kind::Tabs && self.edge == Edge::Bottom {
                    let top = nav.y - self.gap;
                    let under = Rect::new(0.0, top, self.window.width, self.window.height - top);
                    b.fill("frame.nav", under, self.ink.background, 0.0);
                }
                b.fill("frame.nav", nav, mix(self.ink.surface, self.ink.background, 0.5), corner);
                b.outline("frame.nav", nav, self.ink.border, 1.0, corner);
            }
            (_, Finish::Gloss) => {
                let corner = nav.h / 2.0;
                b.fill("frame.nav", nav, self.ink.surface, corner);
                b.put(
                    "frame.nav",
                    "",
                    nav,
                    When::Always,
                    Paint::Fade {
                        from: mix(self.ink.on_image, clear(self.ink.on_image), 0.14),
                        to: clear(self.ink.on_image),
                        down: true,
                        corner,
                    },
                );
                b.outline("frame.nav", nav, self.ink.outline, 1.0, corner);
            }
            (_, Finish::Cable) => {
                b.fill("frame.nav", nav, self.ink.background, 0.0);
                let y = if self.edge == Edge::Bottom { nav.y } else { nav.y + nav.h - 2.0 };
                b.fill("frame.nav", Rect::new(nav.x, y, nav.w, 2.0), self.ink.accent, 0.0);
            }
            (_, Finish::Bevel) => {
                let (top, foot) = self.bevel();
                b.put("frame.nav", "", nav, When::Always, Paint::Fade { from: top, to: foot, down: true, corner: 0.0 });
                b.fill("frame.nav", Rect::new(nav.x, nav.y + nav.h - 1.0, nav.w, 1.0), self.ink.outline, 0.0);
            }
            (_, Finish::Cross | Finish::Tv) => {
                // The theme's ground, whole behind the words, so nothing of a page shines through them in
                // a light theme or a dark one; and no hard line: it fades out just past the bar, over
                // the page's edge, until the page is scrolled under it. A page with a ground of its own starts
                // right at the bar: between two grounds a fade is a smear.
                let ground = Colour(self.ink.background.0 | 255);
                b.fill("frame.nav", nav, ground, 0.0);
                if state.scrolled {
                    let y = if self.edge == Edge::Bottom { nav.y } else { nav.y + nav.h - 1.0 };
                    b.fill("frame.nav", Rect::new(nav.x, y, nav.w, 1.0), self.ink.border, 0.0);
                } else if own.is_none() {
                    let soft = self.gap;
                    let fading = if self.edge == Edge::Bottom {
                        Rect { y: nav.y - soft, h: soft, ..nav }
                    } else {
                        Rect { y: nav.y + nav.h, h: soft, ..nav }
                    };
                    let (from, to) = if self.edge == Edge::Bottom { (clear(ground), ground) } else { (ground, clear(ground)) };
                    b.put("frame.nav", "", fading, When::Always, Paint::Fade { from, to, down: true, corner: 0.0 });
                }
            }
            _ => {
                if self.overlay && !state.scrolled {
                    b.put(
                        "frame.nav",
                        "",
                        nav,
                        When::Always,
                        Paint::Fade { from: self.ink.scrim, to: clear(self.ink.scrim), down: true, corner: 0.0 },
                    );
                } else {
                    b.fill("frame.nav", nav, self.ink.background, 0.0);
                    let y = if self.edge == Edge::Bottom { nav.y } else { nav.y + nav.h - 1.0 };
                    b.fill("frame.nav", Rect::new(nav.x, y, nav.w, 1.0), self.ink.border, 0.0);
                }
            }
        }
        b.inside = Some(root);
        // The part of the menu that scrolls.
        let scroller = g.scroll.map(|(r, content)| {
            let down = self.kind == Kind::Column;
            b.out.scrollers.push(Scroller {
                node: "frame.nav",
                rect: b.turned(r),
                content,
                covers: [0.0, content],
                from_right: self.window.right_to_left && !down,
                down,
                start: 0.0,
            });
            b.out.scrollers.len() - 1
        });
        let opened = self.kind == Kind::Column && self.open_w > 0.0 && state.open;
        let mut at = [0usize; 8];
        // An open column is drawn over the page, after everything else.
        // What stands in a see-through row at the top, or in a see-through bar, is drawn for a picture.
        let in_strip = |s: &Slot| g.strip.is_some_and(|r| s.rect.y >= r.y && s.rect.y + s.rect.h <= r.y + r.h + 0.5);
        let lit = |s: &Slot| lit_bar || see_through && !s.column && self.kind != Kind::Bar && in_strip(s);
        if !opened {
            for s in &g.slots {
                b.scroller = if s.scrolls { scroller } else { None };
                b.lit = lit(s);
                self.slot(&mut b, s, s.rect, state, bevel, &mut at, self.named || self.kind != Kind::Column, &g.more);
            }
        } else {
            // The open menu has the server's name whole: the one it lies over isn't drawn as well.
            for s in g.slots.iter().filter(|s| !s.column && s.what != What::Name) {
                b.lit = lit(s);
                self.slot(&mut b, s, s.rect, state, bevel, &mut at, true, &g.more);
            }
        }
        b.lit = false;
        b.ring.2 = self.ink.focus;
        b.scroller = None;
        b.inside = None;
        if let (Some(r), Some(i)) = (g.float, self.search.1) {
            {
                let e = &self.menu.items[i];
                b.fill("frame.search", r, self.ink.accent, r.h / 2.0);
                let icon = r.inset(r.h * 0.28);
                b.icon(&e.id, &e.icon, icon, self.ink.on_accent);
                b.say(&e.id, "", "button", &e.label, r, state.current == e.id, None);
                b.stop(&e.id, "", r, r.h / 2.0, self.group_focus(SEARCH, 0), Some(Cow::Borrowed(&self.actions[i])));
            }
        }
        if let Some(r) = g.clock.filter(|_| !state.clock.is_empty()) {
            b.say("frame.clock", "", "timer", &state.clock, r, false, None);
            b.text("frame.clock", Cow::Owned(state.clock.clone()), self.ty.label, self.ink.selected_text, r, Align::End);
        }
        if let Some(r) = g.legend {
            let has_dock = doc.is_some_and(|d| d.dock().is_some());
            self.legend(&mut b, r, self.hints(g), state, has_dock, own.as_ref(), measure);
        }
        self.system(&mut b, g, state, doc);
        self.corner(&mut b, state, doc);
        if opened {
            let col = Rect { w: self.open_w + if self.edge == Edge::Start { self.safe()[3] } else { self.safe()[1] }, ..nav };
            let col = if self.edge == Edge::End { Rect { x: w - col.w, ..col } } else { col };
            b.fill("frame.nav", col, self.ink.background, 0.0);
            b.outline("frame.nav", col, self.ink.border, 1.0, 0.0);
            let inner_x = if self.edge == Edge::Start { col.x + self.safe()[3] } else { col.x };
            // Its names are seen as wide as it is now, not as wide as it is closed.
            if let (Some(i), Some((room, _))) = (scroller, g.scroll) {
                b.out.scrollers[i].rect = b.turned(Rect { x: col.x, w: col.w, ..room });
            }
            b.inside = Some(root);
            for s in g.slots.iter().filter(|s| s.column) {
                b.scroller = if s.scrolls { scroller } else { None };
                let r = Rect { x: inner_x + self.pad, w: self.open_w - 2.0 * self.pad, ..s.rect };
                self.slot(&mut b, s, r, state, false, &mut at, true, &g.more);
            }
            b.scroller = None;
        }
        if let Some(lib) = state.drawer.filter(|_| self.drawer_w > 0.0) {
            self.drawer(&mut b, g, lib, state, opened, root);
        }
        if state.more && !g.more.is_empty() {
            let mut anchor = g.slots.iter().find(|s| s.what == What::More).map_or(nav, |s| s.rect);
            if opened && self.kind == Kind::Column {
                // Beside the menu as wide as it is now.
                let wide = self.open_w - 2.0 * self.pad;
                anchor.x = if self.edge == Edge::End { anchor.x + anchor.w - wide } else { anchor.x };
                anchor.w = wide;
            }
            self.list(&mut b, g, anchor, &g.more, MORE, state, root);
        } else if !state.group.is_empty() {
            let members: Vec<usize> =
                (0..self.menu.items.len()).filter(|i| self.menu.items[*i].group == state.group && !g.more.contains(i)).collect();
            if let Some(anchor) = g.slots.iter().find(|s| matches!(s.what, What::Group(i) if self.menu.items[i].group == state.group)) {
                self.list(&mut b, g, anchor.rect, &members, GROUP, state, root);
            }
        }
        out
    }

    /// Paints one thing of the frame.
    #[allow(clippy::too_many_arguments)]
    fn slot<'s>(
        &'s self,
        b: &mut Brush<'_, 's>,
        s: &Slot,
        r: Rect,
        state: &FrameState,
        bevel: bool,
        at: &mut [usize; 8],
        named: bool,
        more: &[usize],
    ) {
        // On a brushed bar the ring has the colour of its words: the bar is light in a dark theme too, and the
        // theme's ring is not seen on it.
        b.ring.2 = if bevel { self.bevel_words() } else { self.ink.focus };
        match s.what {
            What::Brand => self.brand(b, r, bevel, named, at),
            What::Name => self.name_in(b, "frame.brand", r, self.ty.name),
            What::Clock => {
                if !state.clock.is_empty() {
                    b.say("frame.clock", "", "timer", &state.clock, r, false, None);
                    let ink = if bevel { self.bevel_words() } else { self.paint(b.lit).strong };
                    b.text("frame.clock", Cow::Owned(state.clock.clone()), self.ty.label, ink, r, Align::End);
                }
            }
            What::Heading(head) => {
                if !named {
                    let line = Rect::new(r.x + r.w * 0.25, r.y + r.h / 2.0, r.w * 0.5, 1.0);
                    b.fill("frame.nav", line, self.ink.border, 0.0);
                    return;
                }
                let text: &'s str = match head {
                    Head::Libraries => self.word("libraries"),
                    Head::More => self.word("more"),
                    Head::Group(i) => &self.menu.items[i].group,
                };
                b.say("frame.nav", "", "heading 2", text, r, false, None);
                // On the icons' edge, and nearer the rows it names than the ones before it.
                let side = (self.bh * 0.4).round();
                let line = self.ty.small.line;
                let words = Rect::new(r.x + side, r.y + r.h - line - self.row_gap, r.w - side, line);
                b.text("frame.nav", Cow::Borrowed(text), self.ty.small, self.ink.hint, words, Align::Start);
            }
            What::Entry(i) => {
                let e = &self.menu.items[i];
                let current = state.current == e.id;
                let group = if self.is_search(i) && self.search.0 != Spot::Nav {
                    SEARCH
                } else if self.is_profile(i) && self.profile.0 != Spot::Nav {
                    PROFILE
                } else {
                    NAV
                };
                let focus = self.group_focus(group, at[group]);
                at[group] += 1;
                let drawer = self.drawer_w > 0.0 && e.drawer.is_some();
                let open = drawer && e.params.get("library").and_then(|l| l.parse().ok()) == state.drawer && state.drawer.is_some();
                b.say(&e.id, "", "link", &e.label, r, current, drawer.then_some(open));
                let label: &'s str = if self.shout[i].is_empty() { &e.label } else { &self.shout[i] };
                let field = r.w > r.h * 1.5
                    && self.is_search(i)
                    && self.search.0 == Spot::Top
                    && !self.tv
                    && !matches!(self.kind, Kind::Tabs | Kind::Ornament);
                if self.is_profile(i) && (s.bare || self.kind == Kind::Bar && !self.tv) {
                    let d = r.h.min(r.w);
                    let c = Rect::new(r.x + (r.w - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
                    let p = self.paint(b.lit);
                    b.fill(
                        &e.id,
                        c,
                        if current {
                            self.ink.accent
                        } else if b.lit {
                            p.tint
                        } else {
                            self.ink.surface
                        },
                        d / 2.0,
                    );
                    b.outline(&e.id, c, if b.lit { faint(p.strong, 0.4) } else { self.ink.outline }, 1.0, d / 2.0);
                    b.icon(&e.id, "user", c.inset(d * 0.25), if current { self.ink.on_accent } else { p.strong });
                    b.stop(&e.id, "", c, d / 2.0, focus, Some(Cow::Borrowed(&self.actions[i])));
                    return;
                } else if field {
                    // A search field: what it opens is the search page.
                    let corner = self.corner.min(r.h / 2.0);
                    b.fill(&e.id, r, self.ink.surface, corner);
                    b.outline(&e.id, r, self.ink.field, 1.0, corner);
                    let line = self.ty.label.line;
                    let icon = Rect::new(r.x + r.h * 0.3, r.y + (r.h - line) / 2.0, line, line);
                    b.icon(&e.id, "search", icon, self.ink.hint);
                    let tx = icon.x + line + self.pad;
                    b.text(
                        &e.id,
                        Cow::Borrowed("Search"),
                        self.ty.label,
                        self.ink.hint,
                        Rect::new(tx, r.y, r.x + r.w - tx - self.pad, r.h),
                        Align::Start,
                    );
                    b.stop(&e.id, "", r, corner, focus, Some(Cow::Borrowed(&self.actions[i])));
                    return;
                } else if s.bare {
                    self.round(b, &e.id, &e.icon, r, current, bevel);
                } else if self.kind == Kind::Tabs {
                    let label = if self.alerts && is_alerts(e) { self.word("alerts") } else { label };
                    self.stacked(b, &e.id, &e.icon, label, r, current);
                } else {
                    self.tab(b, &e.id, "", &e.icon, label, r, current, s.k, named, bevel);
                }
                b.stop(&e.id, "", r, self.tab_corner(r), focus, Some(Cow::Borrowed(&self.actions[i])));
                if named && self.kind == Kind::Column && !self.counts[i].is_empty() && self.drawer_w > 0.0 {
                    let cr = Rect { x: r.x + r.w * 0.6, w: r.w * 0.4 - self.pad, ..r };
                    b.text(&e.id, Cow::Borrowed(&self.counts[i]), self.ty.small, self.ink.hint, cr, Align::End);
                }
            }
            What::More => {
                let here = more.iter().any(|i| self.menu.items[*i].id == state.current);
                // Where the page that is open is one of these, its name is said too.
                let open = more.iter().map(|i| &self.menu.items[*i]).find(|e| e.id == state.current);
                let label = open.map_or_else(|| self.word("more").to_owned(), |e| format!("{}: {}", self.word("more"), e.label));
                // In a bar the open page is seen too, though it is under More: by its icon, and its name where More holds
                // it. More never grows for it: what is chosen moves nothing.
                let bar = self.kind == Kind::Bar && !s.bare;
                let names = open.filter(|_| bar).zip(more.iter().copied().find(|i| self.menu.items[*i].id == state.current));
                b.say("frame.more", "more", "button", &label, r, here, Some(state.more));
                // The ground is the open page's alone: what is under More says itself that it is open.
                if self.kind == Kind::Tabs {
                    self.stacked(b, "frame.more", "more", self.word("more"), r, here);
                } else if s.bare {
                    self.round(b, "frame.more", open.map_or("more", |e| &e.icon), r, here, bevel);
                } else if let Some((e, i)) = names {
                    let whole = self.tab_w(self.widths[i], true) <= r.w;
                    let name: &'s str = if self.shout[i].is_empty() { &e.label } else { &self.shout[i] };
                    self.tab(b, "frame.more", "more", &e.icon, if whole { name } else { &self.more }, r, here, s.k, named, bevel);
                } else {
                    self.tab(b, "frame.more", "more", "more", &self.more, r, here, s.k, named, bevel);
                }
                let focus = self.group_focus(NAV, at[NAV]);
                at[NAV] += 1;
                b.stop("frame.more", "more", r, self.tab_corner(r), focus, None);
            }
            What::Group(first) => {
                let name: &'s str = &self.menu.items[first].group;
                let here = self.menu.items.iter().any(|e| e.group == *name && e.id == state.current);
                let open = state.group == *name;
                b.say(name, "group", "button", name, r, here, Some(open));
                self.tab(b, name, "group", "", name, r, here, s.k, named, bevel);
                let focus = self.group_focus(NAV, at[NAV]);
                at[NAV] += 1;
                b.stop(name, "group", r, self.tab_corner(r), focus, None);
            }
        }
    }

    fn tab_corner(&self, r: Rect) -> f32 {
        match self.finish {
            Finish::Cable | Finish::Tele | Finish::Cross | Finish::Under => 0.0,
            Finish::Bevel => self.corner.min(4.0),
            _ if self.kind == Kind::Column => self.corner.min(r.h / 2.0),
            _ => r.h / 2.0,
        }
    }

    /// A tab: an icon and a label, the current one marked in the look's way. The one with focus is written as
    /// strongly as the current one, and has the ring but no ground.
    #[allow(clippy::too_many_arguments)]
    fn tab<'s>(
        &'s self,
        b: &mut Brush<'_, 's>,
        node: &'s str,
        part: &'s str,
        icon: &'s str,
        label: &'s str,
        r: Rect,
        current: bool,
        k: usize,
        named: bool,
        bevel: bool,
    ) {
        let corner = self.tab_corner(r);
        let p = self.paint(b.lit);
        let mut ink = if current { p.strong } else { p.text };
        let mut mark = p.mark;
        match self.finish {
            _ if self.kind == Kind::Column => {
                if current {
                    b.fill(node, r, self.ink.selected, corner);
                    let bar = Rect::new(r.x, r.y + r.h * 0.2, 3.0, r.h * 0.6);
                    b.fill(node, bar, self.ink.mark, 1.5);
                }
            }
            Finish::Pill | Finish::Gloss | Finish::Tv => {
                if current {
                    b.fill(node, r, p.tint, corner);
                }
            }
            Finish::Under | Finish::Cross => {
                if current {
                    b.fill(node, Rect::new(r.x, r.y + r.h - 2.0, r.w, 2.0), if b.lit { p.strong } else { self.ink.mark_plain }, 0.0);
                }
                mark = if b.lit { p.strong } else { self.ink.mark_plain };
            }
            Finish::Cable => {
                if current {
                    b.fill(node, r, self.ink.accent, 0.0);
                    ink = self.ink.on_accent;
                } else {
                    b.outline(node, r, self.ink.outline, 1.0, 0.0);
                    ink = self.ink.selected_text;
                }
                mark = ink;
            }
            Finish::Bevel => {
                let words = self.bevel_words();
                if current {
                    b.fill(node, r, self.ink.accent, corner);
                    ink = self.ink.on_accent;
                } else {
                    b.put(
                        node,
                        "",
                        r,
                        When::Always,
                        Paint::Fade { from: self.ink.on_image, to: mix(self.ink.on_image, self.ink.hint, 0.7), down: true, corner },
                    );
                    b.outline(node, r, mix(words, clear(words), 0.4), 1.0, corner);
                    ink = words;
                }
                mark = ink;
            }
            Finish::Tele => {
                let keys = [self.ink.danger, self.ink.success, self.ink.warning, self.ink.accent];
                b.fill(node, Rect::new(r.x, r.y + r.h - 4.0, r.w, 4.0), keys[k % 4], 0.0);
                if current {
                    b.fill(node, Rect { h: r.h - 4.0, ..r }, self.ink.selected, 0.0);
                }
                ink = self.ink.selected_text;
            }
        }
        let _ = bevel;
        let line = self.ty.label.line;
        let side = (r.h * 0.4).round();
        let shown_icon = !icon.is_empty() && !matches!(self.finish, Finish::Tele | Finish::Cross) || self.kind == Kind::Column;
        let column_closed = self.kind == Kind::Column && !named;
        if column_closed {
            // An icon alone says everything a closed rail says, so it is two thirds of its row.
            let d = (r.h * 0.66).round().max(line);
            let ir = Rect::new(r.x + (r.w - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
            let (icon, quiet) = (if icon.is_empty() { "list" } else { icon }, if current { mark } else { p.icon });
            b.icon(node, icon, ir, quiet);
            if !current && quiet != p.strong {
                b.put(node, part, ir, When::Focused, Paint::Icon { name: icon, colour: p.strong });
            }
            return;
        }
        // Written in the quieter colour, which is not enough for the one with focus.
        let quiet = !current && ink == p.text && ink != p.strong;
        let mut x = r.x + side;
        if shown_icon && !icon.is_empty() {
            let ir = Rect::new(x, r.y + (r.h - line) / 2.0, line, line);
            b.icon(node, icon, ir, if current { mark } else { ink });
            if quiet {
                b.put(node, part, ir, When::Focused, Paint::Icon { name: icon, colour: p.strong });
            }
            x += line + r.h * 0.2;
        }
        let style = if self.finish == Finish::Cross { self.ty.title } else { self.ty.label };
        let style = if current || self.finish == Finish::Tele { heavy(&style, &self.ty) } else { style };
        let tr = Rect::new(x, r.y, (r.x + r.w - side - x).max(0.0), r.h - if self.finish == Finish::Tele { 4.0 } else { 0.0 });
        let align = if shown_icon || self.kind == Kind::Column { Align::Start } else { Align::Centre };
        b.text(node, Cow::Borrowed(label), style, ink, tr, align);
        if quiet && !label.is_empty() {
            let at = Rect { y: tr.y + (tr.h - style.line) / 2.0, h: style.line, ..tr };
            b.put(node, part, at, When::Focused, Paint::Text { text: Cow::Borrowed(label), style, colour: p.strong, lines: 1, align });
        }
    }

    /// A phone's tab: its icon over its name.
    fn stacked<'s>(&'s self, b: &mut Brush<'_, 's>, node: &'s str, icon: &'s str, label: &'s str, r: Rect, current: bool) {
        let line = self.ty.tab_icon;
        let small = self.ty.tab;
        let top = r.y + (r.h - line - small.line) / 2.0;
        let pw = (line * 2.2).min(r.w - 4.0);
        let pill = Rect::new(r.x + (r.w - pw) / 2.0, top - 2.0, pw, line + 4.0);
        if current {
            b.fill(node, pill, self.ink.selected, pill.h / 2.0);
        }
        let ink = if current { self.ink.selected_text } else { self.ink.text };
        b.icon(node, icon, Rect::new(r.x + (r.w - line) / 2.0, top, line, line), if current { self.ink.mark } else { ink });
        b.text(node, Cow::Borrowed(label), small, ink, Rect::new(r.x + 2.0, top + line, r.w - 4.0, small.line), Align::Centre);
    }

    /// A round button with an icon.
    fn round<'s>(&'s self, b: &mut Brush<'_, 's>, node: &'s str, icon: &'s str, r: Rect, current: bool, bevel: bool) {
        let d = r.h.min(r.w);
        let c = Rect::new(r.x + (r.w - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
        let p = self.paint(b.lit);
        if current {
            b.fill(node, c, p.tint, d / 2.0);
        }
        let ink = if bevel {
            self.bevel_words()
        } else if current {
            p.mark
        } else {
            p.icon
        };
        b.icon(node, icon, c.inset(d * 0.22), ink);
    }

    /// The server's badge and name.
    fn brand<'s>(&'s self, b: &mut Brush<'_, 's>, r: Rect, bevel: bool, named: bool, at: &mut [usize; 8]) {
        let d = self.badge();
        let centred = self.kind == Kind::Column && !named;
        let corner = self.corner.min(d / 4.0);
        // A brushed bar shows the name in a dark window, as a receiver's front does: the name keeps
        // the colours it has everywhere else, the owner's own among them, and they can be read.
        let plate = bevel && !centred;
        let inner = if plate { Rect { x: r.x + self.pad, w: (r.w - 2.0 * self.pad).max(0.0), ..r } } else { r };
        if plate {
            let c = self.tab_corner(r);
            b.fill("frame.brand", r, self.ink.background, c);
            b.outline("frame.brand", r, faint(self.bevel_words(), 0.55), 1.0, c);
        }
        let bx = if centred { r.x + (r.w - d) / 2.0 } else { inner.x };
        let badge = Rect::new(bx, r.y + (r.h - d) / 2.0, d, d);
        b.say("frame.brand", "brand", "link", &self.server.name, r, false, None);
        if self.mark.is_empty() {
            let url = if self.server.picture.is_empty() { LOGO } else { &self.server.picture };
            let before = Colour::default();
            b.put("frame.brand", "", badge, When::Always, Paint::Picture { url, fill: false, corner, before, tint: None, whole: false });
        } else {
            if b.lit {
                b.fill("frame.brand", badge, faint(self.ink.on_image, 0.2), corner);
            } else {
                b.fill("frame.brand", badge, self.ink.surface, corner);
                b.outline("frame.brand", badge, self.ink.border, 1.0, corner);
            }
            let mark = TextStyle { size: (d * 0.5).round(), line: d, ..self.ty.name };
            b.text("frame.brand", Cow::Borrowed(&self.mark), mark, self.hue(NameHue::Accent, b.lit), badge, Align::Centre);
        }
        if !centred {
            let x = badge.x + d + self.pad;
            self.name_in(b, "frame.brand", Rect::new(x, r.y, (inner.x + inner.w - x).max(0.0), r.h), self.ty.name);
        }
        // A television's remote skips the name, as the website's does: Home is the first tab.
        if !self.tv {
            let focus = self.group_focus(BRAND, at[BRAND]);
            at[BRAND] += 1;
            b.stop("frame.brand", "brand", r, corner, focus, Some(Cow::Owned(Action::navigate("/"))));
        }
    }

    /// How wide a line of the runs from one to another is, at full size.
    fn line_w(&self, from: usize, to: usize) -> f32 {
        match self.name.get(from..to) {
            Some([first, .., last]) => last.at + last.ink - first.at,
            Some([only]) => only.ink,
            _ => 0.0,
        }
    }

    /// Whether a line may end before a run: between two words.
    fn between_words(&self, k: usize) -> bool {
        k == 0 || k >= self.name.len() || self.name[k - 1].text.ends_with(' ') || self.name[k].text.starts_with(' ')
    }

    /// How the server's name fits in a width and a height: the scale its type is drawn at, the runs
    /// of each line, and whether its room is too small for it. A name that fits is never changed.
    /// One that doesn't goes on two lines where the height holds two, broken between words, or is
    /// drawn smaller, down to three quarters. Only in a room too small for that is it smaller still:
    /// it is always whole.
    fn fit_name(&self, room: f32, high: f32) -> (f32, Vec<(usize, usize)>, bool) {
        let n = self.name.len();
        // Half a pixel either way is rounding, not a name too long.
        let fits = |from: usize, to: usize, scale: f32| self.line_w(from, to) * scale <= room + 0.5;
        if fits(0, n, 1.0) {
            return (1.0, vec![(0, n)], false);
        }
        let two = [1.0, 0.9, 0.8, 0.75].into_iter().filter(|s| 2.0 * (self.ty.name.size * s * 1.2).round() <= high + 0.5);
        let breaks: Vec<usize> = (1..n).filter(|k| self.between_words(*k)).collect();
        for scale in two.clone() {
            if let Some(&k) = breaks.iter().rev().find(|k| fits(0, **k, scale) && fits(**k, n, scale)) {
                return (scale, vec![(0, k), (k, n)], false);
            }
        }
        let scale = (room / self.line_w(0, n).max(1.0)).clamp(0.75, 1.0);
        if fits(0, n, scale) {
            return (scale, vec![(0, n)], false);
        }
        // On the one line, or on the two that let it be largest.
        let of = |wide: f32| (room / wide.max(1.0)).clamp(0.05, 0.75);
        let lines = (high / 2.0).floor() / (self.ty.name.size * 1.2);
        let two = |k: usize| of(self.line_w(0, k).max(self.line_w(k, n))).min(lines);
        match breaks.into_iter().max_by(|a, b| two(*a).total_cmp(&two(*b))) {
            Some(k) if two(k) > of(self.line_w(0, n)) => (two(k), vec![(0, k), (k, n)], true),
            _ => (of(self.line_w(0, n)), vec![(0, n)], true),
        }
    }

    /// Draws the server's name, run by run, in a rect, as [`Frame::fit_name`] fits it.
    fn name_in<'s>(&'s self, b: &mut Brush<'_, 's>, node: &'s str, r: Rect, style: TextStyle) {
        let (scale, lines, _) = self.fit_name(r.w, r.h);
        let size = style.size * scale;
        let line = if lines.len() > 1 { (size * 1.2).round() } else { r.h };
        let top = r.y + (r.h - line * lines.len() as f32) / 2.0;
        let lit = b.lit;
        let set = |weight: u16| TextStyle { size, weight, line: if lines.len() > 1 { line } else { style.line }, ..style };
        for (row, &(from, to)) in lines.iter().enumerate() {
            let runs = &self.name[from..to];
            // A line's last run is drawn without the spaces after it.
            let last = runs.len().saturating_sub(1);
            // The runs stand in the name's own order, not the app's: a Latin name is read from the left in an Arabic app
            // too.
            let widths: Vec<f32> = runs.iter().enumerate().map(|(k, run)| if k == last { run.ink } else { run.w } * scale).collect();
            let levels: Vec<Level> = runs.iter().map(|run| run.level).collect();
            let whole: f32 = widths.iter().sum();
            let mut places = vec![0.0; widths.len()];
            let mut left = 0.0;
            for k in BidiInfo::reorder_visual(&levels) {
                // From the side the app is read from, as every place in the frame is before it is turned.
                places[k] = r.x + if self.window.right_to_left { whole - left - widths[k] } else { left };
                left += widths[k];
            }
            let y = top + row as f32 * line;
            for (k, run) in runs.iter().enumerate() {
                let s = set(if run.bold { style.weight.max(700) } else { style.weight });
                let align = if run.level.is_rtl() == self.window.right_to_left { Align::Start } else { Align::End };
                let text = if k == last { run.text.trim_end_matches(' ') } else { run.text };
                // Its box is as wide as it is alone, which may be a hair more than its share of the line: it is never cut.
                let room = widths[k].max(run.own * scale);
                let x = if align == Align::Start { places[k] } else { places[k] + widths[k] - room };
                b.text(node, Cow::Borrowed(text), s, self.hue(run.colour, lit), Rect::new(x, y, room, line), align);
            }
        }
    }

    /// The status bar: who is here, what the page says, the server's name and the time.
    fn status<'s>(&'s self, b: &mut Brush<'_, 's>, r: Rect, state: &FrameState, doc: Option<&'s Document>, measure: &mut dyn TextMeasure) {
        let [st, se, _, ss] = self.safe();
        b.fill("frame.statusBar", r, self.ink.background, 0.0);
        b.fill("frame.statusBar", Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), self.ink.border, 0.0);
        let inside = b.say("frame.statusBar", "", "status", self.word("status"), r, false, None);
        let before = b.inside.replace(inside);
        let row = Rect::new(ss + self.gap, st + self.pad, r.w - ss - se - 2.0 * self.gap, r.h - st - 2.0 * self.pad);
        let mut x = row.x;
        let items = doc.and_then(|d| d.regions.as_ref()).map(|r| r.status_bar.as_slice()).unwrap_or_default();
        if items.iter().any(|i| i.kind == "profile") {
            let d = row.h.min(self.bh);
            let c = Rect::new(x, row.y + (row.h - d) / 2.0, d, d);
            b.fill("frame.statusBar", c, self.ink.accent, d / 2.0);
            b.icon("frame.statusBar", "user", c.inset(d * 0.25), self.ink.on_accent);
            x += d + self.pad;
        }
        for it in items.iter().filter(|i| matches!(i.kind.as_str(), "text" | "profile") && !i.text.is_empty()) {
            let tw = measure.measure(&it.text, &self.ty.label, f32::INFINITY, 1).width.ceil().min(row.x + row.w / 2.0 - x).max(0.0);
            b.say(&it.id, "", "text", &it.text, Rect::new(x, row.y, tw, row.h), false, None);
            b.text(
                &it.id,
                Cow::Borrowed(it.text.as_str()),
                self.ty.label,
                self.ink.selected_text,
                Rect::new(x, row.y, tw, row.h),
                Align::Start,
            );
            x += tw + self.gap;
        }
        let mut ex = row.x + row.w;
        if !state.clock.is_empty() {
            let cw = measure.measure(&state.clock, &self.ty.name, f32::INFINITY, 1).width.ceil();
            ex -= cw;
            let cr = Rect::new(ex, row.y, cw, row.h);
            b.say("frame.clock", "", "timer", &state.clock, cr, false, None);
            b.text("frame.clock", Cow::Owned(state.clock.clone()), self.ty.name, self.ink.selected_text, cr, Align::End);
            ex -= self.gap;
        }
        if items.iter().any(|i| i.kind == "server") {
            let (nw, _) = self.name_size((ex - x).max(0.0), row.h);
            ex -= nw;
            b.say("frame.statusBar", "", "text", &self.server.name, Rect::new(ex, row.y, nw, row.h), false, None);
            self.name_in(b, "frame.statusBar", Rect::new(ex, row.y, nw, row.h), self.ty.name);
        }
        b.inside = before;
    }

    /// The keys a remote has for the frame, in one line over the page's foot.
    #[allow(clippy::too_many_arguments)]
    fn legend<'s>(
        &'s self,
        b: &mut Brush<'_, 's>,
        r: Rect,
        hints: Rect,
        state: &FrameState,
        has_dock: bool,
        own: Option<&Theme>,
        measure: &mut dyn TextMeasure,
    ) {
        let of = |token: &str| own.map(|own| own.colour(token));
        let strong = of("fg").unwrap_or(self.ink.selected_text);
        let line = r.h;
        let has_keys = self.legend && !has_dock;
        // A page's own keys are in that line: a clock is under them then.
        let under = self.window.height - self.safe()[2] + ((self.safe()[2] - line) / 2.0).max(0.0);
        let r = if has_dock && self.legend { Rect { y: under, ..r } } else { r };
        let mut ex = r.x + r.w;
        if has_keys {
            // No bar: the page fades out above the line into its ground, which is whole behind the words and down to
            // the edge. A page's dock does the same.
            let ground = Colour(own.unwrap_or(&self.theme).colour("bg").0 | 255);
            let fade = Rect { y: hints.y - HINTS_FADE, h: HINTS_FADE, ..hints };
            b.put("frame.legend", "", fade, When::Always, Paint::Fade { from: clear(ground), to: ground, down: true, corner: 0.0 });
            b.fill("frame.legend", Rect { h: self.window.height - hints.y, ..hints }, ground, 0.0);
        }
        if self.clock_dock && !state.clock.is_empty() {
            let cw = measure.measure(&state.clock, &self.ty.label, f32::INFINITY, 1).width.ceil();
            ex -= cw;
            let cr = Rect::new(ex, r.y, cw, line);
            b.say("frame.clock", "", "timer", &state.clock, cr, false, None);
            b.text("frame.clock", Cow::Owned(state.clock.clone()), self.ty.label, strong, cr, Align::End);
            ex -= self.gap;
        }
        // A page with a dock has the keys in it.
        if !has_keys {
            return;
        }
        // The same keys and words as a page's dock has: a key cap and what it does.
        // A key whose cap says what it does has no word after it: "Back" is said once.
        let language = if state.language.is_empty() { &self.menu.language } else { &state.language };
        let word = |id: &str| crate::words::word(language, id);
        let hold = crate::words::fill(language, "keyHold", &[("key", "OK")]);
        let keys: [(Cow<'static, str>, &'static str); 3] =
            [(Cow::Borrowed("OK"), word("keySelect")), (Cow::Borrowed(word("keyBack")), ""), (Cow::Owned(hold), word("options"))];
        let small = self.ty.small;
        for (key, label) in keys.into_iter().rev() {
            let lw = if label.is_empty() { 0.0 } else { measure.measure(label, &small, f32::INFINITY, 1).width.ceil() + self.pad };
            let kw = measure.measure(&key, &small, f32::INFINITY, 1).width.ceil() + self.pad * 2.0;
            ex -= lw;
            if !label.is_empty() {
                b.text(
                    "frame.legend",
                    Cow::Borrowed(label),
                    small,
                    of("fg2").unwrap_or(self.ink.text),
                    Rect::new(ex + self.pad, r.y, lw - self.pad, line),
                    Align::Start,
                );
            }
            ex -= kw;
            let cap = Rect::new(ex, r.y, kw, line);
            b.fill("frame.legend", cap, of("bg3").unwrap_or(self.ink.surface), 4.0);
            b.outline("frame.legend", cap, of("borderStrong").unwrap_or(self.ink.outline), 1.0, 4.0);
            b.text("frame.legend", key, small, strong, cap, Align::Centre);
            ex -= self.gap;
        }
    }

    /// The system dock a page asks for: round buttons, the current one larger.
    fn system<'s>(&'s self, b: &mut Brush<'_, 's>, g: &Geom, state: &FrameState, doc: Option<&'s Document>) {
        let Some(area) = self.system_rect(doc, g) else { return };
        let Some(entries) = doc.and_then(|d| d.regions.as_ref()).map(|r| &r.system_dock) else { return };
        let inside = b.say("frame.systemDock", "", "navigation", self.word("system"), area, false, None);
        let before = b.inside.replace(inside);
        let d = (self.bh * 1.25).round();
        let big = (d * 1.3).round();
        let current = entries.iter().position(|e| e.route == state.route).or_else(|| entries.iter().position(|e| e.current));
        let mut along = 0.0;
        for (k, e) in entries.iter().enumerate() {
            let on = current == Some(k);
            let size = if on { big } else { d };
            let c = if self.system_side {
                Rect::new(area.x + (big - size) / 2.0, area.y + along, size, size)
            } else {
                Rect::new(area.x + along, area.y + (big - size) / 2.0, size, size)
            };
            along += size + self.gap;
            b.fill(&e.id, c, if on { self.ink.accent } else { self.ink.surface }, size / 2.0);
            b.outline(&e.id, c, self.ink.outline, 1.0, size / 2.0);
            b.icon(&e.id, &e.icon, c.inset(size * 0.27), if on { self.ink.on_accent } else { self.ink.selected_text });
            b.say(&e.id, "", "link", &e.label, c, on, None);
            if on && !self.system_side {
                let lr = Rect::new(c.x - self.gap, c.y + c.h, c.w + 2.0 * self.gap, self.ty.small.line);
                b.text(&e.id, Cow::Borrowed(e.label.as_str()), self.ty.small, self.ink.selected_text, lr, Align::Centre);
            }
            let present = if e.present.is_empty() { None } else { Some(e.present.clone()) };
            let action = Action { present: present.unwrap_or_default(), ..Action::navigate(e.route.clone()) };
            b.stop(&e.id, "", c, size / 2.0, self.group_focus(SYSTEM, k), Some(Cow::Owned(action)));
        }
        b.inside = before;
    }

    /// The corner view's card: the app draws the view in its top, and under it are what plays
    /// there and the buttons to open its page and to close it.
    fn corner<'s>(&'s self, b: &mut Brush<'_, 's>, state: &FrameState, doc: Option<&'s Document>) {
        let (Some(c), Some(at)) = (state.corner.as_ref(), self.corner_at(doc, state)) else { return };
        // The brush turns what it is given for a language read from the right.
        let card = self.turned(at.card);
        let radius = self.corner.min(self.bh / 2.0);
        b.fill("frame.corner", card, self.ink.surface, radius);
        b.outline("frame.corner", card, self.ink.border, 1.0, radius);
        let inside = b.say("frame.corner", "", "region", &c.label, card, false, None);
        let before = b.inside.replace(inside);
        let row = Rect::new(card.x, card.y + card.h - self.bh, card.w, self.bh);
        let close = Rect::new(row.x + row.w - self.bh, row.y, self.bh, self.bh);
        let open = Rect { x: close.x - self.bh, ..close };
        let shift = Rect { x: open.x - self.bh, ..open };
        let words = Rect::new(row.x + self.gap, row.y, (shift.x - row.x - 2.0 * self.gap).max(0.0), row.h);
        b.text("frame.corner", Cow::Owned(c.label.clone()), self.ty.label, self.ink.selected_text, words, Align::Start);
        if c.moving {
            b.fill("frame.corner", shift, self.ink.selected, self.bh / 2.0);
        }
        for (k, (part, icon, r, say, action)) in [
            ("cornerMove", "move", shift, format!("Move {}", c.label), None),
            ("cornerExpand", "expand", open, format!("Open {}", c.label), Some(Cow::Owned(Action::navigate(c.to.clone())))),
            ("cornerClose", "close", close, format!("Close {}", c.label), None),
        ]
        .into_iter()
        .enumerate()
        {
            b.icon("frame.corner", icon, r.inset(self.bh * 0.25), self.ink.icon);
            b.say("frame.corner", part, "button", &say, r, c.moving && part == "cornerMove", None);
            b.stop("frame.corner", part, r, self.bh / 2.0, self.group_focus(CORNER, k), action);
        }
        b.inside = before;
    }

    /// A library's drawer: its name and how many titles it has, then its views.
    fn drawer<'s>(&'s self, b: &mut Brush<'_, 's>, g: &Geom, lib: i64, state: &FrameState, opened: bool, root: usize) {
        let Some(i) =
            self.menu.items.iter().position(|e| e.drawer.is_some() && e.params.get("library").is_some_and(|l| l.parse() == Ok(lib)))
        else {
            return;
        };
        let Some(d) = self.menu.items[i].drawer.as_ref() else { return };
        let [st, _, sb, _] = self.safe();
        let col_w = if opened { self.open_w + self.safe()[3] } else { g.nav.w };
        let x = if self.edge == Edge::Start { col_w } else { self.window.width - col_w - self.drawer_w };
        let r = Rect::new(x, g.nav.y, self.drawer_w, g.nav.h);
        b.inside = Some(root);
        b.fill("frame.nav.drawer", r, self.ink.surface, 0.0);
        b.outline("frame.nav.drawer", r, self.ink.border, 1.0, 0.0);
        let inside = b.say("frame.nav.drawer", "", "navigation", &d.title, r, false, None);
        b.inside = Some(inside);
        let mut y = r.y + (if g.status.is_some() { 0.0 } else { st }) + self.gap;
        let icon = (self.bh * 1.2).round();
        let ir = Rect::new(r.x + self.gap, y, icon, icon);
        b.fill("frame.nav.drawer", ir, self.ink.selected, self.corner.min(icon / 4.0));
        b.icon("frame.nav.drawer", &d.icon, ir.inset(icon * 0.25), self.ink.accent);
        let tx = ir.x + icon + self.pad;
        let tw = r.x + r.w - self.gap - tx;
        let heading = self.ty.heading;
        let has_count = !self.counts[i].is_empty();
        let ty = if has_count { y + (icon - heading.line - self.ty.small.line) / 2.0 } else { y + (icon - heading.line) / 2.0 };
        b.say("frame.nav.drawer", "", "heading 2", &d.title, Rect::new(tx, ty, tw, heading.line), false, None);
        b.text(
            "frame.nav.drawer",
            Cow::Borrowed(d.title.as_str()),
            heading,
            self.ink.selected_text,
            Rect::new(tx, ty, tw, heading.line),
            Align::Start,
        );
        if has_count {
            b.text(
                "frame.nav.drawer",
                Cow::Borrowed(self.counts[i].as_str()),
                self.ty.small,
                self.ink.hint,
                Rect::new(tx, ty + heading.line, tw, self.ty.small.line),
                Align::Start,
            );
        }
        y += icon + self.gap;
        for (k, v) in d.views.iter().enumerate() {
            if y + self.bh > r.y + r.h - sb {
                break;
            }
            let vr = Rect::new(r.x + self.pad, y, r.w - 2.0 * self.pad, self.bh);
            let here = !state.route.is_empty() && state.route == v.route;
            b.say(&v.id, "view", "link", &v.label, vr, here, None);
            if here {
                b.fill(&v.id, vr, self.ink.selected, self.corner.min(vr.h / 2.0));
            }
            let line = self.ty.label.line;
            b.icon(
                &v.id,
                &v.icon,
                Rect::new(vr.x + vr.h * 0.3, vr.y + (vr.h - line) / 2.0, line, line),
                if here { self.ink.mark } else { self.ink.icon },
            );
            let lx = vr.x + vr.h * 0.3 + line + vr.h * 0.25;
            b.text(
                &v.id,
                Cow::Borrowed(v.label.as_str()),
                self.ty.label,
                if here { self.ink.selected_text } else { self.ink.text },
                Rect::new(lx, vr.y, vr.x + vr.w - lx, vr.h),
                Align::Start,
            );
            b.stop(&v.id, "view", vr, self.corner.min(vr.h / 2.0), self.group_focus(DRAWER, k), Some(Cow::Borrowed(&self.views[i][k])));
            y += self.bh + self.row_gap;
        }
        b.inside = Some(root);
    }

    /// The list under More or a group: by the button, or a sheet over a phone's bar.
    #[allow(clippy::too_many_arguments)]
    fn list<'s>(&'s self, b: &mut Brush<'_, 's>, g: &Geom, anchor: Rect, items: &[usize], group: usize, state: &FrameState, root: usize) {
        let (w, h) = (self.window.width, self.window.height);
        let heading_h = self.ty.small.line + self.pad;
        let sheet = self.kind == Kind::Tabs;
        let widest = items.iter().map(|i| self.widths[*i] + self.bh * 2.0).fold(anchor.w, f32::max);
        let one = self.more_w.max(widest).min(w - 2.0 * self.gap);
        let up = anchor.y + anchor.h / 2.0 > h / 2.0;
        let room = if up { anchor.y - self.pad - g.insets[0] } else { h - anchor.y - anchor.h - self.pad - self.safe()[2] };
        // How far down each entry begins past the one before it: its row, and its group's heading over the first of one.
        let headed = |k: usize| {
            let g = &self.menu.items[items[k]].group;
            group == MORE && !g.is_empty() && (k == 0 || self.menu.items[items[k - 1]].group != *g)
        };
        let steps: Vec<f32> = (0..items.len()).map(|k| self.bh + self.row_gap + if headed(k) { heading_h } else { 0.0 }).collect();
        // One column where it has room; a longer list stands in as few columns as show all of it, as wide as the
        // window lets it. Only what is still too long then scrolls.
        // Beside a menu down a side such a list has the whole height, not only what is over or under its button.
        let aside = matches!(self.edge, Edge::Start | Edge::End)
            && !sheet
            && (self.kind == Kind::Column || steps.iter().sum::<f32>() + 2.0 * self.pad > room);
        let (room, wide) = if aside {
            let free = if self.edge == Edge::Start { w - anchor.x - anchor.w } else { anchor.x };
            (h - g.insets[0] - g.insets[2].max(self.safe()[2]) - 2.0 * self.pad, free - self.pad - self.gap)
        } else {
            (room, w - 2.0 * self.gap)
        };
        let inner = (room.max(self.bh * 2.0) - 2.0 * self.pad).max(1.0);
        // The columns an entry each stands in, how high the highest is, and how wide each is: as its own widest entry.
        let laid = |most: usize| {
            let (at, content) = columns(&steps, inner, most);
            let mut widths = vec![0.0f32; at.last().map_or(1, |c| c + 1)];
            for (k, c) in at.iter().enumerate() {
                widths[*c] = widths[*c].max(self.widths[items[k]] + self.bh * 2.0);
            }
            (at, content, widths)
        };
        let mut best = laid(1);
        for most in 2..=COLUMNS {
            let next = laid(most);
            if best.1 <= inner + 0.5 || next.2.iter().sum::<f32>() > wide {
                break;
            }
            best = next;
        }
        let (columns, content, mut widths) = best;
        if let [only] = &mut widths[..] {
            *only = one.min(wide);
        }
        let lw = if sheet { w - 2.0 * self.gap } else { widths.iter().sum() };
        // A sheet is as wide as the window: its columns share what is over.
        let spare = (lw - widths.iter().sum::<f32>()) / widths.len() as f32;
        widths.iter_mut().for_each(|c| *c += spare);
        let tall = content + 2.0 * self.pad;
        let lh = tall.min(room.max(self.bh * 2.0));
        let x = match self.edge {
            _ if sheet => self.gap,
            Edge::Start if aside => anchor.x + anchor.w + self.pad,
            _ if aside => anchor.x - self.pad - lw,
            _ => (anchor.x + anchor.w - lw).clamp(self.gap, (w - lw - self.gap).max(self.gap)),
        };
        let y = if aside {
            // As near its button as the window lets it stand.
            let top = g.insets[0] + self.pad;
            (anchor.y + (anchor.h - lh) / 2.0).clamp(top, (top + room - lh).max(top))
        } else if up {
            anchor.y - self.pad - lh
        } else {
            anchor.y + anchor.h + self.pad
        };
        let r = Rect::new(x, y, lw, lh);
        let corner = self.corner.min(16.0);
        b.inside = Some(root);
        b.fill(GROUPS[group], r, self.ink.surface, corner);
        b.outline(GROUPS[group], r, self.ink.outline, 1.0, corner);
        let inside = b.say(GROUPS[group], "", "list", if group == MORE { self.word("more") } else { &state.group }, r, false, None);
        b.inside = Some(inside);
        // A list longer than its room scrolls: every entry can be reached.
        if tall > lh + 0.5 {
            let inner = Rect::new(r.x, r.y + self.pad, r.w, r.h - 2.0 * self.pad);
            let content = tall - 2.0 * self.pad;
            b.out.scrollers.push(Scroller {
                node: GROUPS[group],
                rect: b.turned(inner),
                content,
                covers: [0.0, content],
                from_right: false,
                down: true,
                start: 0.0,
            });
            b.scroller = Some(b.out.scrollers.len() - 1);
        }
        let mut y = r.y + self.pad;
        let mut cx = r.x;
        for (k, &i) in items.iter().enumerate() {
            let e = &self.menu.items[i];
            if k > 0 && columns[k] != columns[k - 1] {
                y = r.y + self.pad;
                cx += widths[columns[k - 1]];
            }
            let cw = widths[columns[k]];
            if headed(k) {
                let hr = Rect::new(cx + self.gap, y, cw - 2.0 * self.gap, heading_h);
                b.say(GROUPS[group], "", "heading 2", &e.group, hr, false, None);
                b.text(GROUPS[group], Cow::Borrowed(e.group.as_str()), self.ty.small, self.ink.hint, hr, Align::Start);
                y += heading_h;
            }
            let rr = Rect::new(cx + self.pad, y, cw - 2.0 * self.pad, self.bh);
            let here = state.current == e.id;
            b.say(&e.id, "", "link", &e.label, rr, here, None);
            if here {
                b.fill(&e.id, rr, self.ink.selected, self.corner.min(rr.h / 2.0));
            }
            let line = self.ty.label.line;
            b.icon(
                &e.id,
                &e.icon,
                Rect::new(rr.x + rr.h * 0.3, rr.y + (rr.h - line) / 2.0, line, line),
                if here { self.ink.mark } else { self.ink.icon },
            );
            let lx = rr.x + rr.h * 0.3 + line + rr.h * 0.25;
            b.text(
                &e.id,
                Cow::Borrowed(e.label.as_str()),
                self.ty.label,
                if here { self.ink.selected_text } else { self.ink.text },
                Rect::new(lx, rr.y, rr.x + rr.w - lx, rr.h),
                Align::Start,
            );
            b.stop(&e.id, "", rr, self.corner.min(rr.h / 2.0), self.group_focus(group, k), Some(Cow::Borrowed(&self.actions[i])));
            y += self.bh + self.row_gap;
        }
        b.scroller = None;
        b.inside = Some(root);
    }
}

wire! {
    /// A frame as another renderer must lay it out, without points that depend on its fonts: the
    /// page's insets, where the fixed parts are, and every entry in order with what it is.
    NormalisedFrame {
        /// The page's insets in it: top, right, bottom, left.
        insets: [i64; 4],
        ;
        /// The parts the frame draws and where they are: x, y, width, height.
        parts: Vec<NormalisedPart>,
        /// Everything that can be selected, in the order focus meets it within each group.
        entries: Vec<NormalisedEntry>,
    }
}

wire! {
    /// One part of the frame.
    NormalisedPart {
        /// statusBar, brand, nav, search, legend or systemDock.
        id: String,
        /// Where it is: x, y, width, height.
        rect: [i64; 4],
        ;
    }
}

wire! {
    /// One thing in the frame that can be selected.
    NormalisedEntry {
        /// The node: a menu entry's ID.
        node: String,
        /// Where it is: nav, nav.more, nav.group, nav.drawer, search, profile, systemDock.
        group: String,
        /// Its place in its group, from 1.
        order: usize,
        ;
        /// The part of the node, when it has several.
        part: String,
        /// What it is to assistive technology: link, button, menuitem.
        role: String,
        /// What is read out.
        label: String,
        /// It is the current one.
        selected: bool,
        /// It opens a list or a drawer, which is open.
        expanded: Option<bool>,
    }
}

impl Frame<'_> {
    /// The frame laid out as another renderer must match it (`witty screens test --layouts`).
    pub fn normalise(&self, scene: &Scene<'_>, doc: Option<&Document>) -> NormalisedFrame {
        let whole = |r: Rect| [r.x, r.y, r.w, r.h].map(|v| v.round() as i64);
        let mut counted: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        let entries = scene
            .stops
            .iter()
            .map(|s| {
                let group = s.focus.map_or("", |f| f.group.as_str());
                let order = counted.entry(group).or_default();
                *order += 1;
                let said = scene.access.iter().find(|a| a.node == s.node && a.part == s.part);
                NormalisedEntry {
                    node: s.node.into(),
                    group: group.strip_prefix("frame.").unwrap_or(group).into(),
                    order: *order,
                    part: s.part.into(),
                    role: said.map(|a| a.role.clone()).unwrap_or_default(),
                    label: said.map(|a| a.label.clone()).unwrap_or_default(),
                    selected: said.is_some_and(|a| a.selected),
                    expanded: said.and_then(|a| a.expanded),
                }
            })
            .collect();
        NormalisedFrame {
            insets: self.page(doc).insets.map(|v| v.round() as i64),
            parts: self.parts(doc).into_iter().map(|(id, r)| NormalisedPart { id: id.into(), rect: whole(r) }).collect(),
            entries,
        }
    }
}
