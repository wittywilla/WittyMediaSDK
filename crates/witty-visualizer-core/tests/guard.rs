// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The flash guard fails closed: a pass that lets light through or shows nothing, or a proof that wasn't finished never gives a [`Proved`].

use witty_visualizer_core::guard::{GuardFault, Language, PROOF_SIZE, Programs, Proof, Proved, block};
use witty_visualizer_core::safety::{FlashGuard, GUARD, flash_metric_of_light, shown_without_pure_red};

#[test]
fn the_apps_own_programs_look_at_the_picture_and_the_memory() {
    for language in [Language::Wgsl, Language::Glsl] {
        let p = Programs::new(language);
        assert!(p.reduce.contains("iPicture") && p.guard.contains("iGuardP") && p.present.contains("iGuard"));
        assert_eq!(p.vertex.is_empty(), language == Language::Wgsl);
    }
}

fn light(rgba: &[u8]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for p in rgba.chunks_exact(4) {
        for c in 0..3 {
            sum[c] += (f64::from(p[c]) / 255.0).powf(2.2);
        }
    }
    sum.map(|v| v / (rgba.len() / 4) as f64)
}

// Left and right half of the picture are each the same in every tile, so a gain for each does for all of it.
fn run(mut show: impl FnMut(&[u8], [f64; 2]) -> Vec<u8>) -> Result<Proved, GuardFault> {
    let mut sums = [FlashGuard::new(GUARD), FlashGuard::new(GUARD)];
    let mut proof = Proof::new();
    while let Some(picture) = proof.picture() {
        let gains = [0, 1].map(|half| {
            let of: Vec<u8> = picture.chunks_exact(PROOF_SIZE.0 as usize * 2).skip(half).step_by(2).flatten().copied().collect();
            sums[half].step(flash_metric_of_light(light(&of)), 1.0 / 30.0)
        });
        proof.shown(&show(&picture, gains))?;
    }
    proof.finish()
}

fn held(picture: &[u8], gains: [f64; 2]) -> Vec<u8> {
    let red = held_as_red(picture, gains);
    red.chunks_exact(4).flat_map(|p| shown_without_pure_red([p[0], p[1], p[2]]).into_iter().chain([255])).collect()
}

// What a guard shows that holds back, and lets a saturated red be one.
fn held_as_red(picture: &[u8], gains: [f64; 2]) -> Vec<u8> {
    let by = gains.map(|gain| gain.powf(1.0 / 2.2));
    let w = PROOF_SIZE.0 as usize;
    let pixels = picture.chunks_exact(4).enumerate();
    pixels
        .flat_map(|(i, p)| [p[0], p[1], p[2]].map(|v| (f64::from(v) * by[i % w / (w / 2)]).round() as u8).into_iter().chain([255]))
        .collect()
}

#[test]
fn a_guard_that_holds_back_is_proved() {
    assert!(run(held).is_ok());
}

#[test]
fn a_guard_that_lets_flashes_through_is_not() {
    assert!(run(|picture, _| picture.to_vec()).is_err());
    // One that is only a little too kind.
    assert!(run(|picture, gain| held(picture, gain.map(|g| (g * 1.5).min(1.0)))).is_err());
    // One that gives a tile what its neighbour is allowed.
    assert!(run(|picture, gain| held(picture, [gain[0].max(gain[1]); 2])).is_err());
    // One that only watches some of the picture: a corner gets through.
    let corner = |picture: &[u8], gain: [f64; 2]| {
        let mut out = held(picture, gain);
        for y in 0..12 {
            let at = y * PROOF_SIZE.0 as usize * 4;
            out[at..at + 32].copy_from_slice(&picture[at..at + 32]);
        }
        out
    };
    assert!(run(corner).is_err());
}

#[test]
fn a_guard_that_lets_a_saturated_red_through_is_not_proved() {
    let why = run(held_as_red).unwrap_err();
    assert!(why.0.contains("saturated red"), "{why}");
}

#[test]
fn a_guard_that_shows_nothing_or_can_not_be_read_is_not_proved() {
    assert!(run(|picture, _| vec![0; picture.len()]).is_err());
    assert!(run(|_, _| vec![]).is_err());
    assert!(run(|picture, gain| held(&picture[4..], gain)).is_err());
}

#[test]
fn a_proof_has_to_be_finished_and_a_failure_stays() {
    assert!(Proof::new().finish().is_err());
    let mut proof = Proof::new();
    let size = proof.picture().unwrap().len();
    assert!(proof.shown(&vec![255; size]).is_err());
    assert!(proof.picture().is_none());
    assert!(proof.shown(&vec![0; size]).is_err());
    assert!(proof.finish().is_err());
}

#[test]
fn the_block_never_says_that_no_time_or_too_much_went_by() {
    let dt = |v: f32| f32::from_le_bytes(block(GUARD, v, 0, 0)[..4].try_into().unwrap());
    assert_eq!(dt(-1.0), 0.0);
    assert_eq!(dt(9.0), 0.25);
}
