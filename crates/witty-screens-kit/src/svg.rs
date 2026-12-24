// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A scene as an SVG picture, so a page can be seen anywhere a browser is, with no graphics
//! card. It shows where everything goes; letter shapes are the browser's own. Every node carries
//! its ID in `data-node`, and only attributes are used, never styles, so it works under a strict
//! content security policy.

use std::{
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
};
use witty_screens::scene::{Align, Colour, Family, Paint, Piece, Pose, Scene, Scroller, View, When};

/// Draws a scene, `width` by `height` points of it, from the offset it is scrolled to. Two
/// pictures in one page need different names.
pub fn svg(name: &str, s: &Scene<'_>, view: &View, width: f32, height: f32, right_to_left: bool, text: &mut crate::Measure) -> String {
    let mut p = Painter { out: String::with_capacity(s.pieces.len() * 160), defs: String::new(), count: 0, rtl: right_to_left, name, text };
    let mut open: Option<usize> = None;
    for (at, piece) in s.pieces.iter().enumerate() {
        if piece.scroller != open {
            if open.is_some() {
                p.out.push_str("</g></g>");
            }
            if let Some(r) = piece.scroller.map(|i| &s.scrollers[i]) {
                p.scroller(r, view);
            }
            open = piece.scroller;
        }
        let turn = s.turns.iter().find(|t| (t.pieces[0]..t.pieces[1]).contains(&at));
        if let Some(t) = turn {
            // It stands by how far it is from the middle of its row, as the row is scrolled.
            let row = piece.scroller.map(|i| &s.scrollers[i]);
            let middle = row.map_or(0.0, |r| {
                let by = view.rows.get(r.node).copied().unwrap_or(0.0);
                r.rect.x + r.rect.w / 2.0 + if right_to_left { -by } else { by }
            });
            let pose = Pose::new(t.about.into(), t.tilt, t.flow, middle);
            let matrix = pose.matrix(piece.rect).map(|v| format!("{v:.4}")).join(" ");
            let seen = if t.shaded && at + 1 == t.pieces[1] { format!(" opacity=\"{:.3}\"", pose.turned) } else { String::new() };
            let _ = write!(p.out, "<g transform=\"matrix({matrix})\"{seen}>");
        }
        p.piece(piece);
        if turn.is_some() {
            p.out.push_str("</g>");
        }
    }
    if open.is_some() {
        p.out.push_str("</g></g>");
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 {} {width} {height}\" width=\"{width}\" height=\"{height}\" role=\"img\" aria-label=\"Preview\"><defs>{}</defs>{}</svg>",
        view.page, p.defs, p.out
    )
}

struct Painter<'a> {
    name: &'a str,
    /// What the layout measured with, so text breaks where the layout broke it.
    text: &'a mut crate::Measure,
    out: String,
    defs: String,
    count: usize,
    rtl: bool,
}

/// Text as XML holds it.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

/// A colour as two attributes: SVG's own way to say how much shows through.
fn ink(name: &str, c: Colour) -> String {
    let [r, g, b, a] = c.parts();
    let through = if a == 255 { String::new() } else { format!(" {name}-opacity=\"{:.3}\"", f32::from(a) / 255.0) };
    format!(" {name}=\"#{r:02x}{g:02x}{b:02x}\"{through}")
}

impl Painter<'_> {
    fn scroller(&mut self, r: &Scroller<'_>, view: &View) {
        self.count += 1;
        let (id, b) = (format!("{}-{}", self.name, self.count), r.rect);
        // Its height is let out a little, for the focus ring of what is in it.
        let _ = write!(
            self.defs,
            "<clipPath id=\"c{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
            b.x,
            b.y - 12.0,
            b.w,
            b.h + 24.0
        );
        let by = view.rows.get(r.node).copied().unwrap_or(0.0) * if self.rtl { 1.0 } else { -1.0 };
        let _ = write!(self.out, "<g clip-path=\"url(#c{id})\"><g transform=\"translate({by} 0)\">");
    }

    fn piece(&mut self, p: &Piece<'_>) {
        let r = p.rect;
        let when = match p.when {
            When::Always => "",
            When::Focused => " class=\"focused\"",
            When::Hovered => " class=\"hovered\"",
            When::Pressed => " class=\"pressed\"",
        };
        let part = if p.part.is_empty() { String::new() } else { format!(" data-part=\"{}\"", escape(p.part)) };
        let node = format!(" data-node=\"{}\"{part}{when}", escape(p.node));
        let place = format!("x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\"", r.x, r.y, r.w, r.h);
        let round = |c: f32| if c > 0.0 { format!(" rx=\"{:.1}\"", c.min(r.w / 2.0).min(r.h / 2.0)) } else { String::new() };
        match &p.paint {
            Paint::Box { fill, line, thick, corner } => {
                let fill = if fill.parts()[3] == 0 { " fill=\"none\"".into() } else { ink("fill", *fill) };
                if *thick > 0.0 {
                    let (h, i) = (thick / 2.0, r.inset(thick / 2.0));
                    let c = round((corner - h).max(0.0));
                    let _ = write!(
                        self.out,
                        "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\"{c}{fill}{} stroke-width=\"{thick}\"{node}/>",
                        i.x,
                        i.y,
                        i.w,
                        i.h,
                        ink("stroke", *line)
                    );
                } else {
                    let _ = write!(self.out, "<rect {place}{}{fill}{node}/>", round(*corner));
                }
            }
            Paint::Glow { colour } => {
                self.count += 1;
                let id = format!("{}-{}", self.name, self.count);
                let [.., strong] = colour.parts();
                let _ = write!(self.defs, "<radialGradient id=\"g{id}\">");
                for (at, share) in [(0.0, 1.0f32), (0.25, 0.78), (0.5, 0.4), (0.75, 0.11), (1.0, 0.0)] {
                    let part = Colour(colour.0 & !255 | (f32::from(strong) * share).round() as u32);
                    let stop = ink("stop-color", part).replace("stop-color-opacity", "stop-opacity");
                    let _ = write!(self.defs, "<stop offset=\"{at}\"{stop}/>");
                }
                let _ = write!(self.defs, "</radialGradient>");
                let _ = write!(self.out, "<rect {place} fill=\"url(#g{id})\"{node}/>");
            }
            Paint::Fade { from, to, down, corner } => {
                self.count += 1;
                let id = format!("{}-{}", self.name, self.count);
                let (from, to) = if self.rtl && !down { (to, from) } else { (from, to) };
                // What fades to nothing keeps its own colour on the way.
                let clear = |c: &Colour, other: &Colour| if c.parts()[3] == 0 { Colour(other.0 & !255) } else { *c };
                let end = if *down { "x2=\"0\" y2=\"1\"" } else { "x2=\"1\" y2=\"0\"" };
                let _ = write!(
                    self.defs,
                    "<linearGradient id=\"f{id}\" x1=\"0\" y1=\"0\" {end}><stop offset=\"0\"{}/><stop offset=\"1\"{}/></linearGradient>",
                    ink("stop-color", clear(from, to)).replace("stop-color-opacity", "stop-opacity"),
                    ink("stop-color", clear(to, from)).replace("stop-color-opacity", "stop-opacity"),
                );
                let _ = write!(self.out, "<rect {place}{} fill=\"url(#f{id})\"{node}/>", round(*corner));
            }
            Paint::Shape { path, fill, to, down, line, thick } => {
                let fill = match to {
                    None if fill.parts()[3] == 0 => " fill=\"none\"".into(),
                    None => ink("fill", *fill),
                    Some(to) => {
                        self.count += 1;
                        let id = format!("{}-{}", self.name, self.count);
                        let (x, y) = if *down { (0.0, r.h) } else { (r.w, 0.0) };
                        let stop = |c: Colour| ink("stop-color", c).replace("stop-color-opacity", "stop-opacity");
                        let _ = write!(
                            self.defs,
                            "<linearGradient id=\"f{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"0\" y1=\"0\" x2=\"{x:.1}\" y2=\"{y:.1}\"><stop offset=\"0\"{}/><stop offset=\"1\"{}/></linearGradient>",
                            stop(*fill),
                            stop(*to)
                        );
                        format!(" fill=\"url(#f{id})\"")
                    }
                };
                let line = if *thick > 0.0 { format!("{} stroke-width=\"{thick}\"", ink("stroke", *line)) } else { String::new() };
                let _ = write!(self.out, "<path transform=\"translate({:.1} {:.1})\" d=\"{path}\"{fill}{line}{node}/>", r.x, r.y);
            }
            Paint::Text { text, style, colour, lines, align } => {
                let all = crate::shown(self.text, text, style, r.w, *lines);
                let (x, anchor) = match (align, self.rtl) {
                    (Align::Centre, _) => (r.x + r.w / 2.0, "middle"),
                    (Align::Start, false) | (Align::End, true) => (r.x, "start"),
                    _ => (r.x + r.w, "end"),
                };
                let family = match style.family {
                    Family::Body => "body",
                    Family::Display => "display",
                    Family::Narrow => "narrow",
                    Family::Mono => "mono",
                    Family::Serif | Family::Book(_) => "serif",
                };
                let _ = write!(
                    self.out,
                    "<text xml:space=\"preserve\" font-size=\"{}\" font-weight=\"{}\" text-anchor=\"{anchor}\" font-family=\"{}, system-ui, sans-serif\" data-family=\"{family}\"{}{node}>",
                    style.size,
                    style.weight,
                    style.family.font(),
                    ink("fill", *colour)
                );
                for (i, l) in all.iter().enumerate() {
                    let y = r.y + style.line * i as f32 + (style.line + style.size * 0.72) / 2.0;
                    let _ = write!(self.out, "<tspan x=\"{x:.1}\" y=\"{y:.1}\">{}</tspan>", escape(l));
                }
                self.out.push_str("</text>");
            }
            Paint::Picture { url, corner, fill, .. } => {
                // No picture is fetched: each address has colours of its own.
                self.count += 1;
                let id = format!("{}-{}", self.name, self.count);
                let mut h = DefaultHasher::new();
                url.split(['?', '&']).next().hash(&mut h);
                let hue = h.finish() % 360;
                let _ = write!(
                    self.defs,
                    "<linearGradient id=\"f{id}\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"hsl({hue}, 38%, 34%)\"/><stop offset=\"1\" stop-color=\"hsl({}, 42%, 18%)\"/></linearGradient>",
                    (hue + 50) % 360
                );
                let see = if *fill { "" } else { " fill-opacity=\"0.5\"" };
                let _ = write!(self.out, "<rect {place}{} fill=\"url(#f{id})\"{see}{node}/>", round(*corner));
            }
            Paint::Icon { name, colour } => {
                let _ = write!(self.out, "<g{node}><title>{}</title>{}</g>", escape(name), glyph(name, r.x, r.y, r.w, *colour));
            }
            Paint::Code { value, .. } => {
                let side = r.w / 21.0;
                let mut h = DefaultHasher::new();
                value.hash(&mut h);
                let mut bits = h.finish() | 1;
                let mut path = String::new();
                for i in 0..21 * 21 {
                    let (x, y) = (i % 21, i / 21);
                    let corner = |x: i32, y: i32| (0..7).contains(&x) && (0..7).contains(&y);
                    let finder = [(x, y), (x - 14, y), (x, y - 14)].into_iter().find(|(x, y)| corner(*x, *y));
                    bits ^= bits << 13;
                    bits ^= bits >> 7;
                    bits ^= bits << 17;
                    let dark = finder
                        .map_or(bits & 1 == 1, |(x, y)| x == 0 || y == 0 || x == 6 || y == 6 || (2..5).contains(&x) && (2..5).contains(&y));
                    if dark {
                        let _ = write!(path, "M{:.1} {:.1}h{side:.1}v{side:.1}h-{side:.1}z", r.x + x as f32 * side, r.y + y as f32 * side);
                    }
                }
                let _ = write!(self.out, "<path d=\"{path}\" fill=\"#000\"{node}><title>A QR code (not a real one)</title></path>");
            }
            Paint::View { name, library } => {
                let says = match *name {
                    "key" => library,
                    "clock" => "20:00",
                    n => n,
                };
                let size = (r.h * 0.4).clamp(9.0, 28.0);
                let _ = write!(
                    self.out,
                    "<g{node}><rect {place} rx=\"4\" fill=\"#808080\" fill-opacity=\"0.18\" stroke=\"#808080\" stroke-dasharray=\"4 4\"/><text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{size}\" text-anchor=\"middle\" fill=\"#9a9a9a\" font-family=\"system-ui, sans-serif\">{}</text></g>",
                    r.x + r.w / 2.0,
                    r.y + r.h / 2.0 + size * 0.35,
                    escape(says)
                );
            }
        }
    }
}

/// An icon: those whose shape says something are drawn; for the rest a ring with its first
/// letter. The apps draw their own set.
fn glyph(name: &str, x: f32, y: f32, side: f32, c: Colour) -> String {
    // The catalogue's shapes, the ones every app draws.
    let path = witty_screens::catalogue::icon(name).map_or("", |i| i.path.as_str());
    let fill = ink("fill", c);
    let k = side / 24.0;
    if !path.is_empty() {
        return format!("<path transform=\"translate({x:.1} {y:.1}) scale({k:.3})\" fill-rule=\"evenodd\" d=\"{path}\"{fill}/>");
    }
    let first = name.chars().next().unwrap_or('?').to_uppercase();
    format!(
        "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"{:.1}\" fill=\"none\"{}/><text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{:.1}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\"{fill}>{first}</text>",
        x + side / 2.0,
        y + side / 2.0,
        side * 0.42,
        ink("stroke", c),
        x + side / 2.0,
        y + side * 0.66,
        side * 0.45,
    )
}
