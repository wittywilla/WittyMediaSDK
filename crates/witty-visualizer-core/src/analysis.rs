// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Listening: turns the last moment of sound into what effects draw from.
//!
//! It takes plain samples (not a browser's own frequency data) so every app agrees on what
//! "bass" means. All sums are `f64` and follow the TypeScript this is ported from.
//!
//! # The `iAudio` texture
//!
//! [`AudioFrame::texture`] is [`SPECTRUM_BINS`] bytes wide and [`AUDIO_ROWS`] (68) rows high,
//! one byte per texel, row after row (row 0 first), values 0..=255:
//!
//! | row | holds |
//! |---|---|
//! | 0 | the spectrum, 512 log-spaced bins from 40 Hz up |
//! | 1 | the waveform, left, 0..1 (128 is the middle) |
//! | 2 | the waveform, right |
//! | 3 | the peaks, falling slowly |
//! | 4 | the history: **the newest** spectrum row |
//! | 5..=67 | older and older, **row 67 is the oldest** |
//!
//! The history is written newest first, so shaders need no ring index: row `4 + k` is `k`
//! history steps ago, and the 64 rows hold one second at 64 rows a second.

use crate::fft::Fft;

/// Samples the transform takes.
pub const FFT_SIZE: usize = 2048;
/// Width of the spectrum, the waves and the texture.
pub const SPECTRUM_BINS: usize = 512;
/// Points in each wave.
pub const WAVE_POINTS: usize = 512;
/// Rows of spectrum history.
pub const HISTORY_ROWS: usize = 64;
/// History rows a second, whatever the frame rate, so that the rows hold one second on any screen.
pub const HISTORY_RATE: f64 = 64.0;
/// Spectrum, left, right, peaks, then the history.
pub const AUDIO_ROWS: usize = 4 + HISTORY_ROWS;
/// The first history row of the texture.
pub const HISTORY_FIRST_ROW: usize = 4;
/// Faster than this isn't heard as a beat, and it would only feed the flash guard.
pub const MIN_BEAT_GAP: f64 = 0.24;
/// The longer gap in calm mode.
pub const MIN_BEAT_GAP_CALM: f64 = 0.5;

const LOW_HZ: f64 = 40.0;
const HIGH_HZ: f64 = 16000.0;

/// What the analyzer says about the sound now.
#[derive(Debug, Clone)]
pub struct AudioFrame {
    /// The `iAudio` texture: [`SPECTRUM_BINS`] wide, [`AUDIO_ROWS`] high, one byte each (see the module docs).
    pub texture: Vec<u8>,
    /// How many history rows were added by the last frame.
    pub history_moved: usize,
    /// How many history rows there have ever been; modulo [`HISTORY_ROWS`] it is what the
    /// TypeScript called the history row.
    pub history_written: u64,
    /// Bass loudness, 0 to 1.
    pub bass: f64,
    /// Mid loudness, 0 to 1.
    pub mid: f64,
    /// Treble loudness, 0 to 1.
    pub treble: f64,
    /// Overall loudness, 0 to 1.
    pub level: f64,
    /// 1 at a beat, falling away.
    pub beat: f64,
    /// Beats heard so far.
    pub beat_count: u32,
    /// Seconds since the last four beats, newest first (60 when there has been none).
    pub beat_ages: [f64; 4],
    /// True when there is next to no sound.
    pub is_silent: bool,
}

impl AudioFrame {
    /// A silent frame.
    pub fn new() -> Self {
        Self {
            texture: vec![0; SPECTRUM_BINS * AUDIO_ROWS],
            history_moved: 0,
            history_written: 0,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            level: 0.0,
            beat: 0.0,
            beat_count: 0,
            beat_ages: [60.0; 4],
            is_silent: true,
        }
    }

    /// One row of the texture.
    pub fn row(&self, row: usize) -> &[u8] {
        &self.texture[row * SPECTRUM_BINS..(row + 1) * SPECTRUM_BINS]
    }
}

impl Default for AudioFrame {
    fn default() -> Self {
        Self::new()
    }
}

/// The newest `FFT_SIZE` samples, with silence in front if there are fewer.
fn pad(samples: &[f32]) -> Vec<f32> {
    let n = samples.len().min(FFT_SIZE);
    let mut out = vec![0.0f32; FFT_SIZE];
    out[FFT_SIZE - n..].copy_from_slice(&samples[samples.len() - n..]);
    out
}

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// One band's loudness against its own recent peak, so a quiet recording still moves
/// everything, and silence stays still.
#[derive(Debug, Clone)]
struct Band {
    value: f64,
    peak: f64,
}

impl Band {
    fn new() -> Self {
        Self { value: 0.0, peak: 1e-4 }
    }

    fn update(&mut self, power: f64, dt: f64, sensitivity: f64) {
        let amp = power.sqrt();
        self.peak = amp.max(self.peak * (-dt / 6.0).exp()).max(0.0015);
        let target = clamp01(amp / self.peak * sensitivity);
        let tau = if target > self.value { 0.02 } else { 0.2 };
        self.value += (target - self.value) * (1.0 - (-dt / tau).exp());
    }
}

/// Listens to samples, frame after frame.
#[derive(Debug, Clone)]
pub struct Analyzer {
    fft: Fft,
    window: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    mono: Vec<f64>,
    mags: Vec<f64>,
    scratch: Vec<f64>,
    smooth: Vec<f64>,
    peaks: Vec<f64>,
    bass: Band,
    mid: Band,
    treble: Band,
    level: Band,
    lows: [f64; 128],
    lows_at: [f64; 128],
    lows_head: usize,
    last_low: f64,
    last_low_input: f64,
    clock: f64,
    last_beat: f64,
    spec_peak: f64,
    bin_lo: Vec<f64>,
    bin_hi: Vec<f64>,
    rate: u32,
    history_due: f64,
    beats: [f64; 4],
    frame: AudioFrame,
    /// How much the music moves things (0.25 to 2), and how easily a beat is called.
    pub sensitivity: f64,
    /// The least seconds between beats; longer in calm mode ([`MIN_BEAT_GAP_CALM`]).
    pub min_beat_gap: f64,
    /// History rows added a second (at most [`HISTORY_RATE`]). A client on a weak graphics card
    /// may lower it (see `Budget::history_rate`) before it drops frames.
    pub history_rate: f64,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    /// A fresh analyzer.
    pub fn new() -> Self {
        let window = (0..FFT_SIZE).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FFT_SIZE - 1) as f64).cos()).collect();
        Self {
            fft: Fft::new(FFT_SIZE),
            window,
            re: vec![0.0; FFT_SIZE],
            im: vec![0.0; FFT_SIZE],
            mono: vec![0.0; FFT_SIZE],
            mags: vec![0.0; FFT_SIZE / 2],
            scratch: vec![0.0; SPECTRUM_BINS],
            smooth: vec![0.0; SPECTRUM_BINS],
            peaks: vec![0.0; SPECTRUM_BINS],
            bass: Band::new(),
            mid: Band::new(),
            treble: Band::new(),
            level: Band::new(),
            lows: [0.0; 128],
            lows_at: [-100.0; 128],
            lows_head: 0,
            last_low: 0.0,
            last_low_input: 0.0,
            clock: 0.0,
            last_beat: -10.0,
            spec_peak: 1e-3,
            bin_lo: vec![0.0; SPECTRUM_BINS],
            bin_hi: vec![0.0; SPECTRUM_BINS],
            rate: 0,
            history_due: 0.0,
            beats: [60.0; 4],
            frame: AudioFrame::new(),
            sensitivity: 1.0,
            min_beat_gap: MIN_BEAT_GAP,
            history_rate: HISTORY_RATE,
        }
    }

    /// What was heard in the last [`Analyzer::process`].
    pub fn frame(&self) -> &AudioFrame {
        &self.frame
    }

    fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
        let hz_per_bin = f64::from(rate) / FFT_SIZE as f64;
        let top = HIGH_HZ.min(f64::from(rate) * 0.48);
        for i in 0..SPECTRUM_BINS {
            self.bin_lo[i] = (LOW_HZ * (top / LOW_HZ).powf(i as f64 / SPECTRUM_BINS as f64)) / hz_per_bin;
            self.bin_hi[i] = (LOW_HZ * (top / LOW_HZ).powf((i + 1) as f64 / SPECTRUM_BINS as f64)) / hz_per_bin;
        }
    }

    /// Listens to one frame. `left` and `right` hold the newest samples, the newest last;
    /// the last [`FFT_SIZE`] are used (fewer are padded with silence at the start).
    /// `rate` is the sample rate in Hz, `dt_sec` the time since the last frame.
    pub fn process(&mut self, left: &[f32], right: &[f32], rate: u32, dt_sec: f64) {
        let rate = rate.max(1);
        if rate != self.rate {
            self.set_rate(rate);
        }
        let dt = dt_sec.clamp(0.001, 0.25);
        self.clock += dt;
        let padded;
        let (left, right): (&[f32], &[f32]) = if left.len() >= FFT_SIZE && right.len() >= FFT_SIZE {
            (&left[left.len() - FFT_SIZE..], &right[right.len() - FFT_SIZE..])
        } else {
            padded = (pad(left), pad(right));
            (&padded.0, &padded.1)
        };

        let mut energy = 0.0;
        for i in 0..FFT_SIZE {
            let m = 0.5 * (f64::from(left[i]) + f64::from(right[i]));
            self.mono[i] = m;
            energy += m * m;
            self.re[i] = m * self.window[i];
            self.im[i] = 0.0;
        }
        self.fft.run(&mut self.re, &mut self.im);
        // Windowing keeps half the power; this scales a full-scale sine to about 1.
        let norm = 4.0 / FFT_SIZE as f64;
        for i in 0..FFT_SIZE / 2 {
            self.mags[i] = self.re[i].hypot(self.im[i]) * norm;
        }

        let silent = energy / (FFT_SIZE as f64) < 1e-8;
        self.frame.is_silent = silent;

        self.bands(dt);
        self.spectrum_row(dt, silent);
        self.waves(left, right);
        self.detect_beat(dt);

        let f = &mut self.frame;
        f.bass = self.bass.value;
        f.mid = self.mid.value;
        f.treble = self.treble.value;
        f.level = self.level.value;
        f.beat *= (-dt / 0.16).exp();
        for i in 0..4 {
            self.beats[i] += dt;
            f.beat_ages[i] = self.beats[i];
        }
    }

    fn band_power(&self, from_hz: f64, to_hz: f64) -> f64 {
        let per = f64::from(self.rate) / FFT_SIZE as f64;
        let a = (from_hz / per).round().max(1.0) as usize;
        let b = (to_hz / per).round().min((FFT_SIZE / 2 - 1) as f64) as usize;
        (a..=b).map(|i| self.mags[i] * self.mags[i]).sum()
    }

    fn bands(&mut self, dt: f64) {
        let s = self.sensitivity;
        let bass = self.band_power(20.0, 180.0);
        let mid = self.band_power(180.0, 2000.0);
        let treble = self.band_power(2000.0, 16000.0);
        self.bass.update(bass, dt, s);
        self.mid.update(mid, dt, s);
        self.treble.update(treble, dt, s);
        self.level.update(bass + mid + treble, dt, s);
        self.last_low_input = bass;
    }

    fn spectrum_row(&mut self, dt: f64, silent: bool) {
        let w = SPECTRUM_BINS;
        let fall = 1.0 - (-dt / 0.14).exp();
        // The loudest bin sets the scale, slowly, so that bars use the height they have.
        let mut top = 0.0f64;
        for i in 0..w {
            let (lo, hi) = (self.bin_lo[i], self.bin_hi[i]);
            let mut v = 0.0f64;
            if hi - lo < 1.0 {
                // Below the transform's resolution: read between its bins.
                let c = (lo + hi) * 0.5;
                let i0 = c.floor();
                let t = c - i0;
                let i0 = i0 as usize;
                v = self.mags[i0] * (1.0 - t) + self.mags[(i0 + 1).min(FFT_SIZE / 2 - 1)] * t;
            } else {
                let end = (hi.ceil() as usize).min(FFT_SIZE / 2);
                for &m in self.mags.get((lo.floor() as usize)..end).unwrap_or(&[]) {
                    if m > v {
                        v = m;
                    }
                }
            }
            // Music has less energy up high; a tilt of 3 dB an octave evens that out.
            let octave = i as f64 / w as f64 * (HIGH_HZ / LOW_HZ).log2();
            v *= (octave * 0.5).exp2();
            if v > top {
                top = v;
            }
            self.scratch[i] = v;
        }
        self.spec_peak = top.max(self.spec_peak * (-dt / 8.0).exp()).max(0.002);
        let range_db = 52.0;
        self.history_due += dt * self.history_rate;
        let moved = (self.history_due.floor().max(0.0) as usize).min(HISTORY_ROWS);
        self.history_due -= self.history_due.floor();
        self.frame.history_moved = moved;
        let gain = 1.15f64.min(self.sensitivity);
        for i in 0..w {
            let db = if silent { -120.0 } else { 20.0 * (self.scratch[i].max(1e-9) / self.spec_peak).log10() };
            let target = clamp01(1.0 + db / range_db) * gain;
            let mut s = self.smooth[i];
            s = if target > s { target } else { s + (target - s) * fall };
            self.smooth[i] = s;
            self.peaks[i] = s.max(self.peaks[i] - 0.35 * dt);
            self.frame.texture[i] = (clamp01(s) * 255.0).round() as u8;
            self.frame.texture[3 * w + i] = (clamp01(self.peaks[i]) * 255.0).round() as u8;
        }
        if moved > 0 {
            // Newest first: everything slides down `moved` rows, and the new rows (all this
            // moment's spectrum) go in at the top of the history.
            let tex = &mut self.frame.texture;
            let first = HISTORY_FIRST_ROW * w;
            tex.copy_within(first..(AUDIO_ROWS - moved) * w, first + moved * w);
            for k in 0..moved {
                tex.copy_within(0..w, first + k * w);
            }
            self.frame.history_written += moved as u64;
        }
    }

    // The waves are lined up on a rising edge, so a steady note stands still on a scope.
    fn waves(&mut self, left: &[f32], right: &[f32]) {
        let w = SPECTRUM_BINS;
        let span = WAVE_POINTS * 2; // about 23 ms
        let mut start = FFT_SIZE - span;
        let mut i = FFT_SIZE - span;
        while i > 1 && i > FFT_SIZE - span - 600 {
            if self.mono[i - 1] <= 0.0 && self.mono[i] > 0.0 {
                start = i;
                break;
            }
            i -= 1;
        }
        for i in 0..WAVE_POINTS {
            let at = start + i * 2;
            self.frame.texture[w + i] = (clamp01(f64::from(left[at]) * 0.5 + 0.5) * 255.0).round() as u8;
            self.frame.texture[2 * w + i] = (clamp01(f64::from(right[at]) * 0.5 + 0.5) * 255.0).round() as u8;
        }
    }

    // A beat is a jump in the low end's loudness that stands out from its own recent jumps.
    fn detect_beat(&mut self, dt: f64) {
        let low = (self.last_low_input + 1e-6).log10() * 10.0; // dB
        let jump = (low - self.last_low).max(0.0);
        self.last_low += (low - self.last_low) * (1.0 - (-dt / 0.03).exp());
        let (mut n, mut sum, mut sq) = (0usize, 0.0, 0.0);
        for i in 0..self.lows.len() {
            if self.clock - self.lows_at[i] > 1.5 {
                continue;
            }
            n += 1;
            sum += self.lows[i];
            sq += self.lows[i] * self.lows[i];
        }
        let nf = n as f64;
        let mean = if n > 0 { sum / nf } else { 0.0 };
        let spread = if n > 0 { (sq / nf - mean * mean).max(0.0).sqrt() } else { 0.0 };
        self.lows[self.lows_head] = jump;
        self.lows_at[self.lows_head] = self.clock;
        self.lows_head = (self.lows_head + 1) % self.lows.len();
        let threshold = mean + (1.8 / self.sensitivity) * spread + 1.5 / self.sensitivity;
        let loud_enough = low > -48.0;
        if jump > threshold && loud_enough && n > 6 && self.clock - self.last_beat >= self.min_beat_gap {
            self.last_beat = self.clock;
            let f = &mut self.frame;
            f.beat = 1.0;
            f.beat_count += 1;
            self.beats = [0.0, self.beats[0], self.beats[1], self.beats[2]];
        }
    }
}
