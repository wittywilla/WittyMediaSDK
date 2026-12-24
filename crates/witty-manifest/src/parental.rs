// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's parental switches, over its manifest's types: what `witty check` finds wrong, and the
//! manifest as a person gets it. What guards what is [`witty_doc::parental`]'s to say, which the
//! module's runtime asks too.

use crate::Manifest;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
pub use witty_doc::parental::{FIELD, KINDS, Limits, Part, ROUTE_FIELD, Screens, Switches, kind_group, kinds_off};

/// Something wrong with how a module uses its switches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// A `parental` that names no switch of `declares.parental`.
    Unknown {
        /// The file it is in.
        file: String,
        /// Where in it, as a JSON pointer.
        at: String,
        /// What it says.
        said: String,
    },
    /// A switch nothing has.
    GuardsNothing {
        /// Its place in `declares.parental`.
        place: usize,
        /// Its id.
        id: String,
    },
    /// A source, command or route only guarded things use, which isn't guarded as they are.
    Unguarded {
        /// What it is.
        part: Part,
        /// Its name.
        name: String,
        /// The switches all its users have.
        switches: Switches,
        /// Who uses it.
        users: Vec<String>,
    },
}

/// [`witty_doc::parental::Guards`], read from a [`Manifest`].
#[derive(Debug, Clone, Default)]
pub struct Guards(witty_doc::parental::Guards);

impl std::ops::Deref for Guards {
    type Target = witty_doc::parental::Guards;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Guards {
    /// Reads what guards what, from the manifest, the routes document and the screens files.
    pub fn new(m: &Manifest, routes: Option<&witty_doc::Doc>, screens: &[Screens]) -> Self {
        let manifest = serde_json::to_value(m).expect("a manifest is JSON");
        let ops = routes.map(|d| d.ops.as_slice()).unwrap_or_default().iter().map(|o| (o.id.as_str(), o.ext.get(ROUTE_FIELD)));
        Self(witty_doc::parental::Guards::new(&manifest, ops, screens))
    }

    /// The manifest as a person with these limits gets it: what is guarded is in no list.
    pub fn manifest_for(&self, m: &Manifest, limits: Option<&Limits>) -> Manifest {
        let mut m = m.clone();
        let shown = |part: Part, name: &str| !self.hidden(part, name, limits);
        m.views.retain(|name, _| shown(Part::View, name));
        m.extends.menus.retain(|x| shown(Part::Menu, &x.id));
        m.extends.actions.retain(|x| shown(Part::Action, &x.id));
        m.extends.player_controls.retain(|x| shown(Part::PlayerControl, &x.id));
        m.settings_pages.retain(|x| shown(Part::SettingsPage, &x.id));
        let mut i = 0;
        m.extends.players.retain(|_| (shown(Part::Player, &i.to_string()), i += 1).0);
        let mut i = 0;
        m.extends.readers.retain(|_| (shown(Part::Reader, &i.to_string()), i += 1).0);
        if !shown(Part::Visualizer, "") {
            m.extends.visualizer = None;
        }
        m
    }
}

/// The screens files of a module in `dir`: what `ui.documents` names, or `screens.json`. One that
/// can't be read or isn't JSON is left out here; `witty check` and the host refuse it themselves.
pub fn screens(dir: &std::path::Path, m: &Manifest) -> Vec<Screens> {
    let names: Vec<String> = match m.ui.documents.is_empty() {
        true => vec!["screens.json".to_owned()],
        false => m.ui.documents.iter().flat_map(|p| crate::check::files(dir, p)).collect(),
    };
    names
        .into_iter()
        .filter_map(|n| Some((serde_json::from_str(&std::fs::read_to_string(dir.join(&n)).ok()?).ok()?, n)))
        .map(|(v, n)| (n, v))
        .collect()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = (usize, &'a Value)> {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate()
}

/// Every string anywhere in a value, under its key.
fn strings<'a>(v: &'a Value, key: &'a str, into: &mut BTreeSet<(&'a str, &'a str)>) {
    match v {
        Value::String(s) => drop(into.insert((key, s))),
        Value::Array(a) => a.iter().for_each(|x| strings(x, key, into)),
        Value::Object(o) => o.iter().for_each(|(k, x)| strings(x, k, into)),
        _ => {}
    }
}

/// What is wrong with how a module uses its switches.
pub fn findings(m: &Manifest, routes: Option<&witty_doc::Doc>, screens: &[Screens]) -> Vec<Finding> {
    let g = Guards::new(m, routes, screens);
    let mut found = Vec::new();
    let mut used = BTreeSet::new();
    let mut said = |file: &str, at: String, v: &str| {
        if v.is_empty() {
            return None;
        }
        used.insert(v.to_owned());
        (!g.declared().iter().any(|d| d == v)).then(|| Finding::Unknown { file: file.to_owned(), at, said: v.to_owned() })
    };
    let e = &m.extends;
    for (name, v) in &m.views {
        found.extend(said(crate::FILE, format!("/views/{name}/parental"), &v.parental));
    }
    for (key, entries) in [("menus", &e.menus), ("actions", &e.actions), ("playerControls", &e.player_controls)] {
        for (i, x) in entries.iter().enumerate() {
            found.extend(said(crate::FILE, format!("/extends/{key}/{i}/parental"), &x.parental));
        }
    }
    for (key, entries) in [("players", &e.players), ("readers", &e.readers)] {
        for (i, x) in entries.iter().enumerate() {
            found.extend(said(crate::FILE, format!("/extends/{key}/{i}/parental"), &x.parental));
        }
    }
    for (i, p) in m.settings_pages.iter().enumerate() {
        found.extend(said(crate::FILE, format!("/settingsPages/{i}/parental"), &p.parental));
    }
    if let Some(v) = &e.visualizer {
        found.extend(said(crate::FILE, "/extends/visualizer/parental".into(), &v.parental));
    }
    for op in routes.map(|d| d.ops.as_slice()).unwrap_or_default() {
        if let Some(v) = op.ext.get(ROUTE_FIELD) {
            let at = format!("/paths/{}/{}/{ROUTE_FIELD}", op.path.replace('~', "~0").replace('/', "~1"), op.method.to_lowercase());
            let name = v.as_str().filter(|s| !s.is_empty()).map_or_else(|| v.to_string(), str::to_owned);
            found.extend(said(&m.routes, at, &name));
        }
    }
    for (file, s) in screens {
        for key in ["pages", "sources", "commands", "navigation", "settings", "inserts"] {
            for (i, x) in list(s, key) {
                found.extend(said(file, format!("/{key}/{i}/{FIELD}"), text(x, FIELD)));
            }
        }
        for (i, w) in list(s, "worlds") {
            for (j, x) in list(w, "menu") {
                found.extend(said(file, format!("/worlds/{i}/menu/{j}/{FIELD}"), text(x, FIELD)));
            }
        }
    }
    for (place, id) in g.declared().iter().enumerate() {
        if !used.contains(id) {
            found.push(Finding::GuardsNothing { place, id: id.clone() });
        }
    }
    found.extend(unguarded(&g, m, screens));
    found
}

/// Sources, commands and routes that only guarded things use, and that aren't guarded as they
/// are: each can still be asked for by itself.
fn unguarded(g: &Guards, m: &Manifest, screens: &[Screens]) -> Vec<Finding> {
    // Who uses each thing: a name for the message, and what guards the user.
    let mut users: BTreeMap<(Part, String), Vec<(String, Switches)>> = BTreeMap::new();
    for (_, s) in screens {
        let components: BTreeMap<&str, &Value> = list(s, "components").map(|(_, c)| (text(c, "type"), &c["section"])).collect();
        let mut holders: Vec<(String, Switches, &Value)> =
            list(s, "pages").map(|(_, p)| (format!("page {}", text(p, "id")), g.of(Part::Page, text(p, "id")), p)).collect();
        holders.extend(list(s, "inserts").map(|(i, x)| {
            let said = Some(text(x, FIELD)).filter(|v| !v.is_empty()).map(str::to_owned);
            (format!("insert {i} on {}", text(x, "page")), said.into_iter().collect(), &x["section"])
        }));
        for (name, switches, value) in holders {
            let mut seen = BTreeSet::new();
            let mut todo = vec![value];
            while let Some(v) = todo.pop() {
                let mut found = BTreeSet::new();
                strings(v, "", &mut found);
                for (key, s) in found {
                    let part = match key {
                        "type" => Part::Source,
                        "op" | "dismissOp" => Part::Command,
                        "component" => {
                            if let Some(c) = components.get(s).filter(|_| seen.insert((Part::View, s.to_owned()))) {
                                todo.push(c);
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    if seen.insert((part, s.to_owned())) {
                        users.entry((part, s.to_owned())).or_default().push((name.clone(), switches.clone()));
                    }
                }
            }
        }
        for (_, c) in list(s, "commands") {
            let user = (format!("command {}", text(c, "op")), said_by_command(text(c, "op"), screens));
            users.entry((Part::Route, text(c, "call").to_owned())).or_default().push(user);
        }
    }
    let e = &m.extends;
    for entries in [&e.menus, &e.actions, &e.player_controls] {
        for x in entries {
            let Some(call) = &x.run.call else { continue };
            let own = Some(x.parental.clone()).filter(|v| !v.is_empty()).into_iter().collect();
            users.entry((Part::Route, call.clone())).or_default().push((format!("entry {}", x.id), own));
        }
    }
    for (i, x) in e.players.iter().enumerate().filter(|(_, x)| !x.stream.is_empty()) {
        let mut own = g.of(Part::View, &x.view);
        own.extend(Some(x.parental.clone()).filter(|v| !v.is_empty()));
        users.entry((Part::Route, x.stream.clone())).or_default().push((format!("player {i}"), own));
    }
    let mine = |part: Part, name: &str| match part {
        Part::Source => screens.iter().any(|(_, s)| list(s, "sources").any(|(_, x)| text(x, "type") == name)),
        Part::Command => screens.iter().any(|(_, s)| list(s, "commands").any(|(_, x)| text(x, "op") == name)),
        _ => !name.is_empty(),
    };
    users
        .into_iter()
        .filter(|((part, name), _)| mine(*part, name))
        .filter_map(|((part, name), users)| {
            let mut all = users.iter().map(|u| u.1.clone());
            let common = all.next()?;
            let common = all.fold(common, |a, b| a.intersection(&b).cloned().collect());
            let own = g.of(part, &name);
            (!common.is_empty() && own.is_disjoint(&common)).then(|| Finding::Unguarded {
                part,
                name,
                switches: common,
                users: users.into_iter().map(|u| u.0).collect(),
            })
        })
        .collect()
}

/// What a command says itself, without what it takes over from its route.
fn said_by_command(op: &str, screens: &[Screens]) -> Switches {
    screens
        .iter()
        .flat_map(|(_, s)| list(s, "commands"))
        .filter(|(_, c)| text(c, "op") == op && !text(c, FIELD).is_empty())
        .map(|(_, c)| text(c, FIELD).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "id": "tv",
            "declares": {"parental": [{"id": "dvr", "label": "Recording"}]},
            "views": {"watch": {"root": "w"}, "record": {"root": "r", "parental": "dvr", "fallback": "record-tv"}},
            "extends": {
                "menus": [{"id": "rec", "label": "Recordings", "menu": "add", "run": {"page": "recordings"}},
                          {"id": "guide", "label": "Guide", "menu": "add", "run": {"page": "guide"}}],
                "players": [{"mediaKinds": ["movie"], "view": "record"}, {"mediaKinds": ["movie"], "view": "watch"}]
            }
        }))
        .unwrap()
    }

    fn screens() -> Value {
        json!({
            "pages": [
                {"id": "recordings", "parental": "dvr", "sections": [{"component": "Shelf", "source": {"type": "tv.recordings"}}]},
                {"id": "guide", "sections": [
                    {"component": "Button", "props": {"action": {"type": "navigate", "to": "/tv/recordings"}}},
                    {"component": "Button", "props": {"op": "tv:record"}},
                    {"component": "TimeGrid", "props": {"actions": [{"op": "tv:record"}, {"op": "tv:tune"}]}}
                ]}
            ],
            "sources": [{"type": "tv.recordings", "parental": "dvr"}],
            "commands": [{"op": "tv:record", "parental": "dvr"}, {"op": "tv:tune"}],
            "inserts": [{"page": "home", "section": {"component": "Shelf", "source": {"type": "tv.recordings"}}}],
            "navigation": [{"id": "tv-rec", "type": "page", "page": "recordings"}],
            "routes": [{"pattern": "/tv/recordings", "page": "recordings"}]
        })
    }

    /// `"fallback": false` is a view without a page for other programs, not a page with no name.
    #[test]
    fn a_view_without_a_fallback_guards_only_itself_and_what_opens_it() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "tv",
            "declares": {"parental": [{"id": "dvr", "label": "Recording"}, {"id": "keys", "label": "Keys"}]},
            "views": {"record": {"root": "r", "parental": "dvr", "fallback": false}, "watch": {"root": "w", "fallback": "live"}},
            "settingsPages": [{"id": "plain", "label": "Plain"}, {"id": "keys", "label": "Keys", "parental": "keys"}],
            "extends": {
                "menus": [{"id": "refresh", "label": "Refresh", "menu": "add", "run": {"call": "refresh"}},
                          {"id": "rec", "label": "Record", "menu": "add", "run": {"view": "record"}}],
                "actions": [{"id": "tune", "label": "Tune", "run": {"call": "tune"}}],
                "playerControls": [{"id": "next", "label": "Next", "run": {"call": "next"}}],
                "players": [{"mediaKinds": ["movie"], "view": "record"}, {"mediaKinds": ["movie"], "view": "watch"}]
            }
        }))
        .unwrap();
        let g = Guards::new(&m, None, &[]);
        let off = Limits { switches: vec!["tv.dvr".into()], ..Limits::default() };
        // Someone whose limits aren't known has every switch off, and only the switches count.
        for limits in [Some(&off), None] {
            for (part, name) in [(Part::View, "record"), (Part::Menu, "rec"), (Part::Player, "0")] {
                assert!(g.hidden(part, name, limits), "{part:?} {name} opens the guarded view");
            }
            for (part, name) in [
                (Part::SettingsPage, "plain"),
                (Part::Menu, "refresh"),
                (Part::Action, "tune"),
                (Part::PlayerControl, "next"),
                (Part::Player, "1"),
                (Part::View, "watch"),
                (Part::Page, ""),
            ] {
                assert!(!g.hidden(part, name, limits), "{part:?} {name} has nothing to do with it");
            }
        }
        assert!(!g.hidden(Part::SettingsPage, "keys", Some(&off)), "its own switch is on");
        assert!(g.hidden(Part::SettingsPage, "keys", None), "its own switch still counts");
    }

    fn guards() -> Guards {
        Guards::new(&manifest(), None, &[("screens.json".into(), screens())])
    }

    const SAM: &[&str] = &["tv.dvr"];

    fn off(l: &[&str]) -> Limits {
        Limits { switches: l.iter().map(|s| (*s).to_owned()).collect(), kinds_off: Vec::new() }
    }

    fn kinds(l: &[&str]) -> Limits {
        Limits { switches: Vec::new(), kinds_off: l.iter().map(|s| (*s).to_owned()).collect() }
    }

    fn for_kinds() -> Manifest {
        serde_json::from_value(json!({
            "id": "tv",
            "views": {"pad": {"root": "p"}, "watch": {"root": "w"}},
            "extends": {
                "menus": [{"id": "pads", "label": "Pads", "menu": "account", "kinds": ["games"], "run": {"page": "pads"}},
                          {"id": "both", "label": "Both", "menu": "account", "kinds": ["game", "movie"], "run": {"view": "watch"}},
                          {"id": "home", "label": "Home", "menu": "account", "run": {"page": "home"}}],
                "actions": [{"id": "go", "label": "Go", "on": "item", "kinds": ["game"], "run": {"call": "start"}}],
                "players": [{"mediaKinds": ["game"], "kinds": ["games"], "view": "pad"}, {"mediaKinds": ["movie"], "view": "watch"}],
                "readers": [{"formats": ["epub"], "kinds": ["books"], "view": "watch"}]
            }
        }))
        .unwrap()
    }

    #[test]
    fn what_is_for_kinds_that_are_off_goes_and_so_does_what_only_it_opens() {
        let g = Guards::new(&for_kinds(), None, &[]);
        let none = kinds(&["game"]);
        let m = g.manifest_for(&for_kinds(), Some(&none));
        assert_eq!(m.extends.menus.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["both", "home"]);
        assert!(m.extends.actions.is_empty());
        assert_eq!(m.extends.players.len(), 1);
        assert_eq!(m.extends.readers.len(), 1);
        assert_eq!(m.views.keys().collect::<Vec<_>>(), ["watch"]);
        for (part, name) in [(Part::Page, "pads"), (Part::Route, "start"), (Part::View, "pad"), (Part::Player, "0")] {
            assert!(g.hidden(part, name, Some(&none)), "{name}");
            assert!(!g.hidden(part, name, Some(&kinds(&["video", "read"]))), "{name}");
        }
    }

    #[test]
    fn every_kind_has_to_be_off_and_what_anybody_opens_stays() {
        let g = Guards::new(&for_kinds(), None, &[]);
        assert!(!g.hidden(Part::Menu, "both", Some(&kinds(&["game"]))));
        assert!(g.hidden(Part::Menu, "both", Some(&kinds(&["game", "video"]))));
        // The view is also a player's with no kinds, so it isn't only for some.
        assert!(!g.hidden(Part::View, "watch", Some(&kinds(&["game", "video", "read"]))));
        assert!(!g.hidden(Part::Page, "home", Some(&kinds(&["game"]))));
    }

    #[test]
    fn limits_nobody_knows_leave_out_what_is_for_kinds() {
        let g = Guards::new(&for_kinds(), None, &[]);
        assert!(g.hidden(Part::Menu, "pads", None) && g.hidden(Part::Reader, "0", None) && !g.hidden(Part::Menu, "home", None));
    }

    #[test]
    fn a_kind_no_profile_switch_is_about_does_not_keep_a_game_for_those_with_games_off() {
        assert!(kinds_off(["rigs", "games"], Some(&kinds(&["game"]))));
        assert!(!kinds_off(["rigs"], Some(&kinds(&["game"]))) && kinds_off(["rigs"], None));
        let m = json!({"id": "r", "extends": {"players": [{"mediaKinds": ["game"], "kinds": ["rig"], "view": "play"}]}});
        let m: Manifest = serde_json::from_value(m).unwrap();
        assert!(Guards::new(&m, None, &[]).hidden(Part::Player, "0", Some(&kinds(&["game"]))));
    }

    #[test]
    fn what_is_off_is_in_no_list() {
        let (g, sam) = (guards(), off(SAM));
        let m = g.manifest_for(&manifest(), Some(&sam));
        assert_eq!(m.views.keys().collect::<Vec<_>>(), ["watch"]);
        assert_eq!(m.extends.menus.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["guide"]);
        assert_eq!(m.extends.players.len(), 1);
        let s = g.screens_for(&screens(), Some(&sam));
        assert_eq!(s["pages"].as_array().unwrap().len(), 1);
        let sections = &s["pages"][0]["sections"];
        assert_eq!(sections.as_array().unwrap().len(), 1, "the link and the button are gone");
        assert_eq!(sections[0]["props"]["actions"], json!([{"op": "tv:tune"}]));
        for key in ["sources", "inserts", "navigation", "routes"] {
            assert_eq!(s[key], json!([]), "{key}");
        }
        assert!(g.hidden(Part::Page, "record-tv", Some(&sam)), "a view's TV page goes with it");
    }

    #[test]
    fn with_the_switch_on_everything_is_there() {
        let (g, ada) = (guards(), off(&[]));
        assert_eq!(g.manifest_for(&manifest(), Some(&ada)), manifest());
        assert_eq!(g.screens_for(&screens(), Some(&ada)), screens());
    }

    #[test]
    fn limits_nobody_knows_and_switches_nobody_has_are_off() {
        let g = guards();
        assert!(g.hidden(Part::View, "record", None) && !g.hidden(Part::View, "watch", None));
        let mut m = manifest();
        m.views.get_mut("watch").unwrap().parental = "typo".into();
        assert!(Guards::new(&m, None, &[]).hidden(Part::View, "watch", Some(&off(&[]))));
    }

    #[test]
    fn a_module_with_no_switches_is_as_it_was() {
        let m: Manifest = serde_json::from_value(json!({"id": "tv", "views": {"watch": {"root": "w"}}})).unwrap();
        let g = Guards::new(&m, None, &[]);
        assert!(g.is_empty() && findings(&m, None, &[]).is_empty());
        assert_eq!(g.manifest_for(&m, None), m);
    }

    #[test]
    fn finds_a_wrong_id_an_idle_switch_and_an_open_source() {
        let mut m = manifest();
        m.declares.parental.push(crate::Named { id: "idle".into(), label: "Idle".into(), ..Default::default() });
        m.views.get_mut("watch").unwrap().parental = "typo".into();
        let mut s = screens();
        s["sources"][0].as_object_mut().unwrap().remove("parental");
        s["inserts"] = json!([]);
        let found = findings(&m, None, &[("screens.json".into(), s)]);
        assert!(found.iter().any(|f| matches!(f, Finding::Unknown { said, .. } if said == "typo")), "{found:?}");
        assert!(found.iter().any(|f| matches!(f, Finding::GuardsNothing { id, .. } if id == "idle")), "{found:?}");
        assert!(
            found.iter().any(|f| matches!(f, Finding::Unguarded { part: Part::Source, name, users, .. } if name == "tv.recordings" && users == &["page recordings"])),
            "{found:?}"
        );
    }
}
