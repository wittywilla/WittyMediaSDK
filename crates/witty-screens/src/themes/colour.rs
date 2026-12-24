// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Colours as themes work with them: read, normalised to `#RRGGBB` or `#RRGGBBAA`, measured for
//! contrast (WCAG 2.2), mixed and moved in lightness. A theme sets a handful of colours and the
//! rest are worked out from them here: the hairlines from the text colour, the tints from the
//! accent, the accent as text from the accent and the surfaces it is read on, the outlines of
//! fields from the surfaces.

use regex_lite::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// Colour token to colour, each normalised.
pub type Palette = BTreeMap<String, String>;

/// Red, green and blue, 0 to 1.
pub(crate) type Rgb = [f64; 3];

/// The WCAG AA ratio for normal text.
pub const CONTRAST_AA: f64 = 4.5;

/// The ratio outlines of fields and switches need on every surface (WCAG 2.2, non-text contrast).
pub const CONTRAST_LINE: f64 = 3.0;

/// The dark label colour light accents get.
pub(crate) const INK: &str = "#0E1013";

/// How much of the accent its soft fill lays over a surface.
pub(crate) const ACCENT_SOFT_SHARE: f64 = 0.14;

static RGB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^rgba?\(\s*([0-9.]+)[\s,]+([0-9.]+)[\s,]+([0-9.]+)(?:[\s,/]+([0-9.]+%?))?\s*\)$").expect("the pattern is fixed")
});

/// A colour as themes keep it: `#RRGGBB`, or `#RRGGBBAA` when it says how see-through it is.
/// Reads `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `rgba()`, `transparent`, `black` and
/// `white`; nothing else is a colour.
pub fn normalise_colour(v: &str) -> Option<String> {
    let v = v.trim();
    match v.to_ascii_lowercase().as_str() {
        "transparent" => return Some("#00000000".into()),
        "black" => return Some("#000000".into()),
        "white" => return Some("#FFFFFF".into()),
        _ => {}
    }
    if let Some(hex) = v.strip_prefix('#') {
        if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let hex = hex.to_ascii_uppercase();
        let long = if hex.len() <= 4 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex };
        return Some(format!("#{long}"));
    }
    let m = RGB.captures(v)?;
    let mut out = String::from("#");
    for i in 1..=3 {
        let f: f64 = m[i].parse().ok()?;
        if f > 255.0 {
            return None;
        }
        out.push_str(&format!("{:02X}", f.round() as u8));
    }
    if let Some(a) = m.get(4) {
        let text = a.as_str();
        let mut a: f64 = text.trim_end_matches('%').parse().ok()?;
        if text.ends_with('%') {
            a /= 100.0;
        }
        out.push_str(&format!("{:02X}", (a.clamp(0.0, 1.0) * 255.0).round() as u8));
    }
    Some(out)
}

/// Whether a colour is exactly `#rrggbb`, the plain form a theme's seeds take.
pub fn is_plain_hex(v: &str) -> bool {
    v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// A colour's channels, ignoring how see-through it is.
pub(crate) fn rgb_of(c: &str) -> Option<Rgb> {
    let n = normalise_colour(c)?;
    let ch = |i: usize| u8::from_str_radix(&n[1 + 2 * i..3 + 2 * i], 16).ok().map(|v| f64::from(v) / 255.0);
    Some([ch(0)?, ch(1)?, ch(2)?])
}

/// A colour's channels when it is fully opaque.
pub(crate) fn opaque_rgb(c: &str) -> Option<Rgb> {
    let n = normalise_colour(c)?;
    if n.len() == 9 && !n[7..].eq_ignore_ascii_case("FF") {
        return None;
    }
    rgb_of(&n)
}

pub(crate) fn luminance(c: Rgb) -> f64 {
    let f = |v: f64| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

/// The WCAG contrast ratio of two opaque colours, 1 to 21; nothing when either isn't one.
pub fn contrast_ratio(a: &str, b: &str) -> Option<f64> {
    let (la, lb) = (luminance(opaque_rgb(a)?), luminance(opaque_rgb(b)?));
    Some((la.max(lb) + 0.05) / (la.min(lb) + 0.05))
}

/// Whether a page colour is dark: text goes lighter on it, not darker. A colour that isn't one
/// counts as dark.
pub fn is_dark(bg: &str) -> bool {
    opaque_rgb(bg).is_none_or(|c| luminance(c) < 0.2)
}

pub(crate) fn hex_of(c: Rgb) -> String {
    let mut out = String::from("#");
    for v in c {
        out.push_str(&format!("{:02X}", (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    }
    out
}

/// `a` mixed with `b`, `t` of the way to `b`, opaque.
pub(crate) fn mix_rgb(a: &str, b: &str, t: f64) -> Option<String> {
    let (ca, cb) = (rgb_of(a)?, rgb_of(b)?);
    Some(hex_of([0, 1, 2].map(|i| ca[i] * (1.0 - t) + cb[i] * t)))
}

/// `c`'s channels with an alpha.
pub(crate) fn with_alpha(c: &str, alpha: u8) -> Option<String> {
    let n = normalise_colour(c)?;
    Some(format!("{}{alpha:02X}", &n[..7]))
}

/// The text colour for a label on a filled colour: white when it reads, the dark ink when that
/// does (gold, green), else whichever reads better.
pub(crate) fn label_on(fill: &str) -> Option<String> {
    opaque_rgb(fill)?;
    let white = contrast_ratio("#FFFFFF", fill).unwrap_or(0.0);
    if white >= CONTRAST_AA {
        return Some("#FFFFFF".into());
    }
    let ink = contrast_ratio(INK, fill).unwrap_or(0.0);
    Some(if ink >= CONTRAST_AA || ink > white { INK } else { "#FFFFFF" }.into())
}

/// `c` moved in lightness, keeping its hue, until it reaches `need` on every colour of `on`:
/// lighter on a dark theme, darker on a light one.
pub(crate) fn readable_on(c: &str, on: &[String], need: f64, lighter: bool) -> Option<String> {
    let rgb = rgb_of(c)?;
    let (h, mut l, s) = to_hls(rgb);
    let mut cur = hex_of(rgb);
    for _ in 0..200 {
        cur = hex_of(from_hls(h, l, s));
        if on.iter().all(|x| contrast_ratio(&cur, x).is_none_or(|r| r >= need)) {
            return Some(cur);
        }
        l = if lighter { (l + 0.005).min(1.0) } else { (l - 0.005).max(0.0) };
    }
    Some(cur)
}

/// Hue, lightness and saturation, as Python's colorsys works them out.
pub(crate) fn to_hls([r, g, b]: Rgb) -> (f64, f64, f64) {
    let (maxc, minc) = (r.max(g.max(b)), r.min(g.min(b)));
    let l = (minc + maxc) / 2.0;
    if maxc == minc {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 { (maxc - minc) / (maxc + minc) } else { (maxc - minc) / (2.0 - maxc - minc) };
    let (rc, gc, bc) = ((maxc - r) / (maxc - minc), (maxc - g) / (maxc - minc), (maxc - b) / (maxc - minc));
    let h = if r == maxc {
        bc - gc
    } else if g == maxc {
        2.0 + rc - bc
    } else {
        4.0 + gc - rc
    };
    let mut h = (h / 6.0) % 1.0;
    if h < 0.0 {
        h += 1.0;
    }
    (h, l, s)
}

pub(crate) fn from_hls(h: f64, l: f64, s: f64) -> Rgb {
    if s == 0.0 {
        return [l, l, l];
    }
    let m2 = if l <= 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let m1 = 2.0 * l - m2;
    let v = |hue: f64| {
        let mut hue = hue % 1.0;
        if hue < 0.0 {
            hue += 1.0;
        }
        if hue < 1.0 / 6.0 {
            m1 + (m2 - m1) * hue * 6.0
        } else if hue < 0.5 {
            m2
        } else if hue < 2.0 / 3.0 {
            m1 + (m2 - m1) * (2.0 / 3.0 - hue) * 6.0
        } else {
            m1
        }
    };
    [v(h + 1.0 / 3.0), v(h), v(h - 1.0 / 3.0)]
}

/// A see-through shade: worked out from another colour, with an alpha.
struct Tint {
    name: &'static str,
    from: &'static str,
    alpha: u8,
}

/// The see-through shades and the alpha each has when the theme under them shows none of its own.
const TINTS: [Tint; 9] = [
    Tint { name: "border", from: "fg", alpha: 0x1A },
    Tint { name: "borderStrong", from: "fg", alpha: 0x33 },
    Tint { name: "hover", from: "fg", alpha: 0x12 },
    Tint { name: "pressed", from: "fg", alpha: 0x1F },
    Tint { name: "accentSoft", from: "accent", alpha: 0x24 },
    Tint { name: "accentLine", from: "accent", alpha: 0x73 },
    Tint { name: "okSoft", from: "ok", alpha: 0x21 },
    Tint { name: "warnSoft", from: "warn", alpha: 0x21 },
    Tint { name: "dangerSoft", from: "danger", alpha: 0x1C },
];

/// For each colour worked out from others, the colours it comes from.
pub const DERIVED_FROM: [(&str, &[&str]); 15] = [
    ("border", &["fg"]),
    ("borderStrong", &["fg"]),
    ("hover", &["fg"]),
    ("pressed", &["fg"]),
    ("accentSoft", &["accent"]),
    ("accentLine", &["accent"]),
    ("accentHover", &["accent"]),
    ("accentFg", &["accent"]),
    ("accentText", &["accent"]),
    ("focus", &["accentText"]),
    ("brandAccent", &["accentText"]),
    ("okSoft", &["ok"]),
    ("warnSoft", &["warn"]),
    ("dangerSoft", &["danger"]),
    ("controlLine", &["bg", "bg2", "bg3"]),
];

/// The opaque surfaces text is read on: bg, bg2 and bg3.
fn surfaces(pal: &Palette) -> Vec<String> {
    ["bg", "bg2", "bg3"].iter().filter_map(|k| pal.get(*k).filter(|c| opaque_rgb(c).is_some()).cloned()).collect()
}

/// How see-through `base` makes a shade of its source colour, when it is one (the high contrast
/// theme's hairlines are stronger); else the usual.
fn alpha_of(base: &Palette, t: &Tint) -> u8 {
    let (b, src) = (base.get(t.name).and_then(|c| normalise_colour(c)), base.get(t.from).and_then(|c| normalise_colour(c)));
    match (b, src) {
        (Some(b), Some(src)) if b.len() == 9 && b[..7].eq_ignore_ascii_case(&src[..7]) => {
            u8::from_str_radix(&b[7..], 16).unwrap_or(t.alpha)
        }
        _ => t.alpha,
    }
}

/// `over` with the colours worked out from it added: every colour of [`DERIVED_FROM`] whose
/// sources `over` changes (sets to something `base` doesn't have) and that `over` doesn't set
/// itself. `base` is the palette `over` is laid on: it gives the surfaces the accent as text must
/// be readable on, and how see-through the theme makes each shade. `over` itself is not changed;
/// the answer holds it and what was worked out, each normalised where it is a colour.
pub fn derive(base: &Palette, over: &Palette) -> Palette {
    let mut out = over.clone();
    if over.is_empty() {
        return out;
    }
    let mut pal = base.clone();
    pal.extend(out.iter().map(|(k, v)| (k.clone(), v.clone())));
    // A colour set to what it already is changes nothing, and derives nothing.
    let changed = |out: &Palette, k: &str| match out.get(k) {
        None => false,
        Some(v) => match (normalise_colour(v), base.get(k).and_then(|b| normalise_colour(b))) {
            (Some(a), Some(b)) => a != b,
            _ => true,
        },
    };
    let set = |out: &mut Palette, pal: &mut Palette, k: &str, v: Option<String>| {
        if let Some(v) = v.filter(|_| !over.contains_key(k)) {
            out.insert(k.into(), v.clone());
            pal.insert(k.into(), v);
        }
    };
    let get = |pal: &Palette, k: &str| pal.get(k).cloned().unwrap_or_default();
    let dark = is_dark(&get(&pal, "bg"));
    // In order: the accent as text before what follows it.
    if changed(&out, "accent") {
        let accent = get(&pal, "accent");
        set(&mut out, &mut pal, "accentFg", label_on(&accent));
        // Pointed at, the accent goes a step darker, or lighter where its label would no longer read.
        let label = get(&pal, "accentFg");
        let darker = mix_rgb(&accent, "#000000", 0.12);
        let reads = darker.as_deref().and_then(|d| contrast_ratio(&label, d)).is_none_or(|r| r >= CONTRAST_AA);
        set(&mut out, &mut pal, "accentHover", if reads { darker } else { mix_rgb(&accent, "#FFFFFF", 0.12) });
        // The accent as text also sits on its own soft fill (a selected row): the accent at 14%
        // over a surface.
        let mut on = surfaces(&pal);
        on.extend(surfaces(&pal).iter().filter_map(|s| mix_rgb(s, &accent, ACCENT_SOFT_SHARE)));
        set(&mut out, &mut pal, "accentText", readable_on(&accent, &on, CONTRAST_AA, dark));
    }
    if changed(&out, "accentText") {
        let text = pal.get("accentText").cloned();
        set(&mut out, &mut pal, "focus", text.clone());
        set(&mut out, &mut pal, "brandAccent", text);
    }
    for t in &TINTS {
        if changed(&out, t.from) {
            let v = with_alpha(&get(&pal, t.from), alpha_of(base, t));
            set(&mut out, &mut pal, t.name, v);
        }
    }
    // Outlines of fields: 3:1 on every surface and no stronger than that needs, the raised
    // surface moved until it reads.
    if changed(&out, "bg") || changed(&out, "bg2") || changed(&out, "bg3") {
        let line = readable_on(&get(&pal, "bg3"), &surfaces(&pal), CONTRAST_LINE, dark);
        set(&mut out, &mut pal, "controlLine", line);
    }
    out
}

/// A text colour a step stronger against its surface, for a screen across the room: toward white
/// on dark surfaces, toward black on light ones.
pub(crate) fn for_distance(fg: &str, bg: &str) -> String {
    let target = if is_dark(bg) { "#FFFFFF" } else { "#000000" };
    mix_rgb(fg, target, 0.1).unwrap_or_else(|| fg.into())
}

/// Two colours that are the same once normalised.
pub(crate) fn same_colour(a: &str, b: &str) -> bool {
    matches!((normalise_colour(a), normalise_colour(b)), (Some(x), Some(y)) if x == y)
}

/// Text that falls short of what it needs on a surface.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContrastIssue {
    /// The colour token used as text.
    pub text: String,
    /// The token it sits on.
    pub surface: String,
    /// The ratio, rounded to two places.
    pub ratio: f64,
    /// What it needs.
    pub need: f64,
}

/// The pairs held to AA: every kind of text on every surface, and the label on the accent.
fn contrast_pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    ["fg", "fg2", "fg3", "accentText", "brandAccent", "danger", "ok", "warn"]
        .into_iter()
        .flat_map(|t| ["bg", "bg2", "bg3"].map(move |s| (t, s)))
        .chain([("accentFg", "accent"), ("accentFg", "accentHover")])
}

/// The text and surface pairs in `colours` below AA. Pairs with a missing or see-through colour
/// are skipped. With `only`, a pair counts only when one of its tokens is in it (the tokens an
/// override changed).
pub fn check_contrast(colours: &Palette, only: Option<&Palette>) -> Vec<ContrastIssue> {
    let mut out = Vec::new();
    for (text, surface) in contrast_pairs() {
        if only.is_some_and(|o| !o.contains_key(text) && !o.contains_key(surface)) {
            continue;
        }
        let (Some(a), Some(b)) = (colours.get(text), colours.get(surface)) else { continue };
        if let Some(r) = contrast_ratio(a, b).filter(|r| *r < CONTRAST_AA) {
            out.push(ContrastIssue { text: text.into(), surface: surface.into(), ratio: (r * 100.0).round() / 100.0, need: CONTRAST_AA });
        }
    }
    out
}
