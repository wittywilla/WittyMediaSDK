// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How things move, how high they stand and how a part that is still coming looks: the `motion`,
//! `elevation` and `loading` tables of the catalogue's theme, the same in every app. A person who
//! asked for less motion gets none of it moving.

use crate::catalogue::theme;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// One way something moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Motion {
    /// How long it takes, in milliseconds. 0: at once.
    pub ms: u32,
    /// How it speeds up and slows down: the two handles of a cubic Bézier curve, x1, y1, x2, y2.
    pub curve: [f32; 4],
    /// How far it slides while it comes, in points.
    #[serde(default)]
    pub slide: f32,
    /// How large it is as it starts, of its own size.
    #[serde(default = "one")]
    pub scale: f32,
    /// With less motion it still fades, in this many milliseconds: a change with no sign of it is
    /// missed. 0: at once.
    #[serde(default)]
    pub still_ms: u32,
}

/// One height a surface stands at, as its shadow.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Elevation {
    /// How far down the shadow falls, in points.
    pub y: f32,
    /// How soft it is, in points.
    pub blur: f32,
    /// How dark it is on a dark theme and on a light one, 0 to 1 of black.
    pub alpha: [f32; 2],
}

/// How the place of a part that is still coming looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Loading {
    /// How long one pulse takes, there and back, in milliseconds. 0: it doesn't pulse.
    pub ms: u32,
    /// How much of the placeholder is seen at the pulse's low and high, 0 to 1.
    pub from: f32,
    /// The high.
    pub to: f32,
    /// A part that comes sooner than this many milliseconds shows no placeholder at all.
    pub after_ms: u32,
}

fn one() -> f32 {
    1.0
}

#[derive(Deserialize)]
struct Tables {
    motion: BTreeMap<String, Motion>,
    elevation: BTreeMap<String, Elevation>,
    loading: Loading,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let t = theme();
    let read = |key: &str| t[key].clone();
    serde_json::from_value(serde_json::json!({"motion": read("motion"), "elevation": read("elevation"), "loading": read("loading")}))
        .unwrap_or_else(|e| panic!("catalogue/theme.json: {e}"))
});

/// How something moves: `press`, `focus`, `reveal`, `page`, `layer`, `toast`, `backdrop`, `hero` or `value`. The
/// table is written from the server's design tokens by `scripts/motion.py`. One there is no such
/// way for, and any but its fade when `reduce` is set, is at once.
pub fn motion(name: &str, reduce: bool) -> Motion {
    let m = TABLES.motion.get(name).copied().unwrap_or(Motion { scale: 1.0, ..Motion::default() });
    if reduce { Motion { ms: m.still_ms, slide: 0.0, scale: 1.0, ..m } } else { m }
}

/// The shadow of a surface: `raised`, `layer` or `toast`. Anything else lies flat.
pub fn elevation(name: &str) -> Elevation {
    TABLES.elevation.get(name).copied().unwrap_or_default()
}

/// How a placeholder pulses: not at all when `reduce` is set.
pub fn loading(reduce: bool) -> Loading {
    let l = TABLES.loading;
    if reduce { Loading { ms: 0, from: l.to, ..l } } else { l }
}

impl Loading {
    /// How much of a placeholder is seen `at` milliseconds in, 0 to 1.
    pub fn seen(&self, at: f64) -> f32 {
        if self.ms == 0 {
            return self.to;
        }
        let f = (at / f64::from(self.ms)).fract();
        let wave = 0.5 - 0.5 * (f * std::f64::consts::TAU).cos();
        self.from + (self.to - self.from) * wave as f32
    }
}

impl Motion {
    /// How far along it is, 0 to 1, when `f` of its time has gone by.
    pub fn at(&self, f: f32) -> f32 {
        if self.ms == 0 || f >= 1.0 {
            return 1.0;
        }
        let f = f.max(0.0);
        let [x1, y1, x2, y2] = self.curve;
        let along = |a: f32, b: f32, t: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..24 {
            let mid = (lo + hi) / 2.0;
            if along(x1, x2, mid) < f { lo = mid } else { hi = mid }
        }
        along(y1, y2, (lo + hi) / 2.0)
    }
}
