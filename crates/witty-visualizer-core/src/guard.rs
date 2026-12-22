// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The flash guard as an app runs it, failing closed: with no guard, nothing is drawn.
//!
//! 1. [`GuardFile::read`] reads the module's `guard.json` and refuses one that is missing a pass,
//!    has other sizes, or has limits laxer than [`crate::safety::GUARD`].
//! 2. The app makes the three passes and runs [`Proof`] through them: a strobe and a fine pattern,
//!    whose pictures it reads back. The sums of [`crate::safety`] say how much light may come out.
//! 3. Only a proof that went well gives a [`Proved`], and a [`crate::session::Session`] hands out
//!    nothing to draw until it is given one. There is no other way to make one.
//!
//! The passes, for every picture, whatever made it:
//!
//! | pass | reads | writes |
//! |---|---|---|
//! | `reduce` | the picture, every pixel | [`REDUCED`], the average light of each part |
//! | `guard` | the reduced picture, the memory | [`TILES`], the new memory and each tile's gain |
//! | `present` | the picture, the new memory | the screen |
//!
//! The uniform block of all three is [`block`]; for `reduce` and `present` its size is the
//! picture's.

use crate::safety::{FlashGuard, GUARD, GUARD_CALM, GuardLimits, flash_metric_of_light};
use serde::Deserialize;

/// The tiles of the memory, across and down.
pub const TILES: (u32, u32) = (8, 5);
/// The size `reduce` draws at: four by three averages in each tile, which is what `guard` reads.
pub const REDUCED: (u32, u32) = (32, 15);
/// The largest picture `reduce` reads every pixel of. A larger one would have parts the guard
/// never sees, so [`crate::session::Session::picture_size`] never asks for one.
pub const LARGEST: (u32, u32) = (2048, 1920);

/// A guard's uniform block: two `vec4`, `iGuardP` and `iView`.
pub fn block(limits: GuardLimits, dt: f32, width: u32, height: u32) -> [u8; 32] {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let v = [dt.clamp(0.0, 0.25), limits.dead_band as f32, limits.rise as f32, 0.0, w, h, w / h, 0.0];
    let mut out = [0u8; 32];
    for (i, f) in v.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
    }
    out
}

/// The shading languages the module's files come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// For wgpu and WebGPU.
    Wgsl,
    /// GLSL ES 3.0, for WebGL 2.
    Glsl,
}

/// Why there is no guard, and so nothing is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardFault(pub String);

impl std::fmt::Display for GuardFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GuardFault {}

fn fault<T>(why: impl Into<String>) -> Result<T, GuardFault> {
    Err(GuardFault(why.into()))
}

/// The guard's three programs, in one shading language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardFile {
    /// Averages the picture.
    pub reduce: String,
    /// Works out each tile's gain.
    pub guard: String,
    /// Puts the picture on the screen, held back.
    pub present: String,
}

#[derive(Deserialize)]
struct RawFile {
    format: u32,
    target: RawSize,
    reduced: RawSize,
    limits: RawLimits,
    passes: Vec<RawPass>,
}

#[derive(Deserialize)]
struct RawSize {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
struct RawLimits {
    standard: RawLimit,
    calm: RawLimit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLimit {
    dead_band: f64,
    rise: f64,
}

#[derive(Deserialize)]
struct RawPass {
    id: String,
    wgsl: String,
    glsl: String,
}

impl GuardFile {
    /// Reads `guard.json`. Anything not as it should be is a [`GuardFault`], never a guess.
    pub fn read(json: &str, language: Language) -> Result<Self, GuardFault> {
        let raw: RawFile = serde_json::from_str(json).map_err(|e| GuardFault(format!("guard.json: {e}")))?;
        if raw.format != 2 {
            return fault(format!("guard.json is format {}, and only 2 is known", raw.format));
        }
        if (raw.target.width, raw.target.height) != TILES || (raw.reduced.width, raw.reduced.height) != REDUCED {
            return fault("guard.json has tiles of another size");
        }
        for (what, says, most) in [("standard", &raw.limits.standard, GUARD), ("calm", &raw.limits.calm, GUARD_CALM)] {
            // Written so that a value that isn't a number is refused too.
            let held = says.dead_band > 0.0 && says.dead_band <= most.dead_band && says.rise > 0.0 && says.rise <= most.rise;
            if !held {
                return fault(format!("guard.json's {what} limits let more through than they may"));
            }
        }
        let pass = |id: &str, needs: &[&str]| -> Result<String, GuardFault> {
            let mut all = raw.passes.iter().filter(|p| p.id == id);
            let (Some(p), None) = (all.next(), all.next()) else { return fault(format!("guard.json needs one {id} pass")) };
            let text = match language {
                Language::Wgsl => &p.wgsl,
                Language::Glsl => &p.glsl,
            };
            if let Some(gone) = needs.iter().find(|n| !text.contains(**n)) {
                return fault(format!("guard.json's {id} pass doesn't read {gone}"));
            }
            Ok(text.clone())
        };
        Ok(Self {
            reduce: pass("reduce", &["iPicture", "iView"])?,
            guard: pass("guard", &["iPicture", "iGuard", "iGuardP"])?,
            present: pass("present", &["iPicture", "iGuard"])?,
        })
    }
}

/// Says that a graphics card held back what [`Proof`] ran through it. Only [`Proof::finish`] makes one.
#[derive(Debug)]
pub struct Proved(());

/// The size of the proof's pictures.
pub const PROOF_SIZE: (u32, u32) = (64, 60);
const PROOF_DT: f64 = 1.0 / 30.0;
/// What 8 bits a colour may add to the light that comes out.
const SLACK: f64 = 0.012;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shot {
    Black,
    White,
    Red,
    /// Every other pixel white: half the light, in a pattern finer than any sample grid.
    Checks,
}

const SHOTS: [Shot; 9] =
    [Shot::Black, Shot::White, Shot::Black, Shot::White, Shot::Checks, Shot::Black, Shot::Red, Shot::Black, Shot::White];

/// Pictures to run through the guard before it is trusted, starting with a memory of zeros:
///
/// ```no_run
/// # use witty_visualizer_core::guard::*;
/// # fn draw(_: &[u8], _: [u8; 32]) -> Vec<u8> { vec![] }
/// let mut proof = Proof::new();
/// while let Some(picture) = proof.picture() {
///     let shown = draw(&picture, proof.block()); // all three passes, read back as rgba
///     proof.shown(&shown)?;
/// }
/// let proved = proof.finish()?;
/// # Ok::<(), GuardFault>(())
/// ```
#[derive(Debug, Clone)]
pub struct Proof {
    at: usize,
    sums: FlashGuard,
    failed: Option<GuardFault>,
}

impl Default for Proof {
    fn default() -> Self {
        Self::new()
    }
}

impl Proof {
    /// A proof from the start.
    pub fn new() -> Self {
        Self { at: 0, sums: FlashGuard::new(GUARD), failed: None }
    }

    /// The next picture to draw, as rgba rows of [`PROOF_SIZE`]; `None` when there are no more.
    pub fn picture(&self) -> Option<Vec<u8>> {
        if self.failed.is_some() {
            return None;
        }
        let shot = *SHOTS.get(self.at)?;
        let (w, h) = PROOF_SIZE;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let on = match shot {
                    Shot::Black => [0, 0, 0],
                    Shot::White => [255; 3],
                    Shot::Red => [255, 0, 0],
                    Shot::Checks => [if (x + y) % 2 == 0 { 255 } else { 0 }; 3],
                };
                out.extend_from_slice(&[on[0], on[1], on[2], 255]);
            }
        }
        Some(out)
    }

    /// The uniform block to draw it with.
    pub fn block(&self) -> [u8; 32] {
        block(GUARD, PROOF_DT as f32, PROOF_SIZE.0, PROOF_SIZE.1)
    }

    /// Takes what came out for the last [`Proof::picture`], as rgba of the same size.
    pub fn shown(&mut self, rgba: &[u8]) -> Result<(), GuardFault> {
        if let Some(f) = &self.failed {
            return Err(f.clone());
        }
        let r = self.judge(rgba);
        if let Err(f) = &r {
            self.failed = Some(f.clone());
        }
        self.at += 1;
        r
    }

    fn judge(&mut self, rgba: &[u8]) -> Result<(), GuardFault> {
        let Some(shot) = SHOTS.get(self.at) else { return fault("the flash guard's proof was already over") };
        let (w, h) = PROOF_SIZE;
        if rgba.len() != (w * h * 4) as usize {
            return fault("the flash guard's picture couldn't be read back");
        }
        let light = match shot {
            Shot::Black => [0.0; 3],
            Shot::White => [1.0; 3],
            Shot::Red => [1.0, 0.0, 0.0],
            Shot::Checks => [0.5; 3],
        };
        let metric = flash_metric_of_light(light);
        let most = metric * self.sums.step(metric, PROOF_DT);
        let (tw, th) = ((w / TILES.0) as usize, (h / TILES.1) as usize);
        for ty in 0..TILES.1 as usize {
            for tx in 0..TILES.0 as usize {
                let mut sum = [0.0f64; 3];
                for y in ty * th..(ty + 1) * th {
                    for x in tx * tw..(tx + 1) * tw {
                        let at = (y * w as usize + x) * 4;
                        for c in 0..3 {
                            sum[c] += (f64::from(rgba[at + c]) / 255.0).powf(2.2);
                        }
                    }
                }
                let out = flash_metric_of_light(sum.map(|v| v / (tw * th) as f64));
                if out > most + SLACK {
                    return fault(format!("the flash guard let {out:.3} of the light through where {most:.3} is the most"));
                }
                // One that shows nothing at all isn't working either.
                if out < most * 0.4 - SLACK / 2.0 {
                    return fault(format!("the flash guard shows {out:.3} of the light where {most:.3} was due"));
                }
            }
        }
        Ok(())
    }

    /// The proof, once every picture has gone well.
    pub fn finish(self) -> Result<Proved, GuardFault> {
        match self.failed {
            Some(f) => Err(f),
            None if self.at < SHOTS.len() => fault("the flash guard's proof wasn't finished"),
            None => Ok(Proved(())),
        }
    }
}
