// Generated music for tests: nothing here comes from a recording, and nothing plays.
#![allow(dead_code, missing_docs)]

use std::f64::consts::PI;
use witty_visualizer_core::analysis::{Analyzer, FFT_SIZE};

/// A kick on every beat, a bass line, a chord that moves, and hats, with a wide stereo image.
pub fn song(t: f64, bpm: f64) -> (f64, f64) {
    let two = 2.0 * PI;
    let period = 60.0 / bpm;
    let beat = t / period;
    let since = t.max(0.0) % period;
    let kick = (two * (48.0 * since + (110.0 / 28.0) * (1.0 - (-since * 28.0).exp()))).sin() * (-since * 11.0).exp() * 0.9;
    let bar = (beat / 4.0).floor() % 4.0;
    let root = [55.0, 65.4, 49.0, 73.4][((bar + 4.0) % 4.0) as usize];
    let half = (beat * 2.0) % 1.0;
    let bass = (two * root * t).sin() * 0.2 * (0.6 + 0.4 * (-half * 3.0).exp());
    let chord = ((two * root * 4.0 * t).sin() + (two * root * 5.0 * t + 1.0).sin() + (two * root * 6.0 * t + 2.0).sin()) * 0.07;
    let lead = (two * root * 12.0 * t + 3.0 * (two * 3.0 * t).sin()).sin() * 0.05 * (0.5 + 0.5 * (two * beat / 8.0).sin());
    let hat = ((t * 91345.7).sin() * (t * 73123.3).sin() + (t * 40123.9).sin() * 0.5) * (-half * 18.0).exp() * 0.13;
    let (mut wash, mut wash_r) = (0.0, 0.0);
    for i in 0..18 {
        let fi = f64::from(i);
        let hz = 90.0 * 1.3f64.powf(fi);
        let swell = 0.5 + 0.5 * (t * (0.9 + fi * 0.37) + fi * 2.1).sin();
        let v = (two * hz * t + fi).sin() * swell * swell * 0.11 / (1.0 + fi * 0.22);
        wash += v;
        wash_r += if i % 2 == 1 { v } else { -v * 0.6 };
    }
    let hiss = |x: f64| {
        let v = (x * 12345.678).sin() * 43758.5453;
        (v - v.floor() - 0.5) * 0.05
    };
    (kick + bass + chord + lead + hat * 0.7 + wash + hiss(t), kick + bass + chord * 0.8 - lead + hat + wash_r + hiss(t + 7.0))
}

pub fn song120(t: f64) -> (f64, f64) {
    song(t, 120.0)
}

pub fn silence(_: f64) -> (f64, f64) {
    (0.0, 0.0)
}

pub fn tone(hz: f64) -> impl Fn(f64) -> (f64, f64) {
    move |t| {
        let v = (2.0 * PI * hz * t).sin() * 0.5;
        (v, v)
    }
}

/// Fills two buffers with what a host would hand the analyser at time t.
pub fn fill(music: &dyn Fn(f64) -> (f64, f64), t: f64, rate: u32, left: &mut [f32], right: &mut [f32]) {
    let n = left.len();
    for i in 0..n {
        let (l, r) = music(t - (n - i) as f64 / f64::from(rate));
        left[i] = l as f32;
        right[i] = r as f32;
    }
}

pub struct Run {
    pub a: Analyzer,
    pub beats: Vec<f64>,
    pub bands: Vec<[f64; 4]>,
}

/// Runs an analyzer as a host would, at a frame rate, and collects what it says.
pub fn run(music: &dyn Fn(f64) -> (f64, f64), seconds: f64, fps: f64, rate: u32, setup: impl FnOnce(&mut Analyzer)) -> Run {
    let mut a = Analyzer::new();
    setup(&mut a);
    let (mut left, mut right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    let (mut beats, mut bands) = (vec![], vec![]);
    let mut was = 0;
    let dt = 1.0 / fps;
    let mut t = 0.0;
    while t < seconds {
        fill(music, t, rate, &mut left, &mut right);
        a.process(&left, &right, rate, dt);
        let f = a.frame();
        if f.beat_count != was {
            was = f.beat_count;
            beats.push(t);
        }
        bands.push([f.bass, f.mid, f.treble, f.level]);
        t += dt;
    }
    Run { a, beats, bands }
}

pub fn mean(rows: &[[f64; 4]], k: usize, from: usize) -> f64 {
    let r = &rows[from..];
    r.iter().map(|x| x[k]).sum::<f64>() / r.len() as f64
}

/// JS-style linear congruential numbers, as the TypeScript tests use.
pub fn lcg(seed: u64) -> impl FnMut() -> f64 {
    let mut s = seed;
    move || {
        s = (s * 16807) % 2147483647;
        s as f64 / 2147483647.0
    }
}
