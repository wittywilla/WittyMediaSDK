//! A page's dock: a bar at the foot of a window with room, and an Options button that opens it as a sheet on a small one.

use witty_page::{OPTIONS, Page, Space, parse};
use witty_scene::{Action, Role, Scene};
use witty_screens::scene::Theme;
use witty_text::Text;

/// Home, with a dock of two buttons added to it.
fn with_dock(form: &str) -> Vec<u8> {
    let mut page: serde_json::Value =
        serde_json::from_slice(&witty_mock_server::page("home", form, "").unwrap()).unwrap();
    let button = |id: &str, label: &str, order: u32| {
        serde_json::json!({"type": "Button", "id": id, "props": {"label": label, "icon": "settings"},
            "action": {"type": "native", "to": id}, "focus": {"order": order, "group": "dock"}})
    };
    page["root"]["children"].as_array_mut().unwrap().push(serde_json::json!({"type": "Dock", "id": "dock",
        "props": {"title": "Options", "placement": "bottom"},
        "children": [button("settings", "Settings", 900), button("look", "Look", 901)]}));
    serde_json::to_vec(&page).unwrap()
}

fn page(form: &str, size: (f32, f32), text: &mut Text) -> (Page, Scene) {
    let space = Space { size, ..Space::default() };
    let mut page = Page::new(parse(&with_dock(form)).unwrap(), space.clone(), &Theme::sample(), text);
    let scene = page.scene(&space, None, text);
    (page, scene)
}

fn named<'a>(scene: &'a Scene, label: &str) -> Option<&'a witty_scene::Node> {
    scene.nodes.iter().find(|node| node.access.as_ref().is_some_and(|access| access.label == label))
}

#[test]
fn a_desktop_page_shows_its_dock_at_the_foot_and_a_press_sends_the_action() {
    let mut text = Text::default();
    let (_, scene) = page("desktop", (1440.0, 900.0), &mut text);
    for label in ["Settings", "Look"] {
        let node = named(&scene, label).unwrap_or_else(|| panic!("no {label}"));
        assert_eq!(node.access.as_ref().unwrap().role, Role::Button);
        assert!(node.focus.is_some(), "{label} can't be reached by keys");
        assert!(node.scroller.is_none(), "{label} scrolls with the page");
        let at = scene.on_screen(node).0;
        assert!(at.y > 900.0 - 100.0 && at.y + at.h <= 900.0, "{label} is at {at:?}");
    }
    let settings = named(&scene, "Settings").unwrap();
    assert_eq!(settings.action, Some(Action::Navigate("native:settings".into())));
    // A press at its middle finds it.
    let at = scene.on_screen(settings).0;
    let hit = scene.hit(at.x + at.w / 2.0, at.y + at.h / 2.0).unwrap();
    assert_eq!(hit.action, settings.action);
}

#[test]
fn a_phone_page_shows_options_and_it_opens_the_sheet() {
    let mut text = Text::default();
    let (mut page, scene) = page("phone", (393.0, 852.0), &mut text);
    assert!(named(&scene, "Settings").is_none(), "the sheet is closed");
    let options = named(&scene, "Options").expect("an Options button");
    assert_eq!(options.action, Some(Action::App(OPTIONS)));
    assert!(options.focus.is_some());
    assert!(!page.options_open());

    page.set_options(true);
    let space = Space { size: (393.0, 852.0), ..Space::default() };
    let scene = page.scene(&space, Some(&scene), &mut text);
    assert!(page.options_open());
    for label in ["Settings", "Look"] {
        let node = named(&scene, label).unwrap_or_else(|| panic!("no {label}"));
        assert!(node.focus.is_some() && node.action.is_some());
    }
    page.set_options(false);
    let scene = page.scene(&space, Some(&scene), &mut text);
    assert!(named(&scene, "Settings").is_none());
}

#[test]
fn the_dock_stands_above_what_covers_the_foot() {
    let mut text = Text::default();
    let insets = witty_scene::Insets { bottom: 70.0, ..Default::default() };
    let space = Space { size: (1440.0, 900.0), insets, ..Space::default() };
    let mut page = Page::new(parse(&with_dock("desktop")).unwrap(), space.clone(), &Theme::sample(), &mut text);
    let scene = page.scene(&space, None, &mut text);
    let node = named(&scene, "Settings").expect("Settings");
    let at = scene.on_screen(node).0;
    assert!(at.y > 900.0 - 170.0 && at.y + at.h <= 830.0, "Settings is at {at:?}");
}
