// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What must hold for the app's frame in every golden frame (`schemas/sdui/9/frames`): a remote
//! reaches every stop of it, the page and the frame keep apart, a language read from the right
//! gets the frame mirrored, and the page's window and the frame cover the screen.

use std::collections::BTreeSet;
use std::path::Path;
use witty_screens::canned::FrameCase;
use witty_screens::scene::{Rect, RoughMeasure, Scene, Stop, TextMeasure, TextSize, TextStyle, Theme, Towards, View, Window};
use witty_screens::{Document, Frame, FrameCorner, FrameState, Stage};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9");

fn cases() -> Vec<(FrameCase, Option<Document>)> {
    let mut paths: Vec<_> = std::fs::read_dir(format!("{ROOT}/frames")).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let all: Vec<_> = paths
        .iter()
        .map(|p| {
            let case: FrameCase = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
            assert_eq!(p.file_stem().unwrap().to_str(), Some(case.id.as_str()), "a frame's file is named by its ID");
            let doc = case.document(Path::new(ROOT)).unwrap();
            (case, doc)
        })
        .collect();
    assert!(all.len() >= 13, "a golden frame for every menu style");
    all
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x + 0.5 < b.x + b.w && b.x + 0.5 < a.x + a.w && a.y + 0.5 < b.y + b.h && b.y + 0.5 < a.y + a.h
}

#[test]
fn every_menu_style_has_a_golden_frame() {
    let styles: BTreeSet<String> = cases().iter().map(|(c, _)| c.shell().nav).collect();
    for style in [
        "sidebar",
        "rail",
        "railDrawer",
        "bottomTabs",
        "topTabs",
        "floatingGlassBar",
        "cableBar",
        "bevelBar",
        "teleKeys",
        "crossbar",
        "ornamentTabs",
        "tvTopMenu",
        "tvSideMenu",
    ] {
        assert!(styles.contains(style), "no golden frame has the menu style {style}: {styles:?}");
    }
}

#[test]
fn a_remote_reaches_every_stop_of_a_television_frame() {
    for (case, doc) in cases().iter().filter(|(c, _)| c.form_factor == "tv") {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let scene = frame.scene(&case.state, doc.as_ref(), &mut RoughMeasure);
        assert!(!scene.stops.is_empty(), "{}: a frame has stops", case.id);
        let view = View::default();
        // Coming in from the middle of the page.
        let middle = Rect { x: window.width / 2.0, y: window.height / 2.0, w: 1.0, h: 1.0 };
        let first = frame.enter(&scene, &case.state, middle, &view).expect("focus comes into the frame");
        let current = scene.stops.iter().position(|s| s.node == case.state.current && s.part.is_empty());
        if let Some(c) = current {
            assert_eq!(first, c, "{}: coming into the frame goes to the current entry", case.id);
        }
        let mut seen = BTreeSet::from([first]);
        let mut todo = vec![first];
        while let Some(at) = todo.pop() {
            for towards in [Towards::Up, Towards::Down, Towards::Left, Towards::Right] {
                if let Some(n) = scene.next(at, towards, &view).filter(|n| seen.insert(*n)) {
                    todo.push(n);
                }
            }
        }
        let missed: Vec<_> = (0..scene.stops.len()).filter(|i| !seen.contains(i)).map(|i| scene.stops[i].node).collect();
        assert!(missed.is_empty(), "{}: the remote can't reach {missed:?}", case.id);
        assert!(frame.back_to_menu(), "{}: Back goes to a television's menu first", case.id);
    }
}

#[test]
fn every_stop_says_what_it_is() {
    for (case, doc) in cases() {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let scene = frame.scene(&case.state, doc.as_ref(), &mut RoughMeasure);
        for s in &scene.stops {
            let said = scene.access.iter().find(|a| a.node == s.node && !a.label.is_empty() && !a.role.is_empty());
            assert!(said.is_some(), "{}: the stop {:?} has no name for assistive technology", case.id, s.node);
            assert!(s.focus.is_some_and(|f| f.group.starts_with("frame.")), "{}: {:?} is in a frame focus group", case.id, s.node);
        }
        if !case.state.current.is_empty() && scene.stops.iter().any(|s| s.node == case.state.current) {
            assert!(
                scene.access.iter().any(|a| a.node == case.state.current && a.selected),
                "{}: the current entry is marked selected",
                case.id
            );
        }
    }
}

#[test]
fn the_page_and_the_frame_keep_apart() {
    for (case, doc) in cases() {
        let Some(doc) = doc.as_ref().filter(|d| !d.root.children.is_empty()) else { continue };
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let inner = frame.page(Some(doc));
        assert_eq!((inner.width, inner.height), (window.width, window.height), "{}: the page is laid out on the screen", case.id);
        if frame.overlays() {
            continue;
        }
        let stage = Stage::new(doc, &inner, &theme, &mut RoughMeasure);
        let page: Scene = stage.scene(&View::default(), &mut RoughMeasure);
        // Parts that lie over the page: a dock of round buttons a page asks for floats over it.
        let parts: Vec<_> = frame.parts(Some(doc)).into_iter().filter(|(n, _)| *n != "systemDock" && *n != "search").collect();
        for s in page.stops.iter().filter(|s| s.rect.y < window.height && s.scroller.is_none()) {
            for (name, r) in &parts {
                assert!(!overlap(s.rect, *r), "{}: the page's {:?} at {:?} is under the frame's {name} at {r:?}", case.id, s.node, s.rect);
            }
        }
    }
}

#[test]
fn the_page_window_and_the_frame_cover_the_screen() {
    for (case, doc) in cases() {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let inner = frame.page(doc.as_ref());
        let parts = frame.parts(doc.as_ref());
        let (w, h) = (window.width, window.height);
        // What the device keeps clear itself (a television's overscan), and the window's own insets.
        let s = witty_screens::profile_for(&case.form_factor, "").safe_area;
        let mut clear = [s.top, s.right, s.bottom, s.left].map(|v| v as f32);
        clear.iter_mut().zip(window.insets).for_each(|(c, i)| *c = c.max(i));
        // Each side the page is kept from, a part of the frame stands at (a floating bar a little
        // way in), out to where the page starts.
        for (side, (inset, clear)) in inner.insets.into_iter().zip(clear).enumerate() {
            if inset <= clear + 0.5 {
                continue;
            }
            let reaches = |r: &Rect| match side {
                0 => r.y <= window.insets[0] + 48.0 && r.y + r.h <= inset + 0.5 && r.y + r.h >= inset - 80.0,
                1 => r.x + r.w >= w - window.insets[1] - 48.0 && r.x >= w - inset - 0.5 && r.x <= w - inset + 80.0,
                2 => r.y + r.h >= h - window.insets[2] - 48.0 && r.y >= h - inset - 0.5 && r.y <= h - inset + 80.0,
                _ => r.x <= window.insets[3] + 48.0 && r.x + r.w <= inset + 0.5 && r.x + r.w >= inset - 80.0,
            };
            // A system dock floats a little way from the foot.
            let floats = |n: &str, r: &Rect| n == "systemDock" && side == 2 && r.y + r.h <= h && r.y >= h - inset - 0.5;
            assert!(
                parts.iter().any(|(n, r)| reaches(r) || floats(n, r)),
                "{}: the page is kept {inset} from side {side}, and no part of the frame is there: {parts:?}",
                case.id
            );
        }
        for (name, r) in &parts {
            assert!(
                r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= w + 0.5 && r.y + r.h <= h + 0.5,
                "{}: the {name} is off the screen",
                case.id
            );
        }
    }
}

#[test]
fn a_language_read_from_the_right_mirrors_the_frame() {
    for (case, doc) in cases().into_iter().filter(|(c, _)| c.right_to_left) {
        let mut left = case.clone();
        left.right_to_left = false;
        let (menu, shell, theme) = (case.menu(), case.shell(), Theme::sample());
        let (wr, wl) = (case.window(), left.window());
        let right = Frame::new(&menu, &shell, &wr, &theme, &case.server, &mut RoughMeasure);
        let normal = Frame::new(&menu, &shell, &wl, &theme, &case.server, &mut RoughMeasure);
        let (a, b) =
            (right.scene(&case.state, doc.as_ref(), &mut RoughMeasure), normal.scene(&case.state, doc.as_ref(), &mut RoughMeasure));
        assert_eq!(a.stops.len(), b.stops.len(), "{}: the same stops", case.id);
        for (s, t) in a.stops.iter().zip(&b.stops) {
            assert_eq!((s.node, s.part), (t.node, t.part), "{}: in the same order", case.id);
            let mirrored = wr.width - t.rect.x - t.rect.w;
            assert!(
                (s.rect.x - mirrored).abs() < 0.5 && (s.rect.y - t.rect.y).abs() < 0.5 && (s.rect.w - t.rect.w).abs() < 0.5,
                "{}: {:?} is at {:?}, mirrored from {:?}",
                case.id,
                s.node,
                s.rect,
                t.rect
            );
        }
        let (pr, pl) = (right.page(doc.as_ref()), normal.page(doc.as_ref()));
        assert_eq!(
            [pr.insets[0], pr.insets[1], pr.insets[2], pr.insets[3]],
            [pl.insets[0], pl.insets[3], pl.insets[2], pl.insets[1]],
            "{}",
            case.id
        );
        assert_eq!(right.edge().map(|t| t as u8), normal.edge().map(|t| mirror(t) as u8), "{}: into the menu the other way", case.id);
    }
}

fn mirror(t: Towards) -> Towards {
    match t {
        Towards::Left => Towards::Right,
        Towards::Right => Towards::Left,
        other => other,
    }
}

/// More lists only what the bar has no room for: an entry is never in both.
#[test]
fn an_entry_is_in_the_bar_or_under_more_and_never_in_both() {
    for (case, doc) in cases() {
        let (menu, shell, theme) = (case.menu(), case.shell(), Theme::sample());
        for width in [1.0, 0.8, 0.65] {
            let mut window = case.window();
            window.width *= width;
            let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
            let mut state = case.state.clone();
            (state.more, state.group, state.drawer) = (false, String::new(), None);
            let of = |s: &Scene<'_>| s.stops.iter().filter(|s| s.part.is_empty()).map(|s| s.node.to_string()).collect::<Vec<_>>();
            let bar = of(&frame.scene(&state, doc.as_ref(), &mut RoughMeasure));
            state.more = true;
            let open = of(&frame.scene(&state, doc.as_ref(), &mut RoughMeasure));
            // A look may draw an entry in two places of its own; opening More adds none that already shows.
            let times = |list: &[String], node: &String| list.iter().filter(|n| *n == node).count();
            for node in &bar {
                assert!(times(&open, node) <= times(&bar, node), "{} at {width}: {node} is in the bar and under More: {open:?}", case.id);
            }
        }
    }
}

#[test]
fn picking_entries_opens_and_goes() {
    for (case, doc) in cases() {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let mut state = case.state.clone();
        let scene = frame.scene(&state, doc.as_ref(), &mut RoughMeasure);
        if let Some(more) = scene.stops.iter().position(|s| s.part == "more") {
            let was = state.more;
            assert!(frame.pick(&scene, more, &mut state).is_none(), "{}: More opens, and goes nowhere", case.id);
            assert_ne!(state.more, was, "{}: More opens and closes", case.id);
        }
        let mut state = case.state.clone();
        if let Some(entry) =
            scene.stops.iter().position(|s| s.part.is_empty() && menu.items.iter().any(|e| e.id == s.node && e.drawer.is_none()))
        {
            assert!(frame.pick(&scene, entry, &mut state).is_some(), "{}: an entry goes somewhere", case.id);
        }
    }
}

/// A view that keeps playing sits in a 16:9 corner at the end edge, on the screen and clear of the
/// frame's other parts, with three stops a remote reaches: to move it, to open its page and to close it.
#[test]
fn a_corner_view_keeps_clear_of_the_frame_and_opens_or_closes() {
    use witty_screens::FrameCorner;
    for (case, doc) in cases() {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let mut state = case.state.clone();
        assert!(frame.corner_at(doc.as_ref(), &state).is_none(), "{}: no corner until something plays there", case.id);
        state.corner = Some(FrameCorner { label: "Live TV".into(), to: "/madeup-tv".into(), ..FrameCorner::default() });
        state.dock = 48.0;
        let at = frame.corner_at(doc.as_ref(), &state).expect("a corner");
        let (c, v) = (at.card, at.view);
        assert!((v.w * 9.0 / 16.0 - v.h).abs() <= 1.0, "{}: the view is 16:9: {v:?}", case.id);
        assert!(c.x >= 0.0 && c.y >= 0.0 && c.x + c.w <= window.width + 0.5 && c.y + c.h <= window.height + 0.5, "{}: {c:?}", case.id);
        let end_half = if window.right_to_left { c.x + c.w / 2.0 < window.width / 2.0 } else { c.x + c.w / 2.0 > window.width / 2.0 };
        assert!(end_half, "{}: the corner is at the end edge: {c:?}", case.id);
        for (name, r) in frame.parts(doc.as_ref()).into_iter().filter(|(n, _)| matches!(*n, "nav" | "systemDock" | "legend")) {
            assert!(!overlap(c, r), "{}: the corner {c:?} is over the frame's {name} at {r:?}", case.id);
        }
        let scene = frame.scene(&state, doc.as_ref(), &mut RoughMeasure);
        let stops: Vec<_> = scene.stops.iter().enumerate().filter(|(_, s)| s.node == "frame.corner").map(|(i, s)| (i, s.part)).collect();
        assert_eq!(stops.iter().map(|(_, p)| *p).collect::<Vec<_>>(), ["cornerMove", "cornerExpand", "cornerClose"], "{}", case.id);
        for (_, s) in scene.stops.iter().enumerate().filter(|(_, s)| s.node == "frame.corner") {
            assert!(s.focus.is_some_and(|f| f.group == "frame.corner"), "{}: a remote reaches the corner", case.id);
        }

        let mut open = state.clone();
        let action = frame.pick(&scene, stops[1].0, &mut open).expect("opening it goes to its page");
        assert_eq!((action.kind.as_str(), action.to.as_str()), ("navigate", "/madeup-tv"));
        assert!(open.corner.is_none(), "{}: the view plays on its page again", case.id);
        let mut closed = state.clone();
        assert!(frame.pick(&scene, stops[2].0, &mut closed).is_none());
        assert!(closed.corner.is_none(), "{}: closing it stops it", case.id);
    }
}

/// A look that puts the dock at the side gets a column of buttons at the end edge, in room the
/// page leaves for it; at the foot, the dock is a bar as wide as the window.
#[test]
fn a_dock_at_the_side_is_a_column_the_page_leaves_room_for() {
    let mut seen = 0;
    for (case, doc) in cases() {
        let Some(doc) = doc.as_ref() else { continue };
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let inner = frame.page(Some(doc));
        let stage = Stage::new(doc, &inner, &theme, &mut RoughMeasure);
        let Some(dock) = stage.dock(&View::default(), &mut RoughMeasure) else { continue };
        if dock.sheet {
            continue;
        }
        let side = shell.placements.get("dock").is_some_and(|p| p.position == "side") && doc.dock_has_buttons();
        assert_eq!(dock.side, side, "{}", case.id);
        let at = frame.dock_at(Some(doc), dock.width, dock.scene.height).expect("the dock shows");
        if !side {
            assert_eq!(dock.width, window.width, "{}: a bar is as wide as the window", case.id);
            continue;
        }
        seen += 1;
        assert_eq!(dock.width, witty_screens::side_dock_width(&doc.layout.clone().unwrap_or_default()), "{}", case.id);
        let end = if window.right_to_left { at.x } else { window.width - at.x - at.w };
        assert!(end >= 0.0 && end <= inner.insets[1].max(inner.insets[3]), "{}: the column is at the end edge: {at:?}", case.id);
        assert!(at.y >= 0.0 && at.y + at.h <= window.height, "{}: {at:?}", case.id);
        let page = stage.scene(&View::default(), &mut RoughMeasure);
        for s in page.stops.iter().filter(|s| s.rect.y < window.height && s.scroller.is_none()) {
            assert!(!overlap(s.rect, at), "{}: the page's {:?} at {:?} is under the dock at {at:?}", case.id, s.node, s.rect);
        }
        assert!(dock.scene.stops.iter().all(|s| s.rect.x >= 0.0 && s.rect.x + s.rect.w <= dock.width + 0.5), "{}", case.id);
    }
    assert!(seen >= 1, "a golden frame has its dock at the side");
}

/// A dock with only a key legend, as a television's Home has, gets no column at the side: it is a
/// bar with the legend at its end, and the page keeps its room at the end edge.
#[test]
fn a_dock_with_only_a_legend_is_a_bar_even_at_the_side() {
    let mut seen = 0;
    for (case, doc) in cases() {
        let Some(doc) = doc.as_ref() else { continue };
        let shell = case.shell();
        if shell.placements.get("dock").is_none_or(|p| p.position != "side") || !doc.dock_has_buttons() {
            continue;
        }
        let (menu, window, theme) = (case.menu(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let with_buttons = frame.page(Some(doc));
        let Some(side) = Stage::new(doc, &with_buttons, &theme, &mut RoughMeasure).dock(&View::default(), &mut RoughMeasure) else {
            continue;
        };
        if !side.side {
            continue;
        }
        let mut only = doc.clone();
        let dock = only.root.children.iter_mut().find(|n| n.component == "Dock").expect("a dock");
        dock.children.retain(|c| c.component == "KeyLegend");
        if dock.children.is_empty() {
            dock.children.push(witty_screens::Node { component: "KeyLegend".into(), id: "keys".into(), ..Default::default() });
        }
        assert!(!only.dock_has_buttons());
        let inner = frame.page(Some(&only));
        assert!(inner.insets[1] < with_buttons.insets[1], "{}: the page keeps its end room", case.id);
        assert!(!frame.parts(Some(&only)).iter().any(|(n, _)| *n == "dock"), "{}: no column", case.id);
        let bar = Stage::new(&only, &inner, &theme, &mut RoughMeasure).dock(&View::default(), &mut RoughMeasure).expect("the legend shows");
        assert!(!bar.side && !bar.sheet, "{}", case.id);
        assert_eq!(bar.width, window.width, "{}: a bar is as wide as the window", case.id);
        seen += 1;
    }
    assert!(seen >= 1, "a golden frame has its dock at the side");
}

/// The owner's name survives every look: a short name is drawn whole, letter by letter in its own
/// colours, on every device, and each run has the room it is measured at, so no app cuts it.
#[test]
fn a_short_name_is_never_cut_short() {
    use witty_screens::scene::{Paint, TextMeasure};
    let devices =
        [("phone", 390.0, 844.0), ("tablet", 1024.0, 768.0), ("desktop", 1280.0, 800.0), ("web", 1280.0, 800.0), ("tv", 1920.0, 1080.0)];
    let names = [
        serde_json::json!({"name": "Moon"}),
        serde_json::json!({"name": "Moon", "parts": [{"text": "Moon", "bold": true, "color": {"kind": "gradient", "stops": ["#ff4fa3", "#ffd84a"]}}]}),
    ];
    for look in &witty_screens::catalogue::catalogue().experiences {
        for (ff, w, h) in devices {
            for server in &names {
                let case: FrameCase = serde_json::from_value(serde_json::json!({
                    "id": "moon", "title": "Moon", "look": look.id, "formFactor": ff, "width": w, "height": h, "server": server,
                }))
                .unwrap();
                let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
                let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
                let scene = frame.scene(&case.state, None, &mut RoughMeasure);
                let mut said = String::new();
                for p in scene.pieces.iter().filter(|p| p.node == "frame.brand" || p.node == "frame.statusBar") {
                    let Paint::Text { text, style, .. } = &p.paint else { continue };
                    let need = RoughMeasure.measure(text, style, f32::INFINITY, 1).width;
                    assert!(p.rect.w + 0.5 >= need, "{} on {ff}: {text:?} has {} of the {need} it needs", look.id, p.rect.w);
                    said.push_str(text);
                }
                assert!(!said.contains('…'), "{} on {ff}: the name is cut short: {said:?}", look.id);
                // A rail has room for the name's first letter only, drawn whole.
                let initial = said.chars().count() == 1 && "Moon".starts_with(said.as_str());
                assert!(said.is_empty() || initial || said.contains("Moon"), "{} on {ff}: the name is drawn as {said:?}", look.id);
            }
        }
    }
}

/// A long name is whole in the narrowest window too: drawn smaller, never cut and never past its room.
#[test]
fn a_long_name_is_whole_in_the_narrowest_window() {
    use witty_screens::scene::Paint;
    let (mut case, _) = cases().into_iter().find(|(c, _)| c.id == "aero-desktop-long-name").unwrap();
    case.width = 240.0;
    let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
    let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
    let scene = frame.scene(&case.state, None, &mut RoughMeasure);
    let texts = scene.pieces.iter().filter(|p| p.node == "frame.brand");
    let texts: Vec<_> = texts.filter_map(|p| if let Paint::Text { text, .. } = &p.paint { Some((text, p.rect)) } else { None }).collect();
    let letters = |text: &str| text.chars().filter(|c| *c != ' ').collect::<String>();
    assert_eq!(texts.iter().map(|t| letters(t.0)).collect::<String>(), letters(&case.server.name));
    let brand = scene.stops.iter().find(|s| s.node == "frame.brand").map(|s| s.rect).expect("the name is a stop");
    assert!(texts.iter().all(|t| t.1.x + t.1.w <= brand.x + brand.w + 0.5), "nothing runs past the name's room");
}

/// An editor's preview colours the name as the frame does: a gradient letter by letter, from its
/// first stop to its last, and the theme's colours for the plain and accent parts.
#[test]
fn the_names_runs_are_the_frames() {
    use witty_screens::scene::Colour;
    use witty_screens::{NameHue, ServerName};
    let server: ServerName = serde_json::from_value(serde_json::json!({"name": "Moon TV", "parts": [
        {"text": "Moon", "color": {"kind": "gradient", "stops": ["#ff0000", "#0000ff"]}},
        {"text": " TV", "accent": true, "bold": true}
    ]}))
    .unwrap();
    let theme = Theme::sample();
    let runs = server.runs(&theme);
    assert_eq!(runs.iter().map(|r| r.text).collect::<String>(), "Moon TV");
    assert_eq!(runs.len(), 5, "a letter a run in the gradient");
    assert_eq!(runs[0].colour, NameHue::Own(Colour::parse("#ff0000").unwrap()));
    assert_eq!(runs[3].colour, NameHue::Own(Colour::parse("#0000ff").unwrap()));
    assert_eq!((runs[4].colour, runs[4].bold), (NameHue::Accent, true));
    assert_eq!(NameHue::Accent.colour(&theme), theme.role("Frame", "brand"));
}

/// The name's parts stand in the name's own order, whichever way the app is read; only the name's box is mirrored.
#[test]
fn the_name_keeps_its_own_reading_order() {
    use witty_screens::scene::Paint;
    let grad = serde_json::json!({"kind": "gradient", "stops": ["#ff4fa3", "#ffd84a"]});
    // Each name's parts, and its pieces as they are seen from the left.
    let names = [
        (
            "Latin",
            serde_json::json!([{"text": "Witty"}, {"text": "Media", "accent": true}, {"text": "Server"}]),
            vec!["Witty", "Media", "Server"],
        ),
        ("Hebrew", serde_json::json!([{"text": "בית"}, {"text": " אור", "accent": true}]), vec![" אור", "בית"]),
        ("letter by letter", serde_json::json!([{"text": "אור", "color": grad}]), vec!["ר", "ו", "א"]),
        ("Latin first", serde_json::json!([{"text": "TV "}, {"text": "אור", "color": grad}]), vec!["TV ", "ר", "ו", "א"]),
        ("Hebrew first", serde_json::json!([{"text": "אור"}, {"text": " TV", "accent": true}]), vec!["TV", " ", "אור"]),
    ];
    let mut seen = 0;
    for look in &witty_screens::catalogue::catalogue().experiences {
        for (what, parts, expected) in &names {
            for right_to_left in [false, true] {
                let name: String = parts.as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap()).collect();
                let case: FrameCase = serde_json::from_value(serde_json::json!({
                    "id": "name", "title": "Name", "look": look.id, "formFactor": "desktop", "width": 1280, "height": 800,
                    "rightToLeft": right_to_left, "server": {"name": name, "parts": parts},
                }))
                .unwrap();
                let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
                let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
                let scene = frame.scene(&case.state, None, &mut RoughMeasure);
                for node in ["frame.brand", "frame.statusBar"] {
                    let mut pieces: Vec<_> = scene
                        .pieces
                        .iter()
                        .filter(|p| p.node == node)
                        .filter_map(|p| if let Paint::Text { text, .. } = &p.paint { Some((p.rect, text.to_string())) } else { None })
                        .filter(|(_, text)| expected.contains(&text.as_str()))
                        .collect();
                    // A badge's one letter is no name.
                    if pieces.len() < expected.len() {
                        continue;
                    }
                    pieces.drain(..pieces.len() - expected.len());
                    pieces.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
                    let order: Vec<_> = pieces.iter().map(|p| p.1.as_str()).collect();
                    assert_eq!(&order, expected, "{} {what}, right to left {right_to_left}", look.id);
                    // A part's box is rounded up, its place is not.
                    for two in pieces.windows(2) {
                        assert!((two[0].0.x + two[0].0.w - two[1].0.x).abs() <= 1.0, "{} {what}: side by side", look.id);
                    }
                    seen += 1;
                }
            }
        }
    }
    assert!(seen >= 20, "the name is drawn in enough looks to tell: {seen}");
}

/// The current entry is drawn heavier, and every entry has room for that: the menu lies the same
/// whichever is current, and no name of a bar is cut that fits when it isn't.
#[test]
fn choosing_another_entry_moves_nothing_and_cuts_nothing() {
    struct Weighed;
    impl TextMeasure for Weighed {
        fn measure(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> TextSize {
            // A heavier letter is wider, by more than a frame rounds away.
            let heavier = TextStyle { size: style.size * (1.0 + f32::from(style.weight) / 1000.0), ..*style };
            RoughMeasure.measure(text, &heavier, width, lines)
        }
    }
    for (case, doc) in cases() {
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut Weighed);
        let places = |current: &str| {
            let state = witty_screens::FrameState { current: current.into(), ..case.state.clone() };
            let scene = frame.scene(&state, doc.as_ref(), &mut Weighed);
            scene.stops.iter().map(|s| (s.node.to_owned(), s.rect)).collect::<Vec<_>>()
        };
        let first = places("");
        for e in &menu.items {
            assert_eq!(places(&e.id), first, "{}: {} is current", case.id, e.id);
        }
    }
}

#[test]
fn everything_pressed_in_a_frame_has_the_least_size_an_app_asks_for() {
    let mut wrong = BTreeSet::new();
    for (case, doc) in &cases() {
        let (menu, shell, theme) = (case.menu(), case.shell(), Theme::sample());
        let mut states = vec![case.state.clone()];
        states.push(FrameState { more: true, ..case.state.clone() });
        states.push(FrameState { open: true, ..case.state.clone() });
        states.push(FrameState {
            corner: Some(FrameCorner { label: "Live TV".into(), to: "/live".into(), ..FrameCorner::default() }),
            ..case.state.clone()
        });
        for e in &menu.items {
            if !e.group.is_empty() {
                states.push(FrameState { group: e.group.clone(), ..case.state.clone() });
            }
            if let Some(library) = e.drawer.as_ref().and_then(|_| e.params.get("library")?.parse().ok()) {
                states.push(FrameState { drawer: Some(library), ..case.state.clone() });
            }
        }
        for right_to_left in [false, true] {
            let window = Window { min_target: 44.0, right_to_left, ..case.window() };
            let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
            for state in &states {
                let scene = frame.scene(state, doc.as_ref(), &mut RoughMeasure);
                let group = |s: &Stop| s.focus.map(|f| f.group.clone()).unwrap_or_default();
                // What opens over the frame, and what stands over the page.
                let above = |g: &str| {
                    state.open || g.ends_with(".more") || g.ends_with(".group") || g.ends_with(".drawer") || g.ends_with(".corner")
                };
                for (i, a) in scene.stops.iter().enumerate() {
                    if a.rect.w < 43.9 || a.rect.h < 43.9 {
                        wrong.insert(format!("small: {}: {} {:?} {:?}", case.id, a.node, a.part, a.rect));
                    }
                    for b in &scene.stops[i + 1..] {
                        let apart = group(a) != group(b) && (above(&group(a)) || above(&group(b)));
                        if !apart && a.scroller == b.scroller && overlap(a.rect, b.rect) {
                            wrong.insert(format!("over: {}: {} and {}: {:?} {:?}", case.id, a.node, b.node, a.rect, b.rect));
                        }
                    }
                }
            }
        }
    }
    let told: Vec<_> = wrong.iter().take(60).cloned().collect();
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), told.join("\n"));
}

/// A badge nobody chose anything for is the server's logo, whatever the server is called; a picture or letters the
/// owner chose are drawn in its place.
#[test]
fn a_badge_nobody_chose_is_the_logo() {
    use witty_screens::scene::Paint;
    use witty_screens::{LOGO, ServerName};
    let (mut logos, mut pictures, mut letters) = (0, 0, 0);
    for (case, document) in cases() {
        let (menu, shell, window) = (case.menu(), case.shell(), case.window());
        let theme = Theme::sample();
        let badge = |mark: &str, picture: &str| {
            let server = ServerName { mark: mark.into(), picture: picture.into(), ..ServerName::plain("Zebra") };
            let frame = Frame::new(&menu, &shell, &window, &theme, &server, &mut RoughMeasure);
            let scene = frame.scene(&case.state, document.as_ref(), &mut RoughMeasure);
            scene
                .pieces
                .iter()
                .filter(|p| p.node == "frame.brand")
                .filter_map(|p| match &p.paint {
                    Paint::Picture { url, .. } => Some((*url).to_owned()),
                    Paint::Text { text, .. } if text == "Z" || text == "Q" => Some(text.to_string()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        };
        logos += usize::from(badge("", "") == [LOGO]);
        pictures += usize::from(badge("", "/mine.png") == ["/mine.png"]);
        letters += usize::from(badge("Q", "") == ["Q"]);
    }
    assert!(logos > 0, "no frame has a badge");
    assert_eq!((pictures, letters), (logos, logos));
}
