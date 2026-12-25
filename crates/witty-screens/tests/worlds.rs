// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's own full-screen world: the example of docs/screens/README.md, on every kind of screen.

use serde_json::{Value, json};
use witty_screens::{
    Action, Document, Each, Facet, Frame, FrameState, Item, Menu, ModuleSet, ModuleUi, RenderContext, Resolver, ServerName, SourceError,
    SourceRequest, SourceResult, Stage, profile_for, render,
    scene::{Paint, Rect, RoughMeasure, Scene, TextMeasure, TextSize, TextStyle, Theme, Towards, View, Window},
    themes, validate_module, way_back,
};

/// The five screens a world is made for: the device, the window, and what a system keeps for itself.
const SCREENS: [(&str, f32, f32, [f32; 4]); 5] = [
    ("tv", 1920.0, 1080.0, [0.0; 4]),
    ("desktop", 1440.0, 900.0, [0.0; 4]),
    ("desktop", 3440.0, 1440.0, [0.0; 4]),
    ("phone", 390.0, 844.0, [47.0, 0.0, 34.0, 0.0]),
    ("headset", 1600.0, 1000.0, [0.0; 4]),
];

struct Person {
    settings: Value,
    server: bool,
}

impl Resolver for Person {
    fn items(&self, _: &SourceRequest) -> Result<SourceResult, SourceError> {
        let item = |i: usize| {
            let badges = if i == 1 { vec!["This one".to_owned()] } else { Vec::new() };
            Item { id: i.to_string(), kind: "game".into(), title: format!("Game {i}"), badges, ..Item::default() }
        };
        Ok(SourceResult { items: (1..9).map(item).collect(), total: 8, ..SourceResult::default() })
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
    fn setting(&self, module: &str, key: &str) -> Option<Value> {
        assert_eq!(module, "wittyplay");
        self.settings.get(key).cloned()
    }
    fn has_server(&self) -> bool {
        self.server
    }
}

fn example() -> Value {
    let docs = include_str!("../../../docs/screens/README.md");
    let text = docs.split_once("```json world\n").and_then(|(_, rest)| rest.split_once("```")).expect("the chapter has its example").0;
    serde_json::from_str(text).expect("the example is JSON")
}

fn module(v: Value) -> ModuleUi {
    serde_json::from_value(v).expect("it is a module's screens file")
}

fn open(ui: &ModuleUi, page: &str, form: &str, kind: &str, person: &Person) -> Document {
    let set = ModuleSet::new(vec![ui.clone()]);
    let page = set.page(page).expect("the page is there").clone();
    let ctx = RenderContext {
        profile: profile_for(form, ""),
        locale: "en".into(),
        profile_kind: kind.into(),
        server_name: "Riverside Home".into(),
        modules: vec!["wittyplay".into()],
        resolver: Some(person),
        ui: Some(&set),
        ..RenderContext::default()
    };
    render(&page, &ctx).expect("the page is made")
}

fn person(settings: Value) -> Person {
    Person { settings, server: true }
}

fn name() -> ServerName {
    let parts = json!({"name": "Riverside Home", "parts": [{"text": "River"}, {"text": "side", "accent": true}, {"text": " Home"}]});
    serde_json::from_value(parts).unwrap()
}

/// Lays the frame of a document out, and hands it over with its theme.
fn frame<T>(doc: &Document, window: &Window, with: impl FnOnce(&Frame<'_>, &Theme) -> T) -> T {
    let shell = doc.layout.as_ref().and_then(|l| l.shell.clone()).expect("a page of a world has a frame");
    let theme = Theme::sample().scoped(doc.theme.as_ref().expect("a page of a world has its theme"));
    let menu = Menu { form_factor: doc.layout.as_ref().unwrap().form_factor.clone(), ..Menu::default() };
    let name = name();
    let frame = Frame::new(&menu, &shell, window, &theme, &name, &mut RoughMeasure);
    with(&frame, &theme)
}

fn inside(a: Rect, w: &Window) -> bool {
    a.x >= -0.5 && a.y >= -0.5 && a.x + a.w <= w.width + 0.5 && a.y + a.h <= w.height + 0.5
}

fn apart(a: Rect, b: Rect) -> bool {
    a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5
}

#[test]
fn the_example_of_the_docs_has_nothing_wrong_with_it() {
    let issues = validate_module(&module(example()), "wittyplay", &[], &[]);
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn the_way_back_is_there_on_every_screen_and_nothing_covers_it() {
    let ui = module(example());
    for (form, width, height, insets) in SCREENS {
        let doc = open(&ui, "wittyplay", form, "adult", &person(Value::Null));
        // Whoever points from afar needs more to hit.
        let min_target = if form == "headset" { 60.0 } else { 0.0 };
        for (rtl, scale) in [(false, 1.0), (true, 1.0), (false, 2.0), (true, 2.0)] {
            let at = format!("{form} {width} rtl {rtl} text {scale}");
            let window = Window { insets, min_target, right_to_left: rtl, text_scale: scale, ..Window::new(width, height) };
            frame(&doc, &window, |frame, _| {
                let state = FrameState { clock: "20:00".into(), ..FrameState::default() };
                let scene = frame.scene(&state, Some(&doc), &mut RoughMeasure);
                let parts = frame.parts(Some(&doc));
                let (_, back) = *parts.iter().find(|(id, _)| *id == "back").unwrap_or_else(|| panic!("{at}: no way back"));
                assert!(inside(back, &window), "{at}: {back:?}");
                assert!(back.h >= min_target.max(40.0) && back.w >= min_target.max(40.0), "{at}: too small to hit");
                for stop in &scene.stops {
                    assert!(stop.rect.w >= min_target && stop.rect.h >= min_target, "{at}: {} is too small to hit", stop.node);
                }
                for (id, other) in parts.iter().filter(|(id, _)| *id != "back") {
                    assert!(inside(*other, &window), "{at}: {id} {other:?}");
                    assert!(apart(back, *other), "{at}: {id} lies over the way back");
                }
                let page = frame.page(Some(&doc));
                assert!(page.insets[0] >= back.y + back.h, "{at}: the page starts under it");
                assert!(
                    page.insets[1] + page.insets[3] < width * 0.8 && page.insets[0] + page.insets[2] < height * 0.8,
                    "{at}: no room is left"
                );

                // A remote and a keyboard come to it from the page and from the menu, and it leaves the world.
                assert!(frame.leads(Towards::Up), "{at}");
                let middle = Rect { x: width / 2.0, y: height / 2.0, w: 10.0, h: 10.0 };
                let stop = frame.enter_towards(&scene, &state, middle, Towards::Up, &View::default()).expect("Up goes to it");
                let picked = frame.pick(&scene, stop, &mut state.clone()).expect("it does something").into_owned();
                assert!(picked.leaves_world(), "{at}: {picked:?}");
                assert_eq!(picked, Action::back_to_server());
                let said = scene.access.iter().find(|a| a.part == scene.stops[stop].part && a.node == scene.stops[stop].node).unwrap();
                assert_eq!(said.label, "Back to Riverside Home", "{at}");

                // So is each entry of the menu, the one the page is marked.
                let edge = frame.edge().expect("the menu is somewhere");
                assert!(frame.leads(edge), "{at}");
                let entry = frame.enter_towards(&scene, &state, middle, edge, &View::default()).expect("the menu has a stop");
                assert_eq!(scene.stops[entry].node, "home", "{at}");
                // Out of either of them again, onto the page that lies between.
                assert!(frame.leaves(&scene, stop, Towards::Down) && !frame.leaves(&scene, stop, Towards::Up), "{at}");
                assert!(frame.leaves(&scene, entry, Towards::Up) && !frame.leaves(&scene, entry, Towards::Right), "{at}");
                for id in ["home", "together"] {
                    assert!(scene.stops.iter().any(|s| s.node == id), "{at}: {id}");
                }
            });
        }
    }
}

#[test]
fn the_way_back_is_at_the_same_place_whatever_the_world() {
    let mut other = example();
    other["worlds"][0]["width"] = json!(960);
    other["worlds"][0]["title"] = json!("A longer name");
    for (form, width, height, insets) in SCREENS {
        let window = Window { insets, ..Window::new(width, height) };
        let mut places = Vec::new();
        for nav in ["dock", "bottomTabs", "topTabs", "rail", "sidebar"] {
            other["worlds"][0]["nav"] = json!({form: nav});
            let doc = open(&module(other.clone()), "wittyplay", form, "adult", &person(Value::Null));
            places.push(frame(&doc, &window, |f, _| f.parts(Some(&doc)).into_iter().find(|(id, _)| *id == "back").unwrap().1));
        }
        assert!(places.iter().all(|p| (p.x, p.y) == (places[0].x, places[0].y)), "{form}: {places:?}");
    }
}

#[test]
fn a_menu_names_nothing_that_is_not_for_the_person() {
    let mut v = example();
    let ids = |v: &Value, kind: &str| {
        let doc = open(&module(v.clone()), "wittyplay", "tv", kind, &person(Value::Null));
        let world = doc.layout.unwrap().shell.unwrap().world.unwrap();
        world.menu.into_iter().map(|e| e.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(&v, "adult"), ["home", "together"]);
    assert_eq!(ids(&v, "kids"), ["home"]);
    // The page's own guard counts too, when the entry forgets it.
    v["worlds"][0]["menu"][1].as_object_mut().unwrap().remove("when");
    v["pages"][1]["when"] = json!({"not": {"profileKind": ["kids"]}});
    assert_eq!(ids(&v, "kids"), ["home"]);
    // A switch nobody said is on is off.
    v["worlds"][0]["menu"][1]["parental"] = json!("friends");
    assert_eq!(ids(&v, "adult"), ["home"]);
}

#[test]
fn what_a_person_chose_is_never_trusted() {
    let ui = module(example());
    let look = |settings: Value| open(&ui, "wittyplay", "desktop", "adult", &person(settings)).theme.unwrap();
    let first = look(Value::Null);
    let world = |t: &witty_screens::ThemeScope| t.world.clone().unwrap();
    assert_eq!(world(&first).id, "glow");
    assert_eq!(world(&look(json!({"worldTheme": "paper"}))).id, "paper");
    // A value only the module itself knows, such as a background its own view draws, is no fault either.
    for wrong in [json!("game"), json!("gone"), json!(7), json!("</style>")] {
        assert_eq!(look(json!({"worldTheme": wrong, "worldAccent": wrong, "worldBackground": wrong})), first, "{wrong}");
    }
    assert!(world(&look(json!({"worldBackground": "plain"}))).background.is_none());
    assert!(!world(&look(json!({"worldBackground": "still"}))).background.unwrap().moves);
    // Any accent is moved until the ring and a button can be told from the page, and their words read.
    for accent in ["#0b1024", "#000000", "#ffffff", "#1d274d", "#f6f1e7", "#ffff00"] {
        for theme in ["glow", "paper"] {
            let t = look(json!({"worldTheme": theme, "worldAccent": accent}));
            let ratio = |a: &str, b: &str| themes::contrast_ratio(&t.tokens[a], &t.tokens[b]).unwrap();
            assert!(ratio("accent", "bg") >= 3.0, "{accent} on {theme}");
            assert!(ratio("focus", "bg") >= 3.0, "{accent} on {theme}");
            assert!(ratio("accentFg", "accent") >= 4.5, "{accent} on {theme}");
            assert!(ratio("accentText", "bg") >= 4.5, "{accent} on {theme}");
        }
    }
}

#[test]
fn leaving_goes_where_the_person_came_from_or_home() {
    let in_world = |p: &&str| p.starts_with("/page/wittyplay");
    let history = ["/", "/library/3", "/page/wittyplay", "/page/wittyplay-together", "/page/wittyplay"];
    assert_eq!(way_back(&history, in_world), Some((3, &"/library/3")));
    // A link opened the world, or the app was started again in it: the app goes to Home.
    assert_eq!(way_back(&history[2..], in_world), None);
    assert_eq!(way_back(&[], in_world), None);
}

#[test]
fn an_app_without_a_server_has_no_way_back() {
    let doc = open(&module(example()), "wittyplay", "desktop", "adult", &Person { settings: Value::Null, server: false });
    let window = Window::new(1440.0, 900.0);
    frame(&doc, &window, |frame, _| {
        assert!(frame.parts(Some(&doc)).iter().all(|(id, _)| *id != "back"));
        assert!(!frame.leads(Towards::Up));
        assert!(frame.leads(Towards::Down));
    });
}

#[test]
fn a_page_s_keys_work_wherever_focus_is() {
    let doc = open(&module(example()), "wittyplay", "tv", "adult", &person(Value::Null));
    for key in ["y", "yellow"] {
        assert_eq!(doc.key_action("again", key).map(|a| a.to), Some("/page/wittyplay-together".into()), "{key}");
        assert_eq!(doc.key_action("", key).map(|a| a.to), Some("/page/wittyplay-together".into()), "{key}");
    }
    assert_eq!(doc.key_action("again", "x"), None);
    // The left and the top button have other letters on other controllers.
    use witty_screens::{Held, PAGE_KEYS, key_cap};
    assert_eq!([key_cap("y", Held::Letters), key_cap("yellow", Held::Crossed), key_cap("y", Held::Shapes)], ["Y", "X", "Triangle"]);
    for held in [Held::Keyboard, Held::Remote, Held::Letters, Held::Crossed, Held::Shapes] {
        for key in &PAGE_KEYS[7..] {
            assert_eq!(key_cap(key, held).is_empty(), held == Held::Remote && matches!(*key, "l1" | "r1"), "{key} {held:?}");
        }
    }
}

#[test]
fn a_mistake_is_named_at_its_place() {
    let said = |change: &dyn Fn(&mut Value)| {
        let mut v = example();
        change(&mut v);
        validate_module(&module(v), "wittyplay", &[], &[]).into_iter().map(|i| i.path).collect::<Vec<_>>()
    };
    type Change<'c> = (&'static str, &'c dyn Fn(&mut Value));
    let cases: [Change<'_>; 13] = [
        ("/pages/0/world", &|v| v["pages"][0]["world"] = json!("plya")),
        ("/worlds/0/home", &|v| v["worlds"][0]["home"] = json!("/page/wittyplay-gone")),
        ("/worlds/0/menu/1/route", &|v| v["worlds"][0]["menu"][1]["route"] = json!("/library/3")),
        ("/worlds/0/menu/1/route", &|v| drop(v["pages"][1].as_object_mut().unwrap().remove("world"))),
        ("/worlds/0/nav/tv", &|v| v["worlds"][0]["nav"]["tv"] = json!("tvTopMenu")),
        ("/worlds/0/width", &|v| v["worlds"][0]["width"] = json!(400)),
        ("/worlds/0/themeSetting", &|v| v["settings"][0]["groups"][0]["rows"][0]["scope"] = json!("server")),
        ("/worlds/0/home", &|v| v["pages"][0]["tv"] = json!("desktopOnly")),
        ("/worlds/0/themes/0/seeds", &|v| v["worlds"][0]["themes"][0]["seeds"]["fg2"] = json!("#333a55")),
        ("/worlds/0/themes/1/background/colours", &|v| {
            v["worlds"][0]["themes"][1]["background"] = json!({"kind": "gradient", "colours": ["#f6f1e7", "#40362a"]})
        }),
        ("/worlds/0/themes/0/background/picture", &|v| {
            v["worlds"][0]["themes"][0]["background"] = json!({"kind": "picture", "picture": "../night.webp"})
        }),
        ("/worlds/0/themes/0/values/clock", &|v| v["worlds"][0]["themes"][0]["values"]["clock"] = json!("left;}</style>")),
        ("/keys/0", &|v| v["pages"][0]["keys"][0]["key"] = json!("z")),
    ];
    for (at, change) in cases {
        let found = said(change);
        assert!(found.iter().any(|p| p.starts_with(at) || (at == "/keys/0" && p.contains(at))), "{at}: {found:?}");
    }
}

/// Across a room the menu and the keys of the page share one band at the foot, and nothing in focus is ever under it.
#[test]
fn a_page_under_the_row_at_the_top_ends_below_it() {
    let doc = open(&module(example()), "wittyplay", "tv", "adult", &person(Value::Null));
    frame(&doc, &Window::new(1920.0, 1080.0), |frame, _| {
        let back = frame.parts(Some(&doc)).iter().find(|(id, _)| *id == "back").unwrap().1;
        for scrolled in [false, true] {
            let state = FrameState { scrolled, ..FrameState::default() };
            let scene = frame.scene(&state, Some(&doc), &mut RoughMeasure);
            let covers = |p: &witty_screens::scene::Piece<'_>| {
                matches!(&p.paint, Paint::Box { fill, .. } if fill.0 & 255 == 255)
                    && p.rect.y <= 0.0
                    && p.rect.w >= 1920.0
                    && p.rect.h >= back.y + back.h
            };
            assert_eq!(scene.pieces.first().is_some_and(covers), scrolled);
        }
    });
}

#[test]
fn a_control_that_is_in_the_dock_too_is_drawn_once() {
    let mut v = example();
    let sorts = json!([{"value": "newest", "label": "Newest"}, {"value": "oldest", "label": "Oldest"}]);
    let bar = |target: &str| json!({"fields": [], "sorts": [], "ownSorts": sorts, "showCount": true, "target": target});
    let mut sorted = |form: &str, controls: Value| {
        v["pages"][0]["sections"] = json!([
            {"id": "bar", "component": "FilterBar", "props": bar("all")},
            {"id": "all", "component": "Grid", "props": {"title": ""}, "source": {"type": "recommended", "filterable": true}},
            {"id": "dock", "component": "Dock", "props": {"controls": controls, "target": "all"}},
        ]);
        let doc = open(&module(v.clone()), "wittyplay", form, "adult", &person(Value::Null));
        let window = if form == "tv" { Window::new(1920.0, 1080.0) } else { Window::new(390.0, 844.0) };
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        let high = stage.sections().find(|(id, ..)| id == "bar").expect("the bar is in the page").2;
        let scene = stage.scene(&View::default(), &mut RoughMeasure);
        let counts = |scene: &Scene<'_>| {
            scene.pieces.iter().filter(|p| matches!(&p.paint, Paint::Text { text, .. } if text.starts_with('8'))).count()
        };
        let dock = stage.dock(&View::default(), &mut RoughMeasure).map_or(0, |d| counts(&d.scene));
        assert_eq!(counts(&scene) + dock, 1, "how many there are is said once");
        (scene.stops.iter().any(|s| s.part == "sort"), high > 0.0)
    };
    // In a television's dock, which is always in sight, and with nothing left the bar takes no room.
    assert_eq!(sorted("tv", json!(["sort"])), (false, false));
    // A dock without it leaves it where it is, and so does one behind a button.
    assert_eq!(sorted("tv", json!(["view"])), (true, true));
    assert_eq!(sorted("phone", json!(["sort"])), (true, true));
}

#[test]
fn a_row_shows_its_short_labels() {
    let mut v = example();
    v["pages"][0]["sections"] = json!([{"id": "rows", "component": "List", "props": {"title": ""}, "source": {"type": "recommended"}}]);
    let doc = open(&module(v), "wittyplay", "tv", "adult", &person(Value::Null));
    let window = Window::new(1920.0, 1080.0);
    let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
    let scene = stage.scene(&View::default(), &mut RoughMeasure);
    let says = |p: &&witty_screens::scene::Piece<'_>| matches!(&p.paint, Paint::Text { text, .. } if text == "This one");
    assert_eq!(scene.pieces.iter().filter(says).count(), 1);
}

#[test]
fn a_name_under_a_tab_is_whole_or_left_out() {
    let mut v = example();
    let menu = v["worlds"][0]["menu"].as_array_mut().unwrap();
    let route = menu[0]["route"].clone();
    menu.truncate(1);
    for label in ["Consoles", "All games", "Together", "Memories", "Settings"] {
        menu.push(json!({"id": label.to_lowercase().replace(' ', "-"), "label": label, "icon": "grid", "route": route}));
    }
    let ui = module(v);
    let doc = open(&ui, "wittyplay", "phone", "adult", &person(Value::Null));
    for (text_scale, all) in [(1.0, true), (2.0, false)] {
        for right_to_left in [false, true] {
            let window = Window { text_scale, right_to_left, insets: [47.0, 0.0, 34.0, 0.0], ..Window::new(390.0, 844.0) };
            frame(&doc, &window, |frame, _| {
                let state = FrameState::default();
                let scene = frame.scene(&state, Some(&doc), &mut RoughMeasure);
                let entries = &doc.layout.as_ref().unwrap().shell.as_ref().unwrap().world.as_ref().unwrap().menu;
                let names: Vec<_> = scene.pieces.iter().filter(|p| entries.iter().any(|e| e.id == p.node)).collect();
                let mut said = 0;
                for p in names {
                    let Paint::Text { text, style, .. } = &p.paint else { continue };
                    said += 1;
                    let w = RoughMeasure.measure(text, style, f32::INFINITY, 1).width;
                    assert!(w <= p.rect.w + 0.5, "{text} at {text_scale}: {w} in {:?}", p.rect);
                }
                let current = entries.iter().filter(|e| e.current).count();
                assert_eq!(said, if all { entries.len() } else { current }, "at {text_scale}");
            });
        }
    }
}

#[test]
fn nothing_of_the_page_shows_between_its_own_bar_and_the_menu() {
    let mut v = example();
    let source = json!({"type": "browse", "library": "7", "filterable": true});
    v["pages"][0]["sections"] = json!([
        {"id": "sorts", "component": "FilterBar", "props": {"target": "all", "sorts": ["title", "added"]}},
        {"id": "all", "component": "Grid", "source": source},
        {"id": "bar", "component": "Dock", "props": {"target": "all", "controls": ["sort", "jump"]}}
    ]);
    let doc = open(&module(v), "wittyplay", "tv", "adult", &person(Value::Null));
    assert!(doc.dock_has_buttons());
    let window = Window::new(1920.0, 1080.0);
    frame(&doc, &window, |frame, _| {
        let stage_window = frame.page(Some(&doc));
        let stage = Stage::new(&doc, &stage_window, &Theme::sample(), &mut RoughMeasure);
        let dock = stage.dock(&View::default(), &mut RoughMeasure).expect("it has a bar");
        let place = frame.dock_at(Some(&doc), dock.width, dock.scene.height).unwrap();
        let state = FrameState::default();
        let scene = frame.scene(&state, Some(&doc), &mut RoughMeasure);
        let of_bar = dock.scene.pieces.iter().find_map(|p| match &p.paint {
            Paint::Box { fill, .. } if p.rect.h >= dock.scene.height => Some(*fill),
            _ => None,
        });
        let ground = of_bar.expect("the bar has a ground");
        let covers = |p: &&witty_screens::scene::Piece<'_>| {
            let Paint::Box { fill, .. } = &p.paint else { return false };
            *fill == ground && p.rect.w >= 1920.0 && p.rect.y <= place.y + place.h && p.rect.y + p.rect.h >= 1080.0
        };
        assert!(scene.pieces.iter().any(|p| covers(&p)));
    });
}

#[test]
fn a_screen_seen_from_afar_has_one_band_at_its_foot() {
    let mut v = example();
    for id in ["library", "friends", "options"] {
        let page = format!("wittyplay-{id}");
        let entry = json!({"id": id, "label": id, "icon": "grid", "route": format!("/page/{page}")});
        v["worlds"][0]["menu"].as_array_mut().unwrap().push(entry);
        let page = json!({"id": page, "kind": "custom", "title": id, "world": "play", "sections": []});
        v["pages"].as_array_mut().unwrap().push(page);
    }
    for id in ["one", "two", "three"] {
        let shelf = json!({"id": id, "component": "Shelf", "props": {"title": id}, "source": {"type": "recommended"}});
        v["pages"][0]["sections"].as_array_mut().unwrap().push(shelf);
    }
    let ui = module(v);
    // Every television is laid out 1920 by 1080, whatever its panel has.
    for (form, width, height) in [("tv", 1920.0, 1080.0), ("headset", 1600.0, 1000.0), ("headset", 1280.0, 720.0)] {
        for right_to_left in [false, true] {
            let at = format!("{form} {width} rtl {right_to_left}");
            let doc = open(&ui, "wittyplay", form, "adult", &person(Value::Null));
            let window = Window { right_to_left, ..Window::new(width, height) };
            let safe = doc.layout.as_ref().unwrap().safe_area.bottom as f32;
            frame(&doc, &window, |frame, _| {
                let (_, bar) = *frame.parts(Some(&doc)).iter().find(|(id, _)| *id == "nav").unwrap();
                assert!((bar.y + bar.h - (height - safe)).abs() < 1.0, "{at}: {bar:?} is at the foot of the safe area");
                let inner = frame.page(Some(&doc));
                let stage = Stage::new(&doc, &inner, &Theme::sample(), &mut RoughMeasure);
                let dock = stage.dock(&View::default(), &mut RoughMeasure).expect("it has keys");
                let place = frame.dock_at(Some(&doc), dock.width, dock.scene.height).unwrap();
                let keys: Vec<_> =
                    dock.scene.pieces.iter().filter(|p| matches!(p.paint, Paint::Text { .. } | Paint::View { .. })).collect();
                assert!(!keys.is_empty(), "{at}: there is room for some");
                assert!(
                    keys.iter().any(|p| matches!(&p.paint, Paint::Text { text, .. } if text == "Together")),
                    "{at}: the page's own is one"
                );
                for key in keys {
                    let r = Rect { y: key.rect.y + place.y, ..key.rect };
                    assert!(r.y >= bar.y && r.y + r.h <= bar.y + bar.h + 0.5, "{at}: {r:?} is in the band");
                    assert!(apart(r, bar), "{at}: {r:?} lies over the menu");
                }
                let mut view = View::default();
                let first = stage.scene(&view, &mut RoughMeasure);
                let row = first.stops.first().expect("a card");
                assert_eq!(first.reveal(0, &view, &inner), 0.0, "{at}: the first row is whole at rest");
                let words = first.pieces.iter().filter(|p| p.node == row.node && matches!(p.paint, Paint::Text { .. }));
                for p in words {
                    assert!(p.rect.y + p.rect.h <= bar.y, "{at}: {:?} is under the menu", p.rect);
                }
                // Down through the page, a row at a time.
                let mut rows = 0;
                let mut seen = 0.0;
                loop {
                    let scene = stage.scene(&view, &mut RoughMeasure);
                    let Some(next) = scene.stops.iter().position(|s| s.rect.y > seen) else { break };
                    seen = scene.stops[next].rect.y;
                    view.page = scene.reveal(next, &view, &inner);
                    let r = scene.stops[next].rect;
                    assert!(r.y + r.h - view.page <= bar.y, "{at}: {r:?} at {} is under the menu", view.page);
                    rows += 1;
                }
                assert!(rows >= 4, "{at}: {rows}");
            });
        }
    }
}

/// The owner's name is as it was written: a part is where it is in the whole name, whatever its colour.
#[test]
fn the_parts_of_the_servers_name_stand_as_one_line() {
    /// Letters of a broken width, each measure rounded up, as fonts and apps do it.
    struct Uneven;
    impl TextMeasure for Uneven {
        fn measure(&mut self, text: &str, _: &TextStyle, _: f32, _: u32) -> TextSize {
            TextSize { width: (text.chars().count() as f32 * 10.3).ceil(), lines: 1 }
        }
    }
    let doc = open(&module(example()), "wittyplay", "tv", "adult", &person(Value::Null));
    let shell = doc.layout.as_ref().unwrap().shell.clone().unwrap();
    let (menu, name) = (Menu { form_factor: "tv".into(), ..Menu::default() }, name());
    let theme = Theme::sample();
    let frame = Frame::new(&menu, &shell, &Window::new(1920.0, 1080.0), &theme, &name, &mut Uneven);
    let scene = frame.scene(&FrameState::default(), Some(&doc), &mut Uneven);
    let of = |what: &str| scene.pieces.iter().find(|p| matches!(&p.paint, Paint::Text { text, .. } if text.trim() == what)).unwrap().rect.x;
    let start = of("River");
    let widths = ["River", "Riverside "].map(|before| (before.chars().count() as f32 * 10.3).ceil());
    assert_eq!([of("side") - start, of("Home") - start].map(f32::round), widths);
}

#[test]
fn a_games_world_has_the_time_on_a_phone() {
    let has_clock = |world: &str| {
        let ui = module(serde_json::from_str(&example().to_string().replace("\"play\"", &format!("\"{world}\""))).unwrap());
        let doc = open(&ui, "wittyplay", "phone", "adult", &person(Value::Null));
        frame(&doc, &Window::new(390.0, 844.0), |frame, _| {
            let parts = frame.parts(Some(&doc));
            let at = |id: &str| parts.iter().find(|(part, _)| *part == id).map(|(_, rect)| *rect);
            at("clock").map(|clock| apart(clock, at("back").expect("a way back")))
        })
    };
    // There, and not over the way back.
    assert_eq!(has_clock("games"), Some(true));
    assert_eq!(has_clock("play"), None);
}
