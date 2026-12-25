// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws a made-up guide in every look of live TV, on a television, a desk, a very wide screen and a phone, with a
//! programme highlighted, as SVG pictures: `cargo run -p witty-screens-kit --example guides -- <folder> [look]`.
//! Every channel and programme in them is invented.

use serde_json::{Value, json};
use std::path::PathBuf;
use witty_screens::{
    Frame, Page, PropsExt, RenderContext, Stage, Viewport,
    canned::{Data, FrameCase},
    catalogue::experience,
    profile_for, render,
    scene::{Paint, Piece, Rect, Scene, Theme, View, When, Window},
};

const LOOKS: [&str; 11] =
    ["modern", "classic", "satellite", "teletext", "newspaper", "bigpicture", "outline", "compact", "daytime", "latenight", "custom"];
/// 19:44 on a Wednesday.
const NOW: i64 = 1_794_426_240;

const CHANNELS: [(&str, &str); 14] = [
    ("1", "Harbour One"),
    ("2", "Copper Kite"),
    ("3", "North Window"),
    ("4", "Lantern"),
    ("5", "Field & Fern"),
    ("7", "Quiet Hour"),
    ("8", "Tin Whistle"),
    ("11", "Second Moon"),
    ("12", "Orchard Kids"),
    ("14", "Paper Boat"),
    ("16", "Long Road"),
    ("21", "Static Garden"),
    ("22", "The Ninth Reel"),
    ("30", "Weather Room"),
];

/// Title, episode, kind, minutes, what it is about.
const PROGRAMMES: [(&str, &str, &str, i64, &str); 16] = [
    (
        "Morning Tide",
        "Part two",
        "2019, Drama",
        75,
        "The harbour wakes to an empty quay. Ines finds the ledger her father hid, and with it the name of a boat that never came home.",
    ),
    (
        "The Lantern Hour",
        "The Long Way Round",
        "2021, Mystery",
        60,
        "A keeper who has not spoken for a year writes one word on the lamp-room wall, and the village has until dawn to work out what it means.",
    ),
    ("Paper Rivers", "", "2017, Film", 105, "Two sisters fold a map into a boat and follow it to the sea."),
    ("Bread Before Dawn", "Rye", "2023, Food", 30, "Four ovens, one flour and a very patient baker."),
    (
        "Small Machines",
        "The Clock That Ran Backwards",
        "2022, Making",
        45,
        "Bea takes apart a tower clock and finds a mistake that has kept a whole town late for eighty years.",
    ),
    ("Evening News", "", "News", 30, "The day's news, and the weather for the coast."),
    ("Seven Hills", "Hill four", "2020, Travel", 60, "On foot from one end of the ridge to the other, with a goat who has opinions."),
    ("Night Garden", "Moths", "2018, Nature", 90, "What the garden does when the house is asleep."),
    ("Orchard Street", "New neighbours", "2024, Comedy", 30, "The flat upstairs is let at last, to a brass band."),
    ("The Glass Orchard", "", "2016, Film", 120, "A film about a gardener, a greenhouse and the winter that would not end."),
    ("Kite Club", "Wind force five", "2024, Children", 30, "The club builds a kite with room for a passenger."),
    ("Slow Trains", "The Valley Line", "2021, Travel", 90, "Ninety minutes, eleven stations and one very good sandwich."),
    ("Ask the Tide", "", "Quiz", 30, "Three teams, a tank and a rising question."),
    ("Low Stars", "Episode 6", "2023, Science fiction", 60, "The relay answers, in a voice the crew knows."),
    ("Open Workshop", "Chairs", "2020, Making", 60, "Three legs, no glue."),
    ("Weather Room", "", "Weather", 15, "The next six hours, explained slowly."),
];

fn schedule(channel: usize) -> Vec<Value> {
    let (mut at, mut i) = (NOW - NOW.rem_euclid(1800) - 4 * 3600 - (channel as i64 * 37 % 5) * 900, channel * 5 % 16);
    let mut all = Vec::new();
    while at < NOW + 7 * 3600 {
        let (title, subtitle, details, minutes, about) = PROGRAMMES[i % 16];
        let id = format!("p{channel}-{}", all.len());
        let mut flags = Vec::new();
        if (i + channel).is_multiple_of(4) {
            flags.push("new");
        }
        if title == "Evening News" || title == "Ask the Tide" {
            flags.push("live");
        }
        if i % 7 == 2 {
            flags.push("recording");
        }
        let rating = ["U", "PG", "12", "15"][i % 4];
        all.push(json!({
            "id": id, "title": title, "subtitle": subtitle, "details": details, "description": about,
            "rating": rating, "start": at, "end": at + minutes * 60, "flags": flags,
            "action": {"type": "navigate", "to": format!("/m/madeuptv/programme/{id}")},
        }));
        at += minutes * 60;
        i += 1 + channel % 3;
    }
    all
}

fn page(look: &Value) -> Page {
    let mut props = json!({"title": "Guide", "shift": {"type": "navigate", "to": "/page/tv"}});
    if let (Some(p), Some(l)) = (props.as_object_mut(), look.as_object()) {
        p.extend(l.clone());
    }
    let sections = json!([{"id": "guide", "component": "TimeGrid", "props": props, "source": {"type": "browse"}}]);
    serde_json::from_value(json!({"id": "tv", "kind": "custom", "title": "Live TV", "icon": "guide", "sections": sections}))
        .expect("a page")
}

struct Screen {
    id: &'static str,
    form: &'static str,
    size: (u32, u32),
    insets: [u32; 4],
    scale: f32,
    rtl: bool,
}

fn channels() -> Vec<Value> {
    CHANNELS
        .iter()
        .enumerate()
        .map(|(i, (number, name))| {
            json!({"id": format!("c{number}"), "kind": "channel", "title": name, "number": number, "live": format!("/m/madeuptv/watch/{number}"),
                "images": {"backdrop": format!("/api/v2/modules/madeuptv/files/{number}.jpg"), "logo": format!("/api/v2/modules/madeuptv/files/l{number}.png")},
                "schedule": schedule(i)})
        })
        .collect()
}

/// The list the looks are chosen from, each with a small picture of itself.
fn choices() -> (Page, Vec<Value>) {
    let items = LOOKS.iter().map(|look| {
        json!({"id": look, "kind": "setting", "title": look, "subtitle": "Live TV", "guideLook": {"name": look}, "action": {"type": "navigate", "to": "/page/tv"}})
    });
    let page = json!({"id": "looks", "kind": "custom", "title": "Look", "icon": "guide", "sections": [
        {"id": "looks", "component": "List", "source": {"type": "browse"}}]});
    (serde_json::from_value(page).expect("a page"), items.collect())
}

/// One screen, as an SVG picture.
fn picture(name: &str, page: &Page, items: &[Value], app: &str, theme: &str, s: &Screen) -> String {
    let options = json!({"preview": "highlight"});
    let data: Data =
        serde_json::from_value(json!({"sources": [{"match": {"type": "browse"}, "items": items, "options": options}]})).expect("data");
    let theme = Theme::named(theme).expect("a theme");
    let now = jiff::Timestamp::from_second(NOW).expect("a time").to_zoned_datetime(jiff::tz::TimeZone::UTC);
    let form = if s.form == "web" { "desktop" } else { s.form };
    let ctx = RenderContext {
        now,
        locale: "en-GB".into(),
        profile: profile_for(form, ""),
        viewport: Viewport { width: s.size.0.into(), height: s.size.1.into() },
        resolver: Some(&data),
        modules: vec!["madeuptv".into()],
        ..RenderContext::default()
    };
    let mut doc = render(page, &ctx).expect("the page");
    let case: FrameCase = serde_json::from_value(json!({
        "id": "guide", "title": "guide", "look": app, "formFactor": s.form, "width": s.size.0, "height": s.size.1, "insets": s.insets,
        "textScale": s.scale, "rightToLeft": s.rtl, "server": {"name": "Riverside Home", "parts": [{"text": "River"}, {"text": "side", "accent": true}]},
        "libraries": [{"id": 1, "name": "Movies", "kind": "movies", "count": 40}, {"id": 2, "name": "Shows", "kind": "shows", "count": 77}],
        "state": {"current": "live-tv", "clock": "19:44"}, "page": "",
    }))
    .expect("a frame");
    if let Some(l) = doc.layout.as_mut() {
        l.shell = Some(case.shell());
    }
    let mut text = witty_screens_kit::Measure::default();
    let (menu, shell) = (case.menu(), case.shell());
    let window: Window = case.window();
    let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut text);
    let inner = frame.page(Some(&doc));
    let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid");
    // The highlight is on the third channel, on what is on now.
    let on = |n: &&witty_screens::Node| n.props.int("start", 0) <= NOW && NOW < n.props.int("end", 0);
    let slot = grid.map(|grid| (grid, grid.children[2].children.iter().find(on).expect("something on")));
    let mut view = View::default();
    view.remembered.extend(slot.map(|(grid, slot)| (grid.id.clone(), slot.id.clone())));
    let stage = Stage::new(&doc, &inner, &theme, &mut text);
    let mut scene = stage.scene(&view, &mut text);
    scene.pieces.retain(|p| p.when == When::Always || p.when == When::Focused && slot.is_some_and(|(_, slot)| p.node == slot.id));
    // The page's keys at the foot, which stand over it.
    let dock = stage.dock(&view, &mut text).filter(|d| !d.sheet);
    let at = dock.as_ref().and_then(|d| frame.dock_at(Some(&doc), d.width, d.scene.height));
    let foot = at.map_or(window.height - inner.insets[2], |at| at.y);
    let rows = scene.access.iter().filter(|a| a.role == "row" && a.rect.y + a.rect.h <= foot + 0.5).count();
    let top = scene.access.iter().filter(|a| a.role == "row").map(|a| a.rect.y).fold(f32::INFINITY, f32::min);
    if grid.is_some() {
        println!("{name:<14} {:<10} first channel at {top:>4}, {rows} whole channels above {foot}", s.id);
    }
    let over = frame.scene(&case.state, Some(&doc), &mut text);
    let mut all = Scene::default();
    all.pieces.push(Piece {
        node: "screen",
        part: "",
        rect: Rect::new(0.0, 0.0, window.width, window.height),
        scroller: None,
        when: When::Always,
        paint: Paint::Box { fill: theme.colour("bg"), line: Default::default(), thick: 0.0, corner: 0.0 },
    });
    let before = scene.scrollers.len();
    let below = scene.pieces.into_iter().filter(|p| p.rect.y < window.height);
    all.pieces.extend(below.map(|p| Piece { when: When::Always, ..p }));
    all.pieces.extend(
        over.pieces.into_iter().filter(|p| p.when == When::Always).map(|p| Piece { scroller: p.scroller.map(|s| s + before), ..p }),
    );
    if let Some((dock, at)) = dock.zip(at) {
        let moved = |p: Piece<'_>| Rect { x: p.rect.x + at.x, y: p.rect.y + at.y, ..p.rect };
        all.pieces.extend(dock.scene.pieces.into_iter().filter(|p| p.when == When::Always).map(|p| Piece { rect: moved(p.clone()), ..p }));
    }
    all.scrollers.extend(scene.scrollers);
    all.scrollers.extend(over.scrollers);
    witty_screens_kit::svg::svg("guide", &all, &View::default(), window.width, window.height, window.right_to_left, &mut text)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().expect("the folder to write to"));
    let only = args.next();
    std::fs::create_dir_all(&out).expect("the folder");
    let one = |id, form, size, insets| Screen { id, form, size, insets, scale: 1.0, rtl: false };
    let screens = [
        one("tv-1920", "tv", (1920, 1080), [0; 4]),
        one("desk-1440", "web", (1440, 900), [0; 4]),
        one("wide-3440", "web", (3440, 1440), [0; 4]),
        one("phone-390", "phone", (390, 844), [47, 0, 34, 0]),
        Screen { rtl: true, ..one("desk-rtl", "web", (1440, 900), [0; 4]) },
        Screen { scale: 2.0, ..one("desk-200", "web", (1440, 900), [0; 4]) },
        one("side-844", "phone", (844, 390), [0, 47, 21, 47]),
    ];
    let app = experience("lumen").expect("the app's look");
    for look in LOOKS.iter().filter(|l| only.as_deref().is_none_or(|o| o == **l)) {
        let mut props = json!({"look": look});
        if *look == "custom" {
            // Somebody's own: the newspaper's columns in the narrow type, in green, with blocks for figures.
            props = json!({"look": "custom", "shape": "box", "typeface": "plain", "clockStyle": "blocks", "focusStyle": "ring", "focusWidth": 4,
                "keyColours": false, "clockSide": "end", "progressStyle": "blocks",
                "colors": {"background": "#0d1f17", "programmes": "#17372a", "onNow": "#245c43", "highlight": "#ffb4a2", "accent": "#ffb4a2", "text": "#f3fff8"}});
        }
        for s in &screens {
            std::fs::write(out.join(format!("{look}-{}.svg", s.id)), picture(look, &page(&props), &channels(), "lumen", &app.theme, s))
                .expect("written");
        }
    }
    if only.is_none() {
        let (page, items) = choices();
        for s in screens.iter().filter(|s| matches!(s.id, "tv-1920" | "desk-1440" | "phone-390")) {
            std::fs::write(out.join(format!("choose-{}.svg", s.id)), picture("choose", &page, &items, "lumen", &app.theme, s))
                .expect("written");
        }
    }
}
