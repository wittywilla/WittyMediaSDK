// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lays out forms: their rows, with a label, what helps and a control, the fields of more than one line, and the
//! buttons at their end. What a form says is never cut: it has as many lines as it needs, and a control with no room
//! beside its label stands under it.

use super::{LINES, Pen, Press, Style, action_in, action_of, text_of, words};
use crate::normalise::{control_role, join, objects};
use crate::scene::{Align, Colour, Paint, Range, Rect, TextStyle, When};
use crate::{Action, Node, Props, PropsExt, enabled};
use serde_json::Value;
use std::borrow::Cow;

/// The room over and under the words of a field, together, and the least of a row.
const ROOM: f32 = 12.0;
/// The most lines a label has beside a field: with more it is over it.
const BESIDE: u32 = 2;

/// Where the things in a form's row are.
struct Row {
    high: f32,
    /// How far in the words begin, and how wide they are.
    lead: f32,
    wide: f32,
    /// The label's letters, and how high the label is with what stands under it.
    label: TextStyle,
    block: f32,
    /// How high the label is with what stands before it.
    head: f32,
    /// The control and what else the row ends with stand under the words.
    under: bool,
}

/// The kinds of control that mark the start of a row.
fn marks(kind: &str) -> bool {
    matches!(kind, "check" | "radio")
}

impl<'d> Pen<'_, 'd> {
    pub(super) fn form(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let r = if self.touch() || self.tv() { r } else { Rect { w: r.w.min(720.0), ..r } };
        let mut y = r.y + self.heading_of(p, r, LINES);
        for c in n.children.iter().filter(|c| crate::shown(c, &n.children)) {
            // A field with more than one line is as high as it needs, not a row.
            let long = c.props.object("control").filter(|k| k.text("type") == "field" && k.flag("multiline", false));
            y += match long {
                Some(k) => self.long_field(c, k, n, Rect { y, h: 0.0, ..r }),
                None => self.node(c, Some(n), Rect { y, h: 0.0, ..r }),
            };
        }
        // A form with nothing to run is one that's only shown, such as on a television.
        if n.action.is_none() {
            return y - r.y;
        }
        let mut list = vec![Press {
            part: "submit",
            label: p.text_or("submitLabel", self.word("save")).into(),
            icon: "",
            style: Style::Primary,
            action: n.action.as_deref().map(Cow::Borrowed),
        }];
        if !p.text("cancelLabel").is_empty() {
            let back = Action { kind: "back".into(), ..Action::default() };
            list.push(Press {
                part: "cancel",
                label: text_of(p, "cancelLabel"),
                icon: "",
                style: Style::Secondary,
                action: Some(Cow::Owned(back)),
            });
        }
        let gap = self.space("m");
        y += gap + self.buttons(list, Rect { y: y + gap, ..r });
        y - r.y
    }

    /// The letters of a label on lines this wide: its own, or the largest smaller ones that leave every word whole.
    fn label_style(&mut self, text: &str, w: f32) -> TextStyle {
        let own = self.style("body");
        if self.widest_in(text, &own) <= w {
            return own;
        }
        let mut sizes: Vec<f32> = self.l.text.values().map(|size| *size as f32 * self.window.text_scale).collect();
        sizes.sort_unstable_by(f32::total_cmp);
        let smaller: Vec<TextStyle> =
            sizes.into_iter().rev().filter(|size| *size < own.size).map(|size| self.style_at("body", size)).collect();
        smaller.into_iter().find(|style| self.widest_in(text, style) <= w).unwrap_or(own)
    }

    pub(super) fn widest_in(&mut self, text: &str, style: &TextStyle) -> f32 {
        words(text).map(|(_, word)| self.measure.measure(word, style, f32::INFINITY, 1).width).fold(0.0, f32::max)
    }

    /// How wide the widest word of a text is.
    fn widest(&mut self, text: &str, role: &str) -> f32 {
        words(text).map(|(_, word)| self.wide(word, role)).fold(0.0, f32::max)
    }

    pub(super) fn lines(&mut self, text: &str, style: &TextStyle, w: f32) -> u32 {
        if text.is_empty() { 0 } else { self.measure.measure(text, style, w.max(1.0), LINES).lines }
    }

    /// Draws nothing while it finds out how much room something takes.
    fn measured<T>(&mut self, find: impl FnOnce(&mut Self) -> T) -> T {
        let kept = self.out.take();
        let found = find(self);
        self.out = kept;
        found
    }

    /// What a row says under its label: what is wrong with its control, or what helps.
    fn under_label(p: &'d Props) -> (&'d str, bool) {
        let error = p.object("control").map_or("", |c| c.text("error"));
        ([error, p.text("subtitle"), p.text("credit")].into_iter().find(|s| !s.is_empty()).unwrap_or(""), !error.is_empty())
    }

    pub(super) fn row_actions(p: &'d Props) -> Vec<Press<'d>> {
        let press = |a: &'d Props| Press {
            part: a.text("label"),
            label: text_of(a, "label"),
            icon: a.text("icon"),
            style: Style::Ghost,
            action: action_of(a),
        };
        objects(p, "actions").map(press).collect()
    }

    /// How wide the small picture of a guide is at the start of a row.
    fn look_wide(&self) -> f32 {
        ((self.row_height(false).max(self.look_high()) - 8.0) * 16.0 / 9.0).round()
    }

    /// The room over and under the words of a row, together: the ring of the row beside it is not over them.
    fn around(&self) -> f32 {
        let (thick, off) = self.theme.focus_ring(self.tv(), self.window);
        ROOM.max(2.0 * (thick + off))
    }

    /// How high a form's row is, at least as high as `r`.
    pub(super) fn form_high(&mut self, n: &'d Node, r: Rect) -> f32 {
        let list = std::mem::replace(&mut self.node, n);
        let high = self.measured(|pen| pen.row_places(n, r, true).high);
        self.node = list;
        high
    }

    fn row_places(&mut self, n: &'d Node, r: Rect, pictured: bool) -> Row {
        let p = &n.props;
        let (pad, body, small) = (self.space("s"), self.style("body").line, self.style("caption"));
        let control = p.object("control");
        let kind = control.map_or("", |c| c.text("type"));
        let mut lead = pad;
        if marks(kind) {
            lead += self.tick_at(r.x + lead, r) - r.x - lead + (body * 1.1).round() + pad;
        }
        if p.contains_key("guideLook") {
            lead += self.look_wide() + pad;
        } else if let Some(m) = p.object("image").filter(|_| pictured) {
            lead += ((r.h.min(self.row_height(false)) - 8.0) * m.int("width", 1) as f32 / m.int("height", 1).max(1) as f32).round() + pad;
        } else if !p.text("icon").is_empty() {
            lead += body + pad;
        }
        // What the row ends with, on one line.
        let mut ends = 0.0;
        if let Some(c) = control.filter(|_| !marks(kind)) {
            ends += self.control(c, true, r.x + r.w - pad, r) + pad;
        }
        if !p.text("trailing").is_empty() {
            ends += self.wide(p.text("trailing"), "caption") + pad;
        }
        for b in Self::row_actions(p) {
            ends += self.button_width(&b) + pad;
        }
        let (title, (help, _)) = (p.text("title"), Self::under_label(p));
        let (whole, beside) = ((r.w - pad - lead).max(1.0), r.w - pad - lead - ends);
        let field = control.filter(|_| !marks(kind) && kind != "switch");
        let own = self.style("body");
        let under = ends > 0.0
            && (self.widest(title, "body").max(self.widest(help, "caption")) > beside
                || field.is_some_and(|c| self.lines(title, &own, beside) > BESIDE || !self.holds(c, r)));
        let wide = if under { whole } else { beside.max(1.0) };
        let label = self.label_style(title, wide);
        let block = self.lines(title, &label, wide) as f32 * label.line + self.lines(help, &small, wide) as f32 * small.line;
        let foot = if under { self.space("xs") + self.foot_of(n, true, Rect::new(r.x + lead, 0.0, whole, 0.0)) } else { 0.0 };
        let look = if p.contains_key("guideLook") { self.look_wide() * 9.0 / 16.0 } else { 0.0 };
        let head = block.max(look);
        Row { high: (head + foot + self.around()).ceil().max(r.h), lead, wide, label, block, head, under }
    }

    /// A form's row: what marks its start, its label with what helps under it, and its control, beside them or under.
    /// `rows` are the ones it is one of, which its conditions name.
    pub(super) fn form_row(&mut self, n: &'d Node, rows: &'d [Node], r: Rect, pictured: bool) -> f32 {
        let place = self.measured(|pen| pen.row_places(n, r, pictured));
        let r = Rect { h: place.high, ..r };
        if !self.drawing() {
            return r.h;
        }
        let p = &n.props;
        let control = p.object("control");
        let on = control.is_none() || enabled(n, rows);
        let (pad, corner, body) = (self.space("s"), self.theme.corner("row"), self.style("body").line);
        self.tints(r, corner);
        // The words, and what is before them, are in the middle of the row or over what stands under them.
        let head = if place.under { Rect { y: r.y + self.around() / 2.0, h: place.head, ..r } } else { r };
        let mut x = r.x + pad;
        if let Some(c) = control.filter(|c| marks(c.text("type"))) {
            x = self.tick_at(x, r);
            x += self.mark(c.text("type") == "radio", c.flag("value", false), on, x, head) + pad;
        }
        if let Some(look) = p.object("guideLook") {
            let w = self.look_wide();
            let h = w * 9.0 / 16.0;
            self.guide_thumb(look, Rect::new(x, head.y + (head.h - h) / 2.0, w, h));
        } else if let Some(m) = p.object("image").filter(|_| pictured) {
            let h = r.h.min(self.row_height(false)) - 8.0;
            let w = (h * m.int("width", 1) as f32 / m.int("height", 1).max(1) as f32).round();
            self.picture(p, "image", Rect::new(x, head.y + (head.h - h) / 2.0, w, h), self.theme.corner("thumb"), true);
        } else if !p.text("icon").is_empty() {
            self.icon(p.text("icon"), Rect::new(x, head.y + (head.h - body) / 2.0, body, body), "icon");
        }
        let x = r.x + place.lead;
        if place.under {
            self.foot_of(n, on, Rect::new(x, head.y + head.h + self.space("xs"), place.wide, 0.0));
        } else {
            let mut end = r.x + r.w - pad;
            if let Some(c) = control.filter(|c| !marks(c.text("type"))) {
                end -= self.control(c, on, end, r) + pad;
            }
            if !p.text("trailing").is_empty() {
                let (w, line) = (self.wide(p.text("trailing"), "caption"), self.style("caption").line);
                let at = Rect::new(end - w, r.y + (r.h - line) / 2.0, w, 0.0);
                self.text(text_of(p, "trailing"), "caption", "secondaryText", at, 1, Align::End);
                end -= w + pad;
            }
            for b in Self::row_actions(p) {
                let (w, h) = (self.button_width(&b), self.button_height().min(r.h));
                self.button(b, Rect::new(end - w, r.y + (r.h - h) / 2.0, w, h));
                end -= w + pad;
            }
        }
        let (help, wrong) = Self::under_label(p);
        let mut at = Rect::new(x, head.y + (head.h - place.block) / 2.0, place.wide, 0.0);
        let title = p.text("title");
        let lines = self.lines(title, &place.label, at.w).max(1);
        at.y += self.styled(text_of(p, "title"), place.label, if on { "text" } else { "hintText" }, at, lines, Align::Start);
        let small = self.style("caption");
        let lines = self.lines(help, &small, at.w).max(1);
        self.styled(Cow::Borrowed(help), small, if wrong { "danger" } else { "secondaryText" }, at, lines, Align::Start);
        if let Some(c) = control {
            self.say_control(p, c, on, r);
        }
        if (n.focus.is_some() && on) || n.action.is_some() {
            self.stop("", r, corner, n.action.as_deref().map(Cow::Borrowed));
        }
        r.h
    }

    /// Says what a row's control is, and for one that is on or off whether it is.
    fn say_control(&mut self, p: &'d Props, c: &'d Props, on: bool, r: Rect) {
        let kind = c.text("type");
        let secret = kind == "secret";
        // A stored secret is said as set; its value never is.
        let set = secret && (c.flag("hasValue", false) || !c.text("value").is_empty());
        let label = join(&[p.text("title"), p.text("subtitle"), if set { self.word("set") } else { "" }, c.text("error")]);
        if let Some(i) = self.say("control", control_role(kind), &label, r, None, None)
            && let Some(o) = self.out.as_mut()
        {
            let a = &mut o.access[i];
            a.checked = matches!(kind, "switch" | "check" | "radio").then(|| c.flag("value", false));
            a.disabled = !on;
            if matches!(kind, "field" | "secret") {
                a.input = if secret && c.text("input") != "pin" { "password" } else { c.text("input") };
                a.secret = secret;
                a.reveal = secret && c.flag("reveal", false);
            }
            if kind == "slider" {
                let (min, max, now) = Self::slid(c);
                let text = Self::amount(c, now);
                a.range = Some(Box::new(Range { min, max, now, text }));
            }
        }
    }

    /// What stands under a row's words, as wide as `r`: its control, what it ends with and its buttons. Answers the height.
    fn foot_of(&mut self, n: &'d Node, on: bool, r: Rect) -> f32 {
        let p = &n.props;
        let (gap, mut y) = (self.space("xs"), r.y);
        if let Some(c) = p.object("control").filter(|c| !marks(c.text("type"))) {
            y += self.control_under(c, on, r) + gap;
        }
        let trailing = self.text(text_of(p, "trailing"), "caption", "secondaryText", Rect { y, ..r }, LINES, Align::Start);
        y += if trailing > 0.0 { trailing + gap } else { 0.0 };
        let buttons = self.buttons(Self::row_actions(p), Rect { y, ..r });
        y += if buttons > 0.0 { buttons + gap } else { 0.0 };
        (y - r.y - gap).max(0.0)
    }

    /// A slider's least, most and value.
    fn slid(c: &Props) -> (f64, f64, f64) {
        let (min, max) = (c.num("min").unwrap_or(0.0), c.num("max").unwrap_or(100.0));
        (min, max, c.num("value").unwrap_or(min).clamp(min.min(max), max.max(min)))
    }

    /// A number with what it counts.
    fn amount(c: &Props, now: f64) -> String {
        Self::with_unit(&crate::wire::number(now).to_string(), c.text("unit"))
    }

    /// A value and its unit: "20 seconds", but "100%".
    fn with_unit(value: &str, unit: &str) -> String {
        if unit == "%" && !value.is_empty() { format!("{value}%") } else { super::join_words(&[value, unit]) }
    }

    /// A slider's line and knob, in the middle of a rect.
    fn slide(&mut self, c: &'d Props, on: bool, r: Rect) {
        let (lo, hi, v) = Self::slid(c);
        let track = Rect::new(r.x, r.y + (r.h - 4.0) / 2.0, r.w, 4.0);
        let (full, empty) = (self.role(if on { "accent" } else { "fieldOutline" }), self.role("fieldOutline"));
        let f = if hi > lo { ((v - lo) / (hi - lo)) as f32 } else { 0.0 };
        self.fill(track, empty, 2.0);
        self.fill(Rect { w: (r.w * f).round(), ..track }, full, 2.0);
        let knob = self.style("body").line * 0.9;
        self.fill(Rect::new(r.x + r.w * f - knob / 2.0, r.y + (r.h - knob) / 2.0, knob, knob), full, knob / 2.0);
    }

    /// What a field, a choice or a path holds as it is shown, or what to put in it, and whether that is all there is.
    fn held(c: &'d Props) -> (Cow<'d, str>, bool) {
        let (kind, value) = (c.text("type"), c.id("value"));
        let shown = if kind == "select" {
            objects(c, "options").find(|o| o.id("value") == value).map_or(Cow::Owned(value), |o| text_of(o, "label"))
        } else if kind == "secret" {
            // A secret is never shown: dots say that one is stored, or typed.
            let set = c.flag("hasValue", false) || !value.is_empty();
            Cow::Borrowed(if set { "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}" } else { "" })
        } else if let Some(l) = c.get("value").and_then(Value::as_array) {
            Cow::Owned(l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))
        } else {
            Cow::Owned(Self::with_unit(&value, c.text("unit")))
        };
        if shown.is_empty() { (text_of(c, "placeholder"), true) } else { (shown, false) }
    }

    /// How wide a field is beside its label, in a row this wide.
    fn field_wide(r: Rect) -> f32 {
        (r.w * 0.4).min(280.0)
    }

    /// Whether a field beside its label shows all it holds.
    fn holds(&mut self, c: &'d Props, r: Rect) -> bool {
        matches!(c.text("type"), "slider" | "colour")
            || self.wide(&Self::held(c).0, "body") <= Self::field_wide(r) - 20.0 - Self::arrow(c, self.style("body").size)
    }

    /// A field's box, with what it holds on as many lines as it has room for.
    fn field_box(&mut self, c: &'d Props, on: bool, at: Rect, lines: u32) {
        let edge = self.role(if c.text("error").is_empty() { "fieldOutline" } else { "danger" });
        self.line(at, edge, self.theme.corner("field"));
        let (shown, empty) = Self::held(c);
        let ink = if empty || !on { "hintText" } else { "text" };
        let y = at.y + (at.h - self.style("body").line * lines as f32) / 2.0;
        // A choice opens a list, and says so with an arrow at its end.
        let arrow = Self::arrow(c, self.style("body").size);
        self.text(shown, "body", ink, Rect::new(at.x + 10.0, y, at.w - 20.0 - arrow, 0.0), lines, Align::Start);
        if arrow > 0.0 {
            let size = arrow - 4.0;
            self.icon("choose", Rect::new(at.right() - 8.0 - size, at.y + (at.h - size) / 2.0, size, size), ink);
        }
    }

    /// The room a choice's arrow takes at the end of its box.
    fn arrow(c: &Props, size: f32) -> f32 {
        if c.text("type") == "select" { size * 1.2 + 4.0 } else { 0.0 }
    }

    /// A row's control under its label, as wide as `r`. Answers its height.
    fn control_under(&mut self, c: &'d Props, on: bool, r: Rect) -> f32 {
        let body = self.style("body");
        match c.text("type") {
            "switch" | "colour" => {
                let h = (body.line * 1.2).ceil();
                let w = self.measured(|pen| pen.control(c, on, r.x, Rect { h, ..r }));
                self.control(c, on, r.x + w, Rect { h, ..r });
                h
            }
            "slider" => {
                let words = self.text(Self::amount(c, Self::slid(c).2), "caption", "secondaryText", r, LINES, Align::Start);
                let h = body.line;
                // The knob stands out at both ends.
                let out = body.line * 0.45;
                self.slide(c, on, Rect::new(r.x + out, r.y + words, r.w - 2.0 * out, h));
                words + h
            }
            kind => {
                let browse = (kind == "path").then(|| self.browse_button(c, on));
                let bw = browse.as_ref().map_or(0.0, |b| self.button_width(b) + self.space("s"));
                // Browse is beside a field that is still wide, or under it.
                let beside = r.w - bw >= r.w * 0.5;
                let w = if beside { r.w - bw } else { r.w };
                let lines = self.lines(&Self::held(c).0, &body, w - 20.0 - Self::arrow(c, body.size)).max(1);
                let (box_h, bh) = (body.line * lines as f32 + ROOM, self.button_height());
                let least = if browse.is_some() && beside { bh } else { 0.0 };
                let mut h = box_h.max(least);
                self.field_box(c, on, Rect { w, h, ..r }, lines);
                if let Some(b) = browse {
                    let gap = self.space("s");
                    if beside {
                        self.button(b, Rect::new(r.x + w + gap, r.y + (h - bh) / 2.0, bw - gap, bh));
                    } else {
                        h += gap + self.buttons(vec![b], Rect { y: r.y + h + gap, ..r });
                    }
                }
                h
            }
        }
    }

    /// A row's control beside its label, which ends at `end`: dimmed when it can't be changed now. Answers its width.
    fn control(&mut self, c: &'d Props, on: bool, end: f32, r: Rect) -> f32 {
        let line = self.style("body").line;
        let middle = |h: f32| r.y + (r.h - h) / 2.0;
        let ink = if on { "text" } else { "hintText" };
        match c.text("type") {
            "switch" => {
                let (w, h) = (line * 2.0, line * 1.15);
                let (at, set) = (Rect::new(end - w, middle(h), w, h), c.flag("value", false));
                if set {
                    let fill = self.role(if on { "accent" } else { "fieldOutline" });
                    self.fill(at, fill, h / 2.0);
                } else {
                    let edge = self.role("fieldOutline");
                    self.line(at, edge, h / 2.0);
                }
                let knob = self.role(if set { "onAccent" } else { "fieldOutline" });
                let side = h - 6.0;
                self.fill(Rect::new(if set { at.x + w - side - 3.0 } else { at.x + 3.0 }, at.y + 3.0, side, side), knob, side / 2.0);
                w
            }
            "slider" => {
                let shown = Self::amount(c, Self::slid(c).2);
                let words = self.wide(&shown, "caption");
                let w = (line * 6.0).min(r.w * 0.3);
                self.slide(c, on, Rect { x: end - w, w, ..r });
                let pad = self.space("s");
                let at = Rect::new(end - w - pad - words, middle(self.style("caption").line), words, 0.0);
                self.text(shown, "caption", "secondaryText", at, 1, Align::End);
                w + pad + words
            }
            "colour" => {
                let value = c.text("value");
                let swatch = line * 1.2;
                let shown = if value.is_empty() { Cow::Borrowed(self.word("none")) } else { Cow::Borrowed(value) };
                let words = self.wide(&shown, "body");
                let at = Rect::new(end - swatch, middle(swatch), swatch, swatch);
                let edge = self.role("fieldOutline");
                match Colour::parse(value) {
                    Some(fill) => {
                        self.put(at, When::Always, Paint::Box { fill, line: edge, thick: 1.0, corner: self.theme.corner("field") })
                    }
                    None => self.line(at, edge, self.theme.corner("field")),
                }
                let pad = self.space("s");
                self.text(shown, "body", ink, Rect::new(at.x - pad - words, middle(line), words, 0.0), 1, Align::End);
                swatch + pad + words
            }
            kind => {
                // A select, a field or a path: a box with what it holds, and for a path Browse.
                let mut browse = 0.0;
                if kind == "path" {
                    let b = self.browse_button(c, on);
                    let (w, h) = (self.button_width(&b), self.button_height().min(r.h));
                    self.button(b, Rect::new(end - w, middle(h), w, h));
                    browse = w + self.space("s");
                }
                let (w, h) = (Self::field_wide(r), (line + ROOM).min(r.h));
                self.field_box(c, on, Rect::new(end - browse - w, middle(h), w, h), 1);
                w + browse
            }
        }
    }

    /// A path's Browse button, a stop of its own.
    fn browse_button(&self, c: &'d Props, on: bool) -> Press<'d> {
        Press {
            part: "browse",
            label: self.word("browse").into(),
            icon: "folder",
            style: Style::Secondary,
            action: action_in(c, "browse").filter(|_| on),
        }
    }

    /// A field with more than one line: its words, a box of six lines, and what is wrong with it.
    fn long_field(&mut self, c: &'d Node, k: &'d Props, form: &'d Node, r: Rect) -> f32 {
        let before = (self.node, self.inside);
        self.node = c;
        let (p, pad, on) = (&c.props, self.space("s"), enabled(c, &form.children));
        let ink = if on { "text" } else { "hintText" };
        let mut y = r.y + pad;
        let label = self.label_style(p.text("title"), r.w);
        y += self.styled(text_of(p, "title"), label, ink, Rect { y, ..r }, LINES, Align::Start);
        y += self.text(text_of(p, "subtitle"), "caption", "secondaryText", Rect { y, ..r }, LINES, Align::Start) + pad / 2.0;
        let (line, corner) = (self.style("body").line, self.theme.corner("field"));
        let error = k.text("error");
        let edge = self.role(if error.is_empty() { "fieldOutline" } else { "danger" });
        let value = k.text("value");
        let (words, colour) = if value.is_empty() { (k.text("placeholder"), "hintText") } else { (value, ink) };
        // What it asks for is never cut; what is typed scrolls where it is typed.
        let body = self.style("body");
        let lines = if value.is_empty() { self.lines(words, &body, r.w - 2.0 * pad).max(6) } else { 6 };
        let box_ = Rect { y, h: lines as f32 * line + 2.0 * pad, ..r };
        self.line(box_, edge, corner);
        self.text(words, "body", colour, box_.inset(pad), lines, Align::Start);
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
        y += self.text(error, "caption", "danger", Rect { y: y + pad / 2.0, ..r }, LINES, Align::Start) + pad;
        (self.node, self.inside) = before;
        y - r.y
    }
}
