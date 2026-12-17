// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The visualizer's pure maths, with no window, no graphics API and no sound device in it.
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
//! - [`rng`]: a small seedable random source, so tests are repeatable.
//!
//! The numbers mirror the TypeScript this was ported from (`f64` throughout), so the same
//! music gives the same picture on every system.

pub mod analysis;
pub mod budget;
pub mod cycle;
pub mod fft;
pub mod palettes;
pub mod rng;
pub mod safety;
pub mod settings;
pub mod tap;
pub mod uniforms;
