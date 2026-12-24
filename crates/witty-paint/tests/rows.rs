//! The room under rows and grids: as much as the words of their cards need, and then the space between sections.
//! `WITTY_SNAPSHOTS` names a folder for pictures.

use serde_json::{Value, json};
use witty_page::{Page, Space, parse_items};
use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::{Paint, Scene};
use witty_screens::canned::Case;
use witty_screens::scene::Theme;
use witty_screens::{Document, Node};

const LONG: &str = "The Lanterns of Merrowbank and the Tidegate";

fn cards(id: &str, style: &str, count: usize, words: impl Fn(usize) -> Value) -> Vec<Value> {
    (0..count)
        .map(|at| {
            let mut props = words(at);
            props["style"] = style.into();
            json!({"type": "Card", "id": format!("{id}:{at}"), "props": props, "focus": {"group": id, "order": at},
                "action": {"type": "navigate", "to": format!("/item/{at}")}})
        })
        .collect()
}

const NAMES: [&str; 8] = ["Ondrel", "Wendle", "Quandrel", "Ferry", "Thistle", "Lantern", "Marsh", "Tide"];

fn section(kind: &str, id: &str, title: &str, style: &str, width: u32, cards: Vec<Value>) -> Value {
    json!({"type": kind, "id": id, "props": {"title": title, "cardStyle": style, "card": {"width": width},
        "seeAll": {"label": "See all", "route": "/all"}}, "children": cards})
}

/// A page such as Home: rows of wide cards, posters and covers, with and without a second line, and a grid.
fn home(form: &str) -> Document {
    let case = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases/forms-secret-phone.json");
    let mut case: Value = serde_json::from_str(&std::fs::read_to_string(case).unwrap()).unwrap();
    case["input"]["request"]["formFactor"] = form.into();
    let case: Case = serde_json::from_value(case).unwrap();
    let modules = case.input.modules();
    let mut document = witty_screens::render(&case.input.page, &case.input.context(&modules)).unwrap();
    let k = if form == "tv" { 2 } else { 1 };
    let name = |at: usize| NAMES[at % NAMES.len()];
    let mut help = section(
        "Shelf",
        "years",
        "New films",
        "poster",
        140 * k,
        cards("years", "poster", 12, |at| json!({"title": name(at), "subtitle": "1987"})),
    );
    help["props"]["subtitle"] = "What came to the shelves this week".into();
    let sections = [
        section(
            "Shelf",
            "on",
            "Continue watching",
            "landscape",
            240 * k,
            cards("on", "landscape", 9, |at| json!({"title": name(at), "subtitle": "S1 E4"})),
        ),
        help,
        section(
            "Shelf",
            "plain",
            "From your shelves",
            "poster",
            140 * k,
            cards("plain", "poster", 12, |at| json!({"title": name(at)})),
        ),
        section(
            "Shelf",
            "long",
            "Evenings by the sea",
            "poster",
            140 * k,
            cards(
                "long",
                "poster",
                12,
                |at| json!({"title": if at == 2 { LONG } else { name(at) }, "subtitle": "1991"}),
            ),
        ),
        section(
            "Shelf",
            "music",
            "Listen again",
            "square",
            150 * k,
            cards("music", "square", 10, |at| json!({"title": name(at), "subtitle": "The Ondrels"})),
        ),
        section(
            "Grid",
            "grid",
            "All films",
            "poster",
            140 * k,
            cards("grid", "poster", 14, |at| json!({"title": name(at), "subtitle": "1987"})),
        ),
    ];
    document.page.title = "Evening".into();
    document.root.props.insert("title".into(), "Evening".into());
    document.root.props.remove("actions");
    document.root.children = sections.into_iter().map(|c| serde_json::from_value::<Node>(c).unwrap()).collect();
    document
}

/// The words in the window with where they are.
fn words(scene: &Scene) -> Vec<(String, f32, f32)> {
    let of = |node: &witty_scene::Node| match &node.paint {
        Paint::Text { text, .. } if !text.is_empty() => {
            let at = scene.on_screen(node).0;
            Some((text.to_string(), at.y, at.bottom()))
        }
        _ => None,
    };
    scene.nodes.iter().filter_map(of).collect()
}

/// Lays the page out in one window as high as it is.
fn whole(document: &Document, size: (f32, f32), text_scale: f32, text: &mut Text) -> Scene {
    let space = Space { size, text_scale, ..Space::default() };
    let high = Page::new(document.clone(), space.clone(), &Theme::sample(), text).scene(&space, None, text).scrollers
        [0]
    .content;
    let space = Space { size: (size.0, high), ..space };
    Page::new(document.clone(), space.clone(), &Theme::sample(), text).scene(&space, None, text)
}

const HEADINGS: [&str; 6] =
    ["Continue watching", "New films", "From your shelves", "Evenings by the sea", "Listen again", "All films"];

#[test]
fn a_row_keeps_only_the_room_its_cards_need() {
    let mut text = Text::default();
    for (form, size, least, most) in [
        ("phone", (390.0, 844.0), 28.0, 36.0),
        ("phone", (320.0, 640.0), 28.0, 36.0),
        ("tablet", (820.0, 1180.0), 36.0, 48.0),
        ("desktop", (1280.0, 800.0), 36.0, 48.0),
        ("desktop", (3440.0, 1440.0), 36.0, 48.0),
        ("tv", (1920.0, 1080.0), 44.0, 62.0),
    ] {
        for text_scale in [1.0, 1.6, 2.0] {
            let scene = whole(&home(form), size, text_scale, &mut text);
            let said = words(&scene);
            for pair in HEADINGS.windows(2) {
                let (_, top, _) = said.iter().find(|(text, ..)| text == pair[1]).unwrap();
                let (_, from, _) = said.iter().find(|(text, ..)| text == pair[0]).unwrap();
                let foot = said
                    .iter()
                    .filter(|(text, y, _)| text != "See all" && y > from && y < top)
                    .map(|w| w.2)
                    .fold(0.0, f32::max);
                let gap = top - foot;
                // A title set smaller than a heading stands a little lower in its line, and a long name set smaller for
                // its longest word leaves some of its two lines: a name that comes later may fill them.
                let line = |what: &str| {
                    let of = |n: &witty_scene::Node| match &n.paint {
                        Paint::Text { text, style, .. } if text.starts_with(what) => Some(style.line),
                        _ => None,
                    };
                    scene.nodes.iter().find_map(of).unwrap()
                };
                let left =
                    if pair[0] == "Evenings by the sea" { 2.0 * (line("Ondrel") - line("The Lanterns")) } else { 0.0 };
                let more = 14.0 * text_scale + left;
                assert!(
                    gap >= least && gap <= most + more,
                    "{form} {} at {text_scale}: {gap} between {} and {}",
                    size.0,
                    pair[0],
                    pair[1]
                );
            }
        }
    }
}

#[test]
fn what_comes_later_moves_nothing() {
    let mut text = Text::default();
    let mut document = home("phone");
    // The first two rows are still to come, and a later page of the third has words of two lines.
    for row in &mut document.root.children[..2] {
        row.children.clear();
        row.state = "deferred".into();
        row.props.insert("more".into(), json!({"url": format!("/x/{}/more", row.id)}));
    }
    let space = Space { size: (390.0, 844.0), ..Space::default() };
    let mut page = Page::new(document, space.clone(), &Theme::sample(), &mut text);
    let mut scene = page.scene(&space, None, &mut text);
    scene.scrollers[0].offset = 700.0;
    let before = page.scene(&space, Some(&scene), &mut text);
    let place = |scene: &Scene, what: &str| {
        words(scene).into_iter().find(|(text, ..)| text == what).map(|(_, y, _)| y).unwrap()
    };
    let more = |id: &str, title: &str| {
        let items = cards(&format!("{id}+"), "poster", 6, |_| json!({"title": title}));
        parse_items(json!({"version": 9, "section": id, "items": items}).to_string().as_bytes()).unwrap()
    };
    page.fill(more("on", "Ferry"), &mut text);
    page.fill(more("years", "Ferry"), &mut text);
    let after = page.scene(&space, Some(&before), &mut text);
    assert!(
        (after.scrollers[0].content - before.scrollers[0].content).abs() > 1.0,
        "the rows that came are as high as the room was"
    );
    let (was, is) = (place(&before, "Evenings by the sea"), place(&after, "Evenings by the sea"));
    assert!((was - is).abs() < 1.0, "{was} became {is}");
    page.fill(more("plain", LONG), &mut text);
    let last = page.scene(&space, Some(&after), &mut text);
    assert_eq!(last.scrollers[0].content, after.scrollers[0].content);
}

#[test]
fn pictures_of_rows() {
    let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") else { return };
    let folder = std::path::Path::new(&folder).join("rows");
    std::fs::create_dir_all(&folder).unwrap();
    let mut text = Text::default();
    for (form, size) in [
        ("phone", (390.0, 844.0)),
        ("tablet", (820.0, 1180.0)),
        ("desktop", (1280.0, 800.0)),
        ("tv", (1920.0, 1080.0)),
        ("desktop", (3440.0, 1440.0)),
    ] {
        let scene = whole(&home(form), size, 1.0, &mut text);
        let pixels = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &Views::default());
        std::fs::write(folder.join(format!("{form}-{}.png", size.0)), pixels.into_png().unwrap()).unwrap();
    }
}
