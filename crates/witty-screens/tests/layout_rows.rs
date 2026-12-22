// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The layout of a page, a value at a time: width classes, the gaps of a Stack, the shape and fit
//! of a picture, where a two-column section stacks, and the pictures of the tvOS Top Shelf.

use serde_json::{Value, json};
use witty_screens::catalogue::component;
use witty_screens::scene::{Paint, Rect, RoughMeasure, Scene, Theme, View, Window};
use witty_screens::{Document, Item, Stage, TOP_SHELF_TTL, VERSION, Viewport, aspect_height, breakpoint, profile_for, top_shelf};

// LAY-139: the width classes.

#[test]
fn a_window_is_compact_medium_expanded_or_large_by_its_width() {
    // Just below, at and above each edge.
    for (width, class) in [
        (0, "compact"),
        (1, "compact"),
        (599, "compact"),
        (600, "medium"),
        (601, "medium"),
        (839, "medium"),
        (840, "expanded"),
        (841, "expanded"),
        (1199, "expanded"),
        (1200, "large"),
        (1201, "large"),
        (3840, "large"),
    ] {
        assert_eq!(breakpoint(width), class, "{width} points");
    }
    assert_eq!(breakpoint(-5), "compact", "a width that makes no sense is the smallest class");
}

/// The class a window's width gives the profile that renders for it, as a television's canvas is fixed.
#[test]
fn the_class_reaches_the_profile_of_a_window_but_never_a_television() {
    let at = |ff: &str, width: i64| profile_for(ff, "").with_viewport(&Viewport { width, height: 800 }).breakpoint;
    for (width, class) in [(599, "compact"), (600, "medium"), (839, "medium"), (840, "expanded"), (1199, "expanded"), (1200, "large")] {
        assert_eq!(at("web", width), class, "{width}");
        assert_eq!(at("tablet", width), class, "{width}");
    }
    assert_eq!(at("tv", 400), "large", "a television's canvas is fixed");
    // Without a width, the profile keeps its own class.
    assert_eq!(at("phone", 0), "compact");
    assert_eq!(profile_for("web", "").window_width(), 1440);
    for (class, width) in [("compact", 390), ("medium", 720), ("expanded", 1024), ("large", 1440)] {
        let mut l = profile_for("web", "");
        l.breakpoint = class.into();
        assert_eq!(l.window_width(), width, "{class}");
        assert_eq!(breakpoint(width), class, "the usual width of a class is in it");
    }
}

// LAY-130, 131: Stack, Image and Split.

fn doc(children: Value) -> Document {
    serde_json::from_value(json!({
        "version": VERSION,
        "page": {"id": "t", "kind": "custom", "title": "T"},
        "root": {"type": "Page", "id": "page", "children": children}
    }))
    .expect("the page reads")
}

fn picture(id: &str, props: Value) -> Value {
    let mut props = props;
    props["image"] = json!({"url": format!("/api/{id}.png"), "width": 400, "height": 400});
    json!({"type": "Image", "id": id, "props": props})
}

fn options(component_name: &str, prop: &str) -> Vec<String> {
    let c = component(component_name).unwrap_or_else(|| panic!("no {component_name}"));
    c.prop(prop).unwrap_or_else(|| panic!("{component_name} has no {prop}")).options.iter().map(|o| o.value.clone()).collect()
}

/// Where each picture of the page is, by its node.
fn pictures(doc: &Document, width: f32) -> Vec<(String, Rect, bool)> {
    let window = Window::new(width, 4000.0);
    let stage = Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure);
    let scene: Scene<'_> = stage.scene(&View::default(), &mut RoughMeasure);
    scene
        .pieces
        .iter()
        .filter_map(|p| match p.paint {
            Paint::Picture { fill, .. } => Some((p.node.to_owned(), p.rect, fill)),
            _ => None,
        })
        .collect()
}

fn find<'a>(all: &'a [(String, Rect, bool)], id: &str) -> &'a (String, Rect, bool) {
    all.iter().find(|p| p.0 == id).unwrap_or_else(|| panic!("no picture {id} in {all:?}"))
}

#[test]
fn a_stack_has_every_gap_between_the_things_in_it_down_and_across() {
    let gaps = options("Stack", "gap");
    assert_eq!(gaps, ["none", "xs", "s", "m", "l", "xl"], "every value of the row");
    let web = profile_for("web", "");
    let space = |step: &str| web.space(step) as f32;
    assert_eq!([space("none"), space("xs"), space("s"), space("m"), space("l"), space("xl")], [0.0, 4.0, 8.0, 16.0, 24.0, 48.0]);

    let mut seen = Vec::new();
    for gap in gaps.iter().map(String::as_str).chain([""]) {
        let props = if gap.is_empty() { json!({}) } else { json!({"gap": gap}) };
        // Down: the second is under the first, the gap between.
        let tall = doc(json!([{"type": "Stack", "id": "s", "props": props, "children": [
            picture("a", json!({"aspect": "1/1"})), picture("b", json!({"aspect": "1/1"}))]}]));
        let all = pictures(&tall, 1440.0);
        let (a, b) = (find(&all, "a").1, find(&all, "b").1);
        let step = if gap.is_empty() { "m" } else { gap };
        assert_eq!(b.x, a.x);
        assert!((b.y - (a.y + a.h) - space(step)).abs() < 0.01, "down, gap {gap:?}: {a:?} then {b:?}");

        // Across: the second is beside the first, the gap between.
        let wide = doc(json!([{"type": "Stack", "id": "s", "props": {"direction": "row", "gap": step}, "children": [
            picture("a", json!({"aspect": "1/1"})), picture("b", json!({"aspect": "1/1"}))]}]));
        let all = pictures(&wide, 1440.0);
        let (a, b) = (find(&all, "a").1, find(&all, "b").1);
        assert_eq!(b.y, a.y);
        assert!((b.x - (a.x + a.w) - space(step)).abs() < 0.01, "across, gap {gap:?}: {a:?} then {b:?}");
        seen.push((b.x - (a.x + a.w)).round());
    }
    assert_eq!(seen, [0.0, 4.0, 8.0, 16.0, 24.0, 48.0, 16.0], "each gap is its own width, and the usual is medium");
}

#[test]
fn a_picture_has_every_shape() {
    let shapes = options("Image", "aspect");
    assert_eq!(shapes, ["16/9", "21/9", "4/3", "1/1", "2/3"], "wide, extra wide, classic, square and poster");
    for (shape, ratio) in [("16/9", 16.0 / 9.0), ("21/9", 21.0 / 9.0), ("4/3", 4.0 / 3.0), ("1/1", 1.0), ("2/3", 2.0 / 3.0)] {
        let page = doc(json!([picture("p", json!({"aspect": shape}))]));
        let all = pictures(&page, 1440.0);
        let r = find(&all, "p").1;
        assert!((r.w / r.h - ratio).abs() < 0.01, "{shape}: {r:?}");
        assert_eq!(r.h, aspect_height(r.w.round() as i64, shape) as f32, "{shape}: the height the server asks the picture at");
        assert!(r.w <= 960.0, "a picture is at most 960 points wide: {r:?}");
    }
    // The usual is wide; one that is narrower than the window takes the window.
    let usual = pictures(&doc(json!([picture("p", json!({}))])), 1440.0);
    let wide = pictures(&doc(json!([picture("p", json!({"aspect": "16/9"}))])), 1440.0);
    assert_eq!(usual, wide);
    let narrow = pictures(&doc(json!([picture("p", json!({"aspect": "1/1"}))])), 390.0);
    assert!(find(&narrow, "p").1.w < 390.0);
}

#[test]
fn a_picture_fills_and_crops_or_shows_all_of_itself() {
    assert_eq!(options("Image", "fit"), ["cover", "contain"]);
    let fill = |props: Value| find(&pictures(&doc(json!([picture("p", props)])), 1440.0), "p").2;
    assert!(fill(json!({"fit": "cover"})), "cover fills and crops");
    assert!(!fill(json!({"fit": "contain"})), "contain shows all of it");
    assert!(fill(json!({})), "cover is the usual");
}

/// Two sections side by side, or one above the other, by the window and `stackBelow`.
#[test]
fn two_columns_stack_below_the_width_stack_below_names() {
    let both = ["compact", "medium", "expanded", "large"];
    assert_eq!(options("Split", "stackBelow"), &both[..3], "what a page may choose");
    let side_by_side = |stack_below: Option<&str>, width: f32| {
        let props = stack_below.map_or_else(|| json!({"gap": "m"}), |s| json!({"stackBelow": s, "gap": "m"}));
        let page = doc(json!([{"type": "Split", "id": "s", "props": props, "children": [
            picture("a", json!({"aspect": "1/1"})), picture("b", json!({"aspect": "1/1"}))]}]));
        let all = pictures(&page, width);
        let (a, b) = (find(&all, "a").1, find(&all, "b").1);
        if b.x > a.x {
            assert_eq!(b.y, a.y, "beside: on the same line");
            true
        } else {
            assert!(b.y >= a.y + a.h, "stacked: the second is under the first");
            assert_eq!(b.x, a.x);
            false
        }
    };
    // (the value, the width it starts to sit side by side at)
    for (value, from) in [("compact", 0.0), ("medium", 600.0), ("expanded", 840.0), ("large", 1200.0)] {
        for (width, want) in [(from - 1.0, false), (from, true), (from + 1.0, true), (1440.0, true)] {
            if width < 300.0 {
                // Narrower than anything the layout is asked to make room for.
                continue;
            }
            assert_eq!(side_by_side(Some(value), width), want, "stackBelow {value} at {width} points");
        }
    }
    assert!(side_by_side(Some("compact"), 320.0), "compact is side by side at any width");
    assert!(!side_by_side(None, 599.0), "medium is the usual");
    assert!(side_by_side(None, 600.0));
    assert!(!side_by_side(Some("large"), 1199.0) && side_by_side(Some("large"), 1200.0));
}

#[test]
fn two_columns_have_the_gap_they_are_given() {
    for gap in options("Split", "gap") {
        let page = doc(json!([{"type": "Split", "id": "s", "props": {"gap": gap, "stackBelow": "compact"}, "children": [
            picture("a", json!({"aspect": "1/1"})), picture("b", json!({"aspect": "1/1"}))]}]));
        let all = pictures(&page, 1440.0);
        let (a, b) = (find(&all, "a").1, find(&all, "b").1);
        let want = profile_for("web", "").space(&gap) as f32;
        assert!((b.x - (a.x + a.w) - want).abs() < 0.01, "gap {gap}: {a:?} then {b:?}");
    }
}

// LAY-177: the tvOS Top Shelf.

fn item(id: &str, kind: &str, images: &[(&str, &str)], route: &str) -> Item {
    Item {
        id: id.into(),
        kind: kind.into(),
        title: format!("Title {id}"),
        images: images.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        route: route.into(),
        ..Item::default()
    }
}

fn row(title: &str, items: Vec<Item>) -> (String, Vec<Item>) {
    (title.into(), items)
}

#[test]
fn the_top_shelf_asks_for_pictures_the_size_tvos_shows_them() {
    let rows = [row(
        "New",
        vec![
            item("m", "movie", &[("poster", "/api/i/m/poster")], "/item/m"),
            item("a", "album", &[("square", "/api/i/a/cover")], "/item/a"),
            item("e", "episode", &[("backdrop", "/api/i/e/still"), ("poster", "/api/i/e/poster")], "/item/e"),
            item("q", "movie", &[("poster", "/api/i/q/poster?v=3")], "/item/q"),
        ],
    )];
    let size = |shelf: &witty_screens::TopShelf, id: &str| {
        let i = shelf.sections[0].items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {id}"));
        let image = i.image.clone().expect("it has a picture");
        (i.shape.clone(), image.width, image.height, image.url)
    };
    let hd = top_shelf(&rows, &profile_for("tv", "hd"), TOP_SHELF_TTL);
    assert_eq!(size(&hd, "m"), ("poster".into(), 404, 608, "/api/i/m/poster?w=404".into()), "upright for a film");
    assert_eq!(size(&hd, "a"), ("square".into(), 608, 608, "/api/i/a/cover?w=608".into()), "square for music");
    assert_eq!(size(&hd, "e"), ("wide".into(), 908, 512, "/api/i/e/still?w=908".into()), "wide for what is watched in parts");
    assert_eq!(size(&hd, "q").3, "/api/i/q/poster?v=3&w=404", "a picture's own query stays");

    // A 4k television is shown twice the pixels.
    let uhd = top_shelf(&rows, &profile_for("tv", "4k"), TOP_SHELF_TTL);
    assert_eq!(size(&uhd, "m"), ("poster".into(), 808, 1216, "/api/i/m/poster?w=808".into()));
    assert_eq!(size(&uhd, "a"), ("square".into(), 1216, 1216, "/api/i/a/cover?w=1216".into()));
    assert_eq!(size(&uhd, "e"), ("wide".into(), 1816, 1024, "/api/i/e/still?w=1816".into()));

    // What isn't a television asks at one pixel a point.
    let phone = top_shelf(&rows, &profile_for("phone", ""), TOP_SHELF_TTL);
    assert_eq!(size(&phone, "m").1, 404);
}

#[test]
fn the_top_shelf_is_good_for_nine_hundred_seconds() {
    assert_eq!(TOP_SHELF_TTL, 900);
    let shelf = top_shelf(&[row("New", vec![item("m", "movie", &[], "/item/m")])], &profile_for("tv", "hd"), TOP_SHELF_TTL);
    assert_eq!(shelf.expires_in_sec, 900);
    assert_eq!(shelf.version, VERSION);
    let wire = serde_json::to_value(&shelf).unwrap();
    assert_eq!(wire["expiresInSec"], 900);
    assert_eq!(wire["version"], VERSION);
    assert_eq!(top_shelf(&[], &profile_for("tv", "hd"), 60).expires_in_sec, 60, "the server's own time is what is told");
}

#[test]
fn the_top_shelf_leaves_out_what_it_cannot_open_or_show() {
    let many: Vec<Item> = (0..14).map(|i| item(&format!("i{i}"), "movie", &[("poster", "/api/p")], &format!("/item/{i}"))).collect();
    let mut with_progress = item("p", "movie", &[("poster", "/api/p")], "/item/p");
    with_progress.progress = 0.123_456;
    with_progress.play_id = "p1".into();
    let mut done = item("d", "movie", &[("poster", "/api/p")], "/item/d");
    done.progress = 1.0;
    let rows = vec![
        row("Many", many),
        row("Nowhere to go", vec![item("n", "movie", &[("poster", "/api/p")], "item/n"), item("o", "movie", &[("poster", "/api/p")], "")]),
        row("Outside", vec![item("x", "movie", &[("poster", "https://example.org/p.png")], "/item/x")]),
        row("Progress", vec![with_progress, done]),
        row("Fourth", vec![item("f", "movie", &[], "/item/f")]),
        row("Fifth", vec![item("g", "movie", &[], "/item/g")]),
    ];
    let shelf = top_shelf(&rows, &profile_for("tv", "hd"), TOP_SHELF_TTL);
    let titles: Vec<&str> = shelf.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Many", "Outside", "Progress", "Fourth"], "a row with nothing to open is left out, and there are four at most");
    assert_eq!(shelf.sections[0].items.len(), 10, "ten items at most");
    assert!(shelf.sections[1].items[0].image.is_none(), "a picture from elsewhere isn't asked for through the server");
    let (p, d) = (&shelf.sections[2].items[0], &shelf.sections[2].items[1]);
    assert_eq!((p.progress, p.play_route.as_str()), (0.123, "/watch/p1"), "progress is to three places");
    assert_eq!((d.progress, d.play_route.as_str()), (0.0, ""), "a title that is finished has none");
}
