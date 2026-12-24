//! tests/safety.test.mjs, and strobeCannotGetThrough / limitsMatchTheWebVersion in pure maths:
//! a strobe goes through the guard frame by frame, and the WCAG counter judges what comes out.
#![allow(missing_docs)]
mod common;
use common::lcg;
use witty_visualizer_core::safety::*;

const FPS: f64 = 60.0;

/// Plays a brightness signal through the guard, and gives what the screen would show.
fn through(signal: impl Fn(f64) -> f64, seconds: f64, limits: GuardLimits, fps: f64) -> (Vec<f64>, Vec<f64>) {
    let mut g = FlashGuard::new(limits);
    let (mut values, mut times) = (vec![], vec![]);
    for f in 0..(seconds * fps) as usize {
        let t = f as f64 / fps;
        let m = signal(t);
        values.push(m * g.step(m, 1.0 / fps));
        times.push(t);
    }
    (values, times)
}

fn square(hz: f64, low: f64, high: f64) -> impl Fn(f64) -> f64 {
    move |t| if (t * hz) % 1.0 < 0.5 { high } else { low }
}

#[test]
fn the_counter_itself_recognises_a_flash_when_it_sees_one() {
    let t: Vec<f64> = (0..240).map(|f| f64::from(f) / FPS).collect();
    let v: Vec<f64> = t.iter().map(|t| square(8.0, 0.02, 0.9)(*t)).collect();
    assert_eq!(worst_flashes_per_second(&v, &t), 8);
    let small: Vec<f64> = v.iter().map(|x| x * 0.05).collect();
    assert_eq!(worst_flashes_per_second(&small, &t), 0, "a small change is not a flash");
    assert_eq!(worst_flashes_per_second(&[], &[]), 0);
}

#[test]
fn the_limits_are_the_documented_numbers_and_small_enough_by_the_sums() {
    assert_eq!(GUARD, GuardLimits { dead_band: 0.04, rise: 0.15 });
    assert_eq!(GUARD_CALM, GuardLimits { dead_band: 0.02, rise: 0.05 });
    assert_eq!(GuardLimits::for_calm(true), GUARD_CALM);
    for g in [GUARD, GUARD_CALM] {
        assert!(g.dead_band + g.rise / 3.0 < 0.1);
    }
}

#[test]
fn no_strobe_gets_through_at_any_rate_from_any_level() {
    for limits in [GUARD, GUARD_CALM] {
        for hz in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0, 20.0, 25.0, 30.0] {
            for (low, high) in [(0.0, 1.0), (0.02, 0.9), (0.1, 0.4), (0.3, 0.75), (0.5, 1.0)] {
                let (values, times) = through(square(hz, low, high), 8.0, limits, FPS);
                let n = worst_flashes_per_second(&values, &times);
                assert!(n <= 3, "{hz} Hz between {low} and {high}: {n} flashes in a second");
            }
        }
    }
}

// The desktop's strobeCannotGetThrough: a black and white strobe comes out within a swing that
// does not count as a flash, in normal and calm mode.
#[test]
fn a_black_and_white_strobe_comes_out_inside_one_swing_that_is_no_flash() {
    for calm in [false, true] {
        let (values, _) = through(square(15.0, 0.0, 1.0), 400.0 / FPS, GuardLimits::for_calm(calm), FPS);
        let tail = &values[60..];
        let lo = tail.iter().copied().fold(1.0, f64::min);
        let hi = tail.iter().copied().fold(0.0, f64::max);
        assert!(hi - lo < 0.1, "a swing of {} counts as a flash (calm: {calm})", hi - lo);
    }
}

#[test]
fn sudden_flashes_random_bursts_and_beats_followed_by_darkness_get_through_no_better() {
    let mut rnd = lcg(7);
    let bursts: Vec<f64> = (0..2000).map(|_| rnd()).collect();
    let (values, times) = through(|t| bursts[(t * 30.0).floor() as usize % bursts.len()], 20.0, GUARD, FPS);
    assert!(worst_flashes_per_second(&values, &times) <= 3);
    let (values, times) = through(|t| 0.05 + 0.9 * (-((t * 4.0) % 1.0) * 9.0).exp(), 20.0, GUARD, FPS);
    assert!(worst_flashes_per_second(&values, &times) <= 3);
}

#[test]
fn a_low_frame_rate_does_not_open_a_gap_in_the_guard() {
    for fps in [15.0, 24.0, 30.0, 144.0] {
        let (v, ts) = through(square(5.0, 0.02, 0.9), 8.0, GUARD, fps);
        assert!(worst_flashes_per_second(&v, &ts) <= 3, "{fps} fps");
    }
}

#[test]
fn a_steady_picture_is_left_alone_once_it_has_risen() {
    let (values, _) = through(|_| 0.2, 3.0, GUARD, FPS);
    assert!(*values.last().unwrap() > 0.195);
}

#[test]
fn falling_needs_no_help_and_the_rise_afterwards_is_slow() {
    let (values, times) = through(
        |t| {
            if t < 4.0 {
                0.5
            } else if t < 5.0 {
                0.02
            } else {
                0.5
            }
        },
        7.0,
        GUARD,
        FPS,
    );
    let at = |s: f64| values[times.iter().position(|t| *t >= s).unwrap()];
    assert!(at(4.1) <= 0.03);
    assert!(at(5.2) < 0.12, "not straight back up");
    assert!(at(6.9) > at(5.2));
}

#[test]
fn small_movement_below_the_flash_size_passes_through_untouched() {
    let (values, _) = through(|t| 0.2 + 0.015 * (t * 2.0 * std::f64::consts::PI * 6.0).sin(), 6.0, GUARD, FPS);
    let tail = &values[values.len() - 60..];
    let hi = tail.iter().copied().fold(f64::MIN, f64::max);
    let lo = tail.iter().copied().fold(f64::MAX, f64::min);
    assert!(hi - lo > 0.02, "the movement is still there");
}

#[test]
fn saturated_red_counts_for_more_as_the_guideline_says() {
    assert!(flash_metric(1.0, 0.0, 0.0) > flash_metric(0.0, 0.0, 1.0));
    assert!(flash_metric(1.0, 0.0, 0.0) >= 1.5, "a change of 20/320 in R-G-B is scaled to compare with 0.1");
    assert!((flash_metric(1.0, 1.0, 1.0) - 1.0).abs() < 0.001);
    assert_eq!(flash_metric(0.0, 0.0, 0.0), 0.0);
}

#[test]
fn no_colour_leaves_as_a_saturated_red_and_none_gets_brighter_or_darker() {
    // The light of a screen by the guideline's older simple curve and by the exact one: under the limit by both.
    let simple: Vec<f64> = (0..256).map(|v| (f64::from(v) / 255.0).powf(2.2)).collect();
    let exact: Vec<f64> =
        (0..256).map(|v| f64::from(v) / 255.0).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }).collect();
    let light = |curve: &[f64], c: [u8; 3]| c.map(|v| curve[usize::from(v)]);
    let lum = |[r, g, b]: [f64; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let step = |c: [u8; 3], d: [u8; 3]| (0..3).map(|i| c[i].abs_diff(d[i])).max().unwrap();
    let mut widest = 0;
    for r in 0..=255u8 {
        // With more green or blue than this it is no saturated red, whatever the other is.
        for g in 0..=r.div_ceil(5) * 3 {
            for b in 0..=r.div_ceil(5) * 3 {
                let was = [r, g, b];
                let now = shown_without_pure_red(was);
                for curve in [&simple, &exact] {
                    let of = light(curve, now);
                    assert!(of[0] == 0.0 || of[0] < 0.8 * of.iter().sum::<f64>(), "{was:?} is still a saturated red: {now:?}");
                }
                let of = light(&simple, was);
                if of[0] <= MOST_RED * of.iter().sum::<f64>() {
                    assert_eq!(now, was, "it was no saturated red");
                }
                let by = lum(light(&simple, now)) - lum(of);
                assert!(by.abs() < 0.006, "{was:?} to {now:?}: {by} brighter");
                // Colours beside each other stay beside each other: no edge where this starts.
                if g > 0 && r >= 64 {
                    widest = widest.max(step(now, shown_without_pure_red([r, g - 1, b])));
                }
            }
        }
    }
    assert!(widest <= 4, "an edge of {widest} between two colours that were one step apart");
}
