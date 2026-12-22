//! tests/tap.test.mjs (the waiting tap) and the desktop's tapNeverBlocksAndReadsTheNewest and
//! tapIsFreeWhenOff.
#![allow(missing_docs)]
use std::sync::Arc;
use std::time::{Duration, Instant};
use witty_visualizer_core::analysis::FFT_SIZE;
use witty_visualizer_core::tap::*;

// The visualizer could start before the player had its element: the tap said "Nothing is playing
// yet" and followed a pattern for good, though the music then played. That tap says it's waiting.
#[test]
fn a_tap_opened_before_the_player_is_there_waits_for_it() {
    let t = PatternTap::waiting_for_player();
    assert_eq!(t.state(), TapState::Pattern);
    assert!(t.waiting());
    assert!(!t.why().is_empty());
}

#[test]
fn a_tap_that_can_never_hear_the_sound_is_not_waiting() {
    let t = PatternTap::new("This browser can't listen to the music, so the picture is following a pattern.");
    assert_eq!(t.state(), TapState::Pattern);
    assert!(!t.waiting());
    assert!(t.why().contains("pattern"));
}

#[test]
fn the_pattern_moves_stays_in_range_and_never_goes_silent() {
    let mut t = PatternTap::new("x");
    let (mut l, mut r) = SampleTap::buffers();
    let mut firsts = vec![];
    for _ in 0..120 {
        t.read(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 1.0));
        assert!(l.iter().any(|v| *v != 0.0));
        firsts.push(l[0]);
    }
    assert_ne!(firsts[0], firsts[1]);
    assert_eq!(t.rate(), 44100);
}

#[test]
fn a_mono_source_fills_the_other_side() {
    let mut l = vec![0.5f32; 64];
    let mut r = vec![0.0f32; 64];
    fill_mono_sides(&mut l, &mut r);
    assert_eq!(l, r);
    let mut l = vec![0.0f32; 64];
    let mut r = vec![0.25f32; 64];
    fill_mono_sides(&mut l, &mut r);
    assert_eq!(l, r);
    let (mut l, mut r) = (vec![0.1f32; 32], vec![0.2f32; 32]);
    fill_mono_sides(&mut l, &mut r);
    assert_ne!(l, r, "a real stereo pair is left alone");
}

fn ramp(frames: usize) -> Vec<i16> {
    let mut pcm = vec![0i16; frames * 2];
    for i in 0..frames {
        pcm[i * 2] = i as i16;
        pcm[i * 2 + 1] = -(i as i16);
    }
    pcm
}

#[test]
fn the_tap_never_blocks_and_reads_the_newest() {
    let tap = SampleTap::new();
    tap.set_enabled(true);
    let pcm = ramp(4096);
    let (mut l, mut r) = SampleTap::buffers();
    assert!(!tap.read(&mut l, &mut r));
    tap.write(&pcm);
    assert!(tap.read(&mut l, &mut r));
    assert_eq!(l[FFT_SIZE - 1], 4095.0 / 32768.0);
    assert_eq!(r[FFT_SIZE - 1], -4095.0 / 32768.0);
    assert!(!tap.read(&mut l, &mut r), "nothing new: this path isn't carrying sound");
    // It waits as long as the sound takes to be heard.
    tap.set_delay_frames(1000);
    tap.write(&pcm[..2]);
    assert!(tap.read(&mut l, &mut r));
    // Far more than it holds, in one go, and it's still fine.
    let lots = vec![7i16; (1 << 17) * 2];
    tap.write(&lots);
    tap.set_delay_frames(0);
    assert!(tap.read(&mut l, &mut r));
    assert_eq!(l[0], 7.0 / 32768.0);
    assert_eq!(tap.written(), 4096 + 1 + (1 << 17));
}

#[test]
fn a_writer_as_busy_as_an_audio_thread_costs_next_to_nothing() {
    let tap = SampleTap::new();
    tap.set_enabled(true);
    let pcm = ramp(480);
    let began = Instant::now();
    for _ in 0..20000 {
        tap.write(&pcm);
    }
    let each = began.elapsed().as_nanos() as f64 / 20000.0;
    assert!(each < 200_000.0, "{each} ns for 10 ms of sound");
}

#[test]
fn the_tap_is_free_when_off() {
    let tap = SampleTap::new();
    tap.write(&vec![5i16; 4096 * 2]);
    assert_eq!(tap.written(), 0, "nothing was copied");
    let (mut l, mut r) = SampleTap::buffers();
    l.fill(1.0);
    assert!(!tap.read(&mut l, &mut r));
    assert_eq!(l[0], 0.0);
    // Several users: on until the last lets go.
    tap.set_user(1, true);
    tap.set_user(2, true);
    tap.set_user(1, false);
    assert!(tap.enabled());
    tap.set_user(2, false);
    assert!(!tap.enabled());
}

#[test]
fn a_device_that_stopped_pulling_reads_as_silence() {
    let tap = SampleTap::new();
    tap.set_enabled(true);
    tap.write(&vec![1000i16; 4096 * 2]);
    let (mut l, mut r) = SampleTap::buffers();
    assert!(tap.read_at(&mut l, &mut r, Duration::from_millis(10)));
    assert!(l[0] != 0.0);
    assert!(!tap.read_at(&mut l, &mut r, Duration::from_millis(200)));
    assert!(l[0] != 0.0, "still within the pause allowed");
    assert!(!tap.read_at(&mut l, &mut r, Duration::from_millis(400)));
    assert_eq!((l[0], r[FFT_SIZE - 1]), (0.0, 0.0), "a pause is silence");
    tap.write(&[3i16, 3]);
    assert!(tap.read_at(&mut l, &mut r, Duration::from_millis(410)));
}

#[test]
fn interleaved_reads_leave_out_what_is_still_to_be_heard() {
    let tap = SampleTap::new();
    tap.set_enabled(true);
    tap.set_rate(44100);
    assert_eq!(tap.rate(), 44100);
    tap.write(&ramp(100));
    let mut out = [0i16; 8];
    tap.read_interleaved(&mut out, 0);
    assert_eq!(out, [96, -96, 97, -97, 98, -98, 99, -99]);
    tap.read_interleaved(&mut out, 10);
    assert_eq!(out, [86, -86, 87, -87, 88, -88, 89, -89]);
    let fresh = SampleTap::new();
    fresh.set_enabled(true);
    fresh.write(&ramp(2));
    fresh.read_interleaved(&mut out, 0);
    assert_eq!(out, [0, 0, 0, 0, 0, 0, 1, -1]);
}

#[test]
fn a_writer_thread_and_a_reader_thread_share_it() {
    let tap = Arc::new(SampleTap::new());
    tap.set_enabled(true);
    let writer = {
        let tap = tap.clone();
        std::thread::spawn(move || {
            for _ in 0..200 {
                tap.write(&ramp(480));
            }
        })
    };
    let (mut l, mut r) = SampleTap::buffers();
    for _ in 0..200 {
        let _ = tap.read(&mut l, &mut r);
        assert!(l.iter().all(|v| v.abs() <= 1.0));
    }
    writer.join().unwrap();
    assert_eq!(tap.written(), 200 * 480);
}
