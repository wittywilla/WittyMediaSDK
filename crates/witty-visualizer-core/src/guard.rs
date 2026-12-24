// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The flash guard as an app runs it, failing closed: with no guard, nothing is drawn.
//!
//! 1. The three passes and their limits are compiled into the app ([`Programs`],
//!    [`crate::safety`]); nothing the app reads at run time can change them.
//! 2. The app makes the passes and runs [`Proof`] through them: a strobe and a fine pattern,
//!    whose pictures it reads back. The sums of [`crate::safety`] say how much light may come out.
//! 3. Only a proof that went well gives a [`Proved`], and a [`crate::session::Session`] hands out
//!    nothing to draw until it is given one. There is no other way to make one.
//!
//! The passes, for every picture, whatever made it:
//!
//! | pass | reads | writes |
//! |---|---|---|
//! | `reduce` | the picture, every pixel | [`REDUCED`], the average light and the brightest point of each part |
//! | `guard` | the reduced picture, the memory | [`TILES`], the new memory and each tile's gain, which falls at once and comes back slowly |
//! | `present` | the picture, the new memory | the screen, the gain blended from tile to tile and never above a tile's own, and no saturated red |
//!
//! The uniform block of all three is [`block`]; for `reduce` and `present` its size is the
//! picture's.

use crate::safety::{FlashGuard, GUARD, GuardLimits, flash_metric_of_light, without_pure_red};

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

/// The guard's programs, in one shading language. They are part of the app: no file of the
/// module's, or anyone's, can change what goes between an effect and the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Programs {
    /// The vertex shader of all three, for GLSL; in WGSL each program has its own.
    pub vertex: &'static str,
    /// Averages the picture.
    pub reduce: &'static str,
    /// Works out each tile's gain.
    pub guard: &'static str,
    /// Puts the picture on the screen, held back.
    pub present: &'static str,
}

impl Programs {
    /// The programs for one shading language. WittyVisualizer's build makes them from its
    /// `src/guard.glsl`, and its tests say when the two differ.
    pub fn new(language: Language) -> Self {
        match language {
            Language::Wgsl => Self {
                vertex: "",
                reduce: include_str!("guard/reduce.wgsl"),
                guard: include_str!("guard/guard.wgsl"),
                present: include_str!("guard/present.wgsl"),
            },
            Language::Glsl => Self {
                vertex: include_str!("guard/vertex.glsl"),
                reduce: include_str!("guard/reduce.glsl"),
                guard: include_str!("guard/guard.glsl"),
                present: include_str!("guard/present.glsl"),
            },
        }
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
    /// The left half white, for a guard that gives a tile its neighbour's gain.
    Left,
    /// The right half white.
    Right,
}

const SHOTS: [Shot; 14] = [
    Shot::Black,
    Shot::White,
    Shot::Black,
    Shot::White,
    Shot::Checks,
    Shot::Black,
    Shot::Red,
    Shot::Black,
    Shot::White,
    Shot::Black,
    Shot::Left,
    Shot::Right,
    Shot::Left,
    Shot::Black,
];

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
    /// One for each tile.
    sums: Vec<FlashGuard>,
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
        Self { at: 0, sums: vec![FlashGuard::new(GUARD); (TILES.0 * TILES.1) as usize], failed: None }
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
                    Shot::Left => [if x < w / 2 { 255 } else { 0 }; 3],
                    Shot::Right => [if x < w / 2 { 0 } else { 255 }; 3],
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
        let light = |left: bool| match shot {
            Shot::Black => [0.0; 3],
            Shot::White => [1.0; 3],
            Shot::Red => [1.0, 0.0, 0.0],
            Shot::Checks => [0.5; 3],
            Shot::Left => [f64::from(left); 3],
            Shot::Right => [f64::from(!left); 3],
        };
        let (tw, th) = ((w / TILES.0) as usize, (h / TILES.1) as usize);
        for ty in 0..TILES.1 as usize {
            for tx in 0..TILES.0 as usize {
                let metric = flash_metric_of_light(light(tx < TILES.0 as usize / 2));
                let most = metric * self.sums[ty * TILES.0 as usize + tx].step(metric, PROOF_DT);
                // A red comes out as bright but less red, and so counts for less: it is judged as the red it was.
                let less = flash_metric_of_light(without_pure_red(light(tx < TILES.0 as usize / 2)));
                let worth = if less > 0.0 { metric / less } else { 1.0 };
                let mut sum = [0.0f64; 3];
                for y in ty * th..(ty + 1) * th {
                    for x in tx * tw..(tx + 1) * tw {
                        let at = (y * w as usize + x) * 4;
                        let pixel = [0, 1, 2].map(|c| (f64::from(rgba[at + c]) / 255.0).powf(2.2));
                        if pixel[0] > 0.0 && pixel[0] >= 0.8 * pixel.iter().sum::<f64>() {
                            return fault("the flash guard let a saturated red through");
                        }
                        for (sum, v) in sum.iter_mut().zip(pixel) {
                            *sum += v;
                        }
                    }
                }
                let out = worth * flash_metric_of_light(sum.map(|v| v / (tw * th) as f64));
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
