// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lays out tables, logs, progress, codes and countdowns, a Grid's groups and a field of more than
//! one line, and marks what is asked for again, what pulses and what stands above the page.

use super::{Pen, Press, Style, action_in, action_of, text_of};
use crate::controls::enabled;
use crate::live::{OPEN, PAUSED, left};
use crate::normalise::{Normaliser, clock, control_role, join, objects};
use crate::scene::{Align, Colour, Family, Paint, Raised, Rect, Scroller, TextStyle, When};
use crate::{Action, Node, Props, PropsExt};
use serde_json::Value;
use std::borrow::Cow;

/// The rows a table's columns are measured by.
const MEASURED: usize = 40;
/// The longest code that is drawn large.
const SHORT_CODE: usize = 16;
/// The widest a list of facts is, so a name and what it is stay together, and the most lines of either.
const FACTS_WIDE: f32 = 960.0;
const FACT_LINES: u32 = 8;

fn tone(p: &Props) -> Option<&'static str> {
    ["info", "success", "warning", "danger"].into_iter().find(|t| *t == p.text("tone"))
}

/// How wide each column is: its words' width and a share of what is left, or squeezed towards its
/// heading's width when they don't fit.
fn share(want: &[f32], least: &[f32], room: f32) -> Vec<f32> {
    let (all, low) = (want.iter().sum::<f32>(), least.iter().sum::<f32>());
    if all <= room {
        let more = (room - all) / want.len().max(1) as f32;
        return want.iter().map(|w| w + more).collect();
    }
    if low >= room {
        return least.iter().map(|w| w * room / low.max(1.0)).collect();
    }
    let k = (room - low) / (all - low).max(1.0);
    want.iter().zip(least).map(|(w, l)| l + (w - l) * k).collect()
}

impl<'d> Pen<'_, 'd> {
    /// Notes that a live section is near the window.
    pub(super) fn refreshes(&mut self, n: &'d Node) {
        if let Some(out) = self.out.as_mut().filter(|_| n.live.is_some() && !n.hidden) {
            out.refresh.push(&n.id);
        }
    }

    /// The button that stops a live section, or lets it go on.
    pub(super) fn pause_button(&self) -> Option<Press<'d>> {
        let n = self.node;
        n.live.as_ref().filter(|l| l.pausable)?;
        let paused = n.props.flag(PAUSED, false);
        Some(Press {
            part: "pause",
            label: self.word(if paused { "resume" } else { "pause" }).into(),
            icon: if paused { "play" } else { "pause" },
            style: Style::Secondary,
            action: Some(Cow::Owned(Action { kind: "pause".into(), to: n.id.clone(), ..Action::default() })),
        })
    }

    /// The place of something still coming.
    pub(super) fn waiting(&mut self, r: Rect, fill: Colour, corner: f32) {
        self.fill(r, fill, corner);
        let still = self.window.reduce_motion;
        if let Some(out) = self.out.as_mut().filter(|_| !still) {
            out.pulses.push(out.pieces.len() - 1);
        }
    }

    /// The last piece drawn stands above the page.
    pub(super) fn raise(&mut self, level: &'static str) {
        if let Some(out) = self.out.as_mut()
            && let Some(piece) = out.pieces.len().checked_sub(1)
        {
            out.raised.push(Raised { piece, level });
        }
    }

    /// Asks for this to be drawn again in so many seconds.
    pub(super) fn again_in(&mut self, sec: u32) {
        if let Some(out) = self.out.as_mut() {
            out.ticks = if out.ticks == 0 { sec } else { out.ticks.min(sec) };
        }
    }

    /// Cards under a heading for each run of one group.
    pub(super) fn grouped(&mut self, n: &'d Node, style: &str, w: f32, titles: bool, r: Rect) -> f32 {
        let mut y = r.y;
        for run in n.children.chunk_by(|a, b| a.props.text("group") == b.props.text("group")) {
            if y > r.y {
                y += self.space("m");
            }
            let name = run[0].props.text("group");
            if !name.is_empty() {
                let h = self.text(name, "title", "text", Rect { y, ..r }, 1, Align::Start);
                self.say("", "heading 3", name, Rect { y, h, ..r }, None, None);
                y += h + self.space("s");
            }
            let at = Rect { y, ..r };
            y += if n.props.text("view") == "list" {
                self.rows(n, run, at, self.row_height(false))
            } else {
                self.grid(n, run, style, w, titles, at)
            };
        }
        y - r.y
    }

    // Tables.

    fn heads(&self, n: &'d Node) -> Vec<&'d Props> {
        objects(&n.props, "columns").collect()
    }

    /// A column's heading, with which way the table is sorted by it.
    fn head_words(c: &Props) -> String {
        match c.text("sorted") {
            "asc" => format!("{} \u{2191}", c.text("label")),
            "desc" => format!("{} \u{2193}", c.text("label")),
            _ => c.text("label").into(),
        }
    }

    fn head_label(&self, c: &Props) -> String {
        let sorted = match c.text("sorted") {
            "asc" => self.word("sortedUp"),
            "desc" => self.word("sortedDown"),
            _ => "",
        };
        join(&[c.text("label"), sorted])
    }

    pub(super) fn table(&mut self, n: &'d Node, r: Rect) -> f32 {
        let top = self.heading(&n.props, r);
        let at = Rect { y: r.y + top, ..r };
        if matches!(n.state.as_str(), "empty" | "error") {
            return top + self.message(&n.props, at, n.state == "error");
        }
        if n.props.text("look") == "facts" {
            return top + self.fact_rows(n, at);
        }
        top + if self.compact() { self.stacked(n, at) } else { self.columns(n, at) }
    }

    fn row_buttons(&self, c: &'d Node) -> Vec<Press<'d>> {
        let one = |a: &'d Props| Press {
            part: a.text_or("id", a.text("label")),
            label: text_of(a, "label"),
            icon: a.text("icon"),
            style: Style::Ghost,
            action: action_of(a),
        };
        objects(&c.props, "actions").map(one).collect()
    }

    fn buttons_width(&mut self, list: &[Press<'d>]) -> f32 {
        let gap = self.space("s");
        list.iter().map(|b| self.button_width(b) + gap).sum()
    }

    fn columns(&mut self, n: &'d Node, r: Rect) -> f32 {
        let (heads, pad) = (self.heads(n), self.space("s"));
        let (small, body) = (self.style("caption").line, self.style("body").line);
        let target = self.window.min_target;
        let head_h = (small + 2.0 * pad).max(if heads.iter().any(|c| c.contains_key("action")) { target } else { 0.0 });
        let row_h = (body + 2.0 * pad).max(if self.tv() { 90.0 } else { 44.0 }).max(self.least_with(4.0));
        let all = head_h + n.children.len() as f32 * row_h;
        if !self.drawing() {
            return all;
        }
        // One that can be sorted by has room for its arrow, so that sorting moves no column.
        let mut head = |c: &&Props| {
            let arrow = if c.contains_key("action") { " \u{2193}" } else { "" };
            let wide = self.wide(&format!("{}{arrow}", c.text("label")), "caption") + 2.0 * pad;
            if arrow.is_empty() { wide } else { wide.max(target) }
        };
        let least: Vec<f32> = heads.iter().map(&mut head).collect();
        let mut want = least.clone();
        let mut ends = 0.0f32;
        for c in n.children.iter().take(MEASURED) {
            for (w, cell) in want.iter_mut().zip(c.props.array("cells")) {
                *w = w.max(self.wide(cell.as_str().unwrap_or(""), "body") + 2.0 * pad);
            }
            let list = self.row_buttons(c);
            ends = ends.max(self.buttons_width(&list));
        }
        let widths = share(&want, &least, (r.w - ends).max(1.0));
        if self.near(r.y, head_h) {
            let mut x = r.x;
            for (c, w) in heads.iter().zip(&widths) {
                let at = Rect::new(x, r.y, *w, head_h);
                let words = Rect::new(x + pad, r.y + (head_h - small) / 2.0, (w - 2.0 * pad).max(1.0), small);
                let ink = if c.text("sorted").is_empty() { "secondaryText" } else { "text" };
                let action = action_of(c);
                if action.is_some() {
                    self.tints(at, 4.0);
                }
                self.text(Self::head_words(c), "caption", ink, words, 1, side_of(c));
                let label = self.head_label(c);
                self.say(c.text("key"), if action.is_some() { "button" } else { "text" }, &label, at, None, None);
                if action.is_some() {
                    self.stop(c.text("key"), at, 4.0, action);
                }
                x += w;
            }
            let edge = self.role("border");
            self.fill(Rect::new(r.x, r.y + head_h - 1.0, r.w, 1.0), edge, 0.0);
        }
        for (i, c) in n.children.iter().enumerate() {
            let at = Rect::new(r.x, r.y + head_h + i as f32 * row_h, r.w, row_h);
            if !self.near(at.y, row_h) {
                continue;
            }
            self.table_row(c, n, at, [i + 1, n.children.len()], |pen| {
                let mut x = at.x;
                let y = at.y + (row_h - body) / 2.0;
                for ((head, w), cell) in heads.iter().zip(&widths).zip(c.props.array("cells")) {
                    let words = Rect::new(x + pad, y, (w - 2.0 * pad).max(1.0), body);
                    pen.text(cell.as_str().unwrap_or(""), "body", if x > at.x { "secondaryText" } else { "text" }, words, 1, side_of(head));
                    x += w;
                }
            });
        }
        self.more_at(n, r.y + all);
        all
    }

    /// A table where there is no room for columns: each row its first cell, and the others under it.
    fn stacked(&mut self, n: &'d Node, r: Rect) -> f32 {
        let (heads, pad) = (self.heads(n), self.space("s"));
        let sorts: Vec<Press<'d>> = heads
            .iter()
            .filter(|c| c.contains_key("action"))
            .map(|c| Press {
                part: c.text("key"),
                label: Self::head_words(c).into(),
                icon: "",
                style: Style::Secondary,
                action: action_of(c),
            })
            .collect();
        let mut top = self.buttons(sorts, r);
        top += if top > 0.0 { pad } else { 0.0 };
        let (small, body) = (self.style("caption").line, self.style("body").line);
        let words = body + small * heads.len().saturating_sub(1) as f32;
        let row_h = (words + 2.0 * pad).max(56.0).max(self.least_with(4.0));
        let all = top + n.children.len() as f32 * row_h;
        if !self.drawing() {
            return all;
        }
        for (i, c) in n.children.iter().enumerate() {
            let at = Rect::new(r.x, r.y + top + i as f32 * row_h, r.w, row_h);
            if !self.near(at.y, row_h) {
                continue;
            }
            let list = self.row_buttons(c);
            let room = (r.w - self.buttons_width(&list) - 2.0 * pad).max(1.0);
            self.table_row(c, n, at, [i + 1, n.children.len()], |pen| {
                let mut y = at.y + pad;
                for (k, (head, cell)) in heads.iter().zip(c.props.array("cells")).enumerate() {
                    let cell = cell.as_str().unwrap_or("");
                    let line = Rect::new(at.x + pad, y, room, 0.0);
                    if k == 0 {
                        y += pen.text(cell, "body", "text", line, 1, Align::Start);
                    } else if !cell.is_empty() {
                        y += pen.text(format!("{}: {cell}", head.text("label")), "caption", "secondaryText", line, 1, Align::Start);
                    }
                }
            });
        }
        self.more_at(n, r.y + all);
        all
    }

    /// A table that is a list of facts: each one's name, and beside it what it is, on as many lines as
    /// they need. The same two columns on every device.
    fn fact_rows(&mut self, n: &'d Node, r: Rect) -> f32 {
        let r = Rect { w: r.w.min(FACTS_WIDE), ..r };
        let (pad, gap, line) = (self.space("s"), self.space("m"), self.style("body").line);
        let cells = |c: &'d Node| -> (&'d str, Cow<'d, str>) {
            let mut all = c.props.array("cells").iter().map(|v| v.as_str().unwrap_or(""));
            let name = all.next().unwrap_or("");
            let rest: Vec<&'d str> = all.filter(|s| !s.is_empty()).collect();
            (name, if let [one] = rest[..] { Cow::Borrowed(one) } else { Cow::Owned(rest.join(" \u{b7} ")) })
        };
        let widest = n.children.iter().take(MEASURED).map(|c| self.wide(cells(c).0, "body")).fold(0.0, f32::max);
        let names = widest.min((r.w - 2.0 * pad) * 0.4);
        let words = (r.w - 2.0 * pad - names - gap).max(1.0);
        let body = self.style("body");
        let mut y = r.y;
        for (i, c) in n.children.iter().enumerate() {
            let (name, value) = cells(c);
            let list = self.row_buttons(c);
            let room = (words - self.buttons_width(&list)).max(words / 3.0);
            let lines =
                self.measure.measure(name, &body, names, FACT_LINES).lines.max(self.measure.measure(&value, &body, room, FACT_LINES).lines);
            // One that can be pressed is as high as a finger needs.
            let usual: f32 = if self.tv() { 66.0 } else { 44.0 };
            let least = match (list.is_empty(), c.action.is_some()) {
                (false, _) => usual.max(self.least_with(4.0)),
                (true, true) => usual.max(self.window.min_target),
                _ => 0.0,
            };
            let h = (lines.max(1) as f32 * line + 2.0 * pad).max(least);
            if self.drawing() && self.near(y, h) {
                let top = y + (h - lines.max(1) as f32 * line) / 2.0;
                self.table_row(c, n, Rect { y, h, ..r }, [i + 1, n.children.len()], |pen| {
                    let ink = if c.action.is_some() { "link" } else { "text" };
                    pen.text(name, "body", "secondaryText", Rect::new(r.x + pad, top, names, 0.0), FACT_LINES, Align::Start);
                    pen.text(value, "body", ink, Rect::new(r.x + pad + names + gap, top, room, 0.0), FACT_LINES, Align::Start);
                });
            }
            y += h;
        }
        self.more_at(n, y);
        y - r.y
    }

    /// What every row of a table has: its mark, a rule under it, its buttons and what it does.
    fn table_row(&mut self, c: &'d Node, n: &'d Node, r: Rect, place: [usize; 2], words: impl FnOnce(&mut Self)) {
        let before = (self.node, self.inside);
        self.node = c;
        let label = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(c, Some(n)).label;
        if let Some(i) = self.say("", "row", &label, r, Some(place), None) {
            self.inside = Some(i);
        }
        let corner = self.theme.corner("row");
        if c.action.is_some() {
            self.tints(r, corner);
        }
        let edge = self.role("border");
        self.fill(Rect::new(r.x, r.bottom() - 1.0, r.w, 1.0), edge, 0.0);
        if let Some(t) = tone(&c.props) {
            let ink = self.role(t);
            self.fill(Rect::new(r.x, r.y + 4.0, 3.0, r.h - 9.0), ink, 1.5);
        }
        words(self);
        let mut end = r.right();
        for b in self.row_buttons(c).into_iter().rev() {
            let (w, h) = (self.button_width(&b), self.button_height().min(r.h - 4.0));
            self.button(b, Rect::new(end - w, r.y + (r.h - h) / 2.0, w, h));
            end -= w + self.space("s");
        }
        if c.action.is_some() {
            self.stop("", r, corner, c.action.as_deref().map(Cow::Borrowed));
        }
        (self.node, self.inside) = before;
    }

    fn more_at(&mut self, n: &'d Node, y: f32) {
        if self.near(y, 1.0) {
            self.want(&n.props);
        }
    }

    // Logs.

    fn mono(&self, role: &str) -> TextStyle {
        TextStyle { family: Family::Mono, ..self.style(role) }
    }

    fn mono_wide(&mut self, text: &str, role: &str) -> f32 {
        let style = self.mono(role);
        self.measure.measure(text, &style, f32::INFINITY, 1).width.ceil()
    }

    fn mono_text(&mut self, text: impl Into<Cow<'d, str>>, role: &str, colour: &str, r: Rect, lines: u32, align: Align) -> f32 {
        let text = text.into();
        let (style, colour) = (self.mono(role), self.role(colour));
        let count = if lines == 1 { 1 } else { self.measure.measure(&text, &style, r.w, lines).lines };
        let h = style.line * count as f32;
        self.put(Rect { h, ..r }, When::Always, Paint::Text { text, style, colour, lines, align });
        h
    }

    pub(super) fn log(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let top = self.heading(p, r);
        let at = Rect { y: r.y + top, ..r };
        if matches!(n.state.as_str(), "empty" | "error") {
            return top + self.message(p, at, n.state == "error");
        }
        let (pad, line) = (self.space("s"), self.style("caption").line + 2.0);
        let rows = p.int("rows", if self.compact() { 10 } else { 16 }).clamp(3, 60) as f32;
        let box_ = Rect { h: (rows * line + 2.0 * pad).min(self.window.height * 0.8).round(), ..at };
        if !self.drawing() {
            return top + box_.h;
        }
        let (ground, edge, corner) = (self.role("surface"), self.role("border"), self.theme.corner("field"));
        self.put(box_, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
        let content = n.children.len() as f32 * line + 2.0 * pad;
        let most = (content - box_.h).max(0.0);
        let start = if p.flag("follow", true) { most } else { 0.0 };
        let offset = self.view.rows.get(&n.id).copied().unwrap_or(start).clamp(0.0, most);
        let covers = [(offset - box_.h).max(0.0), offset + box_.h];
        let (rect, before) = (self.turned(box_), self.scroller);
        if let Some(out) = self.out.as_mut() {
            out.scrollers.push(Scroller { node: &n.id, rect, content, covers, from_right: false, down: true, start });
            self.scroller = Some(out.scrollers.len() - 1);
        }
        let time_w = if n.children.iter().any(|c| c.props.contains_key("time")) { self.mono_wide("00:00:00 ", "caption") } else { 0.0 };
        let (first, last) = ((covers[0] / line) as usize, ((covers[1] + box_.h) / line).ceil() as usize);
        for (i, c) in n.children.iter().enumerate().take(last).skip(first) {
            let (outer, q) = (self.node, &c.props);
            self.node = c;
            let mut x = box_.x + pad;
            let y = box_.y + pad + i as f32 * line;
            let right = box_.right() - pad;
            let mark = tone(q);
            if let Some(t) = mark {
                let ink = self.role(t);
                self.fill(Rect::new(box_.x + 2.0, y + 1.0, 3.0, line - 2.0), ink, 1.5);
            }
            self.mono_text(text_of(q, "time"), "caption", "hintText", Rect::new(x, y, time_w, 0.0), 1, Align::Start);
            x += time_w;
            if !q.text("from").is_empty() {
                let w = self.mono_wide(q.text("from"), "caption").min(box_.w / 4.0);
                self.mono_text(text_of(q, "from"), "caption", "secondaryText", Rect::new(x, y, w, 0.0), 1, Align::Start);
                x += w + pad;
            }
            let ink = mark.filter(|t| matches!(*t, "warning" | "danger")).unwrap_or("text");
            let words = Rect::new(x, y, (right - x).max(1.0), 0.0);
            self.mono_text(text_of(q, "text"), "caption", ink, words, 1, Align::Start);
            let label = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(c, Some(n)).label;
            self.say("", "text", &label, Rect::new(box_.x, y, box_.w, line), Some([i + 1, n.children.len()]), None);
            self.node = outer;
        }
        // The box itself is the stop, and doesn't move with its lines.
        self.scroller = before;
        self.stop("", box_, corner, None);
        top + box_.h
    }

    // How far, how long, and what to type.

    pub(super) fn progress(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        if !p.flag("card", false) {
            return self.progress_words(p, r);
        }
        let pad = self.space("m");
        let r = Rect { w: r.w.min(FACTS_WIDE), ..r };
        let inner = Rect::new(r.x + pad, r.y + pad, (r.w - 2.0 * pad).max(1.0), 0.0);
        // Its ground is drawn first, and is as high as its words and buttons turn out to be.
        let kept = self.out.take();
        let words = self.progress_words(p, inner);
        let foot = Rect { y: inner.y + words + pad, ..inner };
        let list = self.actions(p, false);
        let buttons = self.buttons(list, foot);
        self.out = kept;
        let h = words + 2.0 * pad + if buttons > 0.0 { pad + buttons } else { 0.0 };
        if self.drawing() {
            let (ground, edge, corner) = (self.role("surface"), self.role("border"), self.theme.corner("corner"));
            self.put(Rect { h, ..r }, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
            self.progress_words(p, inner);
            let list = self.actions(p, false);
            self.buttons(list, foot);
        }
        h
    }

    fn progress_words(&mut self, p: &'d Props, r: Rect) -> f32 {
        let gap = self.space("xs").max(4.0);
        let text = p.text("text");
        let wide = if text.is_empty() { 0.0 } else { self.wide(text, "body") + self.space("s") };
        let line = self.style("body").line;
        self.text(text, "body", "secondaryText", Rect::new(r.right() - wide, r.y, wide, 0.0), 1, Align::End);
        self.text(text_of(p, "label"), "body", "text", Rect { w: r.w - wide, ..r }, 1, Align::Start);
        let bar = Rect::new(r.x, r.y + line + gap, r.w, if self.tv() { 10.0 } else { 6.0 });
        let (track, done) = (self.role("progressTrack"), self.role(tone(p).unwrap_or("progress")));
        match p.num("value") {
            Some(f) => {
                self.fill(bar, track, bar.h / 2.0);
                self.fill(Rect { w: bar.w * f.clamp(0.0, 1.0) as f32, ..bar }, done, bar.h / 2.0);
            }
            // Nobody knows how far it is: it says only that it goes on.
            None => self.waiting(bar, done, bar.h / 2.0),
        }
        let h = line + gap + bar.h;
        let phase = self.text(text_of(p, "phase"), "caption", "secondaryText", Rect { y: r.y + h + gap, ..r }, 2, Align::Start);
        h + if phase > 0.0 { gap + phase } else { 0.0 }
    }

    pub(super) fn shown_code(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let (pad, open) = (self.space("s"), p.flag(OPEN, false));
        let covered = p.flag("covered", false) && !open;
        let link = p.text("link");
        let side = if link.is_empty() {
            0.0
        } else if self.tv() {
            240.0
        } else {
            160.0
        };
        let beside = side > 0.0 && !self.compact();
        let w = if beside { (r.w - side - self.space("l")).max(1.0) } else { r.w };
        let mut y = r.y;
        let used = self.title(text_of(p, "label"), "caption", "secondaryText", Rect { w, ..r }, 2, Align::Start);
        y += if used > 0.0 { used + pad } else { 0.0 };
        let text = p.text("text");
        let short = text.chars().count() <= SHORT_CODE && !text.contains('\n');
        let shown = if covered { Cow::Owned("\u{2022}".repeat(8)) } else { Cow::Borrowed(text) };
        if short || covered {
            y += self.mono_text(shown, "pageTitle", "text", Rect { y, w, ..r }, 1, Align::Start);
        } else {
            let style = self.mono("caption");
            let lines = self.measure.measure(text, &style, w - 2.0 * pad, 200).lines;
            let box_ = Rect { y, w, h: style.line * lines as f32 + 2.0 * pad, ..r };
            let (ground, edge, corner) = (self.role("surface"), self.role("border"), self.theme.corner("field"));
            self.put(box_, When::Always, Paint::Box { fill: ground, line: edge, thick: 1.0, corner });
            self.mono_text(shown, "caption", "text", box_.inset(pad), 200, Align::Start);
            y += box_.h;
        }
        let mut list = Vec::new();
        if p.flag("copyable", false) {
            let copy = Action { kind: "copy".into(), ..Action::default() }.with("text", text);
            list.push(Press {
                part: "copy",
                label: self.word("copy").into(),
                icon: "copy",
                style: Style::Secondary,
                action: Some(Cow::Owned(copy)),
            });
        }
        if p.flag("covered", false) {
            let show = Action { kind: "overview".into(), to: n.id.clone(), ..Action::default() };
            let label = self.word(if open { "hide" } else { "show" }).into();
            list.push(Press { part: "overview", label, icon: "", style: Style::Secondary, action: Some(Cow::Owned(show)) });
        }
        if !list.is_empty() {
            y += pad + self.buttons(list, Rect { y: y + pad, w, ..r });
        }
        if side > 0.0 {
            let box_ = if beside {
                Rect::new(r.right() - side, r.y, side, side)
            } else {
                y += pad;
                Rect::new(r.x + (r.w - side) / 2.0, y, side, side)
            };
            // Dark on light whatever the theme, so every camera reads it.
            self.fill(box_, Colour(0xffff_ffff), self.theme.corner("badge"));
            self.put(box_.inset(side / 12.0), When::Always, Paint::Code { value: link, route: p.flag("isRoute", false) });
            y = y.max(box_.bottom());
        }
        y - r.y
    }

    pub(super) fn countdown(&mut self, p: &'d Props, r: Rect) -> f32 {
        let sec = left(p, self.view.elapsed);
        let time = clock(sec);
        let (body, title) = (self.style("body").line, self.style("title").line);
        let h = body.max(title);
        if !self.drawing() {
            return h;
        }
        let mut x = r.x;
        if !p.text("label").is_empty() {
            let w = self.wide(p.text("label"), "body").min(r.w * 0.7);
            self.text(text_of(p, "label"), "body", "secondaryText", Rect::new(x, r.y + (h - body) / 2.0, w, 0.0), 1, Align::Start);
            x += w + self.space("s");
        }
        let label = join(&[p.text("label"), &self.word_with("timeLeft", &[("value", &time)])]);
        if let (Some(i), Some(out)) = (self.inside, self.out.as_mut())
            && out.access[i].role == "timer"
        {
            out.access[i].label = label;
        }
        self.text(time, "title", "text", Rect::new(x, r.y + (h - title) / 2.0, (r.right() - x).max(1.0), 0.0), 1, Align::Start);
        if sec > 0 {
            self.again_in(1);
        }
        h
    }

    // A long field.

    /// A field with more than one line: its words, a box of six lines, and what is wrong with it.
    pub(super) fn long_field(&mut self, c: &'d Node, k: &'d Props, form: &'d Node, r: Rect) -> f32 {
        let before = (self.node, self.inside);
        self.node = c;
        let (p, pad, on) = (&c.props, self.space("s"), enabled(c, &form.children));
        let ink = if on { "text" } else { "hintText" };
        let mut y = r.y + pad;
        y += self.title(text_of(p, "title"), "body", ink, Rect { y, ..r }, 2, Align::Start);
        y += self.text(text_of(p, "subtitle"), "caption", "secondaryText", Rect { y, ..r }, 3, Align::Start) + pad / 2.0;
        let (line, corner) = (self.style("body").line, self.theme.corner("field"));
        let box_ = Rect { y, h: 6.0 * line + 2.0 * pad, ..r };
        let error = k.text("error");
        let edge = self.role(if error.is_empty() { "fieldOutline" } else { "danger" });
        self.line(box_, edge, corner);
        let value = k.text("value");
        let (words, colour) = if value.is_empty() { (k.text("placeholder"), "hintText") } else { (value, ink) };
        self.text(words, "body", colour, box_.inset(pad), 6, Align::Start);
        y += box_.h;
        let label = join(&[p.text("title"), p.text("subtitle"), error]);
        if let Some(i) = self.say("control", control_role("field"), &label, box_, None, None)
            && let Some(o) = self.out.as_mut()
        {
            (o.access[i].input, o.access[i].multiline, o.access[i].disabled) = (k.text_or("input", "text"), true, !on);
        }
        if c.focus.is_some() && on {
            self.stop("", box_, corner, c.action.as_deref().map(Cow::Borrowed));
        }
        y += self.text(error, "caption", "danger", Rect { y: y + pad / 2.0, ..r }, 2, Align::Start) + pad;
        (self.node, self.inside) = before;
        y - r.y
    }

    /// The sets of channels above a guide.
    /// A guide's one header row: its title and the day in view at the start, and at the end the
    /// moves through time and the sets to choose from. What has no room beside the words goes
    /// under them, a row of its own that wraps.
    pub(super) fn guide_head(&mut self, p: &'d Props, r: Rect) -> f32 {
        let (title, day) = (p.text("title"), p.text("day"));
        let mut list: Vec<Press<'d>> = Vec::new();
        if let Some(shift) = action_in(p, "shift") {
            let (start, end) = (p.int("start", 0), p.int("end", 0));
            let moves: [(&'static str, &str, Value); 3] = [
                ("shift.earlier", "guideEarlier", (start - (end - start)).into()),
                ("shift.now", "guideNow", "now".into()),
                ("shift.later", "guideLater", end.into()),
            ];
            for (part, word, at) in moves {
                let action = crate::keys::given(shift.clone().into_owned(), "at", at);
                list.push(Press {
                    part,
                    label: Cow::Borrowed(self.word(word)),
                    icon: "",
                    style: Style::Secondary,
                    action: Some(Cow::Owned(action)),
                });
            }
        }
        list.extend(objects(p, "sets").map(|s| Press {
            part: s.text("value"),
            label: text_of(s, "label"),
            icon: "",
            style: if s.flag("selected", false) { Style::Chosen } else { Style::Secondary },
            action: action_in(s, "action"),
        }));
        if title.is_empty() && day.is_empty() && list.is_empty() {
            return 0.0;
        }
        let (gap, small) = (self.space("m"), self.space("s"));
        let (line, body) = (self.style("heading").line, self.style("body").line);
        let (tw, dw) = (self.wide(title, "heading"), self.wide(day, "body"));
        let words = tw + dw + if tw > 0.0 && dw > 0.0 { gap } else { 0.0 };
        let buttons = if list.is_empty() { 0.0 } else { self.buttons_width(&list) - small };
        let bh = if list.is_empty() { 0.0 } else { self.button_height() };
        // One row while the words and the buttons both fit it.
        let one = words + buttons + if words > 0.0 && buttons > 0.0 { gap } else { 0.0 } <= r.w;
        let row = if one { line.max(bh) } else { line };
        let mut h = 0.0;
        if words > 0.0 {
            // The day beside the title, on the line the title's words stand on; under it with no room.
            let beside = words <= r.w;
            let at = Rect { y: r.y + (row - line) / 2.0, w: tw.min(r.w), ..r };
            self.text(title, "heading", "text", at, 1, Align::Start);
            if !title.is_empty() {
                self.say("", "heading 2", title, Rect { h: line, ..at }, None, None);
            }
            h = row;
            if !day.is_empty() {
                let to = match beside {
                    true => Rect { x: r.x + tw + if tw > 0.0 { gap } else { 0.0 }, y: at.y + (line - body) * 0.7, w: dw, ..r },
                    false => Rect { y: r.y + row, ..r },
                };
                self.text(day, "body", "secondaryText", to, 1, Align::Start);
                h += if beside { 0.0 } else { body };
            }
        }
        if !list.is_empty() {
            if one {
                let to = Rect { x: r.x + r.w - buttons, y: r.y + (row - bh) / 2.0, w: buttons + 1.0, ..r };
                self.buttons(list, to);
            } else {
                h += if h > 0.0 { small } else { 0.0 };
                h += self.buttons(list, Rect { y: r.y + h, ..r });
            }
        }
        h + gap
    }
}

fn side_of(c: &Props) -> Align {
    match c.text("align") {
        "end" => Align::End,
        "center" => Align::Centre,
        _ => Align::Start,
    }
}
