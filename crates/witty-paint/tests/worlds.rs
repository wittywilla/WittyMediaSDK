// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's world as an app draws it: the example of docs/screens/README.md with a longer menu, in the frame an app
//! has, on every kind of screen. With `WITTY_SNAPSHOTS` naming a folder it writes the pictures too.

use std::sync::Arc;

use serde_json::{Value, json};
use witty_page::{Chrome, LEAVE_WORLD, Page, Space, parse_menu};
use witty_paint::{Marks, Pictures, Text, Views, render};
use witty_scene::{Action, Direction, Insets, Paint, Rect, Role, Scene};
use witty_screens::scene::Theme;
use witty_screens::{
    Document, Each, Facet, Item, ModuleSet, ModuleUi, RenderContext, Resolver, ServerName, SourceError, SourceRequest,
    SourceResult, profile_for,
};

const SCREENS: [(&str, &str, (f32, f32), f32); 6] = [
    ("tv", "tv", (1920.0, 1080.0), 1.0),
    // A panel of 1280 by 720: every television is laid out as large as this, and drawn as large as it is.
    ("tv720", "tv", (1920.0, 1080.0), 2.0 / 3.0),
    ("desktop", "desktop", (1440.0, 900.0), 1.0),
    ("ultrawide", "desktop", (3440.0, 1440.0), 1.0),
    ("phone", "phone", (390.0, 844.0), 2.0),
    ("headset", "headset", (1600.0, 1000.0), 1.0),
];

const NAMES: [&str; 10] = [
    "Paper Boats",
    "Lantern Run",
    "Orchard",
    "Tin Rockets",
    "Night Ferry",
    "Marble Hills",
    "Kite Season",
    "Low Tide",
    "Clockwork",
    "Snow Line",
];

struct Person(&'static str);

impl Resolver for Person {
    fn items(&self, _: &SourceRequest) -> Result<SourceResult, SourceError> {
        let item = |(at, name): (usize, &&str)| Item {
            id: at.to_string(),
            kind: "game".into(),
            title: (*name).into(),
            images: [("poster".to_owned(), format!("/cover/{at}"))].into(),
            ..Item::default()
        };
        let items: Vec<Item> = NAMES.iter().enumerate().map(item).collect();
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
    fn setting(&self, _: &str, key: &str) -> Option<Value> {
        (key == "worldTheme").then(|| self.0.into())
    }
}

fn module() -> ModuleUi {
    let docs = include_str!("../../../docs/screens/README.md");
    let text = docs.split_once("```json world\n").and_then(|(_, rest)| rest.split_once("```")).unwrap().0;
    let mut v: Value = serde_json::from_str(text).unwrap();
    for (id, label, icon) in
        [("library", "Library", "grid"), ("friends", "Friends", "user"), ("options", "Options", "settings")]
    {
        let page = format!("wittyplay-{id}");
        let entry = json!({"id": id, "label": label, "icon": icon, "route": format!("/page/{page}")});
        v["worlds"][0]["menu"].as_array_mut().unwrap().push(entry);
        let page = json!({"id": page, "kind": "custom", "title": label, "world": "play", "sections": []});
        v["pages"].as_array_mut().unwrap().push(page);
    }
    let more =
        json!({"id": "new", "component": "Shelf", "props": {"title": "New here"}, "source": {"type": "recommended"}});
    v["pages"][0]["sections"].as_array_mut().unwrap().push(more);
    serde_json::from_value(v).unwrap()
}

fn document(form: &str, theme: &'static str) -> Document {
    let set = ModuleSet::new(vec![module()]);
    let page = set.page("wittyplay").unwrap().clone();
    let person = Person(theme);
    let ctx = RenderContext {
        profile: profile_for(form, ""),
        locale: "en".into(),
        profile_kind: "adult".into(),
        user_name: "Sam".into(),
        server_name: "Riverside Home".into(),
        modules: vec!["wittyplay".into()],
        resolver: Some(&person),
        ui: Some(&set),
        ..RenderContext::default()
    };
    witty_screens::render(&page, &ctx).unwrap()
}

fn name() -> ServerName {
    let parts = json!([{"text": "River"}, {"text": "side", "accent": true},
        {"text": " Home", "color": {"kind": "static", "hex": "#ff7ab8"}}]);
    serde_json::from_value(json!({"name": "Riverside Home", "parts": parts})).unwrap()
}

/// Draws the world's first page as an app does.
fn show(form: &str, size: (f32, f32), theme: &'static str, text: &mut Text) -> (Scene, Chrome) {
    let document = document(form, theme);
    let look = Theme::named(witty_screens::themes::DEFAULT_THEME).unwrap();
    let insets =
        if form == "phone" { Insets { top: 47.0, bottom: 34.0, ..Insets::default() } } else { Insets::default() };
    let min_target = if form == "headset" { 44.0 } else { 0.0 };
    let space = Space { size, insets, min_target, ..Space::default() };
    let menu = parse_menu(&witty_mock_server::menu(form, "lumen").unwrap()).unwrap();
    let mut chrome = Chrome::new(menu, name(), &space, &look, text).unwrap();
    assert!(chrome.set_world(&document, text) && !chrome.set_world(&document, text));
    let around = chrome.page_space(&document);
    let mut page = Page::new(document, around.clone(), &look, text);
    let mut scene = page.scene(&around, None, text);
    chrome.show(page.document(), false);
    chrome.set_dock(page.dock_height());
    if chrome.wants_clock() {
        chrome.set_clock("19:30");
    }
    chrome.paint(&mut scene, None, text);
    (scene, chrome)
}

/// Made-up covers: two colours and a disc.
fn covers(scene: &Scene) -> Pictures {
    let mut all = Pictures::default();
    for node in &scene.nodes {
        let Paint::Image { url, .. } = &node.paint else { continue };
        if url.is_empty() || all.contains(url) {
            continue;
        }
        let n = url.bytes().fold(7_u32, |n, b| n.wrapping_mul(131).wrapping_add(b.into())).wrapping_mul(0x9e37_79b1);
        let hue = |k: u32| [(n >> k) as u8 / 2 + 60, (n >> (k + 5)) as u8 / 2 + 50, (n >> (k + 11)) as u8 / 2 + 70];
        let (a, b, w, h) = (hue(1), hue(9), 240_u16, 360_u16);
        let mut pixels = witty_paint::Pixmap::new(w, h);
        for (at, pixel) in pixels.data_as_u8_slice_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((at % 240) as i32, (at / 240) as i32);
            let lit = if (x - 120).pow(2) + (y - 150).pow(2) < 70 * 70 { 50 } else { 0 };
            for part in 0..3 {
                let mixed = (i32::from(a[part]) * (360 - y) + i32::from(b[part]) * y) / 360;
                pixel[part] = (mixed + lit).min(255) as u8;
            }
            pixel[3] = 255;
        }
        all.insert(url.clone(), Arc::new(pixels));
    }
    all
}

#[test]
fn an_app_draws_the_world_and_its_way_back() {
    let folder = std::env::var_os("WITTY_SNAPSHOTS").map(std::path::PathBuf::from);
    let mut text = Text::default();
    for (screen, form, size, scale) in SCREENS {
        for theme in ["glow", "paper"] {
            let (scene, mut chrome) = show(form, size, theme, &mut text);
            let named = |n: &&witty_scene::Node| n.access.as_ref().is_some_and(|a| a.label == "Back to Riverside Home");
            let back = scene.nodes.iter().find(named).unwrap_or_else(|| panic!("{screen}: no way back"));
            assert_eq!(back.access.as_ref().unwrap().role, Role::Link, "{screen}");
            let middle = Rect::new(size.0 / 2.0, size.1 / 2.0, 10.0, 10.0);
            assert!(chrome.in_world() && chrome.leads(Direction::Up), "{screen}");
            assert_eq!(chrome.enter_towards(middle, Direction::Up), Some(back.id), "{screen}");
            let stop = chrome.stop_of(back.id).unwrap();
            assert_eq!(chrome.pick(stop), Some(Action::App(LEAVE_WORLD)), "{screen}");
            let Some(folder) = &folder else { continue };
            let marks = Marks { focused: scene.default_focus, ..Marks::default() };
            let shot = render(&scene, scale, marks, &mut text, &covers(&scene), None, &Views::default());
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(format!("world-{screen}-{theme}.png")), shot.into_png().unwrap()).unwrap();
            if form == "tv" {
                let entry = chrome.enter_towards(middle, Direction::Down).unwrap();
                let friends = scene.nodes.iter().find(|n| n.access.as_ref().is_some_and(|a| a.label == "Friends"));
                let marks = Marks { focused: friends.map(|n| n.id).or(Some(entry)), ..Marks::default() };
                let shot = render(&scene, scale, marks, &mut text, &covers(&scene), None, &Views::default());
                std::fs::write(folder.join(format!("world-{screen}-{theme}-menu.png")), shot.into_png().unwrap())
                    .unwrap();
            }
        }
    }
}
