// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the built-in pages keep back and how their parts behave: rows modules offer for Home, the
//! task on a title, the shelves of a library, a list of facts and the cover flow.

use std::cell::RefCell;
use witty_screens::canned::{Case, Data};
use witty_screens::scene::{RoughMeasure, Theme, View, Window};
use witty_screens::{
    Document, Each, Facet, Item, Node, PropsExt, Resolver, SourceError, SourceRequest, SourceResult, Stage, normalise, render,
};

fn case(id: &str) -> Case {
    let path = format!("{}/../../schemas/sdui/9/cases/{id}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn document(case: &Case) -> Document {
    let modules = case.input.modules();
    render(&case.input.page, &case.input.context(&modules)).unwrap()
}

fn node<'a>(n: &'a Node, id: &str) -> Option<&'a Node> {
    if n.id == id { Some(n) } else { n.children.iter().find_map(|c| node(c, id)) }
}

/// Canned data that notes which sources were asked.
struct Asked<'a>(&'a Data, RefCell<Vec<String>>);

impl Resolver for Asked<'_> {
    fn items(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        self.1.borrow_mut().push(req.source.text("type").into());
        self.0.items(req)
    }
    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<Each>, SourceError> {
        self.0.each(over, kinds, limit)
    }
    fn subject(&self) -> Result<Item, SourceError> {
        self.0.subject()
    }
    fn seasons(&self, show: &str) -> Result<Vec<Item>, SourceError> {
        self.0.seasons(show)
    }
    fn facets(&self, library: &str, fields: &[String]) -> Result<Vec<Facet>, SourceError> {
        self.0.facets(library, fields)
    }
}

/// A profile kept from live television sees no row of channels, and the module isn't asked for one.
#[test]
fn a_row_of_channels_is_not_even_asked_for_without_live_television() {
    let c = case("home-module-rows-no-live-tv");
    let modules = c.input.modules();
    let asked = Asked(&c.input.data, RefCell::default());
    let ctx = witty_screens::RenderContext { resolver: Some(&asked), ..c.input.context(&modules) };
    let doc = render(&c.input.page, &ctx).unwrap();
    let asked = asked.1.into_inner();
    assert!(!asked.iter().any(|s| s == "madeuptv.onNow"), "{asked:?}");
    assert!(asked.iter().any(|s| s == "madeuptv.films"), "the row they may see is there: {asked:?}");
    let text = serde_json::to_string(&doc).unwrap();
    assert!(!text.contains("On TV now") && !text.contains("Channel 7"));
}

/// A module that is off offers nothing, whatever its file says.
#[test]
fn a_module_that_is_off_has_no_row_on_home() {
    let mut c = case("home-module-rows-desktop");
    assert!(serde_json::to_string(&document(&c)).unwrap().contains("On TV now"));
    c.input.request.modules.clear();
    let text = serde_json::to_string(&document(&c)).unwrap();
    assert!(!text.contains("On TV now") && !text.contains("Movies tonight"));
}

/// A row behind a parental switch is there only when the host says that the switch is on.
#[test]
fn a_row_behind_a_parental_switch_is_left_out_unless_it_is_on() {
    let mut c = case("home-module-rows-desktop");
    c.input.module_ui[0].sources[0].parental = "live".into();
    let modules = c.input.modules();
    let shows = |on: &[&str]| {
        let asked = Asked(&c.input.data, RefCell::default());
        let switches_on = on.iter().map(|s| (*s).to_owned()).collect();
        let ctx = witty_screens::RenderContext { resolver: Some(&asked), switches_on, ..c.input.context(&modules) };
        let there = serde_json::to_string(&render(&c.input.page, &ctx).unwrap()).unwrap().contains("On TV now");
        assert_eq!(asked.1.into_inner().iter().any(|s| s == "madeuptv.onNow"), there, "what isn't shown isn't asked for");
        there
    };
    assert!(!shows(&[]), "not said is off");
    assert!(!shows(&["othertv.live", "madeuptv.films"]), "another module's switch, or another switch");
    assert!(shows(&["madeuptv.live"]));
}

/// Only an administrator sees what the server is doing to a title, even when the source says it.
#[test]
fn a_task_is_for_administrators() {
    assert!(node(&document(&case("detail-film-facts-desktop")).root, "task").is_some());
    let doc = document(&case("detail-film-facts-not-an-administrator"));
    assert!(node(&doc.root, "task").is_none());
    assert!(!serde_json::to_string(&doc).unwrap().contains("Looking for the intro"));
}

/// Play all and Shuffle name a library, a list, an album and an artist as the server tells them apart. Until it
/// serves the command, nothing sends it.
#[test]
fn play_all_says_what_to_play() {
    fn sent(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::Object(m) => {
                if m.get("op").is_some_and(|op| op == "queue.play") {
                    out.push(m["item"].as_str().unwrap().to_owned());
                }
                m.values().for_each(|v| sent(v, out));
            }
            serde_json::Value::Array(l) => l.iter().for_each(|v| sent(v, out)),
            _ => {}
        }
    }
    let waits = witty_screens::catalogue::command("queue.play").unwrap().pending;
    for (id, item) in
        [("play-all-library", "3"), ("play-all-collection", "collection-13"), ("play-all-album", "5002"), ("play-all-artist", "5001")]
    {
        let mut all = Vec::new();
        sent(&serde_json::to_value(document(&case(id))).unwrap(), &mut all);
        assert_eq!(all, if waits { vec![] } else { vec![item.to_owned(); 2] }, "{id}");
    }
}

/// A title's row never holds a button for a command that nothing answers.
#[test]
fn a_command_that_waits_for_the_server_is_no_button() {
    let doc = document(&case("library-music-playlists"));
    let waits = witty_screens::catalogue::command("queue.play").unwrap().pending;
    assert_eq!(doc.root.props.array("actions").is_empty(), waits);
}

#[test]
fn a_library_opens_on_its_shelves_and_a_filter_on_its_titles() {
    let chosen = |id: &str| node(&document(&case(id)).root, "views").map(|n| n.props.text("selected").to_owned());
    assert_eq!(chosen("library-films-shelves-desktop").as_deref(), Some("shelves"));
    assert_eq!(chosen("library-films-shelves-filtered").as_deref(), Some("titles"));
    let alone = document(&case("library-films-no-shelves"));
    assert_eq!(node(&alone.root, "views").unwrap().component, "Stack");
    assert!(node(&alone.root, "all").is_some());
}

#[test]
fn a_search_that_finds_nothing_says_so_once() {
    let doc = document(&case("search-nothing-tv"));
    let text = serde_json::to_string(&doc).unwrap();
    assert_eq!(text.matches("Nothing here matches that.").count(), 1);
    assert!(!text.contains("{each}"));
}

/// A fact is read as its name and what it is, with no heading before either.
#[test]
fn a_fact_is_read_without_headings() {
    let read = serde_json::to_string(&normalise(&document(&case("detail-film-facts-tv")))).unwrap();
    assert!(read.contains("Example Pictures"));
    assert!(!read.contains("What it is"), "the headings are for whoever edits the page");
}

/// Focus on a cover brings it to the middle, both ways round, and the row rests nowhere else.
#[test]
fn a_cover_with_focus_is_brought_to_the_middle() {
    let doc = document(&case("library-music-covers-tv"));
    for right_to_left in [false, true] {
        let window = Window { right_to_left, ..Window::new(1920.0, 1080.0) };
        let theme = Theme::sample();
        let stage = Stage::new(&doc, &window, &theme, &mut RoughMeasure);
        let scene = stage.scene(&View::default(), &mut RoughMeasure);
        let snap = scene.snaps.first().expect("the covers are a row that snaps");
        let row = &scene.scrollers[snap.scroller];
        let covers: Vec<usize> = (0..scene.stops.len()).filter(|i| scene.stops[*i].scroller == Some(snap.scroller)).collect();
        assert!(covers.len() > 1);
        for (nth, stop) in covers.into_iter().enumerate() {
            let (node, at) = scene.along(stop, &View::default()).unwrap();
            assert_eq!(node, row.node);
            assert!((at - nth as f32 * snap.every).abs() < 0.5, "cover {nth} rests at {at}");
        }
    }
}

/// A server that answers nothing: every question fails.
struct Mute;

impl Resolver for Mute {
    fn items(&self, _: &SourceRequest) -> Result<SourceResult, SourceError> {
        Err(SourceError::Failed("not yet".into()))
    }
    fn each(&self, _: &str, _: &[String], _: usize) -> Result<Vec<Each>, SourceError> {
        Err(SourceError::Failed("not yet".into()))
    }
    fn subject(&self) -> Result<Item, SourceError> {
        Err(SourceError::Failed("not yet".into()))
    }
    fn seasons(&self, _: &str) -> Result<Vec<Item>, SourceError> {
        Err(SourceError::Failed("not yet".into()))
    }
    fn facets(&self, _: &str, _: &[String]) -> Result<Vec<Facet>, SourceError> {
        Err(SourceError::Failed("not yet".into()))
    }
}

/// A library whose source isn't answered says that it couldn't be loaded, never that it is empty,
/// and offers to try again; so does a row for each category when the categories can't be told.
#[test]
fn what_is_not_answered_is_never_shown_as_empty() {
    for (id, section) in [("library-games-tv", "all"), ("library-films-shelves-tv", "category"), ("library-films-shelves-tv", "studios")] {
        let c = case(id);
        let modules = c.input.modules();
        let ctx = witty_screens::RenderContext { resolver: Some(&Mute), ..c.input.context(&modules) };
        let doc = render(&c.input.page, &ctx).unwrap();
        let n = node(&doc.root, section).unwrap_or_else(|| panic!("{id} has no {section}"));
        assert_eq!(n.state, "error", "{id}: {section}");
        assert!(n.props.contains_key("more") || n.props.contains_key("emptyAction"), "{id}: {section} can be tried again");
        assert!(!serde_json::to_string(&doc).unwrap().contains("No games here."));
    }
}
