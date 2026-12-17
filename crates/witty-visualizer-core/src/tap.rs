// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the sound comes from.
//!
//! [`SampleTap`] is the desktop's way: the audio thread copies what it is handing to the
//! device into a ring, and the picture reads the newest of it whenever it draws. There's no
//! lock, and the audio thread never waits, so it can't add latency or a glitch: a slow
//! picture only means older samples get overwritten. It costs one atomic read while off.
//!
//! [`PatternTap`] is for when the sound can't be heard: slow swells and a soft pulse, so the
//! picture still moves, with the reason to show.
//!
//! Which of these a browser or player uses (a copy of a media element's sound, routing
//! through a context) belongs to that platform, not to this crate.

use crate::analysis::FFT_SIZE;
use std::sync::atomic::{
    AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};
use std::time::{Duration, Instant};

/// Frames the ring holds: over half a second at any common rate.
pub const CAPACITY: usize = 1 << 15;
/// A device that has stopped pulling for this long reads as silence.
pub const STALL: Duration = Duration::from_millis(300);

/// A ring of the newest interleaved 16-bit stereo frames. Share it with `Arc`.
#[derive(Debug)]
pub struct SampleTap {
    // Each frame is one word, left in the low half, so a frame is never torn.
    ring: Vec<AtomicU32>,
    head: AtomicU64,
    users: AtomicU32,
    rate: AtomicU32,
    delay: AtomicU32,
    // The reader's own: the head last seen, and when it last moved (nanoseconds + 1; 0 never).
    last_head: AtomicU64,
    last_moved: AtomicU64,
    base: Instant,
}

impl Default for SampleTap {
    fn default() -> Self {
        Self::new()
    }
}

fn pack(l: i16, r: i16) -> u32 {
    u32::from(l as u16) | (u32::from(r as u16) << 16)
}

fn unpack(w: u32) -> (i16, i16) {
    (w as u16 as i16, (w >> 16) as u16 as i16)
}

impl SampleTap {
    /// An empty tap, off.
    pub fn new() -> Self {
        Self {
            ring: (0..CAPACITY).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicU64::new(0),
            users: AtomicU32::new(0),
            rate: AtomicU32::new(48000),
            delay: AtomicU32::new(0),
            last_head: AtomicU64::new(0),
            last_moved: AtomicU64::new(0),
            base: Instant::now(),
        }
    }

    /// Audio thread: interleaved 16-bit stereo, as it goes to the device. Does nothing (one
    /// atomic read) while nobody wants it. A trailing odd sample is ignored.
    pub fn write(&self, interleaved: &[i16]) {
        if !self.enabled() {
            return;
        }
        let mut head = self.head.load(Relaxed);
        for f in interleaved.as_chunks::<2>().0 {
            self.ring[(head % CAPACITY as u64) as usize].store(pack(f[0], f[1]), Relaxed);
            head += 1;
        }
        self.head.store(head, Release);
    }

    /// Turns a user on or off; it is on while anyone wants it. The visualizer is user bit 1.
    pub fn set_user(&self, bit: u32, on: bool) {
        if on {
            self.users.fetch_or(bit, Relaxed);
        } else {
            self.users.fetch_and(!bit, Relaxed);
        }
    }

    /// Turns the visualizer's use on or off.
    pub fn set_enabled(&self, on: bool) {
        self.set_user(1, on);
    }

    /// Whether anyone wants the sound.
    pub fn enabled(&self) -> bool {
        self.users.load(Relaxed) != 0
    }

    /// Frames written so far.
    pub fn written(&self) -> u64 {
        self.head.load(Acquire)
    }

    /// Says what the sample rate is.
    pub fn set_rate(&self, rate: u32) {
        self.rate.store(rate, Relaxed);
    }

    /// The sample rate.
    pub fn rate(&self) -> u32 {
        self.rate.load(Relaxed)
    }

    /// The sound is handed over this many frames ahead of being heard, so the picture waits for it.
    pub fn set_delay_frames(&self, frames: u32) {
        self.delay.store(frames, Relaxed);
    }

    /// The newest `out.len() / 2` frames, interleaved, oldest first, leaving out the `behind`
    /// frames still to be heard. Before there is enough, silence.
    pub fn read_interleaved(&self, out: &mut [i16], behind: u64) {
        let head = self.head.load(Acquire);
        let frames = (out.len() / 2) as u64;
        let want = frames + behind;
        for (i, f) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let pos = head + i as u64;
            if pos < want {
                f[0] = 0;
                f[1] = 0;
                continue;
            }
            let (l, r) = unpack(self.ring[((pos - want) % CAPACITY as u64) as usize].load(Relaxed));
            f[0] = l;
            f[1] = r;
        }
    }

    /// Fills `left` and `right` (each [`FFT_SIZE`] long, or the shorter of the two lengths)
    /// with the frames being heard about now, as -1..1. A device that has stopped pulling (a
    /// pause) reads as silence. Returns false if nothing new has come in; if that goes on from
    /// the start, something other than this path is making the sound.
    pub fn read(&self, left: &mut [f32], right: &mut [f32]) -> bool {
        self.read_at(left, right, self.base.elapsed())
    }

    /// [`SampleTap::read`] with the time given (since the tap was made), so it can be tested.
    pub fn read_at(&self, left: &mut [f32], right: &mut [f32], now: Duration) -> bool {
        let n = left.len().min(right.len());
        let head = self.head.load(Acquire);
        let want = n as u64 + u64::from(self.delay.load(Relaxed));
        let moving = head != self.last_head.load(Relaxed);
        let now_ns = now.as_nanos() as u64 + 1;
        if moving {
            self.last_head.store(head, Relaxed);
            self.last_moved.store(now_ns, Relaxed);
        }
        let moved = self.last_moved.load(Relaxed);
        let stalled = moved == 0 || now_ns.saturating_sub(moved) > STALL.as_nanos() as u64;
        if head < want || stalled {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            return moving;
        }
        let from = head - want;
        for i in 0..n {
            let (l, r) = unpack(self.ring[((from + i as u64) % CAPACITY as u64) as usize].load(Relaxed));
            left[i] = f32::from(l) / 32768.0;
            right[i] = f32::from(r) / 32768.0;
        }
        moving
    }

    /// A buffer of the size the analysis wants.
    pub fn buffers() -> (Vec<f32>, Vec<f32>) {
        (vec![0.0; FFT_SIZE], vec![0.0; FFT_SIZE])
    }
}

/// How a tap is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapState {
    /// Reading the sound.
    Live,
    /// The sound can't be read, so a pattern is shown.
    Pattern,
    /// A press or a click is needed to allow the audio.
    NeedsGesture,
    /// Closed.
    Closed,
}

/// A mono source fills one side of a stereo pair: if one side is silent (sampled every 16th
/// value) and the other is not, it is copied over.
pub fn fill_mono_sides(left: &mut [f32], right: &mut [f32]) {
    let n = left.len().min(right.len());
    let (mut l, mut r) = (0.0f32, 0.0f32);
    for i in (0..n).step_by(16) {
        l += left[i].abs();
        r += right[i].abs();
    }
    if r == 0.0 && l > 0.0 {
        right[..n].copy_from_slice(&left[..n]);
    } else if l == 0.0 && r > 0.0 {
        left[..n].copy_from_slice(&right[..n]);
    }
}

/// When the sound can't be heard: slow swells and a soft pulse, so the picture still moves.
#[derive(Debug, Clone)]
pub struct PatternTap {
    at: f64,
    reason: String,
    no_player: bool,
}

impl PatternTap {
    /// A pattern, with the reason to show.
    pub fn new(reason: impl Into<String>) -> Self {
        Self { at: 0.0, reason: reason.into(), no_player: false }
    }

    /// A pattern while there is no player to listen to yet: it says it is waiting, and the
    /// session looks again once there is one.
    pub fn waiting_for_player() -> Self {
        Self { at: 0.0, reason: "Nothing is playing yet.".into(), no_player: true }
    }

    /// Always [`TapState::Pattern`].
    pub fn state(&self) -> TapState {
        TapState::Pattern
    }

    /// Why this is a pattern.
    pub fn why(&self) -> &str {
        &self.reason
    }

    /// True while there was no player to listen to.
    pub fn waiting(&self) -> bool {
        self.no_player
    }

    /// The sample rate of the pattern.
    pub fn rate(&self) -> u32 {
        44100
    }

    /// Fills both with the pattern, and moves it on by 735 samples (a sixtieth of a second).
    pub fn read(&mut self, left: &mut [f32], right: &mut [f32]) {
        use std::f64::consts::PI;
        let r = 44100.0;
        let slow = self.at / r;
        let low = 0.25 + 0.2 * (slow * 0.7).sin();
        let middle = 0.12 + 0.1 * (slow * 1.1 + 2.0).sin();
        let high = 0.05 + 0.04 * (slow * 1.7 + 4.0).sin();
        for i in 0..left.len().min(right.len()) {
            let t = (self.at + i as f64) / r;
            let pulse = (-((t * 1.2) % 1.0) * 7.0).exp();
            let bass = (t * 2.0 * PI * 70.0).sin() * low * pulse;
            left[i] = (bass + (t * 2.0 * PI * 440.0).sin() * middle + (t * 2.0 * PI * 3500.0).sin() * high) as f32;
            right[i] = (bass + (t * 2.0 * PI * 660.0).sin() * middle + (t * 2.0 * PI * 2500.0).sin() * high) as f32;
        }
        self.at += 735.0;
    }
}
