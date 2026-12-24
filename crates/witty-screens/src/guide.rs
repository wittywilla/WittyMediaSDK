// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How a guide (a `TimeGrid`) looks: its shapes, as a table of proportions, corners, rules and
//! type, and its colours, all worked out from the six a person may choose. Every pairing of words
//! and what they are on keeps the contrast people need, whatever was chosen.

use crate::scene::{Colour, Family, Theme};
use crate::{Props, PropsExt};
use serde::Serialize;

/// What draws the edges of a guide's cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Edges {
    /// Space between them.
    Space,
    /// A raised edge: light above, dark below.
    Bevel,
    /// A thin rule after each and under each row.
    Rules,
    /// A line around each, and no fill.
    Outline,
    /// Nothing.
    None,
}

/// How a guide is built.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideShape {
    /// Its name in a page.
    pub name: &'static str,
    /// A row's height on a phone, a desktop and a television, in points.
    pub rows: [f32; 3],
    /// The channel column's width on a phone, a desktop and a television.
    pub column: [f32; 3],
    /// How much of the page's width the preview starts at.
    pub preview: f32,
    /// How much of the window's height the preview may take.
    pub tall: f32,
    /// The preview starts on the left.
    pub left: bool,
    /// The programme's picture is behind the top.
    pub art: bool,
    /// Cells say when and what kind, not the episode.
    pub details: bool,
    /// The highlighted row's channel takes the highlight's colour.
    pub row_highlight: bool,
    /// Its type.
    pub family: Family,
    /// The type of its numbers and times.
    pub numbers: Family,
    /// Its words are in capitals.
    pub capitals: bool,
    /// A cell's title: a font weight.
    pub weight: u16,
    /// The theme's corner its cells and preview take; empty: square.
    pub corner: &'static str,
    /// What draws the edges of its cells.
    pub edges: Edges,
    /// How thick the rule under the times is.
    pub rule: f32,
    /// Every other row is a shade apart.
    pub stripes: bool,
    /// The type role of the preview's title.
    pub title: &'static str,
}

const MODERN: GuideShape = GuideShape {
    name: "modern",
    rows: [64.0, 76.0, 80.0],
    column: [64.0, 200.0, 280.0],
    preview: 0.38,
    tall: 0.46,
    left: false,
    art: true,
    details: true,
    row_highlight: true,
    family: Family::Body,
    numbers: Family::Body,
    capitals: false,
    weight: 600,
    corner: "slot",
    edges: Edges::Space,
    rule: 0.0,
    stripes: false,
    title: "pageTitle",
};

/// Every shape there is, the first being the usual one.
pub const GUIDE_SHAPES: [GuideShape; 8] = [
    MODERN,
    GuideShape {
        name: "box",
        rows: [56.0, 64.0, 72.0],
        preview: 0.34,
        tall: 0.38,
        art: false,
        details: false,
        row_highlight: false,
        family: Family::Narrow,
        numbers: Family::Narrow,
        weight: 700,
        corner: "",
        edges: Edges::Bevel,
        rule: 3.0,
        ..MODERN
    },
    GuideShape {
        name: "receiver",
        rows: [56.0, 58.0, 70.0],
        preview: 0.34,
        art: false,
        details: false,
        row_highlight: false,
        numbers: Family::Mono,
        weight: 500,
        corner: "",
        edges: Edges::Rules,
        rule: 1.0,
        ..MODERN
    },
    GuideShape {
        name: "teletext",
        rows: [52.0, 50.0, 64.0],
        preview: 0.34,
        art: false,
        details: false,
        row_highlight: false,
        family: Family::Mono,
        numbers: Family::Mono,
        capitals: true,
        weight: 400,
        corner: "",
        edges: Edges::None,
        title: "title",
        ..MODERN
    },
    GuideShape {
        name: "listings",
        rows: [60.0, 62.0, 72.0],
        preview: 0.34,
        art: false,
        details: false,
        row_highlight: false,
        family: Family::Serif,
        numbers: Family::Serif,
        weight: 700,
        corner: "",
        edges: Edges::Rules,
        rule: 1.0,
        ..MODERN
    },
    GuideShape {
        name: "cinema",
        rows: [56.0, 54.0, 64.0],
        column: [64.0, 160.0, 240.0],
        preview: 0.48,
        left: true,
        art: false,
        rule: 1.0,
        ..MODERN
    },
    GuideShape {
        name: "outline",
        rows: [60.0, 66.0, 76.0],
        preview: 0.36,
        row_highlight: false,
        weight: 500,
        corner: "card",
        edges: Edges::Outline,
        ..MODERN
    },
    GuideShape {
        name: "compact",
        rows: [44.0, 40.0, 56.0],
        column: [64.0, 150.0, 220.0],
        preview: 0.22,
        art: false,
        row_highlight: false,
        edges: Edges::Rules,
        rule: 1.0,
        stripes: true,
        title: "title",
        ..MODERN
    },
];

/// A guide's look by name: the shape it has, and its own colours; none when it follows the app's theme.
struct Named {
    name: &'static str,
    shape: &'static str,
    /// The highlight is the theme's text colour, not its accent.
    plain: bool,
    own: Option<Own>,
}

/// Colours tuned by hand: background, panel, second panel, header, cell and its other end, on now
/// and its other end, channel, dimmed, line, text, softer text, highlight, accent.
type Own = [u32; 15];

const LOOKS: [Named; 9] = [
    Named { name: "modern", shape: "modern", plain: true, own: None },
    Named {
        name: "classic",
        shape: "box",
        plain: false,
        own: Some([
            0x06164a, 0x0a2270, 0x123391, 0x16389e, 0x1a43b8, 0x143594, 0x0f6a7f, 0x0b5466, 0x0c2a84, 0x0d2a7c, 0x6f94f2, 0xffffff,
            0xd6e2ff, 0xffd60a, 0xffd60a,
        ]),
    },
    Named {
        name: "satellite",
        shape: "receiver",
        plain: false,
        own: Some([
            0x07090d, 0x10131a, 0x22262f, 0x14171e, 0x14171e, 0x14171e, 0x2e2300, 0x2e2300, 0x10131a, 0x0c0e13, 0x6a7181, 0xffffff,
            0xdcdfe6, 0xffb300, 0xffb300,
        ]),
    },
    Named {
        name: "teletext",
        shape: "teletext",
        plain: false,
        own: Some([
            0x000000, 0x000000, 0x0000d0, 0x0000d0, 0x000000, 0x000000, 0x003c00, 0x003c00, 0x000000, 0x000000, 0x00d8d8, 0xffffff,
            0x00ffff, 0x00ffff, 0xffff00,
        ]),
    },
    Named {
        name: "listings",
        shape: "listings",
        plain: false,
        own: Some([
            0xf5f0e4, 0xf5f0e4, 0xeae3d2, 0xf5f0e4, 0xf5f0e4, 0xf5f0e4, 0xebdfb8, 0xebdfb8, 0xf5f0e4, 0xefe9db, 0x6b6252, 0x1b1813,
            0x4d463a, 0x1b1813, 0x9c1c12,
        ]),
    },
    Named { name: "bigpicture", shape: "cinema", plain: true, own: None },
    Named { name: "outline", shape: "outline", plain: false, own: None },
    Named { name: "compact", shape: "compact", plain: false, own: None },
    Named { name: "custom", shape: "modern", plain: false, own: None },
];

fn named(look: &str) -> &'static Named {
    LOOKS.iter().find(|l| l.name == look).unwrap_or(&LOOKS[0])
}

/// The shape a rendered guide's `look` has: the one chosen, else its look's own.
pub fn guide_shape(look: &Props) -> &'static GuideShape {
    let by = |name: &str| GUIDE_SHAPES.iter().find(|s| s.name == name);
    by(look.text("shape")).or_else(|| by(named(look.text("name")).shape)).unwrap_or(&GUIDE_SHAPES[0])
}

/// Every colour a guide is drawn with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub struct GuideTones {
    /// Behind everything.
    pub background: Colour,
    pub panel: Colour,
    pub second_panel: Colour,
    /// Behind the times.
    pub header: Colour,
    pub channel: Colour,
    /// What has ended, and what can't be watched.
    pub dimmed: Colour,
    pub line: Colour,
    pub text: Colour,
    pub soft: Colour,
    pub cell: Colour,
    /// The other end of a cell's fade.
    pub cell_end: Colour,
    pub cell_text: Colour,
    pub cell_soft: Colour,
    pub live: Colour,
    pub live_end: Colour,
    pub live_text: Colour,
    pub live_soft: Colour,
    pub highlight: Colour,
    pub highlight_text: Colour,
    pub accent: Colour,
    pub accent_text: Colour,
    /// How much of what is on has gone by.
    pub progress: Colour,
}

const AA: f64 = 4.5;
const WHITE: Colour = Colour(0xffff_ffff);
const BLACK: Colour = Colour(0x0000_00ff);

fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    let (a, b) = (a.parts(), b.parts());
    Colour(u32::from_be_bytes(std::array::from_fn(|i| {
        if i == 3 { 255 } else { (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8 }
    })))
}

pub(crate) fn readable_on(under: Colour) -> Colour {
    if under.contrast(WHITE) >= under.contrast(BLACK) { WHITE } else { BLACK }
}

/// A colour moved towards black or white until it reads on all of these; on the first of them, when
/// no colour reads on every one.
pub(crate) fn legible(colour: Colour, on: &[Colour], need: f64) -> Colour {
    let reads = |c: Colour| on.iter().all(|s| c.contrast(*s) >= need);
    for towards in [readable_on(on[0]), readable_on(colour)] {
        let mut c = colour;
        for _ in 0..12 {
            if reads(c) {
                break;
            }
            c = mix(c, towards, 0.15);
        }
        if reads(c) {
            return c;
        }
        if reads(towards) {
            return towards;
        }
    }
    readable_on(on[0])
}

/// A surface moved back towards one the text reads on, until it reads on it too.
fn under_text(surface: Colour, text: Colour, reads_on: Colour) -> Colour {
    let mut s = surface;
    for _ in 0..12 {
        if text.contrast(s) >= AA {
            return s;
        }
        s = mix(s, reads_on, 0.2);
    }
    if text.contrast(s) >= AA { s } else { reads_on }
}

/// The softer words on these: as soft as can still be read.
fn soft_on(text: Colour, on: &[Colour]) -> Colour {
    [0.24, 0.16, 0.08].into_iter().map(|t| mix(text, on[0], t)).find(|c| on.iter().all(|s| c.contrast(*s) >= AA)).unwrap_or(text)
}

/// The words on a cell of this colour, its other end, and its softer words.
fn on_cells(text: Colour, cell: Colour, end: Colour) -> (Colour, Colour, Colour) {
    let text = if text.contrast(cell) >= AA { text } else { readable_on(cell) };
    let end = under_text(end, text, cell);
    (end, text, soft_on(text, &[cell, end]))
}

/// The colours of a rendered guide's `look`: its look's own or the app theme's, with those the person
/// chose (`colors`: background, programmes, onNow, highlight, accent, text), and all the rest worked
/// out from them.
pub fn guide_tones(look: &Props, theme: &Theme) -> GuideTones {
    let of = named(look.text("name"));
    let ground = theme.colour("bg").over(BLACK);
    let app = |token: &str| theme.colour(token).over(ground);
    let base = match of.own {
        Some(own) => own.map(|c| Colour(c << 8 | 255)),
        None => {
            let [b2, b3, b4] = ["bg2", "bg3", "bg4"].map(app);
            let highlight = app(if of.plain { "fg" } else { "accent" });
            let [line, text, soft, accent] = ["borderStrong", "fg", "fg2", "accentText"].map(app);
            [ground, b2, b3, b2, b3, b3, b4, b4, b2, b2, line, text, soft, highlight, accent]
        }
    };
    let [bg0, panel0, panel20, head0, cell0, cell_end0, live0, live_end0, ch0, dim0, line0, text0, _, hi0, accent0] = base;
    let colours = look.object("colors");
    let chosen = |key: &str| colours.and_then(|c| Colour::parse(c.text(key))).map(|c| Colour(c.0 | 255));
    let (bg_, cell_, live_, accent_) = (chosen("background"), chosen("programmes"), chosen("onNow"), chosen("accent"));

    // A new background with no word on the rest: the text and the cells go with it.
    let bg = bg_.unwrap_or(bg0);
    let text = legible(chosen("text").unwrap_or(if bg_.is_some() { readable_on(bg) } else { text0 }), &[bg], AA);
    let cell = cell_.unwrap_or(if bg_.is_some() { mix(bg, readable_on(bg), 0.14) } else { cell0 });
    let accent = accent_.unwrap_or(accent0);
    let moved = bg_.is_some() || accent_.is_some() || cell_.is_some();
    let live = live_.unwrap_or(if moved { mix(cell, accent, 0.22) } else { live0 });

    // What was tuned by hand stays while what it goes with is unchanged.
    let kept = |tuned: Colour, t: f32| under_text(if bg == bg0 { tuned } else { mix(bg, text, t) }, text, bg);
    let [panel, second_panel, header, channel, dimmed] =
        [(panel0, 0.06), (panel20, 0.12), (head0, 0.14), (ch0, 0.06), (dim0, 0.06)].map(|(c, t)| kept(c, t));
    let page = [bg, panel, second_panel, header, channel, dimmed];
    let accent = legible(accent, &page, AA);
    let highlight = legible(chosen("highlight").unwrap_or(hi0), &[bg], 3.0);
    let end = |c: Colour, was: Colour, tuned: Colour| if c == was { tuned } else { mix(c, bg, 0.18) };
    let (cell_end, cell_text, cell_soft) = on_cells(text, cell, end(cell, cell0, cell_end0));
    let (live_end, live_text, live_soft) = on_cells(text, live, end(live, live0, live_end0));
    GuideTones {
        background: bg,
        panel,
        second_panel,
        header,
        channel,
        dimmed,
        line: legible(if bg == bg0 { line0 } else { mix(bg, text, 0.34) }, &[bg], 3.0),
        text,
        soft: soft_on(text, &page),
        cell,
        cell_end,
        cell_text,
        cell_soft,
        live,
        live_end,
        live_text,
        live_soft,
        highlight,
        highlight_text: readable_on(highlight),
        accent,
        accent_text: readable_on(accent),
        progress: if accent.contrast(live) >= 3.0 && accent.contrast(live_end) >= 3.0 { accent } else { live_text },
    }
}

/// How wide a guide's preview is: what was asked for, else its shape's share of the page and no
/// taller than a quarter of it, since the rows are what a guide is for; never so much that the words
/// beside it or the grid under it have no room. On a phone the words stand beside it too.
pub fn guide_preview_width(shape: &GuideShape, asked: Option<f32>, page: [f32; 2], narrow: bool) -> f32 {
    let [w, h] = page;
    let by_width = if narrow { w } else { (w * 0.6).min(w - 440.0) };
    let by_height = (h * if narrow { 0.34 } else { shape.tall } - PREVIEW_BAR) * 16.0 / 9.0;
    let most = by_width.min(by_height).max(180.0).min(w);
    let usual = match narrow {
        true => w * 0.4,
        false => (w * shape.preview).min(h * 0.24 * 16.0 / 9.0),
    };
    asked.unwrap_or(usual).max(if narrow { 120.0 } else { 180.0 }).min(most).round()
}

/// The height kept for the preview's controls under its picture.
pub(crate) const PREVIEW_BAR: f32 = 44.0;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn look(v: serde_json::Value) -> Props {
        serde_json::from_value(v).expect("an object")
    }

    /// Every pairing of words and what they are on.
    fn reads(t: &GuideTones, what: &str) {
        let page = [t.background, t.panel, t.second_panel, t.header, t.channel, t.dimmed];
        let mut pairs: Vec<(&str, Colour, Colour, f64)> = Vec::new();
        for s in page {
            pairs.extend([("text", t.text, s, AA), ("soft", t.soft, s, AA), ("accent", t.accent, s, AA)]);
        }
        for s in [t.cell, t.cell_end] {
            pairs.extend([("cell text", t.cell_text, s, AA), ("cell soft", t.cell_soft, s, AA)]);
        }
        for s in [t.live, t.live_end] {
            pairs.extend([("live text", t.live_text, s, AA), ("live soft", t.live_soft, s, AA), ("progress", t.progress, s, 3.0)]);
        }
        pairs.extend([
            ("highlight text", t.highlight_text, t.highlight, AA),
            ("accent text", t.accent_text, t.accent, AA),
            ("highlight", t.highlight, t.background, 3.0),
            ("line", t.line, t.background, 3.0),
        ]);
        for (name, a, b, need) in pairs {
            assert!(a.contrast(b) >= need, "{what}: {name} {a} on {b} is {:.2}", a.contrast(b));
        }
    }

    #[test]
    fn every_look_reads_in_every_theme_whatever_is_chosen() {
        let picks = ["#000000", "#FFFFFF", "#808080", "#FF0000", "#00FF00", "#0000FF", "#FFD60A", "#7955FF", "#123456"];
        for theme in crate::themes::built_in_ids() {
            let theme = Theme::named(theme).expect("built in");
            for l in &LOOKS {
                reads(&guide_tones(&look(json!({"name": l.name})), &theme), l.name);
                for a in picks {
                    for key in ["background", "programmes", "onNow", "highlight", "accent", "text"] {
                        for b in picks {
                            let v = json!({"name": l.name, "colors": {key: a, "background": b}});
                            reads(&guide_tones(&look(v.clone()), &theme), &v.to_string());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_chosen_is_drawn_and_the_rest_follows() {
        let theme = Theme::sample();
        let own = guide_tones(&look(json!({"name": "classic"})), &theme);
        assert_eq!((own.background, own.cell, own.highlight), (Colour(0x0616_4aff), Colour(0x1a43_b8ff), Colour(0xffd6_0aff)));
        let follows = guide_tones(&look(json!({"name": "outline"})), &theme);
        assert_eq!(follows.background, theme.colour("bg"));
        let light = guide_tones(&look(json!({"name": "classic", "colors": {"background": "#FFFFFF"}})), &theme);
        assert_eq!((light.background, light.text), (WHITE, BLACK));
        assert_ne!(light.cell, own.cell, "cells made for the old background go with it");
        assert_eq!(guide_shape(&look(json!({"name": "satellite"}))).name, "receiver");
        assert_eq!(guide_shape(&look(json!({"name": "custom", "shape": "listings"}))).name, "listings");
        assert_eq!(guide_shape(&look(json!({"name": "made-up"}))).name, "modern");
    }

    #[test]
    fn a_preview_leaves_room_for_the_words_and_the_grid() {
        let shape = |name: &str| GUIDE_SHAPES.iter().find(|s| s.name == name).unwrap();
        for s in &GUIDE_SHAPES {
            for (page, narrow) in [([390.0, 844.0], true), ([1280.0, 720.0], false), ([1920.0, 1080.0], false)] {
                for asked in [None, Some(220.0), Some(880.0), Some(4000.0)] {
                    let w = guide_preview_width(s, asked, page, narrow);
                    assert!((120.0..=page[0]).contains(&w) && w * 9.0 / 16.0 <= page[1] * 0.5, "{} {asked:?} {w}", s.name);
                }
            }
        }
        assert_eq!(guide_preview_width(shape("box"), Some(460.0), [1920.0, 1080.0], false), 460.0);
        assert!(guide_preview_width(shape("compact"), None, [1920.0, 1080.0], false) < 430.0);
    }
}
