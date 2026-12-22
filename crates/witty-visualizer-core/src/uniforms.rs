// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the shaders read: one std140 uniform block of thirteen `vec4` (208 bytes), and one texture.
//!
//! ```glsl
//! layout(std140) uniform Frame {
//!     vec4 iTimes;   // time, flow, dt, beatCount
//!     vec4 iBands;   // bass, mid, treble, level
//!     vec4 iStyle;   // intensity, calm (0 or 1), seed, beat
//!     vec4 iView;    // width, height, aspect, 0
//!     vec4 iPalA;    // cosine palette a + b * cos(2 pi (c t + d)), each rgb + 0
//!     vec4 iPalB;
//!     vec4 iPalC;
//!     vec4 iPalD;
//!     vec4 iBeats;   // seconds since the last four beats, newest first (60 when none)
//!     vec4 iParams[4]; // sixteen floats of per-effect settings (zeros for now)
//! };
//! uniform sampler2D iAudio; // 512 x 68, see crate::analysis
//! ```
//!
//! `iBeats` holds the beat ages, which `ripple` and `embers` need. `iParams` is the effect's own
//! settings, which no effect reads yet.
//!
//! The bytes are written one `f32` at a time with `to_le_bytes`: std140 is little endian on
//! every system that runs this, and nothing here needs `unsafe` or `repr(C)`.

use crate::analysis::AudioFrame;
use crate::palettes::PaletteOut;

/// Size of the block in bytes: thirteen `vec4`.
pub const UNIFORM_BYTES: usize = 208;
/// Where each `vec4` starts, in bytes.
pub mod offset {
    /// `iTimes`
    pub const TIMES: usize = 0;
    /// `iBands`
    pub const BANDS: usize = 16;
    /// `iStyle`
    pub const STYLE: usize = 32;
    /// `iView`
    pub const VIEW: usize = 48;
    /// `iPalA`
    pub const PAL_A: usize = 64;
    /// `iPalB`
    pub const PAL_B: usize = 80;
    /// `iPalC`
    pub const PAL_C: usize = 96;
    /// `iPalD`
    pub const PAL_D: usize = 112;
    /// `iBeats`
    pub const BEATS: usize = 128;
    /// `iParams[4]`: sixteen floats
    pub const PARAMS: usize = 144;
}

/// One frame's shader inputs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Uniforms {
    /// Seconds, slowed in calm mode and scaled by speed.
    pub time: f32,
    /// A phase that moves faster with louder music.
    pub flow: f32,
    /// Seconds since the last frame.
    pub dt: f32,
    /// Beats heard so far.
    pub beat_count: f32,
    /// Bass, 0 to 1.
    pub bass: f32,
    /// Mid, 0 to 1.
    pub mid: f32,
    /// Treble, 0 to 1.
    pub treble: f32,
    /// Overall level, 0 to 1.
    pub level: f32,
    /// How strongly it reacts.
    pub intensity: f32,
    /// Calm mode.
    pub calm: bool,
    /// A number that stays the same for one showing of an effect.
    pub seed: f32,
    /// 1 at a beat, falling away.
    pub beat: f32,
    /// Width of what is drawn, in pixels.
    pub width: f32,
    /// Height of what is drawn, in pixels.
    pub height: f32,
    /// The colour family, `a`, `b`, `c`, `d`.
    pub palette: [[f32; 3]; 4],
    /// Seconds since the last four beats, newest first.
    pub beat_ages: [f32; 4],
    /// The effect's own settings: sixteen floats, zeros for now.
    pub params: [f32; 16],
}

impl Uniforms {
    /// Takes the bands, the beat and the beat ages from what was heard.
    pub fn set_audio(&mut self, a: &AudioFrame) {
        self.bass = a.bass as f32;
        self.mid = a.mid as f32;
        self.treble = a.treble as f32;
        self.level = a.level as f32;
        self.beat = a.beat as f32;
        self.beat_count = a.beat_count as f32;
        self.beat_ages = a.beat_ages.map(|v| v as f32);
    }

    /// Takes the colour family.
    pub fn set_palette(&mut self, p: &PaletteOut) {
        self.palette = [p.a, p.b, p.c, p.d].map(|t| t.map(|v| v as f32));
    }

    /// Width over height (1 if there is no height).
    pub fn aspect(&self) -> f32 {
        if self.height > 0.0 { self.width / self.height } else { 1.0 }
    }

    /// The block, as the graphics card wants it.
    pub fn to_std140_bytes(&self) -> [u8; UNIFORM_BYTES] {
        let v = [
            [self.time, self.flow, self.dt, self.beat_count],
            [self.bass, self.mid, self.treble, self.level],
            [self.intensity, if self.calm { 1.0 } else { 0.0 }, self.seed, self.beat],
            [self.width, self.height, self.aspect(), 0.0],
            [self.palette[0][0], self.palette[0][1], self.palette[0][2], 0.0],
            [self.palette[1][0], self.palette[1][1], self.palette[1][2], 0.0],
            [self.palette[2][0], self.palette[2][1], self.palette[2][2], 0.0],
            [self.palette[3][0], self.palette[3][1], self.palette[3][2], 0.0],
            self.beat_ages,
            [self.params[0], self.params[1], self.params[2], self.params[3]],
            [self.params[4], self.params[5], self.params[6], self.params[7]],
            [self.params[8], self.params[9], self.params[10], self.params[11]],
            [self.params[12], self.params[13], self.params[14], self.params[15]],
        ];
        let mut out = [0u8; UNIFORM_BYTES];
        for (i, f) in v.iter().flatten().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
        }
        out
    }
}
