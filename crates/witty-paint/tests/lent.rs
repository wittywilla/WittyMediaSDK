//! Letters a book lends are drawn, and damaged ones never stop the drawing.

use std::sync::Arc;

use witty_paint::{Face, Marks, Pictures, Text, Views, render};
use witty_scene::{Family, Paint, Rect, Rgba, Scene, TextStyle, Theme};
use witty_text::lend;

const MONO: &[u8] = witty_screens_assets::MONO;

fn drawn(text: &mut Text, family: Family, size: f32, weight: u16) -> Vec<u8> {
    let mut scene = Scene::new("Test", (120.0, 100.0), &Theme::default());
    scene.background = Rgba([0, 0, 0, 255]);
    let style = TextStyle { family, weight, ..TextStyle::new(size, Rgba([255, 255, 255, 255])) };
    scene.push("letters", Rect::new(0.0, 0.0, 120.0, 100.0), None, Paint::Text { text: "Office 12".into(), style });
    let picture = render(&scene, 1.0, Marks::default(), text, &Pictures::default(), None, &Views::default());
    picture.data_as_u8_slice().to_vec()
}

#[test]
fn lent_letters_are_drawn_and_damaged_ones_never_stop_it() {
    let face = |data: Vec<u8>| Face { family: String::new(), weight: None, italic: false, data: Arc::new(data) };
    let mut text = Text::default();
    let lent = lend(vec![face(MONO.to_vec())]).expect("a font");
    for weight in [400, 700] {
        assert_eq!(
            drawn(&mut text, Family::Book(lent.id()), 20.0, weight),
            drawn(&mut text, Family::Mono, 20.0, weight)
        );
    }
    let mut seed = 41_u64;
    let mut next = move |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most as u64) as usize
    };
    let tables = 12 + usize::from(u16::from_be_bytes([MONO[4], MONO[5]])) * 16;
    for round in 0..1500 {
        let mut bytes = MONO.to_vec();
        for _ in 0..1 + next(if round % 2 == 0 { 3000 } else { 40 }) {
            let at = tables + next(bytes.len() - tables);
            bytes[at] = next(256) as u8;
        }
        let Some(lent) = lend(vec![face(bytes)]) else { continue };
        drawn(&mut text, Family::Book(lent.id()), 20.0 + (round % 3) as f32 * 40.0, [400, 700][round % 5 % 2]);
    }
}
