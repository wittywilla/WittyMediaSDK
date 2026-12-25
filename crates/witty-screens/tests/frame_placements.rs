// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the app's frame puts its regions when a look or an administrator places them: the server
//! name, the menu, search, You, the clock, the dock, and the bar that lies over a page.

use std::collections::BTreeMap;
use witty_screens::canned::{CannedLibrary, FrameCase};
use witty_screens::scene::{Paint, Rect, RoughMeasure, Theme, Towards, View};
use witty_screens::{Frame, FrameState, Placement, ServerName};

/// One frame laid out, with what the tests ask of it.
struct Laid {
    parts: BTreeMap<String, Rect>,
    /// The nodes that can be selected, with their part, their group and where they are.
    stops: Vec<(String, String, String, Rect)>,
    /// What is painted: the node, where, and what.
    pieces: Vec<(String, Rect, Painted)>,
    insets: [f32; 4],
    edge: Option<Towards>,
    overlays: bool,
    window: Rect,
    /// Where a dock as wide as the window and 72 points high goes.
    dock_wide: Option<Rect>,
    /// Where one 72 points wide and 300 high goes.
    dock_tall: Option<Rect>,
}

#[derive(Debug, PartialEq)]
enum Painted {
    Fade,
    Box(u8),
    Text(String),
    Other,
}

impl Laid {
    fn part(&self, id: &str) -> Rect {
        *self.parts.get(id).unwrap_or_else(|| panic!("no {id} among {:?}", self.parts.keys()))
    }

    fn stop(&self, node: &str) -> Option<&(String, String, String, Rect)> {
        self.stops.iter().find(|s| s.0 == node)
    }

    fn group(&self, node: &str) -> Option<&str> {
        self.stop(node).map(|s| s.2.as_str())
    }

    fn pieces_of<'a>(&'a self, node: &'a str) -> impl Iterator<Item = &'a (String, Rect, Painted)> {
        self.pieces.iter().filter(move |p| p.0 == node)
    }
}

fn libraries() -> Vec<CannedLibrary> {
    [(1, "Movies", "movies"), (2, "Shows", "shows"), (3, "Music", "music"), (4, "Photos", "photos"), (5, "Books", "books")]
        .into_iter()
        .map(|(id, name, kind)| CannedLibrary { id, name: name.into(), kind: kind.into(), count: 10 })
        .collect()
}

fn case(look: &str, form_factor: &str, placed: &[(&str, &str, Option<bool>)]) -> FrameCase {
    let (width, height) = if form_factor == "tv" { (1920.0, 1080.0) } else { (1440.0, 900.0) };
    FrameCase {
        id: "placed".into(),
        look: look.into(),
        form_factor: form_factor.into(),
        width,
        height,
        server: ServerName::plain("Riverside Home"),
        libraries: libraries(),
        placements: placed
            .iter()
            .map(|(id, position, visible)| {
                ((*id).to_owned(), Placement { position: (*position).into(), visible: *visible, style: String::new() })
            })
            .collect(),
        ..FrameCase::default()
    }
}

fn lay(case: &FrameCase, state: &FrameState) -> Laid {
    let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
    let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
    let scene = frame.scene(state, None, &mut RoughMeasure);
    let norm = frame.normalise(&scene, None);
    let stops = scene
        .stops
        .iter()
        .map(|s| {
            let group = norm.entries.iter().find(|e| e.node == s.node && e.part == s.part).map_or("", |e| e.group.as_str());
            (s.node.to_owned(), s.part.to_owned(), group.to_owned(), s.rect)
        })
        .collect();
    let pieces = scene
        .pieces
        .iter()
        .map(|p| {
            let what = match &p.paint {
                Paint::Fade { .. } => Painted::Fade,
                Paint::Box { fill, .. } => Painted::Box(fill.parts()[3]),
                Paint::Text { text, .. } => Painted::Text(text.to_string()),
                _ => Painted::Other,
            };
            (p.node.to_owned(), p.rect, what)
        })
        .collect();
    Laid {
        parts: frame.parts(None).into_iter().map(|(id, r)| (id.to_owned(), r)).collect(),
        stops,
        pieces,
        insets: frame.page(None).insets,
        edge: frame.edge(),
        overlays: frame.overlays(),
        window: Rect { x: 0.0, y: 0.0, w: window.width, h: window.height },
        dock_wide: frame.dock_at(None, window.width, 72.0),
        dock_tall: frame.dock_at(None, 72.0, 300.0),
    }
}

fn plain(case: &FrameCase) -> Laid {
    lay(case, &FrameState { current: "home".into(), ..FrameState::default() })
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x - 0.5
        && inner.y >= outer.y - 0.5
        && inner.x + inner.w <= outer.x + outer.w + 0.5
        && inner.y + inner.h <= outer.y + outer.h + 0.5
}

// LAY-054: the server's name.

#[test]
fn the_server_name_is_at_the_start_of_the_bar_unless_it_is_put_at_the_top_or_the_middle() {
    let bar = plain(&case("lumen", "web", &[]));
    assert!(!bar.parts.contains_key("brand"), "by default it is in the bar, with no row of its own");
    let brand = bar.stop("frame.brand").expect("the name is selectable").3;
    assert!(inside(brand, bar.part("nav")), "{brand:?} is in the bar");
    assert!(brand.x < bar.window.w / 4.0, "at the start: {brand:?}");
    assert_eq!(plain(&case("lumen", "web", &[("brand", "start", None)])).stop("frame.brand").unwrap().3, brand, "start is the look's own");

    let top = plain(&case("lumen", "web", &[("brand", "top", None)]));
    let (row, brand) = (top.part("brand"), top.stop("frame.brand").unwrap().3);
    assert!(inside(brand, row) && brand.x < top.window.w / 4.0, "at the top, on a row of its own: {brand:?} in {row:?}");
    assert!(row.y + row.h <= top.part("nav").y + 0.5, "the row is above the bar");
    assert!(top.insets[0] > bar.insets[0], "the page makes room for the row: {:?} against {:?}", top.insets, bar.insets);

    let middle = plain(&case("lumen", "web", &[("brand", "center", None)]));
    let brand = middle.stop("frame.brand").unwrap().3;
    assert!(middle.parts.contains_key("brand"));
    assert!(((brand.x + brand.w / 2.0) - middle.window.w / 2.0).abs() < 1.0, "in the middle: {brand:?}");

    let hidden = plain(&case("lumen", "web", &[("brand", "", Some(false))]));
    assert!(hidden.stop("frame.brand").is_none() && !hidden.parts.contains_key("brand"), "hidden: nothing is drawn");
    assert!(hidden.pieces_of("frame.brand").next().is_none());
}

// LAY-055: the menu.

#[test]
fn the_menu_is_at_the_start_end_top_or_bottom_for_what_it_is() {
    let side = plain(&case("classic", "web", &[]));
    let nav = side.part("nav");
    assert_eq!((nav.x, nav.y, nav.h), (0.0, 0.0, side.window.h), "a side menu starts at the start edge and runs the height");
    assert_eq!(side.edge, Some(Towards::Left));
    let end = plain(&case("classic", "web", &[("nav", "end", None)]));
    let nav = end.part("nav");
    assert_eq!(nav.x + nav.w, end.window.w, "at the end edge");
    assert_eq!(end.edge, Some(Towards::Right));
    assert!(end.insets[1] > end.insets[3], "the page keeps clear of it, on the right: {:?}", end.insets);
    assert!(side.insets[3] > side.insets[1], "on the left: {:?}", side.insets);

    let top = plain(&case("lumen", "web", &[]));
    assert_eq!((top.part("nav").y, top.edge), (0.0, Some(Towards::Up)), "a top bar is the look's own");
    assert_eq!(plain(&case("lumen", "web", &[("nav", "top", None)])).part("nav"), top.part("nav"));
    let foot = plain(&case("lumen", "web", &[("nav", "bottom", None)]));
    let nav = foot.part("nav");
    assert_eq!((nav.y + nav.h, foot.edge), (foot.window.h, Some(Towards::Down)), "a bar at the bottom");
    assert!(foot.insets[2] > 0.0, "{:?}", foot.insets);

    // The phone's tab bar is at the foot with no one asking.
    let phone = plain(&FrameCase { width: 390.0, height: 844.0, ..case("lumen", "phone", &[]) });
    assert_eq!(phone.edge, Some(Towards::Down));
    // The menu is locked: asking to hide it hides nothing.
    let asked = plain(&case("lumen", "web", &[("nav", "", Some(false))]));
    assert!(asked.parts.contains_key("nav") && asked.stop("home").is_some());
}

// LAY-056: search.

#[test]
fn search_is_in_the_menu_at_the_top_floating_or_hidden() {
    let by_default = plain(&case("lumen", "web", &[]));
    assert_eq!(by_default.group("search"), Some("nav"), "by default it is an entry of the menu");
    assert!(!by_default.parts.contains_key("search"));

    let top = plain(&case("lumen", "web", &[("search", "top", None)]));
    let at = top.stop("search").expect("it is still there").3;
    assert_ne!(top.group("search"), Some("nav"), "no longer one of the menu's entries");
    assert!(inside(at, top.part("nav")) && at.x > top.window.w / 2.0, "at the end of the bar: {at:?}");

    let floating = plain(&case("lumen", "web", &[("search", "floating", None)]));
    let button = floating.part("search");
    assert!(button.x > floating.window.w / 2.0 && button.y > floating.window.h / 2.0, "a round button at the foot, at the end: {button:?}");
    assert!(floating.stop("search").is_some_and(|s| inside(s.3, button)));
    assert_ne!(floating.group("search"), Some("nav"));

    let hidden = plain(&case("lumen", "web", &[("search", "", Some(false))]));
    assert!(hidden.stop("search").is_none(), "switched off: no way to it");
    assert!(!hidden.parts.contains_key("search") && hidden.pieces_of("search").next().is_none());
    assert!(hidden.stop("home").is_some() && hidden.stop("you").is_some(), "the rest of the menu is still there");

    // A side menu with search at the top has a bar over the page for it.
    let side = plain(&case("classic", "web", &[]));
    let over = plain(&case("classic", "web", &[("search", "top", None)]));
    assert!(!side.parts.contains_key("brand") && over.parts.contains_key("brand"), "a strip for what moved to the top");
    assert!(over.insets[0] > side.insets[0], "the page makes room: {:?}", over.insets);
    assert!(over.stop("search").is_some_and(|s| inside(s.3, over.part("brand"))));
}

// LAY-057: You.

#[test]
fn you_is_in_the_menu_or_at_the_top() {
    let in_menu = plain(&case("lumen", "web", &[]));
    assert_eq!(in_menu.group("you"), Some("nav"));
    let top = plain(&case("lumen", "web", &[("profile", "top", None)]));
    let at = top.stop("you").expect("You is always there").3;
    assert_ne!(top.group("you"), Some("nav"));
    assert!(inside(at, top.part("nav")) && at.x > top.window.w / 2.0, "at the end of the bar: {at:?}");

    let side = plain(&case("classic", "web", &[]));
    let over = plain(&case("classic", "web", &[("profile", "top", None)]));
    assert!(!side.parts.contains_key("brand") && over.parts.contains_key("brand"));
    assert!(over.stop("you").is_some_and(|s| inside(s.3, over.part("brand")) && s.3.x > over.window.w / 2.0));
    assert!(over.insets[0] > side.insets[0]);
    assert!(over.stop("settings").is_some(), "the rest stays in the menu");
}

// LAY-058: the clock.

fn with_clock(case: &FrameCase) -> Laid {
    lay(case, &FrameState { current: "home".into(), clock: "12:30 PM".into(), ..FrameState::default() })
}

fn clock(laid: &Laid) -> Option<Rect> {
    laid.pieces_of("frame.clock").find(|p| p.2 == Painted::Text("12:30 PM".into())).map(|p| p.1)
}

#[test]
fn the_clock_is_at_the_top_in_the_dock_or_hidden() {
    let top = with_clock(&case("lumen", "tv", &[]));
    let at = clock(&top).expect("a television shows the time at the top");
    assert!(inside(at, top.part("nav")), "in the bar at the top: {at:?} in {:?}", top.part("nav"));
    let named = with_clock(&case("lumen", "tv", &[("clock", "top", None)]));
    assert_eq!(clock(&named), Some(at), "top is the look's own");

    let dock = with_clock(&case("lumen", "tv", &[("clock", "dock", None)]));
    let at = clock(&dock).expect("in the dock");
    assert!(inside(at, dock.part("legend")), "at the foot, with the key legend: {at:?} in {:?}", dock.part("legend"));
    assert!(at.y > dock.window.h / 2.0 && !inside(at, dock.part("nav")));

    let hidden = with_clock(&case("lumen", "tv", &[("clock", "", Some(false))]));
    assert_eq!(clock(&hidden), None, "the Calm preset's: no clock");
    assert!(hidden.stop("home").is_some());

    // A clock is a television's and a headset's: a window on a computer has the system's own.
    assert_eq!(clock(&with_clock(&case("lumen", "web", &[]))), None);
    assert_eq!(clock(&with_clock(&case("lumen", "web", &[("clock", "dock", None)]))), None);
}

// LAY-059: the dock.

#[test]
fn the_dock_is_at_the_bottom_the_top_or_the_side_or_hidden() {
    let wide = |l: &Laid| l.dock_wide;
    let tall = |l: &Laid| l.dock_tall;

    let foot = plain(&case("lumen", "web", &[]));
    let at = wide(&foot).expect("the dock shows by default");
    assert_eq!((at.x, at.w, at.h), (0.0, foot.window.w, 72.0));
    assert!(at.y + at.h <= foot.window.h && at.y + at.h > foot.window.h - 100.0, "at the foot of the screen: {at:?}");
    assert_eq!(wide(&plain(&case("lumen", "web", &[("dock", "bottom", None)]))), Some(at), "bottom is the look's own");

    let top = plain(&case("lumen", "web", &[("dock", "top", None)]));
    let at = wide(&top).expect("at the top");
    assert_eq!((at.x, at.w), (0.0, top.window.w));
    assert_eq!(at.y, top.insets[0], "right under the bar: {at:?} with the page's top at {}", top.insets[0]);
    assert!(at.y < top.window.h / 4.0 && at.y > 0.0);

    let side = plain(&case("lumen", "web", &[("dock", "side", None)]));
    let at = tall(&side).expect("at the side");
    assert_eq!(at.w, 72.0);
    assert!(at.x > side.window.w - 200.0 && at.x + at.w <= side.window.w, "a column at the end edge: {at:?}");
    assert!(at.y >= side.insets[0] && at.y + at.h <= side.window.h, "between the bars: {at:?}");

    let hidden = plain(&case("lumen", "web", &[("dock", "", Some(false))]));
    assert_eq!(wide(&hidden), None, "hidden: no place for it");
    assert_eq!(tall(&hidden), None);
    let tv = plain(&case("lumen", "tv", &[("dock", "", Some(false))]));
    assert_eq!(wide(&tv), None, "on a television too");
}

// LAY-077: the bar that lies over the page.

fn nav_surface(laid: &Laid) -> (usize, Vec<u8>) {
    let fades = laid.pieces_of("frame.nav").filter(|p| p.2 == Painted::Fade && inside(p.1, laid.part("nav"))).count();
    let fills = laid
        .pieces_of("frame.nav")
        .filter(|p| p.1 == laid.part("nav"))
        .filter_map(|p| if let Painted::Box(a) = p.2 { Some(a) } else { None })
        .filter(|a| *a > 0);
    (fades, fills.collect())
}

#[test]
fn an_overlay_bar_is_see_through_until_the_page_scrolls() {
    let on = |scrolled: bool, look: &str| {
        let c = case(look, "web", &[]);
        lay(&c, &FrameState { current: "home".into(), scrolled, ..FrameState::default() })
    };
    let (before, after) = (on(false, "stage"), on(true, "stage"));
    assert!(before.overlays && after.overlays, "the bar lies over the page");
    assert_eq!(before.insets, after.insets, "scrolling changes nothing about where things are");

    let (fades, fills) = nav_surface(&before);
    assert_eq!((fades, fills.len()), (1, 0), "before: a fade from the scrim, nothing solid");
    let (fades, fills) = nav_surface(&after);
    assert_eq!(fades, 0, "after: the fade is gone");
    assert!(!fills.is_empty(), "after: its own surface, solid: {fills:?}");

    // Every other look keeps its surface whether the page is scrolled or not.
    let plain_look = on(false, "lumen");
    assert!(!plain_look.overlays);
    for scrolled in [false, true] {
        let (fades, fills) = nav_surface(&on(scrolled, "lumen"));
        assert_eq!(fades, 0, "scrolled {scrolled}");
        assert!(!fills.is_empty(), "scrolled {scrolled}");
    }
}

#[test]
fn a_menu_that_scrolls_leaves_room_for_the_ring_of_its_first_row() {
    let mut scrolled = Vec::new();
    for look in witty_screens::catalogue::catalogue().experiences.iter().map(|e| e.id.as_str()) {
        for form_factor in ["web", "tv"] {
            let mut c = case(look, form_factor, &[]);
            c.height = 420.0;
            c.libraries = (0..20).map(|id| CannedLibrary { id, name: format!("Library {id}"), kind: "movies".into(), count: 1 }).collect();
            let (menu, shell, window, theme) = (c.menu(), c.shell(), c.window(), Theme::sample());
            let frame = Frame::new(&menu, &shell, &window, &theme, &c.server, &mut RoughMeasure);
            let scene = frame.scene(&FrameState { current: "home".into(), ..FrameState::default() }, None, &mut RoughMeasure);
            let Some((i, nav)) = scene.scrollers.iter().enumerate().find(|(_, s)| s.node == "frame.nav" && s.down) else { continue };
            let first = scene.stops.iter().filter(|s| s.scroller == Some(i)).map(|s| s.rect.y).fold(f32::MAX, f32::min);
            assert!(first - nav.rect.y >= 8.0, "{look} on {form_factor}: a row at {first} in {:?}", nav.rect);
            scrolled.push((look, form_factor));
        }
    }
    assert!(!scrolled.is_empty(), "no menu scrolled, so nothing was tried");
}

#[test]
fn the_frame_says_its_own_words_in_the_menus_language() {
    let c = case("lumen", "tv", &[]);
    let (mut menu, shell, window, theme) = (c.menu(), c.shell(), c.window(), Theme::sample());
    menu.language = "de".into();
    let frame = Frame::new(&menu, &shell, &window, &theme, &c.server, &mut RoughMeasure);
    let scene = frame.scene(&FrameState { current: "home".into(), ..FrameState::default() }, None, &mut RoughMeasure);
    let said: Vec<String> =
        scene.pieces.iter().filter_map(|p| if let Paint::Text { text, .. } = &p.paint { Some(text.to_string()) } else { None }).collect();
    assert!(said.iter().any(|t| t == "Mehr") && !said.iter().any(|t| t == "More"), "{said:?}");
    assert!(!said.iter().any(|t| t.contains("Back") || t.contains("Select")), "the key legend too: {said:?}");
}

#[test]
fn a_long_list_under_more_stands_in_columns_a_remote_walks_down() {
    let mut stood = 0;
    let mut wrong = Vec::new();
    for look in witty_screens::catalogue::catalogue().experiences.iter().map(|e| e.id.as_str()) {
        for right_to_left in [false, true] {
            let c = case(look, "tv", &[]);
            let (mut menu, shell, mut window, theme) = (c.menu(), c.shell(), c.window(), Theme::sample());
            let like = menu.items.iter().find(|e| e.placement == "more").or(menu.items.last()).cloned().unwrap();
            menu.items.extend((0..26).map(|n| witty_screens::MenuEntry {
                id: format!("more-{n}"),
                label: format!("Library {n}"),
                placement: "more".into(),
                group: if n < 14 { "Libraries" } else { "Modules" }.into(),
                ..like.clone()
            }));
            window.right_to_left = right_to_left;
            let frame = Frame::new(&menu, &shell, &window, &theme, &c.server, &mut RoughMeasure);
            let state = FrameState { current: "home".into(), more: true, ..FrameState::default() };
            let scene = frame.scene(&state, None, &mut RoughMeasure);
            let rows: Vec<usize> =
                (0..scene.stops.len()).filter(|i| scene.stops[*i].focus.is_some_and(|f| f.group == "frame.nav.more")).collect();
            if rows.len() < 20 {
                continue;
            }
            stood += 1;
            // A look with very large rows may still have to scroll; the others show all of it at once.
            let scrolls = scene.scrollers.iter().any(|s| s.node == "frame.nav.more");
            if scrolls && look != "bigpicture" {
                wrong.push(format!("{look}: it scrolls"));
            }
            let at = |i: usize| scene.stops[i].rect;
            for &i in &rows {
                let r = at(i);
                if r.x < 0.0 || r.x + r.w > window.width || !scrolls && (r.y < 0.0 || r.y + r.h > window.height) {
                    wrong.push(format!("{look}: {r:?} is outside the screen"));
                }
                let down = scene.next(i, Towards::Down, &View::default());
                let below = rows.iter().copied().filter(|n| at(*n).x == r.x && at(*n).y > r.y).min_by(|a, b| at(*a).y.total_cmp(&at(*b).y));
                if below.is_some() && down != below {
                    wrong.push(format!("{look}: down leaves the column at {r:?}"));
                }
            }
            let mut columns: Vec<i64> = rows.iter().map(|i| at(*i).x as i64).collect();
            columns.dedup();
            if columns.len() < 2 || !columns.windows(2).all(|w| (w[0] < w[1]) != right_to_left) {
                wrong.push(format!("{look}: columns at {columns:?}"));
            }
            if scene.next(rows[0], if right_to_left { Towards::Left } else { Towards::Right }, &View::default()).is_none() {
                wrong.push(format!("{look}: nothing beside the first row"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(stood > 0, "no look put its libraries under More");
}

/// The windows the frame is drawn in: what the apps, browsers and televisions have.
const WINDOWS: [(&str, f32, f32); 17] = [
    ("phone", 320.0, 640.0),
    ("phone", 375.0, 667.0),
    ("phone", 430.0, 932.0),
    ("phone", 844.0, 390.0),
    ("tablet", 768.0, 1024.0),
    ("tablet", 1180.0, 820.0),
    ("web", 390.0, 844.0),
    ("web", 700.0, 800.0),
    ("web", 1024.0, 768.0),
    ("web", 1440.0, 900.0),
    ("desktop", 800.0, 600.0),
    ("desktop", 1280.0, 800.0),
    ("tv", 960.0, 540.0),
    ("tv", 1280.0, 720.0),
    ("tv", 1440.0, 900.0),
    ("tv", 1920.0, 1080.0),
    ("tv", 2304.0, 1296.0),
];

#[test]
fn home_and_search_never_go_under_more() {
    let mut wrong = Vec::new();
    for look in witty_screens::catalogue::catalogue().experiences.iter().map(|e| e.id.as_str()) {
        for (form_factor, width, height) in WINDOWS {
            for text_scale in [1.0, 1.5, 2.0] {
                for (name, language) in [("Home", "en"), ("The Riverside Family Media Server", "de")] {
                    let mut c = case(look, form_factor, &[]);
                    (c.width, c.height, c.text_scale, c.server) = (width, height, text_scale, ServerName::plain(name));
                    let (mut menu, shell, window, theme) = (c.menu(), c.shell(), c.window(), Theme::sample());
                    menu.language = language.into();
                    let frame = Frame::new(&menu, &shell, &window, &theme, &c.server, &mut RoughMeasure);
                    let scene = frame.scene(&FrameState { current: "home".into(), ..FrameState::default() }, None, &mut RoughMeasure);
                    for node in ["home", "search"] {
                        if menu.items.iter().any(|e| e.id == node) && !scene.stops.iter().any(|s| s.node == node) {
                            wrong.push(format!("{look} {form_factor} {width}x{height} text {text_scale} \"{name}\": no {node}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} times:\n{}", wrong.len(), wrong.join("\n"));
}

/// In a television's side menu what is under More is one press away: in a list beside the menu, whole and on the screen.
#[test]
fn a_televisions_side_menu_opens_more_beside_itself() {
    let c = case("rail", "tv", &[]);
    let (mut menu, shell, window, theme) = (c.menu(), c.shell(), c.window(), Theme::sample());
    let like = menu.items.last().cloned().unwrap();
    menu.items.extend(["Calendar", "Statistics"].map(|label| witty_screens::MenuEntry {
        id: label.to_lowercase(),
        label: label.into(),
        placement: "more".into(),
        ..like.clone()
    }));
    let frame = Frame::new(&menu, &shell, &window, &theme, &c.server, &mut RoughMeasure);
    for open in [false, true] {
        let find = |more: bool, node: &str| {
            let scene = frame.scene(&FrameState { open, more, ..FrameState::default() }, None, &mut RoughMeasure);
            scene.stops.iter().find(|s| s.node == node).map(|s| s.rect)
        };
        let more = find(false, "frame.more").expect("a More button");
        for id in ["calendar", "statistics"] {
            assert!(find(false, id).is_none(), "{id} is in the menu itself");
            let r = find(true, id).unwrap_or_else(|| panic!("{id} isn't under More"));
            assert!(r.x >= more.x + more.w - 0.5, "{id} at {r:?} is over the menu, whose More is at {more:?}");
            assert!(inside(r, Rect::new(0.0, 0.0, window.width, window.height)), "{id} is off the screen: {r:?}");
        }
    }
}
