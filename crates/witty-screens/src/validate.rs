// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The catalogue's rules for what people write: pages, menus, a profile's own arrangement and a
//! module's its screens file. The JSON Schemas say what fits; this says what makes sense, and how to
//! put right what doesn't.

use crate::catalogue::{
    self, CardStyleSpec, ComponentSpec, Lists, PropSpec, SourceSpec, catalogue, command, component, example_props, page_kind, stock_page,
};
use crate::module::{component_spec, expand_component, owns_id, placeholders};
use crate::{
    Condition, EnumOption, ModuleSet, ModuleUi, NavItem, Navigation, Page, PageRegions, Props, PropsExt, RegionPlacements, SETTINGS_SLOTS,
    Section, SettingRow, VERSION, module_of, valid_module_id,
};
use regex_lite::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use crate::rules::*;

mod worlds;

/// Checks a page against the catalogue and the modules in use. A section of a module that isn't
/// in use is a warning: it is left out until the module is back.
pub fn validate_page(p: &Page, modules: &ModuleSet) -> Vec<Issue> {
    Validator::new(&p.kind, modules, false).page(p)
}

/// Checks a menu. `page_exists` says whether there is a page with an ID.
pub fn validate_navigation(n: &Navigation, page_exists: &dyn Fn(&str) -> bool) -> Vec<Issue> {
    let none = ModuleSet::default();
    let mut v = Validator::new("custom", &none, false);
    if n.items.len() > limits::NAV_ITEMS {
        v.err(
            "/items",
            "Put less used entries behind a page of links.",
            format!("the navigation has at most {} entries", limits::NAV_ITEMS),
        );
    }
    v.nav_items(&n.items, "/items", page_exists);
    v.issues
}

/// Checks where the frame's regions are put: regions there are, in places they have, and the menu
/// always shown.
pub fn validate_placements(placements: &RegionPlacements, path: &str) -> Vec<Issue> {
    let none = ModuleSet::default();
    let mut v = Validator::new("custom", &none, false);
    let names: Vec<_> = lists().regions.iter().map(|r| r.id.clone()).collect();
    for (id, to) in placements {
        let Some(r) = lists().regions.iter().find(|r| r.id == *id) else {
            v.err(
                format!("{path}/{id}"),
                suggest(id, &names),
                format!("{id:?} is not a region of the shell; the regions are {}", names.join(", ")),
            );
            continue;
        };
        if !to.position.is_empty() && !r.positions.contains(&to.position) {
            v.err(
                format!("{path}/{id}/position"),
                format!("Choose one of {}.", r.positions.join(", ")),
                format!("the {} can't be at {:?}", r.label, to.position),
            );
        }
        if !to.style.is_empty() && !r.styles.contains(&to.style) {
            v.err(
                format!("{path}/{id}/style"),
                format!("Choose one of {}.", r.styles.join(", ")),
                format!("the {} has no style {:?}", r.label, to.style),
            );
        }
        if r.locked && to.visible == Some(false) {
            v.err(
                format!("{path}/{id}/visible"),
                "The way to Settings, to You and out of a screen can't be hidden.",
                format!("the {} can't be hidden", r.label),
            );
        }
    }
    v.issues
}

/// Checks a module's its screens file on its own. It may use the catalogue and what is its own, never
/// another module's, so it works wherever it is installed. `module` is the ID its manifest gives,
/// or "". `views` are the (name, title) of the views its manifest declares, which a NativeView may
/// name as `<module>.<name>`.
/// `library_kinds` are the kinds of library it declares.
pub fn validate_module(ui: &ModuleUi, module: &str, views: &[(String, String)], library_kinds: &[String]) -> Vec<Issue> {
    let own = ModuleSet::new(vec![ui.clone()])
        .with_views(&ui.module, views.iter().map(|(n, t)| (n, t)))
        .with_library_kinds(&ui.module, library_kinds);
    let mut v = Validator::new("custom", &own, true);
    v.module(ui, module);
    v.issues
}

/// Checks one value for a setting; the error says what it must be.
pub fn check_setting(r: &SettingRow, val: &Value) -> Result<(), String> {
    let key = &r.key;
    match r.kind.as_str() {
        "bool" if val.is_boolean() => Ok(()),
        "bool" => Err(format!("{key} is true or false")),
        "enum" if r.options.iter().any(|o| Some(o.value.as_str()) == val.as_str()) => Ok(()),
        "enum" => Err(format!("{key} is one of {}", choices(&r.options).join(", "))),
        "int" => {
            let n = whole(val).ok_or_else(|| format!("{key} is a whole number"))?;
            if r.min.is_some_and(|m| n < m) || r.max.is_some_and(|m| n > m) {
                let end = |m: Option<i64>| m.map_or("any".into(), |m| m.to_string());
                return Err(format!("{key} is between {} and {}", end(r.min), end(r.max)));
            }
            Ok(())
        }
        "colour" => {
            let s = val.as_str().ok_or_else(|| format!("{key} is a colour"))?;
            let hex = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
            hex.map(|_| ()).ok_or_else(|| format!("{key} is a colour such as #3a7bd5"))
        }
        "folder" => {
            let s = val.as_str().ok_or_else(|| format!("{key} is a folder"))?;
            let drive = |s: &str| {
                let b = s.as_bytes();
                b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
            };
            if s.chars().count() > 4096 || s.contains(['\0', '\n', '\r']) {
                Err(format!("{key} is one folder's path"))
            } else if s.is_empty() || s.starts_with('/') || drive(s) {
                Ok(())
            } else {
                Err(format!("{key} is a whole path, such as /srv/recordings"))
            }
        }
        "string" | "secret" => {
            let s = val.as_str().ok_or_else(|| format!("{key} is text"))?;
            let most = if r.max_length == 0 { 1000 } else { r.max_length };
            if s.chars().count() > most {
                return Err(format!("{key} is at most {most} characters"));
            }
            if r.multiline && r.kind == "string" {
                return if s.contains(['\0', '\x1b']) { Err(format!("{key} is plain text")) } else { Ok(()) };
            }
            if s.contains(['\0', '\x1b', '\n', '\r']) { Err(format!("{key} is one line of plain text")) } else { Ok(()) }
        }
        _ => Err(format!("{key} takes no value")),
    }
}

fn lists() -> &'static Lists {
    &catalogue().lists
}

fn whole(v: &Value) -> Option<i64> {
    v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)
}

fn choices(options: &[EnumOption]) -> Vec<String> {
    options.iter().map(|o| o.value.clone()).collect()
}

fn names<'a, T: 'a>(list: impl IntoIterator<Item = &'a T>, name: impl Fn(&'a T) -> &'a String) -> Vec<String> {
    list.into_iter().map(name).cloned().collect()
}

fn page_kinds() -> Vec<String> {
    names(&catalogue().page_kinds, |k| &k.kind)
}

fn or(first: String, second: impl Into<String>) -> String {
    if first.is_empty() { second.into() } else { first }
}

fn camel(s: &str) -> bool {
    s.len() <= 48 && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

fn pascal(s: &str) -> bool {
    s.len() <= 48 && s.starts_with(|c: char| c.is_ascii_uppercase()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The part of a name after its module, when it is this module's.
fn own_name<'n>(module: &str, name: &'n str) -> &'n str {
    name.strip_prefix(module).and_then(|r| r.strip_prefix('.')).unwrap_or("")
}

struct Validator<'m> {
    issues: Vec<Issue>,
    /// The kind of the page the sections are on.
    kind: String,
    /// What the module's own routes give the page, by name: `$key` for a route with `key` in its params.
    given: Vec<String>,
    modules: &'m ModuleSet,
    /// A module's own file: another module's component or source is an error in it.
    own: bool,
    count: usize,
}

impl<'m> Validator<'m> {
    fn new(kind: &str, modules: &'m ModuleSet, own: bool) -> Self {
        Self { issues: Vec::new(), kind: kind.into(), given: Vec::new(), modules, own, count: 0 }
    }

    fn add(&mut self, severity: Severity, path: impl Into<String>, fix: impl Into<String>, message: impl Into<String>) {
        self.issues.push(Issue { path: path.into(), severity, message: message.into(), fix: fix.into() });
    }

    fn err(&mut self, path: impl Into<String>, fix: impl Into<String>, message: impl Into<String>) {
        self.add(Severity::Error, path, fix, message);
    }

    fn warn(&mut self, path: impl Into<String>, fix: impl Into<String>, message: impl Into<String>) {
        self.add(Severity::Warning, path, fix, message);
    }

    /// Takes on the issues found in a part, with where the part is.
    fn take(&mut self, part: Vec<Issue>, path: &str) {
        self.issues.extend(part.into_iter().map(|i| Issue { path: format!("{path}{}", i.path), ..i }));
    }

    /// A name that must be one of a list; "" is fine.
    fn choice(&mut self, path: impl Into<String>, what: &str, value: &str, allowed: &[String]) {
        if !value.is_empty() && !allowed.iter().any(|a| a == value) {
            self.err(
                path,
                suggest(value, allowed),
                format!("{value:?} is not a choice for {what}; the choices are {}", allowed.join(", ")),
            );
        }
    }

    fn icon(&mut self, path: impl Into<String>, icon: &str) {
        if !icon.is_empty() && crate::catalogue::icon(icon).is_none() {
            let names: Vec<String> = catalogue().icons.icons.iter().map(|i| i.name.clone()).collect();
            self.err(path, suggest(icon, &names), format!("{icon:?} is not one of the built-in icons"));
        }
    }

    fn at_most(&mut self, path: impl Into<String>, what: &str, text: &str, most: usize) {
        if text.chars().count() > most {
            self.err(path, "Shorten it.", format!("{what} is at most {most} characters"));
        }
    }

    fn tv(&mut self, path: impl Into<String>, level: &str) {
        if !valid_tv(level) {
            self.err(path, "Use full, view or desktopOnly.", format!("{level:?} is not a television level"));
        }
    }

    fn frame(&mut self, path: impl Into<String>, frame: &str) {
        if !matches!(frame, "" | "app" | "fullscreen") {
            self.err(path, "Use app or fullscreen.", format!("{frame:?} is not a frame for a page"));
        }
    }

    fn component(&self, name: &str) -> Option<ComponentSpec> {
        if let Some(c) = self.modules.component(name) {
            return Some(component_spec(c));
        }
        let mut spec = component(name)?.clone();
        for view in spec.props.iter_mut().filter(|p| name == "NativeView" && p.name == "view") {
            view.options.extend(self.modules.views().iter().cloned());
        }
        Some(spec)
    }

    /// A component or source of a module that isn't in use.
    fn missing_module(&mut self, path: String, what: &str, name: &str) {
        let module = module_of(name);
        if self.own {
            let message = format!("{name:?} is another module's {what}: a module uses only its own, so it works wherever it is installed");
            self.err(path, "Use the catalogue's, or this module's own.", message);
        } else {
            let fix = format!("Install or turn on the {module} module, or choose something else.");
            self.warn(
                path,
                fix,
                format!("{name:?} is a {what} of the {module} module, which isn't in use: the section is left out until it is"),
            );
        }
    }

    fn page(mut self, p: &Page) -> Vec<Issue> {
        if !valid_id(&p.id) {
            let message =
                format!("a page's ID is lower-case letters, digits, - and _, starting with a letter, at most {} long", limits::ID);
            self.err("/id", "Use a short name such as family-night.", message);
        }
        let kind = page_kind(&p.kind);
        if kind.is_none() {
            let fix = match p.kind.as_str() {
                "settings" | "player" => {
                    "Settings and the player are the app's own screens, not pages. Link to Settings with a Button or a menu entry: \"native\": \"settings\".".into()
                }
                k => or(suggest(k, &page_kinds()), format!("The kinds are {}.", page_kinds().join(", "))),
            };
            self.err("/kind", fix, format!("{:?} is not a kind of page", p.kind));
        }
        if p.title.trim().is_empty() {
            self.err("/title", "Give the page a title; it is what the menu and the window show.", "a page needs a title");
        }
        self.at_most("/title", "a title", &p.title, 120);
        self.at_most("/description", "a description", &p.description, 500);
        self.icon("/icon", &p.icon);
        self.theme_scope("/scope", &p.scope);
        if !(0..=86400).contains(&p.ttl_seconds) {
            self.err("/ttlSeconds", "Use 0 for the default.", "ttlSeconds is between 0 and 86400");
        }
        if let (Some(m), Some(kind)) = (&p.matches, kind) {
            for (field, set) in
                [("library", m.library != 0), ("libraryKind", !m.library_kind.is_empty()), ("mediaKind", !m.media_kind.is_empty())]
            {
                if set && !kind.matches.iter().any(|f| f == field) {
                    self.err(
                        format!("/match/{field}"),
                        "Remove it, or change the page's kind.",
                        format!("a {} page can't be matched by {field}", p.kind),
                    );
                }
            }
            if m.library < 0 {
                self.err("/match/library", "", "a library's ID is a positive number");
            }
            self.choice("/match/libraryKind", "libraryKind", &m.library_kind, &self.modules.library_kinds());
            self.choice("/match/mediaKind", "mediaKind", &m.media_kind, &lists().media_kinds);
        }
        for (i, a) in p.personal.iter().flat_map(|p| &p.allow).enumerate() {
            let path = format!("/personal/allow/{i}");
            if a.is_empty() {
                self.err(path, "Remove it.", "it names nothing a profile can change");
            } else {
                self.choice(path, "what a profile can change", a, &choices(&lists().personal_kinds));
            }
        }
        if let Some(r) = &p.regions {
            self.regions(r);
        }
        self.tv("/tv", &p.tv);
        self.frame("/frame", &p.frame);
        let keys: Props = [("keys".to_owned(), Value::from(p.keys.clone()))].into_iter().collect();
        self.keys(&keys, "/keys");
        if !p.slot.is_empty() {
            self.slot("/slot", &p.slot);
            if p.kind != "custom" {
                self.err("/slot", "Use a custom page.", "only a custom page can go into Settings");
            }
        }
        if p.sections.is_empty() && p.variants.is_empty() {
            self.warn("/sections", "Add a section, or apply a preset.", "the page has no sections, so it will be empty");
        }
        if let Some(c) = &p.when {
            self.condition(c, "/when", 0);
        }
        self.section_list(&p.sections, "/sections");
        self.title_buttons(p);
        if p.variants.len() > limits::VARIANTS {
            self.err("/variants", "Combine variants with any/all conditions.", format!("a page has at most {} variants", limits::VARIANTS));
        }
        let mut seen = BTreeSet::new();
        for (i, v) in p.variants.iter().enumerate() {
            let path = format!("/variants/{i}");
            if !valid_id(&v.id) {
                self.err(format!("{path}/id"), "Use a short name such as kids.", "a variant's ID is lower-case letters, digits, - and _");
            } else if !seen.insert(&v.id) {
                self.err(format!("{path}/id"), "Give each variant its own ID.", format!("two variants are called {:?}", v.id));
            }
            match v.when.as_ref().filter(|c| **c != Condition::default()) {
                Some(c) => self.condition(c, &format!("{path}/when"), 0),
                None => self.err(
                    format!("{path}/when"),
                    "Say who or what the variant is for, such as {\"profileKind\": [\"kids\"]}.",
                    "a variant needs a condition, or it would always replace the page",
                ),
            }
            self.section_list(&v.sections, &format!("{path}/sections"));
        }
        if self.count > limits::SECTIONS {
            let message = format!("the page has {} sections; the most is {}", self.count, limits::SECTIONS);
            self.err("/sections", "Split it into more than one page.", message);
        }
        let size = serde_json::to_vec(p).map_or(0, |b| b.len());
        if size > limits::PAGE_BYTES {
            self.err("", "Split it into more than one page.", format!("the page is {size} bytes; the most is {}", limits::PAGE_BYTES));
        }
        self.issues
    }

    fn theme_scope(&mut self, path: impl Into<String>, scope: &str) {
        if !scope.is_empty() && !valid_id(scope) {
            self.err(path, "Use a module's ID, or a name of your own in lower case.", format!("{scope:?} is not a theme scope"));
        }
    }

    /// The slot's entry, when there is one.
    fn slot(&mut self, path: impl Into<String>, slot: &str) -> Option<bool> {
        let found = SETTINGS_SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1);
        if found.is_none() {
            self.err(path, "Use you.games or people.profile.", format!("{slot:?} is not a place settings pages can go"));
        }
        found
    }

    /// The buttons in a page's title row.
    fn title_buttons(&mut self, p: &Page) {
        if p.actions.is_empty() {
            return;
        }
        if p.actions.len() > limits::TITLE_BUTTONS {
            let message = format!("a title's row holds at most {} buttons", limits::TITLE_BUTTONS);
            self.err("/actions", "Keep the ones people use most, and put the others in a section.", message);
        }
        if p.sections.first().is_some_and(|s| matches!(s.component.as_str(), "Hero" | "DetailHeader")) {
            let message = "a page that opens with a Hero or a DetailHeader draws no title row for buttons to be in";
            self.err("/actions", "Give the first section these actions instead.", message);
        }
        for (i, s) in p.actions.iter().enumerate() {
            let at = format!("/actions/{i}");
            if s.component != "Button" {
                self.err(format!("{at}/component"), "Use a Button.", format!("a title's row holds buttons, not a {}", s.component));
            }
            for (key, there) in [("repeat", s.repeat.is_some()), ("showIf", s.show_if.is_some()), ("live", s.live.is_some())] {
                if there {
                    self.err(format!("{at}/{key}"), "Remove it, or use when.", format!("a button in a title's row has no {key}"));
                }
            }
        }
        self.section_list(&p.actions, "/actions");
    }

    /// One list of sections: a page's own, or a variant's.
    fn section_list(&mut self, list: &[Section], path: &str) {
        if list.len() > limits::CHILDREN {
            self.err(
                path,
                "Group some under Tabs, or split the page.",
                format!("a page has at most {} top-level sections", limits::CHILDREN),
            );
        }
        let mut ids = HashMap::new();
        let mut grids = BTreeMap::new();
        self.sections(list, path, 1, "", &mut ids, &mut grids);
        self.targets(list, path, &grids);
    }

    /// What a FilterBar, a SearchBox or a Dock acts on must be a section of the same list that is
    /// filled from a source and can be narrowed.
    fn targets(&mut self, list: &[Section], path: &str, grids: &BTreeMap<String, bool>) {
        for (i, s) in list.iter().enumerate() {
            let sp = format!("{path}/{i}");
            let (at, target) = (format!("{sp}/props/target"), s.props.text("target"));
            let ids = || grids.keys().cloned().collect::<Vec<_>>();
            match (s.component.as_str(), grids.get(target)) {
                ("FilterBar" | "Dock" | "SearchBox", None) if !target.is_empty() => {
                    let what = match s.component.as_str() {
                        "Dock" => "dock",
                        "SearchBox" => "search box",
                        _ => "filter bar",
                    };
                    let fix = or(
                        suggest(target, &ids()),
                        "Set target to the ID of a Grid, List, Table, LogView or TimeGrid section on this page.",
                    );
                    self.err(
                        at,
                        fix,
                        format!("the {what}'s target {target:?} is not a Grid, List, Table, LogView or TimeGrid on this page"),
                    );
                }
                ("FilterBar" | "SearchBox", Some(false)) => {
                    let fix = "Set \"filterable\": true on the grid's source (the browse source has it).";
                    let does = if s.component == "SearchBox" { "can't be searched in place" } else { "doesn't follow filters" };
                    self.err(at, fix, format!("the grid {target:?} {does}"));
                }
                ("Dock", None) if !s.props.array("controls").is_empty() => {
                    self.err(at, "Name the Grid the controls act on, or remove the controls.", "a dock's generated controls need a target");
                }
                _ => {}
            }
            if s.component == "Dock" && i + 1 != list.len() {
                self.warn(
                    &sp,
                    "Move the dock to the end of the page: it is drawn at the foot of the screen.",
                    "a Dock is the last thing on a page",
                );
            }
            self.targets(&s.children, &format!("{sp}/children"), grids);
        }
    }

    fn sections(
        &mut self,
        list: &[Section],
        path: &str,
        depth: usize,
        parent: &str,
        ids: &mut HashMap<String, String>,
        grids: &mut BTreeMap<String, bool>,
    ) {
        for (i, s) in list.iter().enumerate() {
            let sp = format!("{path}/{i}");
            self.count += 1;
            if depth > limits::DEPTH {
                self.err(sp, "Flatten the page.", format!("sections are nested at most {} deep", limits::DEPTH));
                return;
            }
            if !valid_id(&s.id) {
                let message =
                    format!("a section's ID is lower-case letters, digits, - and _, starting with a letter, at most {} long", limits::ID);
                self.err(format!("{sp}/id"), "Use a short name such as continue or recent.", message);
            } else if let Some(first) = ids.get(&s.id) {
                let message = format!("the ID {:?} is already used at {first}", s.id);
                self.err(format!("{sp}/id"), "Give each section its own ID.", message);
            }
            ids.insert(s.id.clone(), sp.clone());
            if self.modules.component(&s.component).is_some() {
                self.module_section(s, &sp, depth, parent);
            } else if !module_of(&s.component).is_empty() {
                self.missing_module(format!("{sp}/component"), "component", &s.component);
            } else if let Some(spec) = self.component(&s.component).filter(|c| c.authored) {
                if matches!(s.component.as_str(), "Grid" | "List" | "Table" | "LogView" | "TimeGrid") {
                    grids.insert(s.id.clone(), s.source.flag("filterable", false));
                }
                // A dock stays put, whatever the page is scrolled to: what is above it is the end of the page.
                let last = list[i + 1..].iter().all(|s| s.component == "Dock");
                self.section(s, &spec, &sp, depth, parent, last);
                if spec.container {
                    let across = s.component == "Stack" && s.props.text("direction") == "row";
                    let child = if across { "Stack:row" } else { &s.component };
                    self.sections(&s.children, &format!("{sp}/children"), depth + 1, child, ids, grids);
                }
            } else {
                let all = names(catalogue().components.iter().filter(|c| c.authored), |c| &c.kind);
                let fix = or(suggest(&s.component, &all), format!("Choose a component from the catalogue: {}.", all.join(", ")));
                self.err(format!("{sp}/component"), fix, format!("{:?} is not a component", s.component));
            }
        }
    }

    /// A use of a module's component, and what it stands for, as if that were written out.
    fn module_section(&mut self, s: &Section, sp: &str, depth: usize, parent: &str) {
        let modules = self.modules;
        let Some(c) = modules.component(&s.component) else { return };
        self.props(&c.props, &s.props, &format!("{sp}/props"), &c.label);
        if !s.children.is_empty() {
            self.err(
                format!("{sp}/children"),
                "Remove them: the component brings its own.",
                format!("a {} can't hold other sections", c.label),
            );
        }
        if !s.source.is_empty() {
            self.err(
                format!("{sp}/source"),
                "Remove the source: the component brings its own.",
                format!("a {} doesn't take a data source", c.label),
            );
        }
        self.only_on(format!("{sp}/component"), &format!("a {}", c.label), &c.page_kinds);
        let mut inner = Validator::new(&self.kind, modules, self.own);
        inner.given.clone_from(&self.given);
        inner.sections(&[expand_component(c, s)], sp, depth, parent, &mut HashMap::new(), &mut BTreeMap::new());
        self.issues.extend(inner.issues.into_iter().map(|i| Issue { message: format!("{}: {}", c.label, i.message), ..i }));
    }

    fn only_on(&mut self, path: String, what: &str, kinds: &[String]) {
        if !kinds.is_empty() && !kinds.contains(&self.kind) {
            let kinds = kinds.join(" or ");
            self.err(path, format!("Use it on a {kinds} page."), format!("{what} only works on a {kinds} page"));
        }
    }

    fn section(&mut self, s: &Section, spec: &ComponentSpec, sp: &str, depth: usize, parent: &str, last: bool) {
        let (kind, p, label) = (s.component.as_str(), &s.props, &spec.label);
        let tabs = |c: &str| matches!(c, "Tabs" | "CrossBar");
        let at = |part: &str| format!("{sp}/{part}");
        if let Some(a) = p.get("emptyAction") {
            self.empty_action(a, &at("props/emptyAction"));
        }
        match (kind == "Tab", tabs(parent)) {
            (true, false) => self.err(at("component"), "Put the Tab inside a Tabs section.", "a Tab belongs inside Tabs or a CrossBar"),
            (false, true) => {
                self.err(at("component"), "Wrap it in a Tab.", format!("Tabs and a CrossBar hold only Tab sections, not {kind}"))
            }
            _ => {}
        }
        if kind == "Tab" && p.text("label").replace("{each}", "").trim().is_empty() {
            let message = "a tab needs a label of its own (an empty one, or only {each}, leaves a blank tab)";
            self.err(at("props/label"), "Give the tab a name: it is all that shows in the strip.", message);
        }
        if parent == "List" && kind != "ListItem" {
            self.err(at("component"), "Use a ListItem.", format!("a List holds only ListItem sections, not {kind}"));
        }
        if parent == "Stack:row" && !matches!(kind, "Button" | "Text" | "Image" | "Spacer" | "Divider" | "SearchBox") {
            let message = format!("a Stack that goes across holds only Button, Text, Image, Spacer, Divider and SearchBox, not {kind}");
            self.err(at("component"), "Put it in a Stack that goes down, or directly on the page.", message);
        }
        if kind == "NativeView" && !module_of(p.text("view")).is_empty() {
            // A module's web view takes properties of its own: they are what it is opened with.
            let known: Props =
                p.iter().filter(|(k, _)| spec.props.iter().any(|x| x.name == **k)).map(|(k, v)| (k.clone(), v.clone())).collect();
            self.props(&spec.props, &known, &at("props"), label);
        } else {
            self.props(&spec.props, p, &at("props"), label);
        }
        self.source(s, spec, sp);
        if let Some(c) = &s.when {
            self.condition(c, &at("when"), 0);
        }
        self.theme_scope(at("scope"), &s.scope);
        self.repeat(s, sp, depth, parent);
        self.live(s, sp);
        if let Some(c) = &s.show_if {
            self.show_if(c, &at("showIf"), depth);
        }
        self.keys(p, &at("props/keys"));
        if let Some(a) = p.object("expired") {
            self.one_link(a, &at("props/expired"));
        }
        if kind == "Table" {
            self.columns(p, &at("props"));
        }
        if matches!(kind, "Progress" | "Code" | "Countdown" | "Notice") {
            let own = match kind {
                "Notice" => p.contains_key("text"),
                "Progress" => p.contains_key("label"),
                "Code" => p.contains_key("text"),
                _ => p.contains_key("seconds") || p.contains_key("until"),
            };
            if !own && s.source_type().is_empty() {
                let needs = match kind {
                    "Progress" => "a label",
                    "Code" | "Notice" => "a text",
                    _ => "seconds or until",
                };
                self.err(
                    at("props"),
                    "Write it, or give the section a source.",
                    format!("a {label} needs {needs}, or a source that says it"),
                );
            }
        }
        if kind == "FilterBar" {
            self.own_sorts(p, &at("props/ownSorts"));
        }
        // What opens something names exactly one place.
        if matches!(kind, "Button" | "ListItem" | "Notice" | "Banner" | "Image") {
            let n = ["to", "native", "url", "op", "download", "copy"].iter().filter(|k| !p.text(k).is_empty()).count()
                + usize::from(p.flag("back", false));
            if n > 1 {
                let fix = "Keep one of to, native, url, op, download, copy and back.";
                self.err(at("props"), fix, format!("a {label} opens one thing, not {n}"));
            }
            if p.object("upload").is_some_and(|u| u.text("name").is_empty() || p.text("op").is_empty()) {
                let fix = "Give upload a name (the server finds its size limit by it) and an op to run with the file.";
                self.err(at("props/upload"), fix, "an upload needs a name and a command");
            }
            if p.object("upload").and_then(|u| u.get("accept")).is_some_and(|a| !crate::cards::accepts(a)) {
                let fix = "List types or endings, such as [\"video/*\"] or [\".zip\"].";
                self.err(at("props/upload/accept"), fix, "an upload's accept is a list of file types");
            }
            if p.text("download").starts_with("//") || (!p.text("download").is_empty() && !p.text("download").starts_with('/')) {
                let fix = "Use a path on this server, such as /api/v2/backups/3; external opens pages elsewhere.";
                self.err(at("props/download"), fix, "a download is of a path on this server");
            }
            if n == 0 && kind == "Button" {
                let fix = "Set to (a place in the app), native (a screen of the app), url (a web page), op (a command), download (a file), copy (a text) or back.";
                self.err(at("props"), fix, "the button doesn't open anything");
            }
            if kind == "Notice" && (n > 0) == p.text("buttonLabel").is_empty() {
                let fix = "Set both a buttonLabel and where it leads, or neither.";
                self.err(at("props/buttonLabel"), fix, "a notice's button needs a label and somewhere to go");
            }
        }
        if !s.children.is_empty() && !spec.container {
            self.err(at("children"), "Move them out, or into a Stack.", format!("a {label} can't hold other sections"));
            return;
        }
        if s.children.len() > limits::CHILDREN {
            self.err(at("children"), "Split it.", format!("a section holds at most {} others", limits::CHILDREN));
        }
        if kind == "Split" && s.children.len() != 2 {
            let message = format!("Two columns needs exactly two sections, not {}", s.children.len());
            self.err(at("children"), "Give it exactly two sections; use a Stack inside one for more.", message);
        }
        if tabs(kind) {
            let first = p.text("default");
            if s.children.is_empty() {
                self.err(at("children"), "Add a Tab.", format!("{label} needs at least one Tab"));
            } else if !first.is_empty() && !s.children.iter().any(|c| c.id == first) {
                self.err(at("props/default"), "Use the ID of one of its tabs.", format!("{first:?} is not one of this section's tabs"));
            }
        }
        let sourced = !s.source_type().is_empty();
        if kind == "List" && !s.children.is_empty() && sourced {
            self.err(at("source"), "Keep the rows or the source.", "a List is written by hand or filled from a source, not both");
        }
        if kind == "NativeView" && !last {
            self.err(sp, "Move it to the end.", "the app's own view fills the rest of the page, so nothing can follow it");
        }
        if kind == "Grid" && !last && sourced {
            let fix = "Move the grid to the end, or use a Row for the sections above it.";
            self.warn(sp, fix, "a Grid loads more as it is scrolled, so the sections after it are only reached at its end");
        }
        for (j, c) in s.children.iter().enumerate().filter(|(_, c)| !spec.children.is_empty() && !spec.children.contains(&c.component)) {
            // Tabs and lists said so above, in their own words.
            if !tabs(kind) && kind != "List" {
                let message = format!("a {label} holds only {}, not {}", spec.children.join(" and "), c.component);
                self.err(format!("{sp}/children/{j}/component"), format!("Use {}.", spec.children.join(" or ")), message);
            }
        }
    }

    /// A page's own orders: a short name each, sent as sort, a label, none twice or the server's.
    fn own_sorts(&mut self, p: &Props, at: &str) {
        let list = p.array("ownSorts");
        if list.len() > 12 {
            self.err(at, "Offer the twelve most useful.", format!("a filter bar offers at most 12 orders of its own, not {}", list.len()));
        }
        let server = list_or_default_sorts();
        for (i, o) in list.iter().enumerate() {
            let at = format!("{at}/{i}");
            let Some(o) = o.as_object() else {
                self.err(&at, "Write {\"value\": \"series\", \"label\": \"Series\"}.", "an order is an object");
                continue;
            };
            let value = o.text("value");
            if !crate::render::sort_value(value) {
                self.err(
                    format!("{at}/value"),
                    "Use a short name of letters and digits, such as series.",
                    format!("{value:?} can't be sent as sort"),
                );
            } else if server.iter().any(|s| s == value) {
                self.err(
                    format!("{at}/value"),
                    format!("Put {value:?} in sorts instead."),
                    format!("{value:?} is one of the server's orders"),
                );
            } else if list[..i].iter().any(|x| x.get("value").and_then(Value::as_str) == Some(value)) {
                self.err(format!("{at}/value"), "Remove the repeat.", format!("{value:?} is listed twice"));
            }
            if o.text("label").is_empty() {
                self.err(format!("{at}/label"), "Say what it orders by, such as Series.", "an order needs a label");
            }
        }
        if list.is_empty() && p.texts("sorts").is_some_and(|s| s.is_empty()) && p.array("fields").is_empty() {
            self.warn(at, "Name an order in sorts or ownSorts, or leave sorts out.", "the filter bar offers no order");
        }
    }

    /// How a section is kept as it is now.
    fn live(&mut self, s: &Section, sp: &str) {
        let Some(l) = &s.live else { return };
        let at = format!("{sp}/live");
        if !l.url.is_empty() {
            self.err(format!("{at}/url"), "Remove it: the server writes it.", "url is made by the server");
        }
        if l.every_sec == 0 && l.topic.is_empty() {
            self.err(&at, "Set everySec, topic or both.", "a live section says when it is asked for again");
        }
        if !(0..=300).contains(&l.every_sec) {
            self.err(format!("{at}/everySec"), "", "everySec is between 1 and 300, or left out");
        }
        let own = module_of(&l.topic);
        if !l.topic.is_empty() && !lists().live_topics.contains(&l.topic) && (own.is_empty() || own == "library" || own == "activity") {
            let fix =
                or(suggest(&l.topic, &lists().live_topics), "Use one of the catalogue's liveTopics, or a module's own <module>.<name>.");
            self.err(format!("{at}/topic"), fix, format!("{:?} is not something the server tells of", l.topic));
        }
        let headed = ["Shelf", "Grid", "Carousel", "List", "NumberedRow", "Table", "LogView"];
        if l.pausable && !headed.contains(&s.component.as_str()) {
            let message = format!("a {} has no heading for a Pause button", s.component);
            self.err(format!("{at}/pausable"), format!("Use it on a {}.", headed.join(", ")), message);
        }
        if matches!(s.component.as_str(), "Form" | "SearchBox" | "FilterBar" | "Tabs" | "CrossBar" | "Tab" | "Dock" | "NativeView") {
            let fix = "Make the sections inside it live instead.";
            self.err(&at, fix, format!("a {} is never drawn again by itself: it holds what the person is doing", s.component));
        }
    }

    /// A section that shows by a control of the page. The control may come from a source, so its
    /// name can only be looked at, not looked up.
    fn show_if(&mut self, c: &crate::ControlCondition, path: &str, depth: usize) {
        if c.name.is_empty() {
            self.err(format!("{path}/name"), "Name the control it follows.", "showIf needs the name of a control on the page");
        }
        if depth > 8 {
            self.err(path, "Move it up.", "it is too deep on the page to come and go");
        }
    }

    /// The keys a page gives something to do.
    fn keys(&mut self, p: &Props, path: &str) {
        let list = p.array("keys");
        let all = crate::PAGE_KEYS.map(str::to_owned);
        for (i, k) in list.iter().enumerate() {
            let at = format!("{path}/{i}");
            let Some(k) = k.as_object() else {
                self.err(&at, "Write {\"key\": \"red\", \"label\": \"Record\", \"op\": …}.", "a key is an object");
                continue;
            };
            let key = k.text("key");
            if !all.iter().any(|a| a == key) {
                self.err(
                    format!("{at}/key"),
                    or(suggest(key, &all), format!("Use one of {}.", all.join(", "))),
                    format!("{key:?} is not a key a page can use"),
                );
            } else if list[..i].iter().any(|o| o["key"] == key) {
                self.err(format!("{at}/key"), "Give each key one thing to do.", format!("{key:?} is listed twice"));
            }
            self.at_most(format!("{at}/label"), "a key's label", k.text("label"), 40);
            self.one_link(k, &at);
        }
    }

    /// Something that leads to exactly one place or runs one command.
    fn one_link(&mut self, m: &Props, path: &str) {
        let n = ["to", "native", "op", "copy"].iter().filter(|k| !m.text(k).is_empty()).count() + usize::from(m.flag("back", false));
        if n != 1 {
            self.err(path, "Keep one of to, native, op, copy and back.", format!("it does one thing, not {n}"));
        }
        let (to, op, native) = (m.text("to"), m.text("op"), m.text("native"));
        if !to.is_empty() && !valid_route(&to.replace("{item}", "x").replace("{row}", "x")) {
            self.err(format!("{path}/to"), "Use a place in the app beginning with one /.", format!("{to:?} is not a place in the app"));
        }
        if !op.is_empty() && self.modules.command(op).is_none() {
            let fix = or(suggest(op, &names(&catalogue().commands, |c| &c.op)), "Use one of the catalogue's commands.");
            self.err(format!("{path}/op"), fix, format!("{op:?} is not a command"));
        }
        let screens = names(&catalogue().native_screens, |s| &s.screen);
        self.choice(format!("{path}/native"), "native", native, &screens);
    }

    /// A table's columns: a key each, none twice, and a sort the table has.
    fn columns(&mut self, p: &Props, path: &str) {
        let list = p.array("columns");
        if list.is_empty() || list.len() > 12 {
            self.err(format!("{path}/columns"), "Name 1 to 12 columns.", format!("a table has 1 to 12 columns, not {}", list.len()));
        }
        for (i, c) in list.iter().enumerate() {
            let at = format!("{path}/columns/{i}");
            let key = c["key"].as_str().unwrap_or("");
            if !camel(key) {
                self.err(format!("{at}/key"), "Use a short camelCase name, such as lastSeen.", format!("{key:?} is not a column's key"));
            } else if list[..i].iter().any(|o| o["key"] == key) {
                self.err(format!("{at}/key"), "Give each column its own key.", format!("{key:?} is listed twice"));
            }
            if c["label"].as_str().unwrap_or("").is_empty() {
                self.err(format!("{at}/label"), "Say what the column holds.", "a column needs a heading");
            }
            let sortable = c["sortable"].as_bool().unwrap_or(false);
            if sortable && !crate::render::sort_value(key) {
                self.err(format!("{at}/key"), "Use at most 32 letters and digits.", format!("{key:?} can't be sent as sort"));
            }
            for made in ["sorted", "action"] {
                if c.get(made).is_some() {
                    self.err(format!("{at}/{made}"), "Remove it: the server writes it.", format!("{made} is made by the server"));
                }
            }
        }
        let sort = p.text("sort");
        if !sort.is_empty() && !list.iter().any(|c| c["key"] == sort && c["sortable"].as_bool().unwrap_or(false)) {
            self.err(format!("{path}/sort"), "Use the key of a column that is sortable.", format!("the table can't be sorted by {sort:?}"));
        }
    }

    fn repeat(&mut self, s: &Section, sp: &str, depth: usize, parent: &str) {
        let Some(r) = &s.repeat else { return };
        let (at, over) = (format!("{sp}/repeat"), r.over.as_str());
        let all = choices(&lists().repeats);
        if !all.iter().any(|o| o == over) {
            let fix = or(suggest(over, &all), format!("Use one of {}.", all.join(", ")));
            self.err(format!("{at}/over"), fix, format!("{over:?} is not something a section can be repeated over"));
        }
        if s.source_type().is_empty() || !s.children.is_empty() {
            self.err(&at, "Repeat a Row, Grid or Banner that has a source.", "only a section with a data source can be repeated");
        }
        if depth > 2 && parent != "Tab" {
            let fix = "Move it to the top of the page or directly inside a Tab.";
            self.err(&at, fix, "a repeated section sits at the top of a page or directly inside a Tab");
        }
        match over {
            "libraries" | "searchGroups" => {
                let kinds = if over == "libraries" { self.modules.library_kinds() } else { lists().search_groups.clone() };
                for (i, k) in r.kinds.iter().enumerate() {
                    self.choice(format!("{at}/kinds/{i}"), "kinds", k, &kinds);
                }
            }
            _ if !r.kinds.is_empty() => {
                self.err(format!("{at}/kinds"), "Remove kinds.", "kinds only applies when repeating over libraries or search groups");
            }
            _ => {}
        }
        match (over == "items", r.source.text("type")) {
            (true, "") => {
                let fix = "Name the source it goes over: \"source\": {\"type\": …}.";
                self.err(format!("{at}/source"), fix, "a repeat over items needs a source of its own");
            }
            (true, kind) => {
                let modules = self.modules;
                match modules.source(kind).or_else(|| catalogue::source(kind)) {
                    Some(src) => {
                        self.only_on(format!("{at}/source/type"), &format!("the {kind} source"), &src.page_kinds);
                        let params = r.source.iter().filter(|(k, _)| *k != "type").map(|(k, v)| (k.clone(), v.clone())).collect();
                        self.props(&src.params, &params, &format!("{at}/source"), &format!("the {kind} source"));
                    }
                    None if !module_of(kind).is_empty() => self.missing_module(format!("{at}/source/type"), "source", kind),
                    None => {
                        let all = names(&catalogue().sources, |s| &s.kind);
                        self.err(format!("{at}/source/type"), suggest(kind, &all), format!("{kind:?} is not a data source"));
                    }
                }
            }
            (false, _) if !r.source.is_empty() => {
                self.err(format!("{at}/source"), "Remove it, or repeat over items.", "only a repeat over items has a source of its own");
            }
            _ => {}
        }
        let place = match over {
            "searchGroups" => Some(("search", "it goes over what the page's search found")),
            "bookSeries" | "bookAuthors" => Some(("library", "it goes over the page's books library")),
            "categories" => Some(("library", "it goes over the page's library")),
            "homeSources" => Some(("home", "it goes over what modules offer for Home")),
            "personParts" => Some(("detail", "it goes over the page's person")),
            _ => None,
        };
        if let Some((kind, why)) = place.filter(|(k, _)| *k != self.kind) {
            self.err(format!("{at}/over"), format!("Use it on a {kind} page."), format!("{over} works only on a {kind} page: {why}"));
        }
        if !(0..=50).contains(&r.limit) {
            self.err(format!("{at}/limit"), "", "a repeat's limit is between 0 and 50");
        }
        if !s.source.values().any(|v| v == "$each") {
            let fix = "Use \"$each\" for the library, view, collection, series or author.";
            self.warn(
                format!("{sp}/source"),
                fix,
                "the section is repeated but its source never uses $each, so every copy would be the same",
            );
        }
    }

    /// A section's properties, or a source's parameters, against what there is.
    fn props(&mut self, specs: &[PropSpec], props: &Props, path: &str, what: &str) {
        for (k, val) in props {
            let at = format!("{path}/{k}");
            if let Some(spec) = specs.iter().find(|s| s.name == *k) {
                self.value(spec, val, &at);
            } else {
                let all = names(specs, |s| &s.name);
                let list = if all.is_empty() { "It has none.".into() } else { format!("The properties are {}.", all.join(", ")) };
                self.err(at, or(suggest(k, &all), format!("Remove it. {list}")), format!("{what} has no property {k:?}"));
            }
        }
        for s in specs.iter().filter(|s| s.required && props.get(&s.name).is_none_or(|v| v.is_null() || v == "")) {
            self.err(
                format!("{path}/{}", s.name),
                format!("Set {}: {}.", s.name, s.label.to_lowercase()),
                format!("{what} needs {:?}", s.name),
            );
        }
    }

    fn value(&mut self, spec: &PropSpec, val: &Value, path: &str) {
        let (name, kind, text) = (&spec.name, spec.kind.as_str(), val.as_str());
        if let Some(v) = text.filter(|s| s.starts_with('$') && matches!(kind, "string" | "int" | "library" | "ref")) {
            return self.variable(v, path);
        }
        match kind {
            "int" => match whole(val) {
                None => self.err(path, "Write a whole number without quotes.", format!("{name} is a whole number")),
                Some(n) if spec.min.is_some_and(|m| n < m) || spec.max.is_some_and(|m| n > m) => {
                    let range = match (spec.min, spec.max) {
                        (Some(a), Some(b)) => format!("between {a} and {b}"),
                        (Some(a), None) => format!("at least {a}"),
                        (_, b) => format!("at most {}", b.unwrap_or(n)),
                    };
                    self.err(path, "", format!("{name} is {range}"));
                }
                Some(_) => {}
            },
            "bool" if !val.is_boolean() => self.err(path, "Write true or false without quotes.", format!("{name} is true or false")),
            "enumList" => {
                let Some(list) = val.as_array() else {
                    return self.err(path, "Write a list: [\"a\", \"b\"].", format!("{name} is a list"));
                };
                let all = choices(&spec.options);
                for (i, x) in list.iter().enumerate() {
                    let s = x.as_str().unwrap_or("");
                    if !all.iter().any(|a| a == s) {
                        let message = format!("{x} is not a choice for {name}; the choices are {}", all.join(", "));
                        self.err(format!("{path}/{i}"), suggest(s, &all), message);
                    } else if list[..i].contains(x) {
                        self.err(format!("{path}/{i}"), "Remove the repeat.", format!("{s:?} is listed twice"));
                    }
                }
            }
            "library" | "ref" => {
                let number = whole(val).or_else(|| text?.parse().ok());
                match number {
                    Some(n) if n <= 0 && val.is_number() => self.err(path, "", format!("{name} is a positive number")),
                    Some(_) => {}
                    None if kind == "ref" && text.is_some_and(|s| !s.is_empty() && s.len() <= 300) => {}
                    None => self.err(
                        path,
                        "Use the ID number, or a variable such as $library or $each.",
                        format!("{name} is an ID or a $variable"),
                    ),
                }
            }
            "string" | "text" | "markdown" | "enum" | "icon" | "route" | "image" | "url" | "section" | "scope" => match text {
                Some(s) => self.text_value(spec, s, path),
                None => self.err(path, "Write it in quotes.", format!("{name} is text")),
            },
            "object" if !val.is_object() => self.err(path, "Write it in braces: {}.", format!("{name} is an object")),
            _ => {}
        }
    }

    fn text_value(&mut self, spec: &PropSpec, s: &str, path: &str) {
        let name = &spec.name;
        match spec.kind.as_str() {
            "enum" => {
                let all = if catalogue::takes_command(spec) { choices(&catalogue::command_choices()) } else { choices(&spec.options) };
                let own = matches!(name.as_str(), "op" | "dismissOp") && self.modules.command(s).is_some();
                if !own && !all.iter().any(|a| a == s) {
                    self.err(path, suggest(s, &all), format!("{s:?} is not a choice for {name}; the choices are {}", all.join(", ")));
                } else if matches!(name.as_str(), "op" | "dismissOp") && command(s).is_some_and(|c| c.pending) {
                    self.warn(
                        path,
                        "It can stay: the page works once the server serves it.",
                        format!("the server doesn't serve {s:?} yet: until it does, it answers 501"),
                    );
                }
            }
            "icon" if s.is_empty() => self.err(path, "Name an icon, or leave it out.", "it names no icon"),
            "icon" => self.icon(path, s),
            "route" if !valid_route(s) => {
                let fix = "Use a place in the app beginning with one /, such as /library/3. For a web page use url.";
                self.err(path, fix, format!("{s:?} is not a place in the app"));
            }
            "image" if !valid_route(s) || !s.starts_with("/api/") => {
                self.err(
                    path,
                    "Use the address of a picture on this server, beginning /api/.",
                    format!("{s:?} is not a picture on this server"),
                );
            }
            "url" if !valid_url(s) => {
                self.err(path, "Use a full address beginning http:// or https://.", format!("{s:?} is not a web address"))
            }
            "section" | "scope" if !valid_id(s) => self.err(path, "", format!("{s:?} is not an ID")),
            "string" | "text" | "markdown" => {
                self.at_most(path, name, s, if spec.max_length == 0 { 4000 } else { spec.max_length });
                if s.contains(['\0', '\x1b']) {
                    self.err(path, "Remove the control characters.", format!("{name} holds characters that can't be shown"));
                }
                if spec.kind == "markdown" {
                    self.links(s, path);
                }
            }
            _ => {}
        }
    }

    /// The links of Markdown lead to a place in the app or a web address. HTML in it is never
    /// interpreted, so it needs no check.
    fn links(&mut self, s: &str, path: &str) {
        static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\]\(([^)\s]*)[^)]*\)").expect("it is a pattern"));
        for m in LINK.captures_iter(s).filter(|m| !valid_route(&m[1]) && !valid_url(&m[1])) {
            let fix = "Link to a place in the app (/library/3) or a web address (https://…).";
            self.err(path, fix, format!("the link {:?} doesn't lead anywhere the app can open", &m[1]));
        }
    }

    /// A "$name", which a page of this kind must have.
    fn variable(&mut self, name: &str, path: &str) {
        let allowed = page_kind(&self.kind).map_or(&[][..], |k| &k.variables);
        let given = name.strip_prefix('$').is_some_and(|n| self.given.iter().any(|g| g == n));
        if name == "$each" || given || allowed.iter().any(|a| a == name) {
            return;
        }
        let fix = if allowed.is_empty() {
            format!("A {} page has no variables; write the value itself.", self.kind)
        } else {
            format!("On a {} page the variables are {}, and $each in a repeated section.", self.kind, allowed.join(", "))
        };
        self.err(path, fix, format!("{name} means nothing on a {} page", self.kind));
    }

    fn source(&mut self, s: &Section, spec: &ComponentSpec, sp: &str) {
        let (kind, at, label) = (s.source_type(), format!("{sp}/source"), &spec.label);
        if kind.is_empty() {
            if !s.source.is_empty() {
                self.err(format!("{at}/type"), "Name the source: \"type\": \"recentlyAdded\".", "the source has no type");
            } else if spec.data == "required" {
                let fix = "Choose where its items come from, such as {\"type\": \"recentlyAdded\"}.";
                self.err(at, fix, format!("a {label} needs a data source"));
            }
            return;
        }
        if spec.data == "none" {
            return self.err(at, "Remove the source.", format!("a {label} doesn't take a data source"));
        }
        // Each source modules offer for Home, one after another.
        let offered = s.repeat.as_ref().is_some_and(|r| r.over == "homeSources");
        if offered != (kind == "$each") {
            let fix = "Write \"source\": {\"type\": \"$each\"} with \"repeat\": {\"over\": \"homeSources\"}, or neither.";
            return self.err(format!("{at}/type"), fix, "a repeat over homeSources has $each for its source's type, and nothing else has");
        }
        if offered {
            for k in s.source.keys().filter(|k| *k != "type") {
                self.err(format!("{at}/{k}"), "Remove it.", "a source a module offers for Home is asked without parameters");
            }
            if !matches!(s.component.as_str(), "Shelf" | "Grid" | "Carousel" | "List" | "NumberedRow") {
                let message = format!("a {label} shows one kind of thing, and modules offer rows of any");
                self.err(format!("{sp}/component"), "Use a Shelf.", message);
            }
            return;
        }
        let modules = self.modules;
        let Some(src) = modules.source(kind).or_else(|| catalogue::source(kind)) else {
            if !module_of(kind).is_empty() {
                return self.missing_module(format!("{at}/type"), "source", kind);
            }
            let all = names(&catalogue().sources, |s| &s.kind);
            let fix = or(suggest(kind, &all), format!("Choose a source from the catalogue: {}.", all.join(", ")));
            return self.err(format!("{at}/type"), fix, format!("{kind:?} is not a data source"));
        };
        if !spec.accepts.is_empty() && !spec.accepts.iter().any(|a| a == kind) {
            let takes = spec.accepts.join(" or ");
            self.err(format!("{at}/type"), format!("Use the {takes} source."), format!("a {label} shows {takes}, not {kind}"));
        }
        self.only_on(format!("{at}/type"), &format!("the {kind} source"), &src.page_kinds);
        let params = s.source.iter().filter(|(k, _)| !matches!(k.as_str(), "type" | "map")).map(|(k, v)| (k.clone(), v.clone())).collect();
        self.props(&src.params, &params, &at, &format!("the {kind} source"));
        match s.source.get("map") {
            Some(Value::Object(map)) => {
                for (prop, field) in map {
                    let (path, field) = (format!("{at}/map/{prop}"), field.as_str().unwrap_or("?"));
                    self.choice(&path, "what map can set", prop, &lists().map_props);
                    self.choice(&path, "an item's field", field, &lists().map_fields);
                }
            }
            Some(_) => {
                let message = "map pairs a card's title, subtitle or synopsis with an item field";
                self.err(format!("{at}/map"), "Write {\"subtitle\": \"studio\"}.", message);
            }
            None => {}
        }
        self.card_style(s, src, sp);
    }

    /// A card style made for another kind of item.
    fn card_style(&mut self, s: &Section, src: &SourceSpec, sp: &str) {
        if !matches!(s.props.text("cardStyle"), "channel" | "episode" | "chip") || matches!(s.component.as_str(), "List" | "NumberedRow") {
            return;
        }
        let Some(CardStyleSpec { style, kinds, .. }) = catalogue::card_style(s.props.text("cardStyle")) else { return };
        if !kinds.is_empty() && !src.yields.iter().any(|y| kinds.contains(y)) {
            let message = format!("the {style} card style is made for {}, which the {} source doesn't give", kinds.join(" and "), src.kind);
            self.warn(format!("{sp}/props/cardStyle"), format!("Use auto, or {}.", src.card_style), message);
        }
    }

    fn condition(&mut self, c: &Condition, path: &str, depth: usize) {
        static CLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new("^([01][0-9]|2[0-3]):[0-5][0-9]$").expect("it is a pattern"));
        static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z][A-Za-z0-9_.:-]{0,63}$").expect("it is a pattern"));
        static LOCALE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("^[A-Za-z]{2,8}([-_][A-Za-z0-9]{1,8}){0,3}$").expect("it is a pattern"));
        if depth > 8 {
            return self.err(path, "Flatten it.", "conditions are nested at most 8 deep");
        }
        for (field, list) in [("all", &c.all), ("any", &c.any)] {
            if list.len() > 16 {
                self.err(format!("{path}/{field}"), "", "all and any hold at most 16 conditions");
            }
            for (i, c) in list.iter().enumerate() {
                self.condition(c, &format!("{path}/{field}/{i}"), depth + 1);
            }
        }
        if let Some(not) = &c.not {
            self.condition(not, &format!("{path}/not"), depth + 1);
        }
        let l = lists();
        let kinds = self.modules.library_kinds();
        let many = [
            ("formFactor", &c.form_factor, &l.form_factors),
            ("platform", &c.platform, &l.platforms),
            ("profileKind", &c.profile_kind, &l.profile_kinds),
        ];
        for (field, values, allowed) in many.into_iter().chain([("weekday", &c.weekday, &l.weekdays)]) {
            for (i, v) in values.iter().enumerate() {
                self.choice(format!("{path}/{field}/{i}"), field, v, allowed);
            }
        }
        let one = [("can", &c.can, &l.can_features), ("hasLibrary", &c.has_library, &kinds), ("libraryKind", &c.library_kind, &kinds)];
        for (field, value, allowed) in one.into_iter().chain([("flag", &c.flag, &l.flags)]) {
            self.choice(format!("{path}/{field}"), field, value, allowed);
        }
        for (field, v) in [("feature", &c.feature), ("module", &c.module), ("capability", &c.capability)] {
            if !v.is_empty() && !WORD.is_match(v) {
                self.err(format!("{path}/{field}"), "", format!("{v:?} is not a name"));
            }
        }
        for (field, v) in [("timeFrom", &c.time_from), ("timeTo", &c.time_to)] {
            if !v.is_empty() && !CLOCK.is_match(v) {
                let fix = "Write the time as HH:MM on a 24-hour clock, such as 18:30.";
                self.err(format!("{path}/{field}"), fix, format!("{v:?} is not a time of day"));
            }
        }
        if c.min_width < 0 || c.max_width < 0 || (c.max_width > 0 && c.min_width > c.max_width) {
            self.err(format!("{path}/minWidth"), "", "minWidth and maxWidth are positive, and minWidth is no more than maxWidth");
        }
        if !c.locale.is_empty() && !LOCALE.is_match(&c.locale) {
            self.err(format!("{path}/locale"), "Use a language tag such as en or pt-BR.", format!("{:?} is not a language", c.locale));
        }
        if !c.library_kind.is_empty() && !matches!(self.kind.as_str(), "library" | "detail") {
            let message = format!("libraryKind asks about the page's own library, and a {} page has none", self.kind);
            self.warn(format!("{path}/libraryKind"), "Use hasLibrary to ask whether the profile has such a library.", message);
        }
    }

    /// The button an empty section offers: a label and exactly one place to go or command to run.
    fn empty_action(&mut self, a: &Value, path: &str) {
        let Some(m) = a.as_object() else { return }; // its type is checked with the other properties
        let label = m.text("label");
        if label.trim().is_empty() || label.chars().count() > 40 {
            self.err(format!("{path}/label"), "Give the button a label of at most 40 characters.", "the button needs a label");
        }
        let n = ["to", "native", "op"].iter().filter(|k| !m.text(k).is_empty()).count();
        if n != 1 {
            self.err(path, "Keep one of to, native and op.", format!("the button leads to one place or runs one command, not {n}"));
        }
        let (to, op) = (m.text("to"), m.text("op"));
        if !to.is_empty() && !valid_route(to) {
            self.err(format!("{path}/to"), "Use a place in the app beginning with one /.", format!("{to:?} is not a place in the app"));
        }
        if !op.is_empty() && self.modules.command(op).is_none() {
            let fix = or(suggest(op, &names(&catalogue().commands, |c| &c.op)), "Use one of the catalogue's commands.");
            self.err(format!("{path}/op"), fix, format!("{op:?} is not a command"));
        }
        if let Some(when) = m.get("when") {
            match serde_json::from_value::<Condition>(when.clone()) {
                Ok(c) => self.condition(&c, &format!("{path}/when"), 0),
                Err(e) => {
                    self.err(format!("{path}/when"), "Write a condition such as {\"admin\": true}.", format!("when is a condition: {e}"))
                }
            }
        }
    }

    /// What a page puts into the app's frame.
    fn regions(&mut self, r: &PageRegions) {
        if r.status_bar.len() > 6 {
            self.err("/regions/statusBar", "Keep six or fewer.", "the status bar holds at most 6 items");
        }
        if r.system_dock.len() > 7 {
            self.err("/regions/systemDock", "Keep seven or fewer.", "the system dock holds at most 7 entries");
        }
        let mut seen = BTreeSet::new();
        for (i, it) in r.status_bar.iter().enumerate() {
            let p = format!("/regions/statusBar/{i}");
            if !valid_id(&it.id) || !seen.insert(&it.id) {
                let message = "an item's ID is lower-case letters, digits, - and _, and each is used once";
                self.err(format!("{p}/id"), "Give each item its own short ID.", message);
            }
            if !matches!(it.kind.as_str(), "profile" | "server" | "text") {
                self.err(format!("{p}/kind"), "Use profile, server or text.", format!("{:?} is not a kind of status item", it.kind));
            }
            self.at_most(format!("{p}/text"), "a status item's text", &it.text, 80);
        }
        seen.clear();
        for (i, d) in r.system_dock.iter().enumerate() {
            let p = format!("/regions/systemDock/{i}");
            if !valid_id(&d.id) || !seen.insert(&d.id) {
                let message = "an entry's ID is lower-case letters, digits, - and _, and each is used once";
                self.err(format!("{p}/id"), "Give each entry its own short ID.", message);
            }
            if d.label.trim().is_empty() || d.label.chars().count() > 24 {
                self.err(format!("{p}/label"), "Use one or two short words.", "an entry needs a label of at most 24 characters");
            }
            if d.icon.is_empty() {
                self.err(format!("{p}/icon"), "Name one of the built-in icons.", "an entry needs an icon");
            }
            self.icon(format!("{p}/icon"), &d.icon);
            if !valid_route(&d.route) {
                self.err(format!("{p}/route"), "Use a place in the app such as /page/online.", "an entry opens a place in the app");
            }
            if !matches!(d.present.as_str(), "" | "layer") {
                self.err(format!("{p}/as"), "Use layer, or leave it out.", format!("{:?} is not a way to show a page", d.present));
            }
        }
    }

    fn nav_items(&mut self, items: &[NavItem], path: &str, page_exists: &dyn Fn(&str) -> bool) {
        let mut ids = BTreeSet::new();
        for (i, it) in items.iter().enumerate() {
            let p = format!("{path}/{i}");
            if !valid_id(&it.id) {
                self.err(format!("{p}/id"), "Use a short name such as home.", "an entry's ID is lower-case letters, digits, - and _");
            } else if !ids.insert(&it.id) {
                self.err(format!("{p}/id"), "Give each entry its own ID.", format!("two entries are called {:?}", it.id));
            }
            self.at_most(format!("{p}/label"), "a label", &it.label, 40);
            self.icon(format!("{p}/icon"), &it.icon);
            match it.kind.as_str() {
                "page" if !valid_id(&it.page) => {
                    self.err(format!("{p}/page"), "Name the page by its ID.", "the entry doesn't say which page it opens")
                }
                "page" if !page_exists(&it.page) => {
                    self.err(
                        format!("{p}/page"),
                        "Create the page first, or remove the entry.",
                        format!("there is no page called {:?}", it.page),
                    );
                }
                "library" if it.library <= 0 => {
                    self.err(format!("{p}/library"), "Give the library's ID.", "the entry doesn't say which library it opens");
                }
                "page" | "libraries" | "library" => {}
                "native" => self.nav_screen(it, &p),
                "route" => {
                    if !valid_route(&it.route) {
                        self.err(
                            format!("{p}/route"),
                            "Use a place in the app beginning with one /.",
                            format!("{:?} is not a place in the app", it.route),
                        );
                    }
                    if it.label.is_empty() {
                        self.err(format!("{p}/label"), "Give it a label.", "an entry that opens a route needs a label");
                    }
                }
                kind => {
                    let kinds = ["page", "libraries", "library", "native", "route"].map(str::to_owned);
                    let message = format!("{kind:?} is not a kind of entry; the kinds are {}", kinds.join(", "));
                    self.err(format!("{p}/type"), suggest(kind, &kinds), message);
                }
            }
            if let Some(c) = &it.when {
                self.condition(c, &format!("{p}/when"), 0);
            }
            for (j, kind) in it.folds.iter().enumerate() {
                self.choice(format!("{p}/folds/{j}"), "a kind of library", kind, &self.modules.library_kinds());
            }
            for (ff, to) in &it.placement {
                let path = format!("{p}/placement/{ff}");
                self.choice(&path, "a form factor", ff, &lists().form_factors);
                self.choice(&path, "placement", to, &choices(&lists().placements));
            }
        }
    }

    /// An entry that opens a screen of the app's own. The way to Settings is always there.
    fn nav_screen(&mut self, it: &NavItem, p: &str) {
        let screens = names(catalogue().native_screens.iter().filter(|s| s.menu), |s| &s.screen);
        if !screens.contains(&it.screen) {
            let message = format!("{:?} is not a screen an entry can open; the choices are {}", it.screen, screens.join(", "));
            self.err(format!("{p}/screen"), suggest(&it.screen, &screens), message);
        }
        if it.screen != "settings" {
            return;
        }
        if it.when.is_some() {
            self.err(format!("{p}/when"), "Remove the condition.", "Settings is always in the menu; it can't have a condition");
        }
        for ff in it.placement.iter().filter(|(_, to)| *to == "hidden").map(|(ff, _)| ff) {
            self.err(format!("{p}/placement/{ff}"), "Use more or end to keep it out of the way.", "Settings can't be hidden");
        }
    }
}

/// Names used once each in a module's file, by kind.
#[derive(Default)]
struct Names(HashMap<(String, String), String>);

impl Names {
    fn add(&mut self, v: &mut Validator<'_>, path: String, kind: &str, name: &str) {
        let key = (kind.to_owned(), name.to_owned());
        if let Some(first) = self.0.get(&key) {
            return v.err(path, "Give each its own name.", format!("{name:?} is already used at {first}"));
        }
        self.0.insert(key, path);
    }
}

impl Validator<'_> {
    /// A part of the file, checked as it would be on a page of this kind.
    fn sections_on(&mut self, kind: &str, sections: &[Section], path: &str) {
        let mut v = Validator::new(kind, self.modules, true);
        v.section_list(sections, path);
        self.issues.append(&mut v.issues);
    }

    fn own_id(&mut self, path: String, module: &str, id: &str, what: &str) {
        if !owns_id(module, id) {
            self.err(path, format!("Call it {module} or {module}-something."), format!("{id:?} is not {what} ID of this module's"));
        }
    }

    fn described(&mut self, p: &str, label: &str, description: &str) {
        if label.trim().is_empty() {
            self.err(format!("{p}/label"), "Give it a label for the editor.", "it needs a label");
        }
        self.at_most(format!("{p}/label"), "a label", label, 80);
        self.at_most(format!("{p}/description"), "a description", description, 500);
    }

    fn kinds_of_page(&mut self, p: &str, kinds: &[String]) {
        for (j, k) in kinds.iter().enumerate() {
            if page_kind(k).is_none() {
                self.err(format!("{p}/pageKinds/{j}"), suggest(k, &page_kinds()), format!("{k:?} is not a kind of page"));
            }
        }
    }

    fn module(&mut self, ui: &ModuleUi, module: &str) {
        let m = ui.module.as_str();
        if ui.sdui != VERSION {
            let message = format!("the file is for SDUI {}, and this is SDUI {VERSION}", ui.sdui);
            self.err("/sdui", format!("Move it to SDUI {VERSION} and write \"sdui\": {VERSION}."), message);
        }
        if !valid_module_id(m) {
            self.err("/module", "Use the module's ID from its manifest.", format!("{m:?} is not a module ID"));
        } else if !module.is_empty() && m != module {
            self.err("/module", "Use the module's ID from its manifest.", format!("the file is for {m:?}, and the module is {module:?}"));
        }
        self.at_most("/$schema", "$schema", &ui.schema, 500);
        self.theme(ui);
        let counts = [
            ("pages", ui.pages.len(), limits::MODULE_PAGES),
            ("sources", ui.sources.len(), limits::MODULE_SOURCES),
            ("components", ui.components.len(), 64),
            ("commands", ui.commands.len(), limits::MODULE_COMMANDS),
            ("navigation", ui.navigation.len(), 16),
            ("settings", ui.settings.len(), 16),
            ("inserts", ui.inserts.len(), 32),
            ("presets", ui.presets.len(), 64),
            ("routes", ui.routes.len(), 32),
            ("worlds", ui.worlds.len(), limits::WORLDS),
        ];
        for (field, n, most) in counts.into_iter().filter(|(_, n, most)| n > most) {
            self.err(
                format!("/{field}"),
                "Split the module, or leave some out.",
                format!("a module adds at most {most} of these, not {n}"),
            );
        }
        let mut names = Names::default();
        self.module_commands(ui, &mut names);
        self.module_sources(ui, &mut names);
        self.module_components(ui, &mut names);
        self.module_pages(ui, &mut names);
        for (i, x) in ui.presets.iter().enumerate() {
            let p = format!("/presets/{i}");
            self.own_id(format!("{p}/id"), m, &x.id, "a preset");
            names.add(self, format!("{p}/id"), "preset", &x.id);
            self.described(&p, &x.label, &x.description);
            match (&x.section, &x.page) {
                (Some(section), None) => self.section_part("custom", section, &format!("{p}/section")),
                (None, Some(page)) => {
                    if page_kind(&page.kind).is_none() {
                        let fix = or(suggest(&page.kind, &page_kinds()), format!("Name one of {}.", page_kinds().join(", ")));
                        self.err(format!("{p}/page/kind"), fix, format!("{:?} is not a kind of page", page.kind));
                    } else {
                        let issues = Validator::new(&page.kind, self.modules, true).page(page);
                        self.take(issues, &format!("{p}/page"));
                    }
                }
                _ => self.err(&p, "Give it a section or a page.", "a preset makes one section or one whole page"),
            }
        }
        self.module_routes(ui);
        self.module_worlds(ui);
        if let Some(c) = &ui.corner {
            if !self.modules.has_view(&c.view) || module_of(&c.view) != m {
                self.err(
                    "/corner/view",
                    format!("Name a view {m} declares in its witty.json: {m}.<name>."),
                    format!("{:?} is not a view of this module's", c.view),
                );
            }
            if c.label.trim().is_empty() {
                self.err("/corner/label", "Say what plays there, such as \"Live TV\".", "the corner has no label");
            }
            self.at_most("/corner/label", "the label", &c.label, 40);
        }
        self.nav_items(&ui.navigation, "/navigation", &|id| stock_page(id).is_some() || ui.pages.iter().any(|p| p.id == id));
        for (i, it) in ui.navigation.iter().enumerate() {
            let p = format!("/navigation/{i}");
            self.own_id(format!("{p}/id"), m, &it.id, "an entry");
            match it.kind.as_str() {
                "native" if it.screen == "settings" => {
                    self.err(
                        format!("{p}/screen"),
                        "Describe the module's settings under settings instead.",
                        "Settings is the server's entry",
                    );
                }
                "libraries" | "library" => {
                    self.err(format!("{p}/type"), "Use a page or a route.", "a module doesn't know this server's libraries")
                }
                _ => {}
            }
        }
        for (kind, style) in &ui.card_styles {
            self.choice(format!("/cardStyles/{kind}"), "a kind of library", kind, &self.modules.library_kinds());
            let styles: Vec<String> = catalogue().card_styles.iter().map(|s| s.style.clone()).collect();
            self.choice(format!("/cardStyles/{kind}"), "a card style", style, &styles);
        }
        self.module_settings(ui, &mut names);
    }

    /// One section on its own, at `path` rather than at a place in a list.
    fn section_part(&mut self, kind: &str, section: &Section, path: &str) {
        let first = self.issues.len();
        self.sections_on(kind, std::slice::from_ref(section), path);
        let listed = format!("{path}/0");
        for i in &mut self.issues[first..] {
            if let Some(rest) = i.path.strip_prefix(&listed) {
                i.path = format!("{path}{rest}");
            }
        }
    }

    fn own_name(&mut self, path: &str, module: &str, name: &str, what: &str, fits: fn(&str) -> bool) {
        if !fits(own_name(module, name)) {
            let (example, case) = if what == "component" { ("Something", "PascalCase") } else { ("something", "camelCase") };
            self.err(
                path,
                format!("Name it {module}.{example}, in {case}."),
                format!("{name:?} is not a name of this module's: a {what} is {module}.<name>"),
            );
        }
    }

    fn theme(&mut self, ui: &ModuleUi) {
        self.at_most("/theme/label", "a label", &ui.theme.label, 60);
        let tokens: Vec<String> = catalogue().theme["colorTokens"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t.as_str().or(t["value"].as_str()))
            .map(str::to_owned)
            .collect();
        for (k, colour) in &ui.theme.tokens {
            let path = format!("/theme/tokens/{k}");
            if !tokens.contains(k) {
                self.err(
                    &path,
                    or(suggest(k, &tokens), "Use a colour token themes have, such as accent."),
                    format!("{k:?} is not a colour token"),
                );
            }
            if !valid_colour(colour) {
                self.err(&path, "Use #rrggbb, #rrggbbaa or rgb()/rgba().", format!("{colour:?} is not a colour"));
            }
        }
    }

    fn module_commands(&mut self, ui: &ModuleUi, names: &mut Names) {
        static HOLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""\{[A-Za-z0-9_]+\}""#).expect("it is a pattern"));
        let m = &ui.module;
        for (i, c) in ui.commands.iter().enumerate() {
            let p = format!("/commands/{i}");
            if !c.op.strip_prefix(m).and_then(|r| r.strip_prefix(':')).is_some_and(|n| camel(&n.replace('.', ""))) {
                self.err(
                    format!("{p}/op"),
                    format!("Name it {m}:something, in camelCase."),
                    format!("{:?} is not a command of this module's: a command is {m}:<name>", c.op),
                );
            }
            if command(&c.op).is_some() {
                self.err(format!("{p}/op"), "Choose another name.", format!("{:?} is one of the server's own commands", c.op));
            }
            names.add(self, format!("{p}/op"), "command", &c.op);
            self.described(&p, &c.label, &c.description);
            // Neither call nor path: the module's own uiCommand runs it.
            let called = !c.call.is_empty() || c.ui_command();
            if c.ui_command() && !c.body.is_empty() {
                let fix = "Take body out: the module's uiCommand is given the screen, item and params.";
                self.err(format!("{p}/body"), fix, "a command without a call or a path has no body of its own");
            }
            if !c.call.is_empty() && (!c.method.is_empty() || !c.path.is_empty()) {
                let fix = "Keep call, and take method and path out.";
                self.err(format!("{p}/call"), fix, "a command that names an operation has no method or path of its own");
            }
            if !called && !matches!(c.method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
                self.err(
                    format!("{p}/method"),
                    "Use GET, POST, PUT, PATCH or DELETE.",
                    format!("{:?} is not a method a command may use", c.method),
                );
            }
            let routes = format!("/api/v2/modules/{m}/");
            let good = |p: &str| p.starts_with(&routes) && !p.contains("..") && !p.contains(['?', '#', '\\', ' ']) && p.len() <= 300;
            if !called && !good(&c.path) {
                let fix = format!("Name one of the module's operations in call, or give a path under {routes}.");
                self.err(format!("{p}/path"), fix, format!("{:?} is not a path of this module's", c.path));
            }
            let json = || serde_json::from_str::<Value>(&HOLE.replace_all(&c.body, "\"x\"")).is_ok();
            if !c.body.is_empty() && (c.body.len() > 2000 || !json()) {
                self.err(format!("{p}/body"), "Write it as JSON, with {item} and each {param} inside a string.", "the body isn't JSON");
            }
            for (j, pa) in c.params.iter().enumerate() {
                let pp = format!("{p}/params/{j}");
                if !matches!(pa.kind.as_str(), "string" | "int" | "bool" | "ints" | "object") {
                    self.err(
                        format!("{pp}/type"),
                        "Use string, int, bool, ints or object.",
                        format!("{:?} is not a type of parameter", pa.kind),
                    );
                }
                if matches!(pa.name.as_str(), "" | "item") || pa.name.contains(['{', '}', ' ']) {
                    self.err(format!("{pp}/name"), "Give it a plain name.", format!("{:?} can't name a parameter", pa.name));
                }
            }
        }
    }

    /// A module's routes: each opens one of its pages, takes what its path gives, and takes no path
    /// the catalogue or another of its routes has.
    fn module_routes(&mut self, ui: &ModuleUi) {
        let m = &ui.module;
        for (i, r) in ui.routes.iter().enumerate() {
            let p = format!("/routes/{i}");
            if !valid_route(&r.pattern.replace(['{', '}'], "")) || r.pattern.contains('?') {
                self.err(
                    format!("{p}/pattern"),
                    "Write a path such as /tv/watch/{key}, without a query.",
                    format!("{:?} is not a path", r.pattern),
                );
            }
            if !crate::module::owns_id(m, &r.page) || !ui.pages.iter().any(|x| x.id == r.page) {
                self.err(
                    format!("{p}/page"),
                    format!("Open one of {m}'s own pages."),
                    format!("{:?} is not a page of this module's", r.page),
                );
            }
            for (name, from) in &r.params {
                let part = from.strip_prefix('{').and_then(|f| f.strip_suffix('}'));
                if part.is_some_and(|part| !r.holes().any(|h| h == part)) {
                    self.err(
                        format!("{p}/params/{name}"),
                        "Name a part of the pattern in braces, or ?name for the query.",
                        format!("the path has no {from}"),
                    );
                }
            }
            if let Some(o) = catalogue().routes.iter().find(|o| o.clashes(r)) {
                self.err(
                    format!("{p}/pattern"),
                    "Choose a path no app page has.",
                    format!("{} would take paths {} has", r.pattern, o.pattern),
                );
            }
            if let Some(o) = ui.routes[..i].iter().find(|o| o.clashes(r)) {
                self.err(
                    format!("{p}/pattern"),
                    "Make each route's path its own.",
                    format!("{} would take paths {} has", r.pattern, o.pattern),
                );
            }
        }
    }

    fn module_sources(&mut self, ui: &ModuleUi, names: &mut Names) {
        let m = &ui.module;
        for (i, s) in ui.sources.iter().enumerate() {
            let p = format!("/sources/{i}");
            self.own_name(&format!("{p}/type"), m, &s.kind, "source", camel);
            names.add(self, format!("{p}/type"), "source", &s.kind);
            self.described(&p, &s.label, &s.description);
            self.icon(format!("{p}/icon"), &s.icon);
            if s.yields.is_empty() {
                self.err(format!("{p}/yields"), "List the kinds of item it gives, such as [\"game\"].", "a source says what it gives");
            }
            for (j, k) in s.yields.iter().enumerate() {
                self.choice(format!("{p}/yields/{j}"), "yields", k, &lists().item_kinds);
            }
            if catalogue::card_style(&s.card_style).is_none() {
                let styles: Vec<_> = catalogue().card_styles.iter().map(|c| c.style.clone()).collect();
                let fix = or(suggest(&s.card_style, &styles), format!("Use one of {}.", styles.join(", ")));
                self.err(format!("{p}/cardStyle"), fix, format!("{:?} is not a card style", s.card_style));
            }
            self.kinds_of_page(&p, &s.page_kinds);
            if !s.see_all.is_empty() && !valid_route(&s.see_all.replace(['{', '}'], "")) {
                self.err(
                    format!("{p}/seeAll"),
                    format!("Use a place in the app such as /page/{m}."),
                    format!("{:?} is not a place in the app", s.see_all),
                );
            }
            self.specs(&s.params, &format!("{p}/params"));
            for (on, flag, place) in [(s.top_shelf, "topShelf", "Top Shelf"), (s.home, "home", "Home")] {
                if !on {
                    continue;
                }
                for j in s.params.iter().enumerate().filter(|(_, p)| p.required).map(|(j, _)| j) {
                    let message = format!("a source offered on {place} is asked without parameters, so none can be required");
                    self.err(format!("{p}/params/{j}"), format!("Give it a default, or leave {flag} out."), message);
                }
                if !s.page_kinds.is_empty() && !(flag == "home" && s.page_kinds.iter().any(|k| k == "home")) {
                    let message = format!("{place} has none of the pages this source needs, so it can't be offered there");
                    self.err(format!("{p}/{flag}"), format!("Leave {flag} out, or pageKinds."), message);
                }
            }
            if s.home && ui.inserts.iter().any(|x| x.page == "home" && x.section.source_type() == s.kind) {
                let message = "Home already has a row of a source with home, so this module's insert shows it twice";
                self.warn(format!("{p}/home"), "Remove the insert, or home.", message);
            }
        }
    }

    fn module_components(&mut self, ui: &ModuleUi, names: &mut Names) {
        fn nested(set: &ModuleSet, s: &Section, path: String) -> Option<String> {
            if set.component(&s.component).is_some() {
                return Some(path);
            }
            s.children.iter().enumerate().find_map(|(i, c)| nested(set, c, format!("{path}/children/{i}")))
        }
        for (i, c) in ui.components.iter().enumerate() {
            let p = format!("/components/{i}");
            self.own_name(&format!("{p}/type"), &ui.module, &c.kind, "component", pascal);
            names.add(self, format!("{p}/type"), "component", &c.kind);
            self.described(&p, &c.label, &c.description);
            self.icon(format!("{p}/icon"), &c.icon);
            self.specs(&c.props, &format!("{p}/props"));
            self.kinds_of_page(&p, &c.page_kinds);
            let at = format!("{p}/section");
            if let Some(inner) = nested(self.modules, &c.section, at.clone()) {
                let message = "a component is made of the catalogue's components, not of another of the module's";
                self.err(format!("{inner}/component"), "Build it from the catalogue's components.", message);
                continue;
            }
            for name in placeholders(&c.section).iter().filter(|n| !c.props.iter().any(|p| p.name == **n)) {
                let fix = format!("Add a property called {name}, or remove {{{{{name}}}}}.");
                self.err(&at, fix, format!("{{{{{name}}}}} names no property of the component"));
            }
            // Filled with each property's default or an example, the template must make a section
            // of the pages it is for.
            let kind = c.page_kinds.first().map_or("custom", String::as_str);
            let used = Section { id: "example".into(), component: c.kind.clone(), props: example_props(&c.props), ..Section::default() };
            self.section_part(kind, &expand_component(c, &used), &at);
        }
    }

    fn module_pages(&mut self, ui: &ModuleUi, names: &mut Names) {
        let m = &ui.module;
        for (i, page) in ui.pages.iter().enumerate() {
            let p = format!("/pages/{i}");
            self.own_id(format!("{p}/id"), m, &page.id, "a page");
            if stock_page(&page.id).is_some() {
                self.err(format!("{p}/id"), "Choose another ID.", format!("{:?} is a built-in page's ID", page.id));
            }
            names.add(self, format!("{p}/id"), "page", &page.id);
            let (kinds, kind) = (&lists().module_page_kinds, &page.kind);
            if page_kind(kind).is_some() && !kinds.contains(kind) {
                let fix = format!("A module adds a page of kind {}; it adds to Home with an insert.", kinds.join(", "));
                self.err(format!("{p}/kind"), fix, format!("a module can't add a {kind} page"));
            }
            let narrowed = page.matches.as_ref().is_some_and(|m| !m.library_kind.is_empty() || !m.media_kind.is_empty());
            if matches!(kind.as_str(), "library" | "detail") && !narrowed {
                let message = format!("a module's {kind} page is for a kind of library or title, never all of them");
                self.err(format!("{p}/match"), "Narrow it with match.libraryKind or match.mediaKind.", message);
            }
            if page.matches.as_ref().is_some_and(|m| m.library != 0) {
                self.err(format!("{p}/match/library"), "Use match.libraryKind.", "a module doesn't know this server's libraries");
            }
            let mut v = Validator::new(kind, self.modules, true);
            v.given = ui.routes.iter().filter(|r| r.page == page.id).flat_map(|r| r.params.keys().cloned()).collect();
            let issues = v.page(page);
            self.take(issues, &p);
        }
        for (i, x) in ui.inserts.iter().enumerate() {
            let p = format!("/inserts/{i}");
            let Some(target) = stock_page(&x.page) else {
                let all: Vec<_> = catalogue().stock_pages.iter().map(|p| p.id.clone()).collect();
                let fix = or(suggest(&x.page, &all), format!("Name one of {}.", all.join(", ")));
                self.err(format!("{p}/page"), fix, format!("{:?} is not a built-in page", x.page));
                continue;
            };
            if !x.after.is_empty() && !x.before.is_empty() {
                self.err(&p, "Keep one of after and before.", "an insert goes after a section or before one, not both");
            }
            for (field, id) in [("after", &x.after), ("before", &x.before)] {
                if !id.is_empty() && !target.sections.iter().any(|s| s.id == *id) {
                    let all = names_of(&target.sections);
                    let fix = or(suggest(id, &all), format!("Name one of {}.", all.join(", ")));
                    self.err(format!("{p}/{field}"), fix, format!("the {} page has no section {id:?}", x.page));
                }
            }
            self.own_id(format!("{p}/section/id"), m, &x.section.id, "a section");
            names.add(self, format!("{p}/section/id"), &format!("insert {}", x.page), &x.section.id);
            self.section_part(&target.kind, &x.section, &format!("{p}/section"));
        }
    }

    /// The descriptions of properties a module wrote.
    fn specs(&mut self, specs: &[PropSpec], path: &str) {
        const KINDS: [&str; 15] = [
            "string", "text", "markdown", "int", "bool", "enum", "enumList", "icon", "route", "image", "url", "section", "library", "ref",
            "scope",
        ];
        let mut seen = BTreeSet::new();
        for (i, s) in specs.iter().enumerate() {
            let p = format!("{path}/{i}");
            if !camel(&s.name) || matches!(s.name.as_str(), "type" | "map") {
                self.err(format!("{p}/name"), "Use a camelCase name.", format!("{:?} is not a property name", s.name));
            }
            if !seen.insert(&s.name) {
                self.err(format!("{p}/name"), "Give each its own name.", format!("{:?} is described twice", s.name));
            }
            if !KINDS.contains(&s.kind.as_str()) {
                let fix = or(suggest(&s.kind, &KINDS.map(str::to_owned)), format!("Use one of {}.", KINDS.join(", ")));
                self.err(format!("{p}/type"), fix, format!("{:?} is not a property type", s.kind));
            }
            if s.label.trim().is_empty() {
                self.err(format!("{p}/label"), "Give it a label for the editor.", "a property needs a label");
            }
            if s.kind.starts_with("enum") && s.options.is_empty() {
                self.err(format!("{p}/options"), "List the choices.", "a choice needs options");
            }
            // A $variable may be a default: whether it means anything is the page's matter.
            if let Some(d) = s.default.as_ref().filter(|d| !d.as_str().is_some_and(|s| s.starts_with('$'))) {
                self.value(s, d, &format!("{p}/default"));
            }
        }
    }

    fn module_settings(&mut self, ui: &ModuleUi, names: &mut Names) {
        let mut keys = HashMap::new();
        for (i, page) in ui.settings.iter().enumerate() {
            let p = format!("/settings/{i}");
            self.own_id(format!("{p}/id"), &ui.module, &page.id, "a settings page");
            names.add(self, format!("{p}/id"), "settings", &page.id);
            if page.title.trim().is_empty() {
                self.err(format!("{p}/title"), "Give it a title.", "a settings page needs a title");
            }
            self.at_most(format!("{p}/title"), "a title", &page.title, 80);
            self.icon(format!("{p}/icon"), &page.icon);
            if !page.slot.is_empty() && self.slot(format!("{p}/slot"), &page.slot) == Some(true) && !page.admin {
                let message = format!("the {} slot is for administrators, so the page must be an admin page", page.slot);
                self.err(format!("{p}/admin"), "Set admin to true.", message);
            }
            self.tv(format!("{p}/tv"), &page.tv);
            for (g, group) in page.groups.iter().enumerate() {
                let gp = format!("{p}/groups/{g}");
                self.at_most(format!("{gp}/title"), "a group's title", &group.title, 80);
                self.at_most(format!("{gp}/footer"), "a group's footer", &group.footer, 500);
                for (r, row) in group.rows.iter().enumerate() {
                    self.setting(row, &format!("{gp}/rows/{r}"), &mut keys, page.admin);
                }
            }
            match page.groups.iter().map(|g| g.rows.len()).sum::<usize>() {
                0 => self.err(format!("{p}/groups"), "Add a row, or leave the page out.", "a settings page needs at least one row"),
                n if n > 64 => self.err(format!("{p}/groups"), "Split it into more pages.", "a settings page has at most 64 rows"),
                _ => {}
            }
        }
    }

    fn setting(&mut self, r: &SettingRow, p: &str, keys: &mut HashMap<String, String>, admin_page: bool) {
        static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[a-z][A-Za-z0-9_.-]{0,63}$").expect("it is a pattern"));
        let kinds = ["bool", "enum", "int", "string", "secret", "colour", "folder", "info"].map(str::to_owned);
        if !kinds.contains(&r.kind) {
            let message = format!("{:?} is not a kind of setting; the kinds are {}", r.kind, kinds.join(", "));
            return self.err(format!("{p}/kind"), suggest(&r.kind, &kinds), message);
        }
        if r.label.trim().is_empty() {
            self.err(format!("{p}/label"), "Give it a short label.", "a setting needs a label");
        }
        self.at_most(format!("{p}/label"), "a label", &r.label, 80);
        self.at_most(format!("{p}/help"), "help", &r.help, 500);
        self.at_most(format!("{p}/unit"), "a unit", &r.unit, 20);
        self.tv(format!("{p}/tv"), &r.tv);
        if r.kind == "info" {
            if !r.key.is_empty() || r.default.is_some() {
                self.err(p, "Leave out key and default.", "an info row has no value");
            }
            return;
        }
        if !KEY.is_match(&r.key) {
            self.err(format!("{p}/key"), "Use a short camelCase name.", format!("{:?} is not a setting's key", r.key));
        } else if let Some(first) = keys.insert(r.key.clone(), p.into()) {
            self.err(format!("{p}/key"), "Give each setting its own key.", format!("{:?} is already used at {first}", r.key));
        }
        match r.scope.as_str() {
            "" | "server" => {}
            "profile" if r.kind == "secret" => {
                self.err(format!("{p}/scope"), "Keep secrets for the server.", "a secret is the server's, not a profile's")
            }
            "profile" if admin_page => {
                let fix = "Move it to a page that isn't for administrators only.";
                self.err(format!("{p}/scope"), fix, "a profile's own setting is on a page every profile sees");
            }
            "profile" | "device" if r.kind == "folder" => {
                let fix = "Keep a folder for the server.";
                self.err(format!("{p}/scope"), fix, "a folder is on the server, so it is the server's setting")
            }
            "device" if r.kind == "secret" => {
                self.err(format!("{p}/scope"), "Keep secrets for the server.", "a secret is the server's, not a device's")
            }
            "device" if admin_page => {
                let fix = "Move it to a page that isn't for administrators only.";
                self.err(format!("{p}/scope"), fix, "a device's own setting is on a page every profile sees");
            }
            "profile" | "device" => {}
            s => self.err(format!("{p}/scope"), "Use server, profile or device.", format!("{s:?} is not where a setting is kept")),
        }
        if r.kind == "folder" && !admin_page {
            let fix = "Put it on a page for administrators only (admin: true).";
            self.err(format!("{p}/kind"), fix, "only administrators choose the server's folders");
        }
        match (r.kind == "enum", r.options.is_empty()) {
            (true, true) => self.err(format!("{p}/options"), "List the choices.", "a choice needs options"),
            (false, false) => self.err(format!("{p}/options"), "Remove them, or make it an enum.", "only an enum has options"),
            _ => {}
        }
        match &r.default {
            Some(_) if r.kind == "secret" => self.err(format!("{p}/default"), "Leave it out.", "a secret has no default"),
            Some(d) => {
                if let Err(e) = check_setting(r, d) {
                    self.err(format!("{p}/default"), "", format!("the default: {e}"));
                }
            }
            None => {}
        }
        if r.multiline && r.kind != "string" {
            self.err(format!("{p}/multiline"), "Remove it.", "only a text has more than one line");
        }
        let most = if r.multiline { limits::LONG_TEXT } else { 4000 };
        if r.max_length > most {
            self.err(format!("{p}/maxLength"), "", format!("maxLength is between 0 and {most}"));
        }
    }
}

fn names_of(sections: &[Section]) -> Vec<String> {
    names(sections, |s| &s.id)
}

/// The server's orders a FilterBar may name.
fn list_or_default_sorts() -> Vec<String> {
    component("FilterBar").and_then(|c| c.prop("sorts")).map(|p| p.options.iter().map(|o| o.value.clone()).collect()).unwrap_or_default()
}
