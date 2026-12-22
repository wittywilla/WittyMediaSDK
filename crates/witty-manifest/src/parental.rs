// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module's parental switches (`declares.parental`) guard: `parental` in `witty.json` and the
//! screens file, and `x-witty-parental` on a route. A host asks [`Guards`] before it shows, lists,
//! signs or passes on anything of the module's for a person.
//!
//! Everything here fails closed. A person whose limits aren't known has every switch off, and so
//! has a switch that `declares.parental` doesn't have. A call with no person isn't a person's, and
//! a host doesn't ask about it.

use crate::Manifest;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The field of `witty.json` and of a screens file.
pub const FIELD: &str = "parental";

/// The field of a route in the routes document.
pub const ROUTE_FIELD: &str = "x-witty-parental";

/// The switches that guard one thing. Empty: it isn't guarded.
pub type Switches = BTreeSet<String>;

/// A kind of thing that can be guarded, and what its name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// A view, by its name in `views`.
    View,
    /// A page of the screens file, by its id.
    Page,
    /// A data source, by its type, `<module>.<name>`.
    Source,
    /// A page command, by its op, `<module>:<name>`.
    Command,
    /// A route, by its operationId.
    Route,
    /// An entry of `extends.menus`, by its id.
    Menu,
    /// An entry of `extends.actions`, by its id.
    Action,
    /// An entry of `extends.playerControls`, by its id.
    PlayerControl,
    /// An entry of `extends.players`, by its place in the list, from 0.
    Player,
    /// An entry of `extends.readers`, by its place in the list, from 0.
    Reader,
    /// A settings page of `witty.json`'s `settingsPages`, by its id.
    SettingsPage,
    /// A settings page of the screens file, by its id.
    ScreenSettings,
    /// A menu entry of the screens file's `navigation`, by its id.
    Navigation,
    /// The files of `extends.visualizer`; the name is empty.
    Visualizer,
}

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

/// What every part of a module is guarded by.
#[derive(Debug, Clone, Default)]
pub struct Guards {
    module: String,
    declared: Vec<String>,
    parts: BTreeMap<(Part, String), Switches>,
    /// The paths of the screens file's routes, with the page each opens.
    paths: Vec<(String, String)>,
}

/// One screens file: its name in the module, and what it says.
pub type Screens = (String, Value);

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

/// Whether a path is one a route's pattern takes: `{name}` takes any one part.
fn fits(pattern: &str, path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let (mut a, mut b) = (pattern.split('/'), path.split('/'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(t), Some(v)) if t == v || (t.starts_with('{') && !v.is_empty()) => {}
            _ => return false,
        }
    }
}

impl Guards {
    /// Reads what guards what, from the manifest, the routes document and the screens files.
    pub fn new(m: &Manifest, routes: Option<&witty_doc::Doc>, screens: &[Screens]) -> Self {
        let mut g = Self { module: m.id.clone(), declared: m.declares.parental.iter().map(|n| n.id.clone()).collect(), ..Self::default() };
        // What each thing says itself.
        for (name, v) in &m.views {
            g.say(Part::View, name, &v.parental);
        }
        for op in routes.map(|d| d.ops.as_slice()).unwrap_or_default() {
            if let Some(v) = op.ext.get(ROUTE_FIELD) {
                // One that isn't a name is a switch nobody has, so the route is shut.
                g.say(Part::Route, &op.id, v.as_str().filter(|s| !s.is_empty()).unwrap_or("?"));
            }
        }
        let e = &m.extends;
        for (part, entries) in [(Part::Menu, &e.menus), (Part::Action, &e.actions), (Part::PlayerControl, &e.player_controls)] {
            for x in entries {
                g.say(part, &x.id, &x.parental);
            }
        }
        for (part, entries) in [(Part::Player, &e.players), (Part::Reader, &e.readers)] {
            for (i, x) in entries.iter().enumerate() {
                g.say(part, &i.to_string(), &x.parental);
            }
        }
        for p in &m.settings_pages {
            g.say(Part::SettingsPage, &p.id, &p.parental);
        }
        if let Some(v) = &e.visualizer {
            g.say(Part::Visualizer, "", &v.parental);
        }
        for (_, s) in screens {
            for (part, key, id) in [
                (Part::Page, "pages", "id"),
                (Part::Source, "sources", "type"),
                (Part::Command, "commands", "op"),
                (Part::Navigation, "navigation", "id"),
                (Part::ScreenSettings, "settings", "id"),
            ] {
                for (_, x) in list(s, key) {
                    g.say(part, text(x, id), text(x, FIELD));
                }
            }
            g.paths.extend(list(s, "routes").map(|(_, r)| (text(r, "pattern").to_owned(), text(r, "page").to_owned())));
        }
        // What a thing takes over from what it opens or calls.
        for (name, v) in &m.views {
            if let Some(page) = v.fallback.as_str() {
                g.take(Part::Page, page, Part::View, name);
            }
        }
        for (_, s) in screens {
            for (_, c) in list(s, "commands") {
                g.take(Part::Command, text(c, "op"), Part::Route, text(c, "call"));
            }
            for (_, n) in list(s, "navigation") {
                g.take(Part::Navigation, text(n, "id"), Part::Page, text(n, "page"));
                if let Some(page) = g.page_at(text(n, "route")) {
                    g.take(Part::Navigation, text(n, "id"), Part::Page, &page);
                }
            }
        }
        for (part, entries) in [(Part::Menu, &e.menus), (Part::Action, &e.actions), (Part::PlayerControl, &e.player_controls)] {
            for x in entries {
                for (of, name) in [(Part::Route, &x.run.call), (Part::Page, &x.run.page), (Part::View, &x.run.view)] {
                    if let Some(name) = name {
                        g.take(part, &x.id, of, name);
                    }
                }
            }
        }
        for (part, entries) in [(Part::Player, &e.players), (Part::Reader, &e.readers)] {
            for (i, x) in entries.iter().enumerate() {
                g.take(part, &i.to_string(), Part::View, &x.view);
                g.take(part, &i.to_string(), Part::Route, &x.stream);
            }
        }
        for p in &m.settings_pages {
            g.take(Part::SettingsPage, &p.id, Part::Page, &p.launch);
        }
        g
    }

    fn say(&mut self, part: Part, name: &str, switch: &str) {
        if !switch.is_empty() {
            self.parts.entry((part, name.to_owned())).or_default().insert(switch.to_owned());
        }
    }

    fn take(&mut self, part: Part, name: &str, of: Part, from: &str) {
        if let Some(s) = self.parts.get(&(of, from.to_owned())).cloned() {
            self.parts.entry((part, name.to_owned())).or_default().extend(s);
        }
    }

    fn page_at(&self, path: &str) -> Option<String> {
        self.paths.iter().find(|(p, _)| !path.is_empty() && fits(p, path)).map(|(_, page)| page.clone())
    }

    /// Whether nothing of the module is guarded, so there is nothing to ask about.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The switches that guard a thing.
    pub fn of(&self, part: Part, name: &str) -> Switches {
        self.parts.get(&(part, name.to_owned())).cloned().unwrap_or_default()
    }

    /// Whether a thing is left out for a person whose `limits` are these (`Person.limits`: the
    /// switches off for them, as `<module>.<switch>`). `None` is a person whose limits the host
    /// doesn't know: everything guarded is left out. Don't ask for a call with no person.
    pub fn hidden(&self, part: Part, name: &str, limits: Option<&[String]>) -> bool {
        self.parts.get(&(part, name.to_owned())).is_some_and(|s| self.any_off(s, limits))
    }

    fn any_off(&self, switches: &Switches, limits: Option<&[String]>) -> bool {
        switches.iter().any(|s| {
            !self.declared.contains(s)
                || limits.is_none_or(|l| l.iter().any(|q| q.strip_prefix(&self.module).and_then(|q| q.strip_prefix('.')) == Some(s)))
        })
    }

    /// The manifest as a person with these limits gets it: what is guarded is in no list.
    pub fn manifest_for(&self, m: &Manifest, limits: Option<&[String]>) -> Manifest {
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

    /// A screens file as a person with these limits gets it: guarded pages, sources, commands, menu
    /// entries and settings are gone, and so is every section, button and action that leads to
    /// something guarded, wherever it is, on the module's pages or put on the server's.
    pub fn screens_for(&self, screens: &Value, limits: Option<&[String]>) -> Value {
        let mut s = screens.clone();
        let Some(file) = s.as_object_mut() else { return s };
        for (part, key, id) in [
            (Some(Part::Page), "pages", "id"),
            (Some(Part::Source), "sources", "type"),
            (Some(Part::Command), "commands", "op"),
            (Some(Part::Navigation), "navigation", "id"),
            (Some(Part::ScreenSettings), "settings", "id"),
            (None, "inserts", ""),
            (None, "presets", ""),
        ] {
            let Some(a) = file.get_mut(key).and_then(Value::as_array_mut) else { continue };
            a.retain(|x| match part {
                Some(part) => !self.hidden(part, text(x, id), limits),
                // A section put elsewhere goes when it says so itself, or shows something guarded.
                None => {
                    let said = Some(text(x, FIELD)).filter(|v| !v.is_empty()).map(|v| Switches::from([v.to_owned()]));
                    !said.is_some_and(|s| self.any_off(&s, limits)) && !self.leads(&x["section"], limits)
                }
            });
        }
        if let Some(a) = file.get_mut("routes").and_then(Value::as_array_mut) {
            a.retain(|r| !self.hidden(Part::Page, text(r, "page"), limits));
        }
        if file.get("corner").is_some_and(|c| self.leads(c, limits)) {
            file.remove("corner");
        }
        file.values_mut().for_each(|v| self.clean(v, limits));
        s
    }

    fn clean(&self, v: &mut Value, limits: Option<&[String]>) {
        match v {
            Value::Array(a) => {
                a.iter_mut().for_each(|x| self.clean(x, limits));
                a.retain(|x| !self.leads(x, limits));
            }
            Value::Object(o) => o.values_mut().for_each(|x| self.clean(x, limits)),
            _ => {}
        }
    }

    /// Whether a value itself names something guarded. What is in its lists is cleaned on its own.
    fn leads(&self, v: &Value, limits: Option<&[String]>) -> bool {
        let Some(o) = v.as_object() else { return false };
        o.iter().any(|(key, v)| match v {
            Value::Object(_) => self.leads(v, limits),
            Value::String(s) => {
                let gone = |part| self.hidden(part, s, limits);
                match key.as_str() {
                    "type" => gone(Part::Source),
                    "op" | "dismissOp" => gone(Part::Command),
                    "view" => s.strip_prefix(&self.module).and_then(|s| s.strip_prefix('.')).is_some_and(|n| self.hidden(Part::View, n, limits)),
                    "page" => gone(Part::Page),
                    "to" => gone(Part::Page) || self.page_at(s).is_some_and(|p| self.hidden(Part::Page, &p, limits)),
                    _ => false,
                }
            }
            _ => false,
        })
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
        (!g.declared.iter().any(|d| d == v)).then(|| Finding::Unknown { file: file.to_owned(), at, said: v.to_owned() })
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
    }
    for (place, id) in g.declared.iter().enumerate() {
        if !used.contains(id) {
            found.push(Finding::GuardsNothing { place, id: id.clone() });
        }
    }
    found.extend(g.unguarded(m, screens));
    found
}

impl Guards {
    /// Sources, commands and routes that only guarded things use, and that aren't guarded as they
    /// are: each can still be asked for by itself.
    fn unguarded(&self, m: &Manifest, screens: &[Screens]) -> Vec<Finding> {
        // Who uses each thing: a name for the message, and what guards the user.
        let mut users: BTreeMap<(Part, String), Vec<(String, Switches)>> = BTreeMap::new();
        for (_, s) in screens {
            let components: BTreeMap<&str, &Value> = list(s, "components").map(|(_, c)| (text(c, "type"), &c["section"])).collect();
            let mut holders: Vec<(String, Switches, &Value)> =
                list(s, "pages").map(|(_, p)| (format!("page {}", text(p, "id")), self.of(Part::Page, text(p, "id")), p)).collect();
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
            let mut own = self.of(Part::View, &x.view);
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
                let own = self.of(part, &name);
                (!common.is_empty() && own.is_disjoint(&common)).then(|| Finding::Unguarded {
                    part,
                    name,
                    switches: common,
                    users: users.into_iter().map(|u| u.0).collect(),
                })
            })
            .collect()
    }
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

    fn guards() -> Guards {
        Guards::new(&manifest(), None, &[("screens.json".into(), screens())])
    }

    const SAM: &[&str] = &["tv.dvr"];

    fn off(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| (*s).to_owned()).collect()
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
