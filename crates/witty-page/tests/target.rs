//! An app for a headset asks for a least size of what is pressed: every page has it, with the page's own buttons.

use witty_page::{Page, Space};
use witty_scene::{Insets, NodeId, Rect, Scene};
use witty_screens::canned::Case;
use witty_screens::scene::Theme;
use witty_screens::{Document, render};
use witty_text::Text;

fn documents() -> Vec<(String, Document, (f32, f32))> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases");
    let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let read = |path: &std::path::PathBuf| {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let modules = case.input.modules();
        let document = render(&case.input.page, &case.input.context(&modules)).ok()?;
        let size = match case.input.request.form_factor.as_str() {
            "phone" => (390.0, 844.0),
            "tablet" => (820.0, 1180.0),
            "tv" => (1920.0, 1080.0),
            _ => (1440.0, 900.0),
        };
        Some((case.id, document, size))
    };
    paths.iter().filter_map(read).collect()
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x + 0.5 < b.right() && b.x + 0.5 < a.right() && a.y + 0.5 < b.bottom() && b.y + 0.5 < a.bottom()
}

/// The buttons for a hero's slides that are drawn.
fn slide_buttons(scene: &Scene) -> Vec<(NodeId, Option<usize>, Rect)> {
    let named = |label: &str| label.starts_with("Show featured title") || label.starts_with("Hold the slides");
    let drawn = scene.nodes.iter().filter(|node| node.access.as_ref().is_some_and(|access| named(&access.label)));
    drawn.map(|node| (node.id, node.scroller, node.rect)).collect()
}

#[test]
fn everything_pressed_on_a_page_has_the_least_size_an_app_asks_for() {
    let (mut text, mut slides) = (Text::default(), 0);
    let mut wrong = std::collections::BTreeSet::new();
    for (id, document, size) in documents() {
        for (right_to_left, narrow) in [(false, 1.0), (true, 1.0), (false, 0.62)] {
            let size = (if size.0 > 1900.0 { size.0 } else { size.0 * narrow }, size.1);
            let space = Space { size, right_to_left, min_target: 44.0, insets: Insets::default(), ..Space::default() };
            let mut page = Page::new(document.clone(), space.clone(), &Theme::sample(), &mut text);
            let scene = page.scene(&space, None, &mut text);
            // Buttons of one point are a screen reader's alone.
            let pressed = scene.nodes.iter().filter(|node| node.action.is_some() && node.rect.w > 1.0);
            let pressed: Vec<_> = pressed.collect();
            for node in &pressed {
                let label = node.access.as_ref().map_or("", |access| access.label.as_str());
                // In a guide a programme is as wide as it is long.
                let timed = id.starts_with("timegrid");
                if node.rect.h < 43.9 || node.rect.w < 43.9 && !timed {
                    wrong.insert(format!("small: {id}: {label:?} {:?}", node.rect));
                }
            }
            for (own, scroller, at) in slide_buttons(&scene) {
                slides += 1;
                for other in pressed.iter().filter(|node| node.id != own && node.scroller == scroller) {
                    if overlap(at, other.rect) {
                        let label = other.access.as_ref().map_or("", |access| access.label.as_str());
                        wrong.insert(format!("over: {id} {size:?}: slide {at:?} and {label:?} {:?}", other.rect));
                    }
                }
                if at.x < 0.0 || at.right() > size.0 {
                    wrong.insert(format!("cut: {id} {size:?}: slide {at:?}"));
                }
            }
        }
    }
    assert!(slides > 0, "a page has slides");
    let told: Vec<_> = wrong.iter().take(60).cloned().collect();
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), told.join("\n"));
}

#[test]
fn a_hero_of_many_slides_keeps_the_shown_ones_dot_in_sight() {
    let slides: Vec<_> = (0..14)
        .map(|at| {
            serde_json::json!({"type": "HeroSlide", "id": format!("s{at}"), "props": {"title": "Lantern"},
                "action": {"type": "navigate", "to": "/item/1"}})
        })
        .collect();
    let document: Document = serde_json::from_value(serde_json::json!({
        "version": 9,
        "page": {"id": "home", "kind": "home", "title": "Home"},
        "root": {"type": "Page", "id": "page", "children": [
            {"type": "Hero", "id": "hero", "props": {"autoAdvanceSec": 8}, "children": slides}
        ]}
    }))
    .unwrap();
    let (mut text, least) = (Text::default(), 44.0);
    let space = Space { size: (390.0, 844.0), min_target: least, ..Space::default() };
    let mut page = Page::new(document, space.clone(), &Theme::sample(), &mut text);
    let buttons = slide_buttons(&page.scene(&space, None, &mut text));
    assert!(buttons.len() > 3 && buttons.len() < 14, "as many as there is room for: {}", buttons.len());
    for (_, _, at) in buttons {
        assert!(at.x >= 0.0 && at.right() <= 390.0 && at.w >= least && at.h >= least, "{at:?}");
    }
}
