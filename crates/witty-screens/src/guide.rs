// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How live TV looks: the guide (a `TimeGrid`), and every other part of it that an app draws itself,
//! such as a channel's banner. [`tv_theme`] turns a look and what a person changed in it into one whole
//! set of values: shapes, as a table of proportions, corners, rules and type; colours, all worked out from
//! those a person may choose; and what lies over a picture. Every pairing of words and what they are on
//! keeps the contrast people need, whatever was chosen.

use crate::scene::{Colour, Family, Rect, Theme};
use crate::{Document, Node, Props, PropsExt};
use serde::Serialize;

/// What draws the edges of a guide's cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Edges {
    /// Space between them.
    Space,
    /// A raised edge: light above, dark below.
    Bevel,
    /// A thin rule after each and under each row.
    Rules,
    /// A line around each, and no fill.
    Outline,
    /// Nothing.
    None,
}

/// A choice with a name in a page: each of them, and the name it goes by.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($(#[$each:meta])* $one:ident = $says:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { $($(#[$each])* $one),+ }

        impl $name {
            fn read(says: &str) -> Option<Self> {
                match says { $($says => Some(Self::$one),)+ _ => None }
            }
        }
    };
}

choice! {
    /// The clock beside the preview.
    Clock {
        /// None: the time stands on the ruler alone.
        None = "none",
        /// One as tall as the preview has room for.
        Big = "big",
    }
}
choice! {
    /// A side, as the language is read.
    Side {
        /// Where a line starts.
        Start = "start",
        /// Where it ends.
        End = "end",
    }
}
choice! {
    /// What the clock's figures are made of.
    ClockStyle {
        /// The look's type.
        Type = "type",
        /// Seven bars each, lit or dark, as a receiver's.
        Digits = "digits",
        /// Small blocks.
        Blocks = "blocks",
    }
}
choice! {
    /// How what has focus is marked.
    FocusStyle {
        /// A ring in the highlight's colour.
        Ring = "ring",
        /// Filled with it.
        Fill = "fill",
        /// Words and ground change places.
        Invert = "invert",
    }
}
choice! {
    /// How much of what is on has gone by.
    ProgressStyle {
        /// A bar on a paler track.
        Bar = "bar",
        /// Ten blocks.
        Blocks = "blocks",
        /// A line along the foot.
        Line = "line",
    }
}
choice! {
    /// How a mark such as New or a certificate is drawn.
    Badge {
        /// A line around it.
        Outline = "outline",
        /// Filled.
        Solid = "solid",
    }
}
choice! {
    /// The shape of a channel's banner over a picture.
    BannerShape {
        /// As wide as the picture.
        Bar = "bar",
        /// A box of its own.
        Box = "box",
        /// A low strip at the edge.
        Strip = "strip",
    }
}

/// How a guide is built, and the parts of live TV that go with it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideShape {
    /// Its name in a page.
    pub name: &'static str,
    /// A row's height on a phone, a desktop and a television, in points.
    pub rows: [f32; 3],
    /// The channel column's width on a phone, a desktop and a television.
    pub column: [f32; 3],
    /// How much of the page's width the preview starts at.
    pub preview: f32,
    /// How much of the window's height the preview starts at.
    pub high: f32,
    /// How much of the window's height the preview may take.
    pub tall: f32,
    /// The preview stands beside the grid, with its words under it, where there is room for both.
    pub split: bool,
    /// The preview starts on the left.
    pub left: bool,
    /// The programme's picture is behind the top.
    pub art: bool,
    /// The top has a ground of its own.
    pub plate: bool,
    /// The highlighted row's channel takes the highlight's colour.
    pub row_highlight: bool,
    /// Its type.
    pub family: Family,
    /// The type of its numbers and times.
    pub numbers: Family,
    /// Its words are in capitals.
    pub capitals: bool,
    /// A cell's title: a font weight.
    pub weight: u16,
    /// The theme's corner its cells and preview take; empty: square.
    pub corner: &'static str,
    /// What draws the edges of its cells.
    pub edges: Edges,
    /// How thick the rule under the times is.
    pub rule: f32,
    /// A second, thin rule goes with it, as over a newspaper's columns.
    pub double_rule: bool,
    /// Every other row is a shade apart.
    pub stripes: bool,
    /// Cells of what is to come have no fill of their own.
    pub flat: bool,
    /// The channels' numbers stand in blocks of colour.
    pub number_blocks: bool,
    /// The times and the preview's title are in the accent's colour.
    pub accent_words: bool,
    /// The certificate and the marks of what is highlighted stand in badges, not among its words.
    pub badges: bool,
    /// The type role of the preview's title.
    pub title: &'static str,
    /// Its weight.
    pub title_weight: u16,
    /// How much larger than its role it is, away from a phone.
    pub title_scale: f32,
    /// Its type.
    pub title_family: Family,
    /// The clock beside the preview.
    pub clock: Clock,
    /// Its side of the preview.
    pub clock_side: Side,
    /// What its figures are made of.
    pub clock_style: ClockStyle,
    /// How what has focus is marked.
    pub focus: FocusStyle,
    /// How thick that mark's ring is, in points at a desk.
    pub focus_width: f32,
    /// How long a movement takes, in milliseconds. 0: none.
    pub motion_ms: u32,
    /// How much of what is on has gone by.
    pub progress: ProgressStyle,
    /// How a mark such as New is drawn.
    pub badge: Badge,
    /// The top says a page number.
    pub page_number: bool,
    /// The guide's buttons are in the colours of a remote's four keys.
    pub key_colours: bool,
    /// The shape of a channel's banner.
    pub banner: BannerShape,
    /// How much of a picture the ground of what lies over it hides, 0 to 1, where words still read.
    pub panel_opacity: f32,
}

const MODERN: GuideShape = GuideShape {
    name: "modern",
    rows: [64.0, 72.0, 80.0],
    column: [64.0, 200.0, 340.0],
    preview: 0.38,
    high: 0.186,
    tall: 0.46,
    split: false,
    left: false,
    art: true,
    plate: false,
    row_highlight: true,
    family: Family::Body,
    numbers: Family::Body,
    capitals: false,
    weight: 600,
    corner: "slot",
    edges: Edges::Space,
    rule: 0.0,
    double_rule: false,
    stripes: false,
    flat: false,
    number_blocks: false,
    accent_words: false,
    badges: false,
    title: "pageTitle",
    title_weight: 700,
    title_scale: 1.0,
    title_family: Family::Body,
    clock: Clock::None,
    clock_side: Side::Start,
    clock_style: ClockStyle::Type,
    focus: FocusStyle::Fill,
    focus_width: 2.0,
    motion_ms: 180,
    progress: ProgressStyle::Bar,
    badge: Badge::Outline,
    page_number: false,
    key_colours: false,
    banner: BannerShape::Bar,
    panel_opacity: 0.86,
};

/// Every shape there is, the first being the usual one.
pub const GUIDE_SHAPES: [GuideShape; 10] = [
    MODERN,
    GuideShape {
        name: "box",
        badges: true,
        rows: [56.0, 62.0, 72.0],
        preview: 0.34,
        tall: 0.38,
        art: false,
        plate: true,
        row_highlight: false,
        family: Family::Narrow,
        numbers: Family::Narrow,
        weight: 700,
        corner: "",
        edges: Edges::Bevel,
        rule: 2.0,
        clock: Clock::Big,
        focus_width: 3.0,
        motion_ms: 0,
        badge: Badge::Solid,
        key_colours: true,
        banner: BannerShape::Box,
        panel_opacity: 0.94,
        column: [64.0, 224.0, 350.0],
        title_scale: 1.12,
        title_family: Family::Narrow,
        ..MODERN
    },
    GuideShape {
        name: "receiver",
        badges: true,
        rows: [56.0, 58.0, 70.0],
        preview: 0.34,
        art: false,
        plate: true,
        row_highlight: false,
        numbers: Family::Mono,
        weight: 500,
        corner: "",
        edges: Edges::Rules,
        rule: 1.0,
        accent_words: true,
        clock: Clock::Big,
        clock_style: ClockStyle::Digits,
        focus: FocusStyle::Ring,
        focus_width: 3.0,
        motion_ms: 120,
        progress: ProgressStyle::Blocks,
        banner: BannerShape::Strip,
        panel_opacity: 0.92,
        column: [64.0, 236.0, 340.0],
        title_weight: 600,
        ..MODERN
    },
    GuideShape {
        name: "teletext",
        badges: true,
        rows: [52.0, 52.0, 64.0],
        preview: 0.34,
        art: false,
        row_highlight: false,
        family: Family::Mono,
        numbers: Family::Mono,
        capitals: true,
        weight: 500,
        corner: "",
        edges: Edges::None,
        number_blocks: true,
        accent_words: true,
        title: "title",
        // Larger than the lines of the page, as a headline there is.
        title_scale: 1.5,
        clock: Clock::Big,
        clock_style: ClockStyle::Blocks,
        motion_ms: 0,
        progress: ProgressStyle::Blocks,
        badge: Badge::Solid,
        page_number: true,
        key_colours: true,
        banner: BannerShape::Strip,
        panel_opacity: 1.0,
        column: [64.0, 216.0, 340.0],
        title_weight: 600,
        title_family: Family::Mono,
        ..MODERN
    },
    GuideShape {
        name: "newspaper",
        badges: true,
        rows: [60.0, 62.0, 72.0],
        preview: 0.34,
        art: false,
        row_highlight: false,
        family: Family::Serif,
        numbers: Family::Serif,
        weight: 650,
        corner: "",
        edges: Edges::Rules,
        rule: 3.0,
        double_rule: true,
        flat: true,
        clock: Clock::Big,
        focus: FocusStyle::Invert,
        motion_ms: 160,
        progress: ProgressStyle::Line,
        banner: BannerShape::Box,
        panel_opacity: 0.97,
        column: [64.0, 232.0, 340.0],
        title_weight: 800,
        title_scale: 1.15,
        title_family: Family::Serif,
        ..MODERN
    },
    GuideShape {
        name: "cinema",
        badges: true,
        rows: [56.0, 68.0, 76.0],
        column: [64.0, 212.0, 340.0],
        preview: 0.42,
        high: 0.52,
        tall: 0.5,
        split: true,
        left: true,
        art: false,
        motion_ms: 240,
        panel_opacity: 0.8,
        corner: "card",
        title_scale: 1.2,
        ..MODERN
    },
    GuideShape {
        name: "outline",
        rows: [60.0, 66.0, 76.0],
        preview: 0.36,
        row_highlight: false,
        weight: 500,
        corner: "card",
        edges: Edges::Outline,
        focus: FocusStyle::Ring,
        focus_width: 3.0,
        progress: ProgressStyle::Line,
        banner: BannerShape::Box,
        column: [64.0, 232.0, 330.0],
        panel_opacity: 0.9,
        art: false,
        flat: true,
        title_weight: 600,
        ..MODERN
    },
    GuideShape {
        name: "compact",
        badges: true,
        rows: [44.0, 40.0, 56.0],
        column: [64.0, 176.0, 310.0],
        preview: 0.22,
        high: 0.15,
        art: false,
        row_highlight: false,
        edges: Edges::Rules,
        rule: 1.0,
        stripes: true,
        flat: true,
        corner: "",
        title: "title",
        motion_ms: 90,
        progress: ProgressStyle::Line,
        banner: BannerShape::Strip,
        panel_opacity: 0.88,
        ..MODERN
    },
    GuideShape {
        name: "daytime",
        badges: true,
        rows: [62.0, 68.0, 78.0],
        column: [64.0, 236.0, 340.0],
        preview: 0.36,
        art: false,
        plate: true,
        corner: "card",
        clock: Clock::Big,
        focus_width: 3.0,
        badge: Badge::Solid,
        banner: BannerShape::Box,
        panel_opacity: 0.95,
        title_weight: 750,
        title_scale: 1.05,
        ..MODERN
    },
    GuideShape {
        name: "latenight",
        rows: [62.0, 68.0, 78.0],
        column: [64.0, 236.0, 340.0],
        row_highlight: false,
        numbers: Family::Serif,
        weight: 500,
        clock: Clock::Big,
        motion_ms: 240,
        progress: ProgressStyle::Line,
        title_weight: 600,
        title_scale: 1.2,
        title_family: Family::Serif,
        ..MODERN
    },
];

/// A guide's look by name: the shape it has, and its own colours; none when it follows the app's theme.
struct Named {
    name: &'static str,
    shape: &'static str,
    /// The highlight is the theme's text colour, not its accent.
    plain: bool,
    own: Option<Own>,
}

/// Colours tuned by hand: background, panel, second panel, header, cell and its other end, on now
/// and its other end, channel, dimmed, line, text, softer text, highlight, accent.
type Own = [u32; 15];

const LOOKS: [Named; 11] = [
    Named { name: "modern", shape: "modern", plain: true, own: None },
    Named {
        name: "classic",
        shape: "box",
        plain: false,
        own: Some([
            0x071a56, 0x0b2472, 0x12318f, 0x0d2a80, 0x1b46b6, 0x163a9c, 0x0c6476, 0x094f5e, 0x0d2b86, 0x0e2a78, 0x6f94f2, 0xffffff,
            0xcfdcff, 0xffd60a, 0xffd60a,
        ]),
    },
    Named {
        name: "satellite",
        shape: "receiver",
        plain: false,
        own: Some([
            0x07080b, 0x0c0e13, 0x1d2028, 0x07080b, 0x12151b, 0x12151b, 0x2b2003, 0x2b2003, 0x0c0e13, 0x0a0b0f, 0x6a6f7c, 0xf4f1ea,
            0xbdb9ae, 0xffb300, 0xffb300,
        ]),
    },
    Named {
        name: "teletext",
        shape: "teletext",
        plain: false,
        own: Some([
            0x000000, 0x000000, 0x0000ff, 0x0000ff, 0x000000, 0x000000, 0x0000ff, 0x0000ff, 0x000000, 0x000000, 0x00ffff, 0xffffff,
            0x00ffff, 0xffff00, 0xffff00,
        ]),
    },
    Named {
        name: "newspaper",
        shape: "newspaper",
        plain: false,
        own: Some([
            0xf6f1e5, 0xf6f1e5, 0xe9e1cf, 0xf6f1e5, 0xf6f1e5, 0xf6f1e5, 0xefe0b0, 0xefe0b0, 0xf6f1e5, 0xf0eadb, 0x7d7362, 0x1a1712,
            0x51493c, 0x1a1712, 0x9c1c12,
        ]),
    },
    Named { name: "bigpicture", shape: "cinema", plain: true, own: None },
    Named { name: "outline", shape: "outline", plain: false, own: None },
    Named { name: "compact", shape: "compact", plain: false, own: None },
    Named {
        name: "daytime",
        shape: "daytime",
        plain: false,
        own: Some([
            0xeaf5fb, 0xffffff, 0xd6eaf5, 0xeaf5fb, 0xffffff, 0xffffff, 0xfff3d9, 0xffeac0, 0xffffff, 0xe0edf4, 0x6e8fa3, 0x14293a,
            0x40596b, 0x0b5fa5, 0xa8400a,
        ]),
    },
    Named {
        name: "latenight",
        shape: "latenight",
        plain: false,
        own: Some([
            0x0c0912, 0x130e1c, 0x241a33, 0x0c0912, 0x1a1326, 0x1a1326, 0x452340, 0x33203f, 0x130e1c, 0x100c18, 0x7b688f, 0xf0e4d6,
            0xc3b1b4, 0xf2a27c, 0xf2a27c,
        ]),
    },
    Named { name: "custom", shape: "modern", plain: false, own: None },
];

fn named(look: &str) -> &'static Named {
    LOOKS.iter().find(|l| l.name == look).unwrap_or(&LOOKS[0])
}

/// The shape a rendered guide's `look` has: the one chosen, else its look's own.
pub fn guide_shape(look: &Props) -> &'static GuideShape {
    let by = |name: &str| GUIDE_SHAPES.iter().find(|s| s.name == name);
    by(look.text("shape")).or_else(|| by(named(look.text("name")).shape)).unwrap_or(&GUIDE_SHAPES[0])
}

/// What a guide shows and leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideParts {
    /// The line at now.
    pub now_line: bool,
    /// How much of what is on has gone by.
    pub progress: bool,
    /// Episode names.
    pub episodes: bool,
    /// What a programme is about, under its name in its cell.
    pub descriptions: bool,
    /// Beside the preview only the main facts: no description, and not what comes later.
    pub short: bool,
    /// Channel logos.
    pub logos: bool,
    /// How they are drawn: auto, colour, mono or plate.
    pub logo_look: &'static str,
    /// Names under the logos (true) or none (false); null: beside them.
    pub names: Option<bool>,
}

/// What lies over a picture: a channel's banner, the small guide, a programme's details. Its words read on
/// it whatever the picture is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TvPanel {
    /// Its ground.
    pub fill: Colour,
    /// How much of the picture it hides, 0 to 1: what was asked for, or as much more as its words need.
    pub opacity: f32,
    /// Its edge.
    pub line: Colour,
    /// Its words.
    pub text: Colour,
    /// Its quieter words.
    pub soft: Colour,
    /// Numbers and times.
    pub accent: Colour,
    /// A remote's red, green, yellow and blue keys.
    pub keys: [Colour; 4],
    /// The words on each of them.
    pub key_text: [Colour; 4],
}

/// One look of live TV, whole, with what a person changed in it: what the guide, the banner, the small guide
/// and a programme's details are all drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TvTheme {
    /// The look.
    pub name: &'static str,
    /// compact, normal or large rows.
    pub density: &'static str,
    /// Its proportions, type, clock, focus, motion and rules.
    pub shape: GuideShape,
    /// Its colours.
    pub tones: GuideTones,
    /// What lies over a picture.
    pub panel: TvPanel,
    /// What it shows.
    pub parts: GuideParts,
}

/// The whole set of values of a look in an app's theme. `look` is a rendered guide's, or `{"name": …}` with what
/// a person changed by a `TimeGrid`'s own names (`previewSide`, `clockSide`, `colors`, …). A look that isn't one is
/// modern, and a choice there isn't is left out.
pub fn tv_theme(look: &Props, theme: &Theme) -> TvTheme {
    let mut look = look.clone();
    for (says, is) in crate::tvlook::LOOK_PROPS.iter().filter(|(says, is)| says != is) {
        if let Some(v) = look.get(*says).cloned() {
            look.entry(*is).or_insert(v);
        }
    }
    if let Some(v) = look.get("look").cloned() {
        look.entry("name").or_insert(v);
    }
    let look = &look;
    let of = named(look.text("name"));
    let mut shape = *guide_shape(look);
    let whole = |key: &str, least: i64, most: i64| look.get(key).and_then(serde_json::Value::as_i64).map(|v| v.clamp(least, most));
    let yes = |key: &str| look.get(key).and_then(serde_json::Value::as_bool);
    macro_rules! chosen {
        ($($field:ident: $kind:ident = $key:literal),+ $(,)?) => {
            $(if let Some(v) = $kind::read(look.text($key)) { shape.$field = v; })+
        };
    }
    chosen! {
        clock: Clock = "clock", clock_side: Side = "clockSide", clock_style: ClockStyle = "clockStyle", focus: FocusStyle = "focus",
        progress: ProgressStyle = "progressStyle", badge: Badge = "badge", banner: BannerShape = "banner",
    }
    shape.badges |= look.contains_key("badge");
    shape.focus_width = whole("focusWidth", 1, 8).map_or(shape.focus_width, |v| v as f32);
    shape.motion_ms = whole("motionMs", 0, 600).map_or(shape.motion_ms, |v| v as u32);
    shape.panel_opacity = whole("panelOpacity", 0, 100).map_or(shape.panel_opacity, |v| v as f32 / 100.0);
    shape.page_number = yes("pageNumber").unwrap_or(shape.page_number);
    shape.key_colours = yes("keyColours").unwrap_or(shape.key_colours);
    // A layout with no place for the picture behind the top has none, whatever was chosen.
    shape.art = shape.art && yes("art").unwrap_or(true);
    shape.left = match look.text("side") {
        "left" => true,
        "right" => false,
        _ => shape.left,
    };
    let family = match look.text("typeface") {
        "plain" => Some(Family::Body),
        "narrow" => Some(Family::Narrow),
        "mono" => Some(Family::Mono),
        "serif" => Some(Family::Serif),
        _ => None,
    };
    if let Some(family) = family {
        (shape.family, shape.numbers, shape.title_family) = (family, family, family);
    }
    let (density, by) = match look.text("density") {
        "compact" => ("compact", 0.72),
        "large" => ("large", 1.25),
        _ => ("normal", 1.0),
    };
    shape.rows = shape.rows.map(|h| (h * by).round());
    let tones = tones_of(look, of, shape.focus, theme);
    TvTheme {
        name: of.name,
        density,
        shape,
        tones,
        panel: panel_of(look, &tones, &shape),
        parts: GuideParts {
            now_line: yes("nowLine").unwrap_or(true),
            progress: yes("progress").unwrap_or(true),
            episodes: yes("episodes").unwrap_or(true),
            descriptions: yes("descriptions").unwrap_or(false),
            short: look.text("previewDetails") == "short",
            logos: yes("logos").unwrap_or(true),
            logo_look: ["colour", "mono", "plate"].into_iter().find(|l| *l == look.text("logoLook")).unwrap_or("auto"),
            names: yes("names"),
        },
    }
}

/// A remote's red, green, yellow and blue.
const KEYS: [Colour; 4] = [Colour(0xc81e_2eff), Colour(0x0b7a_3bff), Colour(0xffd6_0aff), Colour(0x1d4e_d8ff)];
/// The same as a teletext screen has them.
const PURE: [Colour; 4] = [Colour(0xff00_00ff), Colour(0x00ff_00ff), Colour(0xffff_00ff), Colour(0x0000_ffff)];

fn panel_of(look: &Props, t: &GuideTones, shape: &GuideShape) -> TvPanel {
    let asked = shape.panel_opacity;
    let keys = if shape.number_blocks { PURE } else { KEYS };
    let fill = look.object("colors").and_then(|c| Colour::parse(c.text("panel"))).map_or(t.panel, |c| Colour(c.0 | 255));
    // The words, moved until they read on the ground alone; then the ground hides as much as they need over
    // the darkest and the lightest picture.
    let words = |on: &[Colour]| (legible(t.text, on, AA), legible(t.accent, on, AA));
    let (text, _) = words(&[fill]);
    let over = |o: f32| [mix(WHITE, fill, o), mix(BLACK, fill, o)];
    let opacity = (0..=50).map(|i| (asked + i as f32 / 50.0).clamp(0.0, 1.0)).find(|o| over(*o).iter().all(|s| text.contrast(*s) >= AA));
    let opacity = opacity.unwrap_or(1.0);
    let on = [fill, over(opacity)[0], over(opacity)[1]];
    let reads = |c: Colour| on.iter().all(|s| c.contrast(*s) >= AA);
    TvPanel {
        fill,
        opacity,
        line: legible(t.line, &[fill], 3.0),
        text,
        soft: if reads(t.soft) { t.soft } else { soft_on(text, &on) },
        accent: Some(legible(t.accent, &on, AA)).filter(|c| reads(*c)).unwrap_or(text),
        keys,
        key_text: keys.map(readable_on),
    }
}

/// The guide a page is: the first thing on it.
pub(crate) fn leading_guide(doc: &Document) -> Option<&Node> {
    let first = doc.root.children.iter().find(|n| n.component != "Dock" && !n.hidden)?;
    (first.component == "TimeGrid" && first.state.is_empty()).then_some(first)
}

/// The theme for what stands on a page's own ground, such as its keys at the foot: the colours of the guide the
/// page is. `None`: the page is on the app's ground.
pub fn page_look(doc: &Document, theme: &Theme) -> Option<Theme> {
    let t = tv_theme(leading_guide(doc)?.props.object("look")?, theme).tones;
    if t.background == theme.colour("bg") {
        return None;
    }
    let on = [t.background, t.second_panel];
    let (text, soft) = (legible(t.text, &on, AA), legible(t.soft, &on, AA));
    let own = [
        ("bg", t.background),
        ("bg2", t.panel),
        ("bg3", t.second_panel),
        ("border", t.line),
        ("borderStrong", t.line),
        ("fg", text),
        ("fg2", soft),
        ("fg3", soft),
        ("accent", t.accent),
        ("accentText", legible(t.accent, &on, AA)),
        ("focus", t.highlight),
    ];
    Some(theme.with(&own.map(|(token, colour)| (token.to_owned(), colour.to_string())).into()))
}

/// Every colour a guide is drawn with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub struct GuideTones {
    /// Behind everything.
    pub background: Colour,
    pub panel: Colour,
    pub second_panel: Colour,
    /// Behind the times.
    pub header: Colour,
    pub channel: Colour,
    /// What has ended, and what can't be watched.
    pub dimmed: Colour,
    pub line: Colour,
    pub text: Colour,
    pub soft: Colour,
    pub cell: Colour,
    /// The other end of a cell's fade.
    pub cell_end: Colour,
    pub cell_text: Colour,
    pub cell_soft: Colour,
    pub live: Colour,
    pub live_end: Colour,
    pub live_text: Colour,
    pub live_soft: Colour,
    pub highlight: Colour,
    pub highlight_text: Colour,
    pub accent: Colour,
    pub accent_text: Colour,
    /// How much of what is on has gone by.
    pub progress: Colour,
}

const AA: f64 = 4.5;
const WHITE: Colour = Colour(0xffff_ffff);
const BLACK: Colour = Colour(0x0000_00ff);

pub(crate) fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    let (a, b) = (a.parts(), b.parts());
    Colour(u32::from_be_bytes(std::array::from_fn(|i| {
        if i == 3 { 255 } else { (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8 }
    })))
}

pub(crate) fn readable_on(under: Colour) -> Colour {
    if under.contrast(WHITE) >= under.contrast(BLACK) { WHITE } else { BLACK }
}

/// A colour moved towards black or white until it reads on all of these; on the first of them, when
/// no colour reads on every one.
pub(crate) fn legible(colour: Colour, on: &[Colour], need: f64) -> Colour {
    let reads = |c: Colour| on.iter().all(|s| c.contrast(*s) >= need);
    for towards in [readable_on(on[0]), readable_on(colour)] {
        let mut c = colour;
        for _ in 0..12 {
            if reads(c) {
                break;
            }
            c = mix(c, towards, 0.15);
        }
        if reads(c) {
            return c;
        }
        if reads(towards) {
            return towards;
        }
    }
    readable_on(on[0])
}

/// A surface moved back towards one the text reads on, until it reads on it too.
fn under_text(surface: Colour, text: Colour, reads_on: Colour) -> Colour {
    let mut s = surface;
    for _ in 0..12 {
        if text.contrast(s) >= AA {
            return s;
        }
        s = mix(s, reads_on, 0.2);
    }
    if text.contrast(s) >= AA { s } else { reads_on }
}

/// The softer words on these: as soft as can still be read.
fn soft_on(text: Colour, on: &[Colour]) -> Colour {
    [0.24, 0.16, 0.08].into_iter().map(|t| mix(text, on[0], t)).find(|c| on.iter().all(|s| c.contrast(*s) >= AA)).unwrap_or(text)
}

/// The words on a cell of this colour, its other end, and its softer words.
fn on_cells(text: Colour, cell: Colour, end: Colour) -> (Colour, Colour, Colour) {
    let text = if text.contrast(cell) >= AA { text } else { readable_on(cell) };
    let end = under_text(end, text, cell);
    (end, text, soft_on(text, &[cell, end]))
}

/// The colours of a rendered guide's `look`: its look's own or the app theme's, with those the person
/// chose (`colors`: background, programmes, onNow, highlight, accent, text), and all the rest worked
/// out from them.
pub fn guide_tones(look: &Props, theme: &Theme) -> GuideTones {
    tv_theme(look, theme).tones
}

fn tones_of(look: &Props, of: &Named, focus: FocusStyle, theme: &Theme) -> GuideTones {
    let ground = theme.colour("bg").over(BLACK);
    let app = |token: &str| theme.colour(token).over(ground);
    let base = match of.own {
        Some(own) => own.map(|c| Colour(c << 8 | 255)),
        None => {
            let [b2, b3, b4] = ["bg2", "bg3", "bg4"].map(app);
            let highlight = app(if of.plain { "fg" } else { "accent" });
            let [line, text, soft, accent] = ["borderStrong", "fg", "fg2", "accentText"].map(app);
            [ground, b2, b3, b2, b3, b3, b4, b4, b2, b2, line, text, soft, highlight, accent]
        }
    };
    let [bg0, panel0, panel20, head0, cell0, cell_end0, live0, live_end0, ch0, dim0, line0, text0, soft0, hi0, accent0] = base;
    let colours = look.object("colors");
    let chosen = |key: &str| colours.and_then(|c| Colour::parse(c.text(key))).map(|c| Colour(c.0 | 255));
    let (bg_, cell_, live_, accent_) = (chosen("background"), chosen("programmes"), chosen("onNow"), chosen("accent"));

    // A new background with no word on the rest: the text and the cells go with it.
    let bg = bg_.unwrap_or(bg0);
    let text = legible(chosen("text").unwrap_or(if bg_.is_some() { readable_on(bg) } else { text0 }), &[bg], AA);
    let cell = cell_.unwrap_or(if bg_.is_some() { mix(bg, readable_on(bg), 0.14) } else { cell0 });
    let accent = accent_.unwrap_or(accent0);
    let moved = bg_.is_some() || accent_.is_some() || cell_.is_some();
    let live = live_.unwrap_or(if moved { mix(cell, accent, 0.22) } else { live0 });

    // What was tuned by hand stays while what it goes with is unchanged.
    let kept = |tuned: Colour, t: f32| under_text(if bg == bg0 { tuned } else { mix(bg, text, t) }, text, bg);
    let [panel, second_panel, header, channel, dimmed] =
        [(panel0, 0.06), (panel20, 0.12), (head0, 0.14), (ch0, 0.06), (dim0, 0.06)].map(|(c, t)| kept(c, t));
    let page = [bg, panel, second_panel, header, channel, dimmed];
    let accent = legible(accent, &page, AA);
    let highlight = match focus {
        FocusStyle::Invert if !colours.is_some_and(|c| c.contains_key("highlight")) => text,
        _ => legible(chosen("highlight").unwrap_or(hi0), &[bg], 3.0),
    };
    let end = |c: Colour, was: Colour, tuned: Colour| if c == was { tuned } else { mix(c, bg, 0.18) };
    let (cell_end, cell_text, cell_soft) = on_cells(text, cell, end(cell, cell0, cell_end0));
    let (live_end, live_text, live_soft) = on_cells(text, live, end(live, live0, live_end0));
    // Softer words tuned by hand stay where they read.
    let quiet = |worked: Colour, on: &[Colour]| {
        let stays = of.own.is_some() && bg == bg0 && text == text0 && on.iter().all(|s| soft0.contrast(*s) >= AA);
        if stays { soft0 } else { worked }
    };
    GuideTones {
        background: bg,
        panel,
        second_panel,
        header,
        channel,
        dimmed,
        line: legible(if bg == bg0 { line0 } else { mix(bg, text, 0.34) }, &[bg], 3.0),
        text,
        soft: quiet(soft_on(text, &page), &page),
        cell,
        cell_end,
        cell_text,
        cell_soft: quiet(cell_soft, &[cell, cell_end]),
        live,
        live_end,
        live_text,
        live_soft: quiet(live_soft, &[live, live_end]),
        highlight,
        highlight_text: readable_on(highlight),
        accent,
        accent_text: readable_on(accent),
        progress: if accent.contrast(live) >= 3.0 && accent.contrast(live_end) >= 3.0 { accent } else { live_text },
    }
}

/// How wide a guide's preview is: what was asked for, else its shape's share of the page and of the window's
/// height, since the rows are what a guide is for; never so much that the words beside it or the grid under it
/// have no room. On a phone the words stand beside it too. `page`: the guide's width and the window's height.
pub fn guide_preview_width(shape: &GuideShape, asked: Option<f32>, page: [f32; 2], narrow: bool) -> f32 {
    let [w, h] = page;
    // A low window, a phone on its side, has room for little of it.
    let least = if narrow || h < 500.0 { 120.0 } else { 180.0 };
    let by_width = if narrow { w } else { (w * 0.6).min(w - 440.0) };
    let by_height = (h * if narrow { 0.34 } else { shape.tall } - PREVIEW_BAR) * 16.0 / 9.0;
    let most = by_width.min(by_height).max(least).min(w);
    let usual = match narrow {
        true => w * 0.4,
        false => (w * shape.preview).min(h * shape.high.min(if shape.split { 1.0 } else { 0.19 }) * 16.0 / 9.0),
    };
    asked.unwrap_or(usual).max(least).min(most).round()
}

/// One box of a look's small picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ThumbBox {
    /// Where it is, from the picture's top at the side reading starts.
    pub rect: Rect,
    /// Its fill.
    pub fill: Colour,
    /// Its line, where `thick` is above 0.
    pub line: Colour,
    /// How thick the line is.
    pub thick: f32,
    /// Its corners.
    pub corner: f32,
}

/// A small picture of a guide in a look, drawn from its values: where the preview and the clock are, how high the
/// rows are, their edges, colours and highlight. Mirror it for a language read from the right.
pub fn tv_thumb(look: &TvTheme, w: f32, h: f32) -> Vec<ThumbBox> {
    let (s, t) = (&look.shape, &look.tones);
    let mut out: Vec<ThumbBox> = Vec::new();
    let clear = Colour::default();
    let round = if s.corner.is_empty() { 0.0 } else { (h * 0.03).max(1.0) };
    let mut put = |x: f32, y: f32, bw: f32, bh: f32, fill: Colour, line: Colour, thick: f32, corner: f32| {
        out.push(ThumbBox { rect: Rect::new(x * w, y * h, bw * w, bh * h), fill, line, thick, corner });
    };
    put(0.0, 0.0, 1.0, 1.0, t.background, clear, 0.0, 0.0);
    // The top: words, clock and preview, or the preview beside the grid.
    let (pic_w, pic_h) = if s.split { (0.44, 0.44) } else { (s.high.clamp(0.14, 0.2) * 1.5, s.high.clamp(0.14, 0.2) * 1.5) };
    let edge = 0.04;
    let grid = if s.split { [if s.left { pic_w + 2.0 * edge } else { edge }, edge] } else { [edge, pic_h + 2.0 * edge + 0.02] };
    let grid_w = if s.split { 1.0 - pic_w - 3.0 * edge } else { 1.0 - 2.0 * edge };
    if s.plate {
        put(0.0, 0.0, 1.0, grid[1] - 0.02, t.panel, clear, 0.0, 0.0);
    }
    let clock_w = if s.clock == Clock::Big { 0.17 } else { 0.0 };
    let block = pic_w + if clock_w > 0.0 { clock_w + 0.03 } else { 0.0 };
    let left = if s.left { edge } else { 1.0 - edge - block };
    let first = s.clock_side == Side::Start && clock_w > 0.0;
    let pic_x = if first { left + clock_w + 0.03 } else { left };
    put(pic_x, edge, pic_w, pic_h, t.second_panel, t.line, if s.edges == Edges::Space { 0.0 } else { 1.0 }, round);
    // A hill and a sun, so that it reads as a picture.
    put(pic_x + pic_w * 0.12, edge + pic_h * 0.6, pic_w * 0.5, pic_h * 0.28, t.live, clear, 0.0, round);
    put(pic_x + pic_w * 0.68, edge + pic_h * 0.18, pic_w * 0.16, pic_w * 0.16 * w / h, t.accent, clear, 0.0, h);
    if clock_w > 0.0 {
        let x = if first { left } else { left + pic_w + 0.03 };
        let ink = if s.edges == Edges::Bevel || s.clock_style == ClockStyle::Digits { t.accent } else { t.text };
        if s.edges == Edges::Bevel {
            put(x, edge, clock_w, pic_h, t.second_panel, t.line, 1.0, 0.0);
        }
        // Two figures, a colon and two more.
        for (at, wide) in [(0.1, 0.16), (0.31, 0.16), (0.53, 0.16), (0.74, 0.16)] {
            put(x + clock_w * at, edge + pic_h * 0.24, clock_w * wide, pic_h * 0.5, ink, clear, 0.0, 0.0);
        }
    }
    let words_x = if s.split {
        left
    } else if s.left {
        left + block + 0.04
    } else {
        edge
    };
    let words_y = if s.split { edge + pic_h + 0.06 } else { edge };
    let words_w = if s.split { pic_w } else { (1.0 - 2.0 * edge - block - 0.05).max(0.1) };
    let title = if s.accent_words { t.accent } else { t.text };
    put(words_x, words_y + 0.01, words_w * 0.75, 0.075, title, clear, 0.0, 0.0);
    put(words_x, words_y + 0.12, words_w * 0.95, 0.035, t.soft, clear, 0.0, 0.0);
    put(words_x, words_y + 0.18, words_w * 0.6, 0.035, t.soft, clear, 0.0, 0.0);
    // The times, then the rows.
    let [gx, gy] = grid;
    let head = 0.07;
    let bar = if s.edges == Edges::Bevel || s.number_blocks { t.header } else { t.background };
    put(gx, gy, grid_w, head, bar, clear, 0.0, 0.0);
    if s.rule > 0.0 {
        put(gx, gy + head - 0.012, grid_w, 0.012, if s.accent_words { t.accent } else { t.line }, clear, 0.0, 0.0);
    }
    let column = grid_w * if s.split { 0.26 } else { 0.17 };
    let row = (s.rows[1] / 72.0 * 0.145).clamp(0.08, 0.18);
    let gap = if s.edges == Edges::Space || s.edges == Edges::Outline { 0.012 } else { 0.004 };
    let cells = [[0.0, 0.42, 0.72, 1.0], [0.0, 0.26, 0.8, 1.0], [0.0, 0.55, 0.78, 1.0], [0.0, 0.34, 0.6, 1.0]];
    let numbers = [Colour(0x00ff_ffff), Colour(0xffff_00ff), Colour(0x00ff_00ff), Colour(0xff00_ffff)];
    let mut y = gy + head + 0.01;
    let mut i = 0;
    while y + row <= 1.0 + 0.001 {
        let chosen = i == 1;
        let name = if s.number_blocks {
            numbers[i % 4]
        } else if chosen && s.row_highlight {
            t.highlight
        } else {
            t.channel
        };
        put(gx, y + gap, if s.number_blocks { column * 0.5 } else { column - gap }, row - 2.0 * gap, name, clear, 0.0, round);
        for (j, pair) in cells[i % 4].windows(2).enumerate() {
            let x = gx + column + pair[0] * (grid_w - column);
            let cw = (pair[1] - pair[0]) * (grid_w - column) - gap;
            let on = j == 0;
            let marked = chosen && j == 1;
            let (fill, line, thick) = match (marked, s.edges) {
                (true, _) if s.focus == FocusStyle::Ring => (t.second_panel, t.highlight, 2.0),
                (true, _) => (t.highlight, clear, 0.0),
                (_, Edges::Outline) => (clear, if on { t.accent } else { t.line }, 1.0),
                (_, Edges::Rules | Edges::Bevel) => (
                    if on {
                        t.live
                    } else if s.flat {
                        t.background
                    } else {
                        t.cell
                    },
                    t.second_panel,
                    1.0,
                ),
                _ => (if on { t.live } else { t.cell }, clear, 0.0),
            };
            put(x, y + gap, cw, row - 2.0 * gap, fill, line, thick, round);
            let ink = if marked && s.focus != FocusStyle::Ring { t.highlight_text } else { t.cell_text };
            put(x + 0.012, y + row * 0.4, (cw * 0.6).max(0.02), row * 0.2, ink, clear, 0.0, 0.0);
        }
        y += row;
        i += 1;
    }
    if look.parts.now_line {
        let top = gy + head;
        put(gx + column + (grid_w - column) * 0.22, top, 0.008, 1.0 - top, Colour(t.accent.0 & !255 | 0x8c), clear, 0.0, 0.0);
    }
    out
}

/// The height kept for the preview's controls under its picture.
pub(crate) const PREVIEW_BAR: f32 = 44.0;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn look(v: serde_json::Value) -> Props {
        serde_json::from_value(v).expect("an object")
    }

    /// Every pairing of words and what they are on.
    fn reads(t: &GuideTones, what: &str) {
        let page = [t.background, t.panel, t.second_panel, t.header, t.channel, t.dimmed];
        let mut pairs: Vec<(&str, Colour, Colour, f64)> = Vec::new();
        for s in page {
            pairs.extend([("text", t.text, s, AA), ("soft", t.soft, s, AA), ("accent", t.accent, s, AA)]);
        }
        for s in [t.cell, t.cell_end] {
            pairs.extend([("cell text", t.cell_text, s, AA), ("cell soft", t.cell_soft, s, AA)]);
        }
        for s in [t.live, t.live_end] {
            pairs.extend([("live text", t.live_text, s, AA), ("live soft", t.live_soft, s, AA), ("progress", t.progress, s, 3.0)]);
        }
        pairs.extend([
            ("highlight text", t.highlight_text, t.highlight, AA),
            ("accent text", t.accent_text, t.accent, AA),
            ("highlight", t.highlight, t.background, 3.0),
            ("line", t.line, t.background, 3.0),
        ]);
        for (name, a, b, need) in pairs {
            assert!(a.contrast(b) >= need, "{what}: {name} {a} on {b} is {:.2}", a.contrast(b));
        }
    }

    #[test]
    fn every_look_reads_in_every_theme_whatever_is_chosen() {
        let picks = ["#000000", "#FFFFFF", "#808080", "#FF0000", "#00FF00", "#0000FF", "#FFD60A", "#7955FF", "#123456"];
        for theme in crate::themes::built_in_ids() {
            let theme = Theme::named(theme).expect("built in");
            for l in &LOOKS {
                reads(&guide_tones(&look(json!({"name": l.name})), &theme), l.name);
                for a in picks {
                    for key in ["background", "programmes", "onNow", "highlight", "accent", "text"] {
                        for b in picks {
                            let v = json!({"name": l.name, "colors": {key: a, "background": b}});
                            reads(&guide_tones(&look(v.clone()), &theme), &v.to_string());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_lies_over_a_picture_reads_whatever_the_picture_is() {
        for theme in crate::themes::built_in_ids() {
            let theme = Theme::named(theme).expect("built in");
            for l in &LOOKS {
                for opacity in [0, 40, 100] {
                    let t = tv_theme(&look(json!({"name": l.name, "panelOpacity": opacity})), &theme);
                    let p = &t.panel;
                    for (text, key) in p.key_text.iter().zip(&p.keys) {
                        assert!(text.contrast(*key) >= 4.5, "{}: {text:?} on {key:?}", l.name);
                    }
                    let [r, g, b, _] = p.fill.parts();
                    let over = |under: f32| {
                        let mix = |c: u8| (f32::from(c) * p.opacity + under * (1.0 - p.opacity)).round() as u32;
                        Colour(mix(r) << 24 | mix(g) << 16 | mix(b) << 8 | 0xff)
                    };
                    for ground in [over(0.0), over(255.0)] {
                        let (text, soft) = (p.text.contrast(ground), p.soft.contrast(ground));
                        assert!(text >= 4.4 && soft >= 4.4, "{} {opacity}: {text} {soft} at {}", l.name, p.opacity);
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_chosen_is_drawn_and_the_rest_follows() {
        let theme = Theme::sample();
        let own = guide_tones(&look(json!({"name": "classic"})), &theme);
        assert_eq!((own.background, own.cell, own.highlight), (Colour(0x071a_56ff), Colour(0x1b46_b6ff), Colour(0xffd6_0aff)));
        let follows = guide_tones(&look(json!({"name": "outline"})), &theme);
        assert_eq!(follows.background, theme.colour("bg"));
        let light = guide_tones(&look(json!({"name": "classic", "colors": {"background": "#FFFFFF"}})), &theme);
        assert_eq!((light.background, light.text), (WHITE, BLACK));
        assert_ne!(light.cell, own.cell, "cells made for the old background go with it");
        assert_eq!(guide_shape(&look(json!({"name": "satellite"}))).name, "receiver");
        assert_eq!(guide_shape(&look(json!({"name": "custom", "shape": "newspaper"}))).name, "newspaper");
        assert_eq!(guide_shape(&look(json!({"name": "made-up"}))).name, "modern");
    }

    #[test]
    fn a_preview_leaves_room_for_the_words_and_the_grid() {
        let shape = |name: &str| GUIDE_SHAPES.iter().find(|s| s.name == name).unwrap();
        for s in &GUIDE_SHAPES {
            for (page, narrow) in [([390.0, 844.0], true), ([1280.0, 720.0], false), ([1920.0, 1080.0], false)] {
                for asked in [None, Some(220.0), Some(880.0), Some(4000.0)] {
                    let w = guide_preview_width(s, asked, page, narrow);
                    assert!((120.0..=page[0]).contains(&w) && w * 9.0 / 16.0 <= page[1] * 0.5, "{} {asked:?} {w}", s.name);
                }
            }
        }
        assert_eq!(guide_preview_width(shape("box"), Some(460.0), [1920.0, 1080.0], false), 460.0);
        assert!(guide_preview_width(shape("compact"), None, [1920.0, 1080.0], false) < 430.0);
    }
}
