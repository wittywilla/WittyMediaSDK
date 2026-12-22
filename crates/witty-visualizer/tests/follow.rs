//! The follower keeps the tap in step with the player, with a made-up file in memory. Nothing is played.

use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use witty_visualizer::core::tap::SampleTap;
use witty_visualizer::{Follow, Follower, MediaSource};

const RATE: u32 = 8000;

/// Two seconds of mono 16-bit sound at 8 kHz: a low note for the first second, a high one for the second.
fn wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..2 * RATE)
        .map(|at| {
            let hz = if at < RATE { 200.0 } else { 1000.0 };
            ((at as f32 * hz * 2.0 * std::f32::consts::PI / RATE as f32).sin() * 12_000.0) as i16
        })
        .collect();
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn follower(tap: &Arc<SampleTap>) -> Follower {
    let bytes = wav();
    Follower::start(move || Ok(Box::new(Cursor::new(bytes)) as Box<dyn MediaSource>), tap.clone())
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Says where the player is, as the client does on every frame, for a while.
fn play_from(follower: &Follower, from: f64, for_ms: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(for_ms) {
        follower.set_place(from + start.elapsed().as_secs_f64(), true);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Zero crossings in the newest quarter second the tap gives: about twice the note's pitch in Hz, a quarter of a second
/// long.
fn crossings(tap: &SampleTap) -> usize {
    let (mut left, mut right) = SampleTap::buffers();
    tap.read(&mut left, &mut right);
    left.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count()
}

#[test]
fn the_tap_hears_the_part_of_the_file_the_player_is_at() {
    let tap = Arc::new(SampleTap::new());
    tap.set_enabled(true);
    let follower = follower(&tap);
    wait("it to open", || follower.state() == Follow::Following);

    // From the start: the low note, about 200 Hz, over 2048 samples of 8 kHz: some 100 crossings.
    play_from(&follower, 0.0, 400);
    let low = crossings(&tap);
    assert!((60..160).contains(&low), "low note: {low}");

    // A jump forward into the high note. The decoder moves, it doesn't decode all the way there.
    play_from(&follower, 1.3, 400);
    let high = crossings(&tap);
    assert!(high > 300, "high note: {high}");

    // And back again: the player went back, the decoder goes with it.
    play_from(&follower, 0.3, 400);
    let low_again = crossings(&tap);
    assert!((60..160).contains(&low_again), "low note again: {low_again}");
}

#[test]
fn a_pause_and_nobody_listening_decode_nothing() {
    let tap = Arc::new(SampleTap::new());
    tap.set_enabled(true);
    let follower = follower(&tap);
    wait("it to open", || follower.state() == Follow::Following);
    play_from(&follower, 0.0, 300);
    follower.set_place(0.3, false);
    std::thread::sleep(Duration::from_millis(100));
    let written = tap.written();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(tap.written(), written, "paused, yet it decoded");

    // Going again, but with nobody wanting the sound.
    tap.set_enabled(false);
    play_from(&follower, 0.3, 300);
    assert_eq!(tap.written(), written, "no one listens, yet it decoded");
}

#[test]
fn a_file_that_isnt_sound_is_said_so_and_a_missing_one_too() {
    let tap = Arc::new(SampleTap::new());
    let junk = Follower::start(
        || Ok(Box::new(Cursor::new(b"this is not a sound".to_vec())) as Box<dyn MediaSource>),
        tap.clone(),
    );
    wait("it to give up", || matches!(junk.state(), Follow::Failed(_)));
    let missing = Follower::start(|| Err("no such file".into()), tap);
    wait("it to give up", || missing.state() == Follow::Failed("no such file".into()));
}

/// Whether the low note is heard, after the player has been at `place` for a moment.
fn hears_low_note_from(follower: &Follower, tap: &SampleTap, place: f64) {
    play_from(follower, place, 400);
    assert_eq!(follower.state(), Follow::Following, "it gave up");
    let low = crossings(tap);
    assert!((60..160).contains(&low), "back at {place}: {low}");
}

#[test]
fn going_back_after_the_end_of_the_song_works() {
    let tap = Arc::new(SampleTap::new());
    tap.set_enabled(true);
    let follower = follower(&tap);
    wait("it to open", || follower.state() == Follow::Following);

    // To the end of the two seconds, and until the decoder says it got there (by what it says, not by a clock).
    wait("the decoder to reach the end", || {
        follower.set_place(1.95, true);
        follower.decoded_to() >= 2.0
    });
    std::thread::sleep(Duration::from_millis(100));
    hears_low_note_from(&follower, &tap, 0.3);

    // A jump to a place past the end, which can't be moved to, and then back again.
    play_from(&follower, 2.6, 300);
    assert_eq!(follower.state(), Follow::Following, "a place past the end ended it");
    hears_low_note_from(&follower, &tap, 0.3);
}
