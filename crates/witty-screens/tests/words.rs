// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A page rendered for an app in another language says the renderer's own words in it, and the
//! scene that draws it does too; a failed section's retry button asks again.

use witty_screens::canned::Case;
use witty_screens::scene::{Paint, RoughMeasure, Scene, Theme, View, Window};
use witty_screens::words::word;
use witty_screens::{Document, Stage, render};

fn rendered(id: &str, locale: &str) -> Document {
    let path = format!("{}/../../schemas/sdui/9/cases/{id}.json", env!("CARGO_MANIFEST_DIR"));
    let mut case: Case = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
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
    let json = serde_json::to_string(&rendered("detail-show-season", "de")).unwrap();
    assert!(json.contains("Staffel") || !serde_json::to_string(&rendered("detail-show-season", "en")).unwrap().contains("Season "));
}
