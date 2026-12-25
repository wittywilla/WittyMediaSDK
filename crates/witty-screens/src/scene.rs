// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a scene is made of: positioned boxes, texts, pictures and icons, what takes focus, and
//! what assistive technology is told. An app paints it and knows nothing of components.
//!
//! Everything borrows from the document, so a scene costs little more than its list of pieces.
//! Places are in points from the top left of the page. What is inside a [`Scroller`] is placed as
//! if it weren't scrolled: the app moves it by the scroller's offset, and needs a new scene only
//! when an offset leaves what the scene `covers`. Focus, hover and pressing need none: their
//! pieces are there already, each marked with [`When`] it shows.

use crate::{Action, Focus, catalogue};
use serde::{Deserialize, Serialize, Serializer};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

/// A colour, 0xRRGGBBAA.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Colour(pub u32);

impl Colour {
    /// Reads `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()` and `rgba()`.
    pub fn parse(s: &str) -> Option<Self> {
        if let Some(hex) = s.strip_prefix('#') {
            let n = u32::from_str_radix(hex, 16).ok()?;
            return match hex.len() {
                3 => Some(Self::rgb((n >> 8 & 15) * 17, (n >> 4 & 15) * 17, (n & 15) * 17)),
                6 => Some(Self(n << 8 | 255)),
                8 => Some(Self(n)),
                _ => None,
            };
        }
        let inner = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb("))?.strip_suffix(')')?;
        let mut parts = inner.split(',').map(|p| p.trim().parse::<f32>().ok());
        let mut next = || parts.next().flatten();
        let Self(rgb) = Self::rgb(next()? as u32, next()? as u32, next()? as u32);
        let alpha = next().map_or(255, |a| (a.clamp(0.0, 1.0) * 255.0).round() as u32);
        Some(Self(rgb & !255 | alpha))
    }

    fn rgb(r: u32, g: u32, b: u32) -> Self {
        Self(r.min(255) << 24 | g.min(255) << 16 | b.min(255) << 8 | 255)
    }

    /// Red, green, blue and alpha.
    pub fn parts(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    /// This colour laid over another.
    #[must_use]
    pub fn over(self, under: Self) -> Self {
        let ([r, g, b, a], u) = (self.parts(), under.parts());
        let mix = |x: u8, y: u8| (u32::from(x) * u32::from(a) + u32::from(y) * (255 - u32::from(a)) + 127) / 255;
        Self::rgb(mix(r, u[0]), mix(g, u[1]), mix(b, u[2]))
    }

    /// The contrast of two opaque colours, 1 to 21 (WCAG 2.2).
    pub fn contrast(self, other: Self) -> f64 {
        let light = |c: Self| {
            let linear = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            let [r, g, b, _] = c.parts();
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b) + 0.05
        };
        let (a, b) = (light(self), light(other));
        a.max(b) / a.min(b)
    }
}

impl std::fmt::Display for Colour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:08x}", self.0)
    }
}

impl Serialize for Colour {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

/// A theme worked out: its colours, its corners and lines, and its weights.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Theme {
    /// Colour token to colour.
    pub colours: BTreeMap<String, Colour>,
    /// Shape token to points.
    pub shape: BTreeMap<String, f32>,
    /// body, medium, strong and heading to a font weight.
    pub weights: BTreeMap<String, u16>,
    /// The typefaces what is read and headings are in, where they aren't the usual.
    pub(crate) families: [Option<Family>; 2],
    /// What each component's colour roles come to in this theme, worked out when it is made.
    pub(crate) roles: HashMap<&'static str, HashMap<&'static str, Colour>>,
}

impl Theme {
    /// Reads what a page is drawn with out of a theme's `theme.json`.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        #[derive(Deserialize)]
        struct File {
            colors: BTreeMap<String, String>,
            #[serde(default)]
            shape: BTreeMap<String, f32>,
            #[serde(rename = "type", default)]
            kind: Type,
        }
        #[derive(Default, Deserialize)]
        struct Type {
            #[serde(default)]
            weights: BTreeMap<String, u16>,
        }
        let f: File = serde_json::from_str(text)?;
        let colours = f.colors.iter().filter_map(|(k, v)| Some((k.clone(), Colour::parse(v)?))).collect();
        Ok(Self { roles: roles_of(&colours), colours, shape: f.shape, weights: f.kind.weights, families: [None; 2] })
    }

    /// The house theme, for previews and tests.
    pub fn sample() -> Self {
        Self::named(crate::themes::DEFAULT_THEME).expect("the house theme is built in")
    }

    /// This theme with the colours a scope changes.
    #[must_use]
    pub fn with(&self, tokens: &BTreeMap<String, String>) -> Self {
        let mut colours = self.colours.clone();
        colours.extend(tokens.iter().filter_map(|(k, v)| Some((k.clone(), Colour::parse(v)?))));
        Self { roles: roles_of(&colours), colours, shape: self.shape.clone(), weights: self.weights.clone(), families: self.families }
    }

    /// This theme with what a page's scope changes: colours, and in a world its corners and type too.
    #[must_use]
    pub fn scoped(&self, scope: &crate::ThemeScope) -> Self {
        let mut out = self.with(&scope.tokens);
        if let Some(look) = &scope.world {
            out.shape.extend(look.shape.iter().map(|(k, v)| (k.clone(), *v as f32)));
            out.weights.extend(look.weights.iter().map(|(k, v)| (k.clone(), *v)));
            out.families = [&look.body, &look.heading].map(|name| Family::named(name));
        }
        out
    }

    /// The family of what is read, or of a heading.
    pub(crate) fn family(&self, heading: bool) -> Family {
        self.families[usize::from(heading)].unwrap_or(if heading { Family::Display } else { Family::Body })
    }

    /// The colour of a token; nothing at all when the theme has none.
    pub fn colour(&self, token: &str) -> Colour {
        self.colours.get(token).copied().unwrap_or_default()
    }

    /// The colour a component uses for one of its roles.
    pub fn role(&self, component: &str, role: &str) -> Colour {
        self.roles.get(component).and_then(|r| r.get(role)).copied().unwrap_or_default()
    }

    pub(crate) fn has_role(&self, component: &str, role: &str) -> bool {
        catalogue::colour_roles().get(component).is_some_and(|roles| roles.contains_key(role))
    }

    pub(crate) fn corner(&self, token: &str) -> f32 {
        self.shape.get(token).copied().unwrap_or(0.0)
    }

    /// The focus ring in a window: how thick it is, and how far from what it goes round. A
    /// television's is read across a room: at least 4 of its 1920 across, for the menu and the
    /// page alike. More contrast makes it half as thick again.
    pub(crate) fn focus_ring(&self, tv: bool, window: &Window) -> (f32, f32) {
        let least = if tv { 4.0 * window.width / 1920.0 } else { 0.0 };
        let (thick, off) = (self.corner("focusWidth").max(least), self.corner("focusOffset").max(least));
        (if window.high_contrast { (thick * 1.5).max(thick + 1.0) } else { thick }, off)
    }
}

/// Each component's colour roles in a theme's colours: what the catalogue's tokens name, and what
/// the theme has for each.
pub(crate) fn roles_of(colours: &BTreeMap<String, Colour>) -> HashMap<&'static str, HashMap<&'static str, Colour>> {
    let held = |roles: &'static HashMap<String, String>| {
        roles.iter().map(|(role, token)| (role.as_str(), colours.get(token).copied().unwrap_or_default())).collect()
    };
    catalogue::colour_roles().iter().map(|(kind, roles)| (kind.as_str(), held(roles))).collect()
}

/// How high the line of a television's keys at the foot is, at least.
pub(crate) const HINTS: f32 = 44.0;
/// How far above that line a page fades out.
pub(crate) const HINTS_FADE: f32 = 40.0;
/// Where that line ends: this much of the window's height from its foot.
pub(crate) const HINTS_FOOT: f32 = 0.05;

/// The window a page is laid out in, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Its width.
    pub width: f32,
    /// Its height.
    pub height: f32,
    /// What the app's own frame, a notch or a system bar covers: top, right, bottom, left.
    pub insets: [f32; 4],
    /// How much larger a person wants text: 1 is usual.
    pub text_scale: f32,
    /// The least a thing that is pressed measures either way, in points: 44 in a headset, where a hand or a look points
    /// from afar. 0 leaves each device its own sizes.
    pub min_target: f32,
    /// The language is read from right to left.
    pub right_to_left: bool,
    /// The person asked for less motion: the page jumps to what it reveals, and nothing slides.
    pub reduce_motion: bool,
    /// The person asked for more contrast: secondary text as strong as the rest, a thicker focus ring.
    pub high_contrast: bool,
    /// The person asked for bold text: every weight one step heavier, measured as drawn.
    pub bold_text: bool,
    /// The person asked for less transparency: no wash of colour behind a header.
    pub reduce_transparency: bool,
}

impl Window {
    /// A window of a size, nothing covered.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            insets: [0.0; 4],
            text_scale: 1.0,
            min_target: 0.0,
            right_to_left: false,
            reduce_motion: false,
            high_contrast: false,
            bold_text: false,
            reduce_transparency: false,
        }
    }
}

/// How far the page and each of its rows are scrolled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    /// The page, down.
    pub page: f32,
    /// Rows along, by node ID. One that isn't here isn't scrolled.
    pub rows: BTreeMap<String, f32>,
    /// The slide each Hero shows, by node ID.
    pub slides: BTreeMap<String, usize>,
    /// The node focus was last on in each focus group, by the group's ID. [`View::focused`]
    /// keeps it, and [`Scene::next`] goes back to it when focus comes into the group again.
    pub remembered: BTreeMap<String, String>,
    /// How many seconds ago the page came: what counts down and a guide's line at now follow it.
    pub elapsed: i64,
}

impl View {
    /// Notes that focus is on a stop, so its group goes back to it.
    pub fn focused(&mut self, scene: &Scene<'_>, stop: usize) {
        if let Some(s) = scene.stops.get(stop) {
            let group = s.focus.map_or("", |f| f.group.as_str());
            if !group.is_empty() {
                self.remembered.insert(group.into(), s.node.into());
            }
        }
    }
}

/// A family of type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    /// What is read.
    #[default]
    Body,
    /// Headings.
    Display,
    /// Narrow letters, for more on a line: a guide's.
    Narrow,
    /// Letters all as wide: a guide's numbers, or all of it.
    Mono,
    /// Letters as a newspaper sets them.
    Serif,
    /// Letters a book brought, by the number they were lent under. A painter without them has [`font`](Self::font)'s.
    Book(u32),
}

impl Family {
    /// The one a world's theme names; None for the plain one.
    fn named(name: &str) -> Option<Self> {
        match name {
            "narrow" => Some(Self::Narrow),
            "mono" => Some(Self::Mono),
            "serif" => Some(Self::Serif),
            _ => None,
        }
    }

    /// The font it is drawn with, as the apps load it: Inter, but for a guide's looks.
    pub fn font(self) -> &'static str {
        match self {
            Family::Body | Family::Display => "Inter",
            Family::Narrow => "Witty Narrow",
            Family::Mono => "Witty Mono",
            Family::Serif | Family::Book(_) => "Witty Serif",
        }
    }
}

/// How a text is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    /// Points.
    pub size: f32,
    /// Points from one line to the next.
    pub line: f32,
    /// 100 to 900.
    pub weight: u16,
    /// The family.
    pub family: Family,
    /// Leaning, as a book sets emphasis. The apps' fonts have no letters of their own for it, so a painter slants them.
    #[serde(skip_serializing_if = "crate::wire::is_default")]
    pub italic: bool,
}

/// What a text takes up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextSize {
    /// The widest line.
    pub width: f32,
    /// How many lines it has.
    pub lines: u32,
}

/// Measures text with the app's own fonts and shaping.
pub trait TextMeasure {
    /// The size of `text` set in `style`, broken at `width` into at most `lines` lines.
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> TextSize;
}

/// A measure without fonts: an average width for each kind of letter. Previews and tests use it;
/// an app uses its fonts.
#[derive(Debug, Clone, Copy, Default)]
pub struct RoughMeasure;

impl RoughMeasure {
    fn letter(c: char) -> f32 {
        match c {
            'i' | 'l' | 'j' | '.' | ',' | '\'' | '|' | ':' | ';' | '!' => 0.27,
            ' ' | 'f' | 't' | 'r' | '(' | ')' | 'I' | '-' | '/' => 0.35,
            'm' | 'w' | 'M' | 'W' | '@' | '—' | '…' => 0.88,
            'A'..='Z' => 0.67,
            '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{ff00}'..='\u{ffef}' | '\u{1f000}'.. => 1.0,
            _ => 0.56,
        }
    }
}

impl RoughMeasure {
    /// How wide a text is on one line.
    pub fn width(text: &str, style: &TextStyle) -> f32 {
        let bold = 1.0 + f32::from(style.weight.saturating_sub(400)) / 5000.0;
        text.chars().map(Self::letter).sum::<f32>() * style.size * bold
    }

    /// Breaks a text where words end, and answers each line with its width.
    pub fn lines<'t>(text: &'t str, style: &TextStyle, width: f32, mut line: impl FnMut(&'t str, f32)) {
        let (mut from, mut at, mut used) = (0, 0, 0.0f32);
        for word in text.split_inclusive(char::is_whitespace) {
            if at > from && used + Self::width(word.trim_end(), style) > width {
                line(text[from..at].trim_end(), used.min(width));
                (from, used) = (at, 0.0);
            }
            at += word.len();
            used += Self::width(word, style);
            if word.ends_with('\n') {
                line(text[from..at].trim_end(), used.min(width));
                (from, used) = (at, 0.0);
            }
        }
        if at > from {
            line(&text[from..at], used.min(width));
        }
    }
}

impl TextMeasure for RoughMeasure {
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> TextSize {
        let mut size = TextSize::default();
        Self::lines(text, style, width, |_, w| {
            size.width = size.width.max(w);
            size.lines = (size.lines + 1).min(lines.max(1));
        });
        size
    }
}

/// A place and a size, in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Rect {
    /// From the left.
    pub x: f32,
    /// From the top.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// A place and a size: x, y, width, height.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// This one, smaller on every side; larger when `by` is below 0.
    #[must_use]
    pub fn inset(self, by: f32) -> Self {
        Self::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }

    /// Its right side.
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Its lower side.
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// When a piece shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// Always.
    #[default]
    Always,
    /// While its node, or its part of it, has focus.
    Focused,
    /// While a pointer is over its node.
    Hovered,
    /// While its node is pressed.
    Pressed,
}

/// Where a text stands in its box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    /// At the side reading starts.
    #[default]
    Start,
    /// In the middle.
    Centre,
    /// At the side reading ends.
    End,
}

/// What is painted.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Paint<'d> {
    /// A box.
    Box {
        /// Its fill.
        fill: Colour,
        /// Its line, inside its edge.
        line: Colour,
        /// How thick the line is; 0: none.
        thick: f32,
        /// Its corners.
        corner: f32,
    },
    /// A fade from the top, or from the side reading starts, to the other.
    Fade {
        /// The first colour.
        from: Colour,
        /// The last.
        to: Colour,
        /// Down, not along.
        down: bool,
        /// Its corners.
        corner: f32,
    },
    /// A soft light: its colour in the middle of the box, nothing at the box's edge.
    Glow {
        /// The colour in the middle.
        colour: Colour,
    },
    /// An outline, filled and with a line along it. It isn't mirrored for a language read from the right.
    Shape {
        /// An SVG path, in points from the top left of its box. Only M, L, C and Z are in it.
        path: String,
        /// Its fill.
        fill: Colour,
        /// What the fill fades to: at the right, or at the foot when it goes `down`.
        #[serde(skip_serializing_if = "Option::is_none")]
        to: Option<Colour>,
        /// Down, not along.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        down: bool,
        /// The line, half inside the outline and half outside.
        line: Colour,
        /// How thick it is; 0: none.
        thick: f32,
    },
    /// A text.
    Text {
        /// What it says.
        text: Cow<'d, str>,
        /// How it is set.
        style: TextStyle,
        /// Its colour.
        colour: Colour,
        /// The most lines; the last ends in an ellipsis when there is more.
        lines: u32,
        /// Where it stands.
        align: Align,
    },
    /// A picture.
    Picture {
        /// Its address, with the width to ask for in it.
        url: &'d str,
        /// Cut to fill its box, or fitted inside it.
        fill: bool,
        /// Its corners.
        corner: f32,
        /// Shown until it is there.
        before: Colour,
        /// Drawn in this one colour, as much of it as the picture has of its own: a logo that reads
        /// on any ground.
        #[serde(skip_serializing_if = "Option::is_none")]
        tint: Option<Colour>,
        /// Though it fills its box, one that isn't wide itself (its width under 1.2 times its height) is
        /// fitted inside, on the colour of `before`: an upright cover in a wide card is never cut.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        whole: bool,
    },
    /// One of the catalogue's icons.
    Icon {
        /// Its name.
        name: &'d str,
        /// Its colour.
        colour: Colour,
    },
    /// A QR code.
    Code {
        /// What it holds.
        value: &'d str,
        /// The value is a place on this server: put the server's address before it.
        route: bool,
    },
    /// A view the app or a module draws itself.
    View {
        /// The view.
        name: &'d str,
        /// The library it is about.
        library: &'d str,
    },
}

/// One thing to paint.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piece<'d> {
    /// The node it belongs to.
    pub node: &'d str,
    /// The part of it, for one with several to select: a button of a header.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub part: &'d str,
    /// Where it is.
    pub rect: Rect,
    /// The scroller it is in, by its place in [`Scene::scrollers`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroller: Option<usize>,
    /// When it shows.
    pub when: When,
    /// What it is.
    pub paint: Paint<'d>,
}

/// A row that scrolls along.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scroller<'d> {
    /// The node.
    pub node: &'d str,
    /// What is seen of it.
    pub rect: Rect,
    /// How wide everything in it is.
    pub content: f32,
    /// The offsets this scene holds the items for.
    pub covers: [f32; 2],
    /// Its items start at the right, for a language read from the right: scrolling it on moves
    /// them right, not left.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_right: bool,
    /// It scrolls down, not along: a side menu longer than the window. Its offset is in
    /// [`View::rows`] all the same, and `content` is its height.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub down: bool,
    /// Its offset while [`View::rows`] has none for it: a log stands at its newest line.
    #[serde(skip_serializing_if = "crate::wire::is_default")]
    pub start: f32,
}

/// A row that comes to rest only with one of its items in the middle: a carousel. Kept apart from the
/// scrollers, which few of them need.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snap {
    /// The row, by its place in [`Scene::scrollers`].
    pub scroller: usize,
    /// It rests at the multiples of this. [`Scene::along`] says which one a stop is in the middle at.
    pub every: f32,
    /// How much further out than that the stops beside the one in the middle are: a cover flow's.
    #[serde(skip_serializing_if = "crate::wire::is_default")]
    pub apart: f32,
}

/// Pieces that are turned together, about a point: a cover that leans, or one of a cover flow. Kept apart from the
/// pieces, which few of them need.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Turn {
    /// The first of them by its place in [`Scene::pieces`], and the one after the last. All are in one scroller.
    pub pieces: [usize; 2],
    /// The point, in the pieces' own places.
    pub about: [f32; 2],
    /// How far it leans, in degrees clockwise.
    #[serde(skip_serializing_if = "crate::wire::is_default")]
    pub tilt: f32,
    /// It turns aside as it leaves the middle of its row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow: Option<Flow>,
    /// The last of its pieces is a shade over it, seen only as much as it is turned aside.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shaded: bool,
}

/// How the covers of a flow stand by how far they are from the middle of their row. It follows the row's offset, so
/// moving it takes no new scene.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Flow {
    /// From one cover to the next: one this far from the middle is all turned.
    pub every: f32,
    /// How much further out a turned one stands.
    pub apart: f32,
    /// How far it is turned, in degrees.
    pub yaw: f32,
    /// How large it is then, of its own size.
    pub size: f32,
    /// How far away the eye is, in points.
    pub eye: f32,
}

/// Where a turned piece's points are seen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    about: (f32, f32),
    tilt: (f32, f32),
    yaw: (f32, f32),
    shift: f32,
    size: f32,
    eye: f32,
    /// How far it is turned aside, 0 to 1.
    pub turned: f32,
}

impl Pose {
    /// `about`: the point it turns about, where it would be seen unturned. `tilt` in degrees. `middle`: how far from the
    /// left the middle of its row is.
    pub fn new(about: (f32, f32), tilt: f32, flow: Option<Flow>, middle: f32) -> Self {
        let (sin, cos) = tilt.to_radians().sin_cos();
        let still = Self { about, tilt: (sin, cos), yaw: (0.0, 1.0), shift: 0.0, size: 1.0, eye: 0.0, turned: 0.0 };
        let Some(f) = flow.filter(|f| f.every > 0.0) else { return still };
        let by = ((about.0 - middle) / f.every).clamp(-1.0, 1.0);
        Self {
            yaw: (by * f.yaw).to_radians().sin_cos(),
            shift: by * f.apart,
            size: 1.0 - (1.0 - f.size) * by.abs(),
            eye: f.eye,
            turned: by.abs(),
            ..still
        }
    }

    /// Where a point is seen. The side of a turned cover that is further from the middle is nearer to the eye.
    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = ((x - self.about.0) * self.size, (y - self.about.1) * self.size);
        let near = if self.eye > 0.0 { self.eye / (self.eye - x * self.yaw.0).max(1.0) } else { 1.0 };
        let (x, y) = (x * self.yaw.1 * near, y * near);
        let (sin, cos) = self.tilt;
        (self.about.0 + self.shift + x * cos - y * sin, self.about.1 + x * sin + y * cos)
    }

    /// The nearest there is to it for all of a box at once, as `matrix(a, b, c, d, e, f)`: for letters and pictures.
    pub fn matrix(&self, r: Rect) -> [f32; 6] {
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let (at, right, down) =
            (self.point(x, y), (self.point(x + 0.5, y), self.point(x - 0.5, y)), (self.point(x, y + 0.5), self.point(x, y - 0.5)));
        let (a, b) = (right.0.0 - right.1.0, right.0.1 - right.1.1);
        let (c, d) = (down.0.0 - down.1.0, down.0.1 - down.1.1);
        [a, b, c, d, at.0 - a * x - c * y, at.1 - b * x - d * y]
    }
}

/// Something that can be selected.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stop<'d> {
    /// The node.
    pub node: &'d str,
    /// The part of it, for one with several: a button of a header.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub part: &'d str,
    /// Where it is.
    pub rect: Rect,
    /// The scroller it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroller: Option<usize>,
    /// Its place in the page's focus order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<&'d Focus>,
    /// What selecting it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Cow<'d, Action>>,
}

/// What renaming a stop does: F2 on a keyboard, while it has the focus. Kept apart from the stops,
/// which few of them need, so a scene of many stops stays small.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rename<'d> {
    /// The stop, by its place in [`Scene::stops`].
    pub stop: usize,
    /// What it does.
    pub action: Cow<'d, Action>,
}

/// What assistive technology is told about a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Access<'d> {
    /// The node.
    pub node: &'d str,
    /// The part of it: a button of a header.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub part: &'d str,
    /// Where it is.
    pub rect: Rect,
    /// The scroller it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroller: Option<usize>,
    /// The entry it is inside, by its place in [`Scene::access`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<usize>,
    /// What it is: button, heading 2, list.
    pub role: String,
    /// What is read out.
    pub label: String,
    /// Its place in a list and how long the list is, also when the rest isn't in the scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[usize; 2]>,
    /// How far something is, in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<i64>,
    /// It is the current one: the menu entry of the page that is open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    /// It opens a list or a drawer, and whether that is open now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    /// It is a tick box, and whether it is ticked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// A tick box for several, some of which are ticked: said as mixed (`aria-checked="mixed"`),
    /// with `checked` false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mixed: bool,
    /// It can't be used now: said as dimmed, and not acted on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// It has a value between two ends, as a slider has: read out as `text`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Box<Range>>,
    /// A field's kind of text, `field.input`: text, number, url, search, email, password, pin,
    /// time or date. The keyboard an app shows follows it: a number pad for a pin or a number.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub input: &'d str,
    /// A password or a pin: masked. An app draws dots as it is typed, never speaks or shows what
    /// is typed, and says it as "password, 6 characters" (`input`, then how many).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
    /// A secret the page lets someone show while typing it: the app offers Show and Hide.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reveal: bool,
    /// A field that takes more than one line.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiline: bool,
}

/// A value between two ends, for a screen reader.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Range {
    /// The least it can be.
    pub min: f64,
    /// The most it can be.
    pub max: f64,
    /// What it is.
    pub now: f64,
    /// It as words: "8000 kbps".
    pub text: String,
}

/// What an app asks the server for when it nears the window.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Wanted<'d> {
    /// The node whose items they are.
    pub node: &'d str,
    /// Where they are.
    pub url: &'d str,
}

/// A page, ready to paint.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Scene<'d> {
    /// How high the whole page is.
    pub height: f32,
    /// The page offsets this scene holds everything for.
    pub covers: [f32; 2],
    /// The top of the first line of stops under the page's title, which may be above what this scene covers. Buttons
    /// beside the title are above it.
    pub first_line: f32,
    /// How much of the window's foot is covered: what the insets leave out, and the page's dock standing on that.
    /// Only for [`Scene::reveal`].
    #[serde(skip)]
    pub foot: f32,
    /// Where the rows of a guide that fills the page start, and how high each is: the page rests with whole rows at its
    /// foot. Only for [`Scene::reveal`].
    #[serde(skip)]
    pub rows: Option<[f32; 2]>,
    /// Scrolling to what [`Scene::reveal`] answers is a jump, not a glide: the person asked for less
    /// motion.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// What to paint, in order.
    pub pieces: Vec<Piece<'d>>,
    /// The rows that scroll.
    pub scrollers: Vec<Scroller<'d>>,
    /// Those of them that rest with an item in the middle.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub snaps: Vec<Snap>,
    /// The pieces that are turned.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<Turn>,
    /// What can be selected.
    pub stops: Vec<Stop<'d>>,
    /// What renaming a stop does, for the few that can be.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub renames: Vec<Rename<'d>>,
    /// The accessibility tree, parents first.
    pub access: Vec<Access<'d>>,
    /// What to ask the server for now.
    pub wanted: Vec<Wanted<'d>>,
    /// Where a live picture plays over what is painted: the app puts its own shared player there,
    /// one at a time. One it can't play leaves the painted picture showing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub live: Vec<Live<'d>>,
    /// The live sections near the window, for [`crate::Rereads::due`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refresh: Vec<&'d str>,
    /// Something here follows the clock: draw it again in this many seconds, with [`View::elapsed`]
    /// that much on. 0: nothing does.
    #[serde(skip_serializing_if = "crate::wire::is_default")]
    pub ticks: u32,
    /// The pieces, by their places in `pieces`, that stand for what is still coming and pulse as
    /// [`crate::loading`] says. None when the person asked for less motion.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pulses: Vec<usize>,
    /// The pieces that stand above the page, with the [`crate::elevation`] whose shadow each has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub raised: Vec<Raised>,
}

/// A piece that stands above the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Raised {
    /// Its place in [`Scene::pieces`].
    pub piece: usize,
    /// The elevation: raised, layer or toast.
    pub level: &'static str,
}

/// A live stream to play in a box of the page.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Live<'d> {
    /// The node it belongs to.
    pub node: &'d str,
    /// Where it plays, on the page.
    pub rect: Rect,
    /// Where the app puts its sound and size buttons: a strip under the picture, or over its foot,
    /// shown only while it has focus or the pointer.
    pub controls: Rect,
    /// The page has no room of its own for it: it plays in the corner of the app's frame, and its
    /// places are empty.
    pub corner: bool,
    /// The route of the stream in the app.
    pub route: &'d str,
    /// Played without sound.
    pub muted: bool,
    /// How long the highlight stays put before it starts, in milliseconds.
    pub settle_ms: i64,
    /// Kept playing when focus leaves (a guide's "last"), not stopped.
    pub keep: bool,
}

/// A way to move focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Towards {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

impl Scene<'_> {
    /// Where a stop is seen, its row's offset taken off.
    fn seen(&self, s: &Stop<'_>, view: &View) -> Rect {
        let Some(row) = s.scroller.map(|i| &self.scrollers[i]) else { return s.rect };
        let along = view.rows.get(row.node).copied().unwrap_or(row.start);
        if row.down {
            return Rect { y: s.rect.y - along, ..s.rect };
        }
        Rect { x: if row.from_right { s.rect.x + along } else { s.rect.x - along }, ..s.rect }
    }

    /// The stop under a pointer at `x`, `y`, in the scene's own points (the page's scroll added),
    /// by its place in [`Scene::stops`]: a part of a row, its tick box or a button, before the
    /// row around it. Every app hit-tests with it, so a press lands on the same stop everywhere.
    pub fn stop_at(&self, x: f32, y: f32, view: &View) -> Option<usize> {
        self.stops.iter().position(|s| {
            let r = self.seen(s, view);
            x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
        })
    }

    /// The stop that focus goes to from another, by its place in [`Scene::stops`]. Along a row it
    /// is the next one. Up and down it is the nearest line of stops, and of those the one nearest
    /// in front; but coming into a focus group again, it is the one focus was last on there.
    pub fn next(&self, from: usize, towards: Towards, view: &View) -> Option<usize> {
        let start = self.stops.get(from)?;
        if let Some(under) = self.along_column(from, towards, view) {
            return Some(under);
        }
        let best = self.nearest(self.seen(start, view), Some(from), towards, view)?;
        let into = group_of(&self.stops[best]);
        if !into.is_empty() && into != group_of(start) {
            let last = view.remembered.get(into).and_then(|node| self.stops.iter().position(|s| s.node == node && group_of(s) == into));
            return Some(last.unwrap_or(best));
        }
        Some(best)
    }

    /// In a list that stands in columns, up and down stay in the column, past a heading in it too: the row beside that
    /// heading may be nearer.
    fn along_column(&self, from: usize, towards: Towards, view: &View) -> Option<usize> {
        let start = self.stops.get(from)?;
        if !in_columns(group_of(start)) {
            return None;
        }
        let at = self.seen(start, view);
        let mine = |s: &Stop<'_>| group_of(s) == group_of(start) && (s.rect.x - start.rect.x).abs() < 1.0;
        let rows = self.stops.iter().enumerate().filter(|(i, s)| *i != from && mine(s)).map(|(i, s)| (i, self.seen(s, view).y - at.y));
        match towards {
            Towards::Down => rows.filter(|(_, d)| *d > 1.0).min_by(|a, b| a.1.total_cmp(&b.1)),
            Towards::Up => rows.filter(|(_, d)| *d < -1.0).max_by(|a, b| a.1.total_cmp(&b.1)),
            _ => None,
        }
        .map(|(i, _)| i)
    }

    /// The stop focus goes to when it comes into this scene from a place outside it, `from` in
    /// the scene's own points: the nearest one that way, else the nearest at all; or, when the
    /// focus group it comes into remembers a stop, that one.
    pub fn towards(&self, from: Rect, towards: Towards, view: &View) -> Option<usize> {
        let best = self.nearest(from, None, towards, view).or_else(|| {
            let middle = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let (fx, fy) = middle(from);
            let far = |i: &usize| {
                let (x, y) = middle(self.seen(&self.stops[*i], view));
                (x - fx).hypot(y - fy)
            };
            (0..self.stops.len()).min_by(|a, b| far(a).total_cmp(&far(b)))
        })?;
        let into = group_of(&self.stops[best]);
        let last = view.remembered.get(into).and_then(|node| self.stops.iter().position(|s| s.node == node && group_of(s) == into));
        Some(last.unwrap_or(best))
    }

    /// Moves a box that scrolls down by itself, such as a log, when focus is on it: answers whether
    /// it moved, and at its end focus goes on instead.
    pub fn scroll(&self, stop: usize, towards: Towards, view: &mut View) -> bool {
        let Some(row) = self.stops.get(stop).and_then(|s| self.scrollers.iter().find(|r| r.down && r.node == s.node)) else {
            return false;
        };
        let by = match towards {
            Towards::Up => -row.rect.h / 3.0,
            Towards::Down => row.rect.h / 3.0,
            _ => return false,
        };
        let most = (row.content - row.rect.h).max(0.0);
        let at = view.rows.get(row.node).copied().unwrap_or(row.start).min(most);
        let to = (at + by).clamp(0.0, most);
        if (to - row.start).abs() < 1.0 {
            view.rows.remove(row.node); // back where it stands by itself
        } else if (to - at).abs() > 0.5 {
            view.rows.insert(row.node.into(), to);
        }
        (to - at).abs() > 0.5
    }

    /// Where to scroll the row a stop is in, so that it is seen: in the middle of a carousel, else as
    /// little as brings all of it in. The row's node and its offset; `None` for a stop in no row.
    pub fn along(&self, stop: usize, view: &View) -> Option<(&str, f32)> {
        let s = self.stops.get(stop)?;
        let row = self.scrollers.get(s.scroller?)?;
        let snap = self.snaps.iter().find(|x| Some(x.scroller) == s.scroller);
        let now = view.rows.get(row.node).copied().unwrap_or(row.start);
        let most = if row.down { row.content - row.rect.h } else { row.content - row.rect.w }.max(0.0);
        // How far in from the side its items start at.
        let (near, size, room) = if row.down {
            (s.rect.y - row.rect.y, s.rect.h, row.rect.h)
        } else if row.from_right {
            (row.rect.right() - s.rect.right(), s.rect.w, row.rect.w)
        } else {
            (s.rect.x - row.rect.x, s.rect.w, row.rect.w)
        };
        let to = match snap {
            Some(x) => {
                // The ones beside the one in the middle stand further out than their places in the row.
                let (at, front) = (near + size / 2.0 - room / 2.0, (now / x.every).round() * x.every);
                let out = if (at - front).abs() > x.apart { x.apart.copysign(at - front) } else { 0.0 };
                ((at - out) / x.every).round() * x.every
            }
            None => now.min(near).max(near + size - room),
        };
        Some((row.node, to.clamp(0.0, most)))
    }

    /// The nearest stop that way from a place, leaving one out.
    fn nearest(&self, at: Rect, skip: Option<usize>, towards: Towards, view: &View) -> Option<usize> {
        let gap = |a: f32, b: f32| if a < b { b - a } else { 0.0 };
        let mut best: Option<(f32, f32, usize)> = None;
        for (i, s) in self.stops.iter().enumerate().filter(|(i, _)| Some(*i) != skip) {
            let r = self.seen(s, view);
            let beside = r.y < at.bottom() - 1.0 && r.bottom() > at.y + 1.0;
            let (ahead, away) = match towards {
                Towards::Left => (beside && r.right() <= at.x + 1.0, at.x - r.right()),
                Towards::Right => (beside && r.x >= at.right() - 1.0, r.x - at.right()),
                Towards::Up => (r.bottom() <= at.y + 1.0, at.y - r.bottom()),
                Towards::Down => (r.y >= at.bottom() - 1.0, r.y - at.bottom()),
            };
            if !ahead {
                continue;
            }
            let off = match towards {
                Towards::Left | Towards::Right => (r.y - at.y).abs(),
                // Then the nearest by its middle, the same either way round.
                _ => gap(r.right(), at.x) + gap(at.right(), r.x) + (r.x + r.w / 2.0 - at.x - at.w / 2.0).abs() / 1000.0,
            };
            // Stops on one line are as far away as each other, give or take their own heights.
            let line = if matches!(towards, Towards::Up | Towards::Down) { (away / 24.0).floor() } else { away };
            if best.is_none_or(|(l, o, _)| (line, off) < (l, o)) {
                best = Some((line, off, i));
            }
        }
        best.map(|(.., i)| i)
    }

    /// All that is drawn of a stop: a card's picture is the stop, and its words and its ring are around that.
    fn whole(&self, s: &Stop<'_>) -> Rect {
        let said = self.access.iter().filter(|a| (a.node, a.part, a.scroller) == (s.node, s.part, s.scroller)).map(|a| a.rect);
        let ring = |p: &&Piece<'_>| p.when == When::Focused && (p.node, p.part, p.scroller) == (s.node, s.part, s.scroller);
        said.chain(self.pieces.iter().filter(ring).map(|p| p.rect)).fold(s.rect, |all, r| {
            let (x, y) = (all.x.min(r.x), all.y.min(r.y));
            Rect::new(x, y, all.right().max(r.right()) - x, all.bottom().max(r.bottom()) - y)
        })
    }

    /// Where to scroll the page to so a stop is seen, with its words and its ring: to the very top for
    /// one on the first line of stops, so what is above it (a hero's title, a heading) is seen too;
    /// otherwise as little as keeps it, and a tenth of the window around it where there is room for
    /// that, between what the window's insets and the page's dock cover.
    pub fn reveal(&self, stop: usize, view: &View, window: &Window) -> f32 {
        let Some(s) = self.stops.get(stop) else { return view.page };
        let (whole, top) = (self.whole(s), window.insets[0]);
        let bottom = window.height - self.foot.max(window.insets[2]);
        // The first line is seen with all above it, or, when it ends too far down for that, with as much as there can be.
        let first = s.rect.y <= self.first_line + 1.0;
        if first && whole.bottom() <= bottom {
            return 0.0;
        }
        let room = (window.height * if first { 0.02 } else { 0.1 }).min((bottom - top - whole.h) / 2.0).max(0.0);
        // Of one higher than the room there is, its top is seen.
        let mut page = if first { 0.0 } else { view.page }.max(whole.bottom() + room - bottom).min(whole.y - room - top);
        if let Some([from, high]) = self.rows.filter(|_| page > 0.0) {
            // On to where a row ends at the foot, unless that takes the top of this one away.
            let on = from + ((page + bottom - from) / high - 0.01).ceil() * high - bottom;
            page = if on <= whole.y - top { on } else { on - high };
        }
        page.clamp(0.0, (self.height - window.height).max(0.0))
    }
}

/// The frame's lists under More and under a group of the menu, which stand in columns when they are long.
fn in_columns(group: &str) -> bool {
    matches!(group, "frame.nav.more" | "frame.nav.group")
}

fn group_of<'a>(s: &'a Stop<'_>) -> &'a str {
    s.focus.map_or("", |f| f.group.as_str())
}
