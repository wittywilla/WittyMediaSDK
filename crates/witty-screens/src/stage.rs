// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Laying a page out. This is the only place that says where things go, so every app puts them in
//! the same place.
//!
//! Each component has one function that both measures and draws: with no scene to draw into it
//! only answers its height. [`Stage::new`] measures the page's sections once; [`Stage::scene`]
//! draws those near the window, and of a long row or grid only the cards near it. Cards of a row
//! are all of one size, worked out from their style, so a row of a thousand costs what a row of
//! ten does.

use crate::catalogue::{self, card_style};
use crate::guide::{legible, mix};
use crate::live::OPEN;
use crate::normalise::{Normaliser, clock, objects, plain_text, tick_label};
use crate::scene::{
    Access, Align, Colour, Family, HINTS, HINTS_FADE, HINTS_FOOT, Paint, Piece, Rect, Rename, Scene, Scroller, Stop, TextMeasure,
    TextStyle, Theme, View, Wanted, When, Window,
};
use crate::words;
use crate::{Action, Document, Layout, Node, Props, PropsExt, profile_for};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::LazyLock;

mod carousel;
mod casing;
mod form;
mod guide;
mod parts;
pub use parts::letter_of;
mod resume;
mod shelf;
mod world;

/// The name of the weight each type role is set in, read from the catalogue once.
static TYPE_WEIGHTS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let roles = catalogue::theme()["typeRoles"].as_object();
    roles.into_iter().flatten().filter_map(|(role, v)| Some((role.as_str(), v["weight"].as_str()?))).collect()
});

/// The theme a scope's tokens make of the one it is in, by where each is.
type Scopes = RefCell<HashMap<(usize, usize), (Rc<Theme>, Rc<Theme>)>>;

/// The widest a page's content gets on a desktop.
const WIDEST: f32 = 1600.0;

/// How many lines of an overview show before its button is pressed.
const OVERVIEW_LINES: u32 = 4;
/// A page measured for a window, ready to draw at any scroll offset.
pub struct Stage<'d> {
    doc: &'d Document,
    layout: Cow<'d, Layout>,
    window: Window,
    theme: Rc<Theme>,
    /// The themes the page's scopes make, kept so each is made once.
    scopes: Scopes,
    /// Each section's top and height.
    blocks: Vec<Block>,
    /// The whole page's height.
    pub height: f32,
    /// Where the page's first line of stops is, whatever part of the page a scene covers.
    first_line: f32,
    /// How much of the window's foot the insets and the page's dock cover.
    foot: f32,
}

/// The bar at the foot of the screen, the column at its end edge when the look puts the dock at
/// the side, or the sheet it is on a phone. It doesn't scroll with the page: its places are from
/// its own top left, and [`crate::Frame::dock_at`] says where it goes.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct DockScene<'d> {
    /// It is a sheet that an "Options" button opens, not a bar.
    pub sheet: bool,
    /// It is a column at the end edge, [`side_dock_width`] wide.
    pub side: bool,
    /// How wide it is: the window's width, or the column's.
    pub width: f32,
    /// Where its keys may begin, from the side reading starts: after the menu of a module's world that is in the middle
    /// of the same band. An app that draws the keys its own way leaves out those before it.
    #[serde(skip_serializing_if = "nowhere")]
    pub keys_from: f32,
    /// What is in it.
    pub scene: Scene<'d>,
}

/// Where a section stands: how far from the page's own edge, how far down, and how high it is.
#[derive(Clone, Copy)]
struct Block {
    x: f32,
    y: f32,
    h: f32,
    /// How much less wide it is than the page: what stands beside it has that.
    cut: f32,
}

impl<'d> Stage<'d> {
    /// Measures a page for a window.
    pub fn new(doc: &'d Document, window: &Window, theme: &Theme, measure: &mut dyn TextMeasure) -> Self {
        let layout = doc.layout.as_ref().map_or_else(|| Cow::Owned(profile_for("web", "")), Cow::Borrowed);
        let theme = Rc::new(doc.theme.as_ref().map_or_else(|| theme.clone(), |t| theme.scoped(t)));
        let mut s = Self {
            doc,
            layout,
            window: window.clone(),
            theme,
            scopes: Scopes::default(),
            blocks: Vec::new(),
            height: 0.0,
            first_line: 0.0,
            foot: 0.0,
        };
        let (view, mut sketch) = (View::default(), Scene::default());
        let mut sketch = Some(&mut sketch);
        let mut pen = s.pen(&view, measure, None);
        let (x, w) = pen.content();
        let mut y = pen.page_top() + pen.page_title(x, w);
        let mut blocks = Vec::with_capacity(doc.root.children.len());
        // Whether a section came before, and where its foot is: the greeting never stands on it.
        let (mut above, mut foot) = (false, 0.0);
        // The spotlight right before a greeting that isn't shown: which block it is, and the room for buttons in it.
        let mut lit: Option<(usize, f32)> = None;
        // A title's facts, where they stand beside its header: which section they are, and where.
        let mut beside: Option<(usize, Block)> = None;
        for (at, n) in doc.root.children.iter().enumerate() {
            if at == 0
                && let Some((facts, side)) = pen.facts_beside(w)
            {
                let cut = side + if pen.tv() { 48.0 } else { pen.space("l") };
                pen.out = sketch.take();
                let h = pen.node(n, None, Rect::new(x, y, w - cut, 0.0));
                // They begin where the title does.
                let title = pen.out.take().and_then(|o| o.access.iter().find(|a| a.part == "heading").map(|a| a.rect.y));
                let top = title.unwrap_or(y + h * 0.4);
                let high = pen.node(&doc.root.children[facts], None, Rect::new(x + w - side, top, side, 0.0));
                // A long list stands under the header, as wide as the page: what comes next isn't to wait for it.
                if high > 0.0 && top + high <= y + h + window.height * 0.25 {
                    blocks.push(Block { x: 0.0, y, h, cut });
                    beside = Some((facts, Block { x: w - side, y: top, h: high, cut: 0.0 }));
                    (foot, above) = ((y + h).max(top + high), true);
                    y = foot + pen.section_gap();
                    continue;
                }
            }
            if let Some((_, block)) = beside.take_if(|(facts, _)| *facts == at) {
                blocks.push(block);
                continue;
            }
            let h = if n.component == "Dock" { 0.0 } else { pen.node(n, None, Rect::new(x, y, w, 0.0)) };
            let line = pen.greeting_line(n);
            if line && h > 0.0 && !pen.unsaid() {
                // It stands in the space over the first row, and takes more only when it is higher than that.
                let step = pen.space(if pen.tv() { "xs" } else { "s" });
                let at = if above { (y - step - h).max(foot) } else { y };
                blocks.push(Block { x: 0.0, y: at, h, cut: 0.0 });
                (foot, above, lit) = (at + h, true, None);
                y = y.max(foot + step);
                continue;
            }
            // Where the greeting isn't shown its buttons are at the end of the spotlight's own.
            if let Some((i, room)) = lit.take_if(|_| h > 0.0 && line) {
                let (hero, wide): (&Block, f32) = (&blocks[i], pen.hero_buttons(&doc.root.children[i]));
                // What the app draws stands in from the spotlight's edges by the page's margin.
                let (own, margin) = (pen.greeting_buttons(n), pen.l.safe_area.left as f32);
                let line = hero.y + hero.h - pen.space("s") - h;
                // Where the line has no room for it, it is at the end of the one over it, beside the words.
                let (x, y) =
                    if margin + wide + own <= room { (margin + wide, line) } else { (w - margin - own, line - h - pen.space("s")) };
                blocks.push(Block { x, y, h, cut: 0.0 });
                continue;
            }
            if n.component == "Hero" && n.props.text("style") != "continue" && pen.unsaid() {
                // Its dots are a press wide each, with the button that holds them still.
                let dots = n.children.len() as f32 * 50.0 + 54.0;
                lit = Some((blocks.len(), w - pen.l.safe_area.left as f32 - dots - pen.space("s")));
            } else if h > 0.0 {
                lit = None;
            }
            blocks.push(Block { x: 0.0, y, h, cut: 0.0 });
            if h > 0.0 {
                foot = y + h;
                above = true;
                y = foot + if lit.is_some() { pen.space("xs") } else { pen.section_gap() };
            }
        }
        let bar = pen.bar_high();
        pen.node = &doc.root;
        let foot = pen.insets()[2] + bar;
        // A dock at the side covers nothing at the foot.
        let covered = if pen.dock_side() && doc.dock_has_buttons() { foot - bar } else { foot };
        (s.blocks, s.height, s.foot) = (blocks, y + foot, covered);
        s.first_line = s.first_line(measure);
        s
    }

    /// Where the page is to be scrolled to when it was at `page` in what it was before, so that what was at the top of the
    /// window still is: sections above it may have come in and be higher or lower than the room that was kept for them.
    pub fn held(&self, before: &[(String, f32, f32)], page: f32) -> f32 {
        if page <= 0.0 {
            return page;
        }
        let mut seen = before.iter().filter(|(_, y, h)| *h > 0.0 && y + h > page);
        let now = |id: &str| self.sections().find(|(own, _, h)| own == id && *h > 0.0).map(|(_, y, _)| y);
        seen.find_map(|(id, y, _)| now(id).map(|now| page + now - y)).unwrap_or(page).max(0.0)
    }

    /// The page's sections: what each is called, how far down it starts and how high it is.
    pub fn sections(&self) -> impl Iterator<Item = (String, f32, f32)> + '_ {
        self.doc.root.children.iter().zip(&self.blocks).map(|(n, b)| (n.id.clone(), b.y, b.h))
    }

    /// The top of the first stops, found by drawing sections from the top until one has some:
    /// usually the first or second.
    fn first_line(&self, measure: &mut dyn TextMeasure) -> f32 {
        for (n, Block { x: aside, y, h, cut }) in self.doc.root.children.iter().zip(&self.blocks) {
            if *h <= 0.0 {
                continue;
            }
            let view = View { page: *y, ..View::default() };
            let mut out = Scene::default();
            let mut pen = self.pen(&view, measure, Some(&mut out));
            let (x, w) = pen.content();
            pen.node(n, Some(&self.doc.root), Rect::new(x + aside, *y, w - aside - cut, 0.0));
            if let Some(top) = out.stops.iter().map(|s| s.rect.y).reduce(f32::min) {
                return top;
            }
        }
        0.0
    }

    fn pen<'a>(&'a self, view: &'a View, measure: &'a mut dyn TextMeasure, out: Option<&'a mut Scene<'d>>) -> Pen<'a, 'd> {
        Pen {
            doc: self.doc,
            l: &self.layout,
            window: &self.window,
            theme: self.theme.clone(),
            scopes: &self.scopes,
            view,
            measure,
            out,
            node: &self.doc.root,
            part: "",
            scroller: None,
            inside: None,
            steady: None,
        }
    }

    /// Draws what is near the window, at these offsets.
    pub fn scene(&self, view: &View, measure: &mut dyn TextMeasure) -> Scene<'d> {
        let spare = self.window.height / 2.0;
        let covers = [(view.page - spare).max(0.0), view.page + spare];
        let mut out = Scene {
            height: self.height,
            covers,
            first_line: self.first_line,
            foot: self.foot,
            still: self.window.reduce_motion,
            ..Scene::default()
        };
        let mut pen = self.pen(view, measure, Some(&mut out));
        let (x, w) = pen.content();
        pen.page(Rect::new(0.0, 0.0, self.window.width, self.height), x, w);
        for (n, Block { x: aside, y, h, cut }) in self.doc.root.children.iter().zip(&self.blocks) {
            if *h > 0.0 && pen.near(*y, *h) {
                pen.node(n, Some(&self.doc.root), Rect::new(x + aside, *y, w - aside - cut, 0.0));
            } else if *h <= 0.0 && pen.near(*y, 0.0) {
                // One with nothing in it now is still asked for again: something may come.
                pen.refreshes(n);
            }
        }
        out
    }

    /// Draws the page's dock, when it has one.
    pub fn dock(&self, view: &View, measure: &mut dyn TextMeasure) -> Option<DockScene<'d>> {
        let n = self.doc.dock()?;
        let (sheet, side) = {
            let pen = self.pen(view, measure, None);
            let sheet = !pen.dock_bar();
            (sheet, !sheet && pen.dock_side() && self.doc.dock_has_buttons())
        };
        // A column is drawn in a window of its own width, so it mirrors within itself.
        let narrow = Window { width: side_dock_width(&self.layout), ..self.window.clone() };
        let mut scene = Scene::default();
        let mut pen = Pen { window: if side { &narrow } else { &self.window }, ..self.pen(view, measure, Some(&mut scene)) };
        // Over a page with a ground of its own, it is in that page's colours.
        if let Some(own) = crate::guide::page_look(self.doc, &pen.theme) {
            pen.theme = Rc::new(own);
        }
        let (width, h) = pen.dock(n, sheet, side);
        let keys_from = pen.band().filter(|_| !sheet && !self.doc.dock_has_buttons()).map_or(0.0, |[_, from]| from);
        (scene.height, scene.covers) = (h, [0.0, 0.0]);
        Some(DockScene { sheet, side, width, keys_from, scene })
    }
}

fn nowhere(from: &f32) -> bool {
    *from <= 0.0
}

/// How wide a dock at the side is: three times a bar's height, so its buttons have room for words.
pub fn side_dock_width(l: &Layout) -> f32 {
    (l.dock.height as f32 * 3.0).round()
}

/// Whether a node puts what is in it side by side.
fn across(n: &Node) -> bool {
    n.component == "Stack" && n.props.text("direction") == "row"
}

/// The most lines of words that are never cut: what a form says, and its buttons.
const LINES: u32 = 40;

/// How many lines of each kind of words stand under the cards of a section.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Room {
    title: u32,
    subtitle: u32,
    synopsis: u32,
    now: u32,
    next: u32,
    remaining: u32,
}

/// How a button looks.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    Primary,
    Secondary,
    Ghost,
    /// One of several, and the one chosen.
    Chosen,
    /// Over a picture.
    OnImage,
    /// One of a row of round-ended links, such as the libraries.
    Chip,
    /// Beside the main one on a panel: only a quiet line around its words.
    Lined,
}

/// One button to draw.
struct Press<'d> {
    part: &'d str,
    label: Cow<'d, str>,
    icon: &'d str,
    style: Style,
    action: Option<Cow<'d, Action>>,
}

/// Draws one node at a time, or only measures when `out` is `None`.
struct Pen<'a, 'd> {
    doc: &'d Document,
    l: &'a Layout,
    window: &'a Window,
    theme: Rc<Theme>,
    scopes: &'a Scopes,
    view: &'a View,
    measure: &'a mut dyn TextMeasure,
    out: Option<&'a mut Scene<'d>>,
    /// The node being drawn.
    node: &'d Node,
    /// The part of it being drawn.
    part: &'d str,
    /// The scroller being drawn into.
    scroller: Option<usize>,
    /// The entry of the accessibility tree that holds what is drawn now.
    inside: Option<usize>,
    /// What is drawn now is a picture in this box: it is where it is in it, whichever way the language is read.
    steady: Option<Rect>,
}

fn text_of<'d>(p: &'d Props, key: &str) -> Cow<'d, str> {
    Cow::Borrowed(p.text(key))
}

fn action_of<'d>(p: &'d Props) -> Option<Cow<'d, Action>> {
    action_in(p, "action")
}

/// Words joined by spaces, the empty ones left out: "40 kbps".
fn join_words(words: &[&str]) -> String {
    words.iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

/// Whether a picture property has an address to draw: a logo with none is left out, and the title's
/// words stand in its place.
fn has_picture(p: &Props, key: &str) -> bool {
    p.object(key).is_some_and(|m| !m.text("url").is_empty())
}

fn action_in<'d>(p: &'d Props, key: &str) -> Option<Cow<'d, Action>> {
    Action::deserialize(p.get(key)?).ok().map(Cow::Owned)
}

/// Whether these are the last of a section's items, after which more are asked for.
/// Cast and crew with more people than this have a box to find one of them.
const FIND_FROM: i64 = 24;
const FIND_PEOPLE: &str = "Find in the cast and crew";
const FIND_CLEAR: &str = "find.clear";

/// Whether a person's name, or their part or job, holds every word typed, in any order and either case.
fn person_found(name: &str, part: &str, query: &str) -> bool {
    let hay = format!("{name} {part}").to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| hay.contains(word))
}

fn last_of(n: &Node, some: &[Node]) -> bool {
    some.is_empty() || n.children.last().zip(some.last()).is_some_and(|(a, b)| std::ptr::eq(a, b))
}

impl<'d> Pen<'_, 'd> {
    // What the device is.

    fn tv(&self) -> bool {
        self.l.form_factor == "tv"
    }

    fn compact(&self) -> bool {
        !self.tv() && self.window.width < 600.0
    }

    fn touch(&self) -> bool {
        matches!(self.l.form_factor.as_str(), "phone" | "tablet" | "headset")
    }

    fn space(&self, step: &str) -> f32 {
        self.l.space(step) as f32
    }

    fn section_gap(&self) -> f32 {
        let least = if self.tv() {
            return (self.space("l") * 0.8).round();
        } else if self.compact() {
            32.0
        } else {
            40.0
        };
        self.space("l").max(least)
    }

    fn gap(&self) -> f32 {
        if self.compact() { self.space("s") + self.space("xs") } else { self.space("m") }
    }

    /// The insets as the page is laid out, before it is turned: top, end, bottom, start.
    fn insets(&self) -> [f32; 4] {
        let s = &self.l.safe_area;
        let own = [s.top, s.right, s.bottom, s.left].map(|v| v as f32);
        let [t, r, b, l] = std::array::from_fn(|i| own[i].max(self.window.insets[i]));
        if self.window.right_to_left { [t, l, b, r] } else { [t, r, b, l] }
    }

    /// The left edge and the width of the page's sections.
    fn content(&self) -> (f32, f32) {
        let [_, right, _, left] = self.insets();
        let margin = if self.l.safe_area.left > 0 { 0.0 } else { self.space("m") };
        let w = (self.window.width - left - right - 2.0 * margin).max(1.0);
        (left + margin, if self.tv() { w } else { w.min(WIDEST) })
    }

    fn page_top(&self) -> f32 {
        // A picture at the head of a page reaches the window's edge.
        if self.doc.root.children.first().is_some_and(|n| self.bleeds(n)) { 0.0 } else { self.insets()[0] + self.space("m") }
    }

    fn bleeds(&self, n: &Node) -> bool {
        matches!(n.component.as_str(), "Hero" | "DetailHeader") && n.props.text("style") != "continue"
    }

    fn dock_bar(&self) -> bool {
        self.l.dock.placement == "bottom" && self.doc.dock().is_some()
    }

    /// How much of the window's foot the page's dock covers, with what fades out above it.
    fn bar_high(&mut self) -> f32 {
        let doc = self.doc;
        let Some(n) = doc.dock().filter(|_| self.dock_bar()) else { return 0.0 };
        let buttons = doc.dock_has_buttons();
        if self.in_world() && !buttons {
            // The frame of a world has counted a page's keys already.
            0.0
        } else if self.dock_side() && buttons {
            self.l.dock.height as f32
        } else {
            let (out, node, inside) = (self.out.take(), self.node, self.inside);
            let high = self.dock(n, false, false).1 + self.dock_fade();
            (self.out, self.node, self.inside) = (out, node, inside);
            high
        }
    }

    /// How far above its dock a television's page fades out. A guide rests with whole rows there, and needs little.
    fn dock_fade(&self) -> f32 {
        if !self.tv() || self.in_world() {
            0.0
        } else if crate::guide::leading_guide(self.doc).is_some() {
            self.space("xs")
        } else {
            HINTS_FADE
        }
    }

    /// Whether a dock that is always in sight has a button that opens this control of a section's: it is drawn there then,
    /// and not a second time by the section.
    fn docked(&self, control: &str, target: &str) -> bool {
        let opens = |a: &Action| {
            let on = a.params.text("target");
            a.op == "control.open" && a.params.text("control") == control && (on.is_empty() || on == target)
        };
        self.dock_bar() && self.doc.dock().is_some_and(|d| d.children.iter().filter_map(|c| c.action.as_deref()).any(opens))
    }

    /// How many there are of what a dock's filter bar is for, when every control of the bar is in the dock: it is said
    /// there too then, beside them.
    fn docked_count(&self, bar: &'d Node) -> Option<&'d str> {
        let p = &bar.props;
        let target = p.text("target");
        let (sort, fields) = (p.contains_key("sort"), !p.array("fields").is_empty());
        let there = (!sort || self.docked("sort", target)) && (!fields || self.docked("filter", target));
        ((sort || fields) && there && !self.dock_side()).then(|| p.text("countText"))
    }

    /// The look puts the dock at the side.
    fn dock_side(&self) -> bool {
        self.l.shell.as_ref().and_then(|s| s.placements.get("dock")).is_some_and(|p| p.position == "side")
    }

    /// A greeting is as large as the names of the rows under it.
    fn greeting_style(&self) -> TextStyle {
        let mut style = self.style_at("heading", self.style("title").size);
        // With large letters a phone's greeting stops short of a hero's title.
        if self.compact() && style.size > 32.0 {
            (style.size, style.line) = (32.0, 40.0);
        }
        style
    }

    /// How wide a greeting's words are on one line.
    fn greeting_width(&mut self, n: &Node) -> f32 {
        let style = self.greeting_style();
        self.measure.measure(&text_of(&n.props, "text"), &style, f32::INFINITY, 1).width.ceil()
    }

    /// Whether this is Home's greeting: one soft line over the first row, not a title that takes room of its own.
    fn greets(&self, n: &Node) -> bool {
        let own = |c: &Node| std::ptr::eq(c, n);
        self.doc.page.kind == "home"
            && n.component == "Text"
            && n.props.text("role") == "pageTitle"
            && self.doc.root.children.iter().any(|c| own(c) || (across(c) && c.children.iter().any(own)))
    }

    /// Whether this section is Home's greeting, alone or in one line with buttons.
    fn greeting_line(&self, n: &Node) -> bool {
        self.greets(n) || (across(n) && n.children.iter().any(|c| self.greets(c)))
    }

    /// How wide the buttons in the greeting's line are together.
    fn greeting_buttons(&mut self, n: &'d Node) -> f32 {
        let gap = self.space(n.props.text_or("gap", "m"));
        let buttons = n.children.iter().filter(|c| !c.hidden && !self.greets(c)).collect::<Vec<_>>();
        let wide = buttons.iter().map(|c| self.natural(c, f32::INFINITY) + gap).sum::<f32>();
        (wide - gap).max(0.0)
    }

    /// The section with a title's facts and how wide they are, where a page this wide has them beside its header.
    fn facts_beside(&self, w: f32) -> Option<(usize, f32)> {
        let sections = &self.doc.root.children;
        let fits = self.window.width >= 1200.0 * self.window.text_scale.max(1.0);
        if !fits || self.doc.page.kind != "detail" || sections.first()?.component != "DetailHeader" {
            return None;
        }
        let facts = |n: &Node| n.component == "Table" && n.props.text("look") == "facts" && !n.hidden && !n.children.is_empty();
        let side = if self.tv() { 480.0 * self.window.text_scale.max(1.0) } else { (w * 0.28).clamp(320.0, 420.0) };
        Some((sections.iter().position(facts)?, side))
    }

    /// Whether Home does without its greeting and its story: on a television, where the first row needs the room.
    fn unsaid(&self) -> bool {
        self.tv() && self.window.width > 700.0 && self.doc.page.kind == "home"
    }

    /// Whether Home on a television has large letters: then its cards say their titles alone.
    fn large_home(&self) -> bool {
        self.unsaid() && self.window.text_scale > 1.3
    }

    fn low(&self) -> bool {
        self.window.height < 1200.0
    }

    /// How far the buttons of a spotlight's slides reach on one line, with the space after them.
    fn hero_buttons(&mut self, n: &'d Node) -> f32 {
        let gap = self.space("s");
        let mut most = 0.0f32;
        for slide in &n.children {
            let list = self.actions(&slide.props, true);
            most = most.max(list.iter().map(|b| self.button_width(b) + gap).sum());
        }
        most
    }

    /// Whether something this far down the page is near enough to the window to draw.
    fn near(&self, y: f32, h: f32) -> bool {
        let spare = self.window.height;
        y < self.view.page + self.window.height + spare && y + h > self.view.page - spare
    }

    fn role(&self, role: &str) -> Colour {
        // More contrast: what is usually quieter is as strong as the text.
        let role = match role {
            "secondaryText" | "hintText" if self.window.high_contrast => "text",
            _ => role,
        };
        debug_assert!(self.theme.has_role(&self.node.component, role), "the catalogue gives {} no colour for {role}", self.node.component);
        self.theme.role(&self.node.component, role)
    }

    fn style(&self, role: &str) -> TextStyle {
        let size = self.l.text.get(if role == "button" { "body" } else { role }).copied().unwrap_or(16);
        let size = size as f32 * self.window.text_scale;
        // The titles under Home's cards are one line there, and the whole first row is seen.
        self.style_at(role, if role == "title" && self.large_home() { size.min(44.0) } else { size })
    }

    /// A role's style in another size.
    fn style_at(&self, role: &str, size: f32) -> TextStyle {
        // A button's words are the text's, a step heavier.
        let (button, role) = if role == "button" { (true, "body") } else { (false, role) };
        let heading = matches!(role, "display" | "heading" | "pageTitle");
        let weight = TYPE_WEIGHTS.get(role).copied().unwrap_or("body");
        TextStyle {
            size,
            line: (size * if heading { 1.2 } else { 1.35 }).round(),
            weight: self
                .theme
                .weights
                .get(weight)
                .copied()
                .unwrap_or(400)
                .max(if button { 600 } else { 0 })
                .saturating_add(if self.window.bold_text { 200 } else { 0 })
                .min(900),
            family: self.theme.family(heading),
            italic: false,
        }
    }

    // Putting things in the scene.

    fn drawing(&self) -> bool {
        self.out.is_some()
    }

    /// The same place as it is for a language read from the right.
    fn turned(&self, r: Rect) -> Rect {
        if !self.window.right_to_left {
            return r;
        }
        let mirrored = |r: Rect| self.window.width - r.x - r.w;
        Rect { x: self.steady.map_or_else(|| mirrored(r), |all| mirrored(all) + r.x - all.x), ..r }
    }

    fn put(&mut self, rect: Rect, when: When, paint: Paint<'d>) {
        let (rect, node, part, scroller) = (self.turned(rect), self.node.id.as_str(), self.part, self.scroller);
        if let Some(out) = &mut self.out {
            out.pieces.push(Piece { node, part, rect, scroller, when, paint });
        }
    }

    fn fill(&mut self, rect: Rect, fill: Colour, corner: f32) {
        self.put(rect, When::Always, Paint::Box { fill, line: Colour::default(), thick: 0.0, corner });
    }

    fn line(&mut self, rect: Rect, line: Colour, corner: f32) {
        self.put(rect, When::Always, Paint::Box { fill: Colour::default(), line, thick: 1.0, corner });
    }

    fn icon(&mut self, name: &'d str, rect: Rect, role: &str) {
        if !name.is_empty() {
            let colour = self.role(role);
            self.put(rect, When::Always, Paint::Icon { name, colour });
        }
    }

    /// Writes a text at the top of `r`, at most `lines` lines of it, and answers its height.
    fn text(&mut self, text: impl Into<Cow<'d, str>>, role: &str, colour: &str, r: Rect, lines: u32, align: Align) -> f32 {
        let style = self.style(role);
        self.styled(text.into(), style, colour, r, lines, align)
    }

    /// Writes a title as [`Pen::text`] writes a text, and never breaks a word of it.
    fn title(&mut self, text: impl Into<Cow<'d, str>>, role: &str, colour: &str, r: Rect, lines: u32, align: Align) -> f32 {
        let (text, style) = self.unbroken(text.into(), role, r.w, lines);
        self.styled(text, style, colour, r, lines, align)
    }

    /// A title and the style it is set in for its words to be whole on lines this wide: the role's own size, or the
    /// largest of the device's smaller ones that every word fits in. One too long for the smallest ends the title in
    /// an ellipsis. A title that would end in one with a word parted at its hyphen is set smaller too, if that helps.
    fn unbroken(&mut self, text: Cow<'d, str>, role: &str, w: f32, lines: u32) -> (Cow<'d, str>, TextStyle) {
        let own = self.style(role);
        if text.is_empty() || self.measure.measure(&text, &own, f32::INFINITY, 1).width <= w {
            return (text, own);
        }
        let mut sizes: Vec<i64> = self.l.text.values().copied().collect();
        sizes.sort_unstable();
        let smaller = sizes.into_iter().rev().map(|size| size as f32 * self.window.text_scale).filter(|size| *size < own.size);
        let (mut style, mut whole) = (own, None);
        for size in std::iter::once(own.size).chain(smaller) {
            style = self.style_at(role, size);
            if words(&text).all(|(_, word)| self.measure.measure(word, &style, f32::INFINITY, 1).width <= w) {
                if !self.parted(&text, &style, w, lines) {
                    return (text, style);
                }
                whole.get_or_insert(style);
            }
        }
        match whole {
            Some(style) => (text, style),
            None => (self.ended(text, &style, w), style),
        }
    }

    /// A heading and the style and lines that show it whole in this width: its own size, or the next smaller one where
    /// that takes fewer lines. With more than `most` lines it is smaller still, down to the text's size, and then it has
    /// up to three times as many. Only what doesn't fit even so ends in an ellipsis.
    fn fitted(&mut self, text: Cow<'d, str>, role: &str, w: f32, most: u32) -> (Cow<'d, str>, TextStyle, u32) {
        let own = self.style(role);
        let one = self.lines(&text, &own, f32::INFINITY).max(1);
        if self.widest_in(&text, &own) <= w && self.lines(&text, &own, w) <= one {
            return (text, own, one);
        }
        let least = self.style("body").size;
        let mut sizes: Vec<f32> = self.l.text.values().map(|size| *size as f32 * self.window.text_scale).collect();
        sizes.retain(|size| *size < own.size && *size >= least);
        sizes.sort_unstable_by(|a, b| b.total_cmp(a));
        sizes.dedup();
        let mut fits: Option<(usize, TextStyle, u32)> = None;
        for (at, size) in std::iter::once(own.size).chain(sizes).enumerate() {
            let style = self.style_at(role, size);
            if self.widest_in(&text, &style) > w {
                continue;
            }
            let lines = self.lines(&text, &style, w);
            match fits {
                Some((0, _, first)) if first <= most => {
                    if lines < first {
                        fits = Some((at, style, lines));
                    }
                    break;
                }
                _ => fits = Some((at, style, lines)),
            }
            if at > 0 && lines <= most {
                break;
            }
        }
        let more = most.saturating_mul(3);
        match fits {
            Some((_, style, lines)) => (text, style, lines.min(more)),
            None => {
                let (text, style) = self.unbroken(text, role, w, more);
                let lines = self.lines(&text, &style, w).clamp(1, more);
                (text, style, lines)
            }
        }
    }

    /// Whether a text has more than these lines, and one of those that are seen ends at a hyphen inside a word.
    fn parted(&mut self, text: &str, style: &TextStyle, w: f32, lines: u32) -> bool {
        let mut high = |text: &str| self.measure.measure(text, style, w, lines + 1).lines;
        let ends = |(from, word): (usize, &str)| from + word.len();
        high(text) > lines
            && words(text).zip(words(text).skip(1)).any(|(part, next)| {
                let end = ends(part);
                end == next.0 && text[..end].ends_with(DASHES) && {
                    let line = high(&text[..end]);
                    line <= lines && high(&text[..ends(next)]) > line
                }
            })
    }

    /// A text up to its first word that is wider than `w`, of which as much is left as fits with an ellipsis.
    fn ended(&mut self, text: Cow<'d, str>, style: &TextStyle, w: f32) -> Cow<'d, str> {
        let mut wide = |word: &str| self.measure.measure(word, style, f32::INFINITY, 1).width;
        let Some((from, word)) = words(&text).find(|(_, word)| wide(word) > w) else { return text };
        let cuts: Vec<usize> = word.char_indices().map(|(at, _)| at).collect();
        let fits = cuts.partition_point(|cut| wide(&format!("{}…", &word[..*cut])) <= w);
        Cow::Owned(format!("{}{}…", &text[..from], &word[..cuts[fits.saturating_sub(1)]]))
    }

    fn styled(&mut self, text: Cow<'d, str>, style: TextStyle, colour: &str, r: Rect, lines: u32, align: Align) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let colour = self.role(colour);
        let size = if lines == 1 { 1 } else { self.measure.measure(&text, &style, r.w, lines).lines };
        let h = style.line * size as f32;
        self.put(Rect { h, ..r }, When::Always, Paint::Text { text, style, colour, lines, align });
        h
    }

    fn wide(&mut self, text: &str, role: &str) -> f32 {
        let style = self.style(role);
        self.measure.measure(text, &style, f32::INFINITY, 1).width.ceil()
    }

    /// A picture from a property that holds one.
    fn picture(&mut self, p: &'d Props, key: &str, rect: Rect, corner: f32, fill: bool) -> bool {
        let Some(url) = p.object(key).map(|m| m.text("url")).filter(|u| !u.is_empty()) else { return false };
        let before = if fill { self.role("surface") } else { Colour::default() };
        self.put(rect, When::Always, Paint::Picture { url, fill, corner, before, tint: None, whole: false });
        true
    }

    /// A card's picture fills the card, but a wide card shows an upright or a square one whole, on the card's ground.
    fn card_picture(&mut self, p: &'d Props, rect: Rect, corner: f32) -> bool {
        let Some(url) = p.object("image").map(|m| m.text("url")).filter(|u| !u.is_empty()) else { return false };
        let (before, whole) = (self.role("surface"), rect.w >= rect.h * 1.2);
        self.put(rect, When::Always, Paint::Picture { url, fill: true, corner, before, tint: None, whole });
        true
    }

    /// Something that can be selected: where it is, its focus ring and what it does.
    fn stop(&mut self, part: &'d str, rect: Rect, corner: f32, action: Option<Cow<'d, Action>>) {
        if !self.drawing() {
            return;
        }
        let (thick, off) = self.theme.focus_ring(self.tv(), self.window);
        let ring = Paint::Box { fill: Colour::default(), line: self.role("focus"), thick, corner: corner + thick + off };
        let before = std::mem::replace(&mut self.part, part);
        self.put(rect.inset(-thick - off), When::Focused, ring);
        self.part = before;
        let (rect, scroller, n) = (self.turned(rect), self.scroller, self.node);
        if let Some(out) = &mut self.out {
            out.stops.push(Stop { node: &n.id, part, rect, scroller, focus: n.focus.as_ref(), action });
        }
    }

    /// The tints over a row or a button while it is hovered or pressed.
    fn tints(&mut self, rect: Rect, corner: f32) {
        for (role, when) in [("hover", When::Hovered), ("pressed", When::Pressed)] {
            let fill = self.role(role);
            if fill != Colour::default() {
                self.put(rect, when, Paint::Box { fill, line: Colour::default(), thick: 0.0, corner });
            }
        }
    }

    fn say(
        &mut self,
        part: &'d str,
        role: &str,
        label: &str,
        rect: Rect,
        place: Option<[usize; 2]>,
        progress: Option<i64>,
    ) -> Option<usize> {
        let (rect, node, scroller, parent) = (self.turned(rect), self.node.id.as_str(), self.scroller, self.inside);
        let out = self.out.as_mut()?;
        out.access.push(Access {
            node,
            part,
            rect,
            scroller,
            parent,
            role: role.into(),
            label: label.into(),
            place,
            progress,
            selected: false,
            expanded: None,
            checked: None,
            mixed: false,
            disabled: false,
            input: "",
            secret: false,
            reveal: false,
            multiline: false,
            range: None,
        });
        Some(out.access.len() - 1)
    }

    fn want(&mut self, p: &'d Props) {
        let url = p.object("more").map_or("", |m| m.text("url"));
        let node = self.node.id.as_str();
        if let Some(out) = self.out.as_mut().filter(|_| !url.is_empty()) {
            out.wanted.push(Wanted { node, url });
        }
    }

    // Buttons.

    fn button_height(&self) -> f32 {
        let least = if self.tv() {
            66.0
        } else if self.touch() {
            44.0
        } else {
            40.0
        };
        (self.style("body").line + 14.0).max(least).max(self.window.min_target)
    }

    /// The least a thing that is pressed measures with this much around it, where the app sets one.
    fn least_with(&self, around: f32) -> f32 {
        if self.window.min_target > 0.0 { self.window.min_target + around } else { 0.0 }
    }

    /// The room beside a button's words.
    fn button_side(&self) -> f32 {
        (self.button_height() * if self.tv() { 0.485 } else { 0.4 }).round()
    }

    fn button_width(&mut self, b: &Press<'d>) -> f32 {
        self.button_words(b).max(self.window.min_target)
    }

    /// How wide a button's icon and words are, with the room beside them.
    fn button_words(&mut self, b: &Press<'d>) -> f32 {
        let (h, text) = (self.button_height(), self.wide(&b.label, "button"));
        let icon = if b.icon.is_empty() { 0.0 } else { self.style("body").line + h * 0.2 };
        (text + icon).ceil() + 2.0 * self.button_side()
    }

    /// How high a button this wide is: higher than others with more words than a line holds.
    fn button_high(&mut self, b: &Press<'d>, w: f32) -> f32 {
        let h = self.button_height();
        if self.button_width(b) > w { h.max(self.button_lines(b, w) as f32 * self.style("body").line + 14.0) } else { h }
    }

    /// On how many lines a button this wide has its words.
    fn button_lines(&mut self, b: &Press<'d>, w: f32) -> u32 {
        let icon = if b.icon.is_empty() { 0.0 } else { self.style("body").line + self.button_height() * 0.2 };
        let (style, room) = (self.style("button"), (w - 2.0 * self.button_side() - icon).max(1.0));
        self.measure.measure(&b.label, &style, room, LINES).lines.max(1)
    }

    fn button(&mut self, b: Press<'d>, r: Rect) {
        if !self.drawing() {
            return;
        }
        self.part = b.part;
        let corner = if b.style == Style::Chip { r.h / 2.0 } else { self.theme.corner("button").min(r.h / 2.0) };
        let (fill, line, ink) = match b.style {
            Style::Chip => (Colour::default(), self.role("outline"), "text"),
            Style::Primary => (self.role("accent"), Colour::default(), "onAccent"),
            Style::Secondary => (Colour::default(), self.role("outline"), "text"),
            Style::Ghost => (Colour::default(), Colour::default(), "text"),
            Style::Lined => (Colour::default(), Colour(self.role("hintText").0 & !255 | 150), "text"),
            Style::Chosen => (self.role("selected"), self.role("selectedBorder"), "selectedText"),
            Style::OnImage => (self.role("scrim"), self.role("outline"), "onImage"),
        };
        self.put(r, When::Always, Paint::Box { fill, line, thick: if line == Colour::default() { 0.0 } else { 1.0 }, corner });
        if b.style == Style::Primary {
            for when in [When::Hovered, When::Pressed] {
                let fill = self.role("accentHover");
                self.put(r, when, Paint::Box { fill, line: Colour::default(), thick: 0.0, corner });
            }
        } else {
            self.tints(r, corner);
        }
        let line = self.style("body").line;
        let lines = if r.h > self.button_height() + 0.5 { self.button_lines(&b, r.w) } else { 1 };
        // In a button wider than it needs, the icon and the words are in its middle together.
        let spare = if b.icon.is_empty() { 0.0 } else { (r.w - self.button_words(&b)) / 2.0 };
        let side = self.button_side() + if spare > 1.0 { spare } else { 0.0 };
        let mut inner = Rect::new(r.x + side, r.y + (r.h - line) / 2.0, (r.w - 2.0 * side).max(0.0), line);
        if !b.icon.is_empty() {
            self.icon(b.icon, Rect { w: line, ..inner }, ink);
            let by = line + if lines > 1 { self.button_height() } else { r.h } * 0.2;
            (inner.x, inner.w) = (inner.x + by, (inner.w - by).max(0.0));
        }
        let align = if b.icon.is_empty() { Align::Centre } else { Align::Start };
        if !b.part.is_empty()
            && let Some(i) = self.say(b.part, "button", &b.label, r, None, None)
            && let Some(o) = self.out.as_mut()
        {
            o.access[i].selected = b.style == Style::Chosen;
        }
        inner.y -= line * (lines - 1) as f32 / 2.0;
        self.text(b.label, "button", ink, inner, lines, align);
        self.stop(b.part, r, corner, b.action);
        self.part = "";
    }

    /// Buttons from left to right, onto further lines when they don't fit.
    fn buttons(&mut self, list: Vec<Press<'d>>, r: Rect) -> f32 {
        if list.is_empty() {
            return 0.0;
        }
        let (h, gap) = (self.button_height(), self.space("s"));
        let (mut x, mut y) = (r.x, r.y);
        for b in list {
            let needs = self.button_width(&b);
            let w = needs.min(r.w);
            if x > r.x && x + w > r.x + r.w {
                (x, y) = (r.x, y + h + gap);
            }
            // One with more words than a line holds is as high as they need, on a line of its own.
            let own = self.button_high(&b, w);
            self.button(b, Rect::new(x, y, w, own));
            x += w + gap;
            y += own - h;
        }
        y + h - r.y
    }

    /// A title's buttons. On a phone the main one is as wide as the page, with the others under it.
    fn title_buttons(&mut self, mut list: Vec<Press<'d>>, r: Rect) -> f32 {
        if !self.compact() || list.first().is_none_or(|b| b.style != Style::Primary) {
            return self.buttons(list, r);
        }
        let (first, gap) = (list.remove(0), self.space("s"));
        let h = self.button_high(&first, r.w);
        self.button(first, Rect { h, ..r });
        if list.is_empty() { h } else { h + gap + self.buttons(list, Rect { y: r.y + h + gap, ..r }) }
    }

    /// The buttons of an `actions` property. `on_image`: over a picture.
    fn actions(&self, p: &'d Props, on_image: bool) -> Vec<Press<'d>> {
        let after = p.int("menuAfter", 0) as usize;
        let mut all: Vec<_> = objects(p, "actions")
            .map(|a| Press {
                part: a.text("id"),
                label: text_of(a, "label"),
                icon: a.text("icon"),
                style: match (a.flag("primary", false), on_image) {
                    (true, _) => Style::Primary,
                    (_, true) => Style::OnImage,
                    _ => Style::Secondary,
                },
                action: action_of(a),
            })
            .collect();
        if after > 0 && after < all.len() {
            all.truncate(after);
            all.push(Press {
                part: "more",
                label: self.word("more").into(),
                icon: "more",
                style: if on_image { Style::OnImage } else { Style::Secondary },
                action: None,
            });
        }
        all
    }

    // The page.

    /// The page's title and its buttons, in one row where there is room for both.
    fn page_title(&mut self, x: f32, w: f32) -> f32 {
        let root = &self.doc.root;
        // A page that opens with a title's own has no other over it.
        let headed = root.children.first().is_some_and(|n| matches!(n.component.as_str(), "Hero" | "DetailHeader"));
        // A page with a title of its own, such as Home's greeting, has no second one over it.
        let own = |n: &Node| n.component == "Text" && n.props.text("role") == "pageTitle" && !n.hidden;
        if headed || self.doc.page.title.is_empty() || root.children.iter().any(own) {
            return 0.0;
        }
        let y = self.page_top();
        self.node = root;
        let (title, line, gap) = (text_of(&root.props, "title"), self.style("pageTitle").line, self.space("m"));
        let buttons = self.actions(&root.props, false);
        if buttons.is_empty() && (self.doc.page.kind == "home" || self.guide_leads()) {
            // The menu says where one is. A screen reader still hears it.
            self.say("heading", "heading 1", &self.doc.page.title, Rect::new(x, y, w, 1.0), None, None);
            return 0.0;
        }
        if buttons.is_empty() {
            return self.page_name(title, Rect::new(x, y, w, 0.0)) + gap;
        }
        let (high, between) = (self.button_height(), self.space("s"));
        let wide = buttons.iter().map(|b| self.button_width(b) + between).sum::<f32>() - between;
        let named = self.wide(&title, "pageTitle");
        let beside = !self.compact() && named + gap + wide <= w;
        if beside {
            let row = line.max(high);
            self.page_name(title, Rect::new(x, y + (row - line) / 2.0, w - wide - gap, 0.0));
            self.buttons(buttons, Rect::new(x + w - wide, y + (row - high) / 2.0, wide + 1.0, high));
            return row + gap;
        }
        let used = self.page_name(title, Rect::new(x, y, w, 0.0)) + between;
        used + self.buttons(buttons, Rect::new(x, y + used, w, high)) + gap
    }

    /// The most lines a page's own title has.
    fn title_lines(&self) -> u32 {
        if self.touch() || self.compact() { 3 } else { 2 }
    }

    /// Draws the page's title. Answers its height.
    fn page_name(&mut self, title: Cow<'d, str>, r: Rect) -> f32 {
        let (title, style, lines) = self.fitted(title, "pageTitle", r.w, self.title_lines());
        let h = style.line * lines as f32;
        self.styled(title, style, "text", r, lines, Align::Start);
        self.say("heading", "heading 1", &self.doc.page.title, Rect { h, ..r }, None, None);
        h
    }

    fn page(&mut self, all: Rect, x: f32, w: f32) {
        self.node = &self.doc.root;
        let ground = self.role("background");
        self.fill(all, ground, 0.0);
        self.backdrop(all);
        self.inside = self.say("", "main", &self.doc.page.title, all, None, None);
        if self.near(0.0, 200.0) {
            self.page_title(x, w);
        }
    }

    /// The theme these tokens make of the one now in use, made once for each place they are.
    fn scoped(&self, tokens: &'d BTreeMap<String, String>) -> Rc<Theme> {
        let key = (Rc::as_ptr(&self.theme) as usize, std::ptr::from_ref(tokens) as usize);
        if let Some((_, made)) = self.scopes.borrow().get(&key) {
            return made.clone();
        }
        let made = Rc::new(self.theme.with(tokens));
        // The theme it was made of is kept too, so that its place is never taken by another.
        self.scopes.borrow_mut().insert(key, (self.theme.clone(), made.clone()));
        made
    }

    /// Draws a node and everything in it at the top of `r`, and answers its height.
    fn node(&mut self, n: &'d Node, parent: Option<&'d Node>, r: Rect) -> f32 {
        self.placed(n, parent, r, None)
    }

    /// The same, for one of a list: `place` is which, of how many.
    fn placed(&mut self, n: &'d Node, parent: Option<&'d Node>, r: Rect, place: Option<[usize; 2]>) -> f32 {
        if n.hidden {
            return 0.0;
        }
        self.refreshes(n);
        let before = (self.node, self.theme.clone(), self.inside);
        self.node = n;
        if !n.tokens.is_empty() {
            self.theme = self.scoped(&n.tokens);
        }
        let mut entry = None;
        if self.drawing() {
            let e = Normaliser { l: self.l, page: &self.doc.page.title, lang: &self.doc.meta.language }.name(n, parent);
            // What holds cards is a list of them, named by its title.
            let role =
                if matches!(n.component.as_str(), "Shelf" | "Grid" | "Carousel" | "NumberedRow" | "SeasonList" | "List" | "TrackList") {
                    "list"
                } else {
                    // A Table, a LogView and the like are what the normaliser says they are.
                    e.role.as_str()
                };
            // A row with a control is told of by its row, which knows whether it is on.
            let told_by_row = n.component == "ListItem" && n.props.contains_key("control");
            if role != "none" && !told_by_row {
                entry = self.say("", role, &e.label, r, place, e.progress);
                self.inside = entry.or(self.inside);
            }
        }
        let h = self.component(n, parent, r);
        if let (Some(i), Some(out)) = (entry, &mut self.out) {
            out.access[i].rect.h = h;
        }
        (self.node, self.theme, self.inside) = before;
        h
    }

    fn component(&mut self, n: &'d Node, parent: Option<&'d Node>, r: Rect) -> f32 {
        let p = &n.props;
        match n.component.as_str() {
            "Shelf" | "Carousel" | "Grid" => self.collection(n, r),
            "List" | "NumberedRow" => self.list(n, r),
            "ListItem" => self.row(n, parent, r, false, true),
            "TrackList" => self.tracks(n, r),
            "TimeGrid" => self.time_grid(n, r),
            "Table" => self.table(n, r),
            "LogView" => self.log(n, r),
            "Progress" => self.progress(n, r),
            "Code" => self.shown_code(n, r),
            "Countdown" => self.countdown(p, r),
            "Hero" => self.hero(n, r),
            "DetailHeader" => self.header(n, r),
            "Tabs" | "CrossBar" => self.tabs(n, r),
            "Tab" | "Stack" => self.stack(n, r),
            "Split" => self.split(n, r),
            "WidgetGrid" => self.widgets(n, r),
            "Widget" => self.widget(n, r),
            "FilterBar" => self.filters(n, r),
            "SeasonList" => self.seasons(n, r),
            "Credits" => self.credits(n, r),
            "Banner" => self.banner(n, r),
            "Text" if self.greets(n) && self.unsaid() => 0.0,
            "Text" if self.greets(n) => {
                let style = self.greeting_style();
                let lines = if self.compact() { 2 } else { 1 };
                self.styled(text_of(p, "text"), style, "secondaryText", r, lines, Align::Start)
            }
            "Text" => self.prose(p, r),
            "Notice" => self.notice(n, r),
            "Form" => self.form(n, r),
            "SearchBox" => self.search(p, r),
            "QR" => self.code(p, r),
            "Divider" => {
                let (by, line) = (if p.flag("inset", false) { self.space("m") } else { 0.0 }, self.role("border"));
                self.fill(Rect::new(r.x + by, r.y, r.w - 2.0 * by, 1.0), line, 0.0);
                1.0
            }
            "Spacer" => self.space(p.text_or("size", "m")),
            "Button" => {
                let b = self.lone_button(n);
                let w = self.button_width(&b).min(r.w);
                let h = self.button_height();
                self.button(b, Rect::new(r.x, r.y, w, h));
                h
            }
            "Image" => {
                let w = r.w.min(960.0);
                let box_ = Rect::new(r.x, r.y, w, aspect(w, p.text_or("aspect", "16/9")));
                let corner = if p.flag("rounded", true) { self.theme.corner("image") } else { 0.0 };
                self.picture(p, "image", box_, corner, p.text("fit") != "contain");
                if n.action.is_some() {
                    self.stop("", box_, corner, n.action.as_deref().map(Cow::Borrowed));
                }
                box_.h
            }
            "NativeView" => {
                let h = (self.window.height - self.insets()[0] - self.insets()[2]).max(240.0);
                let box_ = Rect { h, ..r };
                self.put(box_, When::Always, Paint::View { name: p.text("view"), library: p.text("library") });
                self.stop("", box_, 0.0, None);
                h
            }
            _ => 0.0,
        }
    }

    fn lone_button(&self, n: &'d Node) -> Press<'d> {
        let style = match n.props.text("variant") {
            "secondary" => Style::Secondary,
            "ghost" => Style::Ghost,
            // What most people come to Home for is on its hero and its cards: a button that names no look is quiet there.
            "" if self.doc.page.kind == "home" => Style::Secondary,
            _ => Style::Primary,
        };
        Press {
            part: "",
            label: text_of(&n.props, "label"),
            icon: n.props.text("icon"),
            style,
            action: n.action.as_deref().filter(|_| !n.props.flag("disabled", false)).map(Cow::Borrowed),
        }
    }

    /// A section's heading, with "See all" at its end.
    fn heading(&mut self, p: &'d Props, r: Rect) -> f32 {
        self.heading_of(p, r, 2)
    }

    /// How high a row with a small picture of a guide is at least.
    fn look_high(&self) -> f32 {
        if self.tv() { 120.0 } else { 80.0 }
    }

    /// A section's title over its content, on as many as these lines.
    fn heading_of(&mut self, p: &'d Props, r: Rect, lines: u32) -> f32 {
        let title = p.text("title");
        let pause = self.pause_button();
        if title.is_empty() && pause.is_none() {
            return 0.0;
        }
        let (own, target) = (self.style("heading"), self.window.min_target);
        let all = p.object("seeAll").filter(|_| !p.flag("seeAllCard", false));
        let all = all.map(|all| (text_of(all, "label"), all.text("route")));
        let link = all.as_ref().map_or(0.0, |(label, _)| self.wide(label, "body").max(target));
        let (button, high) = (pause.as_ref().map_or(0.0, |b| self.button_width(b).min(r.w)), self.button_height());
        let gap = self.space("m");
        let ends = [link, button].into_iter().filter(|w| *w > 0.0).map(|w| w + gap).sum::<f32>();
        // What a heading ends with is beside it while the title has room there, and else under it.
        let found = self.section_name(title, (r.w - ends).max(1.0), lines);
        let small = own.size.min(self.style("title").size);
        let beside = ends == 0.0 || title.is_empty() || (found.0 == title && found.2 <= lines && found.1.size >= small);
        let w = if beside { r.w - ends } else { r.w };
        let (words, style, lines) = if beside { found } else { self.section_name(title, w, lines) };
        // In a row higher than its words, the title and the link are in the middle of it together.
        let down = if beside && all.is_some() { ((target - own.line) / 2.0).max(0.0) } else { 0.0 };
        // The first line of a smaller title stands where a larger one would, beside the link.
        let low = (own.line - style.line).max(0.0);
        let (mut pause, mut all, mut least) = (pause, all, 0.0f32);
        if beside {
            if let Some(b) = pause.take() {
                self.button(b, Rect::new(r.x + r.w - button, r.y, button, high));
                least = high;
            }
            if let Some((label, route)) = all.take() {
                let end = r.x + r.w - if button > 0.0 { button + gap } else { 0.0 };
                let row = Rect::new(end - link, r.y, link, own.line.max(target));
                self.link_to_all(label, title, route, row, down + own.line, Align::End);
                least = least.max(target);
            }
        }
        let named = Rect { y: r.y + down + low, w, ..r };
        let mut h = self.styled(words, style, "text", named, lines, Align::Start);
        if !title.is_empty() {
            self.say("heading", "heading 2", title, Rect { h, ..named }, None, None);
        }
        h += down + low;
        let (help, small) = (p.text("subtitle"), self.style("caption"));
        let lines = self.lines(help, &small, w).max(1);
        h += if help.is_empty() || title.is_empty() { 0.0 } else { under_title(&small) };
        h += self.styled(help.into(), small, "secondaryText", Rect { y: r.y + h, w, ..r }, lines, Align::Start);
        if beside {
            h = h.max(least);
        } else {
            h += self.space("xs");
            let mut x = r.x;
            let line = self.style("body").line;
            let mut row = if all.is_some() { line.max(target) } else { 0.0 };
            if let Some(b) = pause {
                self.button(b, Rect::new(x, r.y + h, button, high));
                x += button + gap;
                if link > 0.0 && x + link > r.x + r.w {
                    x = r.x;
                    h += high + self.space("xs");
                } else {
                    row = row.max(high);
                }
            }
            if let Some((label, route)) = all {
                let at = Rect::new(x, r.y + h, link.min(r.w), row);
                self.link_to_all(label, title, route, at, (row + line) / 2.0, Align::Start);
            }
            h += row;
        }
        h + self.space("s") + self.space("xs")
    }

    /// A section's title for lines this wide: one of more than a line is no larger than a title.
    fn section_name(&mut self, title: &'d str, w: f32, most: u32) -> (Cow<'d, str>, TextStyle, u32) {
        let (words, style, lines) = self.fitted(title.into(), "heading", w, most);
        let size = self.style("title").size;
        if lines == 1 || style.size <= size {
            return (words, style, lines);
        }
        let style = self.style_at("heading", size);
        let lines = self.lines(&words, &style, w);
        (words, style, lines)
    }

    /// The link to all of a section, with the foot of its words this far down in `r`.
    fn link_to_all(&mut self, label: Cow<'d, str>, title: &str, route: &'d str, r: Rect, foot: f32, align: Align) {
        let line = self.style("body").line;
        let words = Rect { y: r.y + foot - line, h: line, ..r };
        self.text(label.clone(), "body", "link", words, 1, align);
        if self.drawing() {
            let at = if self.window.min_target > 0.0 { r } else { words };
            self.say("seeAll", "link", &format!("{label}, {title}"), at, None, None);
            self.stop("seeAll", at, 2.0, Some(Cow::Owned(Action::navigate(route))));
        }
    }

    /// A word the renderer writes, in the page's language.
    fn word(&self, id: &str) -> &'static str {
        words::word(&self.doc.meta.language, id)
    }

    /// A word with its braces filled in.
    fn word_with(&self, id: &str, values: &[(&str, &str)]) -> String {
        words::fill(&self.doc.meta.language, id, values)
    }

    /// What an empty or a failed section says. A failed one offers to try again: the button asks
    /// for the section's `more.url`, as the app does for the rest of its items.
    fn message(&mut self, p: &'d Props, r: Rect, failed: bool) -> f32 {
        let text = match p.text("emptyText") {
            "" if failed => Cow::Borrowed(self.word("couldntLoad")),
            _ => text_of(p, "emptyText"),
        };
        let mut h = self.text(text, "body", "secondaryText", r, 2, Align::Start);
        h += self.text(text_of(p, "emptyHint"), "caption", "secondaryText", Rect { y: r.y + h, ..r }, 3, Align::Start);
        let press = |label, action| Press { part: "empty", label, icon: "", style: Style::Secondary, action };
        let button = match p.object("emptyAction") {
            _ if failed => {
                let url = p.object("more").map_or("", |m| m.text("url"));
                let retry = Action::command("section.retry", "").with("node", self.node.id.clone()).with("url", url);
                let action = if url.is_empty() { p.object("emptyAction").and_then(action_of) } else { Some(Cow::Owned(retry)) };
                Some(press(self.word("tryAgain").into(), action))
            }
            Some(a) => Some(press(text_of(a, "label"), action_of(a))),
            None => None,
        };
        if let Some(b) = button {
            let gap = self.space("s");
            h += gap + self.buttons(vec![b], Rect { y: r.y + h + gap, ..r });
        }
        h
    }

    // Cards.

    /// The lines of words under the cards of a section: of what the style shows, as many as its cards have. The first
    /// page of `most` cards decides, so what comes later moves nothing. With no cards yet it is all the style shows.
    fn room(&mut self, style: &str, cards: impl Iterator<Item = &'d Node> + Clone, w: f32, titles: bool, most: usize) -> Room {
        let Some(s) = card_style(style).filter(|s| titles && s.shape != "chip" && !over_picture(style)) else { return Room::default() };
        let shows = |f: &str| s.shows.iter().any(|x| x == f);
        let lines = |f: &str, most: i64| if shows(f) { most.max(1) as u32 } else { 0 };
        // Of a row of wide cards a television with large letters shows the picture and the title; the rest is said.
        if self.large_home() && wide(s) {
            return Room { title: lines("title", 1), ..Room::default() };
        }
        let whole = Room {
            title: lines("title", s.title_lines),
            subtitle: lines("subtitle", s.subtitle_lines),
            synopsis: lines("synopsis", 2),
            now: lines("now", 1),
            next: lines("next", 1),
            remaining: lines("remaining", 1),
        };
        let first = cards.take(most.max(1));
        if first.clone().next().is_none() {
            return whole;
        }
        Room {
            title: self.most_lines(first.clone().map(|c| c.props.text("title")), "title", w, whole.title),
            subtitle: self.most_lines(first.clone().map(|c| c.props.text("subtitle")), "caption", w, whole.subtitle),
            synopsis: self.most_lines(first.clone().map(|c| c.props.text("synopsis")), "caption", w, whole.synopsis),
            now: whole.now.min(first.clone().any(|c| c.props.contains_key("now")).into()),
            next: whole.next.min(first.clone().any(|c| c.props.contains_key("next")).into()),
            remaining: whole.remaining.min(first.clone().any(|c| !c.props.text("remaining").is_empty()).into()),
        }
    }

    /// The most lines, up to `most`, that any of these texts has under a card this wide.
    fn most_lines(&mut self, texts: impl Iterator<Item = &'d str>, role: &str, w: f32, most: u32) -> u32 {
        let size = self.style(role).size;
        let mut lines = 0;
        for text in texts.filter(|t| !t.is_empty()) {
            if lines >= most {
                break;
            }
            // No letter is much wider than it is high, so a short text needs no measuring.
            let one = lines.max(1);
            lines = if most == 1 || text.chars().count() as f32 * size * 1.1 <= w {
                one
            } else {
                let (text, style) = self.unbroken(text.into(), role, w, most);
                one.max(self.measure.measure(&text, &style, w, most).lines)
            };
        }
        lines.min(most)
    }

    /// How high a card of a style is at a width, its words included.
    fn card_height(&self, style: &str, w: f32, room: Room) -> f32 {
        let Some(s) = card_style(style) else { return 0.0 };
        if s.shape == "chip" {
            return self.button_height();
        }
        let small = room.subtitle + room.synopsis + room.now + room.next + room.remaining;
        let words = self.style("title").line * room.title as f32 + self.style("caption").line * small as f32;
        (aspect(w, &s.aspect) + if words > 0.0 { self.space("s") + words } else { 0.0 }).ceil()
    }

    fn card(&mut self, n: &'d Node, r: Rect, titles: bool, room: Room) {
        let (p, style) = (&n.props, n.props.text("style"));
        let Some(s) = card_style(style) else { return };
        if s.shape == "chip" {
            let b = Press {
                part: "",
                label: text_of(p, "title"),
                icon: "",
                style: Style::Chip,
                action: n.action.as_deref().map(Cow::Borrowed),
            };
            return self.button(b, r);
        }
        let pic = Rect { h: aspect(r.w, &s.aspect).round(), ..r };
        let corner = if s.shape == "circle" { pic.w / 2.0 } else { self.theme.corner("card") };
        // A game has the form it came on, when the module says which: as high as the card's picture.
        let cased = if style == "game" { Rect { w: (pic.h * 0.7).round(), ..pic } } else { pic };
        let formed = if matches!(style, "case" | "game") { self.in_form(p, cased) } else { None };
        // A book without a cover of its own gets one drawn, with its title, and so does a game on an upright card.
        let covered = style == "book" || (p.text("kind") == "game" && s.shape != "circle" && pic.h >= pic.w && !over_picture(style));
        let bare = covered
            && formed.is_none()
            && style != "spine"
            && p.object("image").is_none_or(|m| m.text("url").is_empty())
            && !p.text("title").is_empty();
        let logo = style == "logo";
        // A logo is shown whole, on a plain tile.
        let inside = if logo { pic.inset(self.space("s")) } else { pic };
        if logo {
            let ground = self.role("surface");
            self.fill(pic, ground, corner);
        }
        let pictured = formed.is_some()
            || !bare && if logo { self.picture(p, "image", inside, 0.0, false) } else { self.card_picture(p, inside, corner) };
        // One with no logo is its name, in the middle of the tile.
        let named = logo && !pictured;
        // One whose poster has the title painted in doesn't have it a second time.
        let titled = pictured && p.flag("titled", false);
        if bare {
            self.cover(p, pic, corner);
        } else if named {
            let pad = self.space("s");
            let inner = Rect::new(pic.x + pad, 0.0, (pic.w - 2.0 * pad).max(1.0), 0.0);
            let (title, style) = self.unbroken(text_of(p, "title"), "title", inner.w, 2);
            let h = self.measure.measure(&title, &style, inner.w, 2).lines.max(1) as f32 * style.line;
            self.styled(title, style, "text", Rect { y: pic.y + (pic.h - h) / 2.0, ..inner }, 2, Align::Centre);
        } else if !pictured {
            let ground = self.role("surface");
            self.fill(pic, ground, corner);
            // Over the words of a tile, when it has them.
            let free = if over_picture(style) && titles { pic.h - self.tile_foot(p).min(pic.h * 0.6) } else { pic.h };
            let side = (pic.h * 0.4).min(pic.w * 0.4).min(free * 0.7);
            // A spine has its name where another card has an icon.
            if style != "spine" {
                self.icon(
                    p.text_or("icon", kind_icon(p.text("kind"))),
                    Rect::new(pic.x + (pic.w - side) / 2.0, pic.y + (free - side) / 2.0 + (pic.h - free) * 0.1, side, side),
                    "hintText",
                );
            }
        }
        if style == "spine" {
            self.spine(n, pic, pictured, corner);
        } else {
            self.marks(p, formed.unwrap_or(pic), corner);
        }
        let over = over_picture(style);
        let pad = self.space("s");
        if over && titles {
            let h = self.tile_foot(p).min(pic.h);
            let foot = Rect { y: pic.y + pic.h - h, h, ..pic };
            // A tile with no picture is the theme's own surface: its words need no shade, and are in its colours.
            let (title, small) = if pictured { ("onImage", "onImage") } else { ("text", "secondaryText") };
            if pictured {
                let shade = self.role("scrim");
                self.put(foot, When::Always, Paint::Fade { from: Colour::default(), to: shade, down: true, corner });
            }
            let at = Rect::new(pic.x + pad, foot.y + pad, pic.w - 2.0 * pad, 0.0);
            let used = if titled { 0.0 } else { self.title(text_of(p, "title"), "title", title, at, 1, Align::Start) };
            self.title(text_of(p, "subtitle"), "caption", small, Rect { y: at.y + used, ..at }, 1, Align::Start);
        } else if titles {
            let mut at = Rect { y: pic.y + pic.h + pad, h: 0.0, ..r };
            let align = if s.shape == "circle" { Align::Centre } else { Align::Start };
            for show in &s.shows {
                let (text, role, colour, lines): (Cow<'d, str>, _, _, _) = match show.as_str() {
                    "title" if named || titled => continue,
                    "title" => (text_of(p, "title"), "title", "text", room.title),
                    "subtitle" => (text_of(p, "subtitle"), "caption", "secondaryText", room.subtitle),
                    "synopsis" => (text_of(p, "synopsis"), "caption", "secondaryText", room.synopsis),
                    "remaining" => (text_of(p, "remaining"), "caption", "hintText", room.remaining),
                    "now" => (within(p, "now"), "caption", "secondaryText", room.now),
                    "next" => (within(p, "next"), "caption", "secondaryText", room.next),
                    _ => continue,
                };
                if lines == 0 {
                    continue;
                }
                // A synopsis is read, not looked at: it breaks as any text does.
                at.y += if show == "synopsis" {
                    self.text(text, role, colour, at, lines, align)
                } else if show == "title" && formed.is_some() {
                    let least = self.style(role).size * 0.8;
                    self.name(text, role, least, at, align)
                } else {
                    self.title(text, role, colour, at, lines, align)
                };
            }
        }
        if n.focus.is_some() {
            let action = n.action.as_deref().map(Cow::Borrowed);
            match formed {
                Some(_) => self.formed_stop(p, cased, cased, corner, action),
                None => self.stop("", pic, corner, action),
            }
        }
    }

    /// How high the words at the foot of a tile are, with the room around them.
    fn tile_foot(&self, p: &Props) -> f32 {
        let small = if p.text("subtitle").is_empty() { 0.0 } else { self.style("caption").line };
        self.style("title").line + small + 2.0 * self.space("s")
    }

    /// The cover of a book that has none: its title and author in the look's own letters and colours. Which of
    /// three designs it has goes by its title, so a shelf of them isn't all alike and each stays as it is. A game's has
    /// its console's colour in it.
    fn cover(&mut self, p: &'d Props, r: Rect, corner: f32) {
        let (title, author) = (text_of(p, "title"), text_of(p, "subtitle"));
        let design = title.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 3;
        let (mut ground, line, mut mark) = (self.role("surface"), self.role("border"), self.role("progress"));
        if let Some(own) = Colour::parse(p.text("formColour")) {
            // Its words are the theme's, so there is only as much of the colour as they still read on.
            let words = [self.role("text"), self.role("secondaryText")];
            let tinted = [0.4, 0.3, 0.2, 0.1].map(|share| mix(ground, own, share));
            ground = tinted.into_iter().find(|t| words.iter().all(|w| w.contrast(*t) >= 4.5)).unwrap_or(ground);
            mark = legible(own, &[ground], 3.0);
        }
        self.fill(r, ground, corner);
        let unit = r.w / 24.0;
        let mut words = r.inset(unit * 2.5);
        match design {
            // A spine along the side reading starts.
            0 => {
                self.fill(Rect { w: unit * 1.5, ..r }, mark, 0.0);
                (words.x, words.w) = (words.x + unit * 1.5, words.w - unit * 1.5);
            }
            // A band above the title.
            1 => {
                self.fill(Rect::new(words.x, words.y, words.w, unit * 1.2), mark, 0.0);
                (words.y, words.h) = (words.y + unit * 3.0, words.h - unit * 3.0);
            }
            // A frame, and a short line under the title.
            _ => {
                self.line(r.inset(unit * 1.2), line, (corner - unit * 1.2).max(0.0));
                words = words.inset(unit * 0.5);
            }
        }
        // It is a picture, so its letters go by its size: the title under it is what grows with the person's.
        let set = |size: f32, heading: bool, usual: TextStyle| TextStyle {
            size,
            line: (size * if heading { 1.2 } else { 1.35 }).round(),
            ..usual
        };
        let small = set((unit * 1.7).max(9.0), false, self.style("caption"));
        let low = if author.is_empty() { 0.0 } else { small.line * self.measure.measure(&author, &small, words.w, 2).lines as f32 };
        let room = (words.h - low - unit * 2.0).max(0.0);
        let mut large = TextStyle { family: Family::Display, weight: 700, ..set(unit * 3.0, true, self.style("title")) };
        // A long title is set smaller, until its longest word and all its lines have room.
        while large.size > unit * 1.6 {
            let widest = title.split_whitespace().map(|w| self.measure.measure(w, &large, f32::INFINITY, 1).width).fold(0.0, f32::max);
            let lines = self.measure.measure(&title, &large, words.w, u32::MAX).lines;
            if widest <= words.w && large.line * lines as f32 <= room {
                break;
            }
            large = set(large.size * 0.9, true, large);
        }
        let title = self.ended(title, &large, words.w);
        let most = ((room / large.line) as u32).max(1);
        let lines = self.measure.measure(&title, &large, words.w, most).lines;
        let high = large.line * lines as f32;
        let align = if design == 2 { Align::Centre } else { Align::Start };
        let (text, quiet) = (self.role("text"), self.role("secondaryText"));
        self.put(Rect { h: high, ..words }, When::Always, Paint::Text { text: title, style: large, colour: text, lines: most, align });
        if design == 2 {
            let rule = Rect::new(words.x + words.w * 0.35, words.y + high + unit, words.w * 0.3, (unit * 0.3).max(1.0));
            self.fill(rule, mark, 0.0);
        }
        if low > 0.0 {
            let foot = Rect::new(words.x, words.y + words.h - low, words.w, low);
            self.put(foot, When::Always, Paint::Text { text: author, style: small, colour: quiet, lines: 2, align });
        }
    }

    /// What lies on a card's picture: badges, how much is left to see, whether it was seen.
    fn marks(&mut self, p: &'d Props, pic: Rect, corner: f32) {
        let (small, pad) = (self.style("badge").line + 4.0, self.space("xs").max(4.0));
        let (ground, round) = (self.role("badge"), self.theme.corner("badge"));
        let mut x = pic.x + pad;
        let count = p.num("unwatched").map(|c| c.to_string());
        let rank = p.num("rank").map(|c| c.to_string());
        // A badge the card style has a tone for says whether someone is there: a dot on the picture, not words.
        let badges = p.array("badges");
        let presence = badges.first().and_then(Value::as_str).and_then(|badge| {
            let tones = &card_style(p.text("style"))?.badge_tones;
            tones.iter().find(|(word, _)| word.eq_ignore_ascii_case(badge.trim())).map(|(_, tone)| tone.as_str())
        });
        let words = badges.iter().filter(|_| presence.is_none()).filter_map(|b| b.as_str()).map(Cow::Borrowed);
        let number = Some(p.text("number")).filter(|s| !s.is_empty()).map(Cow::Borrowed);
        for word in rank.map(Cow::Owned).into_iter().chain(number).chain(words) {
            let w = self.wide(&word, "badge") + 12.0;
            if x + w > pic.x + pic.w - pad {
                break;
            }
            let at = Rect::new(x, pic.y + pad, w, small);
            self.fill(at, ground, round);
            self.text(word, "badge", "badgeText", Rect { y: at.y + 2.0, ..at }, 1, Align::Centre);
            x += w + pad;
        }
        let right = pic.x + pic.w - pad;
        if p.flag("watched", false) {
            let at = Rect::new(right - small, pic.y + pad, small, small);
            let mark = self.role("watched");
            self.fill(at, mark, small / 2.0);
            self.icon("check", at.inset(3.0), "onWatched");
        } else if let Some(count) = count {
            let w = self.wide(&count, "badge") + 12.0;
            let at = Rect::new(right - w, pic.y + pad, w, small);
            self.fill(at, ground, round);
            self.text(count, "badge", "badgeText", Rect { y: at.y + 2.0, ..at }, 1, Align::Centre);
        }
        if let Some(tone) = presence {
            let dot = match tone {
                "ok" | "warn" => self.theme.colour(tone),
                _ => self.role("hintText"),
            };
            // At the foot of the portrait, with a ring of the page's colour that parts it from the face.
            let (side, ring) = (pic.w * 0.22, (pic.w * 0.03).max(2.0));
            let at = Rect::new(pic.x + pic.w * 0.96 - side, pic.y + pic.h - pic.w * 0.04 - side, side, side);
            let ground = self.theme.colour("bg");
            self.fill(at.inset(-ring), ground, side / 2.0 + ring);
            self.fill(at, dot, side / 2.0);
        }
        if let Some(f) = p.num("progress") {
            let inset = corner.min(pad * 2.0);
            self.bar(f, Rect::new(pic.x + inset, pic.y + pic.h - pad - 4.0, pic.w - 2.0 * inset, 4.0));
        }
    }

    fn bar(&mut self, f: f64, r: Rect) {
        let (track, done) = (self.role("progressTrack"), self.role("progress"));
        self.fill(r, track, r.h / 2.0);
        self.fill(Rect { w: r.w * f.clamp(0.0, 1.0) as f32, ..r }, done, r.h / 2.0);
    }

    fn collection(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let top = self.heading(p, r);
        let at = Rect { y: r.y + top, ..r };
        let style = p.text_or("cardStyle", "poster");
        let mut width = p.object("card").map_or(160, |c| c.int("width", 160)) as f32;
        // As high as leaves room for their titles, where Home does without its greeting.
        if self.large_home() && card_style(style).is_some_and(wide) {
            width = width.min(if self.low() { 350.0 } else { 400.0 });
        }
        let titles = p.flag("showTitles", true);
        top + match n.state.as_str() {
            "empty" | "error" => self.message(p, at, n.state == "error"),
            "deferred" => {
                self.want(p);
                let room = self.room(style, std::iter::empty(), width, titles, 1);
                let (h, ground, corner) = (self.card_height(style, width, room), self.role("surface"), self.theme.corner("card"));
                let pic = card_style(style).map_or(h, |s| aspect(width, &s.aspect));
                for i in 0..self.l.placeholders(width as i64) {
                    let x = r.x + i as f32 * (width + self.gap());
                    if x < r.x + r.w {
                        self.waiting(Rect::new(x, at.y, width.min(r.x + r.w - x), pic), ground, corner);
                    }
                }
                h
            }
            _ if n.component == "Grid" && p.flag("groups", false) => self.grouped(n, style, width, titles, at),
            _ if self.lettered(n, width) => self.letters(n, style, width, titles, at),
            _ if n.component == "Grid" && p.text("view") == "list" => self.rows(n, &n.children, at, self.row_height(false)),
            _ if n.component == "Grid" => self.grid(n, &n.children, style, width, titles, at),
            _ if n.component == "Carousel" && style != "chip" => self.carousel(n, style, width, titles, at),
            _ if style == "chip" => self.chips(n, at),
            _ if p.text("layout") == "flow" => self.flow(n, style, width, titles, at),
            _ => self.shelf(n, &n.children, style, width, titles, at),
        }
    }

    /// Cards beside each other in a row that scrolls. Only those near its window are drawn.
    fn shelf(&mut self, n: &'d Node, cards: &'d [Node], style: &str, w: f32, titles: bool, r: Rect) -> f32 {
        let room = self.room(style, cards.iter(), w, titles, self.l.budget.shelf_items);
        let (h, step) = (self.card_height(style, w, room), w + self.gap());
        let offset = self.view.rows.get(&n.id).copied().unwrap_or(0.0);
        let all = n.props.object("seeAll").filter(|_| n.props.flag("seeAllCard", false));
        let count = cards.len() + usize::from(all.is_some());
        let panel = if n.props.flag("detail", false) { self.detail_high(cards, r.w) } else { 0.0 };
        if !self.drawing() || count == 0 {
            return h + panel;
        }
        let seen = Rect::new(0.0, r.y, self.window.width, h);
        let spare = seen.w / 2.0;
        self.scroll(n, seen, 2.0 * r.x + count as f32 * step - self.gap(), [(offset - spare).max(0.0), offset + spare], |pen| {
            let first = ((offset - 2.0 * spare - r.x) / step).floor().max(0.0) as usize;
            let last = (((offset + seen.w + spare - r.x) / step).ceil().max(0.0) as usize).min(count);
            let total = n.props.int("total", 0).max(cards.len() as i64) as usize;
            for (i, c) in cards.iter().enumerate().take(last).skip(first) {
                pen.one_card(c, n, Rect::new(r.x + i as f32 * step, r.y, w, h), titles, room, [i + 1, total]);
            }
            if let Some(all) = all.filter(|_| last == count) {
                pen.see_all(
                    all,
                    Rect::new(r.x + cards.len() as f32 * step, r.y, w, aspect(w, card_style(style).map_or("1/1", |s| &s.aspect))),
                );
            }
            if last + 4 >= count {
                pen.want(&n.props);
            }
        });
        if panel > 0.0 {
            self.detail(cards, Rect::new(r.x, r.y + h, r.w, panel));
        }
        h + panel
    }

    fn see_all(&mut self, all: &'d Props, r: Rect) {
        let (ground, corner) = (self.role("surface"), self.theme.corner("card"));
        self.fill(r, ground, corner);
        let line = self.style("title").line;
        self.text(text_of(all, "label"), "title", "link", Rect { y: r.y + (r.h - line) / 2.0, ..r }, 1, Align::Centre);
        self.say("seeAll", "button", all.text("label"), r, None, None);
        self.stop("seeAll", r, corner, Some(Cow::Owned(Action::navigate(all.text("route")))));
    }

    fn one_card(&mut self, c: &'d Node, parent: &'d Node, r: Rect, titles: bool, room: Room, place: [usize; 2]) {
        let before = (self.node, self.inside);
        self.node = c;
        let e = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(c, Some(parent));
        // One of a list, so a reader says which of how many; what it does is its stop's.
        self.say("", "listitem", &e.label, r, Some(place), e.progress);
        if c.component == "Card" {
            self.card(c, r, titles, room);
        } else {
            self.row(c, Some(parent), r, false, true);
        }
        (self.node, self.inside) = before;
    }

    /// Draws into a row that scrolls along.
    fn scroll(&mut self, n: &'d Node, rect: Rect, content: f32, covers: [f32; 2], draw: impl FnOnce(&mut Self)) {
        let before = self.scroller;
        let (rect, from_right) = (self.turned(rect), self.window.right_to_left);
        if let Some(out) = &mut self.out {
            out.scrollers.push(Scroller { node: &n.id, rect, content, covers, from_right, down: false, start: 0.0 });
            self.scroller = Some(out.scrollers.len() - 1);
        }
        draw(self);
        self.scroller = before;
    }

    fn chips(&mut self, n: &'d Node, r: Rect) -> f32 {
        let (h, gap) = (self.button_height(), self.space("s"));
        if !self.drawing() {
            return h;
        }
        let mut x = r.x;
        let mut places = Vec::with_capacity(n.children.len());
        for c in &n.children {
            let w = (self.wide(c.props.text("title"), "button").ceil() + 2.0 * self.button_side()).max(self.window.min_target);
            places.push(Rect::new(x, r.y, w, h));
            x += w + gap;
        }
        self.scroll(n, Rect::new(0.0, r.y, self.window.width, h), x - gap + r.x, [0.0, f32::MAX], |pen| {
            for (i, (c, at)) in n.children.iter().zip(places).enumerate() {
                pen.one_card(c, n, at, true, Room::default(), [i + 1, n.children.len()]);
            }
            pen.want(&n.props);
        });
        h
    }

    /// Cards in as many columns as fit, stretched to fill each row.
    fn grid(&mut self, n: &'d Node, cards: &'d [Node], style: &str, w: f32, titles: bool, r: Rect) -> f32 {
        let cards: Vec<&'d Node> = cards.iter().collect();
        self.grid_of(n, &cards, style, w, titles, r)
    }

    /// [`Self::grid`] of cards picked out of a list, such as the people a search found.
    fn grid_of(&mut self, n: &'d Node, cards: &[&'d Node], style: &str, w: f32, titles: bool, r: Rect) -> f32 {
        let gap = self.gap();
        let fit = ((r.w + gap) / (w + gap)).floor() as usize;
        let columns = if self.tv() { n.props.int("columns", fit as i64) as usize } else { fit.max(if w < 130.0 { 3 } else { 2 }) }.max(1);
        let w = ((r.w + gap) / columns as f32 - gap).floor().max(1.0);
        let whole = self.room(style, std::iter::empty(), w, titles, 1);
        let room = self.room(style, cards.iter().copied(), w, titles, self.l.budget.grid_items);
        let h = self.card_height(style, w, room);
        // The words of one row are nearer to their own pictures than to the next row's.
        let under = if room == Room::default() { gap } else { gap.max(self.space(if self.tv() { "m" } else { "l" })) };
        let between = under.min((self.card_height(style, w, whole) + gap - h).max(gap));
        let step = h + between;
        let rows = cards.len().div_ceil(columns);
        if self.drawing() {
            // In a group, a card's place is its place there.
            let part = n.props.flag("groups", false) || (n.component == "Grid" && cards.len() < n.children.len());
            let total = if part { 0 } else { n.props.int("total", 0) }.max(cards.len() as i64) as usize;
            for row in 0..rows {
                let y = r.y + row as f32 * step;
                if !self.near(y, h) {
                    continue;
                }
                for (i, &c) in cards.iter().enumerate().skip(row * columns).take(columns) {
                    let x = r.x + (i - row * columns) as f32 * (w + gap);
                    self.one_card(c, n, Rect::new(x, y, w, h), titles, room, [i + 1, total]);
                }
            }
            let last = cards.is_empty() || n.children.last().zip(cards.last()).is_some_and(|(a, b)| std::ptr::eq(a, *b));
            if last && self.near(r.y + rows as f32 * step, 1.0) {
                self.want(&n.props);
            }
        }
        (rows as f32 * step - between).max(0.0)
    }

    // Rows.

    fn row_height(&self, dense: bool) -> f32 {
        let least = if self.tv() {
            90.0
        } else if dense {
            44.0
        } else {
            56.0
        };
        (self.style("body").line + self.style("caption").line + 12.0).max(least).max(self.window.min_target)
    }

    fn list(&mut self, n: &'d Node, r: Rect) -> f32 {
        let top = self.heading_of(&n.props, r, if has_controls(&n.children) { LINES } else { 2 });
        let at = Rect { y: r.y + top, ..r };
        if matches!(n.state.as_str(), "empty" | "error") {
            return top + self.message(&n.props, at, n.state == "error");
        }
        // A small picture of a guide has to be large enough to know it by.
        let least = if !n.children.iter().any(|c| c.props.contains_key("guideLook")) { 0.0 } else { self.look_high() };
        let dense = n.props.flag("dense", false);
        let tall = if dense { 0.0 } else { self.two_lined(&n.children, r.w) };
        top + self.rows(n, &n.children, at, self.row_height(dense).max(least).max(tall))
    }

    /// Whether a row's title may take two lines: in a window too narrow for most of them on one.
    fn title_wraps(&self) -> bool {
        !self.tv() && self.window.width < 640.0
    }

    /// How high the rows of a list are where a title of theirs needs a second line, or 0.
    fn two_lined(&mut self, rows: &'d [Node], w: f32) -> f32 {
        if !self.title_wraps() || has_controls(rows) {
            return 0.0;
        }
        let (body, small) = (self.style("body"), self.style("caption").line);
        let h = body.line * 2.0 + small + 12.0;
        let pad = self.space("s");
        let long = rows.iter().filter(|c| c.component == "ListItem").any(|c| {
            let p = &c.props;
            let title = p.text("title");
            // Short enough for any phone, whatever stands beside it.
            if title.chars().count() < 12 {
                return false;
            }
            let mut taken = 2.0 * pad;
            if let Some(m) = p.object("image") {
                taken += (h - 8.0) * m.int("width", 1) as f32 / m.int("height", 1).max(1) as f32 + pad;
            } else if !p.text("icon").is_empty() {
                taken += body.line + pad;
            }
            if !p.text("trailing").is_empty() {
                taken += self.wide(p.text("trailing"), "caption").min(w / 3.0) + pad;
            }
            for b in Self::row_actions(p) {
                taken += self.button_width(&b) + pad;
            }
            self.wide(title, "body") > w - taken
        });
        if long { h.ceil() } else { 0.0 }
    }

    /// Rows of one height, under each other: those whose conditions hold.
    fn rows(&mut self, n: &'d Node, rows: &'d [Node], r: Rect, h: f32) -> f32 {
        let shown: Vec<&'d Node> = rows.iter().filter(|c| crate::shown(c, rows)).collect();
        if has_controls(rows) {
            // Rows of a form are as high as their words need.
            let mut y = r.y;
            for (i, c) in shown.iter().enumerate() {
                let own = self.form_high(c, Rect::new(r.x, y, r.w, h));
                if self.drawing() && self.near(y, own) {
                    self.one_card_row(c, n, Rect::new(r.x, y, r.w, own), [i + 1, shown.len()]);
                }
                y += own;
            }
            if last_of(n, rows) && self.near(y, 1.0) {
                self.want(&n.props);
            }
            return y - r.y;
        }
        if self.drawing() {
            for (i, c) in shown.iter().enumerate() {
                let y = r.y + i as f32 * h;
                if self.near(y, h) {
                    self.one_card_row(c, n, Rect::new(r.x, y, r.w, h), [i + 1, shown.len()]);
                }
            }
            if last_of(n, rows) && self.near(r.y + shown.len() as f32 * h, 1.0) {
                self.want(&n.props);
            }
        }
        shown.len() as f32 * h
    }

    /// One row: a tick box, a number, a picture or an icon, its words, and what stands at its end.
    /// `list` is the list it is one of, whose settings a track follows.
    fn row(&mut self, n: &'d Node, parent: Option<&'d Node>, r: Rect, dense: bool, pictured: bool) -> f32 {
        let beside = parent.map_or(std::slice::from_ref(n), |l| l.children.as_slice());
        if n.component == "ListItem" && (has_controls(beside) || parent.is_some_and(|l| l.component == "Form")) {
            let h = if r.h > 0.0 { r.h } else { self.row_height(dense) };
            return self.form_row(n, beside, Rect { h, ..r }, pictured);
        }
        let p = &n.props;
        let none = Props::new();
        let track = n.component == "Track";
        let list = if track { parent.map_or(&none, |l| &l.props) } else { &none };
        let r = Rect { h: if r.h > 0.0 { r.h } else { self.row_height(dense) }, ..r };
        if !self.drawing() {
            return r.h;
        }
        let (pad, corner) = (self.space("s"), self.theme.corner("row"));
        self.tints(r, corner);
        let (body, small) = (self.style("body").line, self.style("caption").line);
        let (mut x, mut end) = (r.x + pad, r.x + r.w - pad);
        let middle = |h: f32| r.y + (r.h - h) / 2.0;
        if let Some(set) = p.get("checked").and_then(Value::as_bool).filter(|_| track) {
            x = self.tick(n, set, x, r) + pad;
        }
        let number = if track && !list.flag("showNumbers", true) { String::new() } else { p.id("number") };
        // The track that is playing has a mark where its number is.
        let playing = track && p.flag("playing", false);
        if playing || !number.is_empty() {
            let w = (body * 1.6).round();
            if playing {
                self.icon("play", Rect::new(x + (w - body) / 2.0, middle(body), body, body), "playing");
            } else {
                self.text(number, "title", "hintText", Rect::new(x, middle(self.style("title").line), w, 0.0), 1, Align::Centre);
            }
            x += w + pad;
        }
        if let Some(look) = p.object("guideLook") {
            let h = r.h - 8.0;
            let w = (h * 16.0 / 9.0).round();
            self.guide_thumb(look, Rect::new(x, r.y + 4.0, w, h));
            x += w + pad;
        } else if let Some(m) = p.object("image").filter(|_| pictured) {
            let h = r.h - 8.0;
            let w = (h * m.int("width", 1) as f32 / m.int("height", 1).max(1) as f32).round();
            self.picture(p, "image", Rect::new(x, r.y + 4.0, w, h), self.theme.corner("thumb"), true);
            x += w + pad;
        } else if !p.text("icon").is_empty() {
            self.icon(p.text("icon"), Rect::new(x, middle(body), body, body), "icon");
            x += body + pad;
        }
        let length = p.num("durationSec").filter(|_| !track || list.flag("showDuration", true)).map(|d| clock(d as i64));
        let trailing = length.map_or_else(|| text_of(p, "trailing"), Cow::Owned);
        // A track's note, a short result such as "Done", stands before its length.
        // A row's short labels, such as "This one", stand there too.
        let labels: Vec<&str> = p.array("badges").iter().filter_map(Value::as_str).collect();
        for words in [trailing, if track { text_of(p, "note") } else { Cow::Owned(labels.join(" · ")) }] {
            if !words.is_empty() {
                let w = self.wide(&words, "caption").min(r.w / 3.0);
                self.text(words, "caption", "secondaryText", Rect::new(end - w, middle(small), w, 0.0), 1, Align::End);
                end -= w + pad;
            }
        }
        for a in objects(p, "actions") {
            let b = Press {
                part: a.text("label"),
                label: text_of(a, "label"),
                icon: a.text("icon"),
                style: Style::Ghost,
                action: action_of(a),
            };
            let (w, h) = (self.button_width(&b), self.button_height().min(r.h));
            self.button(b, Rect::new(end - w, middle(h), w, h));
            end -= w + pad;
        }
        let under = if track {
            // A song's own artist when it isn't the album's, whatever showArtist says.
            p.text(if list.flag("showArtist", false) { "artist" } else { "credit" })
        } else {
            [p.text("subtitle"), p.text("credit")].into_iter().find(|s| !s.is_empty()).unwrap_or("")
        };
        let mut words = Rect::new(x, 0.0, (end - x).max(1.0), 0.0);
        let own = if under.is_empty() { 0.0 } else { small };
        let wraps = !track && !dense && self.title_wraps() && r.h >= 2.0 * body + own + 4.0;
        let title_lines = if wraps { self.lines(p.text("title"), &self.style("body"), words.w).clamp(1, 2) } else { 1 };
        let tall = body * title_lines as f32 + own;
        // What the row has room for of an episode's synopsis.
        let room = ((r.h - tall - 12.0) / small).floor().clamp(0.0, 2.0) as u32;
        let about = if room > 0 { p.text("synopsis") } else { "" };
        let style = self.style("caption");
        let about_lines = if about.is_empty() { 0 } else { self.measure.measure(about, &style, words.w, room).lines };
        words.y = middle(tall + small * about_lines as f32);
        words.y += self.text(text_of(p, "title"), "body", "text", words, title_lines, Align::Start);
        words.y += self.text(under, "caption", "secondaryText", words, 1, Align::Start);
        self.text(about, "caption", "secondaryText", words, room, Align::Start);
        if let Some(f) = p.num("progress") {
            self.bar(f, Rect::new(x, r.y + r.h - 5.0, (end - x).max(1.0), 3.0));
        }
        if n.focus.is_some() || n.action.is_some() {
            self.stop("", r, corner, n.action.as_deref().map(Cow::Borrowed));
            if let (Some(o), Some(action)) = (self.out.as_mut(), action_in(p, "rename").filter(|_| track))
                && let Some(stop) = o.stops.len().checked_sub(1)
            {
                o.renames.push(Rename { stop, action });
            }
        }
        r.h
    }

    /// Where a tick box is that would be at `x`: in the middle of the room a press on it needs, in a row from `r.x` on.
    fn tick_at(&self, x: f32, r: Rect) -> f32 {
        let side = (self.style("body").line * 1.1).round();
        x.max(r.x + (self.window.min_target - side) / 2.0)
    }

    /// A track's tick box, at `x`: a stop of its own, which toggles it. Answers where it ends.
    fn tick(&mut self, n: &'d Node, on: bool, x: f32, r: Rect) -> f32 {
        let (p, x) = (&n.props, self.tick_at(x, r));
        let before = std::mem::replace(&mut self.part, "tick");
        let side = self.mark(false, on, true, x, r);
        self.part = before;
        let at = Rect::new(x, r.y + (r.h - side) / 2.0, side, side);
        let corner = self.theme.corner("field").min(side / 4.0);
        if let Some(i) = self.say("tick", "checkbox", &tick_label(&self.doc.meta.language, p), at, None, None)
            && let Some(o) = self.out.as_mut()
        {
            o.access[i].checked = Some(on);
        }
        // As tall as the row, so it is as easy to press as the row is.
        let around = ((self.window.min_target - side) / 2.0).max(4.0);
        self.stop("tick", Rect::new(at.x - around, r.y, side + 2.0 * around, r.h), corner, action_in(p, "toggle"));
        // What comes after it begins where a press on it ends.
        (at.x + side).max(at.x + side + around - self.space("s"))
    }

    /// A check's box or a radio's circle at `x`, ticked or filled when `set`. Answers its width.
    fn mark(&mut self, radio: bool, set: bool, on: bool, x: f32, r: Rect) -> f32 {
        let side = (self.style("body").line * 1.1).round();
        let at = Rect::new(x, r.y + (r.h - side) / 2.0, side, side);
        let corner = if radio { side / 2.0 } else { self.theme.corner("field").min(side / 4.0) };
        let (fill, edge) = (self.role(if on { "accent" } else { "fieldOutline" }), self.role("fieldOutline"));
        if set && !radio {
            self.fill(at, fill, corner);
            self.icon("check", at.inset(side * 0.12), "onAccent");
        } else {
            self.line(at, if set { fill } else { edge }, corner);
            if set {
                let dot = at.inset(side * 0.28);
                self.fill(dot, fill, dot.w / 2.0);
            }
        }
        side
    }

    fn tracks(&mut self, n: &'d Node, r: Rect) -> f32 {
        let h = self.row_height(!self.touch());
        let head = self.tick_all(n, r, h);
        head + self.track_rows(n, Rect { y: r.y + head, ..r }, h)
    }

    /// A list's own tick box, above its tracks: ticked when every track with a tick box is,
    /// mixed when some are. A row of its own, and a stop that runs the list's `tickAll`.
    fn tick_all(&mut self, n: &'d Node, r: Rect, h: f32) -> f32 {
        let Some(action) = action_in(&n.props, "tickAll") else { return 0.0 };
        let ticks: Vec<bool> = n
            .children
            .iter()
            .filter(|t| t.props.contains_key("toggle"))
            .filter_map(|t| t.props.get("checked").and_then(Value::as_bool))
            .collect();
        if ticks.is_empty() || !self.drawing() {
            return if ticks.is_empty() { 0.0 } else { h };
        }
        let (all, some) = (ticks.iter().all(|t| *t), ticks.iter().any(|t| *t));
        let mixed = some && !all;
        let before = std::mem::replace(&mut self.node, n);
        let pad = self.space("s");
        let row = Rect::new(r.x, r.y, r.w, h);
        let (x, corner) = (self.tick_at(r.x + pad, row), self.theme.corner("row"));
        self.tints(row, corner);
        let side = self.mark(false, all, true, x, row);
        let at = Rect::new(x, row.y + (h - side) / 2.0, side, side);
        if mixed {
            // A bar across a filled box: some, not all.
            let box_corner = self.theme.corner("field").min(side / 4.0);
            self.fill(at, self.role("accent"), box_corner);
            let bar = (side * 0.12).max(2.0).round();
            self.fill(Rect::new(at.x + side * 0.22, at.y + (side - bar) / 2.0, side * 0.56, bar), self.role("onAccent"), bar / 2.0);
        }
        let label = n.props.text_or("tickAllLabel", self.word("selectEveryTrack"));
        let words = Rect { x: at.x + side + pad, w: (r.w - (x - r.x) - side - 2.0 * pad).max(0.0), ..row };
        self.text(Cow::Borrowed(label), "body", "text", Rect { y: row.y + (h - self.style("body").line) / 2.0, ..words }, 1, Align::Start);
        if let Some(i) = self.say("tickAll", "checkbox", label, row, None, None)
            && let Some(o) = self.out.as_mut()
        {
            o.access[i].checked = Some(all);
            o.access[i].mixed = mixed;
        }
        self.stop("tickAll", row, corner, Some(action));
        self.node = before;
        h
    }

    fn track_rows(&mut self, n: &'d Node, r: Rect, h: f32) -> f32 {
        if n.props.int("discs", 0) < 2 {
            return self.rows(n, &n.children, r, h);
        }
        let (mut y, mut disc) = (r.y, 0);
        for (i, t) in n.children.iter().enumerate() {
            if t.props.int("disc", 1) != disc {
                disc = t.props.int("disc", 1);
                let at = Rect { y: y + self.space("s"), ..r };
                y += self.text(self.word_with("disc", &[("num", &disc.to_string())]), "title", "secondaryText", at, 1, Align::Start)
                    + 2.0 * self.space("s");
            }
            if self.drawing() && self.near(y, h) {
                self.one_card_row(t, n, Rect::new(r.x, y, r.w, h), [i + 1, n.children.len()]);
            }
            y += h;
        }
        y - r.y
    }

    // Larger sections.

    fn hero(&mut self, n: &'d Node, r: Rect) -> f32 {
        if n.props.text("style") == "continue" {
            return self.resume(n, r);
        }
        let full = Rect { x: 0.0, w: self.window.width, ..r };
        let size = n.props.object("size").map_or((16, 9), |s| (s.int("width", 16).max(1), s.int("height", 9)));
        // On a television's Home the first row under it is to be seen as well: its pictures, and where the page has the
        // height for them also the words under its cards.
        let home = self.tv() && self.doc.page.kind == "home";
        let most = self.window.height
            * if self.unsaid() {
                // As high as its words need, and never a strip.
                if self.low() {
                    0.3
                } else if self.large_home() {
                    0.38
                } else {
                    0.43
                }
            } else if home {
                0.5
            } else if self.compact() {
                0.7
            } else {
                0.8
            };
        // At the top of the page it runs up under a bar of the app's frame, and is that much taller.
        let under = if r.y <= 0.0 { (self.window.insets[0] - self.l.safe_area.top as f32).max(0.0) } else { 0.0 };
        let count = n.children.len();
        let w = if self.compact() { r.w } else { (r.w * 0.5).max(420.0).min(r.w) };
        // The dots of its slides, and what the app has to turn them and hold them still, are a row under the buttons.
        let (some, step) = (count > 1, self.space("s"));
        let control = if some { self.window.min_target.max(if self.tv() { 48.0 } else { 24.0 }) } else { 0.0 };
        // On a television they stand at the end of the buttons' own line: a remote passes over them, and the room is the
        // first row's.
        let inline = self.tv() && self.window.width > 700.0;
        let below = if inline {
            self.space(if self.unsaid() { "s" } else { "m" })
        } else if some {
            control + 2.0 * step
        } else {
            self.space("l")
        };
        // A narrow one shows some of its picture over the words, and a television's menu ends in a soft edge over them.
        let clear = if self.window.width <= 700.0 { 48.0 + if some { self.window.min_target } else { 0.0 } } else { 0.0 };
        let clear = clear + if self.tv() { self.space("l") * 1.5 } else { self.space("m") };
        // With large letters it grows, so what a slide says and its buttons never run out of it.
        let mut lines = if self.unsaid() { 0 } else { 3 };
        let words = loop {
            let high = |pen: &mut Self| {
                n.children.iter().map(|c| pen.hero_words(&c.props, Rect::new(r.x, 0.0, w, 0.0), lines, false)).fold(0.0, f32::max)
            };
            let words = high(self);
            // A low television's Home says less of the story, so that the first row is seen.
            if !home || lines == 0 || words + below + clear + under <= most {
                break words;
            }
            lines -= 1;
        };
        let most = if home && !self.unsaid() { most - under } else { most };
        let h = (full.w * size.1 as f32 / size.0 as f32).min(most).max(words + below + clear).round() + under;
        if !self.drawing() || count == 0 {
            return h;
        }
        let now = self.view.slides.get(&n.id).copied().unwrap_or(0) % count;
        let (slide, box_) = (&n.children[now], Rect { h, ..full });
        let before = (self.node, self.inside);
        let label = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(slide, Some(n)).label;
        self.inside = self.say("slide", "group", &label, box_, Some([now + 1, count]), None).or(self.inside);
        let p = &slide.props;
        if !self.picture(p, "image", box_, 0.0, true) {
            let ground = self.role("surface");
            self.fill(box_, ground, 0.0);
        }
        // The picture goes over into the page: its shade is the page's ground, so the words are in the page's colours,
        // light or dark. It is strongest where the words are.
        let ground = self.role("background");
        let faint = |alpha: u32| Colour(ground.0 & !255 | alpha);
        if self.compact() {
            // They meet on a whole pixel, so no line of the picture shows between them.
            // The shade is nearly whole by the middle of the title, so the words are read on any picture.
            let foot = r.y + h;
            let meet = (foot - words - below + self.space("m")).round();
            let top = (meet - 2.0 * self.space("l") - self.space("m")).max(r.y).floor();
            self.put(
                Rect { y: top, h: meet - top, ..box_ },
                When::Always,
                Paint::Fade { from: faint(0), to: faint(0xd9), down: true, corner: 0.0 },
            );
            self.put(
                Rect { y: meet, h: foot - meet, ..box_ },
                When::Always,
                Paint::Fade { from: faint(0xd9), to: ground, down: true, corner: 0.0 },
            );
        } else {
            let side = (r.x + w + self.space("l")).min(box_.w);
            self.put(Rect { w: side, ..box_ }, When::Always, Paint::Fade { from: faint(0xe6), to: faint(0xb3), down: false, corner: 0.0 });
            self.put(
                Rect { x: side, w: box_.w - side, ..box_ },
                When::Always,
                Paint::Fade { from: faint(0xb3), to: faint(0), down: false, corner: 0.0 },
            );
            self.put(
                Rect { y: r.y + h * 0.5, h: h * 0.5, ..box_ },
                When::Always,
                Paint::Fade { from: faint(0), to: ground, down: true, corner: 0.0 },
            );
        }
        // Not a hair of the picture is left along its foot.
        self.fill(Rect { y: r.y + h - 2.0, h: 2.0, ..box_ }, ground, 0.0);
        let foot = r.y + h - below;
        let mut at = Rect::new(r.x, 0.0, w, 0.0);
        let total = self.hero_words(p, at, lines, false);
        at.y = (foot - total).max(r.y + self.insets()[0]);
        self.hero_words(p, at, lines, true);
        (self.node, self.inside) = before;
        if count > 1 {
            let (ink, dim) = (self.role("text"), self.role("hintText"));
            let middle = if inline { foot - self.button_height() / 2.0 } else { r.y + h - step - control / 2.0 };
            for i in 0..count {
                let side = if i == now { 8.0 } else { 6.0 };
                let x = r.x + r.w - (count - i) as f32 * 14.0;
                self.fill(
                    Rect::new(x, middle - side / 2.0, side, side),
                    if i == now { ink } else { Colour(dim.0 & !255 | 128) },
                    side / 2.0,
                );
            }
        }
        h
    }

    /// A slide's facts, and the lines they may take: on a wide window one, without the last of them where they don't all
    /// fit. None is ever cut.
    fn whole_facts(&mut self, p: &Props, w: f32) -> (String, u32) {
        let mut facts: Vec<&str> = objects(p, "facts").map(|f| f.text("value")).collect();
        if self.compact() {
            return (facts.join(" · "), 2);
        }
        while facts.len() > 1 && self.wide(&facts.join(" · "), "caption") > w {
            facts.pop();
        }
        (facts.join(" · "), if facts.len() > 1 { 1 } else { 2 })
    }

    /// A slide's words and buttons. Drawn, or only measured.
    fn hero_words(&mut self, p: &'d Props, r: Rect, lines: u32, draw: bool) -> f32 {
        let kept = if draw { None } else { self.out.take() };
        let (mut y, gap) = (r.y, self.space("s"));
        if has_picture(p, "logo") {
            let h = (r.w * 0.3).min(140.0);
            self.picture(p, "logo", Rect { y, h, w: r.w * 0.8, ..r }, 0.0, false);
            y += h + gap;
        } else {
            let (title, mut style) = self.unbroken(text_of(p, "title"), "display", r.w, 2);
            // With large letters a phone's slide still has room for the picture.
            if self.compact() && style.size > 40.0 {
                (style.size, style.line) = (40.0, 46.0);
            }
            // Nor does a television's take the first row's.
            if self.tv() && style.size > 80.0 {
                (style.size, style.line) = (80.0, 88.0);
            }
            y += self.styled(title, style, "text", Rect { y, ..r }, 2, Align::Start) + gap;
        }
        // On a low television with large letters that line is the first row's.
        if !(self.large_home() && self.low()) {
            let (facts, most) = self.whole_facts(p, r.w);
            y += self.text(facts, "caption", "text", Rect { y, ..r }, most, Align::Start);
        }
        if lines > 0 {
            y += self.text(text_of(p, "synopsis"), "body", "text", Rect { y: y + gap, ..r }, lines, Align::Start) + gap;
        }
        y += gap + self.buttons(self.actions(p, true), Rect { y: y + gap, ..r });
        if !draw {
            self.out = kept;
        }
        y - r.y
    }

    /// The wash a header asks for (`ambient`): its cover's colour over the ground it stands on, as
    /// strong as leaves the words on it their contrast and never more than 16%. None for a person
    /// who asked for more contrast or less transparency, and none without a colour.
    fn wash(&self, p: &Props) -> Option<Colour> {
        if !p.flag("ambient", false) || self.window.high_contrast || self.window.reduce_transparency {
            return None;
        }
        let own = Colour::parse(p.text("accent"))?;
        let (ground, text, soft) = (self.role("background"), self.role("text"), self.role("secondaryText"));
        // Words keep what they need (4.5 to 1), or all they had where a theme gives them less.
        let keeps = |ink: Colour, on: Colour| ink.contrast(on) >= ink.contrast(ground).min(4.5);
        [0x29, 0x1f, 0x14, 0x0a].into_iter().map(|a| Colour(own.0 & !255 | a)).find(|w| {
            let on = w.over(ground);
            keeps(text, on) && keeps(soft, on)
        })
    }

    fn header(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let gap = self.space("s");
        let images = p.object("images");
        let has = |k: &str| images.is_some_and(|i| i.contains_key(k));
        let (backdrop, mut y) = (has("backdrop") && p.text("layout") != "poster", r.y);
        let mut words = r;
        // With no picture behind the words, the cover's colour: faint at the top, gone half a window down.
        if let Some(wash) = self.wash(p).filter(|_| !backdrop && self.drawing()) {
            let box_ = Rect::new(0.0, r.y, self.window.width, (self.window.height * 0.5).round());
            self.put(box_, When::Always, Paint::Fade { from: wash, to: Colour(wash.0 & !255), down: true, corner: 0.0 });
        }
        if let Some(i) = images.filter(|_| backdrop) {
            let w = self.window.width;
            let h = (w * 9.0 / 16.0).min(self.window.height * if self.compact() { 0.45 } else { 0.6 }).round();
            let box_ = Rect::new(0.0, r.y, w, h);
            self.picture(i, "backdrop", box_, 0.0, true);
            let ground = self.role("background");
            self.put(box_, When::Always, Paint::Fade { from: Colour(ground.0 & !255 | 64), to: ground, down: true, corner: 0.0 });
            if self.in_world() {
                // What is behind a world's pages comes back little by little under the picture, not at an edge.
                let under = Rect { y: box_.y + h, h: (h * 0.5).round(), ..box_ };
                self.put(under, When::Always, Paint::Fade { from: ground, to: Colour(ground.0 & !255), down: true, corner: 0.0 });
            }
            y += if self.compact() { h - gap } else { h * 0.45 };
        } else {
            y += self.insets()[0] + self.space("m");
        }
        let (top, mut foot) = (y, y);
        if let Some(i) = images.filter(|i| i.contains_key("poster")) {
            let m = i.object("poster");
            let shape = m.map_or("2/3", |m| m.text_or("aspect", "2/3"));
            let wide = !self.compact();
            let w = if wide {
                (r.w * 0.22).clamp(140.0, 320.0)
            } else if backdrop {
                0.0
            } else {
                (r.w * 0.45).min(220.0)
            };
            if w > 0.0 {
                let box_ = Rect::new(if wide { r.x } else { r.x + (r.w - w) / 2.0 }, y, w, aspect(w, shape));
                self.picture(i, "poster", box_, self.theme.corner("card"), true);
                foot = box_.y + box_.h;
                if wide {
                    let by = w + self.space("l");
                    (words.x, words.w) = (r.x + by, r.w - by);
                } else {
                    y = foot + self.space("m");
                }
            }
        }
        if let Some(i) = images.filter(|i| has_picture(i, "logo")) {
            let h = (words.w * 0.25).min(120.0);
            self.picture(i, "logo", Rect::new(words.x, y, (words.w * 0.6).min(480.0), h), 0.0, false);
            y += h + gap;
        } else {
            let (mut title, mut style) = self.unbroken(text_of(p, "title"), "pageTitle", words.w, 2);
            let mut lines = 2;
            if title != p.text("title") || self.lines(&title, &style, words.w) > lines {
                (title, style, lines) = self.fitted(text_of(p, "title"), "pageTitle", words.w, self.title_lines());
            }
            let h = self.styled(title, style, "text", Rect { y, ..words }, lines, Align::Start);
            self.say("heading", "heading 1", p.text("title"), Rect { y, h, ..words }, None, None);
            y += h;
        }
        let prose = Rect { w: words.w.min(self.style("body").size * 38.0), ..words };
        let (body, small, facts) = (self.style("body"), self.style("caption"), Cow::from(joined_facts(p)));
        let lines = self.lines(p.text("tagline"), &body, words.w).max(1);
        y += if p.text("tagline").is_empty() { 0.0 } else { under_title(&body) };
        y += self.styled(text_of(p, "tagline"), body, "secondaryText", Rect { y, ..words }, lines, Align::Start);
        let lines = self.lines(&facts, &small, words.w).max(2);
        y += gap + self.styled(facts, small, "secondaryText", Rect { y: y + gap, ..words }, lines, Align::Start);
        if let Some(f) = p.num("progress") {
            self.bar(f, Rect::new(words.x, y + gap, words.w.min(320.0), 4.0));
            y += gap + 4.0;
        }
        let h = self.title_buttons(self.actions(p, false), Rect { y: y + self.space("m"), ..words });
        y += if h > 0.0 { h + self.space("m") } else { 0.0 };
        y += self.overview(p, Rect { y: y + gap, ..prose }, gap);
        y.max(foot).max(top) - r.y
    }

    /// A title's overview: its first lines, and a button that shows the rest of a longer one.
    fn overview(&mut self, p: &'d Props, r: Rect, gap: f32) -> f32 {
        let (text, open) = (p.text("overview"), p.flag(OPEN, false));
        if text.is_empty() {
            return gap;
        }
        let long = self.measure.measure(text, &self.style("body"), r.w, OVERVIEW_LINES + 1).lines > OVERVIEW_LINES;
        let h = self.text(text, "body", "text", r, if open { u32::MAX } else { OVERVIEW_LINES }, Align::Start);
        // All of it is read out, also while only its first lines are seen.
        self.say("overviewText", "text", text, Rect { h, ..r }, None, None);
        if !long {
            return gap + h;
        }
        let part = "overview";
        let button = Press {
            part,
            label: self.word(if open { "showLess" } else { "readMore" }).into(),
            icon: "",
            style: Style::Secondary,
            action: Some(Cow::Owned(Action { kind: part.into(), to: self.node.id.clone(), ..Action::default() })),
        };
        let (wide, high) = (self.button_width(&button).min(r.w), self.button_height());
        self.button(button, Rect::new(r.x, r.y + h + gap, wide, high));
        if let Some(said) = self.out.as_mut().and_then(|o| o.access.iter_mut().rev().find(|a| a.part == part)) {
            said.expanded = Some(open);
        }
        gap + h + gap + high
    }

    fn tabs(&mut self, n: &'d Node, r: Rect) -> f32 {
        let line = self.style("title").line;
        let (cross, gap) = (n.component == "CrossBar", self.space("m"));
        let bar = (line + 20.0).max(if self.tv() { 66.0 } else { 44.0 }).max(self.window.min_target) + if cross { line * 1.5 } else { 0.0 };
        if self.drawing() {
            let mut x = r.x;
            let places: Vec<Rect> = n
                .children
                .iter()
                .map(|t| {
                    let w = (self.wide(t.props.text("label"), "title") + 24.0).max(self.window.min_target);
                    let at = Rect::new(x, r.y, w, bar);
                    x += w + gap / 2.0;
                    at
                })
                .collect();
            let edge = self.role("border");
            self.fill(Rect::new(r.x, r.y + bar - 1.0, r.w, 1.0), edge, 0.0);
            self.scroll(n, Rect::new(0.0, r.y, self.window.width, bar), x - gap / 2.0 + r.x, [0.0, f32::MAX], |pen| {
                for (i, (t, at)) in n.children.iter().zip(places).enumerate() {
                    pen.tab(t, n, at, cross, [i + 1, n.children.len()]);
                }
            });
        }
        let gap = self.space("m");
        let chosen = n.children.iter().find(|t| t.props.flag("selected", false));
        bar + gap + chosen.map_or(0.0, |t| self.stack(t, Rect { y: r.y + bar + gap, ..r }))
    }

    fn tab(&mut self, t: &'d Node, n: &'d Node, r: Rect, cross: bool, place: [usize; 2]) {
        let (before, line, on) = (self.node, self.style("title").line, t.props.flag("selected", false));
        self.node = t;
        let label = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(t, Some(n)).label;
        // Chosen is said as a state, not as words in the label.
        let label = label.strip_suffix(", selected").unwrap_or(&label).to_owned();
        if let Some(i) = self.say("", "tab", &label, r, Some(place), None)
            && let Some(o) = self.out.as_mut()
        {
            o.access[i].selected = on;
        }
        let corner = self.theme.corner("segment");
        self.tints(r, corner);
        let ink = if on { "selectedText" } else { "text" };
        let mut y = r.y + (r.h - line - if cross { line * 1.5 } else { 0.0 }).min(20.0f32.max(self.window.min_target - line)) / 2.0;
        if cross {
            let side = line * 1.3;
            self.icon(t.props.text_or("icon", "library"), Rect::new(r.x + (r.w - side) / 2.0, y, side, side), ink);
            y += line * 1.5;
        }
        self.text(text_of(&t.props, "label"), "title", ink, Rect { y, ..r }, 1, Align::Centre);
        if on {
            let accent = self.role("accent");
            self.fill(Rect::new(r.x, r.y + r.h - 3.0, r.w, 3.0), accent, 1.5);
        }
        self.stop("", r, corner, t.action.as_deref().map(Cow::Borrowed));
        self.node = before;
    }

    fn stack(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let tab = n.component == "Tab";
        let gap = if tab { self.section_gap() } else { self.space(p.text_or("gap", "m")) };
        if p.text("direction") == "row" {
            // A greeting that isn't shown leaves no gap before what stands beside it.
            let said = |c: &&Node| !c.hidden && !(self.unsaid() && self.greets(c));
            let shown: Vec<&'d Node> = n.children.iter().filter(said).collect();
            let widths: Vec<f32> = shown.iter().map(|c| self.natural(c, r.w)).collect();
            // What fits in one line is level by its middle where the page asks for it.
            let one = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32 <= r.w;
            if one && p.text("align") == "center" {
                let out = self.out.take();
                let mut highs = Vec::with_capacity(shown.len());
                for (c, w) in shown.iter().zip(&widths) {
                    highs.push(self.node(c, Some(n), Rect::new(r.x, r.y, *w, 0.0)));
                }
                self.out = out;
                let tall = highs.iter().copied().fold(0.0, f32::max);
                let mut x = r.x;
                for ((c, w), h) in shown.into_iter().zip(widths).zip(highs) {
                    self.node(c, Some(n), Rect::new(x, r.y + (tall - h) / 2.0, w, 0.0));
                    x += w + gap;
                }
                return tall;
            }
            let (mut x, mut y, mut tall) = (r.x, r.y, 0.0f32);
            for (c, w) in shown.into_iter().zip(widths) {
                if x > r.x && x + w > r.x + r.w {
                    (x, y, tall) = (r.x, y + tall + gap, 0.0);
                }
                tall = tall.max(self.node(c, Some(n), Rect::new(x, y, w, 0.0)));
                x += w + gap;
            }
            return y + tall - r.y;
        }
        let mut y = r.y;
        for c in &n.children {
            let h = self.node(c, Some(n), Rect { y, h: 0.0, ..r });
            y += if h > 0.0 { h + gap } else { 0.0 };
        }
        (y - gap - r.y).max(0.0)
    }

    /// How wide a node is in a row of its own kind.
    fn natural(&mut self, n: &'d Node, most: f32) -> f32 {
        let before = std::mem::replace(&mut self.node, n);
        let w = match n.component.as_str() {
            "Button" => {
                let b = self.lone_button(n);
                self.button_width(&b)
            }
            "Text" if self.greets(n) => self.greeting_width(n),
            "Text" => {
                let role = n.props.text_or("role", "body");
                self.wide(n.props.text("text"), role)
            }
            "Spacer" => self.space(n.props.text_or("size", "m")),
            "Image" => n.props.object("image").map_or(160.0, |i| (i.int("width", 160) / self.l.scale.max(1)) as f32).min(most / 3.0),
            _ => most.min(320.0),
        };
        self.node = before;
        w.min(most)
    }

    fn split(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let gap = self.space(p.text_or("gap", "l"));
        let below = match p.text_or("stackBelow", "medium") {
            "compact" => 0.0,
            "expanded" => 840.0,
            "large" => 1200.0,
            _ => 600.0,
        };
        if n.children.iter().filter(|c| !c.hidden).count() != 2 || (!self.tv() && self.window.width < below) {
            return self.stack(n, r);
        }
        let share = p.text("ratio").split_once(['/', ':']).and_then(|(a, b)| Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?)));
        let (a, b) = share.filter(|(a, b)| *a > 0.0 && *b > 0.0).unwrap_or((1.0, 1.0));
        let first = ((r.w - gap) * a / (a + b)).round();
        let left = self.node(&n.children[0], Some(n), Rect { w: first, ..r });
        let right = self.node(&n.children[1], Some(n), Rect { x: r.x + first + gap, w: r.w - gap - first, ..r });
        left.max(right)
    }

    fn widgets(&mut self, n: &'d Node, r: Rect) -> f32 {
        let columns = n.props.int("columns", 4).clamp(1, if self.compact() { 2 } else { 12 });
        let gap = self.gap();
        let cell = (r.w + gap) / columns as f32;
        let tall = if self.tv() { 300.0 } else { 200.0 };
        let span = |c: &Node| (c.props.int("w", 1).clamp(1, columns), c.props.int("h", 1).max(1));
        let mut foot = 0.0f32;
        if n.props.flag("flow", false) {
            // The cells follow each other, and those of a row share all of it by their widths: a
            // cell that isn't there leaves no hole, whatever the width.
            let (mut y, mut from) = (r.y, 0);
            while from < n.children.len() {
                let (mut to, mut used) = (from, 0);
                while to < n.children.len() && (to == from || used + span(&n.children[to]).0 <= columns) {
                    used += span(&n.children[to]).0;
                    to += 1;
                }
                let each = (r.w + gap) / used.max(1) as f32;
                let mut x = r.x;
                for c in &n.children[from..to] {
                    let w = span(c).0 as f32 * each - gap;
                    let at = Rect::new(x, y, w, tall);
                    if !self.drawing() || self.near(at.y, at.h) {
                        self.node(c, Some(n), at);
                    }
                    x += w + gap;
                }
                foot = y + tall;
                (y, from) = (y + tall + gap, to);
            }
            return (foot - r.y).max(0.0);
        }
        let (mut x, mut y) = (0, 0);
        for c in &n.children {
            let (w, h) = span(c);
            // Where there are fewer columns than the page was made for, cells follow each other.
            let (cx, cy) = if columns == n.props.int("columns", 4) {
                (c.props.int("x", 0), c.props.int("y", 0))
            } else {
                if x + w > columns {
                    (x, y) = (0, y + 1);
                }
                let at = (x, y);
                x += w;
                y += h - 1;
                at
            };
            let at =
                Rect::new(r.x + cx as f32 * cell, r.y + cy as f32 * (tall + gap), w as f32 * cell - gap, h as f32 * (tall + gap) - gap);
            if !self.drawing() || self.near(at.y, at.h) {
                self.node(c, Some(n), at);
            }
            foot = foot.max(at.y + at.h);
        }
        (foot - r.y).max(0.0)
    }

    fn widget(&mut self, n: &'d Node, r: Rect) -> f32 {
        let (pad, corner) = (self.space("m"), self.theme.corner("card"));
        let (ground, edge) = (self.role("background"), self.role("border"));
        self.put(r, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
        self.raise("raised");
        let at = r.inset(pad);
        let used = self.text(text_of(&n.props, "title"), "heading", "text", at, 1, Align::Start) + self.space("s");
        let room = Rect { y: at.y + used, h: (at.h - used).max(0.0), ..at };
        if n.props.text("kind") == "clock" {
            self.put(room, When::Always, Paint::View { name: "clock", library: "" });
            return r.h;
        }
        let row = self.row_height(true);
        let fit = (room.h / row).floor() as usize;
        for (i, c) in n.children.iter().enumerate().take(fit) {
            self.one_card_row(c, n, Rect::new(room.x, room.y + i as f32 * row, room.w, row), [i + 1, n.children.len()]);
        }
        r.h
    }

    /// A card as a row, for a place too small for pictures.
    fn one_card_row(&mut self, c: &'d Node, parent: &'d Node, r: Rect, place: [usize; 2]) {
        let before = (self.node, self.inside);
        self.node = c;
        let e = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(c, Some(parent));
        // One of a list, so a reader says which of how many; what it does is its stop's. The track
        // that is playing is the current one.
        if let Some(i) = self.say("", "listitem", &e.label, r, Some(place), e.progress)
            && let Some(o) = self.out.as_mut()
        {
            o.access[i].selected = e.playing;
        }
        self.row(c, Some(parent), r, true, parent.props.flag("playlistPictures", true));
        (self.node, self.inside) = before;
    }

    fn filters(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let mut list = Vec::new();
        let choice = |m: &'d Props| objects(m, "options").find(|o| o.text("value") == m.text("value")).map(|o| o.text("label"));
        if let Some(s) = p.object("sort").filter(|_| !self.docked("sort", p.text("target"))) {
            list.push(Press {
                part: "sort",
                label: self.word_with("sortBy", &[("value", choice(s).unwrap_or(""))]).into(),
                icon: "",
                style: Style::Secondary,
                action: None,
            });
        }
        // The dock's one button opens every filter.
        let apart = !self.docked("filter", p.text("target"));
        for f in objects(p, "fields").filter(|_| apart) {
            let label = choice(f).map_or_else(|| text_of(f, "label"), |c| format!("{}: {c}", f.text("label")).into());
            list.push(Press { part: f.text("id"), label, icon: "", style: Style::Secondary, action: None });
        }
        let gap = if list.is_empty() { 0.0 } else { self.space("s") };
        let h = self.buttons(list, r);
        let count = if self.docked_count(n).is_some() { Cow::Borrowed("") } else { text_of(p, "countText") };
        let used = self.text(count, "caption", "secondaryText", Rect { y: r.y + h + gap, ..r }, 1, Align::Start);
        h + if used > 0.0 { gap + used } else { 0.0 }
    }

    fn seasons(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let mut y = r.y + self.heading(p, r);
        let list: Vec<_> = objects(p, "seasons").collect();
        if list.len() > 1 {
            let press = |s: &'d Props| Press {
                part: s.text("url"),
                label: text_of(s, "title"),
                icon: "",
                style: if s.flag("selected", false) { Style::Chosen } else { Style::Secondary },
                action: None,
            };
            y += self.buttons(list.into_iter().map(press).collect(), Rect { y, ..r }) + self.space("m");
        }
        let at = Rect { y, ..r };
        let w = p.object("card").map_or(224, |c| c.int("width", 224)) as f32;
        y - r.y
            + match p.text("style") {
                "list" => self.rows(n, &n.children, at, self.row_height(false).max(w * 0.3)),
                _ if self.tv() => self.shelf(n, &n.children, "episode", w, true, at),
                _ => self.grid(n, &n.children, "episode", w, true, at),
            }
    }

    fn credits(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let mut y = r.y + self.heading(p, r);
        if matches!(n.state.as_str(), "empty" | "error") {
            return y - r.y + self.message(p, Rect { y, ..r }, n.state == "error");
        }
        // A long list of people has a box to find one of them by name, part or job.
        let findable = p.int("total", 0).max(n.children.len() as i64) > FIND_FROM;
        let query = if findable { p.text("query") } else { "" };
        let finding = !query.trim().is_empty();
        if findable {
            y += self.find_field("find", query, FIND_PEOPLE, Rect { y, ..r }) + self.space("s");
        }
        let w = p.object("card").map_or(120, |c| c.int("width", 120)) as f32;
        let mut rest = &n.children[..];
        let mut found = 0;
        for g in objects(p, "groups") {
            let (here, after) = rest.split_at((g.int("shown", 0).max(0) as usize).min(rest.len()));
            rest = after;
            let here: Vec<&'d Node> =
                here.iter().filter(|c| person_found(c.props.text("title"), c.props.text("subtitle"), query)).collect();
            if here.is_empty() && finding {
                continue;
            }
            found += here.len();
            let (label, style, lines) = self.fitted(text_of(g, "label"), "title", r.w, 2);
            y += self.styled(label, style, "secondaryText", Rect { y, ..r }, lines, Align::Start) + self.space("s");
            y += self.grid_of(n, &here, "person", w, true, Rect { y, ..r }) + self.space("m");
        }
        if finding {
            let words = match found {
                0 => "No one in the cast and crew matches.".to_owned(),
                found => format!("Matches: {found}"),
            };
            y += self.text(words, "caption", "secondaryText", Rect { y, ..r }, 2, Align::Start) + self.space("m");
        } else if let Some(m) = p.object("more") {
            let b = Press {
                part: "more",
                label: m.text_or("label", self.word("showAll")).into(),
                icon: "",
                style: Style::Secondary,
                action: None,
            };
            y += self.buttons(vec![b], Rect { y, ..r }) + self.space("m");
        }
        y - self.space("m") - r.y
    }

    fn banner(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let small = p.text("style") == "compact";
        let h = match (self.tv(), small) {
            (true, _) => 300.0,
            (_, true) => 96.0,
            _ => (r.w * 9.0 / 16.0).min(360.0),
        };
        if !self.drawing() {
            return h;
        }
        let (box_, corner, pad) = (Rect { h, ..r }, self.theme.corner("image"), self.space("m"));
        let pictured = self.picture(p, "image", box_, corner, true);
        if pictured {
            let shade = self.role("scrim");
            self.put(box_, When::Always, Paint::Fade { from: shade, to: Colour(shade.0 & !255 | 32), down: false, corner });
        } else {
            let (ground, edge) = (self.role("background"), self.role("border"));
            let ground = self.wash(p).map_or(ground, |wash| wash.over(ground));
            self.put(box_, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
        }
        let ink = |plain: &'static str| if pictured { "onImage" } else { plain };
        let w = (r.w - 2.0 * pad).min(if self.compact() { f32::MAX } else { 640.0 });
        let button = Some(text_of(p, "buttonLabel")).filter(|b| !b.is_empty() && !small);
        let words =
            self.style("heading").line + if p.contains_key("text") { self.style("body").line * if small { 1.0 } else { 2.0 } } else { 0.0 };
        let foot = if button.is_some() { self.button_height() + pad } else { 0.0 };
        let mut at = Rect::new(r.x + pad, (r.y + h - pad - foot - words).max(r.y + pad / 2.0), w, 0.0);
        at.y += self.text(text_of(p, "title"), "heading", ink("text"), at, 1, Align::Start);
        self.text(text_of(p, "text"), "body", ink("secondaryText"), at, if small { 1 } else { 2 }, Align::Start);
        self.stop("", box_, corner, n.action.as_deref().map(Cow::Borrowed));
        if let Some(label) = button {
            // The whole banner is the button; this shows what it says.
            let b = Press { part: "", label, icon: "", style: Style::Primary, action: None };
            let (w, bh) = (self.button_width(&b), self.button_height());
            let to = Rect::new(r.x + pad, r.y + h - pad - bh, w, bh);
            let fill = self.role("accent");
            self.fill(to, fill, self.theme.corner("button").min(bh / 2.0));
            let line = self.style("body").line;
            self.text(b.label, "body", "onAccent", Rect { y: to.y + (bh - line) / 2.0, ..to }, 1, Align::Centre);
        }
        h
    }

    fn prose(&mut self, p: &'d Props, r: Rect) -> f32 {
        let role = p.text_or("role", "body");
        let colour = if role == "caption" { "secondaryText" } else { "text" };
        let align = match p.text("align") {
            "center" => Align::Centre,
            "end" => Align::End,
            _ => Align::Start,
        };
        let most = p.int("maxLines", 0);
        let lines = if most > 0 { most as u32 } else { 200 };
        let width = if matches!(role, "body" | "caption") { r.w.min(self.style(role).size * 38.0) } else { r.w };
        let r = if align == Align::Start { Rect { w: width, ..r } } else { r };
        if p.text("format") != "markdown" {
            return self.text(text_of(p, "text"), role, colour, r, lines, align);
        }
        let mut y = r.y;
        for part in p.text("text").split("\n\n").map(str::trim).filter(|s| !s.is_empty()) {
            let marks = part.chars().take_while(|c| *c == '#').count();
            let role = match marks {
                0 => role,
                1 => "heading",
                _ => "title",
            };
            y += self.text(plain_text(part), role, colour, Rect { y, ..r }, lines, align) + self.space("s");
        }
        (y - self.space("s") - r.y).max(0.0)
    }

    fn notice(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let tone = match p.text("tone") {
            "success" => "success",
            "warning" => "warning",
            "danger" => "danger",
            _ => "info",
        };
        let mut buttons = Vec::new();
        if !p.text("buttonLabel").is_empty() {
            buttons.push(Press {
                part: "button",
                label: text_of(p, "buttonLabel"),
                icon: "",
                style: Style::Primary,
                action: n.action.as_deref().map(Cow::Borrowed),
            });
        }
        if let Some(d) = p.object("dismiss") {
            let mut a = Action::command(d.text("op"), "");
            a.params = d.object("params").cloned().unwrap_or_default();
            buttons.push(Press { part: "dismiss", label: text_of(d, "label"), icon: "", style: Style::Ghost, action: Some(Cow::Owned(a)) });
        }
        let (pad, side) = (self.space("m"), self.style("title").line);
        let in_ = Rect::new(r.x + 2.0 * pad + side, r.y + pad, r.w - 3.0 * pad - side, 0.0);
        // Its height is known only once its words are broken into lines, and its ground is drawn first.
        let kept = self.out.take();
        let words = self.notice_words(p, in_);
        let list: Vec<f32> = buttons.iter().map(|b| self.button_width(b)).collect();
        let rows = if list.is_empty() {
            0.0
        } else if list.iter().sum::<f32>() + self.space("s") * list.len() as f32 > in_.w + self.space("s") {
            list.len() as f32
        } else {
            1.0
        };
        let foot = if rows > 0.0 { pad + rows * (self.button_height() + self.space("s")) - self.space("s") } else { 0.0 };
        let h = words + foot + 2.0 * pad;
        self.out = kept;
        if self.drawing() {
            let (ground, ink, corner) = (self.role("background"), self.role(tone), self.theme.corner("card"));
            self.fill(Rect { h, ..r }, ground, corner);
            self.fill(Rect { w: 4.0, h, ..r }, ink, 2.0);
            let usual = if matches!(tone, "warning" | "danger") { "warning" } else { "info" };
            self.icon(p.text_or("icon", usual), Rect::new(r.x + pad, r.y + pad, side, side), tone);
            self.notice_words(p, in_);
            self.buttons(buttons, Rect { y: in_.y + words + pad, ..in_ });
        }
        h
    }

    fn notice_words(&mut self, p: &'d Props, r: Rect) -> f32 {
        let h = self.title(text_of(p, "title"), "title", "text", r, 2, Align::Start);
        h + self.text(text_of(p, "text"), "body", "secondaryText", Rect { y: r.y + h, ..r }, 12, Align::Start)
    }

    fn search(&mut self, p: &'d Props, r: Rect) -> f32 {
        let placeholder = p.text("placeholder");
        let placeholder = if placeholder.is_empty() { self.word("search") } else { placeholder };
        self.find_field("", p.text("query"), placeholder, r)
    }

    /// A box to type a search in. `part` names its stop: empty is a SearchBox, which is its own node and has its clear
    /// button from the app; a box inside another section says so here.
    fn find_field(&mut self, part: &'static str, typed: &'d str, placeholder: &'d str, r: Rect) -> f32 {
        let (h, line) = (self.button_height().max(44.0), self.style("body").line);
        let box_ = Rect { w: if self.touch() { r.w } else { r.w.min(560.0) }, h, ..r };
        let (ground, edge, corner) = (self.role("surface"), self.role("fieldOutline"), self.theme.corner("field"));
        self.put(box_, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
        let y = r.y + (h - line) / 2.0;
        self.icon("search", Rect::new(r.x + 12.0, y, line, line), "icon");
        let (text, ink) = if typed.is_empty() { (placeholder, "hintText") } else { (typed, "text") };
        // While it holds a search, a clear button at the far end takes it away.
        let clear = if typed.is_empty() { 0.0 } else { line + 12.0 };
        self.text(text, "body", ink, Rect::new(r.x + 20.0 + line, y, box_.w - 32.0 - line - clear, 0.0), 1, Align::Start);
        if !part.is_empty() {
            self.say(part, "searchbox", placeholder, box_, None, None);
        }
        let field = Rect { w: box_.w - if part.is_empty() { 0.0 } else { clear }, ..box_ };
        self.stop(part, field, corner, None);
        if !typed.is_empty() {
            self.icon("close", Rect::new(r.x + box_.w - 12.0 - line, y, line, line), "icon");
            if !part.is_empty() {
                let at = Rect::new(r.x + box_.w - h, r.y, h, h);
                self.say(FIND_CLEAR, "button", "Clear the search", at, None, None);
                self.stop(FIND_CLEAR, at, corner, None);
            }
        }
        h
    }

    fn code(&mut self, p: &'d Props, r: Rect) -> f32 {
        let side = match (self.tv(), p.text_or("size", "m")) {
            (true, "s") => 160.0,
            (true, "l") => 320.0,
            (true, _) => 240.0,
            (_, "s") => 140.0,
            (_, "l") => 280.0,
            _ => 200.0,
        };
        let box_ = Rect::new(r.x + (r.w - side) / 2.0, r.y, side, side);
        // Dark on light whatever the theme, with a quiet edge, so every camera reads it.
        self.fill(box_, Colour(0xffff_ffff), self.theme.corner("badge"));
        self.put(box_.inset(side / 12.0), When::Always, Paint::Code { value: p.text("value"), route: p.flag("isRoute", false) });
        let gap = self.space("s");
        side + gap + self.title(text_of(p, "label"), "caption", "secondaryText", Rect { y: r.y + side + gap, ..r }, 2, Align::Centre)
    }

    fn dock(&mut self, n: &'d Node, sheet: bool, side: bool) -> (f32, f32) {
        self.node = n;
        let (bh, pad) = (self.button_height(), self.space("s"));
        let buttons = n.children.iter().filter(|c| c.component != "KeyLegend" && !c.hidden);
        if side {
            // A column at the end edge: its buttons one under another, as wide as it is.
            let w = side_dock_width(self.l);
            let rows = buttons.clone().count() as f32;
            let h = pad + rows * (bh + pad);
            let whole = Rect::new(0.0, 0.0, w, h);
            let (ground, edge) = (self.role("background"), self.role("border"));
            self.fill(whole, ground, 0.0);
            self.fill(Rect { w: 1.0, ..whole }, edge, 0.0);
            self.inside = self.say("", "toolbar", n.props.text_or("title", self.word("options")), whole, None, None);
            if self.out.is_some() {
                for (k, c) in buttons.enumerate() {
                    self.node = c;
                    let r = Rect::new(pad, pad + k as f32 * (bh + pad), w - 2.0 * pad, bh);
                    let b = self.lone_button(c);
                    self.say("", "button", &b.label, r, None, None);
                    self.button(b, r);
                }
            }
            return (w, h);
        }
        let (x, w) = self.content();
        let drawn = self.out.is_some();
        // Where each button of a bar goes: how far along, and on which row, onto further rows when they don't fit.
        let mut places = Vec::new();
        let (mut along, mut row) = (0.0, 0);
        if !sheet {
            for c in buttons.clone() {
                let bw = self.natural(c, w);
                if along > 0.0 && along + bw > w + 0.5 {
                    (along, row) = (0.0, row + 1);
                }
                places.push((along, row, bw));
                along += bw + pad;
            }
            self.node = n;
        }
        let band = self.band().filter(|_| places.is_empty() && !sheet);
        // A television's keys reach a little into what is kept free at the foot, where that is more than they need.
        let free = self.window.height * HINTS_FOOT;
        let floating = self.tv() && !self.in_world() && !sheet;
        let low = if floating && places.is_empty() && self.window.insets[2] <= self.l.safe_area.bottom as f32 {
            (self.insets()[2] - free).max(0.0).round()
        } else {
            0.0
        };
        let h = if sheet {
            (pad + buttons.clone().count() as f32 * (bh + pad) + self.insets()[2]).max(bh + 2.0 * pad)
        } else if floating && places.is_empty() {
            (self.style("caption").line + 12.0).max(HINTS).max(self.window.min_target) - low
        } else if places.is_empty() {
            // Keys alone: a bar as high as they are, or as the menu they stand beside.
            let run = n.children.iter().any(|c| objects(&c.props, "entries").any(|e| e.contains_key("run")));
            (self.style("caption").line + 2.0 * pad)
                .max(if run { self.window.min_target } else { 0.0 })
                .max(band.map_or(0.0, |[high, _]| high))
        } else {
            let rows = (row + 1) as f32;
            (self.l.dock.height as f32).max(rows * bh + (rows + 1.0) * pad)
        };
        // A television's bar stands on the page's own ground: in a light theme a raised one is a white band.
        let ground = if self.tv() { self.theme.colour("bg") } else { self.role("background") };
        let edge = self.role("border");
        let whole = Rect::new(0.0, 0.0, self.window.width, h);
        if self.in_world() && !sheet {
            // At a world's foot the page fades out above the keys and the buttons, so their words are on its colour.
            let ground = self.theme.colour("bg");
            // Beside the menu it does so in the room the page keeps from it, never over what is in view.
            let high = if band.is_some() || !places.is_empty() { self.space("s") } else { h };
            let fade = Rect { y: -high, h: high, ..whole };
            self.put(fade, When::Always, Paint::Fade { from: Colour(ground.0 & !255), to: ground, down: true, corner: 0.0 });
            // Buttons stand above the menu, which has the safe area.
            let under = if places.is_empty() { self.l.safe_area.bottom as f32 } else { 0.0 };
            self.fill(Rect { h: h + under, ..whole }, ground, 0.0);
        } else if floating {
            // No bar: the page goes out into its own ground, which is whole behind the words and down to the edge.
            let soft = self.dock_fade();
            let ground = Colour(ground.0 | 255);
            let fade = Rect { y: -soft, h: soft, ..whole };
            if crate::guide::leading_guide(self.doc).is_some() {
                // Under a guide's last whole channel, nothing of the next one.
                self.fill(fade, ground, 0.0);
            } else {
                self.put(fade, When::Always, Paint::Fade { from: Colour(ground.0 & !255), to: ground, down: true, corner: 0.0 });
            }
            self.fill(Rect { h: h + self.insets()[2], ..whole }, ground, 0.0);
        } else {
            self.fill(whole, ground, 0.0);
            self.fill(Rect { h: 1.0, ..whole }, edge, 0.0);
        }
        self.inside = self.say("", "toolbar", n.props.text_or("title", self.word("options")), whole, None, None);
        let rows = places.last().map_or(1, |p| p.1 + 1) as f32;
        let first = (h - rows * bh - (rows - 1.0) * pad) / 2.0;
        let mut bx = x;
        for (k, c) in buttons.enumerate() {
            let at = match places.get(k) {
                Some(&(along, row, bw)) => Rect::new(x + along, first + row as f32 * (bh + pad), bw, bh),
                None => Rect::new(x, pad + k as f32 * (bh + pad), w, bh),
            };
            bx = if sheet { x } else { at.x + at.w + pad };
            if drawn {
                self.node = c;
                let b = self.lone_button(c);
                self.say("", "button", &b.label, at, None, None);
                self.button(b, at);
            }
        }
        fn bar(n: &Node) -> Option<&Node> {
            if n.component == "FilterBar" { Some(n) } else { n.children.iter().find_map(bar) }
        }
        let counted = bar(&self.doc.root).filter(|_| !places.is_empty()).and_then(|b| Some((b, self.docked_count(b)?)));
        if let Some((from, count)) = counted.filter(|(_, count)| !count.is_empty()) {
            self.node = from;
            let (line, wide) = (self.style("caption").line, self.wide(count, "caption"));
            if bx + wide <= x + w {
                let y = first + (rows - 1.0) * (bh + pad) + (bh - line) / 2.0;
                self.text(count, "caption", "secondaryText", Rect::new(bx, y, wide, 0.0), 1, Align::Start);
                bx += wide + pad;
            }
        }
        if let Some(k) = n.children.iter().find(|c| c.component == "KeyLegend").filter(|_| !sheet) {
            self.node = k;
            let mut end = x + w;
            let bx = band.map_or(bx, |[_, from]| from);
            let line = self.style("caption").line;
            let entries: Vec<_> = objects(&k.props, "entries").collect();
            let count = entries.len();
            for (i, e) in entries.into_iter().enumerate().rev() {
                let run = action_in(e, "run");
                // One that can be pressed has the room for it.
                let least = if run.is_some() { self.window.min_target } else { 0.0 };
                let wide = self.wide(e.text("label"), "caption").max(least - line - 12.0);
                if end - wide - line - pad < bx {
                    break;
                }
                // Beside the last row of buttons.
                let y = if places.is_empty() { (h + low - line) / 2.0 } else { first + (rows - 1.0) * (bh + pad) + (bh - line) / 2.0 };
                self.text(text_of(e, "label"), "caption", "text", Rect::new(end - wide, y, wide, 0.0), 1, Align::Start);
                self.put(
                    Rect::new(end - wide - line - 4.0, y, line, line),
                    When::Always,
                    Paint::View { name: "key", library: e.text("action") },
                );
                if let Some(run) = run {
                    // The page's own key, which a pointer can press here.
                    let high = (line + 8.0).max(least);
                    let at = Rect::new(end - wide - line - 8.0, y + (line - high) / 2.0, wide + line + 12.0, high);
                    self.tints(at, 4.0);
                    self.say(e.text("action"), "button", e.text("label"), at, Some([i + 1, count]), None);
                    self.stop(e.text("action"), at, 4.0, Some(run));
                }
                end -= wide + line + 4.0 + pad * 2.0;
            }
        }
        (self.window.width, h)
    }
}

/// Whether lines break between any two of these: Thai, Lao, Burmese, Khmer, Chinese, Japanese and Korean have no spaces
/// between words, or need none.
fn spaceless(c: char) -> bool {
    matches!(u32::from(c), 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x2_0000..=0x3_FFFF)
}

/// What parts a word between letters.
const DASHES: [char; 4] = ['-', '\u{2010}', '–', '—'];

/// Whether some of these rows have a control to change.
fn has_controls(rows: &[Node]) -> bool {
    rows.iter().any(|c| c.props.object("control").is_some())
}

/// What a line may not break inside of, each with where it starts in the text: the words, and the parts of one with
/// hyphens or dashes between letters.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut from = 0;
    let mut rest = text.char_indices().peekable();
    let mut before = ' ';
    std::iter::from_fn(move || {
        while let Some((at, c)) = rest.next() {
            let last = std::mem::replace(&mut before, c);
            let next = rest.peek().map(|(_, c)| *c);
            let gap = c.is_whitespace() || spaceless(c);
            let dash = DASHES.contains(&c) && last.is_alphanumeric() && next.is_some_and(char::is_alphabetic);
            if gap || dash {
                let word = (from, &text[from..if dash { at + c.len_utf8() } else { at }]);
                from = at + c.len_utf8();
                if !word.1.is_empty() {
                    return Some(word);
                }
            }
        }
        let word = (from, &text[from..]);
        from = text.len();
        (!word.1.is_empty()).then_some(word)
    })
}

/// The icon a slot's mark is drawn with.
fn slot_mark(flag: &str) -> Option<&'static str> {
    Some(match flag {
        "new" => "sparkles",
        "live" => "live",
        "recording" => "record",
        "reminder" => "clock",
        "favourite" => "star",
        "encrypted" => "warning",
        _ => return None,
    })
}

/// The step from a title to the words under it, which grows with them.
fn under_title(words: &TextStyle) -> f32 {
    (words.size * 0.32).round().max(4.0)
}

/// What is on now or next, by its title.
fn within<'d>(p: &'d Props, key: &str) -> Cow<'d, str> {
    p.object(key).map(|m| text_of(m, "title")).unwrap_or_default()
}

/// Whether a style's cards are clearly wider than high.
fn wide(style: &crate::catalogue::CardStyleSpec) -> bool {
    aspect(100.0, &style.aspect) < 80.0
}

fn over_picture(style: &str) -> bool {
    matches!(style, "tile" | "plate" | "block")
}

fn aspect(w: f32, shape: &str) -> f32 {
    crate::aspect_height(w.round() as i64, shape) as f32
}

fn joined_facts(p: &Props) -> String {
    objects(p, "facts").map(|f| f.text("value")).collect::<Vec<_>>().join(" · ")
}

/// What stands for a title that has neither a picture nor an icon of its own, by its kind.
fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "movie" => "movie",
        "show" | "season" | "episode" => "show",
        "video" => "video",
        "disc" => "disc",
        "album" => "album",
        "artist" => "artist",
        "track" => "music",
        "book" => "book",
        "audiobook" => "audiobook",
        "podcast" => "podcast",
        "game" => "game",
        "photo" => "photo",
        "collection" => "collection",
        "person" => "user",
        "recording" => "record",
        "channel" => "live",
        _ => "library",
    }
}

#[cfg(test)]
mod find_tests {
    use super::person_found;

    #[test]
    fn a_person_is_found_by_their_name_or_part_in_any_order() {
        assert!(person_found("Sam Rivers", "The Keeper", ""));
        assert!(person_found("Sam Rivers", "The Keeper", "keeper sam"));
        assert!(!person_found("Sam Rivers", "The Keeper", "sam director"));
    }
}
