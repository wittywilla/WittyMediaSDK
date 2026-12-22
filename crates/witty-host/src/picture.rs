// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The made-up pictures of the test library, which a view asks for with the bridge's `image`.

/// How long the address of a picture is good for.
pub const LASTS: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// The widest picture a view may ask for.
pub const MAX_WIDTH: i64 = 4096;

/// The shapes: width and height of the picture at its natural size.
fn natural(kind: &str) -> (i64, i64) {
    match kind {
        "backdrop" => (1280, 720),
        "thumbnail" => (200, 200),
        "logo" => (800, 300),
        _ => (600, 900),
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A picture as SVG, never wider than the natural one.
pub fn svg(title: &str, id: &str, kind: &str, width: Option<i64>, person: &str) -> String {
    let (nw, nh) = natural(kind);
    let w = width.unwrap_or(nw).clamp(1, nw);
    let h = (nh * w / nw).max(1);
    let hue = id.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b))) % 360;
    let (title, person) = (escape(title), escape(person));
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {nw} {nh}"><title>{title}</title><desc>Made up, for {person}</desc><rect width="{nw}" height="{nh}" fill="hsl({hue} 45% 35%)"/><text x="{x}" y="{y}" fill="white" font-family="sans-serif" font-size="{fs}" text-anchor="middle">{title}</text></svg>"#,
        x = nw / 2,
        y = nh / 2,
        fs = nw / 14
    )
}

/// The made-up motion clip every photo of the test library has: a 64 by 64 video of one colour,
/// 0.3 seconds, without sound (H.264 in MP4, made once with ffmpeg and kept as these bytes).
pub const CLIP: &[u8] = include_bytes!("motion.mp4");

/// Whether an item of this kind has a motion clip in the test library: its photos do (live
/// photos), nothing else.
pub fn has_motion(kind: &str) -> bool {
    kind == "photo"
}
