//! The std140 block: thirteen vec4, 208 bytes, in the order the shaders declare.
#![allow(missing_docs)]
use witty_visualizer_core::analysis::{AUDIO_ROWS, AudioFrame, SPECTRUM_BINS};
use witty_visualizer_core::palettes::PaletteOut;
use witty_visualizer_core::uniforms::*;

fn floats(b: &[u8; UNIFORM_BYTES]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

#[test]
fn the_block_is_thirteen_vec4_in_order() {
    assert_eq!(UNIFORM_BYTES, 208);
    let mut u = Uniforms {
        time: 1.5,
        flow: 2.5,
        dt: 0.016,
        beat_count: 7.0,
        intensity: 1.2,
        calm: true,
        seed: 0.25,
        width: 1920.0,
        height: 1080.0,
        ..Uniforms::default()
    };
    let mut a = AudioFrame::new();
    (a.bass, a.mid, a.treble, a.level, a.beat, a.beat_count) = (0.1, 0.2, 0.3, 0.4, 0.9, 7);
    a.beat_ages = [0.5, 1.5, 2.5, 60.0];
    u.set_audio(&a);
    u.set_palette(&PaletteOut { a: [0.1, 0.2, 0.3], b: [0.4, 0.5, 0.6], c: [1.0, 1.0, 1.0], d: [0.0, 0.33, 0.67] });
    let b = u.to_std140_bytes();
    assert_eq!(b.len(), 208);
    let f = floats(&b);
    assert_eq!(&f[0..4], &[1.5, 2.5, 0.016, 7.0], "iTimes");
    assert_eq!(&f[4..8], &[0.1f32, 0.2, 0.3, 0.4], "iBands");
    assert_eq!(&f[8..12], &[1.2, 1.0, 0.25, 0.9], "iStyle");
    assert_eq!(&f[12..16], &[1920.0, 1080.0, 1920.0 / 1080.0, 0.0], "iView");
    assert_eq!(&f[16..20], &[0.1f32, 0.2, 0.3, 0.0], "iPalA");
    assert_eq!(&f[20..24], &[0.4f32, 0.5, 0.6, 0.0], "iPalB");
    assert_eq!(&f[24..28], &[1.0, 1.0, 1.0, 0.0], "iPalC");
    assert_eq!(&f[28..32], &[0.0, 0.33, 0.67, 0.0], "iPalD");
    assert_eq!(&f[32..36], &[0.5, 1.5, 2.5, 60.0], "iBeats: the beat ages, newest first");
    assert!(f[36..52].iter().all(|x| *x == 0.0), "iParams are zeros");
    assert_eq!(offset::TIMES, 0);
    assert_eq!(offset::BANDS, 16);
    assert_eq!(offset::STYLE, 32);
    assert_eq!(offset::VIEW, 48);
    assert_eq!(offset::PAL_A, 64);
    assert_eq!(offset::PAL_B, 80);
    assert_eq!(offset::PAL_C, 96);
    assert_eq!(offset::BEATS, 128);
    assert_eq!(offset::PARAMS, 144);
}

#[test]
fn the_beat_ages_are_the_ninth_vec4_at_bytes_128_to_144() {
    assert_eq!(offset::BEATS, 128);
    assert_eq!(offset::PAL_D, 112);
    let mut u = Uniforms { beat_ages: [0.25, 0.5, 1.0, 60.0], ..Uniforms::default() };
    u.params[15] = 3.0;
    let b = u.to_std140_bytes();
    assert_eq!(&b[128..132], &0.25f32.to_le_bytes());
    assert_eq!(&b[140..144], &60.0f32.to_le_bytes());
    assert_eq!(&b[204..208], &3.0f32.to_le_bytes(), "the last float of iParams");
    // A fresh frame's ages are 60 when there has been no beat.
    let mut v = Uniforms::default();
    v.set_audio(&AudioFrame::new());
    assert_eq!(&floats(&v.to_std140_bytes())[32..36], &[60.0; 4]);
}

#[test]
fn bytes_are_little_endian_and_a_missing_height_gives_aspect_one() {
    let u = Uniforms { time: 1.0, ..Uniforms::default() };
    assert_eq!(&u.to_std140_bytes()[0..4], &[0x00, 0x00, 0x80, 0x3f]);
    assert_eq!(floats(&u.to_std140_bytes())[14], 1.0);
}

#[test]
fn the_audio_texture_is_512_by_68() {
    assert_eq!((SPECTRUM_BINS, AUDIO_ROWS), (512, 68));
    assert_eq!(AudioFrame::new().texture.len(), 512 * 68);
}
