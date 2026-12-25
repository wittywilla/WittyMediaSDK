//! A made-up page of games as an app draws it: covers in the forms they came on, the piece that goes on with the last
//! one, and a cover flow. With `WITTY_SNAPSHOTS` naming a folder it writes the pictures too.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use witty_page::{Page, Space};
use witty_paint::{Marks, Pictures, Pixmap, Text, Views, render};
use witty_scene::{NodeId, Paint, Scene};
use witty_screens::scene::Theme;
use witty_screens::{
    Document, Each, Facet, Item, RenderContext, Resolver, SourceError, SourceRequest, SourceResult, profile_for,
};

const SCREENS: [(&str, &str, (f32, f32), f32); 4] = [
    ("tv", "tv", (1920.0, 1080.0), 1.0),
    ("desktop", "desktop", (1440.0, 900.0), 1.0),
    ("ultrawide", "desktop", (3440.0, 1440.0), 1.0),
    ("phone", "phone", (390.0, 844.0), 2.0),
];

/// Name, form, colour, what is said under it, and whether it has a picture.
const GAMES: [(&str, &str, &str, &str, bool); 13] = [
    ("Lantern Run", "cartridge", "#8f7cf2", "Sixteen · 1993", true),
    ("Paper Boats", "disc", "#4f7fd8", "Silver disc · 1999", true),
    ("Tin Rockets", "cartridge-notched", "#8fbd4a", "Pocket · 1991", true),
    ("Night Ferry", "cartridge-wide", "#31343f", "Wide 64 · 1997", true),
    ("The Long Way Round to the Orchard", "marquee", "#e5a02e", "Arcade · 1986", false),
    ("Marble Hills", "box", "#b8452f", "Home computer · 1989", true),
    ("Kite Season", "card", "#e9ebf0", "Card · 2006", true),
    ("Low Tide", "tape", "#3d4350", "Tape · 1984", false),
    ("Clockwork", "floppy", "#2f6fb5", "Floppy · 1990", true),
    ("Snow Line", "cartridge", "#e8584f", "Eight · 1988", false),
    ("Orchard", "marquee", "#d43d6a", "Arcade · 1984", true),
    ("Cloud Harbour", "disc", "#2ba36f", "Silver disc · 2001", false),
    ("Quiet Machines", "", "", "Something else", true),
];

struct Games;

fn game(at: usize) -> Item {
    let (name, form, colour, says, pictured) = GAMES[at % GAMES.len()];
    let images: BTreeMap<String, String> =
        if pictured { [("poster".to_owned(), format!("/cover/{at}"))].into() } else { BTreeMap::new() };
    Item {
        id: at.to_string(),
        kind: "game".into(),
        title: name.into(),
        subtitle: says.into(),
        route: format!("/item/{at}"),
        progress: if at == 1 { 0.4 } else { 0.0 },
        form: form.into(),
        form_colour: colour.into(),
        images: images.into_iter().collect(),
        ..Item::default()
    }
}

impl Resolver for Games {
    fn items(&self, asked: &SourceRequest) -> Result<SourceResult, SourceError> {
        let mut items: Vec<Item> = (0..GAMES.len()).map(game).collect();
        if asked.source.get("type") == Some(&"browse".into()) {
            // A long library in the order of its titles, with no pictures and on nothing it came on.
            let one = |at: usize| {
                let letter = char::from(b'A' + u8::try_from(at / 10).unwrap());
                Item {
                    title: format!("{letter}lder Road {}", at % 10 + 1),
                    form: String::new(),
                    images: [].into(),
                    ..game(at)
                }
            };
            let total = 260;
            items = (asked.offset..total.min(asked.offset + asked.limit)).map(one).collect();
            return Ok(SourceResult { total, items, ..SourceResult::default() });
        } else if asked.source.get("type") == Some(&"random".into()) {
            items.truncate(2);
            (items[0].form, items[1].form_colour) = ("spaceship".into(), "blue".into());
        } else if asked.limit == 1 {
            let (id, action) = ("0", |id: &str| json!({"type": "navigate", "to": format!("/{id}/0")}));
            items = vec![Item {
                subtitle: "Sixteen · The mill at the river · 3 h 20 min · played yesterday".into(),
                actions: serde_json::from_value(json!([
                    {"id": "resume", "label": "Resume", "icon": "play", "action": action("play")},
                    {"id": "restart", "label": "From the start", "icon": "replay", "action": action("restart")},
                ]))
                .unwrap(),
                ..game(id.parse().unwrap())
            }];
            if asked.source.get("type") == Some(&"continueWatching".into()) {
                items[0].images.insert("screen".into(), "/screen/0".into());
            }
        }
        Ok(SourceResult { total: items.len(), items, ..SourceResult::default() })
    }
    fn each(&self, _: &str, _: &[String], _: usize) -> Result<Vec<Each>, SourceError> {
        Ok(Vec::new())
    }
    fn subject(&self) -> Result<Item, SourceError> {
        Err(SourceError::NotFound)
    }
    fn seasons(&self, _: &str) -> Result<Vec<Item>, SourceError> {
        Ok(Vec::new())
    }
    fn facets(&self, _: &str, _: &[String]) -> Result<Vec<Facet>, SourceError> {
        Ok(Vec::new())
    }
}

fn document(form: &str, sections: Value) -> Document {
    let page = json!({"id": "games", "kind": "custom", "title": "Games", "sections": sections});
    let ctx = RenderContext {
        profile: profile_for(form, ""),
        locale: "en".into(),
        profile_kind: "adult".into(),
        resolver: Some(&Games),
        ..RenderContext::default()
    };
    witty_screens::render(&serde_json::from_value(page).unwrap(), &ctx).unwrap()
}

/// A dark and a light theme of a made-up world of games.
fn look(name: &str) -> Theme {
    let tokens: &[(&str, &str)] = match name {
        "glow" => &[
            ("bg", "#14123f"),
            ("bg2", "#1a184a"),
            ("bg3", "#211f55"),
            ("bg4", "#2f2d6b"),
            ("fg", "#f6f5ff"),
            ("fg2", "#c5c2ea"),
            ("fg3", "#a9a6d6"),
            ("accent", "#4be3c1"),
            ("accentHover", "#6cebce"),
            ("accentText", "#4be3c1"),
            ("accentFg", "#06281f"),
            ("focus", "#ffffff"),
            ("border", "#ffffff26"),
        ],
        _ => &[
            ("bg", "#f3ead9"),
            ("bg2", "#f8f1e4"),
            ("bg3", "#fffaf0"),
            ("bg4", "#e6d9c1"),
            ("fg", "#2e2218"),
            ("fg2", "#635343"),
            ("fg3", "#6f5e4d"),
            ("accent", "#a8391f"),
            ("accentHover", "#8f2f19"),
            ("accentText", "#a8391f"),
            ("accentFg", "#ffffff"),
            ("focus", "#2e2218"),
            ("border", "#2e221833"),
        ],
    };
    let mut theme = Theme::sample().with(&tokens.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect());
    theme.shape.insert("radius".into(), if name == "glow" { 18.0 } else { 10.0 });
    theme
}

/// Made-up covers and a made-up screen: a sky, a disc in it, and hills or towers.
fn drawn(scene: &Scene) -> Pictures {
    let mut all = Pictures::default();
    for node in &scene.nodes {
        let Paint::Image { url, .. } = &node.paint else { continue };
        if url.is_empty() || all.contains(url) {
            continue;
        }
        let at: u32 = url.bytes().filter(u8::is_ascii_digit).fold(0, |n, b| n * 10 + u32::from(b - b'0'));
        let (w, h) = if url.starts_with("/screen") { (256_i32, 192_i32) } else { (420, 600) };
        const SKIES: [([i32; 3], [i32; 3], [i32; 3]); 6] = [
            ([38, 26, 92], [226, 104, 92], [28, 20, 58]),
            ([92, 190, 226], [240, 236, 200], [26, 98, 140]),
            ([250, 196, 84], [236, 110, 66], [110, 38, 48]),
            ([12, 24, 60], [46, 108, 150], [8, 14, 34]),
            ([120, 66, 150], [250, 170, 170], [58, 28, 88]),
            ([190, 226, 170], [250, 244, 206], [52, 112, 84]),
        ];
        let (top, low, land) = SKIES[at as usize % SKIES.len()];
        let mut pixels = Pixmap::new(w as u16, h as u16);
        for (i, pixel) in pixels.data_as_u8_slice_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            let sun = (x - w * 3 / 5).pow(2) + (y - h * 2 / 5).pow(2) < (w / 5).pow(2);
            let far = |k: i32| ((x * 6 / w + k + at as i32) * 37 % 11) * h / 60;
            let hill = |f: f32, by: f32| ((x as f32 / w as f32 * f + by).sin() * h as f32 * 0.06) as i32;
            let ground = if at % 2 == 0 { h * 7 / 10 + hill(7.0, at as f32) } else { h * 7 / 10 - far(0) };
            let front = h * 17 / 20 + hill(5.0, 2.0);
            for part in 0..3 {
                let sky = (top[part] * (h - y) + low[part] * y) / h;
                pixel[part] = match () {
                    () if y > front => land[part] / 2,
                    () if y > ground => land[part],
                    () if sun => (sky + 255) / 2,
                    () => sky,
                } as u8;
            }
            pixel[3] = 255;
        }
        all.insert(url.clone(), Arc::new(pixels));
    }
    all
}

struct Shown {
    page: Page,
    space: Space,
    scene: Scene,
    text: Text,
    lift: f32,
}

impl Shown {
    fn new(form: &str, size: (f32, f32), theme: &str, sections: Value, more: impl Fn(&mut Space)) -> Self {
        let mut space = Space { size, ..Space::default() };
        more(&mut space);
        let mut text = Text::default();
        let mut page = Page::new(document(form, sections), space.clone(), &look(theme), &mut text);
        let scene = page.scene(&space, None, &mut text);
        let mut shown = Self { page, space, scene, text, lift: if form == "tv" { 1.06 } else { 1.0 } };
        shown.draw();
        shown
    }

    fn draw(&mut self) {
        let before = self.scene.clone();
        self.scene = self.page.scene(&self.space, Some(&before), &mut self.text);
        (self.scene.far, self.scene.lift) = (self.lift > 1.0, self.lift);
    }

    /// Goes to a node as the app does.
    fn go(&mut self, id: NodeId) {
        self.page.reveal(&mut self.scene, id);
        self.page.focused(&self.scene, id);
        self.draw();
    }

    fn save(&mut self, name: &str, scale: f32, focused: Option<NodeId>) {
        let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS").map(std::path::PathBuf::from) else { return };
        let marks = Marks { focused, ..Marks::default() };
        let covers = drawn(&self.scene);
        let shot = render(&self.scene, scale, marks, &mut self.text, &covers, None, &Views::default());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.png")), shot.into_png().unwrap()).unwrap();
    }

    fn card(&self, title: &str) -> NodeId {
        let named =
            |n: &&witty_scene::Node| n.focus.is_some() && n.access.as_ref().is_some_and(|a| a.label.contains(title));
        self.scene.nodes.iter().find(named).unwrap_or_else(|| panic!("{title} is near")).id
    }
}

fn shelf(id: &str, title: &str, props: Value) -> Value {
    let mut all = json!({"title": title, "cardStyle": "case", "maxItems": 13});
    all.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
    json!({"id": id, "component": "Shelf", "props": all, "source": {"type": "recommended"}})
}

#[test]
fn covers_are_drawn_in_their_forms_and_a_plain_picture_can_be_chosen() {
    for (screen, form, size, scale) in SCREENS {
        for theme in ["glow", "paper"] {
            let sections = json!([
                shelf("m", "Medium", json!({"cardSize": "m"})),
                shelf("l", "Large", json!({"cardSize": "l"})),
                shelf("s", "Small", json!({"cardSize": "s"})),
                shelf("plain", "Plain pictures", json!({"cardStyle": "poster"})),
            ]);
            let mut shown = Shown::new(form, size, theme, sections, |_| ());
            assert!(shown.scene.nodes.iter().any(|n| matches!(n.paint, Paint::Shape { .. })), "{screen}");
            let first = shown.card("Lantern Run");
            shown.save(&format!("cards-{screen}-{theme}"), scale, Some(first));
            for (name, by) in [("large", 0.9), ("plain", 1.8)] {
                if let Some(page) = shown.scene.scrollers.first_mut() {
                    page.offset = (size.1 * by).min((page.content - page.viewport.h).max(0.0));
                }
                shown.draw();
                shown.save(&format!("cards-{name}-{screen}-{theme}"), scale, None);
            }
            for style in ["case", "game"] {
                let props = json!({"title": "All games", "cardStyle": style});
                let all =
                    json!([{"id": "all", "component": "Grid", "props": props, "source": {"type": "recommended"}}]);
                let mut grid = Shown::new(form, size, theme, all, |_| ());
                let last = grid.card("Paper Boats");
                grid.save(&format!("grid-{style}-{screen}-{theme}"), scale, Some(last));
            }
        }
    }
}

/// A long grid in the order of its titles has a heading for each letter, but for a television's; in another order, or
/// with few games, it has none. A game with no picture has its title on its cover.
#[test]
fn a_long_library_has_its_letters() {
    for (screen, form, size, scale) in SCREENS {
        for theme in ["glow", "paper"] {
            let page = |sort: &str, source: &str| {
                let props = json!({"cardStyle": "game", "title": "All games"});
                let bar = json!({"target": "all", "fields": [], "sorts": [sort, "year"]});
                let source = json!({"type": source, "filterable": true});
                Shown::new(
                    form,
                    size,
                    theme,
                    json!([
                        {"id": "bar", "component": "FilterBar", "props": bar},
                        {"id": "all", "component": "Grid", "props": props, "source": source},
                    ]),
                    |_| (),
                )
            };
            let heads = |shown: &Shown| -> Vec<String> {
                let own = shown.scene.nodes.iter().filter_map(|n| n.access.as_ref()).map(|a| a.label.clone());
                own.filter(|l| l.chars().count() == 1).collect()
            };
            let mut long = page("title", "browse");
            long.save(&format!("letters-{screen}-{theme}"), scale, None);
            // In a very wide window a letter's cards don't fill a row.
            let has = !["tv", "ultrawide"].contains(&screen);
            assert_eq!(heads(&long).first().map(String::as_str), has.then_some("A"), "{screen}");
            assert!(heads(&page("added", "browse")).is_empty(), "{screen}: in another order");
            assert!(heads(&page("title", "recommended")).is_empty(), "{screen}: a short one");
        }
    }
}

fn goes_on(source: &str) -> Value {
    let props = json!({"style": "continue", "title": "Go on where you stopped"});
    json!({"id": "again", "component": "Hero", "props": props, "source": {"type": source}})
}

#[test]
fn a_page_opens_with_the_game_to_go_on_with() {
    for (screen, form, size, scale) in SCREENS {
        for theme in ["glow", "paper"] {
            let sections = |source| json!([goes_on(source), shelf("m", "Your games", json!({}))]);
            let mut shown = Shown::new(form, size, theme, sections("continueWatching"), |_| ());
            let (resume, first) = (shown.card("Resume"), shown.card("Paper Boats"));
            let at = |id| shown.scene.on_screen(shown.scene.node(id).unwrap()).0;
            let (a, b) = (at(resume), at(first));
            assert!(a.bottom() < b.y, "{screen}: the buttons are over the row: {a:?} {b:?}");
            shown.save(&format!("home-{screen}-{theme}"), scale, Some(resume));
            let mut bare = Shown::new(form, size, theme, sections("recommended"), |_| ());
            bare.save(&format!("home-bare-{screen}-{theme}"), scale, None);
        }
        let sections = json!([goes_on("continueWatching"), shelf("m", "Your games", json!({}))]);
        let mut large = Shown::new(form, size, "glow", sections, |s| (s.text_scale, s.right_to_left) = (2.0, true));
        large.save(&format!("home-large-rtl-{screen}"), scale, None);
    }
}

#[test]
fn a_cover_flow_goes_along_with_focus() {
    for (screen, form, size, scale) in SCREENS {
        for theme in ["glow", "paper"] {
            let sections =
                json!([shelf("flow", "All games", json!({"layout": "flow"})), shelf("m", "More", json!({}))]);
            let mut shown = Shown::new(form, size, theme, sections, |_| ());
            shown.save(&format!("flow-first-{screen}-{theme}"), scale, None);
            for title in ["Paper Boats", "Tin Rockets", "Night Ferry", "The Long Way"] {
                let id = shown.card(title);
                shown.go(id);
                let node = shown.scene.nodes.iter().find(|n| n.id == id).unwrap();
                let at = shown.scene.on_screen(node).0;
                assert!((at.x + at.w / 2.0 - size.0 / 2.0).abs() < 1.0, "{screen}: {title} is in the middle: {at:?}");
            }
            let id = shown.card("The Long Way");
            shown.save(&format!("flow-{screen}-{theme}"), scale, Some(id));
            let row = shown.scene.scrollers.iter_mut().find(|r| r.id == NodeId::of("flow")).unwrap();
            row.offset += 0.3 * (row.offset / 4.0);
            shown.save(&format!("flow-between-{screen}-{theme}"), scale, None);
            assert!(shown.page.settle(&mut shown.scene), "{screen}: it rests at a cover");
        }
        let sections = json!([shelf("flow", "All games", json!({"layout": "flow"}))]);
        let mut large = Shown::new(form, size, "glow", sections, |s| (s.text_scale, s.right_to_left) = (2.0, true));
        for title in ["Paper Boats", "Tin Rockets"] {
            large.go(large.card(title));
        }
        large.save(&format!("flow-large-rtl-{screen}"), scale, None);
    }
}

/// A row and a flow keep a line for what stands under a name only when a card of their first page has one.
#[test]
fn the_first_games_decide_how_high_a_row_is() {
    for (_, form, size, _) in SCREENS {
        for layout in ["row", "flow"] {
            let high = |told: Option<usize>| {
                let mut document = document(form, json!([shelf("m", "Your games", json!({"layout": layout}))]));
                let cards = &mut document.root.children[0].children;
                let mut one = cards[0].clone();
                one.props.retain(|key, _| matches!(key.as_str(), "title" | "style" | "form" | "image"));
                *cards = (0..150)
                    .map(|at| {
                        let mut card = one.clone();
                        card.id = format!("m:{at}");
                        if told == Some(at) {
                            card.props.insert("subtitle".into(), "Sixteen".into());
                        }
                        card
                    })
                    .collect();
                let (space, mut text) = (Space { size, ..Space::default() }, Text::default());
                let mut page = Page::new(document, space.clone(), &look("glow"), &mut text);
                let first = page.scene(&space, None, &mut text);
                let scene = page.scene(&space, Some(&first), &mut text);
                scene.scrollers.iter().find(|r| r.id == NodeId::of("m")).unwrap().viewport.h
            };
            assert_eq!(high(None), high(Some(149)), "{form} {layout}: a later card moves nothing");
            // Where a flow is as high as it may be, its covers are larger instead.
            let (bare, told) = (high(None), high(Some(1)));
            assert!(bare < told || layout == "flow" && bare == told, "{form} {layout}: no room is kept: {bare} {told}");
        }
    }
}

#[test]
fn a_form_is_one_of_the_list_and_is_never_mirrored() {
    let mut odd = shelf("odd", "Odd", json!({}));
    odd["source"]["type"] = "random".into();
    let document = document("desktop", json!([odd]));
    let cards = &document.root.children[0].children;
    assert!(!cards[0].props.contains_key("form"), "no such form");
    assert!(cards[0].props.contains_key("formColour"), "its cover has the colour, if it has to be drawn");
    assert_eq!((cards[1].props.get("form"), cards[1].props.get("formColour")), (Some(&"disc".into()), None));

    // Every outline, and how far into its box each is, is the same whichever way the language is read.
    let drawn = |right_to_left| {
        let sections = json!([shelf("m", "Your games", json!({}))]);
        let shown = Shown::new("desktop", (1440.0, 900.0), "glow", sections, |s| s.right_to_left = right_to_left);
        let outlines = shown.scene.nodes.iter().filter_map(|n| match &n.paint {
            Paint::Shape { path, fill, .. } => Some(format!("{path} {fill:?}")),
            _ => None,
        });
        outlines.collect::<Vec<_>>()
    };
    assert_eq!(drawn(false), drawn(true));
}
