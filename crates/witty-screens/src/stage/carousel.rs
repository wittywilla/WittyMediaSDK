// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Lays out a carousel: covers in a row, the one in front large and in the middle, its neighbours
//! smaller at its sides, and the front one's words under it.

use super::{Pen, Room, aspect, card_style, text_of};
use crate::scene::{Align, Rect, Snap};
use crate::{Node, PropsExt};

/// How large the covers at the sides are, beside the one in front.
const SIDE: f32 = 0.8;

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
                out.snaps.push(Snap { scroller: out.scrollers.len() - 1, every: step });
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
}
