//! What a television shows across the room, drawn in memory: the menu with focus on it, and cards with focus in every
//! shelf of a page. Set `WITTY_SNAPSHOTS` to a folder to look at the pictures, and `WITTY_LOOKS` to some looks.

use serde_json::{Value, json};
use witty_page::{Chrome, Page, Space, parse, parse_menu};
use witty_paint::{Marks, Pictures, Pixmap, Text, Views, render};
use witty_scene::{NodeId, Paint, Rect, Rgba, Scene, TextStyle, When};
use witty_screens::scene::Theme;
use witty_screens::{ServerName, catalogue, themes};

const SIZE: (f32, f32) = (1920.0, 1080.0);
/// How much larger the apps draw what has focus on a television.
const LIFT: f32 = 1.06;
/// The smallest text of a television's.
const SMALLEST: f32 = 22.0;

/// Shelves of a page: what each is called, how its cards look, how wide they are, and their titles.
const SHELVES: [(&str, &str, i64, &[&str]); 5] = [
    (
        "Evening",
        "progress",
        420,
        &["The Harbour at Night", "Lanterns", "Two Rivers", "Salt", "North", "A Long Way Down"],
    ),
    (
        "Paper",
        "book",
        180,
        &[
            "Quillfeather Fells",
            "A Quillfeatherstonehaughton",
            "Fern-and-Willow",
            "Moss",
            "Reeds",
            "Tern",
            "Alder",
            "Larch",
            "Birch",
            "Hazel",
        ],
    ),
    (
        "Pictures",
        "poster",
        250,
        &[
            "Marshwandering Days",
            "The Old Mill",
            "Under the Hill",
            "The Long Way Round to the Harbour Again",
            "Fern-and-Willow Almanac Days Revisited",
            "Heath",
            "Moor",
            "Fen",
        ],
    ),
    (
        "Sound",
        "album",
        300,
        &[
            "漢字仮名交文章題名漢字仮名交文章題名",
            "Windmills",
            "Embers",
            "Drift",
            "Tide",
            "Gale",
            "Rime",
            "Dusk",
            "Dawn",
        ],
    ),
    (
        "Last",
        "book",
        180,
        &["Thistledownweathervane", "Rook", "Wren", "Lark", "Swift", "Finch", "Heron", "Crane", "Plover", "Curlew"],
    ),
];

struct Tv {
    page: Page,
    chrome: Chrome,
    space: Space,
    scene: Scene,
    theme: Theme,
    text: Text,
}

impl Tv {
    fn new(look: &str) -> Self {
        let own = catalogue::experience(look).map(|look| look.theme.clone()).filter(|theme| !theme.is_empty());
        let theme = Theme::named(&own.unwrap_or_else(|| themes::DEFAULT_THEME.into())).unwrap();
        let mut text = Text::default();
        // More libraries than a bar has room for.
        let mut menu: Value = serde_json::from_slice(&witty_mock_server::menu("tv", look).unwrap()).unwrap();
        for (at, name) in ["Music", "Books", "Photos", "Games", "Concerts", "Radio Plays", "Lectures", "Home Movies"]
            .iter()
            .enumerate()
        {
            let library = json!({"id": format!("library-{}", at + 10), "label": name, "icon": "list", "kind": "page",
                "route": format!("/library/{}", at + 10), "placement": "primary", "page": "library"});
            menu["items"].as_array_mut().unwrap().insert(3 + at, library);
        }
        let menu = parse_menu(&serde_json::to_vec(&menu).unwrap()).unwrap();
        let mut page: Value = serde_json::from_slice(&witty_mock_server::page("home", "tv", "").unwrap()).unwrap();
        page["page"]["route"] = "/".into();
        page["layout"]["shell"] = serde_json::to_value(&menu.shell).unwrap();
        let children = page["root"]["children"].as_array_mut().unwrap();
        // The page's own keys stay at its foot.
        children.retain(|node| node["type"] == "Dock");
        assert_eq!(children.len(), 1, "a television's page has its keys");
        for (at, (name, style, width, titles)) in SHELVES.iter().enumerate() {
            let cards: Vec<Value> = titles.iter().enumerate().map(|(card, title)| {
                json!({"type": "Card", "id": format!("{name}:{card}"),
                    "props": {"title": title, "subtitle": "Someone", "style": style, "image": {"url": ""}},
                    "focus": {"group": name, "order": 0}, "action": {"type": "navigate", "to": format!("/item/{card}")}})
            }).collect();
            children.insert(
                at,
                json!({"type": "Shelf", "id": name, "children": cards,
                "props": {"title": name, "cardStyle": style, "card": {"width": width}, "total": titles.len()}}),
            );
        }
        let document = parse(&serde_json::to_vec(&page).unwrap()).unwrap();
        let base = Space { size: SIZE, ..Space::default() };
        let mut chrome = Chrome::new(menu, ServerName::plain("Test server"), &base, &theme, &mut text).unwrap();
        let space = chrome.page_space(&document);
        chrome.show(&document, false);
        let mut page = Page::new(document, space.clone(), &theme, &mut text);
        let scene = page.scene(&space, None, &mut text);
        let mut tv = Self { page, chrome, space, scene, theme, text };
        tv.draw();
        tv
    }

    fn draw(&mut self) {
        let before = self.scene.clone();
        self.scene = self.page.scene(&self.space, Some(&before), &mut self.text);
        self.chrome.set_dock(self.page.dock_height());
        self.chrome.set_clock("19:30");
        self.chrome.paint(&mut self.scene, Some(&before), &mut self.text);
        (self.scene.far, self.scene.lift) = (true, LIFT);
    }

    /// Goes to a node as the app does: it is scrolled to, and what is near there is drawn.
    fn go(&mut self, id: NodeId) {
        assert!(self.scene.node(id).is_some(), "what focus goes to is near");
        self.page.reveal(&mut self.scene, id);
        self.page.focused(&self.scene, id);
        self.draw();
    }

    /// Goes to a card of a shelf that is near, one card at a time from its first.
    fn walk(&mut self, shelf: &str, card: usize) -> NodeId {
        for at in 0..=card {
            self.go(NodeId::of(&format!("{shelf}:{at}")));
        }
        NodeId::of(&format!("{shelf}:{card}"))
    }

    fn pixels(&mut self, focused: Option<NodeId>) -> Pixmap {
        let marks = Marks { focused, ..Marks::default() };
        render(&self.scene, 1.0, marks, &mut self.text, &Pictures::default(), None, &Views::default())
    }

    fn named(&self, label: &str) -> NodeId {
        let node = self
            .scene
            .nodes
            .iter()
            .find(|node| node.focus.is_some() && node.access.as_ref().is_some_and(|access| access.label == label));
        node.unwrap_or_else(|| panic!("no {label}")).id
    }

    /// The ring around what has focus as it is drawn, grown with it about its middle, and its line's colour and width.
    fn ring(&self, id: NodeId) -> (Rect, f32, Rgba) {
        let node = self.scene.node(id).unwrap();
        let ring = self.scene.nodes.iter().find_map(|ring| match &ring.paint {
            Paint::Box { border: Some((thick, line)), .. } if ring.when == When::Focused(id) => {
                Some((ring, *thick, *line))
            }
            _ => None,
        });
        let (ring, thick, line) = ring.expect("a ring");
        let (at, of) = (self.scene.on_screen(ring).0, self.scene.on_screen(node).0);
        let (x, y) = (of.x + of.w / 2.0, of.y + of.h / 2.0);
        (Rect::new(x + (at.x - x) * LIFT, y + (at.y - y) * LIFT, at.w * LIFT, at.h * LIFT), thick * LIFT, line)
    }
}

fn save(name: &str, pixels: &Pixmap) {
    if let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") {
        let folder = std::path::Path::new(&folder).join("tv");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.png")), pixels.clone().into_png().unwrap()).unwrap();
    }
}

fn wanted(look: &str) -> bool {
    std::env::var("WITTY_LOOKS").map_or(true, |looks| looks.split(',').any(|one| one == look))
}

fn at(pixels: &Pixmap, x: f32, y: f32) -> [u8; 3] {
    let pixel = pixels.data()[y as usize * usize::from(pixels.width()) + x as usize];
    [pixel.r, pixel.g, pixel.b]
}

/// How well two colours are told apart, as WCAG counts it.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let light = |colour: [u8; 3]| {
        let [r, g, b] = colour.map(|part| {
            let part = f32::from(part) / 255.0;
            if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// In every look, the ground means the page that is open and the ring means where focus is: More has the ring alone,
/// open or closed, in the full text colour, and Home keeps its ground also under the ring.
#[test]
fn focus_in_the_menu_is_a_ring_and_the_ground_is_the_open_pages() {
    let mut weak = Vec::new();
    for look in catalogue::catalogue().experiences.iter().map(|look| look.id.as_str()).filter(|look| wanted(look)) {
        let mut tv = Tv::new(look);
        // What is always drawn in the place of an entry: its own look, without the ring.
        let drawn = |tv: &Tv, id: NodeId| -> Vec<Paint> {
            let of = tv.scene.node(id).unwrap();
            let inside = |at: &Rect| {
                at.x >= of.rect.x
                    && at.y >= of.rect.y
                    && at.right() <= of.rect.right()
                    && at.bottom() <= of.rect.bottom()
            };
            let nodes = tv
                .scene
                .nodes
                .iter()
                .filter(|node| node.scroller == of.scroller && node.when == When::Always && inside(&node.rect));
            nodes.map(|node| node.paint.clone()).filter(|paint| *paint != Paint::None).collect()
        };
        let home = tv.named("Home");
        let bare = tv.pixels(None);
        // A menu down the side scrolls instead, and has no More.
        if let Some(more) = tv
            .scene
            .nodes
            .iter()
            .find(|node| node.focus.is_some() && node.access.as_ref().is_some_and(|access| access.label == "More"))
            .map(|node| node.id)
        {
            let closed = drawn(&tv, more);
            tv.chrome.pick(tv.chrome.stop_of(more).unwrap());
            tv.draw();
            assert!(tv.chrome.list_open(), "{look}");
            assert_eq!(drawn(&tv, more), closed, "{look}: More open looks as if it were the page");
            let pixels = tv.pixels(Some(more));
            save(&format!("menu-{look}"), &pixels);
            // Its word has the colour the open page's has, or stands on another ground where that one is filled.
            let full = tv.scene.nodes.iter().any(|node| {
                node.when == When::Focused(more)
                    && matches!(&node.paint, Paint::Text { text, .. } if text.eq_ignore_ascii_case("more"))
            });
            let ink = |paints: &[Paint]| {
                paints.iter().find_map(|paint| match paint {
                    Paint::Text { style, .. } => Some(style.color),
                    _ => None,
                })
            };
            let same = ink(&closed) == ink(&drawn(&tv, home));
            assert!(
                full || same || matches!(look, "classicCable" | "classicSatellite"),
                "{look}: the word with focus is as quiet as the others"
            );
        }
        for id in [home].into_iter().chain(
            tv.scene
                .nodes
                .iter()
                .find(|node| node.focus.is_some() && node.access.as_ref().is_some_and(|access| access.label == "More"))
                .map(|node| node.id),
        ) {
            let pixels = tv.pixels(Some(id));
            let (ring, thick, _) = tv.ring(id);
            // Over its words, inside the ring: the same as without focus, so it got no ground of its own.
            let over = (ring.x + ring.w / 2.0, ring.y + thick + 12.0);
            let ground = contrast(at(&pixels, over.0, over.1), at(&bare, over.0, over.1));
            assert!(ground < 1.05, "{look}: focus put a ground there, {ground:.2}:1");
            let half = thick / 2.0;
            let (x, y) = (ring.x + ring.w / 2.0, ring.y + ring.h / 2.0);
            for (side, x, y) in [
                ("top", x, ring.y + half),
                ("foot", x, ring.bottom() - half),
                ("start", ring.x + half, y),
                ("end", ring.right() - half, y),
            ] {
                // Against what was there: the ring is seen by what it changes.
                let told = contrast(at(&pixels, x, y), at(&bare, x, y));
                if told < 3.0 {
                    weak.push(format!("{look}: {side} of the ring is {told:.1}:1"));
                }
            }
        }
    }
    assert!(weak.is_empty(), "{weak:#?}");
}

/// First, middle and last card of every shelf, going down and up again: the ring is whole at its sides and corners, and
/// everything the card says is over the keys at the foot.
#[test]
fn a_card_with_focus_is_whole_with_its_ring_and_its_words_in_every_shelf() {
    let named = std::env::var("WITTY_LOOKS").unwrap_or_else(|_| "lumen,paper".into());
    for look in named.split(',') {
        let mut tv = Tv::new(look);
        let foot = SIZE.1 - tv.space.insets.bottom - tv.page.dock_height();
        assert!(foot < SIZE.1 - 60.0, "{look}: there are keys at the foot");
        let down = 0..SHELVES.len();
        for (way, shelves) in [("down", down.clone().collect::<Vec<_>>()), ("up", down.rev().collect())] {
            for shelf in shelves {
                let (name, .., titles) = SHELVES[shelf];
                let cards = if way == "down" { vec![0, 3, titles.len() - 1] } else { vec![0] };
                for card in cards {
                    let id = tv.walk(name, card);
                    let what = format!("{look}: card {card} of {name}, going {way}");

                    let (ring, thick, line) = tv.ring(id);
                    let pixels = tv.pixels(Some(id));
                    if way == "down" {
                        save(&format!("{look}-{name}-{card}"), &pixels);
                    }
                    let node = tv.scene.node(id).unwrap();
                    let of = tv.scene.on_screen(node).0;
                    let low = of.y + of.h / 2.0 + of.h / 2.0 * LIFT;
                    assert!(low.max(ring.bottom()) <= foot, "{what}: it ends at {low}, under the keys at {foot}");
                    let half = thick / 2.0;
                    let radius = tv.theme.shape.get("card").copied().unwrap_or(10.0) * LIFT + 8.0 * LIFT - half;
                    // A corner's middle, on its curve.
                    let turn = half + radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2);
                    let (x, y) = (ring.x + ring.w / 2.0, ring.y + ring.h / 2.0);
                    for (part, x, y) in [
                        ("top", x, ring.y + half),
                        ("foot", x, ring.bottom() - half),
                        ("start", ring.x + half, y),
                        ("end", ring.right() - half, y),
                        ("top start", ring.x + turn, ring.y + turn),
                        ("top end", ring.right() - turn, ring.y + turn),
                        ("foot start", ring.x + turn, ring.bottom() - turn),
                        ("foot end", ring.right() - turn, ring.bottom() - turn),
                    ] {
                        let [r, g, b] = at(&pixels, x, y);
                        let near = [r, g, b].iter().zip(&line.0).all(|(a, b)| a.abs_diff(*b) < 60);
                        assert!(near, "{what}: the {part} of its ring is {:?} at {x}, {y}, not {line:?}", [r, g, b]);
                    }
                }
            }
        }
    }
}

/// No word of a card's title goes on on the next line: a wide one is set smaller, and one too wide for that is cut.
#[test]
fn no_word_of_a_title_is_broken_on_a_card() {
    let mut tv = Tv::new("lumen");
    let (mut smaller, mut cut, mut spaceless) = (0, 0, 0);
    for (name, .., titles) in SHELVES {
        for (card, title) in titles.iter().enumerate() {
            let id = tv.walk(name, card);
            let of = tv.scene.node(id).unwrap();
            // The title under the picture, and the one on a drawn cover.
            let begin: String = title.chars().take(5).collect();
            let said: Vec<_> = tv
                .scene
                .nodes
                .iter()
                .filter(|node| node.scroller == of.scroller)
                .filter_map(|node| match &node.paint {
                    Paint::Text { text, style } if text.starts_with(&begin) => {
                        Some((text.clone(), *style, node.rect.w))
                    }
                    _ => None,
                })
                .collect();
            assert!(!said.is_empty(), "{title} isn't drawn");
            for (words, style, width) in said {
                let layout = tv.text.layout(&words, &style, width);
                let lines: Vec<std::ops::Range<usize>> = layout.lines().map(|line| line.text_range()).collect();
                if words.starts_with('漢') {
                    spaceless += lines.len() - 1;
                    continue;
                }
                // The laid out text is cut where its lines end; up to there it is the words.
                for end in lines.iter().rev().skip(1).map(|line| line.end) {
                    let before = words[..end].chars().next_back().unwrap();
                    assert!(before.is_whitespace() || before == '-', "{words:?} is broken after {:?}", &words[..end]);
                }
                // All its lines, of which only the first are seen when there are more than the card has room for.
                let all = tv.text.layout(&words, &TextStyle { max_lines: usize::MAX, ..style }, width);
                let over = all.len() > style.max_lines;
                if width > 170.0 && title.contains('-') {
                    // Set smaller, it is all there, or its first word is not parted at the hyphens.
                    let first = all.lines().next().map_or("", |line| words[line.text_range()].trim_end());
                    assert!(!over || first == "Fern-and-Willow", "{words:?} is parted and ends in an ellipsis");
                    assert!(style.size < 38.0, "{words:?} is {} high", style.size);
                }
                if width > 170.0 && title.starts_with("The Long Way") {
                    assert!(over && style.size >= 38.0, "{words:?} is {} high", style.size);
                }
                if width > 170.0 {
                    // The one under the picture; a cover's letters go by the cover's size.
                    assert!(style.size >= SMALLEST, "{words:?} is {} high", style.size);
                    smaller += usize::from(style.size < 38.0);
                    cut += usize::from(words.ends_with('…'));
                }
            }
        }
    }
    assert!(smaller > 0, "a wide word is set smaller");
    assert!(cut > 0, "a word too wide for the smallest size is cut");
    assert!(spaceless > 0, "text without spaces breaks between its letters");
}
