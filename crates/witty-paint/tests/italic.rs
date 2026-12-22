//! Leaning letters lean to the right, whether the typeface has them or not.

use witty_paint::{Marks, Pictures, Pixmap, Text, Views, render};
use witty_scene::{Paint, Rect, Rgba, Scene, TextStyle, Theme};

const SIDE: u16 = 100;

fn letter(italic: bool) -> Pixmap {
    let mut scene = Scene::new("Test", (SIDE.into(), SIDE.into()), &Theme::default());
    scene.background = Rgba([0, 0, 0, 255]);
    let style = TextStyle { italic, ..TextStyle::new(70.0, Rgba([255, 255, 255, 255])).centered() };
    scene.push("letter", Rect::new(0.0, 0.0, 100.0, 100.0), None, Paint::Text { text: "l".into(), style });
    render(&scene, 1.0, Marks::default(), &mut Text::default(), &Pictures::default(), None, &Views::default())
}

/// Where the ink of each row with ink is, from the top down.
fn rows(picture: &Pixmap) -> Vec<f32> {
    let row = |pixels: &[u8]| {
        let ink = || pixels.chunks(4).map(|pixel| f32::from(pixel[1]));
        let all: f32 = ink().sum();
        let placed: f32 = ink().enumerate().map(|(x, ink)| x as f32 * ink).sum();
        (all > 200.0).then(|| placed / all)
    };
    picture.data_as_u8_slice().chunks(usize::from(SIDE) * 4).filter_map(row).collect()
}

#[test]
fn leaning_letters_lean_to_the_right() {
    let (upright, leaning) = (rows(&letter(false)), rows(&letter(true)));
    let lean = |rows: &[f32]| rows[rows.len() / 5] - rows[rows.len() * 3 / 5];
    assert!(lean(&upright).abs() < 2.0, "{upright:?}");
    assert!(lean(&leaning) > 3.0, "the top is to the right of the foot: {leaning:?}");
}
