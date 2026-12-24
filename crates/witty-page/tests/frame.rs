//! The frame around a page, for each way the menu is drawn.

use witty_mock_server::menu;
use witty_page::{Chrome, Page, Space, framed, parse, parse_menu};
use witty_scene::{Direction, Paint, Rgba};
use witty_screens::ServerName;
use witty_screens::scene::Theme;
use witty_text::Text;

const HOMES: [(&str, (f32, f32)); 3] =
    [("desktop", (1440.0, 900.0)), ("phone", (393.0, 852.0)), ("tv", (1920.0, 1080.0))];

fn size(form: &str) -> (f32, f32) {
    HOMES.iter().find(|(name, _)| *name == form).unwrap().1
}

fn chrome(form: &str, look: &str, right_to_left: bool, text: &mut Text) -> Chrome {
    let menu = parse_menu(&menu(form, look).unwrap()).unwrap();
    let space = Space { size: size(form), right_to_left, ..Space::default() };
    Chrome::new(menu, ServerName::plain("Test server"), &space, &Theme::sample(), text).expect("the menu has a shell")
}

#[test]
fn each_menu_style_is_on_the_side_the_look_says_and_focus_comes_in_from_there() {
    // The menu, the form, where focus goes to get into it, and the same way mirrored for a language read from the right.
    let cases = [
        ("a bar along the top", "desktop", "lumen", Direction::Up, Direction::Up),
        ("a sidebar", "desktop", "classic", Direction::Left, Direction::Right),
        ("a rail", "desktop", "compact", Direction::Left, Direction::Right),
        ("a bar of tabs at the foot", "phone", "lumen", Direction::Down, Direction::Down),
        ("a television's menu across the top", "tv", "lumen", Direction::Up, Direction::Up),
        ("a television's menu down the side", "tv", "compact", Direction::Left, Direction::Right),
    ];
    let mut text = Text::default();
    for (what, form, look, edge, mirrored) in cases {
        assert_eq!(chrome(form, look, false, &mut text).edge(), None, "{what} before a page shows it");
        for (right_to_left, want) in [(false, edge), (true, mirrored)] {
            let mut chrome = chrome(form, look, right_to_left, &mut text);
            let mut document = parse(&witty_mock_server::page("home", form, "").unwrap()).unwrap();
            document.layout.as_mut().unwrap().shell = parse_menu(&menu(form, look).unwrap()).unwrap().shell;
            assert!(framed(&document));
            chrome.show(&document, false);
            assert_eq!(chrome.edge(), Some(want), "{what}, right to left: {right_to_left}");
            assert_eq!(chrome.back_to_menu(), form == "tv", "{what}");
        }
    }
}

#[test]
fn a_page_without_a_frame_has_the_whole_screen() {
    let mut text = Text::default();
    let chrome = chrome("desktop", "classic", false, &mut text);
    let document = parse(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    assert!(!framed(&document));
    assert_eq!(chrome.page_space(&document).size, size("desktop"));
}

#[test]
fn a_sidebar_takes_room_from_the_page_and_a_page_in_it_is_laid_out_there() {
    let mut text = Text::default();
    let mut chrome = chrome("desktop", "classic", false, &mut text);
    let mut document = parse(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    document.layout.as_mut().unwrap().shell = parse_menu(&menu("desktop", "classic").unwrap()).unwrap().shell;
    let space = chrome.page_space(&document);
    assert!(space.insets.left > 100.0, "{:?}", space.insets);
    let mut page = Page::new(document.clone(), space.clone(), &Theme::sample(), &mut text);
    let mut scene = page.scene(&space, None, &mut text);
    let before = scene.nodes.len();
    document.page.route = "/".into();
    chrome.show(&document, false);
    chrome.paint(&mut scene, None, &mut text);
    assert!(scene.nodes.len() > before, "the frame adds to the page");
    // The entries are there to reach, and to read.
    for entry in ["Home", "Films", "Shows", "Search", "Settings"] {
        let found = scene.nodes.iter().any(|node| {
            node.access.as_ref().is_some_and(|access| access.label == entry)
                && node.focus.is_some()
                && node.action.is_some()
        });
        assert!(found, "{entry}");
    }
    let selected = scene.nodes.iter().any(|node| {
        node.access.as_ref().is_some_and(|access| access.label == "Home" && access.selected && node.focus.is_some())
    });
    assert!(selected, "the page that is open is the current entry");
}

#[test]
fn the_names_parts_are_drawn_in_their_colours() {
    let mut text = Text::default();
    let menu = parse_menu(&menu("desktop", "lumen").unwrap()).unwrap();
    let name = |parts: &str| -> ServerName {
        serde_json::from_str(&format!(r#"{{"name": "Ab", "parts": {parts}}}"#)).unwrap()
    };
    let server = name(
        r##"[{"text": "A", "color": {"kind": "static", "hex": "#3b82f6"}}, {"text": "b", "color": {"kind": "accent"}}]"##,
    );
    let space = Space { size: size("desktop"), ..Space::default() };
    let theme = Theme::sample();
    let mut chrome = Chrome::new(menu, server, &space, &theme, &mut text).unwrap();
    let mut document = parse(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    document.layout.as_mut().unwrap().shell = chrome_shell();
    document.page.route = "/".into();
    chrome.show(&document, false);
    let mut scene = witty_scene::Scene::new("Test", size("desktop"), &witty_scene::Theme::default());
    chrome.paint(&mut scene, None, &mut text);
    // The badge may draw the same letter, so look at every one drawn.
    let colours = |letter: &str| {
        scene
            .nodes
            .iter()
            .filter_map(|node| match &node.paint {
                Paint::Text { text, style, .. } if text == letter => Some(style.color),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(colours("A").contains(&Rgba([0x3b, 0x82, 0xf6, 255])), "the static part keeps its colour");
    // The accent part is drawn in the theme's brand colour (here as the badge, as the name has no more room).
    let accent = Rgba(theme.role("Frame", "brand").parts());
    assert!(colours("A").contains(&accent), "{:?}", colours("A"));
}

/// The owner's name, each word in a colour of its own, is whole and in those colours in every look, on every device,
/// also with a menu that is closed. With letters twice as large it may end early, after a whole word, with one "…".
#[test]
fn the_servers_name_is_whole_and_in_its_colours_in_every_look() {
    let mut text = Text::default();
    let mut wrong = Vec::new();
    let sizes = [("tablet", (820.0, 1180.0)), ("tablet", (768.0, 1024.0)), ("desktop", (1024.0, 700.0))];
    let looks = [
        "lumen",
        "rail",
        "stage",
        "aero",
        "classic",
        "classicCable",
        "classicSatellite",
        "compact",
        "paper",
        "marquee",
        "crossbar",
        "bigpicture",
        "dashboard",
        "retro",
    ];
    assert_eq!(looks.len(), witty_screens::catalogue::catalogue().experiences.len(), "every look there is");
    for look in looks {
        for (form, size) in HOMES.into_iter().chain(sizes) {
            for text_scale in [1.0, 2.0] {
                let menu = parse_menu(&menu(form, look).unwrap()).unwrap();
                let shell = menu.shell.clone();
                let server: ServerName = serde_json::from_str(
                    r##"{"name": "Lantern House Media", "parts": [
                        {"text": "Lantern ", "color": {"kind": "static", "hex": "#e03131"}},
                        {"text": "House ", "color": {"kind": "static", "hex": "#2f9e44"}},
                        {"text": "Media", "color": {"kind": "static", "hex": "#1c7ed6"}}]}"##,
                )
                .unwrap();
                let space = Space { size, text_scale, ..Space::default() };
                let Some(mut chrome) = Chrome::new(menu, server, &space, &Theme::sample(), &mut text) else { continue };
                let mut document = parse(&witty_mock_server::page("home", form, "").unwrap()).unwrap();
                document.layout.as_mut().unwrap().shell = shell;
                chrome.show(&document, false);
                let mut scene = witty_scene::Scene::new("Test", size, &witty_scene::Theme::default());
                chrome.paint(&mut scene, None, &mut text);
                let drawn: Vec<(&str, Rgba)> = scene
                    .nodes
                    .iter()
                    .filter_map(|node| match &node.paint {
                        Paint::Text { text, style, .. } => Some((text.trim(), style.color)),
                        _ => None,
                    })
                    .collect();
                let has =
                    |word: &str, colour: [u8; 3]| drawn.contains(&(word, Rgba([colour[0], colour[1], colour[2], 255])));
                let words =
                    [("Lantern", [0xe0, 0x31, 0x31]), ("House", [0x2f, 0x9e, 0x44]), ("Media", [0x1c, 0x7e, 0xd6])];
                let shown = words.iter().take_while(|(word, colour)| has(word, *colour)).count();
                let dots = drawn.iter().filter(|(word, _)| *word == "…").count();
                let whole = shown == 3 && dots == 0;
                if !whole && !(text_scale > 1.0 && shown > 0 && dots == 1) {
                    wrong.push(format!("{look} {form} {size:?} at {text_scale}: {shown} words, {dots} ellipses"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn chrome_shell() -> Option<witty_screens::Shell> {
    parse_menu(&menu("desktop", "lumen").unwrap()).unwrap().shell
}
