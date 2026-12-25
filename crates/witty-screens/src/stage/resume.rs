// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lays out the one wide piece a page opens with to go on where someone stopped: the cover in its
//! form, leaning a little, the name, two buttons, and a frame with what was on the screen.

use super::{Pen, Press, Style, aspect, card_style, joined_facts, text_of, under_title};
use crate::normalise::Normaliser;
use crate::scene::{Align, Colour, Paint, Rect, When};
use crate::{Node, Props, PropsExt};
use std::borrow::Cow;

/// How far the cover leans, in degrees.
const LEAN: f32 = -3.5;

impl<'d> Pen<'_, 'd> {
    pub(super) fn resume(&mut self, n: &'d Node, r: Rect) -> f32 {
        let Some(c) = n.children.first() else { return 0.0 };
        let p = &c.props;
        let stacked = self.compact();
        let (pad, gap) = (if stacked { self.space("l").min(20.0) } else { (r.w * 0.027).round() }, self.space("l"));
        let inner = (r.w - 2.0 * pad).max(1.0);
        let shape = card_style("case").map_or("7/10", |s| s.aspect.as_str());
        let w = if stacked { (inner * 0.52).min(self.window.height * 0.26) } else { (r.w * 0.17).clamp(150.0, 300.0) }.round();
        let tall = aspect(w, shape).round();
        // What a leaning cover takes more than an upright one.
        let more = (tall * LEAN.to_radians().sin().abs() / 2.0).ceil();
        if stacked {
            let words = Rect::new(r.x + pad, 0.0, inner, 0.0);
            let high = self.resume_words(n, p, words, true, false);
            let h = pad + more + tall + more + gap * 0.75 + high + pad;
            if self.drawing() {
                self.resume_ground(n, c, Rect { h, ..r }, |pen| {
                    pen.leaning(p, Rect::new(r.x + (r.w - w) / 2.0, r.y + pad + more, w, tall));
                    pen.resume_words(n, p, Rect { y: r.y + h - pad - high, ..words }, true, true);
                });
            }
            return h;
        }
        let start = more * 2.0 + w + gap * 1.4;
        // The screen has its place at the end while the words keep room for theirs.
        let screen = (r.w * 0.27).round();
        let least = self.style("body").size * 17.0;
        let shown = inner - start - screen - gap >= least;
        let words = Rect::new(r.x + pad + start, 0.0, inner - start - if shown { screen + gap } else { 0.0 }, 0.0);
        let high = self.resume_words(n, p, words, false, false);
        let deep = (screen * 0.75).round();
        let h = (2.0 * pad + (tall + more).max(high).max(if shown { deep } else { 0.0 })).round();
        if self.drawing() {
            self.resume_ground(n, c, Rect { h, ..r }, |pen| {
                pen.leaning(p, Rect::new(r.x + pad + more, r.y + (h - tall) / 2.0, w, tall));
                pen.resume_words(n, p, Rect { y: r.y + (h - high) / 2.0, ..words }, false, true);
                if shown {
                    pen.left_off(p, Rect::new(r.x + r.w - pad - screen, r.y + (h - deep) / 2.0, screen, deep));
                }
            });
        }
        h
    }

    fn resume_ground(&mut self, n: &'d Node, c: &'d Node, r: Rect, draw: impl FnOnce(&mut Self)) {
        let before = self.inside;
        let label = Normaliser { l: self.l, page: "", lang: &self.doc.meta.language }.name(c, Some(n)).label;
        self.inside = self.say("slide", "group", &label, r, None, None).or(before);
        let (fill, line) = (self.role("surface"), self.role("border"));
        let corner = self.theme.corner("card") * 1.8;
        self.put(r, When::Always, Paint::Box { fill, line, thick: 1.0, corner });
        draw(self);
        self.inside = before;
    }

    /// The cover, leaning.
    fn leaning(&mut self, p: &'d Props, r: Rect) {
        let from = self.out.as_ref().map_or(0, |o| o.pieces.len());
        let corner = self.theme.corner("card");
        if self.in_form(p, r).is_none() && !self.picture(p, "image", r, corner, true) {
            let own = self.role("accent");
            self.label(text_of(p, "title"), own, r, corner);
        }
        let count = self.out.as_ref().map_or(0, |o| o.pieces.len()) - from;
        self.turn(count, r, LEAN, None, false);
    }

    /// The small line, the name, the facts and the buttons. Drawn, or only measured.
    fn resume_words(&mut self, n: &'d Node, p: &'d Props, r: Rect, centred: bool, draw: bool) -> f32 {
        let kept = if draw { None } else { self.out.take() };
        let align = if centred { Align::Centre } else { Align::Start };
        let (mut y, gap) = (r.y, self.space("s"));
        let line = self.style("button");
        let small = self.styled(text_of(&n.props, "title"), line, "link", Rect { y, ..r }, 2, align);
        y += if small > 0.0 { small + gap * 0.5 } else { 0.0 };
        y += self.resume_name(text_of(p, "title"), Rect { y, ..r }, align);
        let facts = joined_facts(p);
        if !facts.is_empty() {
            y += under_title(&self.style("body"));
            y += self.text(facts, "body", "secondaryText", Rect { y, ..r }, 3, align);
        }
        if let Some(f) = p.num("progress") {
            let w = r.w.min(320.0);
            y += gap;
            self.bar(f, Rect::new(if centred { r.x + (r.w - w) / 2.0 } else { r.x }, y, w, 4.0));
            y += 4.0;
        }
        let mut list = self.actions(p, false);
        list.iter_mut().filter(|b| b.style == Style::Secondary).for_each(|b| b.style = Style::Lined);
        if !list.is_empty() {
            y += self.space("m") + gap * 0.5;
            y += self.resume_buttons(list, Rect { y, ..r }, centred);
        }
        if !draw {
            self.out = kept;
        }
        y - r.y
    }

    /// The name: large beside a cover, and smaller when it is long.
    fn resume_name(&mut self, name: Cow<'d, str>, r: Rect, align: Align) -> f32 {
        let own = self.style("display");
        let mut size = if self.compact() { own.size } else { own.size.max(self.window.width.min(1600.0) * 0.036) };
        while size > own.size {
            let style = self.style_at("display", size);
            let whole = name.split_whitespace().all(|w| self.measure.measure(w, &style, f32::INFINITY, 1).width <= r.w);
            if whole && self.measure.measure(&name, &style, r.w, 3).lines <= 2 {
                return self.styled(name, style, "text", r, 2, align);
            }
            size -= 2.0;
        }
        self.title(name, "display", "text", r, 2, align)
    }

    /// Buttons beside each other, with room for the ring of the one that has focus, or, when they don't fit on a line,
    /// each as wide as it.
    fn resume_buttons(&mut self, list: Vec<Press<'d>>, r: Rect, centred: bool) -> f32 {
        let (h, gap) = (self.button_height(), self.space("s") * 1.5);
        let all = list.iter().map(|b| self.button_width(b) + gap).sum::<f32>() - gap;
        let beside = all <= r.w;
        let (mut x, mut y) = (if centred && beside { r.x + (r.w - all) / 2.0 } else { r.x }, r.y);
        for b in list {
            let w = if beside { self.button_width(&b) } else { r.w };
            self.button(b, Rect::new(x, y, w, h));
            (x, y) = if beside { (x + w + gap, y) } else { (x, y + h + gap) };
        }
        if beside { h } else { y - gap - r.y }
    }

    /// What was on the screen when it was left, in a frame. Without a picture of that, the frame has a drawing in the
    /// form's colour.
    fn left_off(&mut self, p: &'d Props, r: Rect) {
        let round = self.theme.corner("card");
        let edge = (r.w * 0.045).round();
        self.put(
            r,
            When::Always,
            Paint::Box { fill: Colour(0x2326_31ff), line: Colour(0x4c51_62ff), thick: 1.0, corner: round + edge * 0.6 },
        );
        self.raise("raised");
        let at = r.inset(edge);
        if self.picture(p, "screen", at, round * 0.6, true) {
            return;
        }
        let own = Colour::parse(p.text("formColour")).unwrap_or_else(|| self.role("accent"));
        self.steady(r, |pen| pen.resting(own, at, round * 0.6));
    }
}
