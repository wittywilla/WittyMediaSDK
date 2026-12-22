// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws a guide: a `TimeGrid`, in the look its page or its source chose for the person.

use super::{Pen, text_of};
use crate::guide::{Edges, GuideShape, GuideTones, PREVIEW_BAR, guide_preview_width, guide_shape, guide_tones};
use crate::normalise::{objects, slot_label};
use crate::scene::{Align, Colour, Family, Live, Paint, Rect, TextStyle, When};
use crate::{Node, Props, PropsExt};
use serde_json::Value;
use std::borrow::Cow;

/// The look a guide is drawn in, worked out once for each drawing.
struct Drawn<'d> {
    shape: &'static GuideShape,
    tones: GuideTones,
    family: Family,
    numbers: Family,
    look: &'d Props,
    corner: f32,
    column: f32,
    row: f32,
}

/// How a text of a guide is set.
#[derive(Clone, Copy)]
struct Set {
    role: &'static str,
    family: Family,
    weight: Option<u16>,
    colour: Colour,
    align: Align,
    when: When,
}

impl Set {
    fn new(role: &'static str, family: Family, colour: Colour) -> Self {
        Self { role, family, weight: None, colour, align: Align::Start, when: When::Always }
    }

    fn weight(self, weight: u16) -> Self {
        Self { weight: Some(weight), ..self }
    }

    fn focused(self, colour: Colour) -> Self {
        Self { colour, when: When::Focused, ..self }
    }
}

static NO_LOOK: std::sync::LazyLock<Props> = std::sync::LazyLock::new(Props::new);

impl<'d> Pen<'_, 'd> {
    fn set_style(&self, s: &Set) -> TextStyle {
        let own = self.style(s.role);
        let weight = s.weight.map_or(own.weight, |w| w.saturating_add(if self.window.bold_text { 200 } else { 0 }).min(900));
        TextStyle { family: s.family, weight, ..own }
    }

    /// Draws a text of a guide on up to `lines` lines, and answers how tall it is.
    fn set(&mut self, text: Cow<'d, str>, s: Set, r: Rect, lines: u32) -> f32 {
        if text.is_empty() || r.w <= 0.0 {
            return 0.0;
        }
        let style = self.set_style(&s);
        let count = if lines == 1 { 1 } else { self.measure.measure(&text, &style, r.w, lines).lines };
        let h = style.line * count as f32;
        self.put(Rect { h, ..r }, s.when, Paint::Text { text, style, colour: s.colour, lines, align: s.align });
        h
    }

    fn set_wide(&mut self, text: &str, s: &Set) -> f32 {
        let style = self.set_style(s);
        self.measure.measure(text, &style, f32::INFINITY, 1).width.ceil()
    }

    fn drawn(&self, n: &'d Node, r: Rect) -> Drawn<'d> {
        let look = n.props.object("look").unwrap_or(&NO_LOOK);
        let shape = guide_shape(look);
        let device = if self.tv() {
            2
        } else if self.compact() {
            0
        } else {
            1
        };
        let family = match look.text("typeface") {
            "plain" => Some(Family::Body),
            "narrow" => Some(Family::Narrow),
            "mono" => Some(Family::Mono),
            "serif" => Some(Family::Serif),
            _ => None,
        };
        let density = match look.text("density") {
            "compact" => 0.8,
            "large" => 1.25,
            _ => 1.0,
        };
        // Never too low for a title in the size of text the person reads.
        let least = self.style("body").line + 2.0 * self.space("xs");
        let mut tones = guide_tones(look, &self.theme);
        if self.window.high_contrast {
            (tones.soft, tones.cell_soft, tones.live_soft) = (tones.text, tones.cell_text, tones.live_text);
        }
        Drawn {
            shape,
            tones,
            family: family.unwrap_or(shape.family),
            numbers: family.unwrap_or(shape.numbers),
            look,
            corner: if shape.corner.is_empty() { 0.0 } else { self.theme.corner(shape.corner) },
            column: shape.column[device].min(r.w * 0.4),
            row: (shape.rows[device] * density).round().max(least),
        }
    }

    /// A schedule: times along the top, then a row per channel, its name in a column of its own
    /// and its slots placed by when they start and end, and a line at now across them all.
    pub(super) fn time_grid(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let (start, end, now) = (p.int("start", 0), p.int("end", 0), p.int("now", 0));
        if end <= start {
            return 0.0;
        }
        let head = self.heading(p, r);
        let d = self.drawn(n, r);
        let (shape, t) = (d.shape, d.tones);
        let r = Rect { y: r.y + head, ..r };
        let (pad, line, rows) = (self.space("s"), self.style("caption").line, n.children.len());
        let header = line + 2.0 * pad;
        let top_h = self.guide_top(n, &d, r, false);
        let h = top_h + header + rows as f32 * d.row;
        if self.drawing() {
            // A look with colours of its own brings its own ground.
            if t.background != self.theme.colour("bg") {
                let edge = if self.tv() { self.space("m") } else { pad };
                let ground = Rect::new(r.x - edge, r.y - edge, r.w + 2.0 * edge, h + 2.0 * edge);
                self.fill(ground, t.background, self.theme.corner("card"));
            }
            self.guide_top(n, &d, r, true);
        }
        let top = r.y + top_h;
        let per_second = (r.w - d.column).max(1.0) / (end - start) as f32;
        let x_of = |at: i64| r.x + d.column + (at.clamp(start, end) - start) as f32 * per_second;
        if self.drawing() && self.near(top, header) {
            let under = if shape.name == "box" { t.header } else { t.background };
            self.fill(Rect::new(r.x, top, r.w, header), under, 0.0);
            let times = Set::new("caption", d.numbers, if matches!(shape.name, "receiver" | "box") { t.accent } else { t.soft });
            for tick in objects(p, "ticks") {
                let x = x_of(tick.int("at", 0));
                if shape.rule > 0.0 {
                    self.fill(Rect::new(x, top, 1.0, header), t.line, 0.0);
                }
                let room = Rect::new(x + pad, top + pad, (1800.0 * per_second - 2.0 * pad).max(0.0), line);
                self.set(self.cased(&d, text_of(tick, "label")), times, room, 1);
            }
            if shape.rule > 0.0 {
                self.fill(Rect::new(r.x, top + header - shape.rule, r.w, shape.rule), t.line, 0.0);
            }
        }
        let current = self.guide_row(n).map(|row| row.id.as_str());
        let mut y = top + header;
        for (i, row) in n.children.iter().enumerate() {
            if self.drawing() && self.near(y, d.row) {
                let on = current == Some(row.id.as_str());
                self.time_row(row, &d, Rect::new(r.x, y, r.w, d.row), &x_of, now, [i, rows], on);
            }
            y += d.row;
        }
        if self.drawing() && (start..end).contains(&now) && d.look.flag("nowLine", true) {
            self.fill(Rect::new(x_of(now) - 1.0, top, 2.0, y - top), t.accent, 1.0);
        }
        self.want(p);
        head + h
    }

    /// The row the highlight is on, or was last on.
    fn guide_row(&self, n: &'d Node) -> Option<&'d Node> {
        let prefix = format!("{}:", n.id);
        let id = self.view.remembered.values().find(|v| v.starts_with(&prefix))?;
        n.children.iter().find(|c| *id == c.id || id.strip_prefix(c.id.as_str()).is_some_and(|rest| rest.starts_with(':')))
    }

    fn cased(&self, d: &Drawn<'_>, text: Cow<'d, str>) -> Cow<'d, str> {
        if d.shape.capitals { Cow::Owned(text.to_uppercase()) } else { text }
    }

    /// What is above a guide's times: the highlighted channel's picture and what is on, and the box
    /// its live stream plays in once the highlight settles. The same height whatever is highlighted,
    /// so moving the highlight never moves the grid. Only measures unless `draw`.
    fn guide_top(&mut self, n: &'d Node, d: &Drawn<'d>, r: Rect, draw: bool) -> f32 {
        let Some(set) = n.props.object("preview") else { return 0.0 };
        let (shape, t, gap) = (d.shape, d.tones, self.space("m"));
        let row = self.guide_row(n).or(n.children.first());
        let shown = row.and_then(|row| Some((row, row.props.object("preview")?)));
        let live = shown.filter(|(_, p)| !p.flag("slate", false) && !p.text("live").is_empty());
        let play = |rect: Rect, controls: Rect, corner: bool| {
            live.map(|(row, p)| Live {
                node: row.id.as_str(),
                rect,
                controls,
                corner,
                route: p.text("live"),
                muted: !set.flag("sound", false),
                settle_ms: set.int("settleMs", 600),
                keep: set.text("mode") == "last",
            })
        };
        if set.flag("corner", false) {
            // The guide has the whole page, and the app plays the channel in the frame's corner.
            if let Some(out) = self.out.as_mut().filter(|_| draw) {
                out.live.extend(play(Rect::default(), Rect::default(), true));
            }
            return 0.0;
        }
        let asked = Some(set.int("width", 0)).filter(|w| *w > 0).map(|w| w as f32);
        let wide = guide_preview_width(shape, asked, [r.w, self.window.height], self.compact());
        let over = set.text("bar") == "over";
        let pic_h = (wide * 9.0 / 16.0).round();
        let bar = if over { 0.0 } else { PREVIEW_BAR };
        // Words with no room beside the picture go under it.
        let beside = r.w - wide - self.space("l") >= 160.0;
        let (title, body, caption) = (self.style(shape.title).line, self.style("body").line, self.style("caption").line);
        let under = if beside { 0.0 } else { title + body + caption + self.space("s") };
        let h = pic_h + bar + under;
        if !draw || !self.near(r.y, h) {
            return h + gap;
        }
        let Some((row, p)) = shown else { return h + gap };
        let left = d.look.text_or("side", if shape.left { "left" } else { "right" }) == "left";
        let area = Rect { h: h + gap, ..r };
        if shape.edges == Edges::Bevel || shape.name == "receiver" {
            self.fill(area, t.panel, 0.0);
        }
        if shape.rule > 0.0 {
            let ink = if shape.name == "receiver" { t.accent } else { t.line };
            self.fill(Rect::new(r.x, r.y + area.h - shape.rule, r.w, shape.rule), ink, 0.0);
        }
        if d.look.flag("art", shape.art) && shape.art && self.picture(p, "picture", area, 0.0, true) {
            let veil = |alpha: u32| Colour(t.background.0 & !255 | alpha);
            self.fill(area, veil(0xd0), 0.0);
            self.put(area, When::Always, Paint::Fade { from: veil(0), to: t.background, down: true, corner: 0.0 });
        }
        let pic = Rect::new(if left || !beside { r.x } else { r.x + r.w - wide }, r.y, wide, pic_h);
        self.fill(pic, t.second_panel, d.corner);
        if p.flag("slate", false) {
            let words = Set { align: Align::Centre, ..Set::new("title", d.family, t.soft) };
            let y = pic.y + (pic_h - self.style("title").line) / 2.0;
            self.set(self.cased(d, text_of(p, "slateText")), words, Rect { y, ..pic }, 1);
        } else {
            self.picture(p, "picture", pic, d.corner, true);
        }
        let frame = match shape.edges {
            Edges::Bevel => 3.0,
            Edges::Rules | Edges::Outline => 1.0,
            Edges::Space | Edges::None => 0.0,
        };
        if frame > 0.0 {
            self.put(pic, When::Always, Paint::Box { fill: Colour::default(), line: t.line, thick: frame, corner: d.corner });
        }
        let controls = Rect::new(pic.x, pic.y + pic_h - if over { PREVIEW_BAR } else { 0.0 }, wide, PREVIEW_BAR);
        if let Some(out) = self.out.as_mut() {
            out.live.extend(play(pic, controls, false));
        }

        let space = self.space("l");
        let mut words = if !beside {
            Rect::new(r.x, r.y + pic_h + bar, r.w, under)
        } else if left {
            Rect::new(r.x + wide + space, r.y, r.w - wide - space, h)
        } else {
            Rect::new(r.x, r.y, r.w - wide - space, h)
        };
        if shape.edges == Edges::Bevel || shape.name == "receiver" {
            words = Rect { x: words.x + self.space("s"), w: (words.w - 2.0 * self.space("s")).max(0.0), ..words };
        }
        let foot = words.y + words.h;
        let number = text_of(&row.props, "number");
        let mut x = words.x;
        if !number.is_empty() {
            let s = Set::new("body", d.numbers, t.accent).weight(shape.weight);
            let w = self.set_wide(&number, &s);
            self.set(number, s, Rect { w: w.min(words.w), ..words }, 1);
            x += w + self.space("s");
        }
        let name = self.cased(d, text_of(&row.props, "title"));
        self.set(name, Set::new("body", d.family, t.soft), Rect { x, w: words.x + words.w - x, ..words }, 1);
        let mut y = words.y + body;
        let ink = if shape.name == "teletext" { t.accent } else { t.text };
        let lines = if beside { 2 } else { 1 };
        let heading = self.cased(d, text_of(p, "title"));
        y += self.set(heading, Set::new(shape.title, d.family, ink), Rect { y, ..words }, lines);
        for (key, role, colour, most) in
            [("time", "caption", t.soft, 1), ("text", "body", t.soft, if beside { 3 } else { 1 }), ("next", "caption", t.soft, 1)]
        {
            let room = ((foot - y) / self.style(role).line).floor() as u32;
            if room > 0 {
                y += self.set(self.cased(d, text_of(p, key)), Set::new(role, d.family, colour), Rect { y, ..words }, most.min(room));
            }
        }
        h + gap
    }

    /// One row of a guide: its number, logo and name, then its slots.
    #[allow(clippy::too_many_arguments)]
    fn time_row(
        &mut self,
        row: &'d Node,
        d: &Drawn<'d>,
        r: Rect,
        x_of: &dyn Fn(i64) -> f32,
        now: i64,
        [at, of]: [usize; 2],
        current: bool,
    ) {
        let before = (self.node, self.inside);
        self.node = row;
        let (p, shape, t, pad) = (&row.props, d.shape, d.tones, self.space("s"));
        let (number, name) = (text_of(p, "number"), text_of(p, "title"));
        let label = super::join_words(&[number.as_ref(), name.as_ref()]);
        if let Some(i) = self.say("", "row", &label, r, Some([at + 1, of]), None) {
            self.inside = Some(i);
        }
        let striped = shape.stripes && at % 2 == 1;
        let channel = Rect { w: d.column, ..r };
        let marked = current && shape.row_highlight;
        let (fill, ink, quiet) = if marked {
            (t.highlight, t.highlight_text, t.highlight_text)
        } else if current && shape.edges != Edges::Outline {
            (t.second_panel, t.text, t.accent)
        } else if striped {
            (t.panel, t.text, t.accent)
        } else if shape.edges == Edges::Bevel || shape.name == "modern" {
            (t.channel, t.text, t.accent)
        } else {
            (t.background, t.text, t.accent)
        };
        let ink = if p.flag("dim", false) && !marked { t.soft } else { ink };
        self.guide_box(d, channel, fill, fill, if current { t.accent } else { t.line });
        let mut x = r.x + pad;
        if !number.is_empty() {
            let s = Set::new("caption", d.numbers, quiet).weight(shape.weight);
            let w = self.set_wide(&number, &s).min(d.column / 3.0);
            let line = self.style("caption").line;
            self.set(number, s, Rect::new(x, r.y + (r.h - line) / 2.0, w, line), 1);
            x += w + pad;
        }
        let side = (r.h - 2.0 * pad).min(d.column - (x - r.x) - pad).max(0.0);
        if side > 8.0 && d.look.flag("logos", true) && self.picture(p, "logo", Rect::new(x, r.y + pad, side, side), d.corner, false) {
            x += side + pad;
        }
        let room = r.x + d.column - pad - x;
        if room > 24.0 {
            let role = if self.compact() || shape.name == "compact" { "caption" } else { "body" };
            let line = self.style(role).line;
            let s = Set::new(role, d.family, ink);
            self.set(self.cased(d, name), s, Rect::new(x, r.y + (r.h - line) / 2.0, room, line), 1);
        }
        for slot in &row.children {
            let (x0, x1) = (x_of(slot.props.int("start", 0)), x_of(slot.props.int("end", 0)));
            if x1 - x0 >= 2.0 {
                self.time_slot(slot, d, Rect::new(x0, r.y, x1 - x0, r.h), now, striped);
            }
        }
        (self.node, self.inside) = before;
    }

    /// The box of a cell or a channel, with the edges its shape has; answers where its words may be.
    fn guide_box(&mut self, d: &Drawn<'_>, r: Rect, from: Colour, to: Colour, line: Colour) -> Rect {
        let t = d.tones;
        let edge = |fill, line, thick, corner| Paint::Box { fill, line, thick, corner };
        match d.shape.edges {
            Edges::Space => {
                let r = Rect::new(r.x + 1.0, r.y + 2.0, r.w - 2.0, r.h - 4.0);
                self.fill(r, from, d.corner);
                r
            }
            Edges::Outline => {
                let r = Rect::new(r.x + 1.0, r.y + 3.0, r.w - 3.0, r.h - 6.0);
                self.put(r, When::Always, edge(Colour::default(), line, 1.0, d.corner));
                r
            }
            Edges::Bevel => {
                self.put(r, When::Always, Paint::Fade { from, to, down: true, corner: 0.0 });
                let (light, dark) = (Colour(0xffff_ff47), Colour(0x0000_0066));
                self.fill(Rect { h: 2.0, ..r }, light, 0.0);
                self.fill(Rect { w: 2.0, ..r }, light, 0.0);
                self.fill(Rect::new(r.x, r.y + r.h - 2.0, r.w, 2.0), dark, 0.0);
                self.fill(Rect::new(r.x + r.w - 2.0, r.y, 2.0, r.h), dark, 0.0);
                r.inset(2.0)
            }
            Edges::Rules => {
                self.fill(r, from, 0.0);
                let ink = if d.shape.name == "listings" { t.line } else { t.second_panel };
                self.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), ink, 0.0);
                self.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), ink, 0.0);
                r
            }
            Edges::None => {
                self.fill(r, from, 0.0);
                r
            }
        }
    }

    /// One slot: a box as wide as it lasts, its title and what follows, its marks, and how much
    /// of it has gone by while it is on now. With the highlight on it, all of it in its colour.
    fn time_slot(&mut self, slot: &'d Node, d: &Drawn<'d>, r: Rect, now: i64, striped: bool) {
        let before = self.node;
        self.node = slot;
        let (p, shape, t) = (&slot.props, d.shape, d.tones);
        let gap = p.text("kind") == "gap";
        let on = !gap && p.int("start", 0) <= now && now < p.int("end", 0);
        let past = !on && p.int("end", 0) <= now;
        let bare = shape.edges == Edges::Outline;
        let (from, to, text, soft) = if bare {
            (t.background, t.background, if gap || past { t.soft } else { t.text }, t.soft)
        } else if gap || past {
            (t.dimmed, t.dimmed, t.soft, t.soft)
        } else if on {
            (t.live, t.live_end, t.live_text, t.live_soft)
        } else if shape.name == "compact" {
            let ground = if striped { t.panel } else { t.background };
            (ground, ground, t.text, t.soft)
        } else {
            (t.cell, t.cell_end, t.cell_text, t.cell_soft)
        };
        let r = self.guide_box(d, r, from, to, if on { t.accent } else { t.line });
        self.tints(r, d.corner);
        if slot.action.is_some() {
            self.put(r, When::Focused, Paint::Box { fill: t.highlight, line: Colour::default(), thick: 0.0, corner: d.corner });
        }
        let pad = self.space("s").min(r.w / 4.0);
        let marks: Vec<&str> =
            p.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(super::slot_mark).collect();
        let small = self.style("caption").line;
        let room = r.w - 2.0 * pad - marks.len() as f32 * (small + 2.0);
        let role = if self.compact() || (shape.name == "compact" && !self.tv()) { "caption" } else { "body" };
        let line = self.style(role).line;
        let second = if d.shape.details {
            let mut said = vec![p.text("time"), p.text("details")];
            said.retain(|s| !s.is_empty());
            Cow::Owned(said.join(" · "))
        } else if d.look.flag("episodes", true) {
            text_of(p, "subtitle")
        } else {
            Cow::Borrowed("")
        };
        let two = !second.is_empty() && line + small <= r.h - 4.0;
        let mut texts: Vec<(Cow<'d, str>, Set, Rect)> = Vec::new();
        if room > 12.0 {
            let y = r.y + ((r.h - line - if two { small } else { 0.0 }) / 2.0).max(0.0);
            let title = Set::new(role, d.family, text).weight(if gap { 400 } else { shape.weight });
            texts.push((self.cased(d, text_of(p, "title")), title, Rect::new(r.x + pad, y, room, line)));
            if two {
                texts.push((self.cased(d, second), Set::new("caption", d.family, soft), Rect::new(r.x + pad, y + line, room, small)));
            }
        }
        for (words, set, at) in texts {
            if slot.action.is_some() {
                self.set(words.clone(), set, at, 1);
                self.set(words, set.focused(t.highlight_text), at, 1);
            } else {
                self.set(words, set, at, 1);
            }
        }
        if room > 12.0 {
            let mut x = r.x + r.w - pad - small;
            for name in marks.iter().rev() {
                let at = Rect::new(x, r.y + pad, small, small);
                self.put(at, When::Always, Paint::Icon { name, colour: soft });
                if slot.action.is_some() {
                    self.put(at, When::Focused, Paint::Icon { name, colour: t.highlight_text });
                }
                x -= small + 2.0;
            }
        }
        if on
            && d.look.flag("progress", true)
            && let Some(f) = p.num("progress")
        {
            // Under the words, however low the row is.
            let thick = if two && line + small > r.h - 14.0 { 2.0 } else { 3.0 };
            let at = Rect::new(r.x + pad, r.y + r.h - thick - if thick < 3.0 { 0.0 } else { 2.0 }, (r.w - 2.0 * pad).max(0.0), thick);
            let ink = if bare { t.accent } else { t.progress };
            self.fill(at, Colour(ink.0 & !255 | 0x40), 1.5);
            self.fill(Rect { w: at.w * f.clamp(0.0, 1.0) as f32, ..at }, ink, 1.5);
        }
        let label = slot_label(&self.doc.meta.language, p, on);
        self.say("", "gridcell", &label, r, None, None);
        if slot.action.is_some() {
            self.stop("", r, d.corner, slot.action.as_deref().map(Cow::Borrowed));
        }
        self.node = before;
    }
}
