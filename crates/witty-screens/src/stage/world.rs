// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is behind the pages of a module's world: a gradient, a soft glow or a picture, the whole
//! window wide.

use super::Pen;
use crate::scene::{Colour, Paint, Rect, When};

/// Where each light of a glow is, in parts of the window: its middle, and how far it reaches.
const LIGHTS: [[f32; 4]; 3] = [[0.1, 0.02, 0.58, 0.8], [0.95, 0.3, 0.52, 0.75], [0.45, 1.05, 0.6, 0.62]];
/// The lights come again this far down, in windows, so a long page is lit all the way.
const AGAIN: f32 = 1.35;
/// How much of a picture's foot fades into the page.
const FADES: f32 = 0.4;

impl Pen<'_, '_> {
    /// Whether the page is in a world.
    pub(super) fn in_world(&self) -> bool {
        self.doc.theme.as_ref().is_some_and(|t| t.world.is_some())
    }

    /// How high the band is that a world's menu shares with the page's keys, and where the keys may begin in it. None:
    /// the menu is somewhere else.
    pub(super) fn band(&mut self) -> Option<[f32; 2]> {
        let l = self.l;
        let shell = l.shell.as_ref().filter(|s| s.nav != "bottomTabs")?;
        let menu = &shell.world.as_ref().filter(|w| !w.menu.is_empty())?.menu;
        // The frame leaves the page more room at the foot than keys alone take only where the menu is there too.
        let keys = self.style("caption").line + 2.0 * self.space("s");
        let safe = l.safe_area.bottom as f32;
        if safe <= 0.0 || self.window.insets[2] <= safe + keys + 0.5 {
            return None;
        }
        let [wide, high] = crate::frame::band_of(l, &self.theme, self.window, menu, self.measure);
        Some([high, (self.window.width + wide) / 2.0 + self.space("m")])
    }

    /// Draws what is behind the page on its ground. It needs nothing of an app but what every
    /// scene does, and scrolls with the page.
    pub(super) fn backdrop(&mut self, all: Rect) {
        let doc = self.doc;
        let Some(b) = doc.theme.as_ref().and_then(|t| t.world.as_ref()?.background.as_ref()).filter(|_| self.drawing()) else {
            return;
        };
        let (w, h) = (self.window.width, self.window.height);
        let colours: Vec<Colour> = b.colours.iter().filter_map(|c| Colour::parse(c)).collect();
        match (b.kind.as_str(), &colours[..]) {
            ("gradient", [from, to, ..]) => self.put(all, When::Always, Paint::Fade { from: *from, to: *to, down: true, corner: 0.0 }),
            // Colour alone, and less of it is easier to read: it goes for whoever asked for more contrast or less glass.
            ("glow", lights) if !self.window.high_contrast && !self.window.reduce_transparency => {
                let mut top = 0.0;
                while top < all.h {
                    for (light, [x, y, rx, ry]) in lights.iter().zip(LIGHTS) {
                        let (rx, ry) = (rx * w, ry * h);
                        let at = Rect::new(x * w - rx, top + y * h - ry, rx * 2.0, ry * 2.0);
                        if self.near(at.y, at.h) {
                            self.put(at, When::Always, Paint::Glow { colour: *light });
                        }
                    }
                    top += h * AGAIN;
                }
            }
            ("picture", [veil, ..]) if !self.window.high_contrast => {
                let r = Rect::new(0.0, 0.0, w, h.min(all.h));
                let ground = self.theme.colour("bg");
                self.put(
                    r,
                    When::Always,
                    Paint::Picture { url: &b.url, fill: true, corner: 0.0, before: ground, tint: None, whole: false },
                );
                self.put(r, When::Always, Paint::Box { fill: *veil, line: Colour::default(), thick: 0.0, corner: 0.0 });
                let foot = Rect { y: r.h * (1.0 - FADES), h: r.h * FADES, ..r };
                self.put(foot, When::Always, Paint::Fade { from: Colour(ground.0 & !255), to: ground, down: true, corner: 0.0 });
            }
            _ => {}
        }
    }
}
