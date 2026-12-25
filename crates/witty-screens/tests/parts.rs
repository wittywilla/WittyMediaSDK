// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the golden cases don't pin down: updates, the look a profile gets, which page is shown,
//! and what is refused.

use std::collections::BTreeMap;
use witty_screens::PropsExt;
use witty_screens::canned::Case;
use witty_screens::catalogue::stock_page;
use witty_screens::{
    Document, ExperiencePolicy, Item, Layout, MenuLibrary, ModuleSet, ModuleUi, Navigation, Node, Page, Patch, PatchOp, Personal,
    RenderContext, RequiredPolicy, Requirement, apply, diff, profile_for, render, render_navigation, select_page, top_shelf,
    validate_density, validate_module, validate_navigation, validate_page, validate_personal,
};

fn documents() -> Vec<(String, Document)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases");
    let mut paths: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let one = |p: &std::path::PathBuf| {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
        let modules = case.input.modules();
        Some((case.id, render(&case.input.page, &case.input.context(&modules)).ok()?))
    };
    paths.iter().filter_map(one).collect()
}

fn node(id: &str, children: Vec<Node>) -> Node {
    Node { id: id.into(), component: "Stack".into(), children, ..Node::default() }
}

fn document(root: Node) -> Document {
    Document { root, ..Document::default() }
}

#[test]
fn patches_turn_any_document_into_any_other() {
    let all = documents();
    // Every document with the ones after it, which are most like it, and with one far away.
    for (i, (name, a)) in all.iter().enumerate() {
        for j in [i + 1, i + 2, i + 5, i + 61].map(|j| j % all.len()) {
            let (other, b) = &all[j];
            let made = apply(a, &diff(a, b)).unwrap_or_else(|e| panic!("{name} to {other}: {e}"));
            assert!(diff(&made, b).is_empty(), "{name} to {other}");
            assert_eq!(made.root, b.root, "{name} to {other}");
        }
    }
}

#[test]
fn a_node_can_move_to_another_parent() {
    let x = || node("x", vec![]);
    let trees = [
        node("r", vec![node("a", vec![]), node("b", vec![x()])]),
        node("r", vec![node("a", vec![x()]), node("b", vec![])]),
        node("r", vec![node("new", vec![node("b", vec![x()])]), node("a", vec![])]),
        node("r", vec![x(), node("b", vec![node("a", vec![])])]),
    ];
    for a in &trees {
        for b in &trees {
            let (a, b) = (document(a.clone()), document(b.clone()));
            assert_eq!(apply(&a, &diff(&a, &b)).unwrap().root, b.root);
        }
    }
}

#[test]
fn a_patch_that_does_not_fit_is_refused() {
    let d = document(node("r", vec![node("a", vec![])]));
    let add = |path: &str| Patch { op: PatchOp::Add, path: path.into(), node: Some(node("n", vec![]).into()), ..Patch::default() };
    for p in [
        add("#r/children/9"),
        add("#nobody/children/0"),
        add("#r/children/x"),
        add("r"),
        Patch { op: PatchOp::Remove, path: "#nobody".into(), ..Patch::default() },
        Patch { op: PatchOp::Move, path: "#a/children/0".into(), from: "#a".into(), ..Patch::default() },
        Patch { path: "/nothing".into(), value: Some(1.into()), ..Patch::default() },
    ] {
        let e = apply(&d, &[add("#r/children/0"), p.clone()]).expect_err(&p.path);
        assert_eq!((e.index, &e.path), (1, &p.path));
    }
}

#[test]
fn the_most_specific_requirement_wins_part_by_part() {
    let of = |experience: &str, theme: &str| Requirement { experience: experience.into(), theme: theme.into(), ..Requirement::default() };
    let p = RequiredPolicy {
        everyone: Some(of("rail", "plain")),
        kids: Some(of("paper", "")),
        profiles: BTreeMap::from([("7".to_owned(), of("", "night"))]),
    };
    let said = |profile: &str, kids: bool| {
        let (look, theme) = p.resolve(profile, kids);
        [look, theme].map(|r| r.map(|r| (r.value, r.scope)).unwrap())
    };
    let s = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(said("1", false), [s("rail", "everyone"), s("plain", "everyone")]);
    assert_eq!(said("1", true), [s("paper", "kids"), s("plain", "everyone")]);
    assert_eq!(said("7", true), [s("paper", "kids"), s("night", "profile")]);
}

#[test]
fn a_look_that_is_not_allowed_is_passed_over() {
    let p = ExperiencePolicy {
        allowed: vec!["paper".into(), "rail".into()],
        default: BTreeMap::from([("tv".to_owned(), "rail".to_owned())]),
        ..ExperiencePolicy::default()
    };
    assert_eq!(p.choose("", "paper", "tv"), "paper");
    assert_eq!(p.choose("", "retro", "tv"), "rail", "the server's for the form factor");
    assert_eq!(p.choose("retro", "paper", "tv"), "retro", "what is required needs no leave");
    assert_eq!(p.choose("gone", "gone", "phone"), "paper", "the first that is allowed");
    assert_eq!(p.options("1", false).len(), 2);
    let wrong = ExperiencePolicy { allowed: vec!["papper".into()], ..ExperiencePolicy::default() };
    assert!(wrong.validate()[0].fix.contains("paper"));
}

#[test]
fn the_closest_page_is_shown() {
    let page = |id: &str, matches: serde_json::Value| -> Page {
        serde_json::from_value(serde_json::json!({"id": id, "kind": "detail", "title": "x", "match": matches, "sections": []})).unwrap()
    };
    let pages = [
        page("all", serde_json::json!({})),
        page("films", serde_json::json!({"libraryKind": "movies"})),
        page("people", serde_json::json!({"mediaKind": "person"})),
        page("one", serde_json::json!({"library": 3})),
    ];
    let pick = |library, kind, media| select_page(&pages, "detail", library, kind, media).map(|p| p.id.as_str());
    assert_eq!(pick(1, "shows", "show"), Some("all"));
    assert_eq!(pick(1, "movies", "movie"), Some("films"));
    assert_eq!(pick(1, "movies", "person"), Some("people"));
    assert_eq!(pick(3, "movies", "person"), Some("one"));
    assert!(select_page(&pages, "home", 1, "", "").is_none());
    assert!(stock_page("home").is_some());
}

#[test]
fn the_top_shelf_leaves_out_what_leads_nowhere() {
    let item = |id: &str, route: &str, kind: &str| Item {
        id: id.into(),
        title: id.into(),
        route: route.into(),
        kind: kind.into(),
        ..Item::default()
    };
    let rows = [
        ("Next up".to_owned(), vec![item("a", "/item/a", "episode"), item("b", "", "movie")]),
        ("Nothing".to_owned(), vec![item("c", "https://example.com", "movie")]),
    ];
    let t = top_shelf(&rows, &Layout::default(), 60);
    assert_eq!(t.sections.len(), 1);
    assert_eq!((t.sections[0].items.len(), t.sections[0].items[0].shape.as_str()), (1, "wide"));
}

#[test]
fn what_a_profile_or_administrator_sends_is_checked() {
    let personal = |v: serde_json::Value| validate_personal(&serde_json::from_value::<Personal>(v).unwrap()).len();
    assert_eq!(personal(serde_json::json!({"order": ["hero", "jump"], "cardSize": {"jump": "l"}})), 0);
    assert_eq!(personal(serde_json::json!({"order": ["<script>"], "density": "tiny", "cardSize": {"jump": "xxl"}})), 3);
    let nav: Navigation = serde_json::from_value(serde_json::json!({"items": [
        {"id": "home", "type": "page", "page": "home"}, {"id": "gone", "type": "page", "page": "gone"}]}))
    .unwrap();
    let found = validate_navigation(&nav, &|p| p == "home");
    assert!(found.iter().any(|i| i.path.starts_with("/items/1")) && found.iter().all(|i| !i.path.starts_with("/items/0")), "{found:?}");
}

#[test]
fn a_page_is_spaced_by_its_own_choice_then_the_profiles_then_its_own() {
    let page: Page =
        serde_json::from_value(serde_json::json!({"id": "tonight", "kind": "custom", "title": "Tonight", "sections": []})).unwrap();
    let spacing = |density: &str, own: &str| {
        let personal = (!own.is_empty()).then(|| Personal { density: own.into(), ..Personal::default() });
        let ctx = RenderContext { density: density.into(), personal, can_personalise: true, ..RenderContext::default() };
        render(&page, &ctx).unwrap().root.props.get("density").and_then(|d| d.as_str().map(str::to_owned)).unwrap_or_default()
    };
    assert_eq!(spacing("", ""), "");
    assert_eq!(spacing("spacious", ""), "spacious");
    assert_eq!(spacing("spacious", "compact"), "compact");
    assert_eq!(spacing("tiny", ""), "");
    assert!(validate_density("compact").is_empty() && validate_density("").is_empty());
    assert_eq!(validate_density("tiny").len(), 1);
}

fn menu(form_factor: &str, personal: serde_json::Value, many: usize) -> witty_screens::Menu {
    let items: Vec<_> = (0..many).map(|i| serde_json::json!({"id": format!("r{i}"), "type": "route", "route": format!("/r{i}")})).collect();
    let mut nav = serde_json::json!({"items": [{"id": "home", "type": "page", "page": "home"}, {"id": "libraries", "type": "libraries",
        "placement": {"tv": "hidden"}}]});
    nav["items"].as_array_mut().unwrap().extend(items);
    let nav: Navigation = serde_json::from_value(nav).unwrap();
    let home: Page = serde_json::from_value(serde_json::json!({"id": "home", "kind": "home", "title": "Home", "sections": []})).unwrap();
    let libraries = [
        MenuLibrary { id: 1, name: "Movies".into(), kind: "movies".into(), count: 0 },
        MenuLibrary { id: 2, name: "Songs".into(), kind: "music".into(), count: 0 },
    ];
    let ctx = RenderContext {
        profile: profile_for(form_factor, ""),
        personal: Some(serde_json::from_value(personal).unwrap()),
        can_personalise: true,
        ..RenderContext::default()
    };
    render_navigation(&nav, &|id| (id == "home").then_some(&home), &libraries, &ctx)
}

#[test]
fn a_television_adds_the_libraries_a_profile_chose_to_its_top_menu() {
    let ids = |m: &witty_screens::Menu| m.items.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    let m = menu("tv", serde_json::json!({"top": ["2", "9", "1", "2"]}), 0);
    // After the menu's own, in the profile's order, once each; 9 is not a library it can see.
    assert_eq!(ids(&m), ["home", "settings", "lib-2", "lib-1"]);
    assert!(m.items.iter().filter(|e| e.id.starts_with("lib-")).all(|e| e.placement == "primary"));
    assert!(m.personal.unwrap().allow.contains(&"top".to_owned()));
    // Another device has no top menu to add to.
    let m = menu("desktop", serde_json::json!({"top": ["2"]}), 0);
    assert!(!ids(&m).contains(&"lib-2".to_owned()) || m.items.iter().filter(|e| e.id == "lib-2").count() == 1);
    assert!(!m.personal.unwrap().allow.contains(&"top".to_owned()));
}

#[test]
fn a_profile_can_group_a_menu_and_choose_what_happens_past_what_fits() {
    let past = |m: &witty_screens::Menu, placement: &str| m.items.iter().filter(|e| e.placement == placement).count();
    let m = menu("phone", serde_json::json!({}), 8);
    assert_eq!((m.overflow.as_str(), past(&m, "primary") > 0, past(&m, "more") > 0), ("more", true, true));
    assert!(m.items.iter().all(|e| e.group.is_empty()));
    let m = menu("phone", serde_json::json!({"overflow": "scroll"}), 8);
    assert_eq!((m.overflow.as_str(), past(&m, "primary") >= 8), ("scroll", true));
    assert_eq!(m.items.iter().filter(|e| e.placement == "more").count(), 2, "only what the menu itself puts under More");
    let m = menu("desktop", serde_json::json!({"grouped": true}), 1);
    let groups: Vec<_> = m.items.iter().map(|e| (e.id.as_str(), e.group.as_str())).collect();
    assert_eq!(groups, [("home", "Pages"), ("r0", "Pages"), ("lib-1", "Movies"), ("lib-2", "Music"), ("settings", "Settings")]);
    let bad = |v: serde_json::Value| validate_personal(&serde_json::from_value::<Personal>(v).unwrap()).len();
    assert_eq!(bad(serde_json::json!({"top": ["1", "2"], "overflow": "scroll", "grouped": true})), 0);
    assert_eq!(bad(serde_json::json!({"view": {"games": "cases", "more": "carts", "last": "spines"}})), 0);
    assert_eq!(bad(serde_json::json!({"view": {"games": "shelves"}})), 1);
    assert_eq!(bad(serde_json::json!({"top": ["<b>"], "overflow": "wrap"})), 2);
    assert_eq!(bad(serde_json::json!({"top": (0..100).map(|i| i.to_string()).collect::<Vec<_>>()})), 1);
}

/// Every `"icon"` text in a piece of JSON, except in theme tokens, where `icon` names a colour.
fn icon_names(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, v) in m {
                match (k.as_str(), v) {
                    ("tokens", _) => {}
                    ("icon", serde_json::Value::String(s)) if !s.is_empty() => out.push(s.clone()),
                    _ => icon_names(v, out),
                }
            }
        }
        serde_json::Value::Array(l) => l.iter().for_each(|v| icon_names(v, out)),
        _ => {}
    }
}

#[test]
fn every_icon_in_use_has_a_shape_every_app_can_draw() {
    use witty_screens::catalogue::{catalogue, icon};
    let mut used = Vec::new();
    icon_names(&serde_json::to_value(catalogue()).unwrap(), &mut used);
    for (_, doc) in documents() {
        icon_names(&serde_json::to_value(&doc).unwrap(), &mut used);
    }
    for kind in
        ["movies", "shows", "anime", "music", "radio", "videos", "audiobooks", "podcasts", "books", "photos", "games", "discs", "other"]
    {
        used.push(witty_screens::library_icon(kind).to_owned());
    }
    assert!(used.len() > 50, "found only {} icons in use", used.len());
    for name in &used {
        assert!(icon(name).is_some(), "the icon {name:?} has no shape in catalogue/icons.json");
    }

    let set = &catalogue().icons;
    assert_eq!(set.view_box, 24);
    assert!(set.licence.contains("Apache"), "the licence of the shapes is stated");
    let names: Vec<_> = set.icons.iter().map(|i| i.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(names, sorted, "icons are sorted by name, each once");
    for i in &set.icons {
        let ok = |c: char| "MmLlHhVvCcSsQqTtAaZz0123456789.,- e".contains(c);
        assert!(!i.path.is_empty() && i.path.chars().all(ok), "the path of {:?} holds a character a path doesn't", i.name);
        assert!(i.path.starts_with(['M', 'm']), "the path of {:?} starts with a move", i.name);
    }
}

#[test]
fn player_and_music_settings_are_the_web_apps_and_are_checked() {
    use witty_screens::{MusicLook, PlayerLook, Settings};
    // What the web app's viewPrefs and music player start with.
    let d = serde_json::to_value(PlayerLook::default()).unwrap();
    assert_eq!(d["seekBar"], true);
    assert_eq!((d["hideAfter"].as_f64(), d["subtitleSize"].as_i64()), (Some(3.5), Some(1)));
    assert_eq!(d["subtitleStyle"], "shaded");
    assert_eq!((d["picture"].as_str(), d["controls"].as_str(), d["scenesPause"].as_str()), (Some("fit"), Some("auto"), Some("touch")));
    assert_eq!((d["remote"].as_bool(), d["forcedSubs"].as_bool(), d["discLocks"].as_bool()), (Some(false), Some(true), Some(true)));
    assert_eq!(d["autoSkip"]["fileAuto"], true);
    assert_eq!(d["autoSkip"]["intro"], false);
    // A missing key is the default; a key nobody knows is refused.
    let own: Settings = serde_json::from_value(serde_json::json!({"player": {"picture": "fill"}, "music": {"viz": true}})).unwrap();
    assert_eq!((own.player.picture.as_str(), own.player.seek_bar, own.music.viz, own.music.mode.as_str()), ("fill", true, true, "art"));
    assert!(serde_json::from_value::<Settings>(serde_json::json!({"player": {"colour": "red"}})).is_err());
    assert!(Settings::default().validate().is_empty());
    // Odd values are refused with where they are, and clamp puts them right.
    let mut odd = Settings::default();
    odd.player.picture = "stretch".into();
    odd.player.hide_after = 5.0;
    odd.player.subtitle_size = 3.0;
    odd.player.quality.home = "h99999".into();
    odd.player.quality.away = "h720-b4000".into();
    odd.music.words = "sing".into();
    let paths: Vec<_> = odd.validate().into_iter().map(|i| i.path).collect();
    assert_eq!(paths, ["/player/picture", "/player/hideAfter", "/player/subtitleSize", "/player/quality/home", "/music/words"]);
    odd.clamp();
    assert!(odd.validate().is_empty());
    assert_eq!((odd.player.picture.as_str(), odd.player.hide_after, odd.player.subtitle_size), ("fit", 6.0, 1.5));
    assert_eq!(
        (odd.player.quality.home.as_str(), odd.player.quality.away.as_str(), odd.music.words.as_str()),
        ("", "h720-b4000", "follow")
    );
    let mut nan = PlayerLook { hide_after: f64::NAN, ..PlayerLook::default() };
    nan.clamp();
    assert_eq!(nan.hide_after, 3.5);
    let _ = MusicLook::default();
}

fn folding_menu(form_factor: &str, folds: serde_json::Value, extra: serde_json::Value) -> witty_screens::Menu {
    let nav: Navigation = serde_json::from_value(serde_json::json!({"items": [
        {"id": "home", "type": "page", "page": "home"},
        {"id": "libraries", "type": "libraries"},
        {"id": "play", "type": "route", "route": "/play", "label": "Play", "folds": folds}]}))
    .unwrap();
    let home: Page = serde_json::from_value(serde_json::json!({"id": "home", "kind": "home", "title": "Home", "sections": []})).unwrap();
    let libraries = [
        MenuLibrary { id: 1, name: "Movies".into(), kind: "movies".into(), count: 0 },
        MenuLibrary { id: 3, name: "Cartridges".into(), kind: "games".into(), count: 0 },
    ];
    let ctx = RenderContext {
        profile: profile_for(form_factor, ""),
        personal: Some(serde_json::from_value(extra).unwrap()),
        can_personalise: true,
        ..RenderContext::default()
    };
    render_navigation(&nav, &|id| (id == "home").then_some(&home), &libraries, &ctx)
}

#[test]
fn an_entry_can_fold_a_kind_of_library_into_itself() {
    let ids = |m: &witty_screens::Menu| m.items.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    let m = folding_menu("desktop", serde_json::json!([]), serde_json::json!({}));
    assert_eq!(ids(&m), ["home", "lib-1", "lib-3", "play", "settings"]);
    let m = folding_menu("desktop", serde_json::json!(["games"]), serde_json::json!({}));
    assert_eq!(ids(&m), ["home", "lib-1", "play", "settings"]);
    // Not on a television's top menu, and not in a group either.
    let m = folding_menu("tv", serde_json::json!(["games"]), serde_json::json!({"top": ["3", "1"]}));
    assert!(!ids(&m).contains(&"lib-3".to_owned()) && ids(&m).contains(&"lib-1".to_owned()), "{:?}", ids(&m));
    let m = folding_menu("desktop", serde_json::json!(["games"]), serde_json::json!({"grouped": true}));
    assert!(m.items.iter().all(|e| e.group != "Games"));
    // While the entry is hidden, the libraries have their own again.
    let m = folding_menu("desktop", serde_json::json!(["games"]), serde_json::json!({"hidden": ["play"]}));
    assert!(ids(&m).contains(&"lib-3".to_owned()), "{:?}", ids(&m));
    // Only known kinds of library may be folded.
    let nav: Navigation = serde_json::from_value(serde_json::json!({"items": [
        {"id": "play", "type": "route", "route": "/play", "label": "Play", "folds": ["games", "gadgets"]}]}))
    .unwrap();
    let found = validate_navigation(&nav, &|_| true);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, "/items/0/folds/1");
}

#[test]
fn a_module_chooses_the_card_style_of_a_kind_of_library() {
    let ui = |styles: serde_json::Value| -> ModuleUi {
        serde_json::from_value(serde_json::json!({"sdui": 9, "module": "wittyplay", "cardStyles": styles})).unwrap()
    };
    let page: Page = serde_json::from_value(serde_json::json!({"id": "all", "kind": "custom", "title": "All", "sections": [
        {"id": "own", "component": "Grid", "source": {"type": "browse", "library": "$library"}},
        {"id": "set", "component": "Grid", "props": {"cardStyle": "poster"}, "source": {"type": "browse", "library": "$library"}}]}))
    .unwrap();
    let style = |kind: &str, modules: Option<&ModuleSet>, section: &str| {
        let ctx =
            RenderContext { ui: modules, vars: BTreeMap::from([("libraryKind".to_owned(), kind.to_owned())]), ..RenderContext::default() };
        let doc = render(&page, &ctx).unwrap();
        let node = doc.root.children.iter().find(|n| n.id.ends_with(section)).unwrap();
        node.props.get("cardStyle").and_then(|s| s.as_str()).unwrap_or_default().to_owned()
    };
    // The built-in choice, until a module makes its own.
    assert_eq!(style("games", None, "own"), "game");
    let modules = ModuleSet::new(vec![ui(serde_json::json!({"games": "case", "movies": "tile"}))]);
    assert_eq!(style("games", Some(&modules), "own"), "case");
    assert_eq!(style("photos", Some(&modules), "own"), "photo");
    // A section's own choice wins over both.
    assert_eq!(style("games", Some(&modules), "set"), "poster");
    let found = |v: serde_json::Value| validate_module(&ui(v), "wittyplay", &[], &[]);
    assert!(found(serde_json::json!({"games": "case"})).is_empty());
    assert_eq!(found(serde_json::json!({"gadgets": "case", "games": "boxy"})).len(), 2);
}

#[test]
fn a_fullscreen_page_has_no_frame() {
    let page = |frame: &str| -> Page {
        serde_json::from_value(serde_json::json!({"id": "show", "kind": "custom", "title": "Show", "frame": frame, "sections": []}))
            .unwrap()
    };
    let look = witty_screens::Experience::default();
    let ctx = RenderContext { experience: Some(&look), ..RenderContext::default() };
    assert!(render(&page("app"), &ctx).unwrap().layout.unwrap().shell.is_some());
    let doc = render(&page("fullscreen"), &ctx).unwrap();
    assert_eq!(doc.page.frame, "fullscreen");
    assert!(doc.layout.unwrap().shell.is_none() && doc.regions.is_none());
    assert!(validate_page(&page("app"), &ModuleSet::default()).iter().all(|i| i.path != "/frame"));
    assert!(validate_page(&page("windowed"), &ModuleSet::default()).iter().any(|i| i.path == "/frame"));
}

/// A component that shows how far along something is has the colours to draw it: no app has to
/// guess them, or stop on the way.
#[test]
fn what_shows_progress_has_the_colours_for_it() {
    for c in &witty_screens::catalogue::catalogue().components {
        if !c.props.iter().any(|p| p.name == "progress") {
            continue;
        }
        let colours = c.tokens.as_ref().map(|t| &t["colors"]);
        for role in ["progress", "progressTrack"] {
            assert!(colours.is_some_and(|c| c[role].is_string()), "{} has progress, and no colour for {role}", c.kind);
        }
    }
}

fn tv_module(routes: serde_json::Value) -> ModuleUi {
    serde_json::from_value(serde_json::json!({
        "sdui": witty_screens::VERSION, "module": "madeuptv",
        "pages": [{"id": "madeuptv-watch", "kind": "custom", "title": "Watch",
            "sections": [{"id": "player", "component": "NativeView", "props": {"view": "madeuptv.player", "key": "$key", "from": "$from"},
                "children": [{"id": "note", "component": "Banner", "props": {"title": "Watch on another device"}}]}]}],
        "routes": routes,
        "corner": {"view": "madeuptv.player", "label": "Live TV"}
    }))
    .expect("a module file")
}

/// A module's page has a place in the app, and what the path says reaches its view.
#[test]
fn a_module_route_opens_its_page_with_what_the_path_says() {
    let ui = tv_module(serde_json::json!([{"pattern": "/madeup-tv/watch/{key}", "page": "madeuptv-watch",
        "params": {"key": "{key}", "from": "?from", "to": "?to"}}]));
    let issues = witty_screens::validate_module(&ui, "madeuptv", &[("player".into(), "Player".into())], &[]);
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");
    let set = ModuleSet::new(vec![ui]);
    let found = set.route("/madeup-tv/watch/7%2F2?from=1700000000&x=1").expect("its route");
    assert_eq!(found.page, "madeuptv-watch");
    assert_eq!(found.params, BTreeMap::from([("key".to_string(), "7/2".to_string()), ("from".to_string(), "1700000000".to_string())]));
    assert_eq!(set.route("/").map(|f| f.page), Some("home".into()), "the catalogue's routes still come first");
    assert!(set.route("/madeup-tv/watch").is_none());
}

/// What a module's own route gives a page can be asked of its sources; a name no route gives means nothing.
#[test]
fn a_page_asks_its_sources_for_what_its_route_gives() {
    let ui = |params: serde_json::Value| -> ModuleUi {
        serde_json::from_value(serde_json::json!({
            "sdui": witty_screens::VERSION, "module": "madeuptv",
            "sources": [{"type": "madeuptv.now", "label": "On now", "description": "What is on.", "icon": "live", "category": "live",
                "yields": ["channel"], "cardStyle": "channel", "params": [{"name": "key", "type": "string", "label": "Channel", "maxLength": 120}]}],
            "pages": [{"id": "madeuptv-watch", "kind": "custom", "title": "Watch", "sections": [
                {"id": "now", "component": "List", "props": {"title": "Now"}, "source": {"type": "madeuptv.now", "key": "$key"}}]}],
            "routes": [{"pattern": "/madeup-tv/watch/{key}", "page": "madeuptv-watch", "params": params}]
        }))
        .expect("a module file")
    };
    let unknown = |ui: &ModuleUi| {
        let issues = witty_screens::validate_module(ui, "madeuptv", &[], &[]);
        issues.iter().filter(|i| i.message.starts_with("$key means nothing")).count()
    };
    assert_eq!(unknown(&ui(serde_json::json!({"key": "{key}"}))), 0);
    assert_eq!(unknown(&ui(serde_json::json!({"channel": "{key}"}))), 1);
}

/// A route that would take a path the app already has, or that opens another's page, or a corner
/// that isn't the module's view, is refused.
#[test]
fn a_module_route_takes_no_one_elses_path() {
    let bad = tv_module(serde_json::json!([
        {"pattern": "/search", "page": "madeuptv-watch"},
        {"pattern": "/madeup-tv/{a}", "page": "home"},
        {"pattern": "/madeup-tv/watch/{key}", "page": "madeuptv-watch", "params": {"key": "{id}"}}
    ]));
    let issues = witty_screens::validate_module(&bad, "madeuptv", &[], &[]);
    let at: Vec<_> = issues.iter().map(|i| i.path.as_str()).collect();
    for want in ["/routes/0/pattern", "/routes/1/page", "/routes/2/params/key", "/corner/view"] {
        assert!(at.contains(&want), "{want} in {at:?}");
    }
    assert!(ModuleSet::new(vec![bad]).route("/search").is_some_and(|f| f.page == "search"), "the app's own page keeps its path");
}

/// Something a module plays goes where the server says, and the app needn't know what it is.
#[test]
fn playing_goes_where_the_server_says() {
    let disc = Item { play_id: "7".into(), play_route: "/play/disc/madeupdisc/7?t=1200".into(), ..Item::default() };
    let a = disc.play_action(true).expect("it plays");
    assert_eq!((a.kind.as_str(), a.to.as_str()), ("navigate", "/play/disc/madeupdisc/7?t=1200"));
    let film = Item { play_id: "8".into(), ..Item::default() };
    assert_eq!(film.play_action(false).map(|a| a.kind), Some("play".to_string()));
    assert!(Item::default().play_action(true).is_none() && !Item::default().playable());
}

/// A module offers a whole page, such as a Home of its own, and the editor offers it for pages of
/// that kind; a preset that is both a section and a page, or neither, is refused.
#[test]
fn a_module_offers_a_whole_page() {
    let mut ui = tv_module(serde_json::json!([]));
    ui.presets = serde_json::from_value(serde_json::json!([
        {"id": "madeuptv-home", "label": "TV first", "description": "Home with what is on now first.",
            "page": {"id": "home", "kind": "home", "title": "Home",
                "sections": [{"id": "jump", "component": "Shelf", "props": {"title": "Jump back in"}, "source": {"type": "continueWatching"}}]}},
        {"id": "madeuptv-row", "label": "A row", "section": {"id": "madeuptv-row", "component": "Banner", "props": {"title": "Watch"}}}
    ]))
    .expect("presets");
    let issues = witty_screens::validate_module(&ui, "madeuptv", &[("player".into(), "Player".into())], &[]);
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");
    let presets = ModuleSet::new(vec![ui.clone()]).presets();
    assert_eq!((presets[0].kind.as_str(), presets[0].page_kinds.as_slice()), ("page", ["home".to_string()].as_slice()));
    assert!(presets[0].page.is_some() && presets[0].section.is_none());
    assert_eq!(presets[1].kind, "section");

    ui.presets[1].page = ui.presets[0].page.clone();
    ui.presets[0].page = None;
    ui.presets[0].section = None;
    let issues = witty_screens::validate_module(&ui, "madeuptv", &[("player".into(), "Player".into())], &[]);
    let paths: Vec<_> = issues.iter().filter(|i| i.severity == witty_screens::Severity::Error).map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["/presets/0", "/presets/1"], "{issues:?}");
}

/// A colour and a folder are settings a module can ask for, and a device keeps its own; a folder is
/// the server's, chosen by administrators.
#[test]
fn a_module_asks_for_a_colour_a_folder_and_a_device_s_own_setting() {
    use witty_screens::{SettingRow, check_setting};
    let row = |kind: &str| SettingRow { kind: kind.into(), label: "A".into(), key: "a".into(), ..SettingRow::default() };
    use serde_json::json;
    assert!(check_setting(&row("colour"), &json!("#3a7BD5")).is_ok());
    for bad in [json!("3a7bd5"), json!("#3a7bd"), json!("#3a7bdz"), json!(7)] {
        assert!(check_setting(&row("colour"), &bad).is_err(), "{bad}");
    }
    for good in ["/srv/recordings", "D:\\Recordings", "C:/tv", ""] {
        assert!(check_setting(&row("folder"), &json!(good)).is_ok(), "{good}");
    }
    for bad in [json!("recordings"), json!("/a\nb"), json!(true)] {
        assert!(check_setting(&row("folder"), &bad).is_err(), "{bad}");
    }

    let mut ui = tv_module(serde_json::json!([]));
    ui.settings = serde_json::from_value(serde_json::json!([
        {"id": "madeuptv", "title": "TV", "groups": [{"rows": [
            {"kind": "colour", "label": "Accent", "key": "accent", "default": "#3a7bd5"},
            {"kind": "enum", "label": "Guide rows", "key": "rows", "scope": "device", "options": [{"value": "5", "label": "5"}, {"value": "8", "label": "8"}]}
        ]}]},
        {"id": "madeuptv-admin", "title": "Recording", "admin": true, "groups": [{"rows": [
            {"kind": "folder", "label": "Recordings go to", "key": "folder", "default": "/srv/recordings"}
        ]}]}
    ]))
    .expect("settings");
    let views = [("player".to_string(), "Player".to_string())];
    let issues = witty_screens::validate_module(&ui, "madeuptv", &views, &[]);
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");

    ui.settings[0].groups[0].rows.push(serde_json::from_value(json!({"kind": "folder", "label": "F", "key": "f"})).unwrap());
    ui.settings[1].groups[0].rows[0].scope = "device".into();
    let issues = witty_screens::validate_module(&ui, "madeuptv", &views, &[]);
    let paths: Vec<_> = issues.iter().filter(|i| i.severity == witty_screens::Severity::Error).map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["/settings/0/groups/0/rows/2/kind", "/settings/1/groups/0/rows/0/scope"], "{issues:?}");
}

/// An item goes only where there is a page: an address no route opens leaves its card with no
/// link, and one that opens a page keeps it.
#[test]
fn an_item_links_only_to_a_page_there_is() {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases/home-phone.json");
    let mut case: Case = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
    let source = case.input.data.sources.iter_mut().find(|s| s.items.len() >= 2).expect("a source with items");
    source.items[0].route = "/nowhere/7".into();
    source.items[1].route = "/item/7".into();
    let doc = case.input.run().expect("it renders").document.expect("a document");
    let text = serde_json::to_string(&doc).unwrap();
    assert!(!text.contains("/nowhere/7"), "a dead address is dropped");
    assert!(text.contains("\"/item/7\""), "a page's address stays");
}

/// A module's command with no call and no path is run by its uiCommand: it is kept, it is valid,
/// and a body of its own is refused.
#[test]
fn a_module_command_without_a_route_is_its_ui_command() {
    let ui = |command: serde_json::Value| -> witty_screens::ModuleUi {
        serde_json::from_value(serde_json::json!({"sdui": 9, "module": "madeuptv", "commands": [command]})).unwrap()
    };
    let plain = ui(serde_json::json!({"op": "madeuptv:guide.shift", "label": "Later", "description": "Moves the guide on."}));
    let issues = witty_screens::validate_module(&plain, "madeuptv", &[], &[]);
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");
    let set = ModuleSet::new(vec![plain]);
    assert!(set.command("madeuptv:guide.shift").is_some_and(|c| c.ui_command()), "the command is kept");
    let bodied =
        ui(serde_json::json!({"op": "madeuptv:guide.shift", "label": "Later", "description": "Moves the guide on.", "body": "{}"}));
    assert!(witty_screens::has_errors(&witty_screens::validate_module(&bodied, "madeuptv", &[], &[])), "a body needs a route");
}

/// The server's own commands are taken like the catalogue's, and a Button says what it does
/// itself: a download, a copy, or a file sent before its command, asked for a password first.
#[test]
fn a_server_command_and_a_buttons_own_actions_are_taken() {
    let page: witty_screens::Page = serde_json::from_value(serde_json::json!({
        "id": "backups", "kind": "custom", "title": "Backups",
        "sections": [
            {"id": "check", "component": "Button", "props": {"label": "Check", "op": "admin.backup.check", "reauth": "password",
                "params": {"keep": 1, "confirm": {"password": "a guess of the page's own"}}}},
            {"id": "get", "component": "Button", "props": {"label": "Download", "download": "/api/v2/backups/3", "filename": "backup.zip"}},
            {"id": "key", "component": "Button", "props": {"label": "Copy", "copy": "made-up-key"}},
            {"id": "restore", "component": "Button",
             "props": {"label": "Restore", "op": "admin.backup.restore", "upload": {"name": "restore", "accept": [".zip", "application/zip"], "maxMb": 512}}}
        ]
    }))
    .unwrap();
    let none = ModuleSet::default();
    let refused: Vec<_> = validate_page(&page, &none).into_iter().filter(|i| i.path.contains("props/op")).collect();
    assert_eq!(refused.len(), 2, "without them, the server's own commands are unknown: {refused:?}");
    let spec = |op: &str| witty_screens::catalogue::CommandSpec { op: op.into(), label: op.into(), ..Default::default() };
    let set = ModuleSet::default().with_server_commands([spec("admin.backup.check"), spec("admin.backup.restore"), spec("x:y")]);
    let issues = validate_page(&page, &set);
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");
    let ctx = witty_screens::RenderContext { ui: Some(&set), ..Default::default() };
    let doc = witty_screens::render(&page, &ctx).unwrap();
    let action = |id: &str| doc.root.children.iter().find(|n| n.id == id).and_then(|n| n.action.as_deref().cloned()).unwrap();
    assert_eq!((action("check").kind.as_str(), action("check").reauth.as_str()), ("command", "password"));
    let sent = action("check").params;
    assert!(sent.contains_key("keep") && !sent.contains_key("confirm"), "only the app puts the password there: {sent:?}");
    assert_eq!((action("get").kind.as_str(), action("get").url.as_str()), ("download", "/api/v2/backups/3"));
    assert_eq!(action("key").kind, "copy");
    let up = action("restore");
    assert_eq!((up.kind.as_str(), up.op.as_str(), up.params.text("name")), ("upload", "admin.backup.restore", "restore"));
}

/// A library page sorts by its module's own fields as well as the server's, either way round, and
/// its search box narrows the grid in place.
#[test]
fn a_library_page_sorts_by_its_own_fields_and_searches_in_place() {
    let page = |own: serde_json::Value| -> witty_screens::Page {
        serde_json::from_value(serde_json::json!({
            "id": "shelf", "kind": "custom", "title": "Shelf",
            "sections": [
                {"id": "find", "component": "SearchBox", "props": {"target": "all", "placeholder": "Search this shelf"}},
                {"id": "bar", "component": "FilterBar", "props": {"target": "all", "sorts": ["title", "creator", "year"], "ownSorts": own}},
                {"id": "all", "component": "Grid", "source": {"type": "browse", "library": "7", "filterable": true}}
            ]
        }))
        .unwrap()
    };
    let good =
        page(serde_json::json!([{"value": "series", "label": "Series"}, {"value": "narrated", "label": "Narrated", "descFirst": true}]));
    let issues = validate_page(&good, &ModuleSet::default());
    assert!(!witty_screens::has_errors(&issues), "{issues:?}");
    let bad = page(serde_json::json!([{"value": "year", "label": "Again"}, {"value": "Not ok", "label": ""}]));
    let issues = validate_page(&bad, &ModuleSet::default());
    let paths: Vec<_> = issues.iter().map(|i| i.path.as_str()).collect();
    for want in ["/sections/1/props/ownSorts/0/value", "/sections/1/props/ownSorts/1/value", "/sections/1/props/ownSorts/1/label"] {
        assert!(paths.contains(&want), "{want} in {paths:?}");
    }

    let params = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
    let draw = |pairs: &[(&str, &str)]| render(&good, &RenderContext { params: params(pairs), ..RenderContext::default() }).unwrap();
    let find = |doc: &Document, id: &str| doc.root.children.iter().find(|n| n.id == id).cloned().unwrap();
    // An order of the page's own that starts descending, chosen.
    let doc = draw(&[("sort", "narrated"), ("search", "made-up words")]);
    let sort = find(&doc, "bar").props["sort"].clone();
    assert_eq!((sort["value"].as_str(), sort["desc"].as_bool()), (Some("narrated"), Some(true)));
    let values: Vec<_> = sort["options"].as_array().unwrap().iter().map(|o| o["value"].as_str().unwrap().to_owned()).collect();
    assert_eq!(values, ["title", "creator", "year", "series", "narrated"]);
    // Turned around by the page.
    let doc = draw(&[("sort", "narrated"), ("desc", "0")]);
    assert_eq!(find(&doc, "bar").props["sort"].get("desc"), None);
    // The search box searches the grid in place, after a pause.
    let doc = draw(&[("search", "made-up words")]);
    let search = find(&doc, "find");
    assert!(search.action.is_none(), "it stays on the page");
    assert_eq!(search.props["target"], "all");
    assert_eq!(search.props["param"], "search");
    assert_eq!(search.props["debounceMs"], 300);
    assert_eq!(search.props["query"], "made-up words");
}

/// LAY-102, LAY-149: someone who may arrange nothing still sees what an administrator arranged for everyone.
#[test]
fn an_arrangement_for_everyone_reaches_those_who_may_not_arrange() {
    let page: Page = serde_json::from_value(serde_json::json!({"id": "made", "kind": "custom", "title": "Made", "sections": [
        {"id": "one", "component": "Text", "props": {"text": "One"}},
        {"id": "two", "component": "Text", "props": {"text": "Two"}},
        {"id": "three", "component": "Text", "props": {"text": "Three"}}
    ]}))
    .unwrap();
    let personal: Personal = serde_json::from_value(serde_json::json!({"order": ["three", "one"], "hidden": ["two"]})).unwrap();
    let ctx = RenderContext { personal: Some(personal), can_personalise: false, ..RenderContext::default() };
    let doc = witty_screens::render(&page, &ctx).unwrap();
    assert_eq!(doc.root.children.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["three", "one"]);
    let info = doc.personal.unwrap();
    assert!(!info.editable && info.allow.is_empty(), "there is nothing for them to change: {info:?}");
    let nav: Navigation = serde_json::from_value(serde_json::json!({"items": [
        {"id": "a", "type": "route", "label": "A", "route": "/a"}, {"id": "b", "type": "route", "label": "B", "route": "/b"}
    ]}))
    .unwrap();
    let hides: Personal = serde_json::from_value(serde_json::json!({"hidden": ["a"]})).unwrap();
    let ctx = RenderContext { personal: Some(hides), ..ctx };
    let menu = render_navigation(&nav, &|_| None, &[], &ctx);
    assert_eq!(menu.items.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["b", "settings"]);
    assert!(menu.personal.is_none());
}
