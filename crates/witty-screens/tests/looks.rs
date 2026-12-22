// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks and the regions of the app's frame: where regions may be put, what a look is made of,
//! and what reaches a page from its look.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use witty_screens::catalogue::{catalogue, experience};
use witty_screens::{
    Experience, ExperiencePolicy, Page, Placement, RegionPlacements, RenderContext, RequiredPolicy, Requirement, Severity,
    merge_placements, profile_for, render, shell_for, validate_placements,
};

fn placed(items: &[(&str, &str, Option<bool>)]) -> RegionPlacements {
    items
        .iter()
        .map(|(id, position, visible)| {
            ((*id).to_owned(), Placement { position: (*position).into(), visible: *visible, style: String::new() })
        })
        .collect()
}

fn paths(items: &[(&str, &str, Option<bool>)]) -> Vec<String> {
    validate_placements(&placed(items), "/p").into_iter().map(|i| i.path).collect()
}

// LAY-053: the regions of the shell.

#[test]
fn the_regions_are_in_the_editors_order() {
    let regions = &catalogue().lists.regions;
    let ids: Vec<&str> = regions.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["brand", "nav", "search", "profile", "clock", "dock", "legend", "hero", "statusBar", "systemDock"]);
    assert!(regions.iter().all(|r| !r.label.is_empty()), "an editor calls each by a name");
    let labels: Vec<&str> = regions.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Server name", "Menu", "Search", "You", "Clock", "Dock", "Key legend", "Spotlight", "Status bar", "System dock"]);
}

#[test]
fn only_the_menu_and_you_are_locked_and_only_the_status_bar_and_system_dock_start_off() {
    let regions = &catalogue().lists.regions;
    let locked: Vec<&str> = regions.iter().filter(|r| r.locked).map(|r| r.id.as_str()).collect();
    assert_eq!(locked, ["nav", "profile"]);
    let off: Vec<&str> = regions.iter().filter(|r| r.off).map(|r| r.id.as_str()).collect();
    assert_eq!(off, ["statusBar", "systemDock"]);
}

#[test]
fn a_locked_region_cannot_be_hidden() {
    assert_eq!(paths(&[("nav", "", Some(false))]), ["/p/nav/visible"]);
    assert_eq!(paths(&[("profile", "", Some(false))]), ["/p/profile/visible"]);
    let issues = validate_placements(&placed(&[("nav", "", Some(false))]), "/placements/lumen");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, Severity::Error);
    assert_eq!(issues[0].path, "/placements/lumen/nav/visible");
    assert!(issues[0].message.contains("Menu") && issues[0].message.contains("hidden"), "{}", issues[0]);
    // Shown, or silent about it, they are fine; so is hiding what isn't locked.
    assert!(paths(&[("nav", "top", Some(true)), ("profile", "nav", None)]).is_empty());
    for id in ["brand", "search", "clock", "dock", "legend", "hero", "statusBar", "systemDock"] {
        assert!(paths(&[(id, "", Some(false))]).is_empty(), "{id} may be hidden");
    }
}

#[test]
fn a_region_is_named_and_put_where_it_may_be() {
    let issues = validate_placements(&placed(&[("serverName", "", None)]), "/p");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].path, "/p/serverName");
    assert!(issues[0].message.contains("not a region") && issues[0].message.contains("brand"), "{}", issues[0]);
    let near = validate_placements(&placed(&[("serach", "", None)]), "/p");
    assert!(near[0].fix.contains("search"), "it says which was meant: {}", near[0]);
    // Every position of every region is accepted; any other is refused.
    for r in &catalogue().lists.regions {
        for position in &r.positions {
            assert!(paths(&[(r.id.as_str(), position.as_str(), None)]).is_empty(), "{} may be at {position}", r.id);
        }
        assert_eq!(paths(&[(r.id.as_str(), "nowhere", None)]), [format!("/p/{}/position", r.id)], "{} can't be at nowhere", r.id);
    }
    assert!(paths(&[("legend", "top", None)]).contains(&"/p/legend/position".to_owned()), "a region with no choice has no place to put");
    assert!(paths(&[("systemDock", "top", None)]).contains(&"/p/systemDock/position".to_owned()));
    assert_eq!(paths(&[("nav", "middle", None)]), ["/p/nav/position"]);
    let bad = validate_placements(&placed(&[("brand", "left", None)]), "/p");
    assert!(bad[0].fix.contains("start, center, top"), "{}", bad[0]);
}

#[test]
fn a_spotlight_style_is_one_of_its_styles() {
    let style = |s: &str| {
        let p: RegionPlacements = BTreeMap::from([("hero".to_owned(), Placement { style: s.into(), ..Placement::default() })]);
        validate_placements(&p, "/p").into_iter().map(|i| i.path).collect::<Vec<_>>()
    };
    for s in ["billboard", "banner", "carousel", "row"] {
        assert!(style(s).is_empty(), "{s}");
    }
    assert_eq!(style("poster"), ["/p/hero/style"]);
}

#[test]
fn every_region_has_a_place_and_the_status_bar_and_system_dock_are_off_in_every_look() {
    let regions = &catalogue().lists.regions;
    for look in &catalogue().experiences {
        for ff in &catalogue().lists.form_factors {
            let placements = shell_for(look, ff).placements;
            assert_eq!(placements.keys().collect::<BTreeSet<_>>(), regions.iter().map(|r| &r.id).collect::<BTreeSet<_>>(), "{}", look.id);
            for r in regions {
                assert_eq!(placements[&r.id].visible, Some(!r.off), "{} on {ff}: {}", look.id, r.id);
            }
        }
        assert!(
            validate_placements(&look.placements, &format!("/{}", look.id)).is_empty(),
            "the look {} places regions that exist",
            look.id
        );
    }
}

#[test]
fn what_is_placed_later_wins_part_by_part() {
    let look = experience("lumen").unwrap();
    let base = shell_for(look, "tv").placements;
    let admin = placed(&[("clock", "dock", None), ("statusBar", "", Some(true))]);
    let profile = placed(&[("clock", "", Some(false)), ("search", "floating", None)]);
    let all = merge_placements(&[&base, &admin, &profile]);
    assert_eq!(
        (all["clock"].position.as_str(), all["clock"].visible),
        ("dock", Some(false)),
        "the position from one layer, the rest from another"
    );
    assert_eq!((all["search"].position.as_str(), all["search"].visible), ("floating", Some(true)));
    assert_eq!(all["statusBar"].visible, Some(true), "a layer turns on what a look has off");
    assert_eq!(all["systemDock"].visible, Some(false));
    assert_eq!(all["nav"].position, "", "what nobody places has the look's own place");
    assert_eq!(merge_placements(&[]).len(), catalogue().lists.regions.len());
}

// LAY-077: the overlay look.

#[test]
fn only_the_stage_look_lies_over_the_page_and_never_on_a_television() {
    for look in &catalogue().experiences {
        for ff in &catalogue().lists.form_factors {
            let want = look.id == "stage" && ff != "tv";
            assert_eq!(shell_for(look, ff).overlay, want, "{} on {ff}", look.id);
        }
        assert_eq!(look.overlay, look.id == "stage", "{}", look.id);
    }
}

// LAY-078 to 080, 082, 083: what a look is made of.

fn values<'a>(v: &'a Value, keys: &[&str]) -> Vec<(&'a str, &'a Value)> {
    let m = v.as_object().expect("an object");
    assert_eq!(m.keys().map(String::as_str).collect::<BTreeSet<_>>(), keys.iter().copied().collect::<BTreeSet<_>>(), "its keys: {v}");
    m.iter().map(|(k, v)| (k.as_str(), v)).collect()
}

fn one_of(look: &Experience, what: &str, v: &Value, allowed: &[&str]) {
    assert!(v.as_str().is_some_and(|s| allowed.contains(&s)), "{}: {what} is {v}, and must be one of {allowed:?}", look.id);
}

#[test]
fn the_effects_of_every_look_are_none_subtle_or_full() {
    for look in &catalogue().experiences {
        for (name, level) in values(&look.effects, &["glass", "gloss", "glow", "texture", "bevel"]) {
            one_of(look, name, level, &["none", "subtle", "full"]);
        }
    }
    let used: BTreeSet<&str> =
        catalogue().experiences.iter().flat_map(|l| l.effects.as_object().unwrap().values()).filter_map(Value::as_str).collect();
    assert_eq!(used, BTreeSet::from(["none", "subtle", "full"]), "each level is in use");
}

#[test]
fn the_shape_of_every_look_has_a_corner_multiple_and_a_card_set() {
    for look in &catalogue().experiences {
        for (name, v) in values(&look.shape, &["radiusMultiple", "cardSet"]) {
            match name {
                "radiusMultiple" => {
                    assert!(v.as_f64().is_some_and(|m| (0.0..=2.4).contains(&m)), "{}: the radius multiple {v} is from 0 to 2.4", look.id);
                }
                _ => one_of(look, name, v, &["poster", "plate", "landscape", "tile", "block", "list", "row", "carousel"]),
            }
        }
    }
    let radii: Vec<f64> = catalogue().experiences.iter().filter_map(|l| l.shape["radiusMultiple"].as_f64()).collect();
    assert!(radii.contains(&0.0) && radii.contains(&2.4), "the least and the most are in use: {radii:?}");
}

#[test]
fn the_type_set_of_every_look_is_one_of_the_five() {
    let allowed = ["system", "humanist", "rounded", "mono", "serif"];
    for look in &catalogue().experiences {
        assert!(allowed.contains(&look.type_set.as_str()), "{}: the type set {:?}", look.id, look.type_set);
    }
}

#[test]
fn the_motion_of_every_look_names_a_focus_a_screen_change_and_may_overshoot() {
    for look in &catalogue().experiences {
        let motion = look.motion.as_object().expect("an object");
        assert!(motion.keys().all(|k| matches!(k.as_str(), "focus" | "screen" | "overshoot")), "{}: {motion:?}", look.id);
        one_of(look, "focus", &look.motion["focus"], &["ring", "ring-lift", "fill", "glow"]);
        one_of(look, "screen", &look.motion["screen"], &["fade", "slide", "cut"]);
        assert!(motion.get("overshoot").is_none_or(Value::is_boolean), "{}: overshoot is on or off", look.id);
    }
}

#[test]
fn what_home_starts_with_is_a_spotlight_and_an_arrangement_of_rows() {
    for look in &catalogue().experiences {
        for (name, v) in values(&look.home, &["hero", "rows"]) {
            match name {
                "hero" => one_of(look, name, v, &["billboard", "banner", "carousel", "row"]),
                _ => one_of(look, name, v, &["default", "tiles", "list", "overlap", "carousel", "crossbar", "widgets", "library"]),
            }
        }
        // What Home starts with is what the look does to pages.
        let (hero, rows) = (look.home["hero"].as_str().unwrap(), look.home["rows"].as_str().unwrap());
        assert_eq!(look.pages.hero, hero, "{}: its spotlight", look.id);
        assert_eq!(look.pages.crossbar, rows == "crossbar", "{}", look.id);
        assert_eq!(look.pages.widgets, rows == "widgets", "{}", look.id);
        assert_eq!(look.pages.rows_as_lists, rows == "list", "{}", look.id);
        assert_eq!(look.pages.grids_as_rows, rows == "tiles", "{}", look.id);
    }
}

#[test]
fn every_look_has_the_whole_of_its_parts() {
    let densities = &catalogue().lists.densities;
    let mut ids = BTreeSet::new();
    for look in &catalogue().experiences {
        assert!(ids.insert(&look.id), "{} is twice in the catalogue", look.id);
        assert!(densities.contains(&look.density), "{}: the density {:?}", look.id, look.density);
        assert!(look.pages.density.is_empty() || densities.contains(&look.pages.density), "{}: the page density", look.id);
        assert!(look.preview.is_object() && look.wire.is_object(), "{}", look.id);
        assert!(!look.name.is_empty() && !look.tagline.is_empty() && !look.description.is_empty(), "{}", look.id);
        for ff in &catalogue().lists.form_factors {
            let nav = look.nav.get(ff).unwrap_or_else(|| panic!("{} has no menu on {ff}", look.id));
            assert!(catalogue().lists.nav_styles.contains(nav), "{} on {ff}: {nav}", look.id);
        }
    }
    assert_eq!(ids.len(), 14);
}

// LAY-081: a look's density reaches the page.

fn spacing_of(look: Option<&Experience>, density: &str) -> (String, i64) {
    let page = Page { id: "home".into(), kind: "home".into(), title: "Home".into(), ..Page::default() };
    let ctx = RenderContext { profile: profile_for("web", ""), experience: look, density: density.into(), ..RenderContext::default() };
    let layout = render(&page, &ctx).expect("an empty page renders").layout.expect("a page has its layout");
    (layout.density, layout.spacing["m"])
}

#[test]
fn a_look_sets_the_spacing_of_the_page_unless_the_profile_chose_its_own() {
    let comfortable = ("comfortable".to_owned(), 16);
    assert_eq!(spacing_of(None, ""), comfortable, "no look: the device's own");
    assert_eq!(spacing_of(experience("lumen"), ""), comfortable, "a look that says nothing leaves it");
    assert_eq!(spacing_of(experience("compact"), ""), ("compact".to_owned(), 12), "a quarter off");
    assert_eq!(spacing_of(experience("stage"), ""), comfortable);
    // The profile's own spacing wins over the look's.
    assert_eq!(spacing_of(experience("compact"), "spacious"), ("spacious".to_owned(), 20), "a quarter more");
    assert_eq!(spacing_of(experience("compact"), "comfortable"), comfortable);
    assert_eq!(spacing_of(experience("lumen"), "compact"), ("compact".to_owned(), 12));
    assert_eq!(spacing_of(experience("compact"), "huge"), ("compact".to_owned(), 12), "what isn't a density is passed over");
}

// LAY-088: a required look is the only one offered.

#[test]
fn a_required_look_is_the_only_one_offered() {
    let required = |experience: &str| Requirement { experience: experience.into(), ..Requirement::default() };
    let policy = ExperiencePolicy {
        allowed: vec!["lumen".into(), "paper".into(), "rail".into()],
        required: Some(RequiredPolicy {
            everyone: Some(required("rail")),
            kids: Some(required("paper")),
            profiles: BTreeMap::from([("7".to_owned(), required("classic"))]),
        }),
        ..ExperiencePolicy::default()
    };
    let offered = |profile: &str, kids: bool| policy.options(profile, kids).into_iter().map(|o| o.value).collect::<Vec<_>>();
    assert_eq!(offered("1", false), ["rail"], "everyone's");
    assert_eq!(offered("1", true), ["paper"], "a child's, which is more specific");
    assert_eq!(offered("7", true), ["classic"], "a profile's, which is most specific, though it isn't among the allowed");
    let label = &policy.options("1", false)[0];
    assert_eq!((label.value.as_str(), label.label.as_str()), ("rail", experience("rail").unwrap().name.as_str()));
    // Nothing required of them: what is allowed.
    let free = ExperiencePolicy { required: Some(RequiredPolicy::default()), ..policy.clone() };
    assert_eq!(free.options("1", false).into_iter().map(|o| o.value).collect::<Vec<_>>(), ["lumen", "rail", "paper"]);
    // A required look that is gone is passed over, as the choice passes it over.
    let gone =
        ExperiencePolicy { required: Some(RequiredPolicy { everyone: Some(required("vanished")), ..RequiredPolicy::default() }), ..policy };
    assert_eq!(gone.options("1", false).len(), 3);
    assert_eq!(gone.choose("", "paper", "web"), "paper");
    // And what is required is what is chosen, whatever the profile asked for.
    let (look, _) = RequiredPolicy { everyone: Some(required("rail")), ..RequiredPolicy::default() }.resolve("1", false);
    assert_eq!(ExperiencePolicy::default().choose(&look.unwrap().value, "paper", "web"), "rail");
}
