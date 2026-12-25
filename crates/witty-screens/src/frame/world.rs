// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The frame of a module's world: the way back to the server at the start of the top edge, the
//! world's name beside it, and the world's menu, a dock of round buttons unless the world says
//! otherwise. Everything stands on a surface of its own over the page, inside a column in the
//! middle of a wide window, and the way back is in the same place in every world.

use super::{Brush, Frame, NAV, heavy, mix, style, target};
use crate::scene::{Align, Colour, Paint, Rect, Scene, TextMeasure, TextStyle, Theme, Towards, View, When, Window};
use crate::{Action, DockEntry, Document, Focus, FrameState, Layout, WorldShell};
use std::borrow::Cow;

/// The widest the row at the top is: the same in every world, so the way back never moves.
const COLUMN: f32 = 1600.0;
/// The node of the way back, and its part.
const WAY_BACK: &str = "frame.world";
const LEAVES: &str = "worldBack";

/// How small the names under a phone's tabs may get to be whole, against their usual size.
const LEAST_TAB: f32 = 0.84;

/// How a world's menu is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nav {
    /// Round buttons with their names under them, at the foot.
    Dock,
    /// A phone's tabs, as wide as the window.
    Tabs,
    /// Names beside icons, under the top row.
    Top,
    /// Round buttons with their names under them, down the side.
    Rail,
    /// Names beside icons, down the side.
    Side,
}

/// A menu that shares one band at the foot with a page's keys, where a screen is seen from afar: round buttons in the
/// middle, the current one with its name beside its icon.
#[derive(Debug, Clone, Copy)]
struct Band {
    /// How high and wide a button is.
    d: f32,
    pad: f32,
    gap: f32,
    /// How wide the current entry is.
    named: Option<f32>,
    size: [f32; 2],
}

impl Band {
    /// `wide` is how wide the current entry's name is, `line` how high the line it is on.
    fn new(menu: &[DockEntry], d: f32, line: f32, [pad, gap]: [f32; 2], room: f32, wide: impl FnOnce(&str) -> f32) -> Self {
        let n = menu.len() as f32;
        let plain = n * d + (n - 1.0).max(0.0) * gap + pad;
        let named = menu.iter().find(|e| e.current).map(|e| line + pad * 4.0 + wide(&e.label).min(d * 5.0));
        let named = named.filter(|w| plain - d + w <= room);
        Self { d, pad, gap, named, size: [plain + named.map_or(0.0, |w| w - d), d + pad] }
    }

    /// Where an entry is in a band that begins there.
    fn cell(&self, menu: &[DockEntry], i: usize, bar: Rect) -> Rect {
        let wide = |e: &DockEntry| self.named.filter(|_| e.current).unwrap_or(self.d);
        let before: f32 = menu[..i].iter().map(|e| wide(e) + self.gap).sum();
        Rect::new(bar.x + self.pad / 2.0 + before, bar.y + self.pad / 2.0, wide(&menu[i]), self.d)
    }
}

/// How wide and high the band of a world's menu is, for the page whose keys stand beside it.
pub(crate) fn band_of(l: &Layout, theme: &Theme, window: &Window, menu: &[DockEntry], measure: &mut dyn TextMeasure) -> [f32; 2] {
    let label = style(l, theme, window, "body", false);
    let label = TextStyle { weight: label.weight.max(style(l, theme, window, "title", true).weight), ..label };
    let d = target(&l.form_factor, label.line, 1.0, window).max(44.0);
    let room = window.width - (l.safe_area.left + l.safe_area.right) as f32;
    let wide = |text: &str| measure.measure(text, &label, f32::INFINITY, 1).width.ceil();
    Band::new(menu, d, label.line, [l.space("s") as f32, l.space("xs") as f32], room, wide).size
}

/// One entry of the menu.
#[derive(Debug, Clone, Default)]
struct Cell {
    /// All of it.
    at: Rect,
    /// What is filled while it is the current one.
    pad: Rect,
    icon: Rect,
    /// Where its name is, when there is room for it.
    label: Option<Rect>,
    /// Where its name comes up over the menu while it has focus, when it isn't there already.
    tip: Option<Rect>,
}

/// The way back's place and words: what is before the server's name and after it.
#[derive(Debug, Clone, Default)]
struct Back {
    at: Rect,
    arrow: Rect,
    before: String,
    after: String,
    before_at: Rect,
    name_at: Option<Rect>,
    after_at: Rect,
    label: String,
}

/// A world's frame, laid out for one window. Places are read from the left.
pub(super) struct WorldFrame {
    shell: WorldShell,
    nav: Nav,
    back: Option<Back>,
    /// The world's icon and name, and whether there is room for the name.
    title: Option<(Rect, bool)>,
    clock: Option<Rect>,
    bar: Rect,
    /// The menu and the page's keys share one band.
    band: bool,
    /// The names under a phone's tabs.
    tab: TextStyle,
    cells: Vec<Cell>,
    /// The page's insets: top, end, bottom, start.
    insets: [f32; 4],
    actions: Vec<Action>,
    leave: Action,
    /// The way back's, then the menu's.
    focus: [Vec<Focus>; 2],
}

impl<'d> Frame<'d> {
    /// Lays a world's frame out, once the rest of the frame knows its type and the server's name.
    pub(super) fn world_frame(&self, shell: &WorldShell, nav: &str, measure: &mut dyn TextMeasure) -> WorldFrame {
        let (w, h) = (self.window.width, self.window.height);
        let [st, se, sb, ss] = self.safe();
        let (pad, gap, xs) = (self.pad, self.gap, self.row_gap);
        let phone = w < 600.0;
        // Where no edge of the screen is kept clear already, a window has room around what stands in it.
        let margin = if self.l.safe_area.left > 0 {
            0.0
        } else if phone {
            gap
        } else {
            gap * 2.0
        };
        let room = (w - ss - se - 2.0 * margin).max(1.0);
        let column = if self.tv { room } else { room.min(COLUMN) };
        let x0 = ss + margin + (room - column) / 2.0;
        let mut wide = |text: &str, s: &TextStyle| measure.measure(text, s, f32::INFINITY, 1).width.ceil();
        let label = self.ty.label;

        // The row at the top: the way back, the world's name, the time.
        let rh = self.bh.max(40.0);
        let y0 = st
            + if self.l.safe_area.top > 0 {
                0.0
            } else if phone {
                pad.max(xs)
            } else {
                gap
            };
        let ends = pad * 1.5;
        // The time keeps its corner: the way back's name has what that leaves.
        let timed = if self.clock_w > 0.0 { self.clock_w + 2.0 * ends + gap } else { 0.0 };
        let beside = (column - timed).max(1.0);
        let back = shell.back.as_ref().map(|b| {
            let name = self.server.name.as_str();
            let (before, after) = match b.label.split_once(name).filter(|_| !name.is_empty()) {
                Some((before, after)) => (before.to_owned(), Some(after.to_owned())),
                None => (b.label.clone(), None),
            };
            let named = after.is_some();
            let after = after.unwrap_or_default();
            let arrow = wide("←", &label).max(label.size);
            // Words that end in a space keep it: it is what parts them from the name.
            let space = |s: &str, end: bool| {
                let has = if end { s.ends_with(' ') } else { s.starts_with(' ') };
                if has { label.size * 0.3 } else { 0.0 }
            };
            let bw = if before.trim().is_empty() { 0.0 } else { wide(before.trim(), &label) + 1.0 } + space(&before, true);
            let aw = if after.trim().is_empty() { 0.0 } else { wide(after.trim(), &label) + 1.0 } + space(&after, false);
            let fixed = ends * 2.0 + arrow + pad + bw + aw;
            let (nw, nh) = if named { self.name_size((beside - fixed).max(0.0), rh) } else { (0.0, rh) };
            let high = rh.max(nh);
            let at = Rect::new(x0, y0, (fixed + nw).min(beside), high);
            let mut x = x0 + ends;
            let mut next = |w: f32| {
                let r = Rect::new(x, y0, w, high);
                x += w;
                r
            };
            let arrow = next(arrow);
            next(pad);
            let before_at = next(bw);
            let name_at = named.then(|| next(nw));
            let after_at = next(aw);
            Back { at, arrow, before: before.trim().into(), after, before_at, name_at, after_at, label: b.label.clone() }
        });
        let rh = back.as_ref().map_or(rh, |b| b.at.h);
        let start = back.as_ref().map_or(x0, |b| b.at.right() + gap);
        let clock = (self.clock_w > 0.0).then(|| {
            let cw = self.clock_w + 2.0 * ends;
            Rect::new(x0 + column - cw, y0, cw, rh)
        });
        let end = clock.map_or(x0 + column, |c| c.x - gap);
        let title_w = wide(&shell.title, &self.ty.name) + label.line + pad + 2.0 * ends;
        let title = [(title_w, true), (rh, false)].into_iter().find(|(tw, _)| start + tw <= end + 0.5).map(|(tw, named)| {
            let middle = (w - tw) / 2.0;
            let x = if back.is_none() {
                x0
            } else if middle >= start && middle + tw <= end && w >= 600.0 {
                middle
            } else {
                end - tw
            };
            (Rect::new(x, y0, tw, rh), named)
        });
        let under = y0 + rh + gap;

        // The menu.
        let n = shell.menu.len();
        let afar = self.tv || self.l.safe_area.bottom > 0;
        let foot = h
            - sb
            - if afar {
                if nav == "bottomTabs" { self.keys_h() } else { 0.0 }
            } else if phone {
                pad
            } else {
                gap
            };
        let small = heavy(&self.ty.small, &self.ty);
        let d = self.bh.max(44.0);
        let small_w: Vec<f32> = shell.menu.iter().map(|e| wide(&e.label, &small)).collect();
        let long_w: Vec<f32> = shell.menu.iter().map(|e| wide(&e.label, &heavy(&label, &self.ty))).collect();
        let most = |l: &[f32]| l.iter().copied().fold(0.0, f32::max);
        let down = h - under - sb - gap;
        let mut kind = match nav {
            "bottomTabs" => Nav::Tabs,
            "topTabs" => Nav::Top,
            "rail" => Nav::Rail,
            "sidebar" => Nav::Side,
            _ => Nav::Dock,
        };
        // A column too high for the window is a dock.
        let round_h = d + xs + small.line + 2.0 * pad;
        if (kind == Nav::Rail && n as f32 * round_h + 2.0 * pad > down) || (kind == Nav::Side && n as f32 * (d + xs) + 2.0 * pad > down) {
            kind = Nav::Dock;
        }
        // Round buttons, each with its name under it, all as wide.
        let round = |at: Rect, named: bool| {
            let pad_ = Rect::new(at.x + (at.w - d) / 2.0, at.y + pad * 0.75, d, d);
            Cell {
                at,
                pad: pad_,
                icon: pad_.inset(d * 0.26),
                label: named.then(|| Rect::new(at.x, pad_.bottom() + xs, at.w, small.line)),
                tip: None,
            }
        };
        // A name beside its icon.
        let line = label.line;
        let beside = |at: Rect, named: bool| {
            let ix = if named { at.x + ends } else { at.x + (at.w - line) / 2.0 };
            let words = Rect::new(ix + line + pad, at.y, (at.right() - ix - line - pad - ends).max(0.0), at.h);
            Cell { at, pad: at, icon: Rect::new(ix, at.y + (at.h - line) / 2.0, line, line), label: named.then_some(words), tip: None }
        };
        let band = kind == Nav::Dock && afar && n > 0;
        // The names under tabs get a little smaller when that is what it takes for all of them to be whole.
        let tab_w = ((room - pad) / n.max(1) as f32).min(168.0);
        let mut tab = self.ty.tab;
        let mut fits = |style: &TextStyle| shell.menu.iter().all(|e| wide(&e.label, &heavy(style, &self.ty)) <= tab_w - 2.0);
        while !fits(&tab) && tab.size - 0.5 >= self.ty.tab.size * LEAST_TAB {
            tab.size -= 0.5;
        }
        let whole = fits(&tab);
        let (bar, cells): (Rect, Vec<Cell>) = if n == 0 {
            let y = if kind == Nav::Dock || kind == Nav::Tabs { foot } else { under };
            (Rect::new(x0, y, 0.0, 0.0), Vec::new())
        } else {
            match kind {
                Nav::Dock if band => {
                    let most = w - (self.l.safe_area.left + self.l.safe_area.right) as f32;
                    let b = Band::new(&shell.menu, d, line, [pad, xs], most, |text| wide(text, &heavy(&label, &self.ty)));
                    let [bw, bh] = b.size;
                    let bar = Rect::new((w + ss - se - bw) / 2.0, foot - bh, bw, bh);
                    let cell = |i: usize| {
                        let at = b.cell(&shell.menu, i, bar);
                        let named = shell.menu[i].current && b.named.is_some();
                        let tw = long_w[i] + 2.0 * ends;
                        let x = (at.x + (at.w - tw) / 2.0).min(w - se - tw).max(ss);
                        let tip = Rect::new(x, bar.y - xs - line - pad, tw, line + pad);
                        Cell { tip: (!named).then_some(tip), ..beside(at, named) }
                    };
                    (bar, (0..n).map(cell).collect())
                }
                Nav::Dock => {
                    let whole = most(&small_w).max(d) + 2.0 * pad;
                    let named = whole * n as f32 + 2.0 * pad <= column;
                    let cw = if named { whole.max(d * 1.5) } else { d + xs };
                    let cw = cw.min((column - 2.0 * pad) / n as f32);
                    let ch = if named { round_h } else { d + 1.5 * pad };
                    let bar = Rect::new((w + ss - se - cw * n as f32) / 2.0 - pad, foot - ch, cw * n as f32 + 2.0 * pad, ch);
                    (bar, (0..n).map(|i| round(Rect::new(bar.x + pad + i as f32 * cw, bar.y, cw, ch), named)).collect())
                }
                Nav::Tabs => {
                    let cw = tab_w;
                    let icon = self.ty.tab_icon;
                    let ch = (pad * 1.5 + icon + pad + xs + self.ty.tab.line).max(56.0).max(self.window.min_target);
                    let bar = Rect::new((w - cw * n as f32 - pad) / 2.0, foot - ch, cw * n as f32 + pad, ch);
                    let cell = |i: usize| {
                        let at = Rect::new(bar.x + pad / 2.0 + i as f32 * cw, bar.y, cw, ch);
                        let content = icon + pad + xs + self.ty.tab.line;
                        let top = at.y + (ch - content) / 2.0;
                        let pw = (icon * 2.4).min(cw - 4.0);
                        let pill = Rect::new(at.x + (cw - pw) / 2.0, top, pw, icon + pad);
                        let ir = Rect::new(at.x + (cw - icon) / 2.0, top + pad / 2.0, icon, icon);
                        // Where they aren't all whole the current one alone says its name, over the room of the others.
                        let lw = if whole { cw - 2.0 } else { long_w[i].min(bar.w - 2.0 * pad) };
                        let x = (at.x + (cw - lw) / 2.0).min(bar.right() - pad - lw).max(bar.x + pad);
                        let x = if whole { at.x + 1.0 } else { x };
                        Cell {
                            at,
                            pad: pill,
                            icon: ir,
                            label: (whole || shell.menu[i].current).then(|| Rect::new(x, pill.bottom() + xs, lw, self.ty.tab.line)),
                            tip: None,
                        }
                    };
                    (bar, (0..n).map(cell).collect())
                }
                Nav::Top => {
                    let whole: Vec<f32> = long_w.iter().map(|l| l + line + pad + 2.0 * ends).collect();
                    let named = whole.iter().sum::<f32>() + pad <= column;
                    let widths: Vec<f32> = whole
                        .iter()
                        .zip(&shell.menu)
                        .map(|(l, e)| if named || (e.current && *l + n as f32 * d < column) { *l } else { d })
                        .collect();
                    let bw = widths.iter().sum::<f32>() + pad;
                    let bar = Rect::new((w - bw) / 2.0, under, bw, d + pad);
                    let mut x = bar.x + pad / 2.0;
                    let cell = |(cw, e): (f32, &crate::DockEntry)| {
                        let at = Rect::new(x, bar.y + pad / 2.0, cw, d);
                        x += cw;
                        beside(at, named || (e.current && cw > d))
                    };
                    (bar, widths.iter().copied().zip(&shell.menu).map(cell).collect())
                }
                Nav::Rail => {
                    let cw = (most(&small_w) + 2.0 * pad).clamp(d + 2.0 * pad, 160.0);
                    let bh = round_h * n as f32 + pad;
                    let bar = Rect::new(x0, under + (down - bh).max(0.0) / 2.0, cw, bh);
                    (bar, (0..n).map(|i| round(Rect::new(bar.x, bar.y + pad / 2.0 + i as f32 * round_h, cw, round_h), true)).collect())
                }
                Nav::Side => {
                    let cw = (most(&long_w) + line + pad + 2.0 * ends + 2.0 * pad).clamp(200.0, (column * 0.4).max(200.0));
                    let step = d + xs;
                    let bar = Rect::new(x0, under, cw, step * n as f32 - xs + 2.0 * pad);
                    let at = |i: usize| Rect::new(bar.x + pad, bar.y + pad + i as f32 * step, cw - 2.0 * pad, d);
                    (bar, (0..n).map(|i| beside(at(i), true)).collect())
                }
            }
        };

        // What is left for the page: its content in the middle, no wider than the world says.
        let width = if self.tv { room } else { (shell.width as f32).clamp(1.0, COLUMN) };
        let (mut top, mut bottom) = (under, sb.max(0.0) + if self.l.safe_area.bottom > 0 { self.keys_h() } else { gap });
        let (mut from, mut to) = (ss + margin, w - se - margin);
        match kind {
            _ if n == 0 => {}
            // The page keeps a gap of its own at its top. A row of tall cards with two lines of words is whole under a
            // heading only with one gap there, and a small one here.
            Nav::Dock if band => (top, bottom) = (y0 + rh, h - bar.y + pad),
            Nav::Dock | Nav::Tabs => bottom = h - bar.y + gap,
            Nav::Top => top = bar.bottom() + gap,
            Nav::Rail | Nav::Side => {
                from = bar.right() + gap;
                to = x0 + column;
            }
        }
        let spare = ((to - from) - width).max(0.0);
        // Beside a column the content starts at the column; without one it is in the middle.
        let left = if from > ss + margin + 0.5 { 0.0 } else { spare / 2.0 };
        // What the page itself keeps free beside its content.
        let own = if self.l.safe_area.left > 0 { 0.0 } else { gap };
        let insets = [top, w - (to - (spare - left)) - own, bottom, from + left - own];
        let orders = |n: usize, group: &str| (1..=n as u32).map(|order| Focus { order, group: group.into(), default: false }).collect();
        WorldFrame {
            nav: kind,
            back,
            title,
            clock,
            bar,
            band,
            tab,
            cells,
            insets,
            actions: shell.menu.iter().map(|e| Action::navigate(e.route.clone())).collect(),
            leave: Action::back_to_server(),
            focus: [orders(1, WAY_BACK), orders(n, super::GROUPS[NAV])],
            shell: shell.clone(),
        }
    }

    /// How high a page's key legend is at the foot.
    fn keys_h(&self) -> f32 {
        self.ty.small.line + 2.0 * self.pad
    }

    /// Whether the page's dock is keys alone, which stand under a world's menu.
    fn keys_alone(doc: Option<&Document>) -> bool {
        !doc.is_some_and(Document::dock_has_buttons)
    }
}

impl WorldFrame {
    pub(super) fn insets(&self) -> [f32; 4] {
        self.insets
    }

    /// The parts it draws, and where.
    pub(super) fn parts(&self) -> Vec<(&'static str, Rect)> {
        let back = self.back.as_ref().map(|b| ("back", b.at));
        let title = self.title.map(|(r, _)| ("title", r));
        let clock = self.clock.map(|r| ("clock", r));
        let nav = (!self.cells.is_empty()).then_some(("nav", self.bar));
        back.into_iter().chain(title).chain(clock).chain(nav).collect()
    }

    /// The way from the page into the menu.
    pub(super) fn edge(&self, rtl: bool) -> Option<Towards> {
        Some(match self.nav {
            _ if self.cells.is_empty() => self.back.as_ref().map(|_| Towards::Up)?,
            Nav::Dock | Nav::Tabs => Towards::Down,
            Nav::Top => Towards::Up,
            Nav::Rail | Nav::Side if rtl => Towards::Right,
            Nav::Rail | Nav::Side => Towards::Left,
        })
    }

    /// Whether the page is what lies this way from a stop, given by its part.
    pub(super) fn leaves(&self, part: &str, towards: Towards, rtl: bool) -> bool {
        if part == LEAVES {
            return towards == Towards::Down && self.edge(rtl) != Some(Towards::Up);
        }
        let away = match self.edge(rtl) {
            Some(Towards::Up) => Towards::Down,
            Some(Towards::Down) => Towards::Up,
            Some(Towards::Left) => Towards::Right,
            Some(Towards::Right) => Towards::Left,
            None => return false,
        };
        towards == away
    }

    /// Whether it has a way back.
    pub(super) fn has_back(&self) -> bool {
        self.back.is_some()
    }

    /// The stop focus comes to from the page: Up, the way back, unless the menu is there; else the current entry.
    pub(super) fn enter(&self, scene: &Scene<'_>, from: Rect, towards: Option<Towards>, rtl: bool, view: &View) -> Option<usize> {
        let edge = self.edge(rtl)?;
        if towards == Some(Towards::Up) && edge != Towards::Up {
            return scene.stops.iter().position(|s| s.part == LEAVES);
        }
        let entry = |s: &crate::scene::Stop<'_>| s.part.is_empty() && s.node == self.shell.current;
        scene.stops.iter().position(entry).or_else(|| scene.towards(from, edge, view)).or_else(|| (!scene.stops.is_empty()).then_some(0))
    }

    /// What choosing one of its stops does. None: the stop isn't one of a world's.
    pub(super) fn pick(&self, node: &str, part: &str) -> Option<&Action> {
        if part == LEAVES {
            return Some(&self.leave);
        }
        let i = self.shell.menu.iter().position(|e| part.is_empty() && e.id == node)?;
        self.actions.get(i)
    }

    /// The top of what stands at the foot, which a corner view stays above.
    pub(super) fn floor(&self, height: f32) -> f32 {
        if matches!(self.nav, Nav::Dock | Nav::Tabs) && !self.cells.is_empty() { self.bar.y } else { height - self.insets[2] }
    }

    /// Where the page's dock starts: its keys alone under the menu at the foot, its buttons above it.
    pub(super) fn dock_top(&self, frame: &Frame<'_>, doc: Option<&Document>, high: f32) -> f32 {
        let window = frame.window.height;
        if self.band && Frame::keys_alone(doc) {
            self.bar.y + (self.bar.h - high) / 2.0
        } else if Frame::keys_alone(doc) {
            window - frame.safe()[2] - high
        } else {
            self.floor(window) - frame.pad - high
        }
    }
}

impl<'d> Frame<'d> {
    /// Paints a world's frame.
    pub(super) fn world_scene<'s>(
        &'s self,
        world: &'s WorldFrame,
        b: &mut Brush<'_, 's>,
        state: &FrameState,
        doc: Option<&'s Document>,
        measure: &mut dyn TextMeasure,
    ) {
        let ink = &self.ink;
        // A pane of the theme's own over the page: whatever is under it, what is on it can be read.
        let ground = Colour(mix(ink.surface, ink.background, 0.6).0 | 255);
        let pane = |b: &mut Brush<'_, 's>, node: &'s str, r: Rect, corner: f32| {
            b.fill(node, r, ground, corner);
            b.outline(node, r, ink.outline, 1.0, corner);
        };
        // A page scrolled under the row at the top ends below it: nothing of it shows between what stands there.
        if state.scrolled && (world.back.is_some() || world.title.is_some() || world.clock.is_some()) {
            let bottom = self.world_top(world);
            let clear = Colour(ink.ground.0 & !255);
            b.fill("frame.world.top", Rect::new(0.0, 0.0, self.window.width, bottom), ink.ground, 0.0);
            let fade = Rect::new(0.0, bottom, self.window.width, self.gap);
            b.put("frame.world.top", "", fade, When::Always, Paint::Fade { from: ink.ground, to: clear, down: true, corner: 0.0 });
        }
        let label = self.ty.label;
        if let Some(back) = &world.back {
            let r = back.at;
            let corner = (r.h / 2.0).min(self.bh / 2.0 + self.pad);
            pane(b, WAY_BACK, r, corner);
            b.say(WAY_BACK, LEAVES, "link", &back.label, r, false, None);
            // It points to where reading starts.
            let arrow = if self.window.right_to_left { "→" } else { "←" };
            b.text(WAY_BACK, Cow::Borrowed(arrow), label, ink.selected_text, back.arrow, Align::Centre);
            b.text(WAY_BACK, Cow::Borrowed(&back.before), label, ink.text, back.before_at, Align::Start);
            if let Some(at) = back.name_at {
                self.name_in(b, WAY_BACK, at, self.ty.name);
            }
            b.text(WAY_BACK, Cow::Borrowed(back.after.trim()), label, ink.text, back.after_at, Align::End);
            b.stop(WAY_BACK, LEAVES, r, corner, world.focus[0].first(), Some(Cow::Borrowed(&world.leave)));
        }
        if let Some((r, named)) = world.title {
            pane(b, "frame.world.title", r, r.h / 2.0);
            b.say("frame.world.title", "", "text", &world.shell.title, r, false, None);
            let line = label.line;
            let x = if named { r.x + self.pad * 1.5 } else { r.x + (r.w - line) / 2.0 };
            b.icon("frame.world.title", &world.shell.icon, Rect::new(x, r.y + (r.h - line) / 2.0, line, line), ink.mark_plain);
            if named {
                let x = x + line + self.pad;
                let words = Rect::new(x, r.y, r.right() - self.pad * 1.5 - x, r.h);
                b.text(
                    "frame.world.title",
                    Cow::Borrowed(world.shell.title.as_str()),
                    self.ty.name,
                    ink.selected_text,
                    words,
                    Align::Start,
                );
            }
        }
        if let Some(r) = world.clock.filter(|_| !state.clock.is_empty()) {
            let cw = measure.measure(&state.clock, &label, f32::INFINITY, 1).width.ceil() + self.pad * 3.0;
            let r = Rect::new(r.right() - cw, r.y, cw, r.h);
            pane(b, "frame.clock", r, r.h / 2.0);
            b.say("frame.clock", "", "timer", &state.clock, r, false, None);
            b.text("frame.clock", Cow::Owned(state.clock.clone()), label, ink.selected_text, r, Align::Centre);
        }
        // Under a bar of the page's own buttons nothing of the page shows round the menu.
        if world.band && self.l.dock.placement == "bottom" && !Frame::keys_alone(doc) {
            let top = world.bar.y - self.pad;
            b.fill("frame.nav", Rect::new(0.0, top, self.window.width, self.window.height - top), ink.dock, 0.0);
        }
        if !world.cells.is_empty() {
            self.world_menu(world, b, ground);
        }
        self.corner(b, state, doc);
    }

    /// Where what a world's frame has at the top ends.
    fn world_top(&self, world: &WorldFrame) -> f32 {
        let tabs = (world.nav == Nav::Top && !world.cells.is_empty()).then_some(world.bar);
        let parts = [world.back.as_ref().map(|b| b.at), world.title.map(|(r, _)| r), world.clock, tabs];
        parts.into_iter().flatten().map(|r| r.bottom()).fold(0.0, f32::max)
    }

    fn world_menu<'s>(&'s self, world: &'s WorldFrame, b: &mut Brush<'_, 's>, ground: Colour) {
        let ink = &self.ink;
        let bar = world.bar;
        let round = match world.nav {
            Nav::Dock | Nav::Rail => (self.bh * 0.5 + self.pad).min(bar.h.min(bar.w) / 2.0),
            Nav::Tabs | Nav::Top => bar.h / 2.0,
            Nav::Side => self.corner.min(self.bh / 2.0) + self.pad,
        };
        b.put("frame.nav", "", bar, When::Always, Paint::Box { fill: ground, line: ink.outline, thick: 1.0, corner: round });
        let inside = b.say("frame.nav", "", "navigation", &world.shell.title, bar, false, None);
        let before = b.inside.replace(inside);
        let small = matches!(world.nav, Nav::Dock | Nav::Rail);
        for (i, (e, c)) in world.shell.menu.iter().zip(&world.cells).enumerate() {
            let on = e.current;
            let corner = if world.nav == Nav::Side { self.corner.min(c.pad.h / 2.0) } else { c.pad.h / 2.0 };
            if on {
                b.fill(&e.id, c.pad, ink.accent, corner);
            }
            // Names beside their icons are on the accent too; those under them are on the bar.
            let beside = world.band || matches!(world.nav, Nav::Top | Nav::Side);
            let mark = if on { ink.on_accent } else { ink.icon };
            b.icon(&e.id, &e.icon, c.icon, mark);
            if let Some(at) = c.label {
                let style = match world.nav {
                    _ if world.band => self.ty.label,
                    Nav::Dock | Nav::Rail => self.ty.small,
                    Nav::Tabs => world.tab,
                    _ => self.ty.label,
                };
                let style = if on { heavy(&style, &self.ty) } else { style };
                let colour = match (on, beside) {
                    (true, true) => ink.on_accent,
                    (true, false) => ink.selected_text,
                    _ => ink.text,
                };
                b.text(&e.id, Cow::Borrowed(e.label.as_str()), style, colour, at, if beside { Align::Start } else { Align::Centre });
            }
            if let Some(at) = c.tip {
                for when in [When::Hovered, When::Focused] {
                    b.put(&e.id, "", at, when, Paint::Box { fill: ground, line: ink.outline, thick: 1.0, corner: at.h / 2.0 });
                    let style = heavy(&self.ty.label, &self.ty);
                    let text =
                        Paint::Text { text: Cow::Borrowed(&e.label), style, colour: ink.selected_text, lines: 1, align: Align::Centre };
                    let at = Rect { y: at.y + (at.h - style.line) / 2.0, h: style.line, ..at };
                    b.put(&e.id, "", at, when, text);
                }
            }
            b.say(&e.id, "", "link", &e.label, c.at, on, None);
            // The ring goes round the button, and a press anywhere in its cell counts.
            let action = world.actions.get(i).map(Cow::Borrowed);
            let ring = if small {
                c.pad
            } else if beside {
                c.at
            } else {
                c.at.inset(3.0)
            };
            b.stop(&e.id, "", ring, if small || beside { corner } else { ring.h / 2.0 }, world.focus[1].get(i), action);
            if let Some(s) = b.out.stops.last_mut() {
                s.rect = if self.window.right_to_left { Rect { x: self.window.width - c.at.right(), ..c.at } } else { c.at };
            }
        }
        b.inside = before;
    }
}
