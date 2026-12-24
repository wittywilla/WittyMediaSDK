//! Trying a look for the guide: the page stays where it is and so does the highlight, and it can be taken back.

use serde_json::{Value, json};
use witty_page::{Page, Space, parse};
use witty_scene::{Action, Scene};
use witty_screens::scene::Theme;
use witty_text::Text;

fn document(children: Value) -> Vec<u8> {
    let mut page: Value = serde_json::from_slice(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    page["root"]["children"] = children;
    serde_json::to_vec(&page).unwrap()
}

fn guide(look: Value) -> Vec<u8> {
    let rows: Vec<Value> = (0..40)
        .map(|c| {
            let slots: Vec<Value> = (0..4)
                .map(|i| {
                    json!({"type": "TimeSlot", "id": format!("s{c}-{i}"), "focus": {"order": c * 4 + i + 1},
                        "props": {"title": format!("Programme {i}"), "start": i * 1800, "end": i * 1800 + 1800},
                        "action": {"type": "navigate", "to": "/m/madeuptv/programme/1"}})
                })
                .collect();
            json!({"type": "TimeRow", "id": format!("c{c}"), "props": {"title": format!("Channel {c}")}, "children": slots})
        })
        .collect();
    document(
        json!([{"type": "TimeGrid", "id": "guide", "props": {"look": look, "start": 0, "end": 7200, "now": 2000}, "children": rows}]),
    )
}

fn node(page: &Page, scene: &Scene, id: &str) -> witty_scene::NodeId {
    let is = |n: &&witty_scene::Node| n.focus.is_some() && page.node_at(n.id).is_some_and(|n| n.id == id);
    scene.nodes.iter().find(is).unwrap_or_else(|| panic!("no {id}")).id
}

#[test]
fn a_look_is_tried_and_taken_back_where_the_page_is() {
    let mut text = Text::default();
    let space = Space { size: (1440.0, 900.0), ..Space::default() };
    let mut page =
        Page::new(parse(&guide(json!({"name": "modern"}))).unwrap(), space.clone(), &Theme::sample(), &mut text);
    let mut before = page.scene(&space, None, &mut text);
    let slot = node(&page, &before, "s20-1");
    page.focused(&before, slot);
    page.reveal(&mut before, slot);
    let at = before.scrollers[0].offset;
    assert!(at > 0.0, "the page is scrolled");
    for look in [
        json!({"name": "teletext"}),
        json!({"name": "classic", "clockSide": "end", "density": "large"}),
        json!({"name": "modern"}),
    ] {
        page.replace(parse(&guide(look)).unwrap(), &mut text);
        let after = page.scene(&space, Some(&before), &mut text);
        assert_eq!(node(&page, &after, "s20-1"), slot, "the same node has the highlight");
        assert_eq!(after.scrollers[0].offset, at);
        before = after;
    }
}

#[test]
fn a_row_says_what_runs_as_the_highlight_comes_and_goes() {
    let command = |op: &str| json!({"type": "command", "op": op, "item": "teletext"});
    let row = json!({"type": "ListItem", "id": "teletext", "focus": {"order": 1}, "action": command("look.choose"),
        "props": {"title": "Teletext", "guideLook": {"name": "teletext"}, "onHighlight": command("look.try"), "onLeave": command("look.back")}});
    let plain = json!({"type": "ListItem", "id": "plain", "focus": {"order": 2}, "action": command("other"), "props": {"title": "Plain"}});
    let mut text = Text::default();
    let space = Space { size: (1440.0, 900.0), ..Space::default() };
    let json = document(json!([{"type": "List", "id": "looks", "children": [row, plain]}]));
    let mut page = Page::new(parse(&json).unwrap(), space.clone(), &Theme::sample(), &mut text);
    let scene = page.scene(&space, None, &mut text);
    let op = |id: &str, leaving: bool| match page.on_highlight(node(&page, &scene, id), leaving) {
        Some(Action::Command { op, .. }) => op,
        _ => String::new(),
    };
    assert_eq!((op("teletext", false), op("teletext", true)), ("look.try".into(), "look.back".into()));
    assert_eq!((op("plain", false), op("plain", true)), (String::new(), String::new()));
}
