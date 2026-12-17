// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Colour families, as cosine palettes: `a + b * cos(2 * pi * (c * t + d))`.

use crate::rng::{Rng, XorShift64};
use serde::{Deserialize, Serialize};

/// One colour family. Each of `a`, `b`, `c`, `d` is a red, green, blue triple.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaletteDef {
    /// Its name.
    pub id: String,
    /// The middle.
    pub a: [f64; 3],
    /// The swing.
    pub b: [f64; 3],
    /// How fast it goes round.
    pub c: [f64; 3],
    /// Where it starts.
    pub d: [f64; 3],
}

impl PaletteDef {
    /// The family used when there are none: a rainbow.
    pub fn rainbow() -> Self {
        Self { id: "rainbow".into(), a: [0.5; 3], b: [0.48; 3], c: [1.0; 3], d: [0.0, 0.33, 0.67] }
    }
}

/// A colour family made from one colour (the theme's accent, as `#rrggbb`, the `#` optional):
/// the accent at its middle, swinging a little lighter and darker with the music, with a
/// slight shift of hue so the effects keep their depth. `None` for anything that isn't a colour.
pub fn accent_palette(hex: &str) -> Option<PaletteDef> {
    let h = hex.trim();
    let h = h.strip_prefix('#').unwrap_or(h);
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let chan = |i: usize| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).map(|v| f64::from(v) / 255.0).ok();
    let rgb = [chan(0)?, chan(1)?, chan(2)?];
    Some(PaletteDef {
        id: "theme".into(),
        a: rgb.map(|v| 0.1 + 0.5 * v),
        b: rgb.map(|v| 0.08 + 0.3 * v),
        c: [1.0, 1.0, 1.0],
        d: [0.0, 0.06, 0.12],
    })
}

/// The four triples handed to the shaders.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PaletteOut {
    /// The middle.
    pub a: [f64; 3],
    /// The swing.
    pub b: [f64; 3],
    /// How fast it goes round.
    pub c: [f64; 3],
    /// Where it starts.
    pub d: [f64; 3],
}

/// Moves between colour families with the music: a new one every so many beats, or after a
/// while without any, always as a slow blend. Calm mode moves less often.
#[derive(Debug, Clone)]
pub struct Palettes<R: Rng = XorShift64> {
    list: Vec<PaletteDef>,
    from: usize,
    to: usize,
    t: f64,
    beats_at_change: u32,
    since: f64,
    rng: R,
    /// The blend now.
    pub out: PaletteOut,
}

impl Palettes<XorShift64> {
    /// With a repeatable choice of families.
    pub fn seeded(list: Vec<PaletteDef>, seed: u64) -> Self {
        Self::new(list, XorShift64::new(seed))
    }
}

impl<R: Rng> Palettes<R> {
    /// Starts on one of `list` (a rainbow if it is empty), picked with `rng`.
    pub fn new(mut list: Vec<PaletteDef>, mut rng: R) -> Self {
        if list.is_empty() {
            list.push(PaletteDef::rainbow());
        }
        let first = ((rng.next_f64() * list.len() as f64).floor() as usize).min(list.len() - 1);
        let mut p = Self { list, from: first, to: first, t: 1.0, beats_at_change: 0, since: 0.0, rng, out: PaletteOut::default() };
        p.blend();
        p
    }

    fn blend(&mut self) {
        let k = self.t * self.t * (3.0 - 2.0 * self.t);
        let (f, t) = (&self.list[self.from], &self.list[self.to]);
        let mix = |a: &[f64; 3], b: &[f64; 3]| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k);
        self.out = PaletteOut { a: mix(&f.a, &t.a), b: mix(&f.b, &t.b), c: mix(&f.c, &t.c), d: mix(&f.d, &t.d) };
    }

    /// Moves on by `dt` seconds, with the beats heard so far.
    pub fn step(&mut self, dt: f64, beat_count: u32, calm: bool) {
        self.since += dt;
        let every_beats = if calm { 64 } else { 24 };
        let every_sec = if calm { 60.0 } else { 25.0 };
        if self.t >= 1.0 && (beat_count.saturating_sub(self.beats_at_change) >= every_beats || self.since >= every_sec) {
            self.beats_at_change = beat_count;
            self.since = 0.0;
            self.from = self.to;
            let mut n = self.to;
            for _ in 0..8 {
                if n != self.to {
                    break;
                }
                n = ((self.rng.next_f64() * self.list.len() as f64).floor() as usize).min(self.list.len() - 1);
            }
            self.to = n;
            self.t = 0.0;
        }
        if self.t < 1.0 {
            self.t = (self.t + dt / if calm { 6.0 } else { 2.5 }).min(1.0);
            self.blend();
        }
    }
}
