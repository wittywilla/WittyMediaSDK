// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Flashing can harm people with photosensitive epilepsy, so the picture goes through a
//! limiter that no effect can get around. WCAG 2.3.1 calls a change a flash only if it's a
//! pair of opposing swings of at least 10% of the maximum relative luminance (or the
//! equivalent in saturated red), and allows up to three a second.
//!
//! The guard keeps, for each tile of the screen, a memory of how dark that tile has lately
//! been. It may show at most the memory plus a small dead band, and the memory rises slowly.
//! Falling is free. So a swing inside any third of a second is at most
//! `dead_band + rise / 3`, and with the values below that is under 0.1: a change fast enough
//! to count as more than three flashes a second can't be large enough to count as a flash.
//!
//! The graphics card runs the same rule per tile (the module's `guard.json`); this is the same
//! sums, for checking the card's ([`crate::guard::Proof`]) and for tests. A change to the rule
//! goes to both. What this gives is the most a tile may show: the card shows less where tiles that
//! are held back differently meet, so that no edge can be seen between them.
//!
//! A saturated red counts as a flash far sooner than any other colour, so none leaves the guard at all
//! ([`without_pure_red`]).

/// How far a picture may jump, and how fast its memory rises.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GuardLimits {
    /// What the picture may show above its memory.
    pub dead_band: f64,
    /// How fast the memory rises, per second.
    pub rise: f64,
}

/// The standard limits.
pub const GUARD: GuardLimits = GuardLimits { dead_band: 0.04, rise: 0.15 };
/// The stricter limits of calm mode.
pub const GUARD_CALM: GuardLimits = GuardLimits { dead_band: 0.02, rise: 0.05 };

impl GuardLimits {
    /// The limits for calm mode or not.
    pub fn for_calm(calm: bool) -> Self {
        if calm { GUARD_CALM } else { GUARD }
    }
}

/// Relative luminance of a colour in screen values (0 to 1), with saturated red counted the
/// way the guideline counts it: a change of 20/320 in R - G - B is a flash, so it's scaled
/// to compare with the 0.1 for luminance.
pub fn flash_metric(r: f64, g: f64, b: f64) -> f64 {
    flash_metric_of_light([r, g, b].map(|v| v.max(0.0).powf(2.2)))
}

/// [`flash_metric`] of light (linear red, green and blue) rather than screen values: what a tile's
/// average is taken in, as the eye adds up light and not the numbers a screen is sent.
pub fn flash_metric_of_light([lr, lg, lb]: [f64; 3]) -> f64 {
    let lum = 0.2126 * lr + 0.7152 * lg + 0.0722 * lb;
    let sum = lr + lg + lb;
    let red = if sum > 0.0 && lr / sum >= 0.8 { (lr - lg - lb) * 1.6 } else { 0.0 };
    lum.max(red)
}

/// The most of a pixel's light that may be red when it leaves the guard. The guideline calls it a saturated red from 0.8.
pub const MOST_RED: f64 = 0.79;
/// Where a red that is too pure goes: a cool rose, of brightness 1.
const ROSE: [f64; 3] = [0.0, 1.0 / 0.8596, 2.0 / 0.8596];

/// What the guard's last pass makes of a pixel's light (linear red, green and blue): a saturated red goes towards a rose
/// that is as bright, just until it is none. So the brightness stays what it was, and as no pixel is a saturated red, no
/// average of pixels is: there is no red flash at any speed or in any shape.
pub fn without_pure_red(light: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = light;
    let over = r - MOST_RED * (r + g + b);
    if over <= 0.0 {
        return light;
    }
    let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let rose = ROSE.map(|v| v * lum);
    let by = over / (over + MOST_RED * (rose[1] + rose[2]));
    [0, 1, 2].map(|c| light[c] + (rose[c] - light[c]) * by)
}

/// [`without_pure_red`] for a pixel as it is shown, rounded away from red.
pub fn shown_without_pure_red(rgb: [u8; 3]) -> [u8; 3] {
    let light = rgb.map(|v| (f64::from(v) / 255.0).powf(2.2));
    let to = without_pure_red(light);
    if to == light {
        return rgb;
    }
    let [r, g, b] = to.map(|v| v.powf(1.0 / 2.2) * 255.0);
    let red = (r + 0.01).floor();
    [red, (g - 0.01).ceil().min(red), (b - 0.01).ceil().min(red)].map(|v| v as u8)
}

/// One tile's limiter.
#[derive(Debug, Clone)]
pub struct FlashGuard {
    memory: f64,
    /// What may show above the memory.
    pub dead_band: f64,
    /// How fast the memory rises, per second.
    pub rise: f64,
}

impl Default for FlashGuard {
    fn default() -> Self {
        Self::new(GUARD)
    }
}

impl FlashGuard {
    /// A guard with these limits.
    pub fn new(limits: GuardLimits) -> Self {
        Self { memory: 0.0, dead_band: limits.dead_band, rise: limits.rise }
    }

    /// Takes this frame's brightness and the seconds since the last, gives what to multiply
    /// its light by (1 when nothing needs holding back).
    pub fn step(&mut self, metric: f64, dt: f64) -> f64 {
        self.memory = metric.min(self.memory + self.rise * dt);
        let allowed = self.memory + self.dead_band;
        if metric > allowed { allowed / metric } else { 1.0 }
    }
}

/// WCAG's definition, for checking a recording of the screen: how many flashes (pairs of
/// opposing swings of at least 0.1, where the darker side is under 0.8) there are in the
/// worst second. Takes one brightness value per frame, with the frame times in seconds.
pub fn worst_flashes_per_second(values: &[f64], times: &[f64]) -> u32 {
    let Some(&first) = values.first() else { return 0 };
    let mut swings: Vec<f64> = vec![]; // when each swing finished
    let (mut low, mut high, mut dir) = (first, first, 0i32);
    let big = |a: f64, b: f64| (a - b).abs() >= 0.1 && a.min(b) < 0.8;
    for i in 1..values.len().min(times.len()) {
        let v = values[i];
        if dir >= 0 && v > high {
            high = v;
        }
        if dir <= 0 && v < low {
            low = v;
        }
        if dir >= 0 && big(high, v) && v < high {
            swings.push(times[i]);
            dir = -1;
            low = v;
        } else if dir <= 0 && big(low, v) && v > low {
            swings.push(times[i]);
            dir = 1;
            high = v;
        }
    }
    let mut worst = 0;
    for i in 0..swings.len() {
        let mut n = 0u32;
        let mut j = i;
        while j < swings.len() && swings[j] - swings[i] < 1.0 {
            n += 1;
            j += 1;
        }
        worst = worst.max(n / 2);
    }
    worst
}
