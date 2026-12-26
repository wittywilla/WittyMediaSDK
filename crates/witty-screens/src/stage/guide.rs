// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws a guide: a `TimeGrid`, in the look its page or its source chose for the person. Everything about the
//! look comes from [`tv_theme`]'s values.

use super::{Pen, text_of};
use crate::guide::{
    Badge, Clock, ClockStyle, Edges, FocusStyle, GuideParts, GuideShape, GuideTones, PREVIEW_BAR, ProgressStyle, Side, TvTheme,
    guide_preview_width, legible, mix, readable_on, tv_theme, tv_thumb,
};
use crate::live::ARRIVED;
use crate::normalise::{objects, slot_label};
use crate::scene::{Align, Colour, Family, Live, Paint, Piece, Rect, TextStyle, When};
use crate::words;
use crate::{Action, Node, Props, PropsExt};
use serde_json::Value;
use std::borrow::Cow;

/// The colours the channels' numbers stand on in a look that gives them blocks: a teletext screen's.
const NUMBERS: [Colour; 4] = [Colour(0x00ff_ffff), Colour(0xffff_00ff), Colour(0x00ff_00ff), Colour(0xff00_ffff)];
/// The most room between what is above a guide and its times.
const CLOSE: f32 = 8.0;
/// How wide the words, the clock and the preview are together on a very wide screen.
const GROUP: f32 = 1720.0;
/// How wide a guide with its preview beside it is.
const SPLIT: f32 = 2400.0;

/// The look a guide is drawn in, worked out once for each drawing.
struct Drawn {
    shape: GuideShape,
    tones: GuideTones,
    parts: GuideParts,
    keys: [(Colour, Colour); 3],
    family: Family,
    numbers: Family,
    corner: f32,
    column: f32,
    row: f32,
    /// A cell is its title and nothing under it.
    one_line: bool,
    /// How high its buttons are.
    hand: f32,
    /// A ring's thickness on this screen.
    ring: f32,
    /// Its colours are its own, not the app theme's.
    own: bool,
    /// It is what the page is for: it has the page's width, and the menu says its name.
    leads: bool,
    /// The screen is twice as wide as it is high, and more.
    wide: bool,
    /// The window is as low as a phone's on its side.
    low: bool,
    /// Where now is along the page, while the times in view have it.
    now: Option<f32>,
    /// How thick the line of what has gone by is.
    gone: f32,
    /// Where the ground above the times starts, from the left and the top, and how wide it is, when it goes to
    /// the page's edges.
    bleed: Option<Rect>,
    /// How wide the channels' numbers are: as wide as the longest, so that what follows them stands in a line.
    digits: f32,
}

/// Where the parts above a guide's times are.
struct Top {
    /// All of it, down to the times.
    area: Rect,
    pic: Rect,
    clock: Option<Rect>,
    words: Rect,
    /// The preview's buttons are over the picture.
    over: bool,
    /// The words stand beside the picture.
    beside: bool,
    /// The sets of channels stand under the words.
    sets: bool,
    /// The grid itself.
    grid: Rect,
}

impl Top {
    /// The grid stands beside it, not under it.
    fn beside_grid(&self) -> bool {
        self.grid.y == self.area.y
    }

    /// All of it this much lower.
    fn down(self, by: f32) -> Self {
        let low = |r: Rect| Rect { y: r.y + by, ..r };
        Self { area: low(self.area), pic: low(self.pic), clock: self.clock.map(low), words: low(self.words), grid: low(self.grid), ..self }
    }
}

/// Where the day in view is said.
#[derive(Clone, Copy, PartialEq)]
enum Day {
    Clock,
    Ruler,
    Words,
    Above,
}

/// One of a guide's own buttons.
struct Tool<'d> {
    part: &'d str,
    words: Cow<'d, str>,
    spoken: Cow<'d, str>,
    action: Option<Action>,
    /// The colour of its key.
    key: Option<usize>,
    chosen: bool,
    /// It is an arrow, not a word.
    arrow: bool,
}

/// How a text of a guide is set.
#[derive(Clone, Copy)]
struct Set {
    role: &'static str,
    family: Family,
    weight: Option<u16>,
    size: Option<f32>,
    colour: Colour,
    align: Align,
    when: When,
}

impl Set {
    fn new(role: &'static str, family: Family, colour: Colour) -> Self {
        Self { role, family, weight: None, size: None, colour, align: Align::Start, when: When::Always }
    }

    fn weight(self, weight: u16) -> Self {
        Self { weight: Some(weight), ..self }
    }

    fn sized(self, size: f32) -> Self {
        Self { size: Some(size), ..self }
    }

    fn centred(self) -> Self {
        Self { align: Align::Centre, ..self }
    }

    fn focused(self, colour: Colour) -> Self {
        Self { colour, when: When::Focused, ..self }
    }
}

/// The time `seconds` after a time of day as the page writes it ("19:30", "7:30 PM"), in the same way.
fn clock_at(label: &str, seconds: i64) -> Option<String> {
    let (clock, half) = label.split_once(' ').map_or((label, ""), |(c, h)| (c, h));
    let (h, m) = clock.split_once(':')?;
    let digits = |s: &str| s.parse::<i64>().ok();
    let twelve = matches!(half, "AM" | "PM");
    if !half.is_empty() && !twelve {
        return None;
    }
    let hours = if twelve { digits(h)? % 12 + if half == "PM" { 12 } else { 0 } } else { digits(h)? };
    let at = (hours * 60 + digits(m)? + seconds.div_euclid(60)).rem_euclid(24 * 60);
    let (h, m) = (at / 60, at % 60);
    Some(if twelve {
        format!("{}:{m:02} {}", if h % 12 == 0 { 12 } else { h % 12 }, if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{m:02}")
    })
}

/// The bars of a receiver's figure that are lit: top, upper right, lower right, foot, lower left, upper left, middle.
fn lit(figure: char) -> Option<[bool; 7]> {
    let on = match figure {
        '0' => "abcdef",
        '1' => "bc",
        '2' => "abged",
        '3' => "abgcd",
        '4' => "fgbc",
        '5' => "afgcd",
        '6' => "afgedc",
        '7' => "abc",
        '8' => "abcdefg",
        '9' => "abcdfg",
        _ => return None,
    };
    Some(std::array::from_fn(|i| on.contains(char::from(b'a' + i as u8))))
}

/// A figure in three by five blocks, a row to a number.
fn blocks(figure: char) -> Option<[u8; 5]> {
    Some(match figure {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 2, 2],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        _ => return None,
    })
}

/// The outline of what has focus.
fn is_ring(p: &Piece<'_>) -> bool {
    p.when == When::Focused && matches!(p.paint, Paint::Box { fill, .. } if fill == Colour::default())
}

/// How much of the line of times its rule takes.
fn shape_rule(d: &Drawn) -> f32 {
    if d.shape.rule > 1.0 { d.shape.rule } else { 0.0 }
}

static NO_LOOK: std::sync::LazyLock<Props> = std::sync::LazyLock::new(Props::new);

impl<'d> Pen<'_, 'd> {
    fn set_style(&self, s: &Set) -> TextStyle {
        let own = match s.size {
            Some(size) => TextStyle { size, line: (size * 1.1).round(), ..self.style(s.role) },
            None => self.style(s.role),
        };
        let weight = s.weight.map_or(own.weight, |w| w.saturating_add(if self.window.bold_text { 200 } else { 0 }).min(900));
        TextStyle { family: s.family, weight, ..own }
    }

    /// Draws a text of a guide on up to `lines` lines, and answers how tall it is.
    fn set(&mut self, text: Cow<'d, str>, s: Set, r: Rect, lines: u32) -> f32 {
        if text.is_empty() || r.w <= 0.0 {
            return 0.0;
        }
        let style = self.set_style(&s);
        // A narrow cell shows as many letters as it holds, not whole words alone.
        let text = if lines == 1 && r.w < style.size * 9.0 { self.cut(text, &style, r.w) } else { text };
        let count = if lines == 1 { 1 } else { self.measure.measure(&text, &style, r.w, lines).lines };
        let h = style.line * count as f32;
        self.put(Rect { h, ..r }, s.when, Paint::Text { text, style, colour: s.colour, lines, align: s.align });
        h
    }

    /// A text of one line with as many of its letters as fit, ending in an ellipsis when some don't.
    fn cut(&mut self, text: Cow<'d, str>, style: &TextStyle, w: f32) -> Cow<'d, str> {
        let mut wide = |said: &str| self.measure.measure(said, style, f32::INFINITY, 1).width;
        if wide(&text) <= w {
            return text;
        }
        let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).skip(1).collect();
        let fits = cuts.partition_point(|cut| wide(&format!("{}…", text[..*cut].trim_end())) <= w);
        let kept = fits.checked_sub(1).map_or("", |last| text[..cuts[last]].trim_end());
        if kept.is_empty() { Cow::Borrowed("") } else { Cow::Owned(format!("{kept}…")) }
    }

    fn set_wide(&mut self, text: &str, s: &Set) -> f32 {
        let style = self.set_style(s);
        self.measure.measure(text, &style, f32::INFINITY, 1).width.ceil()
    }

    /// Whether the page is a guide's: it is the first thing on it.
    pub(super) fn guide_leads(&self) -> bool {
        crate::guide::leading_guide(self.doc).is_some()
    }

    fn drawn(&self, n: &'d Node, r: Rect) -> Drawn {
        let look = n.props.object("look").unwrap_or(&NO_LOOK);
        let TvTheme { shape, mut tones, parts, panel, density, .. } = tv_theme(look, &self.theme);
        let low = !self.compact() && self.window.height < 500.0;
        let device = if self.tv() {
            2
        } else if self.compact() || low {
            0
        } else {
            1
        };
        let small = self.style("caption").line;
        // Never too low for a title in the size of text the person reads, nor for a finger.
        let least = (self.style("body").line + 2.0 * self.space("xs")).max(if self.touch() { 44.0 } else { 0.0 });
        if self.window.high_contrast {
            (tones.soft, tones.cell_soft, tones.live_soft) = (tones.text, tones.cell_text, tones.live_text);
        }
        let key = |i: usize| (panel.keys[i], panel.key_text[i]);
        let hand = if self.tv() {
            small + 18.0
        } else if self.touch() {
            44.0
        } else {
            32.0
        };
        Drawn {
            shape,
            tones,
            parts,
            keys: [key(0), key(1), key(2)],
            family: shape.family,
            numbers: shape.numbers,
            // A slot's corner is smaller than a card's.
            corner: match shape.corner {
                "" => 0.0,
                "slot" => (self.theme.corner("card") * 0.6).round().min(8.0),
                of => self.theme.corner(of),
            },
            // On its side a phone shows logos and numbers, as it does upright.
            column: if low {
                if parts.logos { 84.0 } else { 120.0 }
            } else {
                (shape.column[device] * self.window.text_scale.clamp(1.0, 1.5)).min(r.w * 0.4)
            },
            one_line: density == "compact",
            row: shape.rows[device].max(least).max(self.window.min_target),
            hand: hand.max(small + 12.0).max(self.window.min_target),
            ring: shape.focus_width * if self.tv() { 1.5 } else { 1.0 } + if self.window.high_contrast { 1.0 } else { 0.0 },
            own: tones.background != self.theme.colour("bg"),
            leads: self.guide_leads(),
            wide: self.window.height >= 600.0 && self.window.width >= 2.2 * self.window.height,
            low,
            now: None,
            bleed: None,
            digits: 0.0,
            gone: match shape.progress {
                ProgressStyle::Bar => 3.0,
                ProgressStyle::Line => 2.0,
                ProgressStyle::Blocks => 4.0,
            } + if self.tv() { 1.0 } else { 0.0 },
        }
    }

    /// The page's whole width, which a guide that leads it has: more of the day fits.
    fn guide_room(&self, r: Rect) -> Rect {
        let [_, right, _, left] = self.insets();
        let margin = r.x - left;
        Rect { w: (self.window.width - left - right - 2.0 * margin).max(r.w), ..r }
    }

    /// A schedule: times along the top, then a row per channel, its name in a column of its own
    /// and its slots placed by when they start and end, and a line at now across them all.
    pub(super) fn time_grid(&mut self, n: &'d Node, r: Rect) -> f32 {
        let p = &n.props;
        let gone = (self.view.elapsed - p.int(ARRIVED, 0)).max(0);
        let (start, end, now) = (p.int("start", 0), p.int("end", 0), p.int("now", 0) + gone);
        if end <= start {
            return 0.0;
        }
        let r = if self.guide_leads() { self.guide_room(r) } else { r };
        let mut d = self.drawn(n, r);
        let t = d.tones;
        let first = objects(p, "ticks").next();
        let time = first.and_then(|k| clock_at(k.text("label"), now - k.int("at", 0)));
        let top = self.guide_plan(n, &d, r, time.as_deref());
        let (pad, line, rows) = (self.space("s").min(12.0), self.style("caption").line, n.children.len());
        // The day is under the clock when there is one, else at the end of the times, else above it all.
        let per_second = |grid: Rect| (grid.w - d.column).max(1.0) / (end - start) as f32;
        let grid = top.as_ref().map_or(r, |t| t.grid);
        let day = match &top {
            _ if p.text("day").is_empty() => Day::Clock,
            Some(Top { clock: Some(_), .. }) => Day::Clock,
            _ => {
                let s = Set::new("caption", d.family, t.soft);
                let last = objects(p, "ticks").last();
                let taken = last.map_or(0.0, |k| (k.int("at", 0) - start) as f32 * per_second(grid) + self.set_wide(k.text("label"), &s));
                let room = grid.w - d.column - taken - 5.0 * pad;
                let fits = room >= self.set_wide(&self.cased(&d, text_of(p, "day")), &s);
                if fits {
                    Day::Ruler
                } else if top.is_some() && !self.compact() {
                    Day::Words
                } else {
                    Day::Above
                }
            }
        };
        // The day is known from the times themselves while now is in view on a screen with little room.
        let day = if day == Day::Above && self.compact() && (start..end).contains(&now) { Day::Clock } else { day };
        let sets = top.as_ref().is_some_and(|t| t.sets);
        let head = {
            let out = self.out.take();
            let h = self.guide_head(p, &d, r, day, sets);
            self.out = out;
            h
        };
        let top = top.map(|t| t.down(head));
        let grid = top.as_ref().map_or(Rect { y: r.y + head, ..r }, |t| t.grid);
        let mut header =
            (line + 2.0 * pad).max(if p.contains_key("shift") { d.hand + 4.0 } else { 0.0 }).max(self.least_with(2.0)) + shape_rule(&d);
        // On a television no channel is cut at the foot: the rows share the room there is, and the times have what is over.
        if d.leads && self.tv() {
            let room = self.window.height - self.foot() - grid.y - header;
            // Never lower than the size that was chosen: its lines are made for that.
            let whole = (room / d.row).floor();
            if whole >= 1.0 && whole < rows as f32 {
                d.row = (room / whole).floor();
                header += room - whole * d.row;
            }
            if let Some(out) = self.out.as_mut() {
                out.rows = Some([grid.y + header, d.row]);
            }
        }
        let under = grid.y + header + rows as f32 * d.row;
        let foot = top.as_ref().map_or(under, |t| under.max(t.area.bottom()));
        if self.drawing() {
            // A look with colours of its own brings its own ground, under all of the page it is.
            if d.own {
                let edge = if self.tv() { self.space("m") } else { pad };
                let mut ground = Rect::new(r.x - edge, r.y - edge, r.w + 2.0 * edge, foot - r.y + 2.0 * edge);
                if d.leads && self.tv() {
                    ground = Rect::new(0.0, ground.y, self.window.width, ground.h.max(self.window.height - ground.y));
                } else if d.leads {
                    let [_, right, _, left] = self.insets();
                    ground = Rect::new(left, r.y - self.space("m"), self.window.width - left - right, ground.h + self.space("m"));
                    if self.doc.root.children.iter().filter(|n| n.component != "Dock" && !n.hidden).count() == 1 {
                        ground.h = ground.h.max(self.window.height - ground.y);
                    }
                }
                self.fill(ground, t.background, if d.leads { 0.0 } else { self.theme.corner("card") });
            }
            self.guide_head(p, &d, r, day, sets);
            if let Some(top) = top.as_ref().filter(|t| d.leads && !t.beside_grid()) {
                let [_, right, _, left] = self.insets();
                let (left, right) = if self.tv() { (0.0, 0.0) } else { (left, right) };
                let y = if head > 0.0 { top.area.y } else { top.area.y - self.space("m") };
                d.bleed = Some(Rect::new(left, y, self.window.width - left - right, top.area.bottom() - y));
            }
            if let Some(top) = &top {
                self.guide_top(n, &d, top, time.as_deref(), day);
            } else if let Some(set) = n.props.object("preview")
                && let Some(row) = self.guide_row(n).or(n.children.first())
                && let Some(shown) = row.props.object("preview")
            {
                self.guide_live(row, shown, set, Rect::default(), Rect::default(), true);
            }
        }
        if self.drawing() {
            let longest = n.children.iter().map(|row| row.props.text("number")).max_by_key(|said| said.len()).unwrap_or("");
            let s = Set::new("caption", d.numbers, t.text).weight(d.shape.weight);
            // A phone's narrow column still has room for a whole number.
            d.digits = self.set_wide(longest, &s).min((d.column / 3.0).max(40.0));
        }
        let second = per_second(grid);
        let (column, seen) = (d.column, (start..end).contains(&now));
        let x_of = |at: i64| grid.x + column + (at.clamp(start, end) - start) as f32 * second;
        d.now = seen.then(|| x_of(now));
        if self.drawing() && self.near(grid.y, header) {
            // The time now is a tab standing on the line of times, over its own line through the channels.
            let tab = d.now.filter(|_| d.parts.now_line).zip(time.as_deref()).map(|(x, said)| {
                let s = Set::new("caption", d.numbers, t.accent_text).weight(700).centred();
                let (w, h) = (self.set_wide(said, &s) + 14.0, line + 2.0);
                let from = grid.x + d.column;
                let x = (x - w / 2.0).min(grid.right() - w).max(from);
                (Rect::new(x, grid.y + header - d.shape.rule - h, w, h), Cow::Owned(said.to_owned()), s)
            });
            self.guide_ruler(p, &d, Rect { h: header, ..grid }, &x_of, [start, end, now], day, tab.as_ref().map(|t| t.0));
            if let Some((at, said, s)) = tab {
                let corner = d.corner.min(6.0);
                self.fill(at, t.accent, corner);
                if corner > 0.0 {
                    self.fill(Rect { y: at.y + corner, h: at.h - corner, ..at }, t.accent, 0.0);
                }
                self.set(said, s, Rect { y: at.y + 1.0, h: line, ..at }, 1);
            }
        }
        let current = self.guide_row(n).map(|row| row.id.as_str());
        let mut y = grid.y + header;
        let from = self.out.as_ref().map_or(0, |o| o.pieces.len());
        for (i, row) in n.children.iter().enumerate() {
            if self.drawing() && self.near(y, d.row) {
                let on = current == Some(row.id.as_str());
                self.time_row(row, &d, Rect::new(grid.x, y, grid.w, d.row), &x_of, now, [i, rows], on);
            }
            y += d.row;
        }
        // The ring around a cell lies over the rows it reaches into.
        if let Some(out) = self.out.as_mut() {
            let (rings, rest): (Vec<_>, Vec<_>) = out.pieces.split_off(from).into_iter().partition(is_ring);
            out.pieces.extend(rest);
            out.pieces.extend(rings);
        }
        self.again_in(30);
        self.want(p);
        foot - r.y
    }

    /// What stands over a guide in a line of its own: its title where the page has another, the day in view
    /// where the times have no room for it, and the sets of channels where the words have none.
    fn guide_head(&mut self, p: &'d Props, d: &Drawn, r: Rect, day: Day, placed: bool) -> f32 {
        let (gap, t) = (self.space("s"), d.tones);
        let mut y = r.y;
        let title = p.text("title");
        if !title.is_empty() {
            let line = self.style("heading").line;
            if d.leads {
                // The menu says where one is, and the guide has the room. A screen reader still hears it.
                self.say("heading", "heading 2", title, Rect { h: 1.0, ..r }, None, None);
            } else {
                self.set(Cow::Borrowed(title), Set::new("heading", Family::Display, t.text), r, 1);
                self.say("heading", "heading 2", title, Rect { h: line, ..r }, None, None);
                y += line + gap;
            }
        }
        if day == Day::Above {
            y += self.set(self.cased(d, text_of(p, "day")), Set::new("body", d.family, t.soft), Rect { y, ..r }, 1) + gap;
        }
        if !placed && p.contains_key("sets") {
            y += self.guide_sets(p, d, Rect { y, ..r }, false) + gap;
        }
        y - r.y
    }

    /// The sets of channels to choose from, one after another, on more lines where they need them. With
    /// `measure`: how wide they are on one.
    fn guide_sets(&mut self, p: &'d Props, d: &Drawn, r: Rect, measure: bool) -> f32 {
        let gap = self.space("s").min(12.0);
        let (mut x, mut y) = (r.x, r.y);
        for s in objects(p, "sets") {
            let tool = Tool {
                part: s.text("value"),
                words: self.cased(d, text_of(s, "label")),
                spoken: text_of(s, "label"),
                action: super::action_in(s, "action").map(Cow::into_owned),
                key: None,
                chosen: s.flag("selected", false),
                arrow: false,
            };
            let w = self.tool_wide(d, &tool).min(r.w);
            if !measure {
                if x > r.x && x + w > r.x + r.w {
                    (x, y) = (r.x, y + d.hand + gap);
                }
                self.tool(d, tool, Rect::new(x, y, w, d.hand));
            }
            x += w + gap;
        }
        if measure { (x - r.x - gap).max(0.0) } else { y + d.hand - r.y }
    }

    fn tool_wide(&mut self, d: &Drawn, tool: &Tool<'_>) -> f32 {
        if tool.arrow {
            return d.hand;
        }
        let s = Set::new("caption", d.family, d.tones.text).weight(600);
        (self.set_wide(&tool.words, &s) + 2.0 * (d.hand * 0.32).round()).max(d.hand)
    }

    /// One of the guide's own buttons, in its look.
    fn tool(&mut self, d: &Drawn, tool: Tool<'d>, r: Rect) {
        if !self.drawing() {
            return;
        }
        let t = d.tones;
        let before = std::mem::replace(&mut self.part, tool.part);
        let corner = if d.corner > 0.0 { self.theme.corner("button").min(r.h / 2.0) } else { 0.0 };
        let (fill, ink) = match tool.key {
            Some(i) => d.keys[i],
            None if tool.chosen => (t.accent, t.accent_text),
            None if d.shape.edges != Edges::Outline => (t.second_panel, t.text),
            None => (Colour::default(), t.text),
        };
        if d.shape.edges == Edges::Bevel {
            self.guide_box(d, r, fill, fill, t.line);
        } else {
            let thick = if fill == Colour::default() { 1.0 } else { 0.0 };
            self.put(r, When::Always, Paint::Box { fill, line: t.line, thick, corner });
        }
        self.tints(r, corner);
        let s = if tool.arrow { Set::new("title", Family::Body, ink) } else { Set::new("caption", d.family, ink).weight(600) }.centred();
        let line = self.set_style(&s).line;
        // An arrow's shape stands low in its line.
        let up = if tool.arrow { (line * 0.06).round() } else { 0.0 };
        self.set(tool.words, s, Rect::new(r.x, r.y + (r.h - line) / 2.0 - up, r.w, line), 1);
        self.say(tool.part, "button", &tool.spoken, r, None, None);
        self.part = before;
        if tool.action.is_some() {
            self.guide_stop(d, tool.part, r, corner, tool.action.map(Cow::Owned), true);
        }
    }

    /// Something of a guide that can be selected: with the app's own ring in a look that follows the app's
    /// theme, else with one in the look's highlight. A cell in a look that rings its cells has only that.
    fn guide_stop(&mut self, d: &Drawn, part: &'d str, r: Rect, corner: f32, action: Option<Cow<'d, Action>>, ring: bool) {
        let from = self.out.as_ref().map_or(0, |o| o.pieces.len());
        self.stop(part, r, corner, action);
        let Some(out) = self.out.as_mut() else { return };
        if !ring && d.shape.focus == FocusStyle::Ring {
            let new = out.pieces.split_off(from);
            out.pieces.extend(new.into_iter().filter(|p| !is_ring(p)));
        } else if d.own {
            for p in out.pieces[from..].iter_mut().filter(|p| is_ring(p)) {
                if let Paint::Box { line, corner, .. } = &mut p.paint {
                    *line = d.tones.highlight;
                    *corner = if d.corner > 0.0 { *corner } else { 0.0 };
                }
            }
        }
    }

    /// The one line over the rows: the ways through time over the channels, and the times over their cells.
    #[allow(clippy::too_many_arguments)]
    fn guide_ruler(
        &mut self,
        p: &'d Props,
        d: &Drawn,
        r: Rect,
        x_of: &dyn Fn(i64) -> f32,
        [start, end, now]: [i64; 3],
        day: Day,
        chip: Option<Rect>,
    ) {
        let (shape, t, pad) = (d.shape, d.tones, self.space("s").min(12.0));
        let line = self.style("caption").line;
        let tone = if shape.edges == Edges::Bevel || shape.number_blocks { t.header } else { t.background };
        self.fill(r, tone, 0.0);
        let mut free = r.right();
        // The buttons: all three over the channels where they fit, else one at each end of the line.
        let tools = self.guide_tools(p, d, start, end);
        let mut held = Vec::new();
        if !tools.is_empty() {
            let widths: Vec<f32> = tools.iter().map(|b| self.tool_wide(d, b)).collect();
            let (gap, y) = (4.0, r.y + (r.h - shape_rule(d) - d.hand) / 2.0);
            let all = widths.iter().sum::<f32>() + 2.0 * gap;
            if all + gap <= d.column {
                let mut x = r.x;
                for (b, w) in tools.into_iter().zip(widths) {
                    held.push((b, Rect::new(x, y, w, d.hand)));
                    x += w + gap;
                }
            } else {
                for (i, (b, w)) in tools.into_iter().zip(widths).enumerate().rev() {
                    match i {
                        0 => held.push((b, Rect::new(r.x, y, w.min(d.column - gap), d.hand))),
                        // Now is where one is.
                        1 if (start..end).contains(&now) => {}
                        _ => {
                            free -= w;
                            held.push((b, Rect::new(free, y, w, d.hand)));
                            free -= gap;
                        }
                    }
                }
                held.reverse();
            }
        }
        if day == Day::Ruler {
            let s = Set { align: Align::End, ..Set::new("caption", d.family, t.soft) };
            let said = self.cased(d, text_of(p, "day"));
            let w = self.set_wide(&said, &s);
            self.set(said, s, Rect::new(free - w - pad, r.y + (r.h - shape_rule(d) - line) / 2.0, w, line), 1);
            free -= w + 2.0 * pad;
        }
        let times = Set::new("caption", d.numbers, if shape.accent_words || shape.edges == Edges::Bevel { t.accent } else { t.soft });
        let times = if shape.edges == Edges::Bevel { times.weight(700) } else { times };
        let ticks: Vec<&'d Props> = objects(p, "ticks").collect();
        for (i, tick) in ticks.iter().enumerate() {
            let x = x_of(tick.int("at", 0));
            let next = ticks.get(i + 1).map_or(r.right(), |k| x_of(k.int("at", 0)));
            if shape.edges == Edges::Bevel {
                self.guide_box(d, Rect::new(x, r.y, next - x, r.h - shape.rule), t.header, t.second_panel, t.line);
            } else if shape.rule > 0.0 {
                self.fill(Rect::new(x, r.y + r.h * 0.25, 1.0, r.h * 0.75), t.line, 0.0);
            }
            let said = self.cased(d, text_of(tick, "label"));
            let to = x + pad + self.set_wide(&said, &times);
            // One the time now stands over is left out.
            let under = chip.is_some_and(|c| x + pad < c.right() + 2.0 && to + 2.0 > c.x);
            if to <= next.min(free + 1.0) && !under {
                self.set(said, times, Rect::new(x + pad, r.y + (r.h - shape_rule(d) - line) / 2.0, next - x - pad, line), 1);
            }
        }
        if shape.rule > 0.0 {
            self.fill(Rect::new(r.x, r.bottom() - shape.rule, r.w, shape.rule), t.line, 0.0);
        }
        for (b, at) in held {
            self.tool(d, b, at);
        }
    }

    /// Earlier, now and later.
    fn guide_tools(&self, p: &'d Props, d: &Drawn, start: i64, end: i64) -> Vec<Tool<'d>> {
        let Some(shift) = super::action_in(p, "shift") else { return Vec::new() };
        let turned = self.window.right_to_left;
        let arrows = if turned { ["\u{203a}", "\u{2039}"] } else { ["\u{2039}", "\u{203a}"] };
        let one = |part, word: &str, arrow: Option<&'static str>, at: Value, key| Tool {
            part,
            words: self.cased(d, Cow::Borrowed(arrow.unwrap_or(self.word(word)))),
            spoken: Cow::Borrowed(self.word(word)),
            action: Some(crate::keys::given(shift.clone().into_owned(), "at", at)),
            key,
            chosen: false,
            arrow: arrow.is_some(),
        };
        let key = |i: usize| d.shape.key_colours.then_some(i);
        // Now is filled while it is in view.
        let here = Tool { chosen: d.now.is_some(), ..one("shift.now", "guideNow", None, "now".into(), key(1)) };
        vec![
            one("shift.earlier", "guideEarlier", Some(arrows[0]), (start - (end - start)).into(), key(0)),
            here,
            one("shift.later", "guideLater", Some(arrows[1]), end.into(), key(2)),
        ]
    }

    /// The row the highlight is on, or was last on.
    fn guide_row(&self, n: &'d Node) -> Option<&'d Node> {
        let prefix = format!("{}:", n.id);
        let id = self.view.remembered.values().find(|v| v.starts_with(&prefix))?;
        n.children.iter().find(|c| *id == c.id || id.strip_prefix(c.id.as_str()).is_some_and(|rest| rest.starts_with(':')))
    }

    /// The slot the highlight is on, or was last on.
    fn guide_slot(&self, row: &'d Node) -> Option<&'d Node> {
        row.children.iter().find(|s| self.view.remembered.values().any(|id| *id == s.id))
    }

    /// A channel's logo as the look has it, or one drawn from its name. `ground`: what is behind it.
    fn logo(&mut self, p: &'d Props, d: &Drawn, r: Rect, ground: Colour, drawn: bool) -> bool {
        let look = d.parts.logo_look;
        if let Some(url) = p.object("logo").map(|m| m.text("url")).filter(|u| !u.is_empty()) {
            let (mut at, mut tint) = (r, None);
            if look == "plate" {
                self.fill(r, Colour(0xf4f4_f4ff), self.theme.corner("badge"));
                at = r.inset((r.h * 0.08).round());
            } else if look == "mono" {
                tint = Some(readable_on(ground));
            }
            self.put(
                at,
                When::Always,
                Paint::Picture { url, fill: false, corner: d.corner, before: Colour::default(), tint, whole: false },
            );
            return true;
        }
        if !drawn {
            return false;
        }
        // The name itself when it is short, else the first letters of its words.
        let name = p.text("title");
        let letters: String = if name.chars().count() <= 5 {
            name.to_uppercase()
        } else {
            name.split_whitespace().filter_map(|w| w.chars().find(|c| c.is_alphanumeric())).take(4).flat_map(char::to_uppercase).collect()
        };
        let (plate, ink) = if look == "plate" { (Colour(0xf4f4_f4ff), Colour(0x0000_00ff)) } else { (d.tones.second_panel, d.tones.text) };
        self.fill(r, plate, self.theme.corner("badge"));
        let line = self.style("caption").line;
        let s = Set { align: Align::Centre, ..Set::new("caption", d.family, legible(ink, &[plate], 4.5)).weight(700) };
        self.set(Cow::Owned(letters), s, Rect::new(r.x, r.y + (r.h - line) / 2.0, r.w, line), 1);
        true
    }

    fn cased(&self, d: &Drawn, text: Cow<'d, str>) -> Cow<'d, str> {
        if d.shape.capitals { Cow::Owned(text.to_uppercase()) } else { text }
    }

    /// Where everything above a guide's times is, and the grid under or beside it, with the top of `r` as its
    /// own. The same whatever is highlighted, so moving the highlight never moves the grid. `None`: there is no
    /// preview, or the app plays it in the frame's corner, and the guide has it all.
    fn guide_plan(&mut self, n: &'d Node, d: &Drawn, r: Rect, time: Option<&str>) -> Option<Top> {
        let set = n.props.object("preview").filter(|p| !p.flag("corner", false))?;
        let (shape, narrow, low) = (d.shape, self.compact(), d.low);
        let asked = Some(set.int("width", 0)).filter(|w| *w > 0).map(|w| w as f32);
        // Beside the grid it may be large; over it, it is as low as the rows need. A low window has no room over it.
        let split = !narrow && (low || shape.split && r.w >= 1000.0);
        let shape = GuideShape { split, high: if shape.split && !split { 0.186 } else { shape.high }, ..shape };
        let mut wide = guide_preview_width(&shape, asked, [r.w, self.window.height], narrow);
        let over = set.text("bar") == "over" || narrow;
        let bar = if over { 0.0 } else { PREVIEW_BAR.max(self.window.min_target) };
        let space = self.space(if narrow { "m" } else { "l" }).min(36.0);
        let (title, body, caption) = (self.set_style(&self.guide_title(d)).line, self.style("body").line, self.style("caption").line);
        let sets = d.leads && !narrow && n.props.contains_key("sets");
        let sets_w = if sets { self.guide_sets(&n.props, d, r, true) } else { 0.0 };
        let foot = d.hand + CLOSE;
        if split {
            // On a very wide screen it stands in the middle too.
            let r = if r.w > SPLIT { Rect { x: r.x + (r.w - SPLIT) / 2.0, w: SPLIT, ..r } } else { r };
            wide = match asked {
                _ if low => (r.w * 0.26).round(),
                None => wide.min(1200.0),
                Some(_) => wide,
            };
            let pic_h = (wide * 9.0 / 16.0).round();
            let sets = sets && sets_w <= wide;
            let least = pic_h + bar + CLOSE + body + 2.0 * title + caption + if sets { foot } else { 0.0 };
            // The words have the rest of the window's height.
            let h = least.max((self.window.height - r.y - self.foot() - self.space("m")).min(pic_h + 420.0));
            let x = if shape.left { r.x } else { r.right() - wide };
            let grid_x = if shape.left { r.x + wide + space } else { r.x };
            let pic = Rect::new(x, r.y, wide, pic_h);
            let y = pic.bottom() + bar + CLOSE;
            return Some(Top {
                area: Rect { x, w: wide, h, ..r },
                pic,
                clock: None,
                words: Rect::new(x, y, wide, r.y + h - y),
                over,
                beside: true,
                sets,
                grid: Rect { x: grid_x, w: r.w - wide - space, ..r },
            });
        }
        // On a very wide screen all of it stands together in the middle.
        let g = if d.wide && r.w > GROUP { Rect { x: r.x + (r.w - GROUP) / 2.0, w: GROUP, ..r } } else { r };
        let pic_h = (wide * 9.0 / 16.0).round();
        let beside = g.w - wide - space >= 160.0;
        let clock = time.filter(|_| shape.clock == Clock::Big && beside && !narrow).map(|t| self.clock_wide(n, d, t, pic_h));
        let left_by = |w: &f32| g.w - wide - w - 2.0 * space;
        // The day is on one line where the words beside it keep room enough.
        let clock = clock.map(|[least, whole]| if left_by(&whole) >= 480.0 { whole } else { least }).filter(|w| left_by(w) >= 320.0);
        let block = wide + clock.map_or(0.0, |w| w + space);
        let under = if beside { 0.0 } else { title + body + caption + self.space("s") };
        let words_h = body + title * if narrow { 2.0 } else { 1.0 } + caption;
        let sets = sets && beside && sets_w <= g.w - block - space && pic_h + bar >= words_h + foot;
        let h = (pic_h + bar + under).max(words_h);
        let left = if shape.left || !beside { g.x } else { g.right() - block };
        let (mut pic, mut face) = (Rect::new(left, r.y, wide, pic_h), None);
        if let Some(w) = clock {
            let first = shape.clock_side == Side::Start;
            pic.x = if first { left + w + space } else { left };
            face = Some(Rect::new(if first { left } else { left + wide + space }, r.y, w, pic_h));
        }
        let words = if !beside {
            Rect::new(g.x, r.y + pic_h + bar, g.w, under)
        } else {
            Rect::new(if shape.left { g.x + block + space } else { g.x }, r.y, g.w - block - space, h)
        };
        let area = Rect { h: h + CLOSE, ..r };
        Some(Top { area, pic, clock: face, words, over, beside, sets, grid: Rect { y: area.bottom(), ..r } })
    }

    /// How the highlighted title is set: smaller where there is little room, larger on a very wide screen.
    fn guide_title(&self, d: &Drawn) -> Set {
        let (shape, t) = (d.shape, d.tones);
        let small = self.compact() || d.low;
        let role = if small { "title" } else { shape.title };
        let set = Set::new(role, shape.title_family, if shape.accent_words { t.accent } else { t.text }).weight(shape.title_weight);
        let usual = self.style(role).size;
        let size = if d.wide && !self.tv() { usual.max(44.0 * self.window.text_scale) } else { usual }
            * if small { 1.0 } else { shape.title_scale };
        if size == usual { set } else { set.sized(size.round()) }
    }

    /// What the page's insets and dock cover at the window's foot.
    fn foot(&mut self) -> f32 {
        self.insets()[2] + self.bar_high()
    }

    /// How high a clock's figures are beside a preview this high.
    fn clock_high(&self, d: &Drawn, pic_h: f32) -> f32 {
        let day = 2.0 * self.style("caption").line;
        let most = (pic_h - day - 3.0 * CLOSE).max(24.0);
        match d.shape.clock_style {
            ClockStyle::Type => (pic_h * 0.42).min(most / 1.1),
            ClockStyle::Digits => (pic_h * 0.4).min(most),
            ClockStyle::Blocks => ((pic_h * 0.4).min(most) / 5.0).floor() * 5.0,
        }
        .round()
    }

    /// How wide the clock is, whatever time it says: at least, and with the day under it on one line.
    fn clock_wide(&mut self, n: &'d Node, d: &Drawn, time: &str, pic_h: f32) -> [f32; 2] {
        let high = self.clock_high(d, pic_h);
        let (figures, half) = time.split_once(' ').unwrap_or((time, ""));
        let count = if half.is_empty() { figures.chars().filter(char::is_ascii_digit).count() } else { 4 } as f32;
        let face = match d.shape.clock_style {
            ClockStyle::Type => {
                let s = Set::new("display", d.numbers, d.tones.text).weight(700).sized(high);
                self.set_wide(if count > 3.0 { "00:00" } else { "0:00" }, &s)
            }
            ClockStyle::Digits => high * (0.56 * count + 0.16 * count + 0.3),
            ClockStyle::Blocks => high / 5.0 * (4.0 * count + 1.0),
        };
        let small = Set::new("caption", d.family, d.tones.soft);
        let half = if half.is_empty() { 0.0 } else { self.set_wide(half, &small) + CLOSE };
        // The day's longest word stands under it whole.
        let day = self.cased(d, text_of(&n.props, "day"));
        let word = day.split_whitespace().map(|w| self.set_wide(w, &small)).fold(0.0, f32::max);
        let whole = self.set_wide(&day, &small);
        [word, whole].map(|day| (face + half).max(day).ceil() + 2.0 * self.space("m").min(24.0))
    }

    /// The big clock: its figures, and the day under them.
    fn clock_face(&mut self, n: &'d Node, d: &Drawn, r: Rect, time: &str) {
        let (shape, t) = (d.shape, d.tones);
        let mut ink = t.text;
        if shape.edges == Edges::Bevel {
            self.guide_box(d, r, t.second_panel, t.panel, t.line);
            ink = t.accent;
        } else if shape.clock_style == ClockStyle::Digits {
            self.put(r, When::Always, Paint::Box { fill: t.panel, line: t.second_panel, thick: 1.0, corner: d.corner });
            ink = t.accent;
        } else if shape.double_rule {
            for x in [r.x, r.right() - 1.0] {
                self.fill(Rect::new(x, r.y, 1.0, r.h), t.line, 0.0);
            }
        }
        let high = self.clock_high(d, r.h);
        let small = Set::new("caption", d.family, t.soft).centred();
        let (line, day) = (self.style("caption").line, self.cased(d, text_of(&n.props, "day")));
        let style = self.set_style(&small);
        let pad = self.space("s").min(12.0);
        let days = if day.is_empty() { 0 } else { self.measure.measure(&day, &style, r.w - 2.0 * pad, 2).lines };
        let figures_h = if shape.clock_style == ClockStyle::Type { (high * 1.1).round() } else { high + CLOSE };
        let y = r.y + ((r.h - figures_h - line * days as f32) / 2.0).max(0.0);
        let (figures, half) = time.split_once(' ').unwrap_or((time, ""));
        let half_w = if half.is_empty() { 0.0 } else { self.set_wide(half, &small) + CLOSE };
        let face = Set::new("display", d.numbers, ink).weight(700).sized(high);
        let wide = match shape.clock_style {
            ClockStyle::Type => self.set_wide(figures, &face),
            ClockStyle::Digits => self.figures(figures, d, high, None, ink),
            ClockStyle::Blocks => self.figures(figures, d, high, None, ink),
        };
        let x = r.x + (r.w - wide - half_w) / 2.0;
        if shape.clock_style == ClockStyle::Type {
            self.set(Cow::Owned(figures.to_owned()), face, Rect::new(x, y, wide + 1.0, 0.0), 1);
        } else {
            self.figures(figures, d, high, Some((x, y)), ink);
        }
        if !half.is_empty() {
            let at = Rect::new(x + wide + CLOSE, y + figures_h - line - CLOSE, half_w, line);
            self.set(Cow::Owned(half.to_owned()), Set { colour: ink, align: Align::Start, ..small }, at, 1);
        }
        self.set(day, small, Rect::new(r.x + pad, y + figures_h, r.w - 2.0 * pad, 0.0), 2);
        self.say("clock", "text", time, r, None, None);
    }

    /// A time in drawn figures, at a place or only measured, from left to right in every language.
    fn figures(&mut self, time: &str, d: &Drawn, high: f32, at: Option<(f32, f32)>, ink: Colour) -> f32 {
        let bars = d.shape.clock_style == ClockStyle::Digits;
        let cell = high / 5.0;
        let (wide, colon) = if bars { (high * 0.56, high * 0.3) } else { (3.0 * cell, cell) };
        let gap = if bars { high * 0.16 } else { cell };
        let thick = (high * 0.13).round().max(2.0);
        let count = time.chars().count() as f32;
        let all: f32 = time.chars().map(|c| if c == ':' { colon } else { wide }).sum::<f32>() + gap * (count - 1.0).max(0.0);
        let Some((x0, y)) = at else { return all };
        let dark = Colour(d.tones.accent.0 & !255 | 0x1c);
        let mut x = 0.0;
        // The page is turned for a language read from the right, and a time is not.
        let turned = self.window.right_to_left;
        let before = std::mem::replace(&mut self.part, "clock");
        let put = |pen: &mut Self, r: Rect, fill: Colour| {
            let x = if turned { all - r.x - r.w } else { r.x };
            pen.fill(Rect::new(x0 + x, y + r.y, r.w, r.h), fill, if bars { 1.0 } else { 0.0 });
        };
        for c in time.chars() {
            if c == ':' {
                let dot = if bars { thick } else { cell };
                for up in [0.3, 0.7] {
                    put(self, Rect::new(x + (colon - dot) / 2.0, high * up - dot / 2.0, dot, dot), ink);
                }
                x += colon + gap;
                continue;
            }
            if let Some(on) = lit(c).filter(|_| bars) {
                let (half, gap) = (high / 2.0, 1.0);
                let up = half - 1.5 * thick - 2.0 * gap + thick / 2.0;
                let places = [
                    Rect::new(thick + gap, 0.0, wide - 2.0 * (thick + gap), thick),
                    Rect::new(wide - thick, thick / 2.0 + gap, thick, up),
                    Rect::new(wide - thick, half + gap, thick, up),
                    Rect::new(thick + gap, high - thick, wide - 2.0 * (thick + gap), thick),
                    Rect::new(0.0, half + gap, thick, up),
                    Rect::new(0.0, thick / 2.0 + gap, thick, up),
                    Rect::new(thick + gap, half - thick / 2.0, wide - 2.0 * (thick + gap), thick),
                ];
                for (r, on) in places.into_iter().zip(on) {
                    put(self, Rect { x: x + r.x, ..r }, if on { ink } else { dark });
                }
            } else if let Some(rows) = blocks(c).filter(|_| !bars) {
                for (j, row) in rows.into_iter().enumerate() {
                    for i in (0..3).filter(|i| row & (4 >> i) != 0) {
                        // A hair over the next one, so that no line shows between them.
                        put(self, Rect::new(x + i as f32 * cell, j as f32 * cell, cell + 0.5, cell + 0.5), ink);
                    }
                }
            }
            x += wide + gap;
        }
        self.part = before;
        all
    }

    /// What is above a guide's times: the words of what is highlighted, the clock, and the box the channel's
    /// live stream plays in once the highlight settles.
    fn guide_top(&mut self, n: &'d Node, d: &Drawn, top: &Top, time: Option<&str>, day: Day) {
        let Some(set) = n.props.object("preview") else { return };
        let (shape, t, area, pic) = (d.shape, d.tones, top.area, top.pic);
        let row = self.guide_row(n).or(n.children.first());
        let shown = row.and_then(|row| Some((row, row.props.object("preview")?)));
        let ground = d.bleed.unwrap_or(area);
        if shape.plate {
            self.fill(ground, t.panel, 0.0);
        }
        if shape.rule > 0.0 && top.grid.y > area.y {
            let ink = if shape.accent_words { t.accent } else { t.line };
            self.fill(Rect::new(area.x, area.bottom() - shape.rule, area.w, shape.rule), ink, 0.0);
            if shape.double_rule {
                self.fill(Rect::new(area.x, area.bottom() - shape.rule - 3.0, area.w, 1.0), ink, 0.0);
            }
        }
        if shape.art && shown.is_some_and(|(_, p)| self.picture(p, "picture", ground, 0.0, true)) {
            let veil = |alpha: u32| Colour(t.background.0 & !255 | alpha);
            self.fill(ground, veil(0xd0), 0.0);
            self.put(ground, When::Always, Paint::Fade { from: veil(0), to: t.background, down: true, corner: 0.0 });
        }
        if let Some((face, time)) = top.clock.zip(time) {
            self.clock_face(n, d, face, time);
        }
        let Some((row, p)) = shown else { return };
        self.fill(pic, t.second_panel, d.corner);
        let slate = p.flag("slate", false);
        if slate {
            let words = Set::new("title", d.family, t.soft).centred();
            let y = pic.y + (pic.h - self.style("title").line) / 2.0;
            self.set(self.cased(d, text_of(p, "slateText")), words, Rect { y, ..pic }, 1);
        } else {
            self.picture(p, "picture", pic, d.corner, true);
        }
        let frame = match shape.edges {
            Edges::Bevel => 2.0,
            Edges::Rules | Edges::Outline => 1.0,
            Edges::Space | Edges::None => 0.0,
        };
        if frame > 0.0 {
            self.put(pic, When::Always, Paint::Box { fill: Colour::default(), line: t.line, thick: frame, corner: d.corner });
        }
        let bar = PREVIEW_BAR.max(self.window.min_target);
        let controls = Rect::new(pic.x, pic.bottom() - if top.over { bar } else { 0.0 }, pic.w, bar);
        self.guide_live(row, p, set, pic, controls, false);

        let mut words = top.words;
        if shape.plate && d.bleed.is_none() {
            words = Rect { x: words.x + self.space("s"), w: (words.w - 2.0 * self.space("s")).max(0.0), ..words };
        }
        if top.sets {
            let y = words.bottom() - d.hand;
            words.h -= d.hand + CLOSE;
            self.guide_sets(&n.props, d, Rect { y, ..words }, false);
        }
        self.guide_words(n, d, row, p, words, top, day);
    }

    /// Asks the app for a channel's live stream.
    fn guide_live(&mut self, row: &'d Node, p: &'d Props, set: &'d Props, rect: Rect, controls: Rect, corner: bool) {
        if p.flag("slate", false) || p.text("live").is_empty() {
            return;
        }
        let (rect, controls) = if corner { (rect, controls) } else { (self.turned(rect), self.turned(controls)) };
        let Some(out) = self.out.as_mut() else { return };
        out.live.push(Live {
            node: row.id.as_str(),
            rect,
            controls,
            corner,
            route: p.text("live"),
            muted: !set.flag("sound", false),
            settle_ms: set.int("settleMs", 600),
            keep: set.text("mode") == "last",
        });
    }

    /// The words above a guide: of the highlighted programme, which may be a later one than what plays.
    #[allow(clippy::too_many_arguments)]
    fn guide_words(&mut self, n: &'d Node, d: &Drawn, row: &'d Node, p: &'d Props, words: Rect, top: &Top, day: Day) {
        let (shape, t, body) = (d.shape, d.tones, self.style("body").line);
        let split = top.beside_grid();
        let (foot, beside) = (words.bottom(), top.beside || split);
        let title = self.guide_title(d);
        let mut x = words.x;
        if shape.page_number {
            let place = n.children.iter().position(|c| std::ptr::eq(c, row)).unwrap_or(0) + 1;
            let s = Set::new("body", d.numbers, t.text).weight(shape.weight);
            let said = format!("P{}", 100 + place);
            let w = self.set_wide(&said, &s);
            self.set(Cow::Owned(said), s, Rect { x, w, ..words }, 1);
            x += w + 2.0 * self.space("s");
        }
        let number = text_of(&row.props, "number");
        if !number.is_empty() {
            let s = Set::new("body", d.numbers, t.accent).weight(shape.weight);
            let w = self.set_wide(&number, &s);
            self.set(number, s, Rect { x, w: w.min(words.w), ..words }, 1);
            x += w + self.space("s");
        }
        let slot = self.guide_slot(row).map(|s| &s.props).filter(|s| s.text("kind") != "gap");
        let (about, text) = slot.map_or((p, "text"), |s| (s, "subtitle"));
        let when = match (about.text("time"), about.text("rating")) {
            (time, "") => Cow::Borrowed(time),
            ("", rating) => Cow::Borrowed(rating),
            (time, _) if shape.badges => Cow::Borrowed(time),
            (time, rating) => Cow::Owned(format!("{time} · {rating}")),
        };
        // The channel and the time share a line where there is one long enough.
        let shared = beside && !self.compact() && !when.is_empty();
        let name = text_of(&row.props, "title");
        let name = self.cased(d, if shared { Cow::Owned(format!("{name} · {when}")) } else { name });
        let ink = Set::new("body", d.family, t.soft);
        let mut end = x + self.set_wide(&name, &ink) + self.space("s");
        self.set(name, ink, Rect { x, w: words.x + words.w - x, ..words }, 1);
        if shape.badges && shared {
            let lang = self.doc.meta.language.clone();
            let flags = about.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            let marks = flags.filter_map(|f| match f {
                "new" => Some(words::word(&lang, "slotNew")),
                "live" => Some(words::word(&lang, "slotLive")),
                "recording" => Some(words::word(&lang, "slotRecording")),
                _ => None,
            });
            for said in [about.text("rating")].into_iter().filter(|r| !r.is_empty()).chain(marks).collect::<Vec<&'d str>>() {
                end += self.badge(d, said, end, words, body);
            }
        }
        // The day at the end of the line, or under the title.
        let mut said_day = Cow::Borrowed("");
        if day == Day::Words {
            let s = Set { align: Align::End, ..Set::new("caption", d.family, t.soft) };
            let (said, line) = (self.cased(d, text_of(&n.props, "day")), self.style("caption").line);
            let w = self.set_wide(&said, &s);
            if end + w <= words.right() {
                self.set(said, s, Rect::new(words.right() - w, words.y + (body - line) / 2.0, w, line), 1);
            } else {
                said_day = said;
            }
        }
        let when = if shared { Cow::Borrowed("") } else { when };
        let mut y = words.y + body;
        let roomy = beside && y + 2.0 * self.set_style(&title).line <= foot;
        let heading = self.cased(d, text_of(about, "title"));
        y += self.set(heading, title, Rect { y, ..words }, if roomy { 2 } else { 1 });
        let current = slot.is_none_or(|s| s.contains_key("progress"));
        let next = if current { text_of(p, "next") } else { Cow::Borrowed("") };
        let about_it = if d.parts.short { Cow::Borrowed("") } else { text_of(about, "description") };
        let told = !about_it.is_empty();
        let small = self.style("caption").line;
        let kept = if next.is_empty() { 0.0 } else { small };
        for (said, role, most, kept) in [
            (when, "caption", 1, 0.0),
            (said_day, "caption", 1, 0.0),
            (text_of(about, text), "body", if beside && !told { 3 } else { 1 }, 0.0),
            // What it is about leaves a line for what follows.
            (about_it, "body", if beside { 12 } else { 1 }, kept),
            (next, "caption", 1, 0.0),
        ] {
            let room = ((foot - kept - y) / self.style(role).line).floor() as u32;
            if room > 0 {
                y += self.set(self.cased(d, said), Set::new(role, d.family, t.soft), Rect { y, ..words }, most.min(room));
            }
        }
        if d.parts.short {
            return;
        }
        // Then what comes after that, while there is room.
        let tick = objects(&n.props, "ticks").next();
        let from = slot.map_or(n.props.int("now", 0), |s| s.int("end", 0));
        let later = row.children.iter().map(|c| &c.props).filter(|s| s.int("start", 0) >= from && s.text("kind") != "gap");
        for s in later.skip(usize::from(current && kept > 0.0)).take(if split { 8 } else { 3 }) {
            if y + small > foot {
                break;
            }
            let at = tick.and_then(|k| clock_at(k.text("label"), s.int("start", 0) - k.int("at", 0))).unwrap_or_default();
            let said = self.cased(d, Cow::Owned(super::join_words(&[&at, s.text("title")])));
            y += self.set(said, Set::new("caption", d.family, t.soft), Rect { y, ..words }, 1);
        }
    }

    /// A small picture of a look, in its own colours.
    pub(super) fn guide_thumb(&mut self, look: &'d Props, r: Rect) {
        let values = tv_theme(look, &self.theme);
        for b in tv_thumb(&values, r.w, r.h) {
            let at = Rect::new(r.x + b.rect.x, r.y + b.rect.y, b.rect.w, b.rect.h);
            self.put(at, When::Always, Paint::Box { fill: b.fill, line: b.line, thick: b.thick, corner: b.corner });
        }
        self.line(r, self.role("outline"), 0.0);
    }

    /// A mark in words, in the look's own box, after `x`; answers how much of the line it took.
    fn badge(&mut self, d: &Drawn, said: &'d str, x: f32, line: Rect, high: f32) -> f32 {
        let t = d.tones;
        let solid = d.shape.badge == Badge::Solid;
        let s = Set::new("badge", d.family, if solid { t.accent_text } else { t.soft }).weight(700).centred();
        let said = self.cased(d, Cow::Borrowed(said));
        let w = self.set_wide(&said, &s) + 12.0;
        if x + w > line.right() {
            return 0.0;
        }
        let h = (self.style("badge").line + 2.0).min(high);
        let r = Rect::new(x, line.y + (high - h) / 2.0, w, h);
        let (fill, edge, thick) = if solid { (t.accent, Colour::default(), 0.0) } else { (Colour::default(), t.soft, 1.0) };
        self.put(r, When::Always, Paint::Box { fill, line: edge, thick, corner: d.corner.min(4.0) });
        let l = self.style("badge").line;
        self.set(said, s, Rect::new(r.x, r.y + (r.h - l) / 2.0, r.w, l), 1);
        w + 6.0
    }

    /// One row of a guide: its number, logo and name, then its slots.
    #[allow(clippy::too_many_arguments)]
    fn time_row(&mut self, row: &'d Node, d: &Drawn, r: Rect, x_of: &dyn Fn(i64) -> f32, now: i64, [at, of]: [usize; 2], current: bool) {
        let before = (self.node, self.inside);
        self.node = row;
        let (p, shape, t) = (&row.props, d.shape, d.tones);
        // A phone's column has room for a number and a logo when they stand close.
        let narrow = self.compact() || d.low;
        let pad = self.space("s").min(if narrow { 6.0 } else { 14.0 });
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
        } else if matches!(shape.edges, Edges::Bevel | Edges::Space) {
            (t.channel, t.text, t.accent)
        } else {
            (t.background, t.text, t.accent)
        };
        let ink = if p.flag("dim", false) && !marked { t.soft } else { ink };
        self.guide_box(d, channel, fill, fill, if current { t.accent } else { t.line });
        let mut x = r.x + pad;
        if let Some(mark) = Colour::parse(p.text("accent")) {
            // Its own colour, moved until it is seen on the row.
            self.fill(Rect::new(r.x, r.y + 3.0, 4.0, r.h - 6.0), legible(mark, &[fill], 3.0), 2.0);
            x += 4.0;
        }
        if !number.is_empty() {
            let s = Set::new("caption", d.numbers, quiet).weight(shape.weight);
            let line = self.style("caption").line;
            if shape.number_blocks {
                // Each in the next of the screen's colours, a block as high as the row.
                let block = NUMBERS[at % NUMBERS.len()];
                let w = (self.set_wide("000", &s) + 2.0 * pad).max(self.set_wide(&number, &s) + pad).min(d.column / 2.0);
                self.fill(Rect::new(r.x, r.y + 1.0, w, r.h - 2.0), block, 0.0);
                let s = Set { colour: readable_on(block), ..s }.centred();
                self.set(number, s, Rect::new(r.x, r.y + (r.h - line) / 2.0, w, line), 1);
                x = r.x + w + pad;
            } else {
                let w = d.digits;
                self.set(number, s, Rect::new(x, r.y + (r.h - line) / 2.0, w, line), 1);
                x += w + pad;
            }
        }
        // Under the logo, or not at all; else beside it.
        let names = d.parts.names;
        let small = self.style("caption").line;
        let foot = if names == Some(true) { small } else { 0.0 };
        let wide = (d.column - (x - r.x) - pad).max(0.0);
        // A look with blocks for its numbers has no logos beside them, but where there is no room for a name.
        let logos = d.parts.logos && !(shape.number_blocks && names.is_none() && !self.compact() && !d.low);
        let tall = r.h - 2.0 * pad.min(6.0) - foot;
        let mut told = false;
        if let Some(under) = names.filter(|_| logos && wide > 8.0 && tall > 8.0) {
            let at = Rect::new(x, r.y + pad.min(6.0), wide, tall);
            told = self.logo(p, d, at, fill, true);
            if under {
                let s = Set { align: Align::Centre, ..Set::new("caption", d.family, ink) };
                self.set(self.cased(d, name.clone()), s, Rect::new(x, at.bottom(), wide, small), 1);
            }
        } else {
            let side = (r.h - 2.0 * if narrow { pad } else { self.space("s") }).min(wide);
            if side > 8.0 && logos && self.logo(p, d, Rect::new(x, r.y + (r.h - side) / 2.0, side, side), fill, false) {
                x += side + pad;
            }
        }
        let room = r.x + d.column - pad - x;
        if room > 24.0 && !told {
            let role = if self.compact() || d.row < 48.0 { "caption" } else { "body" };
            let line = self.style(role).line;
            let s = Set::new(role, d.family, ink);
            self.set(self.cased(d, name), s, Rect::new(x, r.y + (r.h - line) / 2.0, room, line), 1);
        }
        // Where no programme is on, the line at now is on the row itself.
        let on = |s: &Node| s.props.int("start", 0) <= now && now < s.props.int("end", 0);
        if !row.children.iter().any(on) {
            self.now_line(d, r);
        }
        for slot in &row.children {
            let (x0, x1) = (x_of(slot.props.int("start", 0)), x_of(slot.props.int("end", 0)));
            if x1 - x0 >= 2.0 {
                self.time_slot(slot, d, Rect::new(x0, r.y, x1 - x0, r.h), now, striped);
            }
        }
        (self.node, self.inside) = before;
    }

    /// The line at now through one row: over its ground and behind its words.
    fn now_line(&mut self, d: &Drawn, r: Rect) {
        if let Some(x) = d.now.filter(|_| d.parts.now_line) {
            self.fill(Rect { x: x - 1.0, w: 2.0, ..r }, Colour(d.tones.accent.0 & !255 | 0x61), 0.0);
        }
    }

    /// The box of a cell or a channel, with the edges its shape has; answers where its words may be.
    fn guide_box(&mut self, d: &Drawn, r: Rect, from: Colour, to: Colour, line: Colour) -> Rect {
        let t = d.tones;
        let edge = |fill, line, thick, corner| Paint::Box { fill, line, thick, corner };
        match d.shape.edges {
            Edges::Space => {
                let r = Rect::new(r.x + 1.0, r.y + 2.0, r.w - 2.0, r.h - 4.0);
                if from == to {
                    self.fill(r, from, d.corner);
                } else {
                    self.put(r, When::Always, Paint::Fade { from, to, down: true, corner: d.corner });
                }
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
                self.fill(Rect { h: 1.0, ..r }, light, 0.0);
                self.fill(Rect { w: 1.0, ..r }, light, 0.0);
                self.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), dark, 0.0);
                self.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), dark, 0.0);
                r.inset(1.0)
            }
            Edges::Rules => {
                self.fill(r, from, 0.0);
                self.fill(
                    Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0),
                    if d.shape.double_rule { mix(t.line, t.background, 0.45) } else { t.second_panel },
                    0.0,
                );
                self.fill(Rect::new(r.x + r.w - 1.0, r.y, 1.0, r.h), t.second_panel, 0.0);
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
    fn time_slot(&mut self, slot: &'d Node, d: &Drawn, r: Rect, now: i64, striped: bool) {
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
        } else if shape.flat {
            let ground = if striped { t.panel } else { t.background };
            (ground, ground, t.text, t.soft)
        } else {
            (t.cell, t.cell_end, t.cell_text, t.cell_soft)
        };
        let whole = r;
        let r = self.guide_box(d, r, from, to, if on { t.accent } else { t.line });
        self.tints(r, d.corner);
        if p.int("start", 0) <= now && now < p.int("end", 0) {
            self.now_line(d, whole);
        }
        // A ring keeps the words as they are, on a ground they read on.
        let ring = shape.focus == FocusStyle::Ring;
        let (mark, focused, focused_soft) =
            if ring { (t.second_panel, t.text, t.soft) } else { (t.highlight, t.highlight_text, t.highlight_text) };
        if slot.action.is_some() {
            let (line, thick) = if ring { (t.highlight, d.ring) } else { (Colour::default(), 0.0) };
            self.put(r, When::Focused, Paint::Box { fill: mark, line, thick, corner: d.corner });
        }
        let pad = self.space("s").min(r.w / 4.0);
        let marks: Vec<&str> =
            p.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(super::slot_mark).collect();
        let small = self.style("caption").line;
        // Too narrow for a word it is a colour alone, still there to select and to be read out. A little wider it has
        // room for its title; its marks are said over the guide and to a screen reader.
        let wordless = whole.w < 3.3 * self.style("body").size;
        let marks = if r.w < small * (6.0 + marks.len() as f32) { Vec::new() } else { marks };
        let room = if wordless { 0.0 } else { r.w - 2.0 * pad } - marks.len() as f32 * (small + 2.0);
        let role = if self.compact() || (d.row < 48.0 && !self.tv()) { "caption" } else { "body" };
        let line = self.style(role).line;
        // Every look says the same: the episode, or the time where it has no name, and what it is about where that is
        // asked for and there is a line for it. A compact row is its title.
        let mut under: Vec<Cow<'d, str>> = Vec::new();
        if d.parts.episodes && !d.one_line {
            let said = if !p.text("subtitle").is_empty() {
                text_of(p, "subtitle")
            } else if !gap && room >= 13.0 * small {
                text_of(p, "time")
            } else {
                Cow::Borrowed("")
            };
            under.extend(Some(said).filter(|s| !s.is_empty()));
        }
        if d.parts.descriptions && !d.one_line && !p.text("description").is_empty() {
            under.push(text_of(p, "description"));
        }
        // A television's letters are large, and its two lines stand closer; closer still in a lower row.
        let (lap, clear) = match self.tv() {
            true if line + small + 2.0 <= r.h => (6.0, 8.0),
            true => (8.0, 2.0),
            false => (0.0, d.gone + 2.0),
        };
        let fits = |lines: usize| lines == 0 || (d.row > 44.0 && line + lines as f32 * small - lap + clear <= r.h);
        while !fits(under.len()) {
            under.pop();
        }
        let below = if under.is_empty() { 0.0 } else { under.len() as f32 * small - lap };
        let mut texts: Vec<(Cow<'d, str>, Set, Rect)> = Vec::new();
        if room > 12.0 {
            let y = r.y + ((r.h - line - below) / 2.0).max(0.0);
            let title = Set::new(role, d.family, text).weight(if gap { 400 } else { shape.weight });
            texts.push((self.cased(d, text_of(p, "title")), title, Rect::new(r.x + pad, y, room, line)));
            for (n, words) in under.into_iter().enumerate() {
                let at = Rect::new(r.x + pad, y + line - lap + n as f32 * small, room, small);
                texts.push((self.cased(d, words), Set::new("caption", d.family, soft), at));
            }
        }
        for (words, set, at) in texts {
            if slot.action.is_some() {
                self.set(words.clone(), set, at, 1);
                let ink = if set.role == "caption" && role != "caption" { focused_soft } else { focused };
                self.set(words, set.focused(ink), at, 1);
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
                    self.put(at, When::Focused, Paint::Icon { name, colour: focused_soft });
                }
                x -= small + 2.0;
            }
        }
        if let Some(x) = d.now.filter(|_| on && d.parts.progress) {
            let ink = if bare { t.accent } else { t.progress };
            self.guide_progress(d, r, x, ink, When::Always);
            // On the highlight's own colour it is seen in the words', and inside a ring.
            if slot.action.is_some() && (ring || ink.contrast(mark) < 3.0) {
                let up = if ring { d.ring } else { 0.0 };
                let inside = Rect::new(r.x + up, r.y, r.w - 2.0 * up, r.h - up);
                self.guide_progress(d, inside, x, if ring { t.accent } else { focused }, When::Focused);
            }
        }
        let label = slot_label(&self.doc.meta.language, p, on);
        self.say("", "gridcell", &label, r, None, None);
        if slot.action.is_some() {
            self.guide_stop(d, "", r, d.corner, slot.action.as_deref().map(Cow::Borrowed), false);
        }
        self.node = before;
    }

    /// How much of a programme has gone by: along the foot of its cell, over as much of it as is seen, to the line
    /// at now (`x`).
    fn guide_progress(&mut self, d: &Drawn, r: Rect, x: f32, ink: Colour, when: When) {
        let (track, to) = (Colour(ink.0 & !255 | 0x42), (x - r.x).clamp(0.0, r.w));
        let mut put = |from: f32, to: f32, y: f32, h: f32, fill: Colour| {
            if to > from {
                self.put(
                    Rect::new(r.x + from, y, to - from, h),
                    when,
                    Paint::Box { fill, line: Colour::default(), thick: 0.0, corner: 0.0 },
                );
            }
        };
        let y = r.bottom() - d.gone;
        if d.shape.progress == ProgressStyle::Blocks {
            let step = r.w / 10.0;
            for i in 0..10 {
                let (from, end) = (i as f32 * step, (i + 1) as f32 * step - (step / 4.0).min(3.0));
                put(from, end.min(to), y, d.gone, ink);
                put(from.max(to), end, y, d.gone, track);
            }
            return;
        }
        // A round corner takes a little more off each point further down.
        let c = d.corner.min(r.h / 2.0);
        let strips = if c > 0.0 { d.gone as usize } else { 1 };
        let h = d.gone / strips as f32;
        for i in 0..strips {
            let down = (c - d.gone + (i as f32 + 0.5) * h).max(0.0);
            let off = if c > 0.0 { c - (c * c - down * down).max(0.0).sqrt() } else { 0.0 };
            let (y, end) = (y + i as f32 * h, r.w - off);
            put(off, to.min(end), y, h, ink);
            put(to.max(off), end, y, h, track);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clock_at;

    #[test]
    fn now_is_written_as_the_ruler_is() {
        for (label, after, says) in [
            ("19:30", 840, "19:44"),
            ("23:30", 3600, "00:30"),
            ("7:30 PM", 840, "7:44 PM"),
            ("11:30 AM", 1800, "12:00 PM"),
            ("11:30 PM", 2400, "12:10 AM"),
        ] {
            assert_eq!(clock_at(label, after).as_deref(), Some(says));
        }
        assert_eq!(clock_at("noon", 60), None);
    }
}
