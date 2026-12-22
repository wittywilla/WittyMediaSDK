//! The ring around what has focus is a line around it, not a colour in it.

use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::{Fill, Paint, Rect, Rgba, Scene, Theme};

#[test]
fn the_ring_is_a_line_around_the_node_and_not_a_colour_in_it() {
    let mut scene = Scene::new("Test", (100.0, 100.0), &Theme::default());
    scene.background = Rgba([0, 0, 0, 255]);
    scene.ring = Some(Rgba([0, 0, 255, 255]));
    let button = Rect::new(30.0, 30.0, 40.0, 40.0);
    let node = scene.push(
        "button",
        button,
        None,
        Paint::Box { fill: Fill::Solid(Rgba([0, 0, 255, 255])), radius: 0.0, border: None },
    );
    let id = node.id;
    let mut text = Text::default();
    let pictures = Pictures::default();
    // Blue on a blue button: a ring of only colour would be invisible.
    let ringed = render(
        &scene,
        1.0,
        Marks { focused: Some(id), ..Marks::default() },
        &mut text,
        &pictures,
        None,
        &Views::default(),
    );
    let bare = render(&scene, 1.0, Marks::default(), &mut text, &pictures, None, &Views::default());
    let outside = |pixels: &witty_paint::Pixmap| pixels.data()[(27 * 100 + 50) as usize];
    // 3 points out from the button's edge, the ring has been drawn, whatever its colour.
    assert_ne!(outside(&ringed), outside(&bare));
}
