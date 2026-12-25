// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a shelf has of its own: the panel under a row with `detail`, and the lettering on the spine
//! of a game's case.

use super::{Pen, Press, Style, action_of, text_of};
use crate::normalise::objects;
use crate::scene::{Align, Family, Paint, Rect, TextStyle, When};
use crate::{Held, Node, PropsExt, key_cap};
use std::borrow::Cow;

impl<'d> Pen<'_, 'd> {
    /// How high the panel under a row with `detail` is. It has the room of the card with the most
    /// buttons, so the page stays put as focus moves along.
    pub(super) fn detail_high(&mut self, cards: &'d [Node], w: f32) -> f32 {
        if cards.is_empty() {
            return 0.0;
        }
        // Measured, not drawn.
        let out = self.out.take();
        let mut buttons = 0.0_f32;
        for c in cards.iter().take(self.l.budget.shelf_items) {
            let list = self.detail_buttons(c);
            buttons = buttons.max(self.buttons(list, Rect::new(0.0, 0.0, w, 0.0)));
        }
        self.out = out;
        2.0 * self.space("s") + self.style("heading").line + self.style("caption").line + buttons
    }

    /// The panel: the title, subtitle and actions of the card focus is on, or was last on; the first
    /// card's until focus moves.
    pub(super) fn detail(&mut self, cards: &'d [Node], r: Rect) {
        let on = cards.iter().find(|c| self.view.remembered.values().any(|id| *id == c.id));
        let Some(c) = on.or_else(|| cards.first()) else { return };
        let gap = self.space("s");
        let mut at = Rect { y: r.y + gap, ..r };
        self.title(text_of(&c.props, "title"), "heading", "text", at, 1, Align::Start);
        at.y += self.style("heading").line;
        self.title(text_of(&c.props, "subtitle"), "caption", "secondaryText", at, 1, Align::Start);
        at.y += self.style("caption").line + gap;
        let list = self.detail_buttons(c);
        self.buttons(list, at);
    }

    /// A card's actions, each with the key that does it; with none, the one that opens it.
    fn detail_buttons(&self, c: &'d Node) -> Vec<Press<'d>> {
        let held = if self.tv() { Held::Remote } else { Held::Keyboard };
        let mut list: Vec<Press<'d>> = objects(&c.props, "actions")
            .enumerate()
            .map(|(i, a)| {
                let cap = key_cap(a.text("glyph"), held);
                Press {
                    part: a.text("id"),
                    label: if cap.is_empty() { text_of(a, "label") } else { format!("{} · {cap}", a.text("label")).into() },
                    icon: a.text("icon"),
                    style: if i == 0 { Style::Primary } else { Style::Secondary },
                    action: action_of(a),
                }
            })
            .collect();
        if list.is_empty()
            && let Some(action) = c.action.as_deref()
        {
            list.push(Press {
                part: "open",
                label: self.word("moreInfo").into(),
                icon: "",
                style: Style::Primary,
                action: Some(Cow::Borrowed(action)),
            });
        }
        list
    }

    /// The lettering on the spine of a case: its name running up it, the console's at its foot, and a
    /// star at its head for a favourite (the badge "★"). No other badge fits on one.
    pub(super) fn spine(&mut self, c: &'d Node, r: Rect, pictured: bool, corner: f32) {
        let p = &c.props;
        // Over the picture the words need a shade; a spine without one is the theme's own surface.
        let ink = if pictured {
            let shade = self.role("scrim");
            self.fill(r, shade, corner);
            "onImage"
        } else {
            "text"
        };
        let pad = self.space("xs").max(4.0);
        let mut top = r.y + pad;
        if p.array("badges").iter().any(|b| b.as_str() == Some("★")) {
            let side = (r.w * 0.5).round();
            self.icon("star", Rect::new(r.x + (r.w - side) / 2.0, top, side, side), ink);
            top += side + pad;
        }
        let mut foot = r.bottom() - pad;
        let console = text_of(p, "console");
        if !console.is_empty() {
            let run = (r.h * 0.3).round();
            self.up_the_spine(console, r, foot - run, run, (r.w * 0.24).max(9.0), ink);
            foot -= run + pad;
        }
        let run = (foot - top).max(0.0);
        self.up_the_spine(text_of(p, "title"), r, top, run, (r.w * 0.36).max(10.0), ink);
    }

    /// One line of words read from the foot to the head, `run` long from `top`, in the middle of a spine.
    fn up_the_spine(&mut self, text: Cow<'d, str>, spine: Rect, top: f32, run: f32, size: f32, ink: &str) {
        if text.is_empty() || run <= 0.0 {
            return;
        }
        // The letters are on a picture of a case, so they go by its size.
        let style = TextStyle { size, line: (size * 1.2).round(), family: Family::Display, weight: 700, ..self.style("title") };
        // Laid out lying along, about the place it stands, then turned.
        let at = Rect::new(spine.x + (spine.w - run) / 2.0, top + (run - style.line) / 2.0, run, style.line);
        let colour = self.role(ink);
        self.put(at, When::Always, Paint::Text { text, style, colour, lines: 1, align: Align::Start });
        self.turn(1, at, -90.0, None, false);
    }
}
