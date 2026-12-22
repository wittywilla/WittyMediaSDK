// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The flash guard fails closed: a file that isn't right, a pass that lets light through or shows
//! nothing, or a proof that wasn't finished never gives a [`Proved`].

use witty_visualizer_core::guard::{GuardFault, GuardFile, Language, PROOF_SIZE, Proof, Proved, REDUCED, TILES, block};
use witty_visualizer_core::safety::{FlashGuard, GUARD, GUARD_CALM, flash_metric_of_light};

fn file(change: impl Fn(&mut serde_json::Value)) -> Result<GuardFile, GuardFault> {
    let pass = |id: &str, text: &str| serde_json::json!({"id": id, "wgsl": text, "glsl": text});
    let mut v = serde_json::json!({
        "format": 2,
        "target": {"width": TILES.0, "height": TILES.1},
        "reduced": {"width": REDUCED.0, "height": REDUCED.1},
        "limits": {
            "standard": {"deadBand": GUARD.dead_band, "rise": GUARD.rise},
            "calm": {"deadBand": GUARD_CALM.dead_band, "rise": GUARD_CALM.rise},
        },
        "passes": [
            pass("reduce", "iPicture iView"),
            pass("guard", "iPicture iGuard iGuardP"),
            pass("present", "iPicture iGuard"),
        ],
    });
    change(&mut v);
    GuardFile::read(&v.to_string(), Language::Glsl)
}

#[test]
fn a_guard_file_that_is_not_right_is_refused() {
    assert!(file(|_| {}).is_ok());
    assert!(GuardFile::read("", Language::Wgsl).is_err());
    assert!(GuardFile::read("{}", Language::Wgsl).is_err());
    assert!(file(|v| v["format"] = 1.into()).is_err());
    assert!(file(|v| v["target"]["width"] = 4.into()).is_err());
    assert!(file(|v| v["reduced"]["height"] = 5.into()).is_err());
    // Laxer limits, and ones that say nothing.
    assert!(file(|v| v["limits"]["standard"]["rise"] = 0.5.into()).is_err());
    assert!(file(|v| v["limits"]["calm"]["deadBand"] = 0.04.into()).is_err());
    assert!(file(|v| v["limits"]["calm"]["rise"] = 0.into()).is_err());
    assert!(file(|v| v["limits"]["standard"]["rise"] = (-1).into()).is_err());
    assert!(file(|v| v["limits"]["standard"]["rise"] = serde_json::Value::Null).is_err());
    // A pass that is gone, there twice, or doesn't look at the memory.
    for id in 0..3 {
        assert!(file(|v| drop(v["passes"].as_array_mut().unwrap().remove(id))).is_err());
        assert!(
            file(|v| {
                let again = v["passes"][id].clone();
                v["passes"].as_array_mut().unwrap().push(again);
            })
            .is_err()
        );
    }
    assert!(file(|v| v["passes"][2]["glsl"] = "iPicture".into()).is_err());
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

// Every picture of the proof is the same in every tile, so one gain does for all of it.
fn run(mut show: impl FnMut(&[u8], f64) -> Vec<u8>) -> Result<Proved, GuardFault> {
    let mut sums = FlashGuard::new(GUARD);
    let mut proof = Proof::new();
    while let Some(picture) = proof.picture() {
        let gain = sums.step(flash_metric_of_light(light(&picture)), 1.0 / 30.0);
        proof.shown(&show(&picture, gain))?;
    }
    proof.finish()
}

fn held(picture: &[u8], gain: f64) -> Vec<u8> {
    let by = gain.powf(1.0 / 2.2);
    picture.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]].map(|v| (f64::from(v) * by).round() as u8).into_iter().chain([255])).collect()
}

#[test]
fn a_guard_that_holds_back_is_proved() {
    assert!(run(held).is_ok());
}

#[test]
fn a_guard_that_lets_flashes_through_is_not() {
    assert!(run(|picture, _| picture.to_vec()).is_err());
    // One that is only a little too kind.
    assert!(run(|picture, gain| held(picture, (gain * 1.5).min(1.0))).is_err());
    // One that only watches some of the picture: a corner gets through.
    let corner = |picture: &[u8], gain: f64| {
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
