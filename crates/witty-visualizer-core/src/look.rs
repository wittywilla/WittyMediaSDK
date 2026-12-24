// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the controls look: boxes, words and icons with their places, worked out here so that every
//! app draws the same ones.
//!
//! [`view`] gives [`Node`]s in reading order. A node is one control (or one piece of text): where
//! it is, the [`Mark`]s to draw for it, back to front, what a screen reader calls it, and the
//! [`Command`] it does. Colours are [`Tone`]s: the app looks up its theme's for some, and the ones
//! over the picture are the same in every theme ([`Tone::fixed`]).
//!
//! Sizes are in the app's units (CSS pixels, points), from [`Frame::unit`]: 16 on a desk, more on a
//! television or with larger text. A control is never smaller than 2.75 units (44 points).

use crate::budget::{Place, SCALE_CHOICES};
use crate::cycle::{CYCLE_CHOICES, Motion};
use crate::icons::{self, Icon};
use crate::session::{EffectMeta, Phase, Source};
use crate::settings::MAX_FAVOURITES;
use crate::stage::{Command, Setting, Sheet, Stage};
use crate::words::Words;
use serde::{Deserialize, Serialize};

/// The key of the button that closes a sheet.
pub const CLOSE: &str = "close";
/// How thick the ring around the control with the focus is, in units, and its [`Tone`]: it is drawn
/// this far outside the control, with the control's own corners.
pub const FOCUS_RING: (f32, Tone) = (0.1875, Tone::White);
/// How long the controls take to fade in or out, in seconds. None at all when the device asks for
/// less motion.
pub const FADE: f64 = 0.2;

/// Says how wide a line of words is: the words, their size and whether they are bold.
pub type Measure<'a> = dyn Fn(&Words, f32, bool) -> f32 + 'a;

/// A width good enough to lay out with where there is nothing to measure with.
pub fn estimate(words: &Words, size: f32, bold: bool) -> f32 {
    let each = |c: char| match c {
        'i' | 'l' | 'j' | '.' | ',' | '\'' | '|' | ':' | ';' | '!' => 0.28,
        ' ' | 't' | 'f' | 'r' | '-' | '(' | ')' => 0.36,
        'm' | 'w' | 'M' | 'W' | '%' | '@' => 0.88,
        c if c.is_ascii_uppercase() => 0.68,
        c if c.is_ascii() => 0.56,
        c if (c as u32) < 0x1100 => 0.6,
        _ => 1.0,
    };
    words.text().chars().map(each).sum::<f32>() * size * if bold { 1.06 } else { 1.0 }
}

/// A box on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Rect {
    /// From the left.
    pub x: f32,
    /// From the top.
    pub y: f32,
    /// Wide.
    pub w: f32,
    /// High.
    pub h: f32,
}

impl Rect {
    /// A box.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn inset(&self, by: f32) -> Self {
        Self::new(self.x + by, self.y + by, (self.w - by * 2.0).max(0.0), (self.h - by * 2.0).max(0.0))
    }

    fn centred(&self, side: f32) -> Self {
        let (x, y) = self.middle();
        Self::new(x - side / 2.0, y - side / 2.0, side, side)
    }
}

/// Where the visualizer is drawn.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Frame {
    /// Wide.
    pub width: f32,
    /// High.
    pub height: f32,
    /// The size of body text: every other size follows it.
    pub unit: f32,
    /// What to keep clear of controls: top, right, bottom, left.
    pub insets: [f32; 4],
    /// The language reads right to left: sheets and notices are mirrored. The bar is not, as the
    /// buttons of players never are.
    pub rtl: bool,
}

impl Default for Frame {
    fn default() -> Self {
        Self { width: 1280.0, height: 720.0, unit: 16.0, insets: [0.0; 4], rtl: false }
    }
}

/// A colour by what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    /// Behind the controls over the picture.
    Glass,
    /// Behind a control that is on, over the picture.
    GlassOn,
    /// Over the whole picture, behind a sheet.
    Dim,
    /// Words and icons over the picture.
    White,
    /// Quieter words over the picture.
    WhiteSoft,
    /// The theme's surface for a dialog.
    Surface,
    /// The theme's surface for a card or a field on a dialog.
    Card,
    /// The theme's line around things.
    Line,
    /// The theme's text.
    Text,
    /// The theme's quieter text.
    TextSoft,
    /// The theme's accent, to fill with.
    Accent,
    /// Text and icons on the accent.
    OnAccent,
    /// The theme's accent as text on a surface.
    AccentText,
    /// The theme's colour for something that went wrong or can't be undone.
    Danger,
}

impl Tone {
    /// Red, green, blue and opacity of the tones over the picture, the same in every theme. The
    /// others are the theme's.
    pub fn fixed(self) -> Option<[u8; 4]> {
        match self {
            Self::Glass => Some([12, 12, 16, 184]),
            Self::GlassOn => Some([255, 255, 255, 56]),
            Self::Dim => Some([0, 0, 0, 128]),
            Self::White => Some([255, 255, 255, 255]),
            Self::WhiteSoft => Some([255, 255, 255, 204]),
            _ => None,
        }
    }
}

/// How words stand in their box. `Start` is the left, or the right in a mirrored sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    /// The side reading starts at.
    Start,
    /// The middle.
    Centre,
    /// The side reading ends at.
    End,
}

/// One thing to draw. Words stand in the middle of their box's height, one line 1.35 sizes high,
/// and end in an ellipsis when they don't fit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "mark", rename_all = "camelCase")]
pub enum Mark {
    /// A filled box with round corners.
    Box {
        /// Where.
        rect: Rect,
        /// Its colour.
        fill: Tone,
        /// Its corners.
        radius: f32,
        /// The line around it, one unit-sixteenth thick, inside its edge.
        line: Option<Tone>,
    },
    /// Words.
    Text {
        /// Where.
        rect: Rect,
        /// What.
        words: Words,
        /// The size of the letters.
        size: f32,
        /// In bold (600).
        bold: bool,
        /// Which side.
        align: Align,
        /// Their colour.
        tone: Tone,
        /// The most lines.
        lines: u32,
    },
    /// An icon.
    Icon {
        /// Where: a square.
        rect: Rect,
        /// Which.
        icon: Icon,
        /// Its colour.
        tone: Tone,
    },
}

/// What a screen reader calls a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    /// Nothing to say: drawn only.
    None,
    /// A button. With [`Node::checked`] it stays pressed.
    Button,
    /// A switch that is on or off.
    Switch,
    /// One of several choices.
    Radio,
    /// Something moved along a [`Range`].
    Slider,
    /// A heading.
    Heading,
    /// Text.
    Text,
    /// Something that went wrong, told at once.
    Alert,
}

/// How far a slider is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Range {
    /// The least.
    pub min: f64,
    /// The most.
    pub max: f64,
    /// One step.
    pub step: f64,
    /// Now.
    pub now: f64,
}

/// Which part of the view a node is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    /// Over the picture; it stays.
    Over,
    /// Over the picture; it comes and goes with [`View::controls`].
    Controls,
    /// The sheet, outside the part that scrolls.
    Sheet,
    /// The part of the sheet that scrolls: its places are from the top left of
    /// [`SheetBox::body`], before scrolling.
    Body,
}

/// One control or piece of text.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    /// Its name, the same from one view to the next.
    pub key: String,
    /// The part it is in.
    pub area: Area,
    /// Where it can be pressed.
    pub rect: Rect,
    /// The corners of its focus ring.
    pub radius: f32,
    /// What to draw, back to front.
    pub marks: Vec<Mark>,
    /// What it is.
    pub role: Role,
    /// What it is called.
    pub label: Words,
    /// What more there is to say, such as a slider's value.
    pub value: Option<Words>,
    /// On or off, chosen or not.
    pub checked: Option<bool>,
    /// Whether what it opens is open.
    pub expanded: Option<bool>,
    /// How far it is.
    pub range: Option<Range>,
    /// It can't be used now.
    pub disabled: bool,
    /// What pressing it does. A slider's is a [`Command::Set`] whose value is where it is moved to.
    pub command: Option<Command>,
}

/// The sheet that is open.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SheetBox {
    /// What a screen reader calls the dialog.
    pub label: Words,
    /// The whole of it.
    pub rect: Rect,
    /// The part that scrolls.
    pub body: Rect,
    /// How high what scrolls is.
    pub content: f32,
}

/// The controls, to draw.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct View {
    /// What a screen reader calls the whole.
    pub label: Words,
    /// Everything, in reading order.
    pub nodes: Vec<Node>,
    /// The sheet over the picture, or the notice.
    pub sheet: Option<SheetBox>,
    /// Whether nodes of [`Area::Controls`] show. When they don't they are still there for a screen
    /// reader or a Tab.
    pub controls: bool,
    /// The key of the control with the focus.
    pub focus: Option<String>,
}

/// Where an arrow goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

impl View {
    /// A node by its key.
    pub fn node(&self, key: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.key == key)
    }

    // What the focus may go to: with a sheet open, only what is in it.
    fn reachable(&self) -> impl Iterator<Item = &Node> {
        let modal = self.sheet.is_some();
        self.nodes.iter().filter(move |n| n.command.is_some() && !n.disabled && (!modal || matches!(n.area, Area::Sheet | Area::Body)))
    }

    /// Where the focus starts: a notice's "Not now", the chosen effect, or the first control.
    pub fn first(&self) -> Option<&str> {
        let all: Vec<&Node> = self.reachable().collect();
        let good = |k: &str| all.iter().find(|n| n.key == k);
        good("decline").or_else(|| good("effects")).or_else(|| all.iter().find(|n| n.key != CLOSE)).or(all.first()).map(|n| n.key.as_str())
    }

    fn placed(&self, n: &Node) -> Rect {
        match (&self.sheet, n.area) {
            (Some(s), Area::Body) => Rect::new(n.rect.x + s.body.x, n.rect.y + s.body.y, n.rect.w, n.rect.h),
            _ => n.rect,
        }
    }

    /// The control an arrow goes to from this one: the nearest that way, one in line before one that
    /// isn't.
    pub fn toward(&self, key: &str, to: Direction) -> Option<&str> {
        let from = self.placed(self.node(key)?);
        let (fx, fy) = from.middle();
        let mut best: Option<(f32, &str)> = None;
        for n in self.reachable().filter(|n| n.key != key) {
            let r = self.placed(n);
            let (x, y) = r.middle();
            let (along, across, overlap) = match to {
                Direction::Left => (from.x - (r.x + r.w), (y - fy).abs(), r.y < from.y + from.h && r.y + r.h > from.y),
                Direction::Right => (r.x - (from.x + from.w), (y - fy).abs(), r.y < from.y + from.h && r.y + r.h > from.y),
                Direction::Up => (from.y - (r.y + r.h), (x - fx).abs(), r.x < from.x + from.w && r.x + r.w > from.x),
                Direction::Down => (r.y - (from.y + from.h), (x - fx).abs(), r.x < from.x + from.w && r.x + r.w > from.x),
            };
            // Something inside another control (a heart on a card) counts as beside it.
            let ahead = match to {
                Direction::Left => x < fx,
                Direction::Right => x > fx,
                Direction::Up => y < fy,
                Direction::Down => y > fy,
            };
            let inside = along < -1.0;
            if !ahead || (inside && !overlap) || (inside && along < -from.w.max(from.h)) {
                continue;
            }
            let sideways = matches!(to, Direction::Left | Direction::Right);
            if sideways && !overlap {
                continue;
            }
            let score = along.max(0.0) + across * if overlap { 0.3 } else { 2.0 };
            if best.is_none_or(|(b, _)| score < b) {
                best = Some((score, &n.key));
            }
        }
        best.map(|(_, k)| k)
    }

    /// How far to scroll the sheet so that this control can be seen, from how far it is now.
    pub fn scroll_to(&self, key: &str, now: f32) -> f32 {
        let (Some(s), Some(n)) = (&self.sheet, self.node(key).filter(|n| n.area == Area::Body)) else { return now };
        let room = s.body.h * 0.12;
        let most = (s.content - s.body.h).max(0.0);
        let low = n.rect.y + n.rect.h + room - s.body.h;
        now.max(low).min(n.rect.y - room).clamp(0.0, most)
    }

    /// Where a node is on the screen with the sheet scrolled this far, or `None` when it is
    /// scrolled out of sight. Marks move by as much; clip them to [`SheetBox::body`].
    pub fn on_screen(&self, n: &Node, scroll: f32) -> Option<Rect> {
        let r = self.placed(n);
        let (Some(s), Area::Body) = (&self.sheet, n.area) else { return Some(r) };
        let r = Rect::new(r.x, r.y - scroll, r.w, r.h);
        (r.y < s.body.y + s.body.h && r.y + r.h > s.body.y).then_some(r)
    }

    /// The node at a point, for an app that finds what was pressed itself.
    pub fn at(&self, x: f32, y: f32, scroll: f32) -> Option<&Node> {
        let holds = |r: Rect| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
        if let Some(s) = &self.sheet
            && self.nodes.iter().any(|n| n.area == Area::Body)
            && !holds(s.body)
        {
            return self.reachable().filter(|n| n.area != Area::Body && holds(n.rect)).last();
        }
        self.reachable().filter(|n| self.on_screen(n, scroll).is_some_and(holds)).last()
    }
}

/// The button that opens a sheet, which gets the focus back when it closes.
pub fn opener(sheet: Sheet) -> &'static str {
    match sheet {
        Sheet::Effects => "effects",
        Sheet::Settings => "settings",
    }
}

/// The key of an effect's card in the list.
pub fn effect_key(id: &str) -> String {
    format!("effect/{id}")
}

/// The button for a player's own controls that turns the visualizer on and off: its icon and what
/// it is called.
pub fn player_button(on: bool) -> (Icon, Words) {
    (icons::VISUALIZER, if on { "Turn the visualizer off" } else { "Turn the visualizer on" }.into())
}

// ---- building

struct Builder<'a, 'm> {
    stage: &'a Stage,
    measure: &'a Measure<'m>,
    u: f32,
    nodes: Vec<Node>,
}

fn node(key: impl Into<String>, area: Area, rect: Rect, role: Role, label: impl Into<Words>) -> Node {
    Node {
        key: key.into(),
        area,
        rect,
        radius: 0.0,
        marks: vec![],
        role,
        label: label.into(),
        value: None,
        checked: None,
        expanded: None,
        range: None,
        disabled: false,
        command: None,
    }
}

impl Node {
    fn does(mut self, c: Command) -> Self {
        self.command = Some(c);
        self
    }
    fn on(mut self, v: bool) -> Self {
        self.checked = Some(v);
        self
    }
    fn round(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
    fn mark(mut self, m: Mark) -> Self {
        self.marks.push(m);
        self
    }
    fn fill(self, rect: Rect, fill: Tone, radius: f32, line: Option<Tone>) -> Self {
        self.mark(Mark::Box { rect, fill, radius, line })
    }
    fn icon(self, rect: Rect, icon: Icon, tone: Tone) -> Self {
        self.mark(Mark::Icon { rect, icon, tone })
    }
    fn text(self, rect: Rect, words: Words, size: f32, tone: Tone) -> Self {
        self.mark(Mark::Text { rect, words, size, bold: false, align: Align::Start, tone, lines: 1 })
    }
    fn styled(mut self, bold: bool, align: Align, lines: u32) -> Self {
        if let Some(Mark::Text { bold: b, align: a, lines: l, .. }) = self.marks.last_mut() {
            (*b, *a, *l) = (bold, align, lines);
        }
        self
    }
}

impl Builder<'_, '_> {
    fn wide(&self, words: &Words, size: f32, bold: bool) -> f32 {
        (self.measure)(words, size, bold).ceil()
    }

    fn lines(&self, words: &Words, size: f32, width: f32, most: u32) -> u32 {
        // A line rarely fills up to its last letter.
        ((self.wide(words, size, false) * 1.08 / width.max(1.0)).ceil() as u32).clamp(1, most)
    }

    fn push(&mut self, n: Node) {
        self.nodes.push(n);
    }

    // A pill with words, as in notices.
    fn pill(&self, key: &str, area: Area, rect: Rect, words: impl Into<Words>, main: bool, does: Command) -> Node {
        let words = words.into();
        let (fill, tone, line) = if main { (Tone::Accent, Tone::OnAccent, None) } else { (Tone::Card, Tone::Text, Some(Tone::Line)) };
        node(key, area, rect, Role::Button, words.clone())
            .round(rect.h / 2.0)
            .fill(rect, fill, rect.h / 2.0, line)
            .text(rect.inset(self.u * 0.5), words, self.u, tone)
            .styled(true, Align::Centre, 1)
            .does(does)
    }

    // ---- over the picture

    fn bar(&mut self) {
        let (s, u) = (self.stage, self.u);
        let session = s.session();
        let f = s.frame();
        let side = 2.75 * u;
        let (gap, pad) = (0.25 * u, 0.375 * u);
        let room = f.width - f.insets[1] - f.insets[3] - u;
        let settings = session.settings();
        let effect = session.effect();
        let full = session.place() == Place::Full;
        let favourite = settings.favourites.contains(&effect.id);

        // What there is room for, the least needed left out first. All of it is in the sheets too.
        let mut has = [true, true, true, true, true, s.can().full_screen];
        let [steps, random, heart, gear, _, _] = [0usize, 1, 2, 3, 4, 5];
        let buttons = |has: &[bool; 6]| {
            2 * usize::from(has[steps])
                + usize::from(has[random])
                + usize::from(has[heart])
                + usize::from(has[gear])
                + 1
                + usize::from(has[5])
        };
        let needs = |has: &[bool; 6], name: f32| {
            let n = buttons(has) as f32;
            n * (side + gap) + name + 2.0 * pad
        };
        for drop in [random, heart, steps, gear, 5] {
            if needs(&has, 5.0 * u) > room {
                has[drop] = false;
            }
        }
        let name = Words::new(effect.name.clone());
        let wanted = (self.wide(&name, u, true) + 3.25 * u).clamp(8.0 * u, 16.0 * u);
        let name_w = wanted.min(room - needs(&has, 0.0)).max(3.0 * u);
        let width = needs(&has, name_w);
        let height = side + 2.0 * pad;
        let x0 = f.insets[3] + (f.width - f.insets[1] - f.insets[3] - width) / 2.0;
        let y0 = f.height - f.insets[2] - height - if full { 1.5 * u } else { 0.5 * u };

        let bar = Rect::new(x0, y0, width, height);
        self.push(node("bar", Area::Controls, bar, Role::None, "").fill(bar, Tone::Glass, height / 2.0, None));

        let mut x = x0 + pad;
        let y = y0 + pad;
        let mut button = |w: f32| {
            let r = Rect::new(x, y, w, side);
            x += w + gap;
            r
        };
        let plain = |r: Rect, key: &str, icon: Icon, label: Words, does: Command| {
            node(key, Area::Controls, r, Role::Button, label).round(side / 2.0).icon(r.centred(1.5 * u), icon, Tone::White).does(does)
        };
        let toggle = |r: Rect, key: &str, icon: Icon, label: Words, on: bool, does: Command| {
            let mut n = node(key, Area::Controls, r, Role::Button, label).round(side / 2.0).on(on);
            if on {
                n = n.fill(r, Tone::GlassOn, side / 2.0, None);
            }
            n.icon(r.centred(1.5 * u), icon, if on { Tone::White } else { Tone::WhiteSoft }).does(does)
        };

        if has[steps] {
            let r = button(side);
            self.push(plain(r, "previous", icons::PREVIOUS, "Previous effect".into(), Command::Previous));
        }
        let r = button(name_w);
        let mut n = node("effects", Area::Controls, r, Role::Button, Words::new("Effect: {name}").with("name", &effect.name))
            .round(side / 2.0)
            .text(Rect::new(r.x + 0.75 * u, r.y, r.w - 2.75 * u, r.h), name, u, Tone::White)
            .styled(true, Align::Centre, 1)
            .icon(Rect::new(r.x + r.w - 1.875 * u, r.y + (r.h - 1.25 * u) / 2.0, 1.25 * u, 1.25 * u), icons::OPEN, Tone::WhiteSoft)
            .does(Command::Effects);
        n.expanded = Some(s.sheet() == Some(Sheet::Effects));
        self.push(n);
        if has[steps] {
            let r = button(side);
            self.push(plain(r, "next", icons::NEXT, "Next effect".into(), Command::Next));
        }
        if has[random] {
            let r = button(side);
            let does = Command::Set { setting: Setting::Random, value: f64::from(u8::from(!settings.random)) };
            self.push(toggle(r, "random", icons::SHUFFLE, "Random order".into(), settings.random, does));
        }
        if has[heart] {
            let r = button(side);
            self.push(toggle(r, "favourite", icons::HEART, "Favourite".into(), favourite, Command::Favourite { id: None }));
        }
        if has[gear] {
            let r = button(side);
            let mut n = plain(r, "settings", icons::SETTINGS, "Visualizer settings".into(), Command::Settings);
            n.expanded = Some(s.sheet() == Some(Sheet::Settings));
            self.push(n);
        }
        if has[5] {
            let r = button(side);
            let (icon, label) = if full { (icons::LEAVE_FULL, "Leave full screen") } else { (icons::FULL, "Full screen") };
            self.push(plain(r, "full", icon, label.into(), Command::FullScreen));
        }
        let r = button(side);
        self.push(plain(r, "off", icons::OFF, "Turn the visualizer off".into(), Command::Off));
    }

    // A line on glass at the top: what is heard, or the frame rate.
    fn chip(&self, key: &str, area: Area, y: f32, icon: Option<Icon>, words: Words, start: bool) -> Node {
        let (u, f) = (self.u, self.stage.frame());
        let size = 0.875 * u;
        let lead = if icon.is_some() { 1.75 * u } else { 0.0 };
        let most = f.width - f.insets[1] - f.insets[3] - 2.0 * u;
        let inner = most - lead - 2.0 * u;
        let lines = self.lines(&words, size, inner, 3);
        let text_w = if lines > 1 { inner } else { (self.wide(&words, size, false) * 1.04).min(inner) };
        let (w, h) = (text_w + lead + 2.0 * u, (size * 1.35 * lines as f32 + u).max(2.25 * u));
        let x = if start { f.insets[3] + u } else { f.insets[3] + (f.width - f.insets[1] - f.insets[3] - w) / 2.0 };
        let r = Rect::new(x, y, w, h);
        let radius = 1.125 * u;
        let mut n = node(key, area, r, Role::Text, words.clone()).round(radius).fill(r, Tone::Glass, radius, None);
        if let Some(icon) = icon {
            n = n.icon(Rect::new(x + 0.875 * u, y + (h - 1.25 * u) / 2.0, 1.25 * u, 1.25 * u), icon, Tone::WhiteSoft);
        }
        n.text(Rect::new(x + u + lead, y, text_w, h), words, size, Tone::White).styled(false, Align::Start, lines)
    }

    fn top(&mut self) {
        let s = self.stage;
        let u = self.u;
        let mut y = s.frame().insets[0] + u;
        let hears = match s.session().source() {
            Source::NeedsPress => Some((true, Words::new("Press to let the picture follow the music"))),
            Source::Pattern(why) if !why.is_empty() => Some((false, Words::new("Following a pattern. {why}").with("why", why))),
            _ => None,
        };
        if let Some((press, words)) = hears {
            let area = if press { Area::Over } else { Area::Controls };
            let mut n = self.chip("hearing", area, y, Some(icons::MUSIC), words, false);
            if press {
                n.role = Role::Button;
                // A finger needs more than a line of text.
                let grow = (2.75 * u - n.rect.h).max(0.0);
                n.rect = Rect::new(n.rect.x, n.rect.y - grow / 2.0, n.rect.w, n.rect.h + grow);
                n = n.does(Command::AllowSound);
            }
            y += n.rect.h + 0.5 * u;
            self.push(n);
        }
        if s.session().settings().stats {
            let d = s.drawn();
            let fps = s.session().fps();
            let ms = if fps > 0.0 { 1000.0 / fps } else { 0.0 };
            let words = Words::new("{fps} fps, {width} × {height}, {percent}%, {ms} ms, {renderer}")
                .with("fps", format!("{fps:.0}"))
                .with("width", d.width)
                .with("height", d.height)
                .with("percent", format!("{:.0}", s.session().scale() * 100.0))
                .with("ms", format!("{ms:.1}"))
                .with("renderer", &d.renderer);
            let n = self.chip("stats", Area::Over, y, None, words, true);
            self.push(n);
        }
    }

    // ---- a card in the middle: notices

    fn card(
        &mut self,
        key: &'static str,
        title: &'static str,
        words: Words,
        buttons: Vec<(&'static str, &'static str, bool, Command)>,
    ) -> SheetBox {
        let u = self.u;
        let f = self.stage.frame().clone();
        let w = (34.0 * u).min(f.width - f.insets[1] - f.insets[3] - u);
        let inner = w - 3.0 * u;
        let lines = self.lines(&words, u, inner, 14);
        let text_h = lines as f32 * u * 1.35;
        // Side by side where every button's words fit, else below each other.
        let gap = 0.5 * u;
        let each = (inner - gap * (buttons.len() as f32 - 1.0)) / buttons.len() as f32;
        let beside = buttons.iter().all(|(_, t, _, _)| self.wide(&Words::new(*t), u, true) + 1.5 * u <= each);
        let rows = if beside { 1.0 } else { buttons.len() as f32 };
        let head = 3.5 * u;
        let foot = rows * 2.75 * u + (rows - 1.0) * gap + 2.75 * u;
        let whole = head + text_h + foot;
        let h = whole.min(f.height - f.insets[0] - f.insets[2] - u);
        let rect = Rect::new(
            f.insets[3] + (f.width - f.insets[1] - f.insets[3] - w) / 2.0,
            f.insets[0] + (f.height - f.insets[0] - f.insets[2] - h) / 2.0,
            w,
            h,
        );
        self.push(node(key, Area::Sheet, rect, Role::None, "").fill(rect, Tone::Surface, u, Some(Tone::Line)));
        // All of it scrolls, so that nothing is lost in a small place or with large letters.
        let icon = Rect::new(1.5 * u, 1.375 * u, 1.5 * u, 1.5 * u);
        let head_r = Rect::new(3.5 * u, 1.25 * u, inner - 2.0 * u, 1.75 * u);
        self.push(
            node("title", Area::Body, head_r, Role::Heading, title)
                .icon(icon, icons::WARNING, Tone::AccentText)
                .text(head_r, title.into(), 1.25 * u, Tone::Text)
                .styled(true, Align::Start, 1),
        );
        let text_r = Rect::new(1.5 * u, head, inner, text_h);
        self.push(node("words", Area::Body, text_r, Role::Text, words.clone()).text(text_r, words, u, Tone::Text).styled(
            false,
            Align::Start,
            lines,
        ));
        let mut at = (1.5 * u, head + text_h + 1.25 * u);
        for (key, words, main, does) in buttons {
            let r = Rect::new(at.0, at.1, if beside { each } else { inner }, 2.75 * u);
            if beside {
                at.0 += each + gap
            } else {
                at.1 += r.h + gap
            }
            let n = self.pill(key, Area::Body, r, words, main, does);
            self.push(n);
        }
        SheetBox { label: title.into(), rect, body: rect, content: whole }
    }

    fn notice(&mut self) -> SheetBox {
        let words = "The visualizer fills the screen with moving light that follows the music. Flashing and fast-moving patterns can \
                     trigger seizures in people with photosensitive epilepsy, and can make others feel unwell. Flashes are held back, \
                     but that can't make it safe for everyone. If you, or anyone who might be watching, is sensitive to this, choose Not \
                     now. If you feel unwell, look away and turn it off. Calm mode is slower, softer and uses only the gentle effects.";
        // Not now comes first: a press that wasn't meant for this turns nothing on.
        self.card(
            "notice",
            "Before you turn this on",
            words.into(),
            vec![
                ("decline", "Not now", false, Command::Off),
                ("calm", "Calm mode", false, Command::Accept { calm: true }),
                ("accept", "Show it", true, Command::Accept { calm: false }),
            ],
        )
    }

    fn no_guard(&mut self) -> SheetBox {
        let words = "The graphics card draws the effects, through a guard that holds back fast flashes. This device or browser can't do \
                     that, so no effect is shown. The music isn't affected.";
        self.card("noGuard", "The visualizer can't be shown here", words.into(), vec![("off", "Close", true, Command::Off)])
    }

    // ---- sheets

    fn sheet(&mut self, sheet: Sheet) -> SheetBox {
        let u = self.u;
        let f = self.stage.frame().clone();
        let (title, widest): (&'static str, f32) = match sheet {
            Sheet::Effects => ("Effects", 56.0),
            Sheet::Settings => ("Visualizer settings", 38.0),
        };
        let clear = (f.width - f.insets[1] - f.insets[3], f.height - f.insets[0] - f.insets[2]);
        let edge = if clear.0 < 30.0 * u || clear.1 < 24.0 * u { 0.0 } else { 1.0 };
        let w = (widest * u).min(clear.0 - 2.0 * edge * u);
        let most = clear.1 - 2.0 * edge * u;
        let head = 3.75 * u;

        self.push(node("sheet", Area::Sheet, Rect::default(), Role::None, ""));
        let frame_at = self.nodes.len() - 1;
        self.push(node("title", Area::Sheet, Rect::default(), Role::Heading, title));
        self.push(node(CLOSE, Area::Sheet, Rect::default(), Role::Button, "Close").does(Command::Close));

        let content = match sheet {
            Sheet::Effects => self.effects(w),
            Sheet::Settings => self.settings(w),
        };
        let h = (head + content).min(most);
        let rect = Rect::new(f.insets[3] + (clear.0 - w) / 2.0, f.insets[0] + (clear.1 - h) / 2.0, w, h);
        let radius = edge * u;
        let title_r = Rect::new(rect.x + 1.25 * u, rect.y, w - 5.0 * u, head);
        let close_r = Rect::new(rect.x + w - 3.25 * u, rect.y + 0.5 * u, 2.75 * u, 2.75 * u);
        let n = &mut self.nodes[frame_at];
        n.rect = rect;
        n.marks = vec![Mark::Box { rect, fill: Tone::Surface, radius, line: Some(Tone::Line) }];
        let n = &mut self.nodes[frame_at + 1];
        n.rect = title_r;
        n.marks = vec![Mark::Text {
            rect: title_r,
            words: title.into(),
            size: 1.25 * u,
            bold: true,
            align: Align::Start,
            tone: Tone::Text,
            lines: 1,
        }];
        let n = &mut self.nodes[frame_at + 2];
        n.rect = close_r;
        n.radius = close_r.h / 2.0;
        n.marks = vec![Mark::Icon { rect: close_r.centred(1.5 * u), icon: icons::CLOSE, tone: Tone::Text }];
        SheetBox { label: title.into(), rect, body: Rect::new(rect.x, rect.y + head, w, h - head), content }
    }

    fn switch(&self, key: &str, y: f32, w: f32, label: Words, note: Option<Words>, setting: Setting) -> Node {
        let u = self.u;
        let on = setting.get(self.stage.session().settings()) != 0.0;
        let inner = w - 2.5 * u;
        let text_w = inner - 4.0 * u;
        let note_lines = note.as_ref().map_or(0, |n| self.lines(n, 0.875 * u, text_w, 3));
        let note_h = note_lines as f32 * 0.875 * u * 1.35;
        let h = (1.35 * u + note_h + 1.25 * u).max(2.75 * u);
        let r = Rect::new(0.5 * u, y, w - u, h);
        let top = y + (h - 1.35 * u - note_h) / 2.0;
        let pill = Rect::new(w - 1.25 * u - 2.75 * u, y + (h - 1.5 * u) / 2.0, 2.75 * u, 1.5 * u);
        let knob =
            Rect::new(if on { pill.x + pill.w - 1.3125 * u } else { pill.x + 0.1875 * u }, pill.y + 0.1875 * u, 1.125 * u, 1.125 * u);
        let mut n = node(key, Area::Body, r, Role::Switch, label.clone())
            .round(0.5 * u)
            .on(on)
            .text(Rect::new(1.25 * u, top, text_w, 1.35 * u), label, u, Tone::Text)
            .fill(pill, if on { Tone::Accent } else { Tone::Card }, 0.75 * u, Some(if on { Tone::Accent } else { Tone::TextSoft }))
            .fill(knob, if on { Tone::OnAccent } else { Tone::TextSoft }, 0.5625 * u, None)
            .does(Command::Set { setting, value: f64::from(u8::from(!on)) });
        if let Some(note) = note {
            n.value = Some(note.clone());
            n = n.text(Rect::new(1.25 * u, top + 1.35 * u, text_w, note_h), note, 0.875 * u, Tone::TextSoft).styled(
                false,
                Align::Start,
                note_lines,
            );
        }
        n
    }

    fn slider(&mut self, key: &str, y: f32, w: f32, label: &'static str, setting: Setting) -> f32 {
        let u = self.u;
        let Some((min, max, step)) = setting.range() else { return y };
        let now = setting.get(self.stage.session().settings());
        let value = Words::new("{percent}%").with("percent", now);
        let inner = w - 2.5 * u;
        let track = Rect::new(1.25 * u, y + 2.6875 * u, inner, 0.375 * u);
        let share = ((now - min) / (max - min)) as f32;
        let thumb = Rect::new(track.x + (track.w - 1.25 * u) * share, track.y - 0.4375 * u, 1.25 * u, 1.25 * u);
        let r = Rect::new(track.x, y + 1.5 * u, inner, 2.75 * u);
        let mut n = node(key, Area::Body, r, Role::Slider, label)
            .round(0.5 * u)
            .text(Rect::new(1.25 * u, y + 0.125 * u, inner - 5.0 * u, 1.35 * u), label.into(), u, Tone::Text)
            .text(Rect::new(1.25 * u + inner - 5.0 * u, y + 0.125 * u, 5.0 * u, 1.35 * u), value.clone(), u, Tone::TextSoft)
            .styled(false, Align::End, 1)
            .fill(track, Tone::Line, 0.1875 * u, None)
            .fill(Rect::new(track.x, track.y, thumb.x + 0.625 * u - track.x, track.h), Tone::Accent, 0.1875 * u, None)
            .fill(thumb, Tone::Accent, 0.625 * u, Some(Tone::Surface))
            .does(Command::Set { setting, value: now });
        n.value = Some(value);
        n.range = Some(Range { min, max, step, now });
        self.push(n);
        y + 4.75 * u
    }

    fn choice(&mut self, key: &str, y: f32, w: f32, label: &'static str, setting: Setting, choices: &[(Words, f64)]) -> f32 {
        let u = self.u;
        let now = setting.get(self.stage.session().settings());
        let right = w - 1.25 * u;
        let title = Rect::new(1.25 * u, y, w - 2.5 * u, 1.75 * u);
        self.push(node(format!("{key}/label"), Area::Body, title, Role::None, "").text(title, label.into(), u, Tone::Text));
        let (mut x, mut at) = (1.25 * u, y + 2.0 * u);
        for (words, value) in choices {
            let on = *value == now;
            let wide = (self.wide(words, 0.9375 * u, on) + 2.0 * u).max(2.75 * u).min(right - 1.25 * u);
            if x + wide > right + 0.5 && x > 1.25 * u {
                x = 1.25 * u;
                at += 3.25 * u;
            }
            let r = Rect::new(x, at, wide, 2.75 * u);
            x += wide + 0.5 * u;
            let named = Words::new("{setting}: {choice}").with("setting", label).with("choice", words.text());
            let n = node(format!("{key}/{value}"), Area::Body, r, Role::Radio, named)
                .round(1.375 * u)
                .on(on)
                .fill(r, if on { Tone::Accent } else { Tone::Card }, 1.375 * u, Some(if on { Tone::Accent } else { Tone::Line }))
                .text(r.inset(0.5 * u), words.clone(), 0.9375 * u, if on { Tone::OnAccent } else { Tone::Text })
                .styled(on, Align::Centre, 1)
                .does(Command::Set { setting, value: *value });
            self.push(n);
        }
        at + 3.75 * u
    }

    fn favourites_only(&mut self, y: f32, w: f32) -> f32 {
        let count = self.stage.session().settings().favourites.len();
        let note = match count {
            0 => "Mark favourites with the heart first.".into(),
            1 => "1 favourite".into(),
            n => Words::new("{count} favourites").with("count", n.min(MAX_FAVOURITES)),
        };
        let n = self.switch("favouritesOnly", y, w, "Only my favourites".into(), Some(note), Setting::FavouritesOnly);
        let y = y + n.rect.h;
        self.push(n);
        y
    }

    fn add_own(&mut self, y: f32, w: f32) -> f32 {
        let u = self.u;
        let mut y = y;
        let r = Rect::new(1.25 * u, y + 0.25 * u, (18.0 * u).min(w - 2.5 * u), 2.75 * u);
        let words = Words::new("Add your own effect");
        let n = node("addEffect", Area::Body, r, Role::Button, words.clone())
            .round(1.375 * u)
            .fill(r, Tone::Card, 1.375 * u, Some(Tone::Line))
            .icon(Rect::new(r.x + 0.875 * u, r.y + 0.75 * u, 1.25 * u, 1.25 * u), icons::PLUS, Tone::Text)
            .text(Rect::new(r.x + 2.5 * u, r.y, r.w - 3.25 * u, r.h), words, u, Tone::Text)
            .styled(true, Align::Start, 1)
            .does(Command::AddEffect);
        self.push(n);
        y += 3.25 * u;
        // Said where an effect is added, before someone wonders where their red went.
        let note = Words::new("Pure red is shown as raspberry red, because flashing red can trigger seizures.");
        let lines = self.lines(&note, 0.875 * u, w - 2.5 * u, 4);
        let r = Rect::new(1.25 * u, y, w - 2.5 * u, lines as f32 * 0.875 * u * 1.35);
        self.push(node("aboutRed", Area::Body, r, Role::Text, note.clone()).text(r, note, 0.875 * u, Tone::TextSoft).styled(
            false,
            Align::Start,
            lines,
        ));
        y += r.h + 0.5 * u;
        if let Some(why) = self.stage.refused() {
            let why = why.clone();
            let lines = self.lines(&why, 0.9375 * u, w - 2.5 * u, 6);
            let r = Rect::new(1.25 * u, y, w - 2.5 * u, lines as f32 * 0.9375 * u * 1.35);
            self.push(node("refused", Area::Body, r, Role::Alert, why.clone()).text(r, why, 0.9375 * u, Tone::Danger).styled(
                false,
                Align::Start,
                lines,
            ));
            y += r.h + 0.5 * u;
        }
        y + 0.5 * u
    }

    fn settings(&mut self, w: f32) -> f32 {
        let u = self.u;
        let mut y = 0.25 * u;
        let every: Vec<(Words, f64)> = CYCLE_CHOICES
            .iter()
            .map(|c| {
                let words = match c {
                    0 => "Stay on one".into(),
                    60 => "Every minute".into(),
                    c if c % 60 == 0 => Words::new("{count} minutes").with("count", c / 60),
                    c => Words::new("{count} seconds").with("count", c),
                };
                (words, f64::from(*c))
            })
            .collect();
        y = self.choice("cycleSec", y, w, "Change effect", Setting::CycleSec, &every);
        let n = self.switch("random-order", y, w, "Random order".into(), None, Setting::Random);
        y += n.rect.h;
        self.push(n);
        y = self.favourites_only(y, w) + 0.5 * u;
        y = self.slider("intensity", y, w, "How strongly it reacts", Setting::Intensity);
        y = self.slider("speed", y, w, "How fast it moves", Setting::Speed);
        y = self.slider("sensitivity", y, w, "How easily it hears the music", Setting::Sensitivity);
        let colours = [("The effect's own".into(), 0.0), ("The theme's accent".into(), 1.0)];
        y = self.choice("colour", y, w, "Colour", Setting::Colour, &colours);
        let calm = [("As the device says".into(), -1.0), ("On".into(), 1.0), ("Off".into(), 0.0)];
        y = self.choice("calm", y, w, "Calm mode", Setting::Calm, &calm);
        let scales: Vec<(Words, f64)> = SCALE_CHOICES
            .iter()
            .map(|c| (if *c == 0.0 { "Automatic".into() } else { Words::new("{percent}%").with("percent", (c * 100.0).round()) }, *c))
            .collect();
        y = self.choice("scale", y, w, "Resolution", Setting::Scale, &scales);
        for (key, label, setting) in
            [("on", "Show it when I open the full player", Setting::On), ("stats", "Show the frame rate and resolution", Setting::Stats)]
        {
            let n = self.switch(key, y, w, label.into(), None, setting);
            y += n.rect.h;
            self.push(n);
        }
        if self.stage.can().own_effects {
            y = self.add_own(y + 0.5 * u, w);
        }
        if self.stage.can().keys {
            y += 0.5 * u;
            let words = Words::new(
                "Keys: ← → or P N change the effect, R random order, S favourite, F full screen, + − how strongly it reacts, V off, Esc back.",
            );
            let lines = self.lines(&words, 0.875 * u, w - 2.5 * u, 6);
            let r = Rect::new(1.25 * u, y, w - 2.5 * u, lines as f32 * 0.875 * u * 1.35);
            self.push(node("keys", Area::Body, r, Role::Text, words.clone()).text(r, words, 0.875 * u, Tone::TextSoft).styled(
                false,
                Align::Start,
                lines,
            ));
            y += r.h;
        }
        y + 1.25 * u
    }

    fn effects(&mut self, w: f32) -> f32 {
        let u = self.u;
        let s = self.stage;
        let mut y = self.favourites_only(0.25 * u, w);
        let gap = 0.625 * u;
        let inner = w - 2.5 * u;
        let across = ((inner + gap) / (17.0 * u)).floor().clamp(1.0, 3.0);
        let cw = (inner - gap * (across - 1.0)) / across;
        let ch = 6.0 * u;
        y += 0.5 * u;
        let list: Vec<EffectMeta> = s.session().effects().to_vec();
        for (i, e) in list.iter().enumerate() {
            let (col, row) = (i % across as usize, i / across as usize);
            let r = Rect::new(1.25 * u + col as f32 * (cw + gap), y + row as f32 * (ch + gap), cw, ch);
            self.effect(e, r);
        }
        let rows = (list.len() as f32 / across).ceil();
        y += rows * (ch + gap);
        if s.can().own_effects {
            y = self.add_own(y, w);
        }
        y + 0.625 * u
    }

    fn effect(&mut self, e: &EffectMeta, r: Rect) {
        let u = self.u;
        let s = self.stage;
        let on = s.session().effect().id == e.id;
        let allowed = s.session().allowed(e);
        let liked = s.session().settings().favourites.contains(&e.id);
        let removing = s.removing() == Some(e.id.as_str());
        let side = 2.75 * u;
        let buttons = side * if e.own { 2.0 } else { 1.0 };
        let name = Words::new(e.name.clone());
        let kind: Words = match (removing, allowed, e.motion) {
            (true, ..) => "Press again to remove it".into(),
            (_, false, _) => "Too lively for calm mode".into(),
            (_, _, Motion::Gentle) => "Gentle".into(),
            (_, _, Motion::Lively) => "Lively".into(),
        };
        let (tone, soft) = if allowed { (Tone::Text, Tone::TextSoft) } else { (Tone::TextSoft, Tone::TextSoft) };
        let mut n = node(effect_key(&e.id), Area::Body, r, Role::Radio, name.clone()).round(0.75 * u).on(on).fill(
            r,
            Tone::Card,
            0.75 * u,
            Some(if on { Tone::Accent } else { Tone::Line }),
        );
        let mut x = r.x + 0.875 * u;
        if on {
            n = n.icon(Rect::new(x, r.y + 0.75 * u, 1.25 * u, 1.25 * u), icons::CHECK, Tone::AccentText);
            x += 1.625 * u;
        }
        n = n.text(Rect::new(x, r.y + 0.6875 * u, r.x + r.w - buttons - x, 1.35 * u), name, u, tone).styled(true, Align::Start, 1).text(
            Rect::new(r.x + 0.875 * u, r.y + 2.125 * u, r.w - buttons - 0.875 * u, 1.15 * u),
            kind.clone(),
            0.8125 * u,
            if removing {
                Tone::Danger
            } else if on {
                Tone::AccentText
            } else {
                soft
            },
        );
        if !e.description.is_empty() {
            let words = Words::new(e.description.clone());
            n = n.text(Rect::new(r.x + 0.875 * u, r.y + 3.375 * u, r.w - 1.75 * u, 2.2 * u), words.clone(), 0.8125 * u, soft).styled(
                false,
                Align::Start,
                2,
            );
            n.value = Some(Words::new("{kind}. {description}").with("kind", kind.text()).with("description", words.text()));
        } else {
            n.value = Some(kind);
        }
        n.disabled = !allowed;
        self.push(n.does(Command::Select { id: e.id.clone() }));

        let at = Rect::new(r.x + r.w - side, r.y, side, side);
        let mut heart =
            node(format!("favourite/{}", e.id), Area::Body, at, Role::Button, Words::new("Favourite: {name}").with("name", &e.name))
                .round(side / 2.0)
                .on(liked);
        if liked {
            heart = heart.fill(at.inset(0.375 * u), Tone::Accent, u, None);
        }
        self.push(
            heart
                .icon(at.centred(1.25 * u), icons::HEART, if liked { Tone::OnAccent } else { Tone::TextSoft })
                .does(Command::Favourite { id: Some(e.id.clone()) }),
        );
        if e.own {
            let at = Rect::new(r.x + r.w - 2.0 * side, r.y, side, side);
            self.push(
                node(format!("remove/{}", e.id), Area::Body, at, Role::Button, Words::new("Remove {name}").with("name", &e.name))
                    .round(side / 2.0)
                    .icon(at.centred(1.25 * u), icons::REMOVE, if removing { Tone::Danger } else { Tone::TextSoft })
                    .does(Command::RemoveEffect { id: e.id.clone() }),
            );
        }
    }
}

fn mirror(nodes: &mut [Node], sheet: &SheetBox, whole: f32) {
    for n in nodes {
        let width = match n.area {
            Area::Body => sheet.body.w,
            Area::Sheet => whole,
            _ => continue,
        };
        let flip = |r: &mut Rect| r.x = width - r.x - r.w;
        flip(&mut n.rect);
        for m in &mut n.marks {
            match m {
                Mark::Box { rect, .. } | Mark::Text { rect, .. } | Mark::Icon { rect, .. } => flip(rect),
            }
        }
    }
}

/// The controls as they are now.
pub fn view(stage: &Stage, measure: &Measure<'_>) -> View {
    let phase = stage.session().phase();
    let frame = stage.frame();
    let mut b = Builder { stage, measure, u: frame.unit.max(4.0), nodes: vec![] };
    let mut sheet = None;
    match phase {
        Phase::Off => {}
        // A thumbnail has no room for controls: pressing it goes where there is.
        _ if stage.session().place() == Place::Mini => {
            let r = Rect::new(0.0, 0.0, frame.width, frame.height);
            b.push(node("open", Area::Over, r, Role::Button, "Show the visualizer larger").does(Command::FullScreen));
        }
        Phase::Notice => sheet = Some(b.notice()),
        Phase::NoGuard => sheet = Some(b.no_guard()),
        _ => {
            b.top();
            b.bar();
            if let Some(open) = stage.sheet() {
                let all = Rect::new(0.0, 0.0, frame.width, frame.height);
                let dim = node("dim", Area::Sheet, all, Role::None, "").fill(all, Tone::Dim, 0.0, None);
                b.push(dim);
                sheet = Some(b.sheet(open));
            }
        }
    }
    if let (true, Some(s)) = (frame.rtl, &mut sheet) {
        mirror(&mut b.nodes, s, frame.width);
        s.rect.x = frame.width - s.rect.x - s.rect.w;
        s.body.x = frame.width - s.body.x - s.body.w;
    }
    let focus = stage.focus().filter(|k| b.nodes.iter().any(|n| n.key == *k)).map(str::to_owned);
    View { label: "Music visualizer".into(), nodes: b.nodes, sheet, controls: stage.controls(), focus }
}
