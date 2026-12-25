//! What a person's settings do to a page: larger text goes to WittyScreens' window, and contrast and bold go to its window.

use witty_page::{Page, Space, parse};
use witty_scene::{Paint, Scene};
use witty_screens::scene::Theme;
use witty_text::Text;

fn home() -> Vec<u8> {
    witty_mock_server::page("home", "phone", "").unwrap()
}

fn space(text_scale: f32) -> Space {
    Space { size: (393.0, 852.0), text_scale, ..Space::default() }
}

fn biggest(scene: &Scene) -> f32 {
    scene
        .nodes
        .iter()
        .filter_map(|node| match &node.paint {
            Paint::Text { style, .. } => Some(style.size),
            _ => None,
        })
        .fold(0.0, f32::max)
}

/// The body and captions grow in full; only a phone's large titles stop short.
fn smallest(scene: &Scene) -> f32 {
    scene
        .nodes
        .iter()
        .filter_map(|node| match &node.paint {
            Paint::Text { style, .. } => Some(style.size),
            _ => None,
        })
        .fold(f32::MAX, f32::min)
}

#[test]
fn larger_text_reaches_the_window_wittyscreens_lays_out() {
    let mut text = Text::default();
    let mut sizes = Vec::new();
    for scale in [1.0, 1.5, 2.0] {
        let space = space(scale);
        let mut page = Page::new(parse(&home()).unwrap(), space.clone(), &Theme::sample(), &mut text);
        sizes.push(smallest(&page.scene(&space, None, &mut text)));
    }
    assert!((sizes[1] / sizes[0] - 1.5).abs() < 0.01 && (sizes[2] / sizes[0] - 2.0).abs() < 0.01, "{sizes:?}");
}

#[test]
fn a_change_of_text_size_lays_a_kept_page_out_again() {
    let mut text = Text::default();
    let mut page = Page::new(parse(&home()).unwrap(), space(1.0), &Theme::sample(), &mut text);
    let before = biggest(&page.scene(&space(1.0), None, &mut text));
    let after = biggest(&page.scene(&space(1.3), None, &mut text));
    assert!(after > before * 1.29, "{before} then {after}");
}

#[test]
fn contrast_and_bold_reach_the_window_wittyscreens_draws_for() {
    let mut text = Text::default();
    let scene = |space: Space, text: &mut Text| {
        let mut page = Page::new(parse(&home()).unwrap(), space.clone(), &Theme::sample(), text);
        page.scene(&space, None, text)
    };
    let usual = scene(space(1.0), &mut text);
    let strong = scene(Space { high_contrast: true, ..space(1.0) }, &mut text);
    assert_ne!(usual.nodes, strong.nodes, "contrast changes what is drawn");
    let weight = |scene: &Scene| {
        scene
            .nodes
            .iter()
            .filter_map(|node| match &node.paint {
                Paint::Text { style, .. } => Some(u32::from(style.weight)),
                _ => None,
            })
            .sum::<u32>()
    };
    let bold = scene(Space { bold_text: true, ..space(1.0) }, &mut text);
    assert!(weight(&bold) > weight(&usual), "{} then {}", weight(&usual), weight(&bold));
}
