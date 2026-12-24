//! The title of a page and of its sections, with long made-up words, on every device: whole, clear of what sits beside
//! them, and with "See all" in reach. `WITTY_SNAPSHOTS` names a folder for pictures.

use serde_json::{Value, json};
use witty_page::{Page, Space};
use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::{Paint, Rect, Scene, TextMeasure};
use witty_screens::canned::Case;
use witty_screens::scene::Theme;
use witty_screens::{Document, Node};

const PAGE: &str = "The Quandrel of Merrowbank and the lanterns by the outer tidegate";
const SECTION: &str = "Because you followed the wendle to Ambermouth and back";
const HELP: &str = "Ondrels are kept for a fortnight, and every thistlemere hears of it once the wendle is through";
const WORD: &str = "Thornwickelhavenbury";
const ALL: &str = "See all";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Top {
    Plain,
    Buttons,
    Header,
}

fn document(form: &str, top: Top) -> Document {
    let case = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases/forms-secret-phone.json");
    let mut case: Value = serde_json::from_str(&std::fs::read_to_string(case).unwrap()).unwrap();
    case["input"]["request"]["formFactor"] = form.into();
    let case: Case = serde_json::from_value(case).unwrap();
    let modules = case.input.modules();
    let mut document = witty_screens::render(&case.input.page, &case.input.context(&modules)).unwrap();
    let go = json!({"type": "navigate", "to": "/shelves"});
    let cards = |id: &str, style: &str| -> Vec<Value> {
        (0..4)
            .map(|at| {
                json!({"type": "Card", "id": format!("{id}:{at}"), "props": {"title": "Ondrel", "style": style},
                    "focus": {"group": id, "order": at}, "action": go})
            })
            .collect()
    };
    let section = |kind: &str, id: &str, title: &str, props: Value| {
        let mut all = json!({"title": title, "cardStyle": "poster", "card": {"width": 120}});
        all.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
        json!({"type": kind, "id": id, "props": all, "children": cards(id, if kind == "Credits" { "person" } else { "poster" })})
    };
    let see = json!({"label": ALL, "route": "/shelves"});
    let mut children = vec![
        section("Shelf", "row", SECTION, json!({"seeAll": see, "subtitle": HELP})),
        section("Grid", "grid", SECTION, json!({"seeAll": see})),
        section("Shelf", "alone", SECTION, json!({"subtitle": HELP})),
        section("Shelf", "word", WORD, json!({"seeAll": see})),
        section("Shelf", "short", "New", json!({"seeAll": see})),
        section(
            "Credits",
            "people",
            SECTION,
            json!({"cardStyle": "person", "groups": [{"label": SECTION, "shown": 4}]}),
        ),
    ];
    let buttons = json!([
        {"id": "play", "label": "Follow the lanterns", "icon": "play", "primary": true, "type": "navigate", "to": "/a"},
        {"id": "keep", "label": "Keep", "type": "navigate", "to": "/b"}
    ]);
    if top == Top::Header {
        children.insert(
            0,
            json!({"type": "DetailHeader", "id": "header", "props": {"title": PAGE, "tagline": HELP,
            "facts": [{"value": "Merrowbank"}, {"value": "Pebblemarsh"}, {"value": "Wendle"}], "actions": buttons}}),
        );
    }
    document.page.title = PAGE.into();
    document.root.props.insert("title".into(), PAGE.into());
    document.root.props.remove("actions");
    if top == Top::Buttons {
        document.root.props.insert("actions".into(), buttons);
    }
    document.root.children = children.into_iter().map(|c| serde_json::from_value::<Node>(c).unwrap()).collect();
    document
}

const DEVICES: [(&str, (f32, f32)); 6] = [
    ("phone", (390.0, 844.0)),
    ("phone", (320.0, 640.0)),
    ("tablet", (820.0, 1180.0)),
    ("desktop", (1280.0, 800.0)),
    ("tv", (1920.0, 1080.0)),
    ("tv", (1280.0, 720.0)),
];

fn overlap(a: Rect, b: Rect) -> bool {
    a.x + 1.0 < b.right() && b.x + 1.0 < a.right() && a.y + 1.0 < b.bottom() && b.y + 1.0 < a.bottom()
}

/// What is cut or lies over something else among what is on the page itself, and the texts there are, with their lines.
fn wrong(scene: &Scene, wide: f32, text: &mut Text, seen: &mut Vec<(String, u32)>) -> Vec<String> {
    let mut wrong = Vec::new();
    let words: Vec<_> = scene
        .nodes
        .iter()
        .filter(|node| node.scroller == Some(0))
        .filter_map(|node| match &node.paint {
            Paint::Text { text, style } if !text.is_empty() => Some((node.rect, text, style)),
            _ => None,
        })
        .collect();
    for (at, (r, said, style)) in words.iter().enumerate() {
        let needs = text.measure(said, &style.lines(200), r.w + 0.5);
        seen.push((said.to_string(), needs.lines as u32));
        if needs.height > r.h + 1.0 || needs.width > r.w + 1.0 {
            wrong.push(format!("cut: {said:?} {r:?} of {} needs {} x {}", style.size, needs.width, needs.height));
        }
        if r.x < -0.5 || r.right() > wide + 0.5 {
            wrong.push(format!("past the side: {said:?} {r:?}"));
        }
        for (other, said_too, _) in &words[at + 1..] {
            if overlap(*r, *other) {
                wrong.push(format!("over: {said:?} {r:?} and {said_too:?} {other:?}"));
            }
        }
        // A button or a picture is around words, or away from them.
        for node in
            scene.nodes.iter().filter(|node| node.scroller == Some(0) && matches!(node.paint, Paint::Box { .. }))
        {
            let b = node.rect;
            let within =
                r.x + 1.0 >= b.x && r.right() <= b.right() + 1.0 && r.y + 1.0 >= b.y && r.bottom() <= b.bottom() + 1.0;
            if overlap(*r, b) && !within {
                wrong.push(format!("across a box: {said:?} {r:?} and {b:?}"));
            }
        }
    }
    wrong
}

#[test]
fn a_title_is_whole_on_every_device() {
    let (mut text, mut bad) = (Text::default(), Vec::new());
    for (form, size) in DEVICES {
        for text_scale in [1.0, 1.3, 1.6, 2.0] {
            for right_to_left in [false, true] {
                for top in [Top::Plain, Top::Buttons, Top::Header] {
                    let what =
                        format!("{form} {} {top:?} at {text_scale}{}", size.0, if right_to_left { " rtl" } else { "" });
                    let space = Space { size, text_scale, right_to_left, ..Space::default() };
                    let mut page = Page::new(document(form, top), space.clone(), &Theme::sample(), &mut text);
                    let mut scene = page.scene(&space, None, &mut text);
                    let (whole, mut seen, mut links, mut y) = (scene.scrollers[0].content, Vec::new(), Vec::new(), 0.0);
                    while y < whole {
                        scene.scrollers[0].offset = y;
                        scene = page.scene(&space, Some(&scene), &mut text);
                        bad.extend(
                            wrong(&scene, size.0, &mut text, &mut seen).into_iter().map(|why| format!("{what}: {why}")),
                        );
                        for node in &scene.nodes {
                            let Some(access) = &node.access else { continue };
                            if access.label.starts_with("See all, ") && node.focus.is_some() {
                                links.push((node.id, node.rect));
                            }
                        }
                        y += size.1 * 0.5;
                    }
                    links.sort_by_key(|(id, _)| format!("{id:?}"));
                    links.dedup_by_key(|(id, _)| *id);
                    if links.len() != 4 || links.iter().any(|(_, r)| r.x < 0.0 || r.right() > size.0 + 0.5) {
                        bad.push(format!("{what}: not every See all is in reach: {links:?}"));
                    }
                    let most = if matches!(form, "phone" | "tablet") { 3 } else { 2 };
                    for (want, most) in [(PAGE, most), (SECTION, 2), (WORD, 1), (HELP, 40), (ALL, 1)] {
                        // With large letters on a phone it may have more lines, and is whole.
                        let most = if form == "phone" && text_scale * 390.0 / size.0 > 1.3 { most * 3 } else { most };
                        match seen.iter().filter(|(said, _)| said == want).map(|(_, lines)| *lines).max() {
                            None => bad.push(format!("{what}: {want:?} isn't there")),
                            Some(lines) if lines > most => bad.push(format!("{what}: {want:?} has {lines} lines")),
                            Some(_) => {}
                        }
                    }
                }
            }
        }
    }
    let mut known = std::collections::HashSet::new();
    bad.retain(|line| known.insert(line.clone()));
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn pictures_of_titles() {
    let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") else { return };
    let folder = std::path::Path::new(&folder).join("titles");
    std::fs::create_dir_all(&folder).unwrap();
    let mut text = Text::default();
    for (form, size, text_scale) in [
        ("phone", (390.0, 1500.0), 1.0),
        ("phone", (320.0, 2400.0), 2.0),
        ("tablet", (820.0, 1500.0), 1.6),
        ("desktop", (1280.0, 1300.0), 1.0),
        ("tv", (1920.0, 1600.0), 1.0),
        ("tv", (1280.0, 1600.0), 2.0),
    ] {
        for top in [Top::Buttons, Top::Header] {
            let space = Space { size, text_scale, ..Space::default() };
            let mut page = Page::new(document(form, top), space.clone(), &Theme::sample(), &mut text);
            let scene = page.scene(&space, None, &mut text);
            let pixels =
                render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &Views::default());
            let name = format!("{form}-{}-{top:?}.png", size.0).to_lowercase();
            std::fs::write(folder.join(name), pixels.into_png().unwrap()).unwrap();
        }
    }
}
