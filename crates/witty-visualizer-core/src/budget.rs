// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Holds the frame rate: fewer pixels first, and fewer frames only when that isn't enough.
//!
//! It watches the time between frames rather than the time a frame takes, as that's the
//! only measure every graphics driver gives honestly.
//!
//! A client on a weak graphics card may also ask for the history rows to be updated less
//! often ([`Budget::reduce_history`]) before it gives up frames; the budget only keeps that
//! state, so the client decides when.

use serde::{Deserialize, Serialize};

/// Where the picture is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// The player's own place for it, where the artwork goes: as fast as the screen goes.
    #[default]
    Panel,
    /// The whole screen: as fast as the screen goes.
    Full,
    /// The thumbnail: capped at 20 frames a second.
    Mini,
}

/// The resolutions to choose from: 0 adapts by itself, the rest are shares of full resolution.
pub const SCALE_CHOICES: [f64; 5] = [0.0, 1.0, 0.75, 0.5, 0.33];
/// After this many seconds of paused or ended music, the picture is drawn at [`QUIET_FPS`].
pub const QUIET_AFTER: f64 = 3.0;
/// Frames a second while it is quiet.
pub const QUIET_FPS: f64 = 5.0;
/// The most the history update is slowed: one row in this many frames' worth of rate.
pub const MAX_HISTORY_DIVISOR: u32 = 4;

/// The frame budget.
#[derive(Debug, Clone)]
pub struct Budget {
    /// The share of full resolution (linear) being drawn now.
    pub scale: f64,
    /// The least seconds between frames, 0 for as fast as the screen goes.
    pub frame_gap: f64,
    /// Frames a second, measured over the last second or so.
    pub fps: f64,
    avg: f64,
    held: f64,
    calm_for: f64,
    patience: f64,
    rose: bool,
    counted: u32,
    counted_for: f64,
    floor: f64,
    ceiling: f64,
    history_divisor: u32,
}

impl Budget {
    /// Starts at `start`, never below `floor` or above `ceiling`.
    pub fn new(start: f64, floor: f64, ceiling: f64) -> Self {
        Self {
            scale: start,
            frame_gap: 0.0,
            fps: 0.0,
            avg: 1.0 / 60.0,
            held: 0.0,
            calm_for: 0.0,
            patience: 6.0,
            rose: false,
            counted: 0,
            counted_for: 0.0,
            floor,
            ceiling,
            history_divisor: 1,
        }
    }

    /// The budget a place and the chosen resolution ask for: a chosen share (one of
    /// [`SCALE_CHOICES`] other than 0) is held; 0 adapts between a quarter (a fifth for
    /// software drawing) and full. Software drawing starts at a third and aims at 30 frames a
    /// second, the mini place at 20.
    pub fn for_place(chosen_scale: f64, software: bool, place: Place) -> Self {
        let chosen = if chosen_scale > 0.0 { Some(chosen_scale) } else { None };
        let start = chosen.unwrap_or(if software { 0.33 } else { 1.0 });
        let mut b = Self::new(start, chosen.unwrap_or(if software { 0.2 } else { 0.25 }), chosen.unwrap_or(1.0));
        if place == Place::Mini {
            b = Self::new(1.0, 1.0, 1.0);
            b.frame_gap = 1.0 / 20.0;
        } else if software {
            b.frame_gap = 1.0 / 30.0;
        }
        b
    }

    /// The lowest the resolution may go.
    pub fn floor(&self) -> f64 {
        self.floor
    }

    /// The highest the resolution may go.
    pub fn ceiling(&self) -> f64 {
        self.ceiling
    }

    /// True when the machine is struggling so much that costly effects should be left out
    /// (it is at its lowest resolution and has already dropped to fewer frames).
    pub fn is_weak(&self) -> bool {
        self.frame_gap > 0.0 && self.scale <= self.floor + 1e-3
    }

    /// How many frames' worth the history update is slowed by: 1 is full rate.
    pub fn history_divisor(&self) -> u32 {
        self.history_divisor
    }

    /// History rows to add a second now (64 at full rate).
    pub fn history_rate(&self) -> f64 {
        crate::analysis::HISTORY_RATE / f64::from(self.history_divisor)
    }

    /// The client's request to update the history rows half as often, up to
    /// [`MAX_HISTORY_DIVISOR`]. Returns true if it changed. Hand [`Budget::history_rate`]
    /// to `Analyzer::history_rate`.
    pub fn reduce_history(&mut self) -> bool {
        if self.history_divisor >= MAX_HISTORY_DIVISOR {
            return false;
        }
        self.history_divisor *= 2;
        true
    }

    /// Back to the full history rate. Returns true if it changed.
    pub fn restore_history(&mut self) -> bool {
        let changed = self.history_divisor != 1;
        self.history_divisor = 1;
        changed
    }

    /// Whether a frame should be drawn now, `since` seconds after the last, with the music
    /// paused for `quiet_for` seconds: the gap is kept, and a still song is drawn at
    /// [`QUIET_FPS`] after [`QUIET_AFTER`] seconds.
    pub fn frame_due(&self, since: f64, quiet_for: f64) -> bool {
        if self.frame_gap > 0.0 && since < self.frame_gap - 0.002 {
            return false;
        }
        !(quiet_for > QUIET_AFTER && since < 1.0 / QUIET_FPS)
    }

    /// Takes the seconds this frame came after the last. Returns true when the resolution or
    /// the frame rate changed.
    pub fn frame(&mut self, dt: f64) -> bool {
        self.counted += 1;
        self.counted_for += dt;
        if self.counted_for >= 1.0 {
            self.fps = f64::from(self.counted) / self.counted_for;
            self.counted = 0;
            self.counted_for = 0.0;
        }
        // A long gap is a tab coming back or a window being dragged, not the visualizer.
        if dt > 0.5 {
            return false;
        }
        self.avg += (dt - self.avg) * 0.08;
        self.held += dt;
        if self.held < 1.2 {
            return false;
        }
        // Judged against the rate it's aiming for: 30 a second on purpose isn't slow.
        let aim = if self.frame_gap > 0.0 { self.frame_gap } else { 1.0 / 60.0 };
        let slow = self.avg > aim * 1.33;
        let fast = self.avg < aim * 1.11;
        if slow {
            // If it has just tried more pixels and that failed, it waits longer before the next try.
            if self.calm_for == 0.0 && self.rose {
                self.patience = (self.patience * 2.0).min(120.0);
            }
            self.rose = false;
            self.calm_for = 0.0;
            self.held = 0.0;
            if self.scale > self.floor + 1e-3 {
                // A bigger step the further behind it is.
                self.scale = self.floor.max(self.scale * if self.avg > 1.0 / 25.0 { 0.7 } else { 0.85 });
                return true;
            }
            if self.frame_gap < 1.0 / 31.0 {
                self.frame_gap = 1.0 / 30.0;
                return true;
            }
            return false;
        }
        if fast {
            self.calm_for += dt;
            if self.calm_for > self.patience && self.scale < self.ceiling - 1e-3 {
                self.calm_for = 0.0;
                self.held = 0.0;
                self.rose = true;
                self.scale = self.ceiling.min(self.scale * 1.12);
                return true;
            }
        }
        false
    }
}
