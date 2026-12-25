// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A look that draws films and shows in wide cards does so only where every one of them has a wide picture.

use serde_json::{Value, json};
use witty_screens::catalogue::experience;
use witty_screens::{Each, Facet, Item, Page, RenderContext, Resolver, SourceError, SourceRequest, SourceResult, profile_for, render};

/// Movies, of which only the first `0` have a wide picture.
struct Movies(usize);

impl Resolver for Movies {
    fn items(&self, _: &SourceRequest) -> Result<SourceResult, SourceError> {
        let film = |n: usize| -> Item {
            let mut images = json!({"poster": "/api/v2/a"});
            if n < self.0 {
                images["backdrop"] = "/api/v2/b".into();
            }
            serde_json::from_value(json!({"id": n.to_string(), "kind": "movie", "title": "A film", "images": images})).unwrap()
        };
        Ok(SourceResult { items: (0..3).map(film).collect(), total: 3, ..SourceResult::default() })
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
}

/// The style of the row's cards in this look, with this many films that have a wide picture.
fn drawn(look: &str, wide: usize, style: &str) -> String {
    let row =
        json!({"id": "new", "component": "Shelf", "props": {"title": "New", "cardStyle": style}, "source": {"type": "recentlyAdded"}});
    let page: Page = serde_json::from_value(json!({"id": "home", "kind": "home", "title": "Home", "sections": [row]})).unwrap();
    let films = Movies(wide);
    let ctx =
        RenderContext { profile: profile_for("tv", ""), experience: experience(look), resolver: Some(&films), ..RenderContext::default() };
    let document = serde_json::to_value(render(&page, &ctx).unwrap()).unwrap();
    fn card(v: &Value) -> Option<&str> {
        match v {
            Value::Object(o) if o.contains_key("cardStyle") => o["cardStyle"].as_str(),
            Value::Object(o) => o.values().find_map(card),
            Value::Array(a) => a.iter().find_map(card),
            _ => None,
        }
    }
    card(&document).unwrap().to_owned()
}

#[test]
fn one_film_without_a_wide_picture_makes_the_row_one_of_posters() {
    for (look, wide) in [("stage", "landscape"), ("bigpicture", "tile")] {
        assert_eq!(drawn(look, 3, "auto"), wide, "{look}");
        assert_eq!(drawn(look, 2, "auto"), "poster", "{look}");
        assert_eq!(drawn(look, 0, "landscape"), "landscape", "{look}: what a page asks for itself stays");
    }
}
