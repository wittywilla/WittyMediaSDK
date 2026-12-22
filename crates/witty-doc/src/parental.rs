// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module's parental switches (`declares.parental`) guard, read from the module's own files
//! as JSON. A host asks [`Guards`] before it shows, lists, signs or passes on anything of the
//! module's for a person, and the module's runtime asks it again. It is here, where both link it,
//! so the two can't drift apart.
//!
//! Everything here fails closed. A person whose limits aren't known has every switch off, and so
//! has a switch that `declares.parental` doesn't have. A call with no person isn't a person's, and
//! nobody asks about it.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PARENTAL: &str = "parental";

/// The operations a book reader's host calls (`extends.readers[].book`).
const BOOK_OPERATIONS: [&str; 4] = ["readerInfo", "readerPage", "readerChapter", "readerSearch"];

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

/// What every part of a module is guarded by.
#[derive(Debug, Clone, Default)]
pub struct Guards {
    module: String,
    declared: Vec<String>,
    parts: BTreeMap<(Part, String), Switches>,
    open_players: Vec<String>,
    book_readers: Vec<String>,
    /// The paths of the screens file's routes, with the page each opens.
    paths: Vec<(String, String)>,
}

/// One screens file: its name in the module, and what it says.
pub type Screens = (String, Value);

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = (usize, &'a Value)> {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate()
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
    /// Reads what guards what: `manifest` is `witty.json` as it is, `ops` each operation of the
    /// routes document with its `x-witty-parental`, and `screens` the screens files. The host and
    /// the module's runtime both read it here, so they refuse the same things.
    pub fn new<'a>(manifest: &Value, ops: impl IntoIterator<Item = (&'a str, Option<&'a Value>)>, screens: &[Screens]) -> Self {
        let m = manifest;
        let mut g = Self {
            module: text(m, "id").to_owned(),
            declared: list(&m["declares"], PARENTAL).map(|(_, n)| text(n, "id").to_owned()).collect(),
            ..Self::default()
        };
        let views: Vec<(&String, &Value)> = m["views"].as_object().into_iter().flatten().collect();
        let e = &m["extends"];
        let entries = [(Part::Menu, "menus"), (Part::Action, "actions"), (Part::PlayerControl, "playerControls")];
        let openers = [(Part::Player, "players"), (Part::Reader, "readers")];
        // What each thing says itself.
        for (name, v) in &views {
            g.say(Part::View, name, text(v, FIELD));
        }
        for (id, said) in ops {
            if let Some(v) = said {
                // One that isn't a name is a switch nobody has, so the route is shut.
                g.say(Part::Route, id, v.as_str().filter(|s| !s.is_empty()).unwrap_or("?"));
            }
        }
        for (part, key) in entries {
            for (_, x) in list(e, key) {
                g.say(part, text(x, "id"), text(x, FIELD));
            }
        }
        for (part, key) in openers {
            for (i, x) in list(e, key) {
                g.say(part, &i.to_string(), text(x, FIELD));
            }
        }
        g.open_players = list(e, "players").filter(|(_, x)| x["open"] == true).map(|(i, _)| i.to_string()).collect();
        g.book_readers = list(e, "readers").filter(|(_, x)| x["book"] == true).map(|(i, _)| i.to_string()).collect();
        for (_, p) in list(m, "settingsPages") {
            g.say(Part::SettingsPage, text(p, "id"), text(p, FIELD));
        }
        g.say(Part::Visualizer, "", text(&e["visualizer"], FIELD));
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
        for (name, v) in &views {
            g.take(Part::Page, text(v, "fallback"), Part::View, name);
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
        for (part, key) in entries {
            for (_, x) in list(e, key) {
                for (of, run) in [(Part::Route, "call"), (Part::Page, "page"), (Part::View, "view")] {
                    g.take(part, text(x, "id"), of, text(&x["run"], run));
                }
            }
        }
        for (part, key) in openers {
            for (i, x) in list(e, key) {
                g.take(part, &i.to_string(), Part::View, text(x, "view"));
                g.take(part, &i.to_string(), Part::Route, text(x, "stream"));
            }
        }
        for (_, p) in list(m, "settingsPages") {
            g.take(Part::SettingsPage, text(p, "id"), Part::Page, text(p, "launch"));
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

    /// The switches `declares.parental` lists.
    pub fn declared(&self) -> &[String] {
        &self.declared
    }

    /// Whether the app's player may ask the module what to play (`playOpen`) for nobody of these
    /// limits: every `open: true` player is left out.
    pub fn play_hidden(&self, limits: Option<&[String]>) -> bool {
        !self.open_players.is_empty() && self.open_players.iter().all(|i| self.hidden(Part::Player, i, limits))
    }

    /// Whether an operation is off: its own switch, or, for one of a book reader's four, every
    /// `book: true` reader being left out.
    pub fn operation_hidden(&self, id: &str, limits: Option<&[String]>) -> bool {
        self.hidden(Part::Route, id, limits)
            || (BOOK_OPERATIONS.contains(&id)
                && !self.book_readers.is_empty()
                && self.book_readers.iter().all(|i| self.hidden(Part::Reader, i, limits)))
    }

    /// Whether one of the module's switches is off for these limits, whatever it guards.
    pub fn any_switch_off(&self, limits: Option<&[String]>) -> bool {
        self.any_off(&self.declared.iter().cloned().collect(), limits)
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
                    "view" => {
                        s.strip_prefix(&self.module).and_then(|s| s.strip_prefix('.')).is_some_and(|n| self.hidden(Part::View, n, limits))
                    }
                    "page" => gone(Part::Page),
                    "to" => gone(Part::Page) || self.page_at(s).is_some_and(|p| self.hidden(Part::Page, &p, limits)),
                    _ => false,
                }
            }
            _ => false,
        })
    }
}
