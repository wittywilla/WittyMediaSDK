// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lays out a carousel: covers in a row, the one in front large and in the middle, its neighbours
//! smaller at its sides, and the front one's words under it. And a cover flow, whose neighbours are
//! turned aside and lie over each other.

use super::{Pen, Room, aspect, card_style, joined_facts, text_of};
use crate::normalise::Normaliser;
use crate::scene::{Align, Flow, Rect, Snap, Turn};
use crate::{Node, PropsExt};
use std::borrow::Cow;

/// How large the covers at the sides are, beside the one in front.
const SIDE: f32 = 0.8;

/// A cover flow, in shares of the width of the cover in front: from one neighbour to the next, how much further out the
/// first of them stands, and how far a turned one reaches from its own middle.
const FLOW_STEP: f32 = 0.29;
const FLOW_APART: f32 = 0.38;
const FLOW_REACH: f32 = 0.26;
/// How far a neighbour is turned, in degrees, how large it is, and how many widths away the eye is.
const FLOW_YAW: f32 = 55.0;
const FLOW_SIZE: f32 = 0.88;
const FLOW_EYE: f32 = 4.0;

impl<'d> Pen<'_, 'd> {
    pub(super) fn carousel(&mut self, n: &'d Node, style: &str, width: f32, titles: bool, r: Rect) -> f32 {
        // A cover in front never fills a phone: the next ones show that there are more.
        let w = width.min(r.w * 0.72);
        let shape = card_style(style).map_or("1/1", |s| s.aspect.as_str());
        let tall = aspect(w, shape).round();
        let (title, small, pad) = (self.style("title").line, self.style("caption").line, self.space("s"));
        let first = &n.children[..n.children.len().min(self.l.budget.shelf_items.max(1))];
        let facts = first.is_empty() || first.iter().any(|c| !c.props.text("subtitle").is_empty());
        let h = tall + if titles { 2.0 * pad + title + if facts { small } else { 0.0 } } else { 0.0 };
        let count = n.children.len();
        if !self.drawing() || count == 0 {
            return h;
        }
        // With less motion nothing grows or shrinks as the row moves.
        let side = if self.window.reduce_motion { 1.0 } else { SIDE };
        let step = (w * (1.0 + side) / 2.0 + self.gap()).round();
        let last = (count - 1) as f32 * step;
        let offset = self.view.rows.get(&n.id).copied().unwrap_or(0.0).clamp(0.0, last);
        let front = (offset / step).round() as usize;
        let middle = self.window.width / 2.0;
        // Drawn again when another cover comes to the front.
        let covers = [(front as f32 - 0.5) * step, (front as f32 + 0.5) * step];
        let total = n.props.int("total", 0).max(count as i64) as usize;
        let seen = (self.window.width / step).ceil() as usize + 1;
        self.scroll(n, Rect::new(0.0, r.y, self.window.width, h), self.window.width + last, covers, |pen| {
            if let Some(out) = &mut pen.out {
                out.snaps.push(Snap { scroller: out.scrollers.len() - 1, every: step, apart: 0.0 });
            }
            for (i, c) in n.children.iter().enumerate().skip(front.saturating_sub(seen)).take(2 * seen + 1) {
                let wide = if i == front { w } else { (w * side).round() };
                let high = aspect(wide, shape).round();
                let at = Rect::new(middle + i as f32 * step - wide / 2.0, r.y + (tall - high) / 2.0, wide, high);
                pen.one_card(c, n, at, false, Room::default(), [i + 1, total]);
            }
            if titles && let Some(c) = n.children.get(front) {
                let words = r.w.min(2.0 * step);
                let at = Rect::new(middle + front as f32 * step - words / 2.0, r.y + tall + 2.0 * pad, words, 0.0);
                pen.title(text_of(&c.props, "title"), "title", "text", at, 1, Align::Centre);
                let subtitle = if facts { text_of(&c.props, "subtitle") } else { "".into() };
                pen.title(subtitle, "caption", "secondaryText", Rect { y: at.y + title, ..at }, 1, Align::Centre);
            }
            if front + seen >= count {
                pen.want(&n.props);
            }
        });
        h
    }

    /// A cover flow. The covers stand by the row's offset, so it moves without a new scene, and needs one only when
    /// another comes to the front.
    pub(super) fn flow(&mut self, n: &'d Node, style: &str, width: f32, titles: bool, r: Rect) -> f32 {
        let shape = card_style(style).map_or("1/1", |s| s.aspect.as_str());
        // Larger than in a row, but there is room for its neighbours, and for its words in the same window.
        let (name, small, pad) = (self.style("heading").line, self.style("body").line, self.space("s"));
        let (high, upright) = (self.window.height, aspect(100.0, shape) / 100.0);
        // The first page of cards decides whether there is a line for facts, so what comes later moves nothing.
        let first = &n.children[..n.children.len().min(self.l.budget.shelf_items.max(1))];
        let told = |c: &Node| !c.props.text("subtitle").is_empty() || !joined_facts(&c.props).is_empty();
        let facts = first.is_empty() || first.iter().any(told);
        let small = if facts { small } else { 0.0 };
        // On a television the page's name is over it and its keys are under it.
        let room = high * if self.tv() { 0.48 } else { 0.56 };
        let most = (high * 0.46).min(room - 2.0 * pad - name - small).max(high * 0.2);
        let w = (width * 1.3).max(high * 0.36 / upright).min(r.w * 0.56).min(most / upright);
        let w = w.round().max(1.0);
        let tall = aspect(w, shape).round();
        let h = tall + if titles { 2.0 * pad + name + small } else { 0.0 };
        let count = n.children.len();
        if !self.drawing() || count == 0 {
            return h;
        }
        let every = (w * FLOW_STEP).round();
        let flow = Flow { every, apart: w * FLOW_APART, yaw: FLOW_YAW, size: FLOW_SIZE, eye: w * FLOW_EYE };
        let last = (count - 1) as f32 * every;
        let offset = self.view.rows.get(&n.id).copied().unwrap_or(0.0).clamp(0.0, last);
        let front = (offset / every).round() as usize;
        let middle = self.window.width / 2.0;
        let covers = [(front as f32 - 0.5) * every, (front as f32 + 0.5) * every];
        let total = n.props.int("total", 0).max(count as i64) as usize;
        let seen = ((middle - flow.apart).max(0.0) / every).ceil() as usize + 1;
        let (from, to) = (front.saturating_sub(seen), (front + seen + 1).min(count));
        // What is seen of one beside the front is the strip at its outer side.
        let strip = flow.apart + w * FLOW_REACH - every / 2.0;
        self.scroll(n, Rect::new(0.0, r.y, self.window.width, h), self.window.width + last, covers, |pen| {
            if let Some(out) = &mut pen.out {
                out.snaps.push(Snap { scroller: out.scrollers.len() - 1, every, apart: strip });
            }
            let at = |i: usize| Rect::new(middle + i as f32 * every - w / 2.0, r.y, w, tall);
            // The furthest first, so each lies under the one before it.
            for i in (from..front).chain((front + 1..to).rev()).chain(std::iter::once(front)) {
                pen.flowing(&n.children[i], style, at(i), flow);
            }
            for (i, c) in n.children.iter().enumerate().take(to).skip(from) {
                let whole = at(i);
                let out = match i.cmp(&front) {
                    std::cmp::Ordering::Less => -strip,
                    std::cmp::Ordering::Equal => 0.0,
                    std::cmp::Ordering::Greater => strip,
                };
                let wide = if i == front { w } else { every };
                let rect = Rect { x: whole.x + w / 2.0 + out - wide / 2.0, w: wide, ..whole };
                let before = (pen.node, pen.inside);
                pen.node = c;
                let e = Normaliser { l: pen.l, page: "", lang: &pen.doc.meta.language }.name(c, Some(n));
                pen.say("", "listitem", &e.label, rect, Some([i + 1, total]), e.progress);
                if c.focus.is_some() {
                    pen.formed_stop(&c.props, rect, whole, pen.theme.corner("card"), c.action.as_deref().map(Cow::Borrowed));
                    pen.turn(1, whole, 0.0, Some(flow), false);
                }
                (pen.node, pen.inside) = before;
            }
            if titles {
                let p = &n.children[front].props;
                let words = Rect::new(r.x + front as f32 * every, r.y + tall + 2.0 * pad, r.w, 0.0);
                let least = pen.style("body").size;
                pen.name(text_of(p, "title"), "heading", least, words, Align::Centre);
                if facts {
                    let told = [p.text("subtitle").to_owned(), joined_facts(p)];
                    let told = told.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
                    pen.text(told, "body", "secondaryText", Rect { y: words.y + name, ..words }, 1, Align::Centre);
                }
            }
            if front + seen >= count {
                pen.want(&n.props);
            }
        });
        h
    }

    /// One cover of a flow, without words, and the shade that lies over it when it is turned.
    fn flowing(&mut self, c: &'d Node, style: &str, r: Rect, flow: Flow) {
        let before = self.node;
        self.node = c;
        let from = self.out.as_ref().map_or(0, |o| o.pieces.len());
        let (p, corner) = (&c.props, self.theme.corner("card"));
        let formed = if matches!(style, "case" | "game") { self.in_form(p, r) } else { None };
        if formed.is_none() && !self.picture(p, "image", r, corner, true) {
            let ground = self.role("surface");
            self.label(text_of(p, "title"), ground, r, corner);
        }
        self.marks(p, formed.unwrap_or(r), corner);
        self.shade(p, r, corner);
        let count = self.out.as_ref().map_or(0, |o| o.pieces.len()) - from;
        self.turn(count, r, 0.0, Some(flow), true);
        self.node = before;
    }

    /// The last pieces drawn are turned together, about the middle of a box.
    pub(super) fn turn(&mut self, count: usize, about: Rect, tilt: f32, flow: Option<Flow>, shaded: bool) {
        let at = self.turned(about);
        if let Some(out) = self.out.as_mut().filter(|_| count > 0) {
            let to = out.pieces.len();
            out.turns.push(Turn { pieces: [to - count, to], about: [at.x + at.w / 2.0, at.y + at.h / 2.0], tilt, flow, shaded });
        }
    }
}
