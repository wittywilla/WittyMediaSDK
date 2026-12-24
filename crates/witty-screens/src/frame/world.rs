// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The frame of a module's world: the way back to the server at the start of the top edge, the
//! world's name beside it, and the world's menu, a dock of round buttons unless the world says
//! otherwise. Everything stands on a surface of its own over the page, inside a column in the
//! middle of a wide window, and the way back is in the same place in every world.

use super::{Brush, Frame, NAV, heavy, mix};
use crate::scene::{Align, Colour, Paint, Rect, Scene, TextMeasure, TextStyle, Towards, View, When};
use crate::{Action, Document, Focus, FrameState, WorldShell};
use std::borrow::Cow;

/// The widest the row at the top is: the same in every world, so the way back never moves.
const COLUMN: f32 = 1600.0;
/// The node of the way back, and its part.
const WAY_BACK: &str = "frame.world";
const LEAVES: &str = "worldBack";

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
            let (nw, nh) = if named { self.name_size((column - fixed).max(0.0), rh) } else { (0.0, rh) };
            let high = rh.max(nh);
            let at = Rect::new(x0, y0, (fixed + nw).min(column), high);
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
        let foot = h
            - sb
            - if self.tv || self.l.safe_area.bottom > 0 {
                self.keys_h()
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
            Cell { at, pad: pad_, icon: pad_.inset(d * 0.26), label: named.then(|| Rect::new(at.x, pad_.bottom() + xs, at.w, small.line)) }
        };
        // A name beside its icon.
        let line = label.line;
        let beside = |at: Rect, named: bool| {
            let ix = if named { at.x + ends } else { at.x + (at.w - line) / 2.0 };
            let words = Rect::new(ix + line + pad, at.y, (at.right() - ix - line - pad - ends).max(0.0), at.h);
            Cell { at, pad: at, icon: Rect::new(ix, at.y + (at.h - line) / 2.0, line, line), label: named.then_some(words) }
        };
        let (bar, cells): (Rect, Vec<Cell>) = if n == 0 {
            let y = if kind == Nav::Dock || kind == Nav::Tabs { foot } else { under };
            (Rect::new(x0, y, 0.0, 0.0), Vec::new())
        } else {
            match kind {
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
                    let cw = ((room - pad) / n as f32).min(168.0);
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
                        // With many entries the current one alone says its name.
                        let named = cw >= 56.0 || shell.menu[i].current;
                        Cell {
                            at,
                            pad: pill,
                            icon: ir,
                            label: named.then(|| Rect::new(at.x + 2.0, pill.bottom() + xs, cw - 4.0, self.ty.tab.line)),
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
        if Frame::keys_alone(doc) { window - frame.safe()[2] - high } else { self.floor(window) - frame.pad - high }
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
        if !world.cells.is_empty() {
            self.world_menu(world, b, ground);
        }
        self.corner(b, state, doc);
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
            let beside = matches!(world.nav, Nav::Top | Nav::Side);
            let mark = if on { ink.on_accent } else { ink.icon };
            b.icon(&e.id, &e.icon, c.icon, mark);
            if let Some(at) = c.label {
                let style = match world.nav {
                    Nav::Dock | Nav::Rail => self.ty.small,
                    Nav::Tabs => self.ty.tab,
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
