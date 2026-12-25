// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What must hold for the layout of every golden case, on every screen.

use std::collections::BTreeSet;
use witty_screens::canned::Case;
use witty_screens::scene::{Paint, RoughMeasure, Scene, Theme, Towards, View, When, Window};
use witty_screens::{Document, Node, PropsExt, Stage, render};

fn documents() -> Vec<(String, Document, Window)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases");
    let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|p| {
            let case: Case = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
            let modules = case.input.modules();
            let doc = render(&case.input.page, &case.input.context(&modules)).ok()?;
            let (w, h) = match case.input.request.form_factor.as_str() {
                "phone" => (390.0, 844.0),
                "tablet" => (820.0, 1180.0),
                "tv" => (1920.0, 1080.0),
                _ => (1440.0, 900.0),
            };
            Some((case.id, doc, Window::new(w, h)))
        })
        .collect()
}

/// Everything on a page, every row and the page scrolled to their ends, one window at a time.
fn everywhere<'d>(stage: &Stage<'d>, window: &Window, mut see: impl FnMut(&Scene<'d>, &View)) {
    let mut page = 0.0;
    loop {
        let mut view = View { page, ..View::default() };
        loop {
            let s = stage.scene(&view, &mut RoughMeasure);
            see(&s, &view);
            let mut more = false;
            for r in &s.scrollers {
                let at = view.rows.entry(r.node.into()).or_default();
                if *at + r.rect.w < r.content {
                    *at += r.rect.w;
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        page += window.height;
        if page > stage.height {
            return;
        }
    }
}

/// The nodes that take focus and are on screen: not in the slides of a Hero, a tab that isn't
/// chosen, a widget (which shows as many as fit) or the dock.
fn focusable<'d>(n: &'d Node, out: &mut BTreeSet<&'d str>) {
    if n.focus.is_some() && !matches!(n.component.as_str(), "Hero" | "DetailHeader" | "FilterBar") {
        out.insert(&n.id);
    }
    let hidden =
        matches!(n.component.as_str(), "Hero" | "Widget" | "Dock") || n.component == "Tab" && n.props.get("selected") != Some(&true.into());
    if !hidden {
        n.children.iter().for_each(|c| focusable(c, out));
    }
}

#[test]
fn every_case_is_laid_out_whole() {
    let theme = Theme::sample();
    for (id, doc, window) in documents() {
        let stage = Stage::new(&doc, &window, &theme, &mut RoughMeasure);
        assert!(stage.height.is_finite() && stage.height >= 0.0, "{id}");
        let mut stops = BTreeSet::new();
        everywhere(&stage, &window, |s, _| {
            stops.extend(s.stops.iter().map(|s| s.node));
            for (i, p) in s.pieces.iter().enumerate() {
                let r = p.rect;
                // Letters along a spine are laid out lying, then turned: their box is not where they are seen.
                let turned = s.turns.iter().any(|t| t.flow.is_none() && t.tilt < 0.0 && (t.pieces[0]..t.pieces[1]).contains(&i));
                assert!([r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) && r.w >= 0.0 && r.h >= 0.0, "{id}: {p:?}");
                if p.scroller.is_none() && p.when == When::Always && !turned {
                    assert!(r.x >= -0.5 && r.x + r.w <= window.width + 0.5, "{id}: sticks out of the window: {p:?}");
                }
                assert!(
                    r.y + r.h <= stage.height + 8.0 || stage.height < window.height,
                    "{id}: under the page's end ({}): {p:?}",
                    stage.height
                );
                if let Paint::Text { text, style, colour, .. } = &p.paint {
                    assert!(!text.is_empty() && style.size > 0.0 && colour.parts()[3] > 0, "{id}: {p:?}");
                }
            }
            for (i, a) in s.access.iter().enumerate() {
                assert!(a.parent.is_none_or(|p| p < i), "{id}: a parent comes first");
            }
        });
        let mut wanted = BTreeSet::new();
        doc.root.children.iter().for_each(|n| focusable(n, &mut wanted));
        let lost: Vec<_> = wanted.difference(&stops).collect();
        assert!(lost.is_empty(), "{id}: nothing to select for {lost:?}");
    }
}

#[test]
fn sections_do_not_overlap() {
    for (id, doc, window) in documents() {
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        // What is selected never lies over something else that is.
        let s = stage.scene(&View::default(), &mut RoughMeasure);
        for (i, a) in s.stops.iter().enumerate() {
            for b in &s.stops[i + 1..] {
                if a.node == b.node || a.scroller != b.scroller {
                    continue;
                }
                let (x, y) = (a.rect, b.rect);
                let over = x.x + 0.5 < y.x + y.w && y.x + 0.5 < x.x + x.w && x.y + 0.5 < y.y + y.h && y.y + 0.5 < x.y + x.h;
                assert!(!over, "{id}: {} and {} overlap: {x:?} {y:?}", a.node, b.node);
            }
        }
    }
}

#[test]
fn every_stop_on_a_television_can_be_reached() {
    for (id, doc, window) in documents().into_iter().filter(|d| d.2.width > 1900.0) {
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        let view = View::default();
        let s = stage.scene(&view, &mut RoughMeasure);
        let mut seen: BTreeSet<usize> = (!s.stops.is_empty()).then_some(0).into_iter().collect();
        let mut todo: Vec<usize> = seen.iter().copied().collect();
        while let Some(i) = todo.pop() {
            for t in [Towards::Left, Towards::Right, Towards::Up, Towards::Down] {
                if let Some(n) = s.next(i, t, &view).filter(|n| seen.insert(*n)) {
                    todo.push(n);
                }
            }
        }
        let lost: Vec<_> = (0..s.stops.len()).filter(|i| !seen.contains(i)).map(|i| (s.stops[i].node, s.stops[i].part)).collect();
        assert!(lost.is_empty(), "{id}: no way to {lost:?}");
    }
}

#[test]
fn read_from_the_right_it_is_mirrored() {
    for (id, doc, window) in documents() {
        let theme = Theme::sample();
        let turned = Window { right_to_left: true, ..window.clone() };
        let (a, b) = (Stage::new(&doc, &window, &theme, &mut RoughMeasure), Stage::new(&doc, &turned, &theme, &mut RoughMeasure));
        let (a, b) = (a.scene(&View::default(), &mut RoughMeasure), b.scene(&View::default(), &mut RoughMeasure));
        assert_eq!(a.pieces.len(), b.pieces.len(), "{id}");
        // The figures of a clock are read the same way everywhere.
        for (p, q) in a.pieces.iter().zip(&b.pieces).filter(|(p, _)| p.part != "clock") {
            assert!((p.rect.x + p.rect.w + q.rect.x - window.width).abs() < 0.1, "{id}: {p:?} {q:?}");
        }
    }
}

#[test]
fn larger_text_makes_room_for_itself() {
    for (id, doc, window) in documents() {
        let theme = Theme::sample();
        // A television's Home does without some lines then, so that its first row is seen whole.
        if doc.page.kind == "home" && window.width > 1900.0 {
            continue;
        }
        let large = Window { text_scale: 2.0, ..window.clone() };
        let (a, b) = (Stage::new(&doc, &window, &theme, &mut RoughMeasure), Stage::new(&doc, &large, &theme, &mut RoughMeasure));
        assert!(b.height + 0.5 >= a.height, "{id}: {} then {}", a.height, b.height);
    }
}

/// Every row of a scene scrolled some way along.
fn scrolled(s: &Scene<'_>, by: f32) -> View {
    View { rows: s.scrollers.iter().map(|r| (r.node.to_owned(), by.min((r.content - r.rect.w).max(0.0)))).collect(), ..View::default() }
}

#[test]
fn focus_moves_alike_in_rows_read_from_the_right() {
    for (id, doc, window) in documents().into_iter().filter(|d| d.2.width > 1900.0) {
        let theme = Theme::sample();
        let turned = Window { right_to_left: true, ..window.clone() };
        let (a, b) = (Stage::new(&doc, &window, &theme, &mut RoughMeasure), Stage::new(&doc, &turned, &theme, &mut RoughMeasure));
        let (a, b) = (a.scene(&View::default(), &mut RoughMeasure), b.scene(&View::default(), &mut RoughMeasure));
        let (va, vb) = (scrolled(&a, 300.0), scrolled(&b, 300.0));
        let (a, b) = (Stage::new(&doc, &window, &theme, &mut RoughMeasure), Stage::new(&doc, &turned, &theme, &mut RoughMeasure));
        let (a, b) = (a.scene(&va, &mut RoughMeasure), b.scene(&vb, &mut RoughMeasure));
        for i in 0..a.stops.len() {
            for (t, mirrored) in [
                (Towards::Up, Towards::Up),
                (Towards::Down, Towards::Down),
                (Towards::Left, Towards::Right),
                (Towards::Right, Towards::Left),
            ] {
                let (x, y) = (a.next(i, t, &va), b.next(i, mirrored, &vb));
                assert_eq!(x, y, "{id}: from {} {t:?}", a.stops[i].node);
            }
        }
    }
}

#[test]
fn coming_back_to_a_row_goes_where_focus_was() {
    let mut tried = 0;
    for (id, doc, window) in documents().into_iter().filter(|d| d.2.width > 1900.0) {
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        let mut view = View::default();
        let s = stage.scene(&view, &mut RoughMeasure);
        let group = |i: usize| s.stops[i].focus.map_or("", |f| f.group.as_str());
        // A stop with a neighbour to its right in its own row, and a row under it.
        let found = (0..s.stops.len()).find_map(|i| {
            let right = s.next(i, Towards::Right, &view).filter(|j| !group(i).is_empty() && group(*j) == group(i))?;
            let down = s.next(right, Towards::Down, &view).filter(|k| group(*k) != group(i))?;
            Some((right, down))
        });
        let Some((right, down)) = found else { continue };
        view.focused(&s, right);
        view.focused(&s, down);
        assert_eq!(s.next(down, Towards::Up, &view), Some(right), "{id}");
        tried += 1;
    }
    assert!(tried > 0, "no case has two rows");
}

#[test]
fn the_page_scrolls_to_show_what_has_focus() {
    for (id, doc, window) in documents() {
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        let s = stage.scene(&View::default(), &mut RoughMeasure);
        // The buttons beside the page's own title are above the first line, and scroll to the top like it.
        let own = |stop: &&witty_screens::scene::Stop<'_>| stop.node != doc.root.id;
        let Some(first) = s.stops.iter().filter(own).map(|s| s.rect.y).reduce(f32::min) else { continue };
        assert_eq!(s.first_line, first, "{id}");
        for (i, stop) in s.stops.iter().enumerate() {
            let page = s.reveal(i, &View::default(), &window);
            let said = s.access.iter().find(|a| (a.node, a.part) == (stop.node, stop.part)).map_or(stop.rect, |a| a.rect);
            let low = window.height - s.foot;
            if stop.rect.y <= first + 1.0 && stop.rect.bottom().max(said.bottom()) + 12.0 <= low {
                assert_eq!(page, 0.0, "{id}: {}", stop.node);
            } else if stop.rect.h < window.height * 0.7 && page < s.height - window.height {
                assert!(stop.rect.y >= page && stop.rect.y + stop.rect.h <= page + window.height, "{id}: {} at {page}", stop.node);
            }
        }
    }
}

/// A scene drawn far down a long page holds no stops above itself; walking up to the first row it
/// holds still scrolls to show that row, not to the page's top.
#[test]
fn a_scene_far_down_the_page_still_knows_where_the_page_starts() {
    let mut tried = 0;
    for (id, doc, window) in documents() {
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        if stage.height < window.height * 4.0 {
            continue;
        }
        let view = View { page: stage.height - window.height, ..View::default() };
        let s = stage.scene(&view, &mut RoughMeasure);
        let Some((i, stop)) =
            s.stops.iter().enumerate().filter(|(_, s)| s.rect.y > s.rect.h).min_by(|a, b| a.1.rect.y.total_cmp(&b.1.rect.y))
        else {
            continue;
        };
        if stop.rect.y <= s.first_line + 1.0 {
            continue;
        }
        tried += 1;
        let page = s.reveal(i, &view, &window);
        assert!(page > 0.0 && stop.rect.y >= page && stop.rect.y < page + window.height, "{id}: {} at {page}", stop.node);
    }
    assert!(tried > 0, "no case is long enough to test this");
}

fn one(id: &str) -> (Document, Window) {
    documents().into_iter().find(|(i, ..)| i == id).map(|(_, d, w)| (d, w)).expect("the case is there")
}

/// A reader can go heading by heading, and says which card of how many it is on.
/// An app tells a screen reader of only the first of two parts with one name: the other would be silent.
#[test]
fn no_two_parts_share_a_name() {
    let theme = Theme::sample();
    let mut twice = BTreeSet::new();
    for (id, doc, window) in documents() {
        let stage = Stage::new(&doc, &window, &theme, &mut RoughMeasure);
        everywhere(&stage, &window, |s, _| {
            let mut seen = BTreeSet::new();
            for a in s.access.iter().filter(|a| a.part != "control") {
                if !seen.insert((a.node, a.part)) {
                    twice.insert(format!("{id}: {} {:?} ({})", a.node, a.part, a.role));
                }
            }
        });
    }
    assert!(twice.is_empty(), "{} parts are silent: {twice:#?}", twice.len());
}

#[test]
fn rows_have_headings_and_cards_are_items_of_a_list() {
    let (doc, window) = one("home-desktop");
    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    assert!(s.access.iter().filter(|a| a.role == "heading 2").count() >= 2, "row titles are headings");
    let items: Vec<_> = s.access.iter().filter(|a| a.role == "listitem").collect();
    assert!(!items.is_empty());
    for a in items {
        let parent = a.parent.map(|p| s.access[p].role.as_str());
        assert_eq!(parent, Some("list"), "{} is in a list", a.label);
        assert!(a.place.is_some_and(|[at, of]| at >= 1 && at <= of), "{} says where it is", a.label);
    }
    let (doc, window) = one("detail-film-phone");
    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    assert_eq!(s.access.iter().filter(|a| a.role == "heading 1").count(), 1, "the title is the one first-level heading");
}

/// Bold text is heavier and laid out as heavier; more contrast thickens the ring; less motion stills
/// scrolling.
#[test]
fn what_a_person_asks_of_their_system_reaches_the_layout() {
    let (doc, window) = one("home-desktop");
    let scene = |w: &Window| Stage::new(&doc, w, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let weights =
        |s: &Scene| s.pieces.iter().filter_map(|p| if let Paint::Text { style, .. } = &p.paint { Some(style.weight) } else { None }).max();
    let rings = |s: &Scene| {
        s.pieces
            .iter()
            .filter(|p| p.when == When::Focused)
            .filter_map(|p| if let Paint::Box { thick, .. } = p.paint { Some(thick) } else { None })
            .fold(0.0, f32::max)
    };
    let plain = scene(&window);
    let bold = scene(&Window { bold_text: true, ..window.clone() });
    assert!(weights(&bold) > weights(&plain));
    let strong = scene(&Window { high_contrast: true, ..window.clone() });
    assert!(rings(&strong) > rings(&plain));
    assert!(!plain.still && scene(&Window { reduce_motion: true, ..window.clone() }).still);
}

/// A list's own tick box stands for its tracks: mixed while some are ticked, ticked when all are,
/// a stop that runs the list's action, and nothing when no track has a box.
#[test]
fn a_track_list_ticks_all_its_tracks() {
    let (mut doc, window) = one("detail-album");
    let list = track_list(&mut doc.root).expect("the album lists its tracks");
    let id = list.id.clone();
    list.props.insert("tickAll".into(), serde_json::json!({"type": "command", "op": "app.cd.tickall"}));
    list.props.insert("tickAllLabel".into(), "Copy every track".into());
    for (i, t) in list.children.iter_mut().enumerate() {
        t.props.insert("checked".into(), (i == 0).into());
        t.props.insert("toggle".into(), serde_json::json!({"type": "command", "op": "app.cd.toggle", "item": (i + 1).to_string()}));
    }
    let said = |doc: &Document| {
        let s = Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
        let stop = s.stops.iter().find(|t| t.node == id && t.part == "tickAll").and_then(|t| t.action.as_ref().map(|a| a.op.clone()));
        let entry = s.access.iter().find(|a| a.node == id && a.part == "tickAll").map(|a| (a.label.clone(), a.checked, a.mixed));
        (stop, entry)
    };
    let (stop, entry) = said(&doc);
    assert_eq!(stop.as_deref(), Some("app.cd.tickall"), "the box is a stop");
    assert_eq!(entry, Some(("Copy every track".into(), Some(false), true)), "some ticked is mixed");
    let normal = witty_screens::normalise(&doc);
    let e = normal.visible.iter().find(|e| e.id == id).unwrap();
    assert_eq!((e.checked, e.mixed, e.tick.as_str()), (Some(false), true, "Copy every track"));

    let list = track_list(&mut doc.root).unwrap();
    list.children.iter_mut().for_each(|t| _ = t.props.insert("checked".into(), true.into()));
    assert_eq!(said(&doc).1.map(|e| (e.1, e.2)), Some((Some(true), false)), "all ticked is ticked");

    let list = track_list(&mut doc.root).unwrap();
    list.children.iter_mut().for_each(|t| _ = t.props.remove("toggle"));
    assert_eq!(said(&doc), (None, None), "no track has a box, so neither has the list");
}

fn track_list(n: &mut Node) -> Option<&mut Node> {
    if n.component == "TrackList" {
        return Some(n);
    }
    n.children.iter_mut().find_map(track_list)
}

/// A track a module lets someone tick, rename and play: the tick box is a stop of its own that a
/// press lands on before the row, a reader hears it as a ticked or unticked box, the one playing
/// is the current one, and the note is drawn and read after the length.
#[test]
fn a_track_can_be_ticked_renamed_and_marked_playing() {
    let (mut doc, window) = one("detail-album");
    let command = |op: &str, item: &str| serde_json::json!({"type": "command", "op": op, "item": item});
    let list = track_list(&mut doc.root).expect("the album lists its tracks");
    for (i, t) in list.children.iter_mut().enumerate() {
        let n = (i + 1).to_string();
        t.props.insert("checked".into(), (i != 1).into());
        t.props.insert("toggle".into(), command("app.cd.toggle", &n));
        t.props.insert("rename".into(), command("app.cd.rename", &n));
        t.props.insert("tickLabel".into(), format!("Copy track {n}, {}", t.props["title"].as_str().unwrap()).into());
    }
    list.children[0].props.insert("playing".into(), true.into());
    list.children[0].props.insert("note".into(), "Done, checked".into());
    let first = list.children[0].id.clone();
    let normal = witty_screens::normalise(&doc);
    let e = normal.visible.iter().find(|e| e.id == first).unwrap();
    assert!(e.label.ends_with(", Done, checked"), "the note is read last: {}", e.label);
    assert_eq!((e.checked, e.playing), (Some(true), true));
    assert_eq!((e.toggle.as_str(), e.rename.as_str()), ("command app.cd.toggle 1", "command app.cd.rename 1"));
    assert!(e.tick.starts_with("Copy track 1, "));

    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let tick = s.stops.iter().position(|t| t.node == first && t.part == "tick").expect("the tick box is a stop");
    let row = s.stops.iter().position(|t| t.node == first && t.part.is_empty()).expect("the row is a stop");
    assert_eq!(s.stops[tick].action.as_ref().map(|a| a.op.as_str()), Some("app.cd.toggle"));
    assert_eq!(s.renames.iter().find(|r| r.stop == row).map(|r| r.action.op.as_str()), Some("app.cd.rename"));
    let r = s.stops[tick].rect;
    assert_eq!(s.stop_at(r.x + r.w / 2.0, r.y + r.h / 2.0, &View::default()), Some(tick), "a press on the box ticks it");
    let r = s.stops[row].rect;
    assert_eq!(s.stop_at(r.x + r.w / 2.0, r.y + r.h / 2.0, &View::default()), Some(row), "a press on the rest plays it");
    let boxes: Vec<_> = s.access.iter().filter(|a| a.role == "checkbox").collect();
    assert_eq!(boxes.len(), list_len(&doc), "every track has its box");
    assert_eq!(boxes[0].checked, Some(true));
    assert_eq!(boxes[1].checked, Some(false));
    assert!(boxes[0].label.starts_with("Copy track 1, "));
    let item = s.access.iter().find(|a| a.node == first && a.role == "listitem").unwrap();
    assert!(item.selected, "the one playing is the current one");
    assert!(s.pieces.iter().any(|p| p.node == first && matches!(&p.paint, Paint::Text { text, .. } if text == "Done, checked")));
    assert!(s.pieces.iter().any(|p| p.node == first && matches!(&p.paint, Paint::Icon { name, .. } if *name == "play")));
    assert!(
        s.pieces.iter().any(|p| p.node == first && p.part == "tick" && matches!(&p.paint, Paint::Icon { name, .. } if *name == "check"))
    );
}

fn list_len(doc: &Document) -> usize {
    let mut root = doc.root.clone();
    track_list(&mut root).map_or(0, |l| l.children.len())
}

/// A settings page of controls, as a server or a module sends it.
fn settings_page() -> Document {
    let row = |id: &str, title: &str, control: serde_json::Value, order: u32| serde_json::json!({"type": "ListItem", "id": id, "props": {"title": title, "control": control}, "focus": {"order": order}});
    let doc = serde_json::json!({
        "version": witty_screens::VERSION,
        "page": {"id": "remote", "kind": "custom", "title": "Remote access"},
        "root": {"type": "Page", "id": "page", "children": [{"type": "List", "id": "rows", "children": [
            row("on", "Remote access", serde_json::json!({"type": "switch", "name": "remote", "value": false}), 1),
            row("port", "Port", serde_json::json!({"type": "field", "name": "port", "input": "number", "value": 8096, "showIf": {"name": "remote"}}), 2),
            row("secret", "Password", serde_json::json!({"type": "secret", "name": "password", "hasValue": true, "reveal": true}), 3),
            row("daily", "Every day", serde_json::json!({"type": "radio", "name": "when", "option": "daily", "value": true}), 4),
            row("weekly", "Every week", serde_json::json!({"type": "radio", "name": "when", "option": "weekly", "value": false}), 5),
            row("media", "Media", serde_json::json!({"type": "check", "name": "parts", "option": "media", "value": false}), 6),
            row("key", "Key", serde_json::json!({"type": "field", "name": "key", "enabledIf": {"name": "parts"}, "error": "Give a key"}), 7),
            row("folder", "Folder", serde_json::json!({"type": "path", "name": "folder", "pick": "folder", "value": "/srv/media",
                "browse": {"type": "navigate", "to": "/pick/folder?for=folder", "as": "layer"}}), 8),
            row("colour", "Accent", serde_json::json!({"type": "colour", "name": "accent", "value": "#3366ff"}), 9),
            row("rate", "Quality", serde_json::json!({"type": "slider", "name": "rate", "min": 0, "max": 40000, "value": 8000, "unit": "kbps"}), 10),
        ]}]}
    });
    serde_json::from_value(doc).expect("the settings page reads")
}

/// Controls draw alike everywhere: a row whose condition doesn't hold isn't drawn, one that can't
/// be changed is no stop, a secret is never drawn, checks and radios say whether they are chosen,
/// a path's Browse is a stop of its own, and an error is drawn and read.
#[test]
fn controls_follow_their_conditions_and_keep_secrets() {
    let mut doc = settings_page();
    let window = Window::new(1440.0, 900.0);
    let whole = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let said = |node: &str| whole.access.iter().find(|a| a.node == node && a.part == "control").cloned();
    assert!(said("key").is_some_and(|a| a.disabled), "a control that can't be changed is said as dimmed");
    assert!(said("on").is_some_and(|a| !a.disabled));
    let rate = said("rate").and_then(|a| a.range).expect("a slider has a range");
    assert_eq!((rate.min, rate.max, rate.now, rate.text.as_str()), (0.0, 40000.0, 8000.0, "8000 kbps"));
    let secret = said("secret").expect("the password is said");
    assert_eq!((secret.input, secret.secret, secret.reveal), ("password", true, true), "a password is masked, and may be shown");
    assert_eq!(secret.label, "Password, Set", "a stored secret is said as set, never as itself");
    let scene = |doc: &Document| {
        let s = Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
        let stops: Vec<(String, String)> = s.stops.iter().map(|t| (t.node.to_owned(), t.part.to_owned())).collect();
        let access: Vec<(String, String, String, Option<bool>)> =
            s.access.iter().map(|a| (a.node.to_owned(), a.role.clone(), a.label.clone(), a.checked)).collect();
        let texts: Vec<String> =
            s.pieces.iter().filter_map(|p| if let Paint::Text { text, .. } = &p.paint { Some(text.to_string()) } else { None }).collect();
        (stops, access, texts)
    };
    let (stops, access, texts) = scene(&doc);
    let has_stop = |node: &str, part: &str| stops.iter().any(|(n, p)| n == node && p == part);
    assert!(!access.iter().any(|a| a.0 == "port"), "the port waits for remote access");
    assert!(has_stop("on", "") && !has_stop("key", ""), "a control that can't be changed is no stop");
    assert!(has_stop("folder", "browse"), "Browse is a stop of its own");
    assert!(texts.iter().any(|t| t.chars().all(|c| c == '\u{2022}') && !t.is_empty()), "a stored secret shows as dots");
    assert!(texts.iter().any(|t| t == "Give a key"), "the error is drawn");
    assert!(texts.iter().any(|t| t == "8000 kbps"), "the slider says its value");
    let checked = |node: &str, role: &str| access.iter().find(|a| a.0 == node && a.1 == role).map(|a| a.3);
    assert_eq!(checked("daily", "radio"), Some(Some(true)));
    assert_eq!(checked("weekly", "radio"), Some(Some(false)));
    assert_eq!(checked("media", "checkbox"), Some(Some(false)));
    assert!(access.iter().any(|a| a.0 == "key" && a.2.ends_with("Give a key")), "the error is read");

    // Turning remote access on shows the port; ticking a part lets the key be changed.
    let rows = &mut doc.root.children[0].children;
    rows[0].props.insert("control".into(), serde_json::json!({"type": "switch", "name": "remote", "value": true}));
    rows[5].props.insert("control".into(), serde_json::json!({"type": "check", "name": "parts", "option": "media", "value": true}));
    let (stops, access, _) = scene(&doc);
    assert!(access.iter().any(|a| a.0 == "port"));
    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let port = s.access.iter().find(|a| a.node == "port" && a.part == "control").expect("the port is said");
    assert_eq!((port.input, port.secret), ("number", false), "a number field asks for a number pad");
    assert!(stops.iter().any(|(n, p)| n == "key" && p.is_empty()));

    let normal = witty_screens::normalise(&doc);
    let control = |id: &str| normal.visible.iter().find(|e| e.id == id).map(|e| e.control.clone()).unwrap_or_default();
    assert_eq!(control("secret"), "secret set", "the layout never holds a secret");
    assert_eq!(control("weekly"), "radio weekly off");
    assert_eq!(control("rate"), "slider 8000 kbps");
    let sent = witty_screens::form_values(&doc.root.children[0]);
    assert_eq!(sent.get("when"), Some(&serde_json::json!("daily")));
    assert!(!sent.contains_key("password"), "an untouched secret is not sent");
}

/// A guide's preview plays the highlighted channel's stream, muted, in one box; a channel with
/// nothing on shows the slate and plays nothing; moving the highlight never moves the grid.
#[test]
fn a_guide_previews_the_highlighted_channel() {
    let (_, doc, window) = documents().into_iter().find(|(id, ..)| id == "timegrid-guide-tv").expect("the guide case");
    let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
    let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid").unwrap();
    let first = stage.scene(&View::default(), &mut RoughMeasure);
    assert_eq!(first.live.len(), 1, "one stream at a time");
    let live = &first.live[0];
    assert_eq!((live.route, live.muted, live.settle_ms, live.keep), ("/m/madeuptv/watch/c1", true, 800, false));
    // The highlight on the second channel, whose programme now is a gap.
    let gap = grid.children.iter().find(|r| r.id.ends_with(":c2")).unwrap();
    let mut view = View::default();
    view.remembered.insert(grid.id.clone(), gap.children[0].id.clone());
    let second = stage.scene(&view, &mut RoughMeasure);
    assert!(second.live.is_empty(), "nothing plays over the slate");
    assert_eq!(first.height, second.height, "the grid stays put");
}

/// Every look and layout draws the same things in the same places on every kind of device: each slot
/// a stop inside the grid, every text inside its box, and the slot with the highlight filled.
#[test]
fn a_guide_is_whole_in_every_look() {
    let looks =
        ["modern", "classic", "satellite", "teletext", "newspaper", "bigpicture", "outline", "compact", "daytime", "latenight", "custom"];
    let (_, tv, _) = documents().into_iter().find(|(id, ..)| id == "timegrid-guide-tv").expect("the guide case");
    let (_, phone, _) = documents().into_iter().find(|(id, ..)| id == "timegrid-full-phone").expect("the phone's");
    let (_, desktop, _) = documents().into_iter().find(|(id, ..)| id == "timegrid-look-desktop").expect("the desktop's");
    for (doc, window) in [(tv, Window::new(1920.0, 1080.0)), (desktop, Window::new(1280.0, 800.0)), (phone, Window::new(390.0, 844.0))] {
        for name in looks {
            for density in ["compact", "normal", "large"] {
                for text_scale in [1.0, 2.0] {
                    let mut doc = doc.clone();
                    let grid = doc.root.children.iter_mut().find(|n| n.component == "TimeGrid").unwrap();
                    grid.props.insert("look".into(), serde_json::json!({"name": name, "density": density}));
                    let window = Window { text_scale, ..window.clone() };
                    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
                    let slots = |n: &Node| n.children.iter().filter(|c| c.action.is_some()).count();
                    let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid").unwrap();
                    let want: usize = grid.children.iter().map(slots).sum();
                    let stops: Vec<_> = s.stops.iter().filter(|p| p.node.starts_with(&format!("{}:", grid.id))).collect();
                    assert_eq!(stops.len(), want, "{name} {density}");
                    for stop in stops {
                        let on = |p: &&witty_screens::scene::Piece<'_>| p.node == stop.node && p.when == When::Focused;
                        let kinds: Vec<_> = s.pieces.iter().filter(on).map(|p| &p.paint).collect();
                        assert!(kinds.iter().any(|p| matches!(p, Paint::Box { fill, .. } if fill.parts()[3] == 255)), "{name}: not filled");
                        for p in s.pieces.iter().filter(|p| p.node == stop.node && matches!(p.paint, Paint::Text { .. })) {
                            let (a, b) = (p.rect, stop.rect);
                            let inside = a.x >= b.x && a.x + a.w <= b.x + b.w + 0.5 && a.y >= b.y - 0.5 && a.y + a.h <= b.y + b.h + 0.5;
                            assert!(inside, "{name} {density} {text_scale}: {a:?} is outside {b:?}");
                        }
                    }
                }
            }
        }
    }
}

/// A guide with the whole page plays its preview in the frame's corner.
#[test]
fn a_guide_with_the_whole_page_plays_in_the_corner() {
    let (_, doc, window) = documents().into_iter().find(|(id, ..)| id == "timegrid-full-phone").expect("the case");
    let s = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    assert_eq!(s.live.len(), 1);
    assert!(s.live[0].corner && !s.live[0].muted && s.live[0].keep && s.live[0].rect.w == 0.0);
}

/// Gives every slide of every hero a logo with this address.
fn logos(n: &mut Node, url: &str) {
    if n.component == "Hero" {
        for slide in &mut n.children {
            slide.props.insert("logo".into(), serde_json::json!({"url": url, "width": 100, "height": 50, "aspect": "", "kind": "logo"}));
        }
    }
    n.children.iter_mut().for_each(|c| logos(c, url));
}

fn first_slide_title(n: &Node) -> Option<String> {
    if n.component == "Hero" {
        return n.children.first().map(|c| c.props.get("title").and_then(|t| t.as_str()).unwrap_or("").to_owned());
    }
    n.children.iter().find_map(first_slide_title)
}

/// What a hero slide draws in place of its title: the logo's art when the logo has an address, and
/// the title's words when it has none.
#[test]
fn a_hero_falls_back_to_its_title_when_its_logo_has_no_address() {
    let (mut doc, window) = one("home-desktop");
    let title = first_slide_title(&doc.root).expect("the case has a hero");
    let drawn = |doc: &Document| {
        let s = Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
        let said = s.pieces.iter().filter(|p| matches!(&p.paint, Paint::Text { text, .. } if *text == title)).count();
        let art = s.pieces.iter().filter(|p| matches!(&p.paint, Paint::Picture { url, .. } if url.contains("logo-art"))).count();
        (said, art)
    };
    logos(&mut doc.root, "/api/logo-art.png");
    let (with_said, with_art) = drawn(&doc);
    logos(&mut doc.root, "");
    let (without_said, without_art) = drawn(&doc);
    assert!(with_art > 0 && without_art == 0, "a logo with an address is drawn, one without isn't");
    assert_eq!(without_said, with_said + 1, "the title's words take the logo's place");
}

fn part<'n>(n: &'n mut Node, component: &str) -> Option<&'n mut Node> {
    if n.component == component {
        return Some(n);
    }
    n.children.iter_mut().find_map(|c| part(c, component))
}

/// A header that asks for it has a faint wash of its cover's colour behind its words: across the
/// window, never past 16%, the words on it as readable as the theme makes them, in a dark theme
/// and a light one. It moves nothing, and isn't drawn for more contrast, less transparency, a
/// picture behind the words, or no colour.
#[test]
fn a_header_has_its_ambient_wash_and_keeps_its_words_readable() {
    use witty_screens::scene::Colour;
    let (mut doc, window) = documents()
        .into_iter()
        .find_map(|(_, mut d, w)| part(&mut d.root, "DetailHeader").is_some().then_some((d, w)))
        .expect("a golden page has a header");
    let own = Colour::parse("#c8a020").unwrap();
    let washes = |doc: &Document, w: &Window, theme: &Theme| -> (Vec<Colour>, f32) {
        let stage = Stage::new(doc, w, theme, &mut RoughMeasure);
        let s = stage.scene(&View::default(), &mut RoughMeasure);
        let found = s
            .pieces
            .iter()
            .filter_map(|p| match p.paint {
                Paint::Fade { from, to, down: true, .. } if from.0 >> 8 == own.0 >> 8 && to.0 & 255 == 0 && p.rect.w == w.width => {
                    Some(from)
                }
                _ => None,
            })
            .collect();
        (found, stage.height)
    };
    let dark = Theme::sample();
    let plain = washes(&doc, &window, &dark);
    assert!(plain.0.is_empty(), "no wash unless the page asks");
    {
        let h = part(&mut doc.root, "DetailHeader").unwrap();
        h.props.insert("layout".into(), "poster".into());
        h.props.insert("ambient".into(), true.into());
    }
    assert!(washes(&doc, &window, &dark).0.is_empty(), "no wash without a colour");
    let base = washes(&doc, &window, &dark).1;
    part(&mut doc.root, "DetailHeader").unwrap().props.insert("accent".into(), "#c8a020".into());
    for theme in [dark.clone(), Theme::named("light").expect("a light theme"), Theme::named("paper").expect("paper")] {
        let (found, height) = washes(&doc, &window, &theme);
        assert_eq!(found.len(), 1, "one wash");
        assert_eq!(height, base, "the wash moves nothing");
        assert!(found[0].0 & 255 <= 0x29, "never more than 16%");
        let (ground, on) = (theme.colour("bg"), found[0].over(theme.colour("bg")));
        for ink in ["fg", "fg2"] {
            let c = theme.colour(ink);
            assert!(c.contrast(on) >= c.contrast(ground).min(4.5), "{ink} keeps its contrast on the wash");
        }
    }
    assert!(washes(&doc, &Window { high_contrast: true, ..window.clone() }, &dark).0.is_empty(), "none for more contrast");
    assert!(washes(&doc, &Window { reduce_transparency: true, ..window.clone() }, &dark).0.is_empty(), "none for less transparency");
    part(&mut doc.root, "DetailHeader").unwrap().props.insert("layout".into(), "backdrop".into());
    let pictured = part(&mut doc.root, "DetailHeader").unwrap().props.get("images").is_some_and(|i| i.get("backdrop").is_some());
    assert!(!pictured || washes(&doc, &window, &dark).0.is_empty(), "none over a backdrop");
}

/// Any row, card or line of a page may lead somewhere, whatever the golden cases happen to have, and is then drawn in
/// a colour its component has: drawing one that has none stops a debug build.
#[test]
fn everything_can_lead_somewhere() {
    fn lead(n: &mut Node) {
        if n.action.is_none() && !n.children.iter().any(|c| c.component == "Tab") {
            n.action = serde_json::from_value(serde_json::json!({"type": "command", "op": "library.scan", "item": "1"})).unwrap();
        }
        n.children.iter_mut().for_each(lead);
    }
    for (id, mut doc, window) in documents() {
        lead(&mut doc.root);
        let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
        let mut drawn = 0;
        everywhere(&stage, &window, |s, _| drawn += s.pieces.len());
        assert!(drawn > 0, "{id}");
    }
}

/// How a page is looked at: usual, read from the right, with larger letters, and on a narrower screen.
fn seen_as(window: &Window) -> [Window; 4] {
    let far = Window { min_target: 44.0, ..window.clone() };
    [
        Window { right_to_left: true, ..far.clone() },
        Window { text_scale: 1.3, ..far.clone() },
        Window { width: if far.width > 1900.0 { far.width } else { far.width * 0.7 }, ..far.clone() },
        far,
    ]
}

#[test]
fn everything_pressed_has_the_least_size_an_app_asks_for() {
    let mut wrong = BTreeSet::new();
    for (id, doc, window) in documents() {
        let mut parts = std::collections::BTreeMap::new();
        let mut todo = vec![&doc.root];
        while let Some(n) = todo.pop() {
            parts.insert(n.id.as_str(), n.component.as_str());
            todo.extend(&n.children);
        }
        for window in seen_as(&window) {
            let stage = Stage::new(&doc, &window, &Theme::sample(), &mut RoughMeasure);
            let mut look = |s: &Scene, start: bool| {
                for (i, a) in s.stops.iter().enumerate() {
                    let what = parts.get(a.node).copied().unwrap_or(a.node);
                    // In a guide a programme is as wide as it is long.
                    let timed = what == "TimeSlot" && a.rect.h >= 43.9;
                    if a.rect.h < 43.9 || a.rect.w < 43.9 && !timed {
                        wrong.insert(format!("small: {what} {:?} {:.0} x {:.0} ({id})", a.part, a.rect.w, a.rect.h));
                    }
                    for b in &s.stops[i + 1..] {
                        // A part of a row is in the row, which is pressed all around it.
                        if a.node == b.node && (a.part.is_empty() || b.part.is_empty()) {
                            continue;
                        }
                        // A row's cards are where the page has them while it isn't scrolled.
                        let across = |s: &Scene, i: Option<usize>| i.is_none_or(|i| !s.scrollers[i].down && !s.scrollers[i].from_right);
                        if a.scroller != b.scroller && (!start || !across(s, a.scroller) || !across(s, b.scroller)) {
                            continue;
                        }
                        let (x, y) = (a.rect, b.rect);
                        if x.x + 0.5 < y.x + y.w && y.x + 0.5 < x.x + x.w && x.y + 0.5 < y.y + y.h && y.y + 0.5 < x.y + x.h {
                            let other = parts.get(b.node).copied().unwrap_or(b.node);
                            wrong.insert(format!(
                                "over: {what} {:?} and {other} {:?} ({id}, {:.0}) {x:?} {y:?}",
                                a.part, b.part, window.width
                            ));
                        }
                    }
                }
            };
            everywhere(&stage, &window, |s, view| look(s, view.rows.values().all(|at| *at == 0.0)));
            if let Some(dock) = stage.dock(&View::default(), &mut RoughMeasure) {
                look(&dock.scene, true);
            }
        }
    }
    let told: Vec<_> = wrong.iter().take(60).cloned().collect();
    assert!(wrong.is_empty(), "{} are wrong:\n{}", wrong.len(), told.join("\n"));
}

/// A person who is there has a dot on their portrait, in the tone the card style gives the badge's
/// word, and the word isn't written on it.
#[test]
fn a_person_card_shows_presence_as_a_dot() {
    fn first_card(n: &mut Node) -> Option<&mut Node> {
        // A hero's slides are drawn by the hero, not as cards.
        if n.component == "Card" && !n.id.starts_with("hero") {
            return Some(n);
        }
        n.children.iter_mut().find_map(first_card)
    }
    let (mut doc, window) = one("home-desktop");
    let card = first_card(&mut doc.root).expect("home has cards");
    card.props.insert("style".into(), "person".into());
    card.props.insert("badges".into(), serde_json::json!(["Away"]));
    let id = card.id.clone();
    let theme = Theme::sample();
    let s = Stage::new(&doc, &window, &theme, &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let mine = || s.pieces.iter().filter(|p| p.node == id);
    assert!(mine().any(|p| matches!(&p.paint, Paint::Box { fill, .. } if *fill == theme.colour("warn"))), "there is a dot");
    assert!(!mine().any(|p| matches!(&p.paint, Paint::Text { text, .. } if text == "Away")), "the word isn't on the picture");
}

/// A poster with its title painted in: the title isn't written a second time, the label has it, and nothing moves.
#[test]
fn a_titled_poster_has_no_title_under_it() {
    fn poster(n: &mut Node) -> Option<&mut Node> {
        if n.component == "Card" && n.props.text("style") == "poster" && !n.props.text("title").is_empty() {
            return Some(n);
        }
        n.children.iter_mut().find_map(poster)
    }
    let (mut doc, window) = one("home-desktop");
    let theme = Theme::sample();
    let card = poster(&mut doc.root).expect("home has posters");
    let (id, title) = (card.id.clone(), card.props.text("title").to_owned());
    let mut drawn = |titled: bool| {
        poster(&mut doc.root).unwrap().props.insert("titled".into(), titled.into());
        let s = Stage::new(&doc, &window, &theme, &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
        let written = s.pieces.iter().any(|p| p.node == id && matches!(&p.paint, Paint::Text { text, .. } if *text == title));
        let said = s.access.iter().any(|a| a.node == id && a.label.contains(title.as_str()));
        (written, said, s.height)
    };
    let (before, after) = (drawn(false), drawn(true));
    assert_eq!((before.0, before.1), (true, true));
    assert_eq!((after.0, after.1, after.2), (false, true, before.2));
}

#[test]
fn a_spine_has_its_name_up_it_its_console_and_a_star() {
    fn card<'n>(n: &'n mut Node, id: &str) -> Option<&'n mut Node> {
        if n.id == id {
            return Some(n);
        }
        n.children.iter_mut().find_map(|c| card(c, id))
    }
    let (mut doc, window) = one("library-games-as-spines");
    card(&mut doc.root, "all:401").expect("the first game").props.insert("badges".into(), serde_json::json!(["★"]));
    let theme = Theme::sample();
    let s = Stage::new(&doc, &window, &theme, &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure);
    let turned = |words: &str| {
        let at = s.pieces.iter().position(|p| p.node == "all:401" && matches!(&p.paint, Paint::Text { text, .. } if text == words));
        at.is_some_and(|at| s.turns.iter().any(|t| (t.pieces[0]..t.pieces[1]).contains(&at) && (t.tilt + 90.0).abs() < 0.5))
    };
    assert!(turned("Skyward Run"), "the name runs up the spine");
    assert!(turned("Console A"), "and so does the console's, at its foot");
    let mine = || s.pieces.iter().filter(|p| p.node == "all:401");
    assert!(mine().any(|p| matches!(p.paint, Paint::Icon { name: "star", .. })), "a favourite has a star");
    assert!(!mine().any(|p| matches!(&p.paint, Paint::Text { text, .. } if text == "★")), "and no badge besides");
}

/// The panel under a row with `detail` follows focus on a television, and the page stays put.
#[test]
fn a_television_shows_what_has_focus_under_the_row() {
    let (doc, window) = one("wittyplay-online-focus-tv");
    let theme = Theme::sample();
    let stage = Stage::new(&doc, &window, &theme, &mut RoughMeasure);
    let panel = |view: &View| {
        let s = stage.scene(view, &mut RoughMeasure);
        let words: Vec<String> = s
            .pieces
            .iter()
            .filter(|p| p.node == "recent")
            .filter_map(|p| match &p.paint {
                Paint::Text { text, .. } => Some(text.to_string()),
                _ => None,
            })
            .collect();
        let buttons: Vec<String> = s.stops.iter().filter(|t| t.node == "recent").map(|t| t.part.to_owned()).collect();
        (words, buttons)
    };
    let (words, buttons) = panel(&View::default());
    assert!(words.iter().any(|w| w == "Star Tide"), "the first card until focus moves: {words:?}");
    assert!(["play", "online", "options"].iter().all(|b| buttons.iter().any(|x| x == b)), "{buttons:?}");
    let mut view = View::default();
    view.remembered.insert("recent".into(), "recent:7102".into());
    let (words, _) = panel(&view);
    assert!(words.iter().any(|w| w == "Pixel Orchard"), "then the one with focus: {words:?}");
    assert!(!words.iter().any(|w| w == "Star Tide"), "{words:?}");
}

#[test]
fn a_titles_facts_are_beside_its_header_where_there_is_room() {
    let theme = Theme::sample();
    let mut seen = [0, 0];
    for (id, doc, window) in documents().into_iter().filter(|d| d.0.starts_with("detail-film-facts") && !d.0.contains("not-an")) {
        let stage = Stage::new(&doc, &window, &theme, &mut RoughMeasure);
        let at: std::collections::HashMap<_, _> = stage.sections().map(|(id, y, h)| (id, (y, h))).collect();
        let (Some(header), Some(facts)) = (at.get("header"), at.get("facts")) else { continue };
        let beside = facts.0 < header.0 + header.1;
        assert_eq!(beside, window.width >= 1200.0, "{id}: the header at {header:?}, the facts at {facts:?}");
        seen[usize::from(beside)] += 1;
        // Nothing that comes next is over either of them.
        let foot = if beside { (header.0 + header.1).max(facts.0 + facts.1) } else { header.0 + header.1 };
        for (other, (y, h)) in at.iter().filter(|(k, _)| *k != "header" && *k != "facts") {
            assert!(*h <= 0.0 || *y >= foot - 0.5, "{id}: {other} at {y}, before {foot}");
        }
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
}
