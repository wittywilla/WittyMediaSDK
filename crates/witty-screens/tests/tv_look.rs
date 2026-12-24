// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look live TV has, in every look of the app and with every theme.

use serde_json::{Value, json};
use witty_screens::catalogue::{catalogue, experience};
use witty_screens::{
    Each, Facet, Item, Node, Page, Props, PropsExt, RenderContext, Resolver, SourceError, SourceRequest, SourceResult, TV_LOOKS, render,
    tv_look,
};

/// Channels, with the look the person chose and the one the owner did.
struct Tv(Option<&'static str>, Option<&'static str>);

impl Resolver for Tv {
    fn items(&self, _: &SourceRequest) -> Result<SourceResult, SourceError> {
        let channel: Item = serde_json::from_value(json!({"id": "7", "kind": "channel", "title": "Channel 7"})).unwrap();
        let look = |key: &str, l: Option<&str>| l.map(|l| (key.to_owned(), Value::from(l)));
        let options = look("look", self.0).into_iter().chain(look("ownerLook", self.1));
        Ok(SourceResult { items: vec![channel], total: 1, options: Props::from_iter(options), ..SourceResult::default() })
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

/// The look of the guide on a page, as an app is sent it.
fn drawn(app: &str, theme: &str, page: Option<&str>, own: Option<&'static str>, owner: Option<&'static str>) -> String {
    fn guide(n: &Node) -> Option<&Node> {
        if n.component == "TimeGrid" { Some(n) } else { n.children.iter().find_map(guide) }
    }
    let example = catalogue().components.iter().find(|c| c.kind == "TimeGrid").and_then(|c| c.example.clone()).unwrap();
    let mut page_json = json!({"id": "tv", "kind": "livetv", "title": "Live TV", "sections": [example]});
    page_json["sections"][0]["props"].as_object_mut().unwrap().remove("look");
    if let Some(look) = page {
        page_json["sections"][0]["props"]["look"] = look.into();
    }
    // A source of the server's own, so no module has to be in use.
    page_json["sections"][0]["source"] = json!({"type": "browse"});
    let page: Page = serde_json::from_value(page_json).unwrap();
    let tv = Tv(own, owner);
    let ctx = RenderContext { experience: experience(app), tv_theme: theme.into(), resolver: Some(&tv), ..RenderContext::default() };
    let doc = render(&page, &ctx).unwrap();
    guide(&doc.root).expect("there is a guide").props.object("look").unwrap().text("name").to_owned()
}

#[test]
fn the_looks_are_the_catalogues() {
    let ids: Vec<&str> = catalogue().tv_themes.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids, TV_LOOKS);
}

/// The person's, the theme's, the owner's, the app look's: in all fourteen looks of the app.
#[test]
fn the_guide_has_the_look_of_every_app_look() {
    assert_eq!(catalogue().experiences.len(), 14);
    for e in &catalogue().experiences {
        assert!(TV_LOOKS.contains(&e.tv_theme.as_str()), "{} names {:?}", e.id, e.tv_theme);
        assert_eq!(drawn(&e.id, "", None, None, None), e.tv_theme, "{}", e.id);
        assert_eq!(drawn(&e.id, "teletext", None, None, None), "teletext", "{}: the theme's comes before it", e.id);
        assert_eq!(drawn(&e.id, "", Some("outline"), None, None), "outline", "{}: so does the page's", e.id);
        assert_eq!(drawn(&e.id, "", Some("outline"), None, Some("compact")), "compact", "{}: and the owner's before that", e.id);
        assert_eq!(
            drawn(&e.id, "teletext", Some("outline"), None, Some("compact")),
            "teletext",
            "{}: the theme's before the owner's",
            e.id
        );
        assert_eq!(
            drawn(&e.id, "teletext", Some("outline"), Some("newspaper"), Some("compact")),
            "newspaper",
            "{}: the person's first",
            e.id
        );
        let none = Some("made-up");
        assert_eq!(drawn(&e.id, "made-up", none, none, none), e.tv_theme, "{}: no look is not given", e.id);
    }
}

#[test]
fn with_nothing_given_it_is_modern_and_only_people_choose_their_own_colours() {
    assert_eq!(tv_look("", "", "", ""), "modern");
    assert_eq!(tv_look("custom", "classic", "", "satellite"), "custom");
    assert_eq!(tv_look("", "", "custom", "satellite"), "custom");
    assert_eq!(tv_look("", "custom", "", "satellite"), "satellite");
    assert_eq!(tv_look("listings", "", "", ""), "modern", "a name that was is none");
}
