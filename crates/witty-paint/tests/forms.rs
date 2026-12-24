//! Forms the server describes: every kind of field, with long labels in made-up words, on every device. What a form
//! says is whole, on the page and in the card a field opens. `WITTY_SNAPSHOTS` names a folder for pictures.

use serde_json::{Value, json};
use witty_page::{Page, Space};
use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::{NodeId, Paint, Rect, Scene, TextMeasure};
use witty_screens::canned::Case;
use witty_screens::scene::Theme;
use witty_screens::{Document, Node};

const LABEL: &str = "Quandrel of the merrowbank lantern shelves by the outer tidegate";
const HELP: &str = "Ondrels are kept for a fortnight, and every thistlemere hears of it once the wendle is through";
const WORD: &str = "Thornwickelhavenbury";
const CHOICE: &str = "Only the pebblemarsh ferries that call at Ambermouth";

/// One of every kind of field, each a row: its label and its control.
fn rows() -> Vec<Value> {
    let options = json!([{"value": "a", "label": CHOICE}, {"value": "b", "label": "None"}]);
    let controls = [
        ("text", json!({"type": "field", "value": "Sam"})),
        ("empty", json!({"type": "field", "placeholder": "What the wendle is called in Ambermouth"})),
        ("number", json!({"type": "field", "input": "number", "value": 12, "unit": "wendlefuls"})),
        ("date", json!({"type": "field", "input": "date", "value": "2026-11-11"})),
        (
            "time",
            json!({"type": "field", "input": "time", "value": "19:30", "error": "The ferries of Merrowbank are asleep by then"}),
        ),
        ("secret", json!({"type": "secret", "hasValue": true})),
        ("select", json!({"type": "select", "value": "a", "options": options})),
        ("switch", json!({"type": "switch", "value": true})),
        ("slider", json!({"type": "slider", "min": 0, "max": 60, "value": 25, "unit": "wendlefuls"})),
        (
            "path",
            json!({"type": "path", "value": "/shelves/ambermouth/lanterns/evening", "browse": {"type": "command", "op": "guide:browse"}}),
        ),
        ("colour", json!({"type": "colour", "value": "#3b82f6"})),
        ("check", json!({"type": "check", "value": true, "option": "a"})),
        ("check2", json!({"type": "check", "value": false, "option": "b"})),
        ("radio", json!({"type": "radio", "value": true, "option": "a"})),
        ("off", json!({"type": "switch", "value": false, "disabled": true})),
    ];
    let long = controls.into_iter().map(|(id, mut control)| {
        control["name"] = id.into();
        json!({"type": "ListItem", "id": id, "props": {"title": LABEL, "subtitle": HELP, "icon": "user", "control": control}})
    });
    // Short ones, one word that is too long for a small screen, and no help.
    let short = [
        ("short", "Name", "field"),
        ("word", WORD, "field"),
        ("wordswitch", WORD, "switch"),
        ("wordcheck", WORD, "check"),
    ];
    let short = short.into_iter().map(|(id, title, kind)| {
        json!({"type": "ListItem", "id": id, "props": {"title": title, "control": {"type": kind, "name": id, "value": "Sam"}}})
    });
    // A small picture of a guide before the label, and a control beside it or under.
    let looks = [
        ("look", json!({"type": "radio", "value": true, "option": "a"})),
        ("lookfield", json!({"type": "field", "value": CHOICE})),
    ];
    let looks = looks.into_iter().map(|(id, mut control)| {
        control["name"] = id.into();
        json!({"type": "ListItem", "id": id, "props": {"title": "Tidegate", "subtitle": "By the outer shelves", "guideLook": {"name": "classic"}, "control": control}})
    });
    let mut all: Vec<Value> = long.chain(short).chain(looks).collect();
    for (at, row) in all.iter_mut().enumerate() {
        row["focus"] = json!({"group": "rows", "order": at});
    }
    all
}

fn document(form: &str) -> Document {
    let case = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases/forms-secret-phone.json");
    let mut case: Value = serde_json::from_str(&std::fs::read_to_string(case).unwrap()).unwrap();
    case["input"]["request"]["formFactor"] = form.into();
    let case: Case = serde_json::from_value(case).unwrap();
    let modules = case.input.modules();
    let mut document = witty_screens::render(&case.input.page, &case.input.context(&modules)).unwrap();
    let node = |value: Value| -> Node { serde_json::from_value(value).unwrap() };
    let form = json!({"type": "Form", "id": "form", "props": {"title": LABEL, "submitLabel": CHOICE, "cancelLabel": "Leave the ondrels as they are"},
        "action": {"type": "command", "op": "guide:save"}, "children": [
            {"type": "List", "id": "rows", "props": {"title": LABEL}, "children": rows()},
            {"type": "ListItem", "id": "note", "focus": {"group": "note", "order": 0}, "props": {"title": LABEL, "subtitle": HELP,
                "control": {"type": "field", "multiline": true, "name": "note", "placeholder": HELP, "error": CHOICE}}}]});
    document.page.title = "Wishes".into();
    document.root.props.insert("title".into(), "Wishes".into());
    document.root.children = vec![node(form)];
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

/// What is cut, or lies over something else, among the words from a node on.
fn wrong(scene: &Scene, from: usize, text: &mut Text) -> Vec<String> {
    let mut wrong: Vec<String> = Vec::new();
    let words: Vec<_> = scene.nodes[from..]
        .iter()
        .filter_map(|node| match &node.paint {
            Paint::Text { text, style } if !text.is_empty() => Some((node, text, style)),
            _ => None,
        })
        .collect();
    for (at, (node, said, style)) in words.iter().enumerate() {
        let r = node.rect;
        let needs = text.measure(said, &style.lines(200), r.w + 0.5);
        if needs.height > r.h + 1.0 || needs.width > r.w + 1.0 {
            wrong.push(format!(
                "cut: {said:?} {r:?} of {} needs {} x {} in {} x {}",
                style.size, needs.width, needs.height, r.w, r.h
            ));
        }
        for (other, said_too, _) in &words[at + 1..] {
            if node.scroller == other.scroller && overlap(r, other.rect) {
                wrong.push(format!("over: {said:?} {r:?} and {said_too:?} {:?}", other.rect));
            }
        }
        // A box is around words, or away from them.
        for box_ in &scene.nodes[from..] {
            let b = box_.rect;
            let within =
                r.x + 1.0 >= b.x && r.right() <= b.right() + 1.0 && r.y + 1.0 >= b.y && r.bottom() <= b.bottom() + 1.0;
            if matches!(box_.paint, Paint::Box { .. }) && box_.scroller == node.scroller && overlap(r, b) && !within {
                wrong.push(format!("across a box: {said:?} {r:?} and {b:?}"));
            }
        }
    }
    wrong
}

#[test]
fn a_form_says_everything_whole() {
    let (mut text, mut bad) = (Text::default(), Vec::new());
    for (form, size) in DEVICES {
        for text_scale in [1.0, 1.3, 1.6, 2.0] {
            for right_to_left in [false, true] {
                let what = format!("{form} {} at {text_scale}{}", size.0, if right_to_left { " rtl" } else { "" });
                let space = Space { size, text_scale, right_to_left, ..Space::default() };
                // All of the page at once, as it is laid out for the window.
                let mut page = Page::new(document(form), space.clone(), &Theme::sample(), &mut text);
                let mut first = page.scene(&space, None, &mut text);
                let whole = first.scrollers[0].content;
                let mut seen = Vec::new();
                let mut y = 0.0;
                while y < whole {
                    first.scrollers[0].offset = y;
                    first = page.scene(&space, Some(&first), &mut text);
                    for node in &first.nodes {
                        if let Paint::Text { text, .. } = &node.paint {
                            seen.push(text.clone());
                        }
                        if node.scroller == Some(0)
                            && node.focus.is_some()
                            && (node.rect.x < -0.5 || node.rect.right() > size.0 + 0.5)
                        {
                            bad.push(format!("{what}: past the side: {:?}", node.rect));
                        }
                        // Everything can be scrolled clear of what stands at the foot.
                        if node.scroller == Some(0) && node.focus.is_some() && node.rect.bottom() > whole + 0.5 {
                            bad.push(format!("{what}: under the foot: {:?}", node.rect));
                        }
                    }
                    bad.extend(wrong(&first, 0, &mut text).into_iter().map(|why| format!("{what}: {why}")));
                    y += size.1 * 0.5;
                }
                for want in [
                    LABEL,
                    HELP,
                    WORD,
                    CHOICE,
                    "Leave the ondrels as they are",
                    "The ferries of Merrowbank are asleep by then",
                ] {
                    if !seen.iter().any(|said| said == want) {
                        bad.push(format!("{what}: {want:?} isn't there"));
                    }
                }
                // What each opens, over the page.
                for row in rows().iter().map(|row| row["id"].as_str().unwrap().to_owned()).chain(["note".to_owned()]) {
                    let mut page = Page::new(document(form), space.clone(), &Theme::sample(), &mut text);
                    let before = page.scene(&space, None, &mut text);
                    page.press(&row, "");
                    let after = page.scene(&space, Some(&before), &mut text);
                    let Some(from) = after.nodes.iter().position(|node| node.id == NodeId::of("page/picker/card"))
                    else {
                        continue;
                    };
                    bad.extend(
                        wrong(&after, from, &mut text).into_iter().map(|why| format!("{what}: card of {row}: {why}")),
                    );
                    let card = after.nodes[from].rect;
                    if card.y < 0.0 || card.bottom() > size.1 || card.x < 0.0 || card.right() > size.0 {
                        bad.push(format!("{what}: card of {row} is past the window: {card:?}"));
                    }
                    let Some(focus) = after.default_focus.and_then(|id| after.nodes.iter().find(|node| node.id == id))
                    else {
                        continue;
                    };
                    let typed = focus.access.as_ref().is_some_and(|access| access.role == witty_scene::Role::TextField);
                    let seen = after.on_screen(focus).0;
                    let inside = after.scrollers[focus.scroller.unwrap()].viewport;
                    if typed && (seen.bottom() > size.1 * 0.6 || seen.bottom() > inside.bottom() + 1.0) {
                        bad.push(format!("{what}: the field of {row} is where a keyboard is: {seen:?}"));
                    }
                }
            }
        }
    }
    let mut known = std::collections::HashSet::new();
    bad.retain(|line| known.insert(line.clone()));
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for line in &bad {
        *kinds.entry(line.split(' ').take(4).collect::<Vec<_>>().join(" ")).or_default() += 1;
    }
    assert!(
        bad.is_empty(),
        "{} wrong: {kinds:?}\n{}",
        bad.len(),
        bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn pictures_of_a_form() {
    let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") else { return };
    let folder = std::path::Path::new(&folder).join("forms");
    std::fs::create_dir_all(&folder).unwrap();
    let mut text = Text::default();
    for (form, size, text_scale) in [
        ("phone", (390.0, 2400.0), 1.0),
        ("phone", (320.0, 4400.0), 2.0),
        ("desktop", (1280.0, 1700.0), 1.0),
        ("tv", (1920.0, 2700.0), 1.0),
    ] {
        let space = Space { size, text_scale, ..Space::default() };
        let mut page = Page::new(document(form), space.clone(), &Theme::sample(), &mut text);
        let scene = page.scene(&space, None, &mut text);
        let pixels = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &Views::default());
        std::fs::write(folder.join(format!("{form}-{}.png", size.0)), pixels.into_png().unwrap()).unwrap();
    }
}
