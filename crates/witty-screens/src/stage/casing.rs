// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws a cover inside the form its game came on: a cartridge, a case, a tape. The forms are drawn
//! from a few outlines of our own, in the colour the module gives; none is any maker's. A form is a
//! picture, so it is never mirrored.

use super::{Pen, text_of};
use crate::scene::{Align, Colour, Family, Paint, Rect, Stop, TextStyle, When};
use crate::{Action, Props, PropsExt};
use std::borrow::Cow;
use std::fmt::Write;

/// How high a form's box is when it is 100 wide.
const HIGH: f32 = 1000.0 / 7.0;
const WHITE: Colour = Colour(0xffff_ffff);
const BLACK: Colour = Colour(0x0000_00ff);

/// A corner of an outline, going round it clockwise: where it is, and how round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner(f32, f32, f32);

/// What is drawn on a form besides its body and its picture.
#[derive(Clone, Copy, PartialEq)]
enum Extra {
    /// The grip of a cartridge: upright ribs in this box.
    Ribs([f32; 4]),
    /// Ribs on both its shoulders.
    Shoulders,
    Contacts,
    Disc,
    Side,
    Reels,
    Cabinet,
    Shutter,
}

struct Form {
    outline: Vec<Corner>,
    /// Where the picture is: x, y, width, height.
    label: [f32; 4],
    round: f32,
    extra: Extra,
}

impl Form {
    /// The form of a name, in a box 100 wide.
    fn named(name: &str) -> Option<Self> {
        let c = |l: &[(f32, f32, f32)]| l.iter().map(|(x, y, r)| Corner(*x, *y, *r)).collect::<Vec<_>>();
        let of = |outline, label, round, extra| Self { outline, label, round, extra };
        Some(match name {
            "cartridge" => {
                let all = [
                    (0.0, 0.0, 9.0),
                    (100.0, 0.0, 9.0),
                    (100.0, 131.0, 2.0),
                    (90.0, 131.0, 1.0),
                    (90.0, HIGH, 2.0),
                    (10.0, HIGH, 2.0),
                    (10.0, 131.0, 1.0),
                    (0.0, 131.0, 2.0),
                ];
                of(c(&all), [7.0, 13.5, 86.0, 112.5], 4.0, Extra::Ribs([21.0, 4.0, 58.0, 6.0]))
            }
            "cartridge-wide" => {
                let all = [
                    (0.0, 0.0, 7.0),
                    (100.0, 0.0, 7.0),
                    (100.0, 98.0, 4.0),
                    (90.0, 108.0, 4.0),
                    (90.0, HIGH, 3.0),
                    (10.0, HIGH, 3.0),
                    (10.0, 108.0, 4.0),
                    (0.0, 98.0, 4.0),
                ];
                of(c(&all), [14.0, 8.0, 72.0, 127.0], 3.0, Extra::Shoulders)
            }
            "cartridge-notched" => {
                let all = [(0.0, 0.0, 8.0), (88.0, 0.0, 1.5), (88.0, 7.0, 1.0), (100.0, 7.0, 1.5), (100.0, HIGH, 13.0), (0.0, HIGH, 7.0)];
                of(c(&all), [8.0, 14.5, 84.0, 118.5], 4.0, Extra::Ribs([13.0, 4.5, 62.0, 6.0]))
            }
            "card" => {
                let all = [(0.0, 0.0, 6.0), (78.0, 0.0, 3.0), (100.0, 22.0, 3.0), (100.0, HIGH, 6.0), (0.0, HIGH, 6.0)];
                of(c(&all), [6.0, 24.0, 88.0, 98.0], 3.0, Extra::Contacts)
            }
            "disc" => {
                // The disc looks out at the side: the outline goes round it too.
                let (x, r) = (72.0f32, 28.0f32);
                let to = ((94.0 - x) / r).acos();
                let mut all = c(&[(0.0, 0.0, 2.5), (94.0, 0.0, 2.5)]);
                all.extend((0..=8).map(|i| {
                    let a = to * (i as f32 / 4.0 - 1.0);
                    Corner(x + r * a.cos(), HIGH / 2.0 + r * a.sin(), 0.0)
                }));
                all.extend(c(&[(94.0, HIGH, 2.5), (0.0, HIGH, 2.5)]));
                of(all, [9.5, 0.0, 84.5, HIGH], 2.0, Extra::Disc)
            }
            "box" => {
                let all =
                    [(0.0, 7.0, 0.0), (11.0, 0.0, 0.0), (100.0, 0.0, 0.0), (100.0, HIGH - 7.0, 0.0), (89.0, HIGH, 0.0), (0.0, HIGH, 0.0)];
                of(c(&all), [0.0, 15.0, 89.0, HIGH - 15.0], 0.0, Extra::Side)
            }
            "tape" => {
                let all = [(0.0, 0.0, 6.0), (100.0, 0.0, 6.0), (100.0, HIGH, 6.0), (0.0, HIGH, 6.0)];
                of(c(&all), [7.0, 7.0, 86.0, 81.0], 3.0, Extra::Reels)
            }
            "marquee" => {
                let all = [
                    (0.0, 0.0, 4.0),
                    (100.0, 0.0, 4.0),
                    (100.0, 23.0, 2.0),
                    (93.0, 29.0, 2.0),
                    (93.0, 101.0, 2.0),
                    (100.0, 110.0, 2.0),
                    (100.0, 120.0, 2.0),
                    (91.0, 126.0, 2.0),
                    (91.0, HIGH, 2.0),
                    (9.0, HIGH, 2.0),
                    (9.0, 126.0, 2.0),
                    (0.0, 120.0, 2.0),
                    (0.0, 110.0, 2.0),
                    (7.0, 101.0, 2.0),
                    (7.0, 29.0, 2.0),
                    (0.0, 23.0, 2.0),
                ];
                of(c(&all), [14.0, 32.0, 72.0, 66.0], 3.0, Extra::Cabinet)
            }
            "floppy" => {
                let top = HIGH - 118.0;
                let all = [(0.0, top, 4.0), (90.0, top, 2.0), (100.0, top + 10.0, 2.0), (100.0, HIGH, 4.0), (0.0, HIGH, 4.0)];
                of(c(&all), [9.0, top + 42.0, 82.0, 72.0], 2.0, Extra::Shutter)
            }
            _ => return None,
        })
    }
}

fn lit(c: Colour, by: u32) -> Colour {
    Colour(WHITE.0 & !255 | by).over(c)
}

fn dim(c: Colour, by: u32) -> Colour {
    Colour(BLACK.0 & !255 | by).over(c)
}

/// An outline further out on every side.
pub(super) fn grown(all: &[Corner], by: f32) -> Vec<Corner> {
    let n = all.len();
    let way = |a: Corner, b: Corner| {
        let (x, y) = (b.0 - a.0, b.1 - a.1);
        let long = x.hypot(y).max(1e-6);
        (x / long, y / long)
    };
    (0..n)
        .map(|i| {
            let (before, at, after) = (all[(i + n - 1) % n], all[i], all[(i + 1) % n]);
            let (a, b) = (way(before, at), way(at, after));
            // Going round clockwise, out is to the left.
            let (p, q) = ((a.1, -a.0), (b.1, -b.0));
            let k = by / (1.0 + p.0 * q.0 + p.1 * q.1).max(0.2);
            let out = a.0 * b.1 - a.1 * b.0 >= 0.0;
            Corner(at.0 + (p.0 + q.0) * k, at.1 + (p.1 + q.1) * k, if out { at.2 + by } else { (at.2 - by).max(0.0) })
        })
        .collect()
}

/// An outline as a path, larger by `k` and then moved.
fn path(all: &[Corner], k: f32, (dx, dy): (f32, f32)) -> String {
    let n = all.len();
    let mut out = String::with_capacity(n * 40);
    for i in 0..n {
        let (before, at, after) = (all[(i + n - 1) % n], all[i], all[(i + 1) % n]);
        let to = |b: Corner| {
            let (x, y) = (b.0 - at.0, b.1 - at.1);
            let long = x.hypot(y).max(1e-6);
            (x / long, y / long, long)
        };
        let (a, b) = (to(before), to(after));
        let mut put = |c: char, x: f32, y: f32| {
            let _ = write!(out, "{c}{:.2} {:.2}", x * k + dx, y * k + dy);
        };
        let first = if i == 0 { 'M' } else { 'L' };
        // How far the way turns here, and from where on it is round.
        let turn = std::f32::consts::PI - (a.0 * b.0 + a.1 * b.1).clamp(-1.0, 1.0).acos();
        let half = (turn / 2.0).tan();
        let from = (at.2 * half).min(a.2 / 2.0).min(b.2 / 2.0);
        if from < 0.01 || half < 0.01 {
            put(first, at.0, at.1);
            continue;
        }
        let bend = from - 4.0 / 3.0 * (turn / 4.0).tan() * (from / half);
        put(first, at.0 + a.0 * from, at.1 + a.1 * from);
        put('C', at.0 + a.0 * bend, at.1 + a.1 * bend);
        put(' ', at.0 + b.0 * bend, at.1 + b.1 * bend);
        put(' ', at.0 + b.0 * from, at.1 + b.1 * from);
    }
    out.push('Z');
    out
}

/// Boxes with round ends as one path: the ribs of a grip, the contacts of a card.
fn bars(all: impl Iterator<Item = [f32; 4]>, k: f32) -> String {
    all.map(|[x, y, w, h]| {
        let r = w.min(h) / 2.0;
        path(&[Corner(x, y, r), Corner(x + w, y, r), Corner(x + w, y + h, r), Corner(x, y + h, r)], k, (0.0, 0.0))
    })
    .collect()
}

fn circle(x: f32, y: f32, r: f32, k: f32) -> String {
    bars(std::iter::once([x - r, y - r, 2.0 * r, 2.0 * r]), k)
}

/// The name of the form a card's cover is drawn in, when it is one of ours.
pub(super) fn form_of(p: &Props) -> Option<&str> {
    Some(p.text("form")).filter(|f| crate::cards::FORMS.contains(f))
}

impl<'d> Pen<'_, 'd> {
    /// Draws something that isn't mirrored for a language read from the right, in `r`.
    pub(super) fn steady<T>(&mut self, r: Rect, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.steady.replace(r);
        let out = draw(self);
        self.steady = before;
        out
    }

    fn shape(&mut self, r: Rect, path: String, fill: Colour) {
        self.put(r, When::Always, Paint::Shape { path, fill, to: None, down: false, line: Colour::default(), thick: 0.0 });
    }

    /// A cover in its form, in a box of a case's shape. Answers where the picture is.
    pub(super) fn in_form(&mut self, p: &'d Props, r: Rect) -> Option<Rect> {
        let form = Form::named(form_of(p)?)?;
        let own = Colour::parse(p.text("formColour")).unwrap_or_else(|| self.role("surface"));
        let k = r.w / 100.0;
        let [x, y, w, h] = form.label.map(|v| v * k);
        let label = Rect::new(r.x + x, r.y + y, w, h);
        self.steady(r, |pen| {
            if form.extra == Extra::Disc {
                // Behind the case.
                pen.shape(r, circle(72.0, HIGH / 2.0, 28.0, k), Colour(0x9aa5_b8ff));
                pen.shape(r, circle(72.0, HIGH / 2.0, 27.2, k), Colour(0xe6eb_f4ff));
            }
            // On a page nearly of its own colour a form has a lighter line around it.
            let near = own.contrast(pen.theme.colour("bg")) < 1.6;
            let line = if near { Colour(pen.role("secondaryText").0 & !255 | 150) } else { dim(own, 90) };
            let body = match form.extra {
                Extra::Disc => {
                    path(&[Corner(0.0, 0.0, 2.5), Corner(94.0, 0.0, 2.5), Corner(94.0, HIGH, 2.5), Corner(0.0, HIGH, 2.5)], k, (0.0, 0.0))
                }
                _ => path(&form.outline, k, (0.0, 0.0)),
            };
            let body = Paint::Shape { path: body, fill: lit(own, 52), to: Some(dim(own, 48)), down: false, line, thick: 1.0 };
            pen.put(r, When::Always, body);
            pen.under(form.extra, own, r, k);
            // The picture lies a little deep in the form.
            if !matches!(form.extra, Extra::Disc | Extra::Side) {
                pen.fill(label.inset(-0.9 * k), dim(own, 110), (form.round + 0.9) * k);
            }
            let pictured = pen.picture(p, "image", label, form.round * k, true);
            if !pictured {
                pen.label(text_of(p, "title"), own, label, form.round * k);
            }
            pen.over(form.extra, own, r, k);
            // A cabinet has its name on its sign, or on its screen when that shows no picture.
            if form.extra == Extra::Cabinet && pictured {
                pen.sign(text_of(p, "title"), Rect::new(r.x + 7.0 * k, r.y + 6.0 * k, 86.0 * k, 14.0 * k));
            } else if form.extra == Extra::Cabinet {
                pen.shape(r, bars([25.0, 40.0, 55.0, 70.0].into_iter().map(|x| [x, 11.2, 5.0, 3.6]), k), dim(own, 60));
            }
        });
        Some(label)
    }

    /// What a form has under its picture.
    fn under(&mut self, extra: Extra, own: Colour, r: Rect, k: f32) {
        let dark = dim(own, 84);
        match extra {
            Extra::Ribs([x, y, w, h]) => {
                let count = (w / 4.6) as usize;
                self.shape(r, bars((0..=count).map(|i| [x + i as f32 * (w - 2.0) / count as f32, y, 2.0, h]), k), dark);
            }
            Extra::Shoulders => {
                let rows = (0..12).flat_map(|i| [[3.0, 12.0 + 6.4 * i as f32, 7.5, 2.4], [89.5, 12.0 + 6.4 * i as f32, 7.5, 2.4]]);
                self.shape(r, bars(rows, k), dark);
            }
            Extra::Contacts => {
                self.shape(r, bars((0..9).map(|i| [8.0 + i as f32 * 9.6, 127.5, 7.0, 10.5]), k), Colour(0xe8c4_66ff));
                // Which way it goes in.
                self.shape(r, path(&[Corner(9.0, 16.0, 1.0), Corner(16.0, 7.0, 1.0), Corner(23.0, 16.0, 1.0)], k, (0.0, 0.0)), dark);
            }
            Extra::Side => {
                let side = [Corner(89.0, 7.0, 0.0), Corner(100.0, 0.0, 0.0), Corner(100.0, HIGH - 7.0, 0.0), Corner(89.0, HIGH, 0.0)];
                let top = [Corner(0.0, 7.0, 0.0), Corner(11.0, 0.0, 0.0), Corner(100.0, 0.0, 0.0), Corner(89.0, 7.0, 0.0)];
                self.shape(r, path(&side, k, (0.0, 0.0)), dim(own, 120));
                self.shape(r, path(&top, k, (0.0, 0.0)), lit(own, 100));
            }
            Extra::Cabinet => {
                self.fill(Rect::new(r.x + 10.0 * k, r.y + 28.5 * k, 80.0 * k, 73.0 * k), Colour(0x1214_1cff), 3.0 * k);
            }
            _ => {}
        }
    }

    /// What a form has beside its picture, or over it.
    fn over(&mut self, extra: Extra, own: Colour, r: Rect, k: f32) {
        let dark = dim(own, 120);
        match extra {
            // The spine ends in a line of shade.
            Extra::Disc => {
                self.fill(Rect::new(r.x + 8.7 * k, r.y, 0.9 * k, r.h), Colour(0x0000_0050), 0.0);
            }
            Extra::Reels => {
                self.shape(r, bars(std::iter::once([19.0, 94.0, 62.0, 24.0]), k), dark);
                self.shape(r, circle(34.0, 106.0, 8.6, k) + &circle(66.0, 106.0, 8.6, k), Colour(0xe9ec_f3ff));
                self.shape(r, circle(34.0, 106.0, 4.2, k) + &circle(66.0, 106.0, 4.2, k), dark);
                let foot = [Corner(27.0, 126.0, 1.5), Corner(73.0, 126.0, 1.5), Corner(79.0, HIGH, 0.0), Corner(21.0, HIGH, 0.0)];
                self.shape(r, path(&foot, k, (0.0, 0.0)), dim(own, 84));
            }
            Extra::Cabinet => {
                // The lit sign, the stick and the buttons, and the door.
                let (from, to) = (lit(own, 225), lit(own, 175));
                let lamp =
                    path(&[Corner(5.0, 4.5, 2.0), Corner(95.0, 4.5, 2.0), Corner(95.0, 21.5, 2.0), Corner(5.0, 21.5, 2.0)], k, (0.0, 0.0));
                self.put(
                    r,
                    When::Always,
                    Paint::Shape { path: lamp, fill: from, to: Some(to), down: true, line: Colour::default(), thick: 0.0 },
                );
                self.shape(r, circle(26.0, 109.5, 4.2, k), Colour(0x1214_1cff));
                self.shape(r, circle(26.0, 108.0, 3.0, k), Colour(0xf2f4_faff));
                self.shape(
                    r,
                    circle(58.0, 111.5, 3.2, k) + &circle(68.0, 109.5, 3.2, k) + &circle(78.0, 111.5, 3.2, k),
                    Colour(0xf2f4_faff),
                );
                self.fill(Rect::new(r.x + 38.0 * k, r.y + 129.5 * k, 24.0 * k, 9.5 * k), dark, 1.5 * k);
            }
            Extra::Shutter => {
                let top = HIGH - 118.0;
                let metal = [Corner(22.0, top, 0.0), Corner(76.0, top, 0.0), Corner(76.0, top + 34.0, 2.0), Corner(22.0, top + 34.0, 2.0)];
                let metal = path(&metal, k, (0.0, 0.0));
                let (from, to) = (Colour(0xeef1_f7ff), Colour(0xb9c1_cfff));
                self.put(
                    r,
                    When::Always,
                    Paint::Shape { path: metal, fill: from, to: Some(to), down: false, line: Colour::default(), thick: 0.0 },
                );
                self.fill(Rect::new(r.x + 58.0 * k, r.y + (top + 5.0) * k, 11.0 * k, 24.0 * k), dark, 1.5 * k);
            }
            _ => {}
        }
    }

    /// A name on a lit sign: on one line, as large as fits.
    fn sign(&mut self, name: Cow<'d, str>, r: Rect) {
        let mut style = self.drawn_letters(r.h * 0.92);
        while style.size > r.h * 0.42 && self.measure.measure(&name, &style, f32::INFINITY, 1).width > r.w {
            style = self.drawn_letters(style.size * 0.92);
        }
        let at = Rect::new(r.x, r.y + (r.h - style.line) / 2.0, r.w, style.line);
        self.put(at, When::Always, Paint::Text { text: name, style, colour: Colour(0x1214_1cff), lines: 1, align: Align::Centre });
    }

    /// A name on one line under a game: set as much smaller as it takes to be whole, down to `least`. Answers how high the
    /// line is, which is the same for every size.
    pub(super) fn name(&mut self, name: Cow<'d, str>, role: &str, least: f32, r: Rect, align: Align) -> f32 {
        if name.is_empty() {
            return 0.0;
        }
        let own = self.style(role);
        let mut style = own;
        while self.measure.measure(&name, &style, f32::INFINITY, 1).width > r.w {
            if style.size - 1.0 < least {
                // It ends in an ellipsis either way.
                style = own;
                break;
            }
            style = self.style_at(role, style.size - 1.0);
        }
        self.styled(name, style, "text", Rect { y: r.y + (own.line - style.line) / 2.0, ..r }, 1, align);
        own.line
    }

    /// The letters on a picture: they go by its size, and the title under it is what grows with the person's.
    fn drawn_letters(&self, size: f32) -> TextStyle {
        TextStyle { size, line: (size * 1.15).round(), family: Family::Display, weight: 800, ..self.style("title") }
    }

    /// The label of a game that has no picture: its name, on a drawing of a few shapes in the form's colour. Which of
    /// three it has goes by its name, so a row of them isn't all alike and each stays as it is.
    pub(super) fn label(&mut self, name: Cow<'d, str>, own: Colour, r: Rect, corner: f32) {
        // Dark enough for white letters.
        let ground = [0u32, 40, 80, 110, 140, 170, 200].into_iter().map(|by| dim(own, by)).find(|c| WHITE.contrast(*c) >= 5.5);
        let ground = ground.unwrap_or(Colour(0x1c21_30ff));
        let low = dim(ground, 120);
        let whole = |r: Rect, corner: f32| {
            path(&[Corner(0.0, 0.0, corner), Corner(r.w, 0.0, corner), Corner(r.w, r.h, corner), Corner(0.0, r.h, corner)], 1.0, (0.0, 0.0))
        };
        self.put(
            r,
            When::Always,
            Paint::Shape { path: whole(r, corner), fill: ground, to: Some(low), down: true, line: Colour::default(), thick: 0.0 },
        );
        let art = Colour(lit(own, 90).0 & !255 | 110);
        let (w, h) = (r.w, r.h);
        let mut out = String::new();
        match name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 3 {
            // A sun going down over water.
            0 => {
                let (x, y, s) = (w * 0.64, h * 0.32, w.min(h) * 0.25);
                for i in 0..6 {
                    let (a, b) = (-1.0 + i as f32 / 3.0, -1.0 + (i as f32 + 0.9 - i as f32 * 0.09) / 3.0);
                    let side = |v: f32| (1.0 - v * v).max(0.0).sqrt() * s;
                    let steps = [a, a + (b - a) / 3.0, a + (b - a) / 1.5, b];
                    let right = steps.iter().map(|v| Corner(x + side(*v), y + v * s, 0.0));
                    let left = steps.iter().rev().map(|v| Corner(x - side(*v), y + v * s, 0.0));
                    out += &path(&right.chain(left).collect::<Vec<_>>(), 1.0, (0.0, 0.0));
                }
            }
            // Hills one behind the other.
            1 => {
                for (x, top, wide) in [(0.28, 0.2, 0.36), (0.72, 0.1, 0.42)] {
                    let foot = h * 0.56;
                    let hill =
                        [Corner(w * (x + wide), foot, 0.0), Corner((w * (x - wide)).max(0.0), foot, 0.0), Corner(w * x, h * top, w * 0.03)];
                    let hill = hill.map(|c| Corner(c.0.min(w), c.1, c.2));
                    out += &path(&hill, 1.0, (0.0, 0.0));
                }
            }
            // Blocks stacked as steps.
            _ => {
                let s = (w / 6.0).min(h / 7.0);
                let x = w - 5.0 * s;
                let at = [(3, 0), (2, 1), (3, 1), (4, 1), (1, 2), (4, 2), (0, 3), (1, 3), (3, 3)];
                let block = |(a, b): (i32, i32)| [x + a as f32 * s, s * (b as f32 + 0.8), s * 0.88, s * 0.88];
                for [x, y, w, h] in at.map(block) {
                    let r = s * 0.12;
                    out += &path(&[Corner(x, y, r), Corner(x + w, y, r), Corner(x + w, y + h, r), Corner(x, y + h, r)], 1.0, (0.0, 0.0));
                }
            }
        }
        self.shape(r, out, art);
        if name.is_empty() {
            return;
        }
        let pad = w * 0.07;
        let words = Rect::new(r.x + pad, 0.0, w - 2.0 * pad, 0.0);
        let room = h * 0.52;
        let mut style = self.drawn_letters(w * 0.155);
        while style.size > w * 0.085 {
            let widest = name.split_whitespace().map(|x| self.measure.measure(x, &style, f32::INFINITY, 1).width).fold(0.0, f32::max);
            if widest <= words.w && self.measure.measure(&name, &style, words.w, 9).lines as f32 * style.line <= room {
                break;
            }
            style = self.drawn_letters(style.size * 0.92);
        }
        let name = self.ended(name, &style, words.w);
        let most = ((room / style.line) as u32).max(1);
        let high = self.measure.measure(&name, &style, words.w, most).lines.max(1) as f32 * style.line;
        let at = Rect { y: r.bottom() - pad - high, h: high, ..words };
        self.put(at, When::Always, Paint::Text { text: name, style, colour: WHITE, lines: most, align: Align::Start });
    }

    /// A screen at rest: rings in a colour going out from a play mark in its middle, cut at its edges.
    pub(super) fn resting(&mut self, own: Colour, r: Rect, corner: f32) {
        let (from, to) = (dim(own, 130), dim(own, 205));
        let ground = [Corner(0.0, 0.0, corner), Corner(r.w, 0.0, corner), Corner(r.w, r.h, corner), Corner(0.0, r.h, corner)];
        let ground = Paint::Shape {
            path: path(&ground, 1.0, (0.0, 0.0)),
            fill: from,
            to: Some(to),
            down: true,
            line: Colour::default(),
            thick: 0.0,
        };
        self.put(r, When::Always, ground);
        let (x, y) = (r.w / 2.0, r.h / 2.0);
        for (part, alpha) in [(0.46, 26), (0.34, 34), (0.22, 230)] {
            let ink = Colour(lit(own, 70).0 & !255 | alpha);
            self.shape(r, circle(x, y, r.h * part, 1.0), ink);
        }
        let s = r.h * 0.1;
        let play = [Corner(x - s * 0.7, y - s, s * 0.15), Corner(x + s, y, s * 0.15), Corner(x - s * 0.7, y + s, s * 0.15)];
        self.shape(r, path(&play, 1.0, (0.0, 0.0)), dim(own, 215));
    }

    /// The outline of a card's form in its box, `by` points further out, as a path from the corner of a box that
    /// is larger by `around` on each side. A picture without a form has none.
    fn outline_of(&self, p: &Props, r: Rect, by: f32, around: f32) -> Option<String> {
        let k = r.w / 100.0;
        let all: Vec<_> = Form::named(form_of(p)?)?.outline.iter().map(|c| Corner(c.0 * k, c.1 * k, c.2 * k)).collect();
        Some(path(&grown(&all, by), 1.0, (around, around)))
    }

    /// The shade that lies over a cover turned aside.
    pub(super) fn shade(&mut self, p: &Props, r: Rect, corner: f32) {
        let fill = Colour(0x0000_004c);
        match self.outline_of(p, r, 0.5, 1.0) {
            Some(path) => self.shape(r.inset(-1.0), path, fill),
            None => self.fill(r, fill, corner),
        }
    }

    /// The stop of a cover in its form, with the ring round the outline as a whole. `seen` is what of it can be
    /// pressed, `whole` where it is drawn.
    pub(super) fn formed_stop(&mut self, p: &Props, seen: Rect, whole: Rect, corner: f32, action: Option<Cow<'d, Action>>) {
        if !self.drawing() {
            return;
        }
        let (thick, off) = self.theme.focus_ring(self.tv(), self.window);
        let (out, line) = (thick + off, self.role("focus"));
        let ring = match self.outline_of(p, whole, off + thick / 2.0, out) {
            Some(path) => Paint::Shape { path, fill: Colour::default(), to: None, down: false, line, thick },
            None => Paint::Box { fill: Colour::default(), line, thick, corner: corner + out },
        };
        self.put(whole.inset(-out), When::Focused, ring);
        let (rect, scroller, n, part) = (self.turned(seen), self.scroller, self.node, self.part);
        if let Some(out) = &mut self.out {
            out.stops.push(Stop { node: &n.id, part, rect, scroller, focus: n.focus.as_ref(), action });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_keeps_its_picture_inside_its_outline() {
        for name in crate::cards::FORMS {
            let f = Form::named(name).unwrap_or_else(|| panic!("{name} is drawn"));
            let (mut right, mut foot) = (0.0f32, 0.0f32);
            for Corner(x, y, _) in &f.outline {
                assert!(*x >= 0.0 && *x <= 100.0 && *y >= 0.0 && *y <= HIGH + 0.01, "{name} stays in its box");
                (right, foot) = (right.max(*x), foot.max(*y));
            }
            let [x, y, w, h] = f.label;
            assert!(x >= 0.0 && y >= 0.0 && x + w <= right && y + h <= foot + 0.01, "{name}");
            assert!(w * h > 100.0 * HIGH * 0.3, "{name}: the picture is what is seen first");
        }
        assert!(Form::named("spaceship").is_none());
    }

    #[test]
    fn a_ring_is_as_far_from_the_outline_all_the_way_round() {
        let square = [Corner(0.0, 0.0, 0.0), Corner(10.0, 0.0, 2.0), Corner(10.0, 10.0, 0.0), Corner(0.0, 10.0, 0.0)];
        let out = grown(&square, 3.0);
        assert_eq!((out[0], out[1]), (Corner(-3.0, -3.0, 3.0), Corner(13.0, -3.0, 5.0)));
        // In a notch it goes in, not out.
        let notched = Form::named("cartridge-notched").unwrap().outline;
        let out = grown(&notched, 1.0);
        assert!((out[2].0 - 89.0).abs() < 0.01 && (out[2].1 - 6.0).abs() < 0.01, "{:?}", out[2]);
    }
}
