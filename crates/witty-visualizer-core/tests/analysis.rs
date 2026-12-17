//! tests/analysis.test.mjs and qt/tests analysisMatchesTheWebVersion.
#![allow(missing_docs)]
mod common;
use common::*;
use witty_visualizer_core::analysis::*;
use witty_visualizer_core::fft::Fft;

const RATE: u32 = 44100;

fn peak_bin(row: &[u8]) -> (usize, u8) {
    let (mut best, mut at) = (0u8, 0usize);
    for (i, &v) in row.iter().enumerate() {
        if v > best {
            best = v;
            at = i;
        }
    }
    (at, best)
}

#[test]
fn the_transform_finds_a_tone_in_the_right_bin() {
    let fft = Fft::new(1024);
    let mut re: Vec<f64> = (0..1024).map(|i| (2.0 * std::f64::consts::PI * 37.0 * i as f64 / 1024.0).sin()).collect();
    let mut im = vec![0.0; 1024];
    fft.run(&mut re, &mut im);
    let (mut best, mut at) = (0.0f64, 0);
    for i in 0..512 {
        let m = re[i].hypot(im[i]);
        if m > best {
            best = m;
            at = i;
        }
    }
    assert_eq!(at, 37);
    assert!((best - 512.0).abs() < 1.0);
}

#[test]
fn bass_mids_and_treble_each_answer_to_their_own_part_of_the_sound() {
    let low = run(&tone(80.0), 1.5, 60.0, RATE, |_| {}).bands;
    let middle = run(&tone(800.0), 1.5, 60.0, RATE, |_| {}).bands;
    let high = run(&tone(6000.0), 1.5, 60.0, RATE, |_| {}).bands;
    let skip = 45;
    assert!(mean(&low, 0, skip) > 0.8, "a low tone fills the bass");
    assert!(mean(&low, 2, skip) < mean(&low, 0, skip));
    assert!(mean(&middle, 1, skip) > 0.8, "a middle tone fills the mids");
    assert!(mean(&high, 2, skip) > 0.8, "a high tone fills the treble");
}

#[test]
fn the_spectrum_puts_a_tone_where_it_belongs_and_nothing_much_elsewhere() {
    let place = |hz: f64| (hz / 40.0).ln() / (16000.0f64 / 40.0).ln() * SPECTRUM_BINS as f64;
    for hz in [100.0, 440.0, 2000.0, 8000.0] {
        let r = run(&tone(hz), 0.8, 60.0, RATE, |_| {});
        let row = r.a.frame().row(0);
        let (at, best) = peak_bin(row);
        assert!((at as f64 - place(hz)).abs() < 18.0, "{hz} Hz should be near bin {}, is at {at}", place(hz) as i32);
        assert!(best > 200, "and loud");
        let far = row[(at + SPECTRUM_BINS / 2) % SPECTRUM_BINS];
        assert!(f64::from(far) < f64::from(best) * 0.4, "and alone");
    }
}

#[test]
fn beats_land_on_the_kicks_at_the_tempos_music_uses() {
    for bpm in [80.0, 100.0, 120.0, 128.0, 140.0, 174.0] {
        let beats = run(&|t| song(t, bpm), 16.0, 60.0, RATE, |_| {}).beats;
        let period = 60.0 / bpm;
        let steady: Vec<f64> = beats.into_iter().filter(|t| *t > 2.0).collect();
        let expected = (16.0 - 2.0) / period;
        // Half time is as good as full time for a picture, doubled isn't.
        let fraction = steady.len() as f64 / expected;
        assert!(fraction > 0.8 && fraction < 1.2, "{bpm} BPM: {} beats, expected about {}", steady.len(), expected as i32);
        let near = steady.iter().filter(|t| {
            let off = ((**t % period) + period) % period;
            off < 0.09 || off > period - 0.02
        });
        let near = near.count();
        assert!(near as f64 / steady.len() as f64 > 0.85, "{bpm} BPM: only {near} of {} on the kick", steady.len());
    }
}

#[test]
fn beats_hold_up_at_a_low_frame_rate() {
    let beats = run(&song120, 16.0, 24.0, RATE, |_| {}).beats;
    let steady = beats.iter().filter(|t| **t > 2.0).count();
    assert!(steady > 22 && steady < 34, "{steady} beats in 14 seconds at 120 BPM");
}

#[test]
fn silence_and_steady_tones_have_no_beats_and_silence_is_still() {
    let quiet = run(&silence, 4.0, 60.0, RATE, |_| {});
    assert!(quiet.beats.is_empty());
    assert!(quiet.a.frame().is_silent);
    assert!(quiet.bands.last().unwrap()[3] < 0.01);
    assert!(quiet.a.frame().row(0).iter().all(|v| *v == 0));
    assert_eq!(run(&tone(200.0), 4.0, 60.0, RATE, |_| {}).beats.iter().filter(|t| **t > 1.0).count(), 0);
}

#[test]
fn very_quiet_noise_is_not_heard_as_music() {
    let rnd = std::cell::RefCell::new(lcg(11));
    let noise = |_t: f64| {
        let v = (rnd.borrow_mut()() - 0.5) * 1e-5;
        (v, v)
    };
    let beats = run(&noise, 4.0, 60.0, RATE, |_| {}).beats;
    assert!(beats.is_empty());
}

#[test]
fn a_beat_can_never_come_faster_than_the_limit_however_hard_the_music_tries() {
    // A click ten times a second.
    let clicks = |t: f64| {
        let v = (-((t * 10.0) % 1.0) * 12.0).exp() * (2.0 * std::f64::consts::PI * 60.0 * t).sin() * 0.9;
        (v, v)
    };
    let beats = run(&clicks, 6.0, 60.0, RATE, |_| {}).beats;
    for w in beats.windows(2) {
        assert!(w[1] - w[0] >= MIN_BEAT_GAP - 1e-6);
    }
    let slow = run(&clicks, 6.0, 60.0, RATE, |a| a.min_beat_gap = 0.5).beats;
    for w in slow.windows(2) {
        assert!(w[1] - w[0] >= 0.5 - 1e-6);
    }
}

#[test]
fn a_quiet_recording_moves_things_as_much_as_a_loud_one() {
    let loud = run(&song120, 8.0, 60.0, RATE, |_| {}).bands;
    let soft = run(
        &|t| {
            let (l, r) = song120(t);
            (l * 0.03, r * 0.03)
        },
        8.0,
        60.0,
        RATE,
        |_| {},
    )
    .bands;
    assert!((mean(&loud, 3, 240) - mean(&soft, 3, 240)).abs() < 0.1);
}

#[test]
fn the_waves_hold_the_stereo_signal_lined_up_on_a_rising_edge() {
    let stereo = |t: f64| ((2.0 * std::f64::consts::PI * 220.0 * t).sin() * 0.8, (2.0 * std::f64::consts::PI * 220.0 * t).sin() * 0.4);
    let r = run(&stereo, 0.3, 60.0, RATE, |_| {});
    let tex = &r.a.frame().texture;
    let at = |row: usize, i: usize| f64::from(tex[row * SPECTRUM_BINS + i]) / 255.0 * 2.0 - 1.0;
    assert!(at(1, 0).abs() < 0.25, "starts near zero");
    assert!(at(1, 8) > at(1, 0), "and rising");
    for i in (0..WAVE_POINTS).step_by(37) {
        assert!((at(1, i) - at(2, i) * 2.0).abs() < 0.05, "each channel keeps its own level");
    }
}

#[test]
fn an_unusual_sample_rate_still_places_notes_correctly() {
    for rate in [22050u32, 48000, 96000] {
        let r = run(&tone(1000.0), 0.8, 60.0, rate, |_| {});
        let (at, _) = peak_bin(r.a.frame().row(0));
        let top = 16000.0f64.min(f64::from(rate) * 0.48);
        let want = (1000.0f64 / 40.0).ln() / (top / 40.0).ln() * SPECTRUM_BINS as f64;
        assert!((at as f64 - want).abs() < 18.0, "{rate} Hz: at {at}, want {}", want as i32);
    }
}

#[test]
fn history_covers_one_second_on_any_screen_slow_or_fast() {
    for fps in [15, 24, 60, 144, 240] {
        let mut a = Analyzer::new();
        let (left, right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
        let mut rows = 0;
        for _ in 0..fps * 2 {
            a.process(&left, &right, RATE, 1.0 / f64::from(fps));
            rows += a.frame().history_moved;
        }
        assert!((rows as i64 - (HISTORY_ROWS * 2) as i64).abs() <= 1, "{fps} fps: {rows} rows in two seconds");
        assert_eq!(a.frame().history_written as usize, rows);
    }
}

#[test]
fn a_lower_history_rate_adds_fewer_rows() {
    let mut a = Analyzer::new();
    a.history_rate = HISTORY_RATE / 4.0;
    let (left, right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    let mut rows = 0;
    for _ in 0..120 {
        a.process(&left, &right, RATE, 1.0 / 60.0);
        rows += a.frame().history_moved;
    }
    assert!((rows as i64 - 32).abs() <= 1, "{rows} rows in two seconds at a quarter rate");
}

#[test]
fn every_new_history_row_holds_this_moment() {
    let mut a = Analyzer::new();
    let (mut left, mut right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    fill(&tone(440.0), 1.0, RATE, &mut left, &mut right);
    for _ in 0..12 {
        a.process(&left, &right, RATE, 1.0 / 15.0);
    }
    assert!(a.frame().history_moved > 0);
    let f = a.frame();
    for i in (0..SPECTRUM_BINS).step_by(41) {
        assert_eq!(f.row(HISTORY_FIRST_ROW)[i], f.row(0)[i]);
    }
}

#[test]
fn the_history_is_written_newest_first() {
    // Silence, then a loud tone: the loud rows must be at the top of the history, the quiet
    // ones pushed down towards the oldest row.
    let mut a = Analyzer::new();
    let (zl, zr) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    let (mut tl, mut tr) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    fill(&tone(440.0), 1.0, RATE, &mut tl, &mut tr);
    for _ in 0..60 {
        a.process(&zl, &zr, RATE, 1.0 / 60.0);
    }
    let sum = |a: &Analyzer, row: usize| a.frame().row(row).iter().map(|v| u32::from(*v)).sum::<u32>();
    assert_eq!(sum(&a, HISTORY_FIRST_ROW), 0);
    for _ in 0..8 {
        a.process(&tl, &tr, RATE, 1.0 / 60.0);
    }
    assert!(sum(&a, HISTORY_FIRST_ROW) > 0, "the newest row is the loud one");
    assert!(sum(&a, HISTORY_FIRST_ROW) >= sum(&a, HISTORY_FIRST_ROW + 4), "and it falls older going down");
    assert_eq!(sum(&a, AUDIO_ROWS - 1), 0, "the oldest row is still the quiet start");
    // Each step down is one step older: a row is the previous row of the step before.
    let mut b = Analyzer::new();
    let mut seen = vec![];
    for k in 0..10 {
        let amp = 0.1 + 0.08 * f64::from(k);
        let (mut l, mut r) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
        fill(
            &|t| {
                let v = (2.0 * std::f64::consts::PI * 440.0 * t).sin() * amp;
                (v, v)
            },
            1.0,
            RATE,
            &mut l,
            &mut r,
        );
        b.process(&l, &r, RATE, 1.0 / 64.0);
        assert_eq!(b.frame().history_moved, 1);
        seen.push(b.frame().row(0).to_vec());
        for (age, old) in seen.iter().rev().enumerate() {
            assert_eq!(b.frame().row(HISTORY_FIRST_ROW + age), &old[..], "row {} is {age} steps old", HISTORY_FIRST_ROW + age);
        }
    }
}

#[test]
fn a_frame_takes_well_under_a_millisecond_here() {
    // The TypeScript bound was 1.5 ms; unoptimised test builds get a wide margin.
    let mut a = Analyzer::new();
    let (mut left, mut right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    fill(&song120, 1.0, RATE, &mut left, &mut right);
    let n = 200;
    let began = std::time::Instant::now();
    for _ in 0..n {
        a.process(&left, &right, RATE, 1.0 / 60.0);
    }
    let each = began.elapsed().as_secs_f64() * 1000.0 / f64::from(n);
    assert!(each < 25.0, "{each:.2} ms a frame");
}

#[test]
fn short_input_is_padded_not_a_panic() {
    let mut a = Analyzer::new();
    a.process(&[0.5; 100], &[0.5; 10], RATE, 1.0 / 60.0);
    a.process(&[], &[], RATE, 1.0 / 60.0);
}

// The numbers the desktop app and the web version have to match: tests/fixtures/analysis-golden.json,
// made by the TypeScript on generated music.
#[test]
fn analysis_matches_the_web_version() {
    let golden = include_str!("fixtures/analysis-golden.json");
    let rows: Vec<serde_json::Value> = serde_json::from_str(golden).unwrap();
    assert!(rows.len() > 4);
    let mut a = Analyzer::new();
    let (mut left, mut right) = (vec![0.0f32; FFT_SIZE], vec![0.0f32; FFT_SIZE]);
    let mut at = 0;
    for frame in 0..240 {
        fill(&|t| song(t, 120.0), f64::from(frame) / 60.0, 48000, &mut left, &mut right);
        a.process(&left, &right, 48000, 1.0 / 60.0);
        if frame % 30 != 29 {
            continue;
        }
        let g = &rows[at];
        at += 1;
        let f = a.frame();
        let near = |x: f64, key: &str, tol: f64| {
            let want = g[key].as_f64().unwrap();
            assert!((x - want).abs() <= tol, "{key} at frame {frame}: {x} vs {want}");
        };
        near(f.bass, "bass", 0.01);
        near(f.mid, "mid", 0.01);
        near(f.treble, "treble", 0.01);
        near(f.level, "level", 0.01);
        near(f.beat, "beat", 0.01);
        assert_eq!(u64::from(f.beat_count), g["beatCount"].as_u64().unwrap(), "frame {frame}");
        assert_eq!(f.history_written % HISTORY_ROWS as u64, g["historyRow"].as_u64().unwrap(), "frame {frame}");
        let check = |key: &str, row: usize, xs: &[usize]| {
            let want = g[key].as_array().unwrap();
            for (i, x) in xs.iter().enumerate() {
                let got = i32::from(f.texture[row * SPECTRUM_BINS + x]);
                assert!((got - want[i].as_i64().unwrap() as i32).abs() <= 2, "{key}[{x}] at frame {frame}: {got} vs {}", want[i]);
            }
        };
        check("spectrum", 0, &[8, 64, 128, 256, 384, 500]);
        check("left", 1, &[0, 100, 300, 500]);
        check("right", 2, &[0, 100, 300, 500]);
        check("peaks", 3, &[64, 256]);
    }
    assert_eq!(at, rows.len());
}
