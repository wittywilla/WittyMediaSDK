//! Home, drawn in memory. Set `WITTY_SNAPSHOTS` to a folder to look at the pictures.

use witty_page::{Space, parse, still};
use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::Scene;
use witty_screens::scene::Theme;

const CASES: [(&str, &str, (f32, f32), f32); 3] = [
    ("desktop", "desktop", (1440.0, 900.0), 1.0),
    ("tv", "tv", (1920.0, 1080.0), 1.0),
    ("phone", "phone", (393.0, 852.0), 2.0),
];

fn home(form: &str, size: (f32, f32), text: &mut Text) -> Scene {
    let space = Space { size, ..Space::default() };
    still(parse(&witty_mock_server::page("home", form, "").unwrap()).unwrap(), space, &Theme::sample(), text)
}

#[test]
fn home_draws_at_every_size() {
    let mut text = Text::default();
    for (name, form, size, scale) in CASES {
        let scene = home(form, size, &mut text);
        assert!(scene.nodes.len() > 20, "{name} has only {} nodes", scene.nodes.len());
        let focused = scene.default_focus;
        assert!(focused.is_some(), "{name} has nowhere for focus to start");
        let pixels = render(
            &scene,
            scale,
            Marks { focused, ..Marks::default() },
            &mut text,
            &Pictures::default(),
            None,
            &Views::default(),
        );
        assert_eq!(f32::from(pixels.width()), size.0 * scale);
        if let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") {
            let path = std::path::Path::new(&folder).join(format!("home-{name}.png"));
            std::fs::write(path, pixels.into_png().unwrap()).unwrap();
        }
    }
}

#[test]
fn everything_that_can_be_activated_has_a_name() {
    let mut text = Text::default();
    for (name, form, size, _) in CASES {
        for node in home(form, size, &mut text).nodes.iter().filter(|node| node.focus.is_some()) {
            let label = node.access.as_ref().map(|access| access.label.trim()).unwrap_or_default();
            assert!(!label.is_empty(), "{name}: {node:?}");
        }
    }
}
