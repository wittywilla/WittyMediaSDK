// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A page rendered for an app in another language says the renderer's own words in it, and the
//! scene that draws it does too; a failed section's retry button asks again.

use witty_screens::canned::Case;
use witty_screens::scene::{Paint, RoughMeasure, Scene, Theme, Towards, View, Window};
use witty_screens::words::word;
use witty_screens::{Document, Stage, render};

fn case_text(id: &str) -> String {
    std::fs::read_to_string(format!("{}/../../schemas/sdui/9/cases/{id}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Takes the names off the seasons a source answers with.
fn unname_seasons(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            if m.get("kind").is_some_and(|k| k == "season") {
                m.insert("title".into(), "".into());
            }
            m.values_mut().for_each(unname_seasons);
        }
        serde_json::Value::Array(l) => l.iter_mut().for_each(unname_seasons),
        _ => {}
    }
}

fn rendered(id: &str, locale: &str) -> Document {
    rendered_text(&case_text(id), locale)
}

fn rendered_text(text: &str, locale: &str) -> Document {
    let mut case: Case = serde_json::from_str(text).unwrap();
    case.input.request.locale = locale.into();
    let modules = case.input.modules();
    render(&case.input.page, &case.input.context(&modules)).unwrap()
}

fn texts(s: &Scene<'_>) -> Vec<String> {
    s.pieces
        .iter()
        .filter_map(|p| match &p.paint {
            Paint::Text { text, .. } => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

fn scene(doc: &Document) -> (Stage<'_>, Window) {
    let window = Window::new(1440.0, 900.0);
    (Stage::new(doc, &window, &Theme::sample(), &mut RoughMeasure), window)
}

/// The languages whose words must differ from English for what a page says.
const SPOKEN: &[&str] = &["es", "fr", "de", "nl", "pt", "pt-PT", "ja", "ar", "ru", "zh", "pl"];

#[test]
fn a_failed_section_says_it_in_the_pages_language_and_retries() {
    for locale in SPOKEN {
        let doc = rendered("home-source-fails", locale);
        assert!(!doc.meta.language.is_empty(), "{locale}");
        let (stage, _) = scene(&doc);
        let s = stage.scene(&View::default(), &mut RoughMeasure);
        let all = texts(&s);
        assert!(all.iter().any(|t| t == word(locale, "couldntLoad")), "{locale}: {all:?}");
        assert!(all.iter().any(|t| t == word(locale, "tryAgain")), "{locale}: {all:?}");
        assert!(!all.iter().any(|t| t == "Try again" || t == "This couldn't be loaded."), "{locale} left English");
        let retry =
            s.stops.iter().filter(|st| st.part == "empty").find_map(|st| st.action.as_deref()).expect("Try again is a stop with an action");
        assert_eq!((retry.kind.as_str(), retry.op.as_str()), ("command", "section.retry"), "{locale}");
        assert!(retry.params["url"].as_str().is_some_and(|u| u.contains("/sections/") && u.contains("cursor=")), "{locale}");
    }
}

#[test]
fn a_failed_section_says_why_when_there_is_something_to_say() {
    let why = "Echo is taking too long to answer. Try again in a moment.";
    let text = case_text("home-source-fails").replace(r#""fails": true"#, &format!(r#""fails": true, "says": "{why}""#));
    let doc = rendered_text(&text, "en-GB");
    let (stage, _) = scene(&doc);
    let all = texts(&stage.scene(&View::default(), &mut RoughMeasure));
    assert!(all.iter().any(|t| t.starts_with("Echo is taking")), "{all:?}");
    assert!(all.iter().any(|t| t == "Try again") && !all.iter().any(|t| t == "This couldn't be loaded."), "{all:?}");
}

#[test]
fn english_pages_keep_their_words_and_record_no_language() {
    let doc = rendered("home-source-fails", "en-GB");
    assert!(doc.meta.language.is_empty());
    let (stage, _) = scene(&doc);
    let all = texts(&stage.scene(&View::default(), &mut RoughMeasure));
    assert!(all.iter().any(|t| t == "Try again") && all.iter().any(|t| t == "This couldn't be loaded."));
    let doc = rendered("home-source-fails", "ja-JP");
    assert_eq!(doc.meta.language, "ja");
    let doc = rendered("home-source-fails", "xx");
    assert!(doc.meta.language.is_empty());
}

#[test]
fn what_render_writes_is_in_the_locale() {
    // Row headings with "See all", and the greeting.
    let en = serde_json::to_string(&rendered("home-desktop", "en")).unwrap();
    assert!(en.contains("See all"));
    for locale in SPOKEN {
        let json = serde_json::to_string(&rendered("home-desktop", locale)).unwrap();
        assert!(json.contains(word(locale, "seeAll")), "{locale}");
        assert!(!json.contains("\"See all\""), "{locale} left See all in English");
        assert!(!json.contains("Good morning") && !json.contains("Good evening") && !json.contains("Good afternoon"), "{locale}");
    }
    // A season the server gives no name is named by its number, in the language.
    let seasons = |locale: &str| {
        let mut case: serde_json::Value = serde_json::from_str(&case_text("detail-show-season")).unwrap();
        unname_seasons(&mut case["input"]);
        let text = case.to_string();
        serde_json::to_string(&rendered_text(&text, locale)).unwrap()
    };
    assert!(seasons("en").contains("Season 2"));
    let german = seasons("de");
    assert!(german.contains(&word("de", "season").replace("{num}", "2")) && !german.contains("Season 2"), "de left the seasons in English");
}

#[test]
fn a_long_overview_opens_and_closes() {
    let mut doc = rendered("long-text", "de");
    let height = |doc: &Document, word: &str| {
        let (stage, _) = scene(doc);
        let drawn = stage.scene(&View::default(), &mut RoughMeasure);
        let stop = drawn.stops.iter().find(|s| s.part == "overview").expect("a button under the overview");
        let action = stop.action.as_deref().unwrap().clone();
        assert_eq!(action.kind, "overview");
        assert!(texts(&drawn).iter().any(|t| t == word), "no {word}");
        let said = drawn.access.iter().find(|a| a.part == "overview").unwrap();
        assert_eq!(said.expanded, Some(word == "Weniger anzeigen"));
        // A screen reader has all of it, folded or not.
        let read = drawn.access.iter().find(|a| a.part == "overviewText").unwrap();
        assert!(read.label.chars().count() > 1000, "{}", read.label);
        // A remote gets to the button, and on down from it to what is under the header.
        let at = drawn.stops.iter().position(|s| s.part == "overview").unwrap();
        let view = View::default();
        assert_eq!(drawn.next(drawn.next(at, Towards::Up, &view).unwrap(), Towards::Down, &view), Some(at));
        let below = drawn.next(at, Towards::Down, &view).expect("a way down");
        assert_ne!(drawn.stops[below].node, drawn.stops[at].node);
        (action.to, stage.height)
    };
    let (id, closed) = height(&doc, "Mehr lesen");
    assert!(doc.toggle_overview(&id));
    let open = height(&doc, "Weniger anzeigen").1;
    assert!(open > closed);
    // A page that comes again keeps what someone opened.
    let mut again = rendered("long-text", "de");
    again.keep(&doc);
    assert_eq!(height(&again, "Weniger anzeigen").1, open);
    assert!(doc.toggle_overview(&id));
    assert_eq!(height(&doc, "Mehr lesen").1, closed);
    assert!(!doc.toggle_overview("nobody"));
}

/// Changes every item a case's sources answer with.
fn each_item(v: &mut serde_json::Value, f: &dyn Fn(&mut serde_json::Map<String, serde_json::Value>)) {
    match v {
        serde_json::Value::Object(m) => {
            if m.get("kind").is_some_and(|k| k == "episode") {
                f(m);
            }
            m.values_mut().for_each(|v| each_item(v, f));
        }
        serde_json::Value::Array(l) => l.iter_mut().for_each(|v| each_item(v, f)),
        _ => {}
    }
}

#[test]
fn a_special_episode_is_named_in_words_and_a_long_name_is_whole() {
    let name = "A name with many words in it ".repeat(6).trim().to_owned();
    let mut case: serde_json::Value = serde_json::from_str(&case_text("detail-episode-tv")).unwrap();
    each_item(&mut case["input"], &|m| {
        m.insert("season".into(), 0.into());
        m.insert("episode".into(), 1.into());
        m.insert("title".into(), name.clone().into());
    });
    let case = case.to_string();
    for (locale, says) in [("en", "Specials, episode 1"), ("de", "Specials, Folge 1"), ("fr", "Épisodes spéciaux, épisode 1")] {
        let doc = serde_json::to_string(&rendered_text(&case, locale)).unwrap();
        assert!(doc.contains(says), "{locale}");
        assert!(!doc.contains("S0 E1"), "{locale}");
        assert!(doc.contains(&format!("\"title\":\"{name}\"")), "the page's own title is whole");
    }
}
