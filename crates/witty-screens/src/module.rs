// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module brings to the app: pages, components, data sources, commands, menu entries and
//! settings, in its its screens file. The server puts them to use; no app needs to know any module.

use crate::catalogue::{Catalogue, CommandSpec, ComponentSpec, Preset, PropSpec, SourceSpec, catalogue, command, component, example_props};
use crate::{Condition, EnumOption, NavItem, Page, Props, PropsExt, Section, limits};
use regex_lite::{Captures, Regex};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

/// The name of a module's screens file when its manifest's `ui.documents` names none.
pub const MODULE_FILE: &str = "screens.json";

wire! {
    /// A module's SDUI file.
    ModuleUi {
        /// The version of SDUI it is written for: [`crate::VERSION`].
        sdui: u32,
        /// The module's ID, as in its manifest.
        module: String,
        ;
        /// The schema an editor checks the file with.
        #[serde(rename = "$schema")]
        schema: String,
        /// Pages of its own, or for a kind of library or title it is about.
        pages: Vec<Page>,
        /// Its own colours, which a theme can change on its pages alone.
        theme: ModuleTheme,
        /// Its sections on built-in pages, such as a row on Home.
        inserts: Vec<ModuleInsert>,
        /// Sections the page editor offers.
        presets: Vec<ModulePreset>,
        /// Its components: sections made of the catalogue's, with properties of their own.
        components: Vec<ModuleComponent>,
        /// The data sources it answers.
        sources: Vec<SourceSpec>,
        /// The commands its pages and items run.
        commands: Vec<CommandSpec>,
        /// Its menu entries.
        navigation: Vec<NavItem>,
        /// Its settings, which every app draws in its own Settings.
        settings: Vec<SettingsPage>,
        /// The card style it gives a kind of library (games: case), over the usual one.
        card_styles: BTreeMap<String, String>,
        /// Places in the app that open its pages: `/tv/watch/{key}`.
        routes: Vec<crate::RouteSpec>,
        /// Its own full-screen worlds.
        worlds: Vec<crate::World>,
        /// The view of its own that keeps playing in a corner when its page is left.
        corner: Option<ModuleCorner>,
    }
}

wire! {
    /// A module's view that keeps playing in a corner of the screen when the page it was on is left:
    /// a channel, a call. The frame places it; the app draws the view there.
    ModuleCorner {
        /// The view: `<module>.<name>`, one its manifest declares.
        view: String,
        /// What it is called, for the buttons that go back to it and close it.
        label: String,
        ;
    }
}

wire! {
    /// A module's colours, kept apart from others' under the module's ID.
    ModuleTheme {
        ;
        /// What an editor calls it.
        label: String,
        /// The colours it changes.
        tokens: BTreeMap<String, String>,
    }
}

wire! {
    /// A section a module puts on a built-in page. An administrator's own page is left alone.
    ModuleInsert {
        /// The page's ID: home.
        page: String,
        /// The section.
        section: Section,
        ;
        /// The section it goes after.
        after: String,
        /// The section it goes before. Neither: at the end.
        before: String,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// A section, or a whole page, a module offers in the page editor. It has one of the two.
    ModulePreset {
        /// Its name.
        id: String,
        /// What the editor calls it.
        label: String,
        ;
        /// What it makes.
        description: String,
        /// The section it adds to a page.
        section: Option<Section>,
        /// The page it makes, such as a Home of the module's own: its kind says which pages it
        /// suits, and choosing it replaces that page's sections.
        page: Option<Page>,
    }
}

wire! {
    /// A module's component: a section with `{{name}}` where its own properties go.
    ModuleComponent {
        /// `<module>.<Name>`.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        /// What it is made of.
        section: Section,
        ;
        /// What it is for.
        description: String,
        /// Its icon in an editor.
        icon: String,
        /// Its properties.
        props: Vec<PropSpec>,
        /// The kinds of page it may be used on; empty: any.
        page_kinds: Vec<String>,
    }
}

wire! {
    /// One page of a module's settings.
    SettingsPage {
        /// Its name.
        id: String,
        /// Its heading.
        title: String,
        /// Its rows, in groups.
        groups: Vec<SettingsGroup>,
        ;
        /// Its icon.
        icon: String,
        /// Only administrators see it.
        admin: bool,
        /// A place in Settings it goes into besides the module's own: you.games or people.profile.
        slot: String,
        /// How much of it a television offers.
        tv: String,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// A group of settings.
    SettingsGroup {
        /// Its rows.
        rows: Vec<SettingRow>,
        ;
        /// Its heading.
        title: String,
        /// The text under it.
        footer: String,
    }
}

wire! {
    /// One setting.
    SettingRow {
        /// bool, enum, int, string, secret, colour (`#rrggbb`), folder (a folder on the server, which
        /// the app picks with the server's folder browser) or info.
        kind: String,
        /// What it is called.
        label: String,
        ;
        /// The name its value is kept under.
        key: String,
        /// What it does.
        help: String,
        /// server (one value, administrators'), profile (each profile's own) or device (kept by the
        /// app on the device it is set on, such as how a guide looks on this television).
        scope: String,
        /// Its value until someone sets it.
        default: Option<Value>,
        /// An enum's choices.
        options: Vec<EnumOption>,
        /// The smallest number.
        min: Option<i64>,
        /// The largest number.
        max: Option<i64>,
        /// What follows a number.
        unit: String,
        /// The most characters of a text: 1,000 when it isn't said, 4,000 at most, and up to 262,144
        /// for one with more than one line.
        max_length: usize,
        /// A text of more than one line, such as a pasted playlist.
        multiline: bool,
        /// How much of it a television offers.
        tv: String,
    }
}

/// The places in Settings a module's page can go, and whether only administrators see them.
pub const SETTINGS_SLOTS: [(&str, bool); 2] = [("you.games", false), ("people.profile", true)];

/// Whether `s` can be a module's ID: lower-case letters and digits, 2 to 64 of them.
pub fn valid_module_id(s: &str) -> bool {
    (2..=64).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// The module a command belongs to: `wittyplay` for `wittyplay:room.create`. The server's own
/// commands (`watched.set`) have none.
pub fn command_module(op: &str) -> &str {
    op.split_once(':').map(|(m, _)| m).filter(|m| valid_module_id(m)).unwrap_or("")
}

/// The module a name such as `wittyplay.recent` belongs to; "" for the server's own.
pub fn module_of(name: &str) -> &str {
    name.split_once('.').map(|(m, _)| m).filter(|m| valid_module_id(m)).unwrap_or("")
}

/// Whether an ID is one a module may give its pages and sections: its own, or one that begins with it.
pub(crate) fn owns_id(module: &str, id: &str) -> bool {
    id.strip_prefix(module).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// The modules in use, with what each may bring: names under its own ID only, the first of two
/// alike.
#[derive(Debug, Clone, Default)]
pub struct ModuleSet {
    uis: Vec<ModuleUi>,
    components: HashMap<String, ModuleComponent>,
    sources: HashMap<String, SourceSpec>,
    commands: HashMap<String, CommandSpec>,
    views: Vec<EnumOption>,
    pages: Vec<(String, Page)>,
    routes: Vec<crate::RouteSpec>,
    /// The kinds of library modules add, and the module of each.
    library_kinds: Vec<(String, String)>,
}

impl ModuleUi {
    /// Gives each command that names an operation its method and path, from `find`, which knows
    /// the module's routes document. A server does this before an app sees the commands. Returns
    /// the place of each command whose operation isn't there.
    pub fn resolve(&mut self, find: impl Fn(&str) -> Option<(String, String)>) -> Vec<usize> {
        let mut missing = Vec::new();
        for (i, c) in self.commands.iter_mut().enumerate().filter(|(_, c)| !c.call.is_empty()) {
            match find(&c.call) {
                Some((method, path)) => {
                    (c.method, c.path) = (method, format!("/api/v2/modules/{}{path}", self.module));
                    c.call.clear();
                }
                None => missing.push(i),
            }
        }
        missing
    }
}

impl ModuleSet {
    /// The page a place in the app opens, and what it is given: the catalogue's routes first, then
    /// the modules'. `path` may carry a query: `/tv/watch/7?from=1700000000`.
    pub fn route(&self, path: &str) -> Option<crate::Found> {
        crate::route::find(catalogue().routes.iter().chain(&self.routes), path)
    }

    /// The modules' routes in use.
    pub fn routes(&self) -> &[crate::RouteSpec] {
        &self.routes
    }

    /// Puts modules to use.
    pub fn new(mut uis: Vec<ModuleUi>) -> Self {
        uis.sort_by(|a, b| a.module.cmp(&b.module));
        let mut s = Self::default();
        for ui in &uis {
            let m = &ui.module;
            for c in ui.components.iter().filter(|c| module_of(&c.kind) == m) {
                s.components.entry(c.kind.clone()).or_insert_with(|| c.clone());
            }
            for x in ui.sources.iter().filter(|x| module_of(&x.kind) == m) {
                let own = || SourceSpec { category: "module".into(), module: m.clone(), ..x.clone() };
                s.sources.entry(x.kind.clone()).or_insert_with(own);
            }
            let routes = format!("/api/v2/modules/{m}/");
            for c in ui
                .commands
                .iter()
                .filter(|c| command_module(&c.op) == m && (c.path.starts_with(&routes) || !c.call.is_empty() || c.ui_command()))
            {
                s.commands.entry(c.op.clone()).or_insert_with(|| CommandSpec { module: m.clone(), ..c.clone() });
            }
            for p in ui.pages.iter().filter(|p| owns_id(m, &p.id)) {
                if s.page(&p.id).is_none() {
                    let scope = if p.scope.is_empty() { m.clone() } else { p.scope.clone() };
                    s.pages.push((m.clone(), Page { scope, ..p.clone() }));
                }
            }
            // A route opens one of its own pages, and takes no path another route has.
            for r in ui.routes.iter().filter(|r| owns_id(m, &r.page)) {
                if !catalogue().routes.iter().chain(&s.routes).any(|o| o.clashes(r)) {
                    s.routes.push(r.clone());
                }
            }
        }
        s.uis = uis;
        s
    }

    /// Tells the set the server's own commands that aren't the catalogue's: its admin screens'
    /// (`admin.backup.check`). Each is bare, routed by the server itself, and checked and run like
    /// the catalogue's. A name with a colon is a module's, and one the catalogue has is the
    /// catalogue's: neither is taken. Call it after [`ModuleSet::new`].
    #[must_use]
    pub fn with_server_commands(mut self, commands: impl IntoIterator<Item = CommandSpec>) -> Self {
        for c in commands.into_iter().filter(|c| !c.op.is_empty() && !c.op.contains(':') && command(&c.op).is_none()) {
            self.commands.entry(c.op.clone()).or_insert(CommandSpec { module: String::new(), ..c });
        }
        self
    }

    /// Tells the set the web views a module's manifest declares (`views` in its witty.json), as
    /// (name, title) pairs. A view's ID is `<module>.<name>` and its label is the title, or the name
    /// when there is none. Call it for each module, after [`ModuleSet::new`]; an ID already known
    /// is kept as it is.
    #[must_use]
    pub fn with_views<N: AsRef<str>, T: AsRef<str>>(mut self, module: &str, views: impl IntoIterator<Item = (N, T)>) -> Self {
        for (name, title) in views {
            let (name, title) = (name.as_ref(), title.as_ref());
            let id = format!("{module}.{name}");
            if !self.has_view(&id) {
                let label = if title.is_empty() { name } else { title };
                self.views.push(EnumOption { value: id, label: label.to_owned(), ..EnumOption::default() });
            }
        }
        self
    }

    /// Tells the set the kinds of library a module's manifest declares (`extends.scan.libraryKinds`
    /// in its witty.json). A page's `match.libraryKind`, a condition and a repeat may then name one.
    /// Call it for each module, after [`ModuleSet::new`]; a kind the catalogue has is the server's,
    /// and one another module declared first stays that module's.
    #[must_use]
    pub fn with_library_kinds<K: AsRef<str>>(mut self, module: &str, kinds: impl IntoIterator<Item = K>) -> Self {
        for kind in kinds {
            let kind = kind.as_ref();
            if !kind.is_empty() && !self.has_library_kind(kind) {
                self.library_kinds.push((kind.to_owned(), module.to_owned()));
            }
        }
        self
    }

    /// Whether there is such a kind of library: the catalogue's or a module's.
    pub fn has_library_kind(&self, kind: &str) -> bool {
        catalogue().lists.library_kinds.iter().any(|k| k == kind) || self.library_kinds.iter().any(|(k, _)| k == kind)
    }

    /// Every kind of library there is: the catalogue's, then the modules'.
    pub fn library_kinds(&self) -> Vec<String> {
        catalogue().lists.library_kinds.iter().chain(self.library_kinds.iter().map(|(k, _)| k)).cloned().collect()
    }

    /// The module that declares this kind of library.
    pub fn library_kind_module(&self, kind: &str) -> Option<&str> {
        self.library_kinds.iter().find(|(k, _)| k == kind).map(|(_, m)| m.as_str())
    }

    /// The page a library of a module's own kind opens: a library page of that module matched to the
    /// kind. An administrator's page for the library itself comes before it.
    pub fn library_page(&self, kind: &str) -> Option<&Page> {
        let module = self.library_kind_module(kind)?;
        let own = |p: &&Page| p.kind == "library" && p.matches.as_ref().is_some_and(|m| m.library == 0 && m.library_kind == kind);
        self.pages.iter().filter(|(m, _)| m == module).map(|(_, p)| p).find(own)
    }

    /// The modules' files, by module.
    pub fn modules(&self) -> &[ModuleUi] {
        &self.uis
    }

    /// The card style a module chose for a kind of library; the first module (by ID) to choose wins.
    pub fn card_style_for(&self, library_kind: &str) -> Option<&str> {
        self.uis.iter().find_map(|ui| ui.card_styles.get(library_kind)).map(String::as_str).filter(|s| !s.is_empty())
    }

    /// A module's component.
    pub fn component(&self, name: &str) -> Option<&ModuleComponent> {
        self.components.get(name)
    }

    /// A module's data source.
    pub fn source(&self, name: &str) -> Option<&SourceSpec> {
        self.sources.get(name)
    }

    /// A command, the server's or a module's.
    pub fn command(&self, op: &str) -> Option<&CommandSpec> {
        command(op).or_else(|| self.commands.get(op))
    }

    /// Whether a module has this view.
    pub fn has_view(&self, id: &str) -> bool {
        self.views.iter().any(|v| v.value == id)
    }

    /// A module's page.
    pub fn page(&self, id: &str) -> Option<&Page> {
        self.pages.iter().map(|(_, p)| p).find(|p| p.id == id)
    }

    /// The module a page belongs to.
    pub fn page_module(&self, id: &str) -> Option<&str> {
        self.pages.iter().find(|(_, p)| p.id == id).map(|(m, _)| m.as_str())
    }

    /// The modules' pages.
    pub fn pages(&self) -> impl Iterator<Item = &Page> {
        self.pages.iter().map(|(_, p)| p)
    }

    /// The modules' menu entries.
    pub fn navigation(&self) -> impl Iterator<Item = &NavItem> {
        self.uis.iter().flat_map(|u| &u.navigation)
    }

    /// The data sources modules offer for the tvOS Top Shelf.
    pub fn top_shelf(&self) -> impl Iterator<Item = &SourceSpec> {
        self.uis.iter().flat_map(|u| &u.sources).filter_map(|s| self.source(&s.kind)).filter(|s| s.top_shelf)
    }

    /// The data sources modules offer for Home, in the order of their modules and files.
    pub fn home(&self) -> impl Iterator<Item = &SourceSpec> {
        self.uis.iter().flat_map(|u| &u.sources).filter_map(|s| self.source(&s.kind)).filter(|s| s.home)
    }

    /// The colours each module's scope changes.
    pub fn scopes(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        self.uis.iter().filter(|u| !u.theme.tokens.is_empty()).map(|u| (u.module.clone(), u.theme.tokens.clone())).collect()
    }

    /// The modules' presets.
    pub fn presets(&self) -> Vec<Preset> {
        let one = |u: &ModuleUi, p: &ModulePreset| Preset {
            id: p.id.clone(),
            label: p.label.clone(),
            description: p.description.clone(),
            icon: "plug".into(),
            kind: if p.page.is_some() { "page" } else { "section" }.into(),
            page_kinds: p.page.iter().map(|page| page.kind.clone()).collect(),
            page: p.page.clone(),
            section: p.section.clone(),
            module: u.module.clone(),
        };
        self.uis.iter().flat_map(|u| u.presets.iter().map(move |p| one(u, p))).collect()
    }

    /// A built-in page with the sections modules put on it.
    pub fn with_inserts(&self, mut page: Page) -> Page {
        for (ui, i) in self.uis.iter().flat_map(|u| u.inserts.iter().map(move |i| (u, i))) {
            if i.page != page.id || page.sections.iter().any(|s| s.id == i.section.id) {
                continue;
            }
            let mut section = i.section.clone();
            if section.scope.is_empty() {
                section.scope.clone_from(&ui.module);
            }
            let place = |id: &str| page.sections.iter().position(|s| !id.is_empty() && s.id == id);
            let at = place(&i.after).map(|n| n + 1).or_else(|| place(&i.before)).unwrap_or(page.sections.len());
            page.sections.insert(at, section);
        }
        page
    }

    /// A page with every module component written out as what it is made of.
    pub fn expand_page(&self, page: &Page) -> Page {
        let mut page = page.clone();
        if !self.components.is_empty() {
            self.expand(&mut page.sections);
            page.variants.iter_mut().for_each(|v| self.expand(&mut v.sections));
        }
        page
    }

    fn expand(&self, list: &mut [Section]) {
        for s in list {
            match self.components.get(&s.component) {
                Some(c) => *s = expand_component(c, s),
                None => self.expand(&mut s.children),
            }
        }
    }

    /// The catalogue with what the modules add.
    pub fn catalogue(&self) -> Catalogue {
        let mut c = catalogue().clone();
        for ui in &self.uis {
            c.components.extend(ui.components.iter().filter_map(|x| self.component(&x.kind)).map(component_spec));
            c.sources.extend(ui.sources.iter().filter_map(|x| self.source(&x.kind)).cloned());
            c.commands.extend(ui.commands.iter().filter_map(|x| self.commands.get(&x.op)).cloned());
        }
        c.commands.extend(self.commands.values().filter(|x| x.module.is_empty()).cloned());
        // An editor offers every command a page may run: the catalogue's, the server's own and
        // the modules'.
        let ops: Vec<EnumOption> =
            c.commands.iter().map(|x| EnumOption { value: x.op.clone(), label: x.label.clone(), ..EnumOption::default() }).collect();
        for p in c.components.iter_mut().flat_map(|x| x.props.iter_mut()).filter(|p| crate::catalogue::takes_command(p)) {
            p.options.clone_from(&ops);
        }
        c.lists.native_views.extend(self.views.iter().cloned());
        if !self.library_kinds.is_empty() {
            c.lists.library_kinds.extend(self.library_kinds.iter().map(|(k, _)| k.clone()));
        }
        let view = c.components.iter_mut().filter(|x| x.kind == "NativeView").flat_map(|x| &mut x.props).find(|p| p.name == "view");
        if let Some(view) = view {
            view.options.extend(self.views.iter().cloned());
        }
        c
    }

    pub(crate) fn views(&self) -> &[EnumOption] {
        &self.views
    }
}

/// A module's component as an editor sees it.
pub(crate) fn component_spec(c: &ModuleComponent) -> ComponentSpec {
    let base = component(&c.section.component).cloned().unwrap_or_default();
    let required: Vec<PropSpec> = c.props.iter().filter(|p| p.required).cloned().collect();
    ComponentSpec {
        kind: c.kind.clone(),
        label: c.label.clone(),
        description: c.description.clone(),
        icon: if c.icon.is_empty() { "plug".into() } else { c.icon.clone() },
        category: "module".into(),
        authored: true,
        data: "none".into(),
        focus: if base.focus.is_empty() { "none".into() } else { base.focus },
        form_factors: base.form_factors,
        props: c.props.clone(),
        example: Some(json!({"id": "example", "component": c.kind, "props": example_props(&required)})),
        module: module_of(&c.kind).into(),
        expands: base.kind,
        page_kinds: c.page_kinds.clone(),
        tokens: base.tokens,
        ..ComponentSpec::default()
    }
}

/// What one use of a module's component stands for.
pub(crate) fn expand_component(c: &ModuleComponent, used: &Section) -> Section {
    let mut values: Props = c.props.iter().filter_map(|p| Some((p.name.clone(), p.default.clone()?))).collect();
    values.extend(used.props.clone());
    let mut out = fill_section(&c.section, &values, &used.id);
    out.id.clone_from(&used.id);
    out.when = match (used.when.clone(), out.when.take()) {
        (Some(a), Some(b)) => Some(Condition { all: vec![a, b], ..Condition::default() }),
        (a, b) => a.or(b),
    };
    out.live = used.live.clone().or(out.live);
    out.show_if = used.show_if.clone().or(out.show_if);
    out.repeat = used.repeat.clone().or(out.repeat);
    if !used.scope.is_empty() {
        out.scope.clone_from(&used.scope);
    } else if out.scope.is_empty() {
        out.scope = module_of(&c.kind).into();
    }
    out.locked |= used.locked;
    out
}

fn fill_section(t: &Section, values: &Props, prefix: &str) -> Section {
    let child = |c: &Section| {
        let mut out = fill_section(c, values, prefix);
        out.id = format!("{prefix}-{}", c.id).chars().take(limits::ID).collect();
        out
    };
    Section {
        repeat: t.repeat.as_ref().map(|r| crate::Repeat { source: fill_map(&r.source, values), ..r.clone() }),
        props: fill_map(&t.props, values),
        source: fill_map(&t.source, values),
        children: t.children.iter().map(child).collect(),
        ..t.clone()
    }
}

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([A-Za-z][A-Za-z0-9_]{0,47})\}\}").expect("it is a pattern"));

fn fill_map(m: &Props, values: &Props) -> Props {
    m.iter().filter_map(|(k, v)| Some((k.clone(), fill_value(v, values)?))).collect()
}

/// A value with its placeholders filled in. One that is nothing but a placeholder becomes the
/// property itself, whatever its type; `None` when that isn't set.
fn fill_value(v: &Value, values: &Props) -> Option<Value> {
    Some(match v {
        Value::String(s) => {
            if let Some(whole) = PLACEHOLDER.captures(s).filter(|m| m[0] == *s) {
                return values.get(&whole[1]).filter(|v| !v.is_null()).cloned();
            }
            PLACEHOLDER.replace_all(s, |m: &Captures<'_>| values.id(&m[1])).into_owned().into()
        }
        Value::Object(m) => fill_map(m, values).into(),
        Value::Array(l) => l.iter().filter_map(|x| fill_value(x, values)).collect(),
        v => v.clone(),
    })
}

/// The properties a template names.
pub(crate) fn placeholders(t: &Section) -> BTreeSet<String> {
    fn walk(v: &Value, out: &mut BTreeSet<String>) {
        match v {
            Value::String(s) => out.extend(PLACEHOLDER.captures_iter(s).map(|m| m[1].to_owned())),
            Value::Object(m) => m.values().for_each(|v| walk(v, out)),
            Value::Array(l) => l.iter().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    t.props.values().chain(t.source.values()).for_each(|v| walk(v, &mut out));
    t.repeat.iter().flat_map(|r| r.source.values()).for_each(|v| walk(v, &mut out));
    t.children.iter().for_each(|c| out.extend(placeholders(c)));
    out
}
