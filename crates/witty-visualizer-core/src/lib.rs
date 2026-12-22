// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Everything the visualizer decides, with no window, no graphics API and no sound device in it.
//!
//! Apps run the effects themselves and the visualizer module ships data only; this crate is
//! what every app shares so that they all hear, decide and limit flashing the same way:
//!
//! - [`analysis`] and [`fft`]: turns the last moment of sound into bands, beats and the
//!   512 x 68 `iAudio` texture rows.
//! - [`safety`]: the flash guard that no effect can get around, and the WCAG flash counter.
//! - [`budget`]: holds the frame rate by drawing fewer pixels first, then fewer frames.
//! - [`cycle`]: which effect comes next.
//! - [`palettes`]: colour families that move with the beat.
//! - [`settings`]: the settings model and its clamps.
//! - [`uniforms`]: the one std140 uniform block the shaders read.
//! - [`tap`]: a non-blocking ring of the newest samples, and the pattern heard when the
//!   sound can't be read.
//! - [`session`]: one showing: which effect, listening, the clock, when to draw and when to stop.
//! - [`guard`]: the module's flash guard file, and the proof a graphics card has to give before
//!   anything is drawn with it.
//! - [`stage`]: the session with its controls: commands, keys, remote and controller, sheets,
//!   notices, what is said aloud.
//! - [`look`]: the controls as a list of boxes, words and icons with their places, the same on
//!   every system; [`icons`] and [`words`] are what it draws and says.
//! - [`effect_file`]: reads and checks an effect someone adds.
//! - [`rng`]: a small seedable random source, so tests are repeatable.
//!
//! The numbers mirror the TypeScript this was ported from (`f64` throughout), so the same
//! music gives the same picture on every system.

pub mod analysis;
pub mod budget;
pub mod cycle;
pub mod effect_file;
pub mod fft;
pub mod guard;
pub mod icons;
pub mod look;
pub mod palettes;
pub mod rng;
pub mod safety;
pub mod session;
pub mod settings;
pub mod stage;
pub mod tap;
pub mod uniforms;
pub mod words;
