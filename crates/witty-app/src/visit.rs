// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The places that are open in the app: which page or view an address is, and the page as it is
//! now, with what was typed into it and the rest of its lists.

use crate::{
    act,
    core::{Core, Opens, clock, locked, number},
    draw::Look,
    library::Shelf,
    own,
};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, atomic::AtomicU64, atomic::Ordering},
};
use tokio::runtime::Handle;
use witty_api::{Problem, host as api};
use witty_screens::{
    Action, Again, Answer, Document, Menu, MenuLibrary, NavItem, Navigation, Node, Page, PropsExt, RenderContext, RenderError, Rereads,
    SectionItems, Viewport, catalogue, profile_for, render, render_navigation, render_section, select_page, shell_for, value_of,
};

/// The pages every server has that an app has too. The others are about a server's own things.
const STOCK: [&str; 8] = ["home", "libraries", "library", "detail", "search", "photos", "books", "games"];
/// How many places are kept open: the one that shows, and those Back goes to.
const KEPT: usize = 30;
/// How often a list is asked for more when it is brought back to where it was, or to a letter.
const MOST_PAGES: usize = 20;
/// The look pages have, as they do on a server that chose none.
const LOOK: &str = "lumen";

/// One of the module's views, as it fills a place in the app.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shows {
    /// Its name in the manifest.
    pub name: String,
    /// What it is given.
    pub params: Map<String, Value>,
    /// The item it was opened for as a reader.
    pub reads: Option<String>,
    /// It plays or reads something, and has the whole window under a bar with Back.
    pub whole: bool,
}

/// What is open.
#[derive(Debug, Clone)]
pub enum What {
    Page { page: Box<Page>, doc: Box<Document> },
    View(Shows),
}

/// A place that is open.
#[derive(Debug, Clone)]
pub struct Visit {
    pub route: String,
    pub title: String,
    pub what: What,
    pub menu: Menu,
    pub look: Look,
    /// The menu entry it belongs under.
    pub current: String,
    /// The page's filters, sort and tab, in place of what its address has.
    params: BTreeMap<String, String>,
    /// Something was typed or chosen that isn't kept yet.
    pub changed: bool,
    /// When the page came, by [`clock`]: what counts down counts from there.
    came: f64,
    /// When its live sections are asked for again.
    pub rereads: Rereads,
    /// The live sections that were near the window as it was last drawn.
    pub near: Vec<String>,
    /// Until when it knows what happened.
    heard: f64,
    /// What it plays at once in the app's own player.
    pub plays: Option<Action>,
}

/// What is to be asked for again after a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refresh {
    None,
    Page,
    Sections(Vec<String>),
}

pub(crate) type Held = Arc<Mutex<Visit>>;

/// The places that are open, the last used last.
#[derive(Default)]
pub struct Visits {
    open: Mutex<VecDeque<(u64, Held)>>,
    next: AtomicU64,
}

impl Visits {
    pub fn add(&self, v: Held) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let mut open = locked(&self.open);
        if open.len() >= KEPT {
            open.pop_front();
        }
        open.push_back((id, v));
        id
    }

    pub fn get(&self, id: u64) -> Option<Held> {
        let mut open = locked(&self.open);
        let at = open.iter().position(|(n, _)| *n == id)?;
        let v = open.remove(at)?;
        open.push_back(v.clone());
        Some(v.1)
    }
}

fn gone(what: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", what.to_owned())
}

fn failed(e: RenderError) -> Problem {
    match e {
        RenderError::NotFound => gone("It may have been removed, or its folder isn't in the app."),
        e => Problem::new(500, "WM3004", "The page couldn't be drawn", e.to_string()),
    }
}

/// An address in the app: its path and what its query gives.
pub(crate) fn split(route: &str) -> (&str, BTreeMap<String, String>) {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let plain = |s: &str| percent_encoding::percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned();
    let pairs = query.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, "")));
    (path, pairs.map(|(k, v)| (plain(k), plain(v))).collect())
}

/// Where an address leads.
enum Leads {
    Page(Box<Page>),
    View(Shows),
}

impl Core {
    /// Finds what an address opens. `given` gets what its path and query give.
    fn leads(&self, rt: &Handle, route: &str, libraries: &[api::Library], given: &mut BTreeMap<String, String>) -> Result<Leads, Problem> {
        let own_page = |id: &str, given: &BTreeMap<String, String>| own::page(self, id, given).map(|p| Leads::Page(Box::new(p)));
        let (path, query) = split(route);
        given.extend(query);
        let segments: Vec<String> =
            path.trim_matches('/').split('/').map(|s| split(&format!("?s={s}")).1.remove("s").unwrap_or_default()).collect();
        let part = |i: usize| segments.get(i).map_or("", String::as_str);
        if segments.iter().all(String::is_empty) {
            return self.first(given).ok_or_else(|| gone("the module has nothing to show"));
        }
        match (part(0), part(1)) {
            ("view", name) if !name.is_empty() => {
                let name = name.strip_prefix(&format!("{}.", self.setup.manifest.id)).unwrap_or(name);
                self.setup.manifest.views.get(name).ok_or_else(|| gone(&format!("the module has no view {name}")))?;
                let params = given.iter().map(|(k, v)| (k.clone(), Value::from(v.clone()))).collect();
                return Ok(Leads::View(Shows { name: name.into(), params, reads: None, whole: false }));
            }
            ("play" | "watch" | "read" | "game", id) if !id.is_empty() => {
                let i = rt.block_on(self.item(id))?;
                return match self.opens(&i) {
                    Some(Opens::Player(name)) => {
                        let mut params: Map<String, Value> = given.iter().map(|(k, v)| (k.clone(), Value::from(v.clone()))).collect();
                        params.insert("item".into(), i.id.into());
                        // From where it was left, unless it is to start again.
                        let left = i.watched.first().filter(|w| !w.done).and_then(|w| w.position).filter(|p| *p > 0.0);
                        params.remove("resume");
                        let asked = given.get("at").and_then(|a| a.parse::<f64>().ok()).filter(|a| a.is_finite() && *a >= 0.0);
                        let left = left.filter(|_| given.get("resume").is_none_or(|r| r != "false"));
                        match asked.or(left) {
                            Some(at) => params.insert("at".into(), at.into()),
                            None => params.remove("at"),
                        };
                        Ok(Leads::View(Shows { name, params, reads: None, whole: true }))
                    }
                    Some(Opens::Reader(name)) => Ok(Leads::View(Shows { name, params: Map::new(), reads: Some(i.id), whole: true })),
                    // The app's own player has no place of its own: it plays over the item's page.
                    Some(Opens::Shared) => self.leads(rt, &format!("/item/{}", witty_api::rt::escape(&i.id)), libraries, given),
                    Some(Opens::Route(r)) if split(&r).0 != path => self.leads(rt, &r, libraries, given),
                    _ => self.missing(given, &format!("{} opens nothing of this kind on its own.", self.name)),
                };
            }
            ("settings", _) => return own_page(own::SETTINGS, given).ok_or_else(|| gone("there are no settings")),
            // A view asks for it by this name: the app's folders are the first of its settings.
            ("page", "folders") => return own_page(own::SETTINGS, given).ok_or_else(|| gone("there are no settings")),
            _ => {}
        }
        let Some(found) = self.ui.route(route) else { return Err(gone(&format!("nothing is at {path}"))) };
        given.extend(found.params);
        if !found.native.is_empty() {
            return self.missing(given, "A server draws this screen: it is about its people and devices.");
        }
        let id = found.page.as_str();
        if let Some(p) = own_page(id, given) {
            return Ok(p);
        }
        if let Some(p) = self.ui.page(id) {
            return Ok(Leads::Page(Box::new(p.clone())));
        }
        if !self.has_stock(id, |k| given.contains_key(k)) {
            return self.missing(given, "This page shows what a server keeps, and the app has none.");
        }
        let library = given.get("library").and_then(|l| libraries.iter().find(|x| x.id == *l || number(&x.id).to_string() == *l));
        if given.contains_key("library") && library.is_none() {
            return Err(gone("that folder isn't in the app"));
        }
        let item = given.get("item").map(|i| rt.block_on(self.item(i))).transpose()?;
        // The page is named after what it shows, as a server names it.
        if let Some(i) = &item {
            given.insert("title".into(), i.title.clone());
        }
        // A file that was opened on its own is of a kind too, though its folder isn't one of the app's.
        let loose = item.as_ref().filter(|i| libraries.iter().all(|l| l.id != i.library)).and_then(|i| rt.block_on(self.whose(i)));
        let of = item.as_ref().and_then(|i| libraries.iter().find(|l| l.id == i.library)).or(loose.as_ref()).or(library);
        if let Some(l) = of {
            given.insert("libraryKind".into(), l.kind.clone());
            given.insert("libraryName".into(), l.name.clone());
        }
        if let Some(l) = library {
            given.insert("library".into(), number(&l.id).to_string());
        }
        let kind = catalogue::stock_page(id).map_or(id, |p| p.kind.as_str());
        let stock = catalogue::stock_page_ids().filter_map(catalogue::stock_page).filter(|p| p.kind == kind);
        let mut pages: Vec<&Page> = self.ui.pages().filter(|p| p.kind == kind && kind != "custom").collect();
        pages.extend(stock.map(|p| -> &Page { p }));
        // The module's own page for a kind of library it has comes before the built-in one.
        let own = library.filter(|_| kind == "library").and_then(|l| self.ui.library_page(&l.kind));
        let page = own.or_else(|| {
            select_page(
                pages,
                kind,
                library.map_or(0, |l| number(&l.id)),
                of.map_or("", |l| &l.kind),
                item.as_ref().map_or("", |i| &i.kind),
            )
        });
        let mut page = self.ui.with_inserts(page.ok_or_else(|| gone(&format!("there is no page {id}")))?.clone());
        // A server's own setup, which the app has its own first page for.
        page.sections.retain(|s| !matches!(s.id.as_str(), "setup" | "welcome") || page.id != "home");
        if page.id == "home" && libraries.is_empty() {
            page.sections.insert(0, self.no_folders());
        }
        Ok(Leads::Page(Box::new(page)))
    }

    /// Whether the app has one of the pages every server has, with what it is given.
    pub fn has_stock(&self, id: &str, given: impl Fn(&str) -> bool) -> bool {
        STOCK.contains(&id) && self.has_shelves() && !["person", "collection", "album", "artist", "show"].iter().any(|k| given(k))
    }

    /// The place the app starts at: the first page for one that has no folder yet, then the module's own
    /// home when it has one, a server's home over its folders for a module that scans, else the module's
    /// first page or view.
    fn first(&self, given: &mut BTreeMap<String, String>) -> Option<Leads> {
        let boxed = |p: Page| Leads::Page(Box::new(p));
        if !self.kinds().is_empty() {
            if !self.config().welcomed {
                return own::page(self, own::WELCOME, given).map(boxed);
            }
            if let Some(home) = self.own_home() {
                return Some(home);
            }
            let mut home = self.ui.with_inserts(catalogue::stock_page("home")?.clone());
            home.sections.retain(|s| !matches!(s.id.as_str(), "setup" | "welcome"));
            if self.config().folders.is_empty() {
                home.sections.insert(0, self.no_folders());
            }
            return Some(boxed(home));
        }
        if let Some(home) = self.own_home() {
            return Some(home);
        }
        if let Some(p) = self.first_page() {
            return Some(boxed(p.clone()));
        }
        let (e, views) = (&self.setup.manifest.extends, &self.setup.manifest.views);
        // A player or a reader shows nothing on its own, so another view comes first.
        let plain = |n: &&String| {
            !e.players.iter().any(|p| p.view == **n) && !e.readers.iter().any(|r| r.view == **n) && views[*n].display != "dialog"
        };
        match views.keys().find(plain) {
            Some(name) => Some(Leads::View(Shows { name: name.clone(), params: Map::new(), reads: None, whole: false })),
            None => own::page(self, own::SETTINGS, given).map(boxed),
        }
    }

    /// The first page of the module's own.
    fn first_page(&self) -> Option<&Page> {
        let named = self.ui.navigation().find_map(|n| self.ui.page(&n.page));
        named.or_else(|| self.ui.pages().find(|p| p.id.split('-').next() != Some(own::MODULE)))
    }

    /// The home the module itself has: that of the world its first page is in.
    fn own_home(&self) -> Option<Leads> {
        let mut home = self.ui.world_home(self.first_page()?)?.clone();
        if !self.kinds().is_empty() && self.config().folders.is_empty() {
            home.sections.insert(0, self.no_folders());
        }
        Some(Leads::Page(Box::new(home)))
    }

    fn no_folders(&self) -> witty_screens::Section {
        let props = json!({"tone": "info", "title": "There is no folder yet", "text": format!("Add a folder, and {} shows what is in it.", self.name), "buttonLabel": "Add a folder", "to": "/page/wittyapp-welcome"});
        witty_screens::Section {
            id: "wittyapp-none".into(),
            component: "Notice".into(),
            props: props.as_object().cloned().unwrap_or_default(),
            ..Default::default()
        }
    }

    fn missing(&self, given: &mut BTreeMap<String, String>, why: &str) -> Result<Leads, Problem> {
        given.insert("why".into(), why.into());
        own::page(self, own::MISSING, given).map(|p| Leads::Page(Box::new(p))).ok_or_else(|| gone(why))
    }

    /// The menu: home, the folders, what the module's screens and its manifest add, and the settings.
    fn navigation(&self) -> Navigation {
        let to = |places: &[(&str, &str)]| places.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let mut items = Vec::new();
        if self.has_shelves() {
            items.push(NavItem { id: "home".into(), kind: "page".into(), page: "home".into(), ..NavItem::default() });
            items.push(NavItem {
                id: "libraries".into(),
                kind: "libraries".into(),
                placement: to(&[("desktop", "primary"), ("phone", "more")]),
                ..NavItem::default()
            });
            items.push(NavItem {
                id: "search".into(),
                kind: "page".into(),
                page: "search".into(),
                placement: to(&[("desktop", "end")]),
                ..NavItem::default()
            });
        }
        items.extend(self.ui.navigation().filter(|n| n.page.is_empty() || self.ui.page(&n.page).is_some()).cloned());
        let m = &self.setup.manifest;
        let taken = |route: &str, items: &[NavItem]| {
            items.iter().any(|n| n.route == route || (!n.page.is_empty() && route == format!("/page/{}", n.page)))
        };
        for c in &m.extends.menus {
            let a = own::runs(&c.run, &c.id, "", "", "");
            let route = if a.kind == "navigate" { a.to } else { format!("/run/{}", c.id) };
            if !taken(&route, &items) {
                items.push(NavItem {
                    id: format!("menu-{}", c.id),
                    kind: "route".into(),
                    label: c.label.clone(),
                    icon: c.icon.clone(),
                    route,
                    ..NavItem::default()
                });
            }
        }
        // A module of views alone has them for its menu.
        if self.ui.navigation().next().is_none() && m.extends.menus.is_empty() {
            let e = &m.extends;
            for (name, v) in m.views.iter().filter(|(n, v)| {
                v.display != "dialog" && !e.players.iter().any(|p| p.view == **n) && !e.readers.iter().any(|r| r.view == **n)
            }) {
                let label = if v.title.is_empty() { name } else { &v.title }.clone();
                items.push(NavItem {
                    id: format!("view-{name}"),
                    kind: "route".into(),
                    label,
                    route: format!("/view/{name}"),
                    ..NavItem::default()
                });
            }
        }
        Navigation { items }
    }

    /// What a page is drawn for.
    fn context<'a>(
        &'a self,
        look: &Look,
        shelf: &'a Shelf<'a>,
        given: &BTreeMap<String, String>,
        params: &BTreeMap<String, String>,
    ) -> RenderContext<'a> {
        let viewport = Viewport { width: look.width as i64, height: look.height as i64 };
        let mut vars: BTreeMap<String, String> = given.clone();
        let query = params.get("q").or_else(|| given.get("q")).cloned().unwrap_or_default();
        let flags = [("hasQuery", !query.trim().is_empty()), ("librariesEmpty", shelf.libraries.is_empty())];
        vars.insert("query".into(), query);
        let mut capabilities = vec!["moduleViews".to_owned()];
        capabilities.extend(look.touch.then(|| "touch".to_owned()));
        capabilities.extend(look.reduce_motion.then(|| "reducedMotion".to_owned()));
        let zone = jiff::tz::TimeZone::get(&look.zone).unwrap_or_else(|_| jiff::tz::TimeZone::system());
        let mut all = given.clone();
        all.extend(params.clone());
        RenderContext {
            platform: "desktop".into(),
            profile: profile_for(look.form(), "").with_viewport(&viewport),
            viewport,
            locale: look.locale.clone(),
            capabilities,
            tools: self.tools(),
            admin: true,
            user_name: self.me.name.clone(),
            server_name: self.name.clone(),
            modules: vec![self.setup.manifest.id.clone(), own::MODULE.into()],
            // The app is its one person's own, and no switch is off for an administrator.
            switches_on: self.setup.manifest.declares.parental.iter().map(|n| format!("{}.{}", self.setup.manifest.id, n.id)).collect(),
            library_kinds: shelf.libraries.iter().map(|l| l.kind.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
            flags: flags.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            now: jiff::Timestamp::now().to_zoned_datetime(zone),
            vars,
            params: all,
            scopes: self.ui.scopes(),
            resolver: Some(shelf),
            ui: Some(&self.ui),
            experience: catalogue::experience(LOOK),
            ..RenderContext::default()
        }
    }

    /// Opens an address. `kept` are the filters, sort and tab it had. It waits for the host, so it isn't
    /// for the runtime's own threads.
    pub fn visit(self: &Arc<Self>, rt: &Handle, route: &str, look: &Look, kept: BTreeMap<String, String>) -> Result<Visit, Problem> {
        let heard = clock();
        let libraries = rt.block_on(self.libraries());
        let mut given = BTreeMap::new();
        let leads = self.leads(rt, route, &libraries, &mut given)?;
        let shelf = Shelf { core: self, rt: rt.clone(), libraries: &libraries, params: &given };
        let ctx = self.context(look, &shelf, &given, &kept);
        let menu = {
            let shown: Vec<MenuLibrary> = libraries
                .iter()
                .map(|l| MenuLibrary { id: number(&l.id), name: l.name.clone(), kind: l.kind.clone(), count: l.item_count })
                .collect();
            let page = |id: &str| self.ui.page(id).or_else(|| catalogue::stock_page(id));
            let mut menu = render_navigation(&self.navigation(), &page, &shown, &ctx);
            self.prune_menu(&mut menu);
            menu.shell = catalogue::experience(LOOK).map(|l| shell_for(l, look.form()));
            menu
        };
        let path = split(route).0;
        let current = menu.items.iter().find(|e| split(&e.route).0 == path).or_else(|| {
            let l = given.get("library")?;
            menu.items.iter().find(|e| e.params.get("library") == Some(l))
        });
        let current = current.map(|e| e.id.clone()).unwrap_or_default();
        let (title, what) = match leads {
            Leads::Page(page) => {
                let mut doc = render(&page, &ctx).map_err(failed)?;
                self.prune(&mut doc.root);
                self.follow_all(&doc.root);
                let title = if doc.page.title.is_empty() { self.name.clone() } else { doc.page.title.clone() };
                (title, What::Page { page, doc: Box::new(doc) })
            }
            Leads::View(mut v) => {
                rt.block_on(async {
                    let mut own: BTreeMap<String, Value> = std::mem::take(&mut v.params).into_iter().collect();
                    self.real(&mut own).await;
                    v.params = own.into_iter().collect();
                });
                let title = self.setup.manifest.views.get(&v.name).map(|x| x.title.clone()).filter(|t| !t.is_empty());
                let item = v.reads.clone().or_else(|| v.params.get("item").and_then(Value::as_str).map(str::to_owned));
                let of = item.filter(|_| v.whole).and_then(|i| rt.block_on(self.item(&i)).ok()).map(|i| i.title);
                (of.or(title).unwrap_or_else(|| self.name.clone()), What::View(v))
            }
        };
        let came = clock();
        Ok(Visit {
            route: route.into(),
            title,
            what,
            menu,
            look: look.clone(),
            current,
            params: kept,
            changed: false,
            came,
            rereads: Rereads::new(came),
            near: Vec::new(),
            heard,
            plays: self.plays_at(rt, route),
        })
    }

    /// What opening an address plays at once: an item that the app's own player plays.
    fn plays_at(&self, rt: &Handle, route: &str) -> Option<Action> {
        let (path, given) = split(route);
        let (first, id) = path.trim_matches('/').split_once('/')?;
        if !matches!(first, "play" | "watch") {
            return None;
        }
        let id = percent_encoding::percent_decode_str(id).decode_utf8_lossy();
        let i = rt.block_on(self.item(&id)).ok()?;
        if self.opens(&i) != Some(Opens::Shared) {
            return None;
        }
        let mut a = Action::play(i.id);
        if let Some(at) = given.get("at").and_then(|a| a.parse::<f64>().ok()) {
            a = a.with("at", at);
        }
        Some(if given.get("resume").is_some_and(|r| r == "false") { a.with("resume", false) } else { a })
    }

    /// Notes what the live sections of a page follow.
    fn follow_all(&self, n: &Node) {
        if let Some(l) = n.live.as_ref().filter(|l| !l.topic.is_empty()) {
            self.follow(&l.topic);
        }
        n.children.iter().for_each(|c| self.follow_all(c));
    }
}

/// Finds a node of a page to change it.
fn find<'n>(n: &'n mut Node, id: &str) -> Option<&'n mut Node> {
    if n.id == id {
        return Some(n);
    }
    n.children.iter_mut().find_map(|c| find(c, id))
}

/// The node, by what `is` says of it.
fn any<'n>(n: &'n Node, is: &dyn Fn(&Node) -> bool) -> Option<&'n Node> {
    if is(n) { Some(n) } else { n.children.iter().find_map(|c| any(c, is)) }
}

/// Every node that has a control with a name.
fn controls(n: &Node, out: &mut Vec<Node>) {
    if n.props.object("control").is_some_and(|c| !c.text("name").is_empty()) {
        out.push(Node { children: Vec::new(), ..n.clone() });
    }
    n.children.iter().for_each(|c| controls(c, out));
}

/// The value of every control in a part of a page, by name.
fn values(n: &Node) -> BTreeMap<String, Value> {
    let mut all = Vec::new();
    controls(n, &mut all);
    let names: std::collections::BTreeSet<&str> = all.iter().filter_map(|n| n.props.object("control")).map(|c| c.text("name")).collect();
    names.into_iter().map(|name| (name.to_owned(), value_of(&all, name))).collect()
}

fn rows(n: &Node) -> Vec<&Node> {
    n.children.iter().filter(|c| witty_screens::shown(c, &n.children)).flat_map(|c| std::iter::once(c).chain(rows(c))).collect()
}

fn each_control(n: &mut Node, with: &mut dyn FnMut(&mut Map<String, Value>)) {
    if let Some(Value::Object(c)) = n.props.get_mut("control") {
        with(c);
    }
    n.children.iter_mut().for_each(|c| each_control(c, with));
}

impl Visit {
    pub fn doc(&self) -> Option<&Document> {
        match &self.what {
            What::Page { doc, .. } => Some(doc),
            What::View(_) => None,
        }
    }

    fn doc_mut(&mut self) -> Option<&mut Document> {
        match &mut self.what {
            What::Page { doc, .. } => Some(doc),
            What::View(_) => None,
        }
    }

    /// The page's ID, as a command says where it came from.
    pub fn screen(&self) -> String {
        self.doc().map(|d| d.page.id.clone()).unwrap_or_default()
    }

    /// Asks for the page again: at this window, with these filters. What was opened or fetched of it
    /// stays, and what was typed into it only when `typed` says so.
    pub fn again(&mut self, core: &Arc<Core>, rt: &Handle, look: &Look, typed: bool) -> Result<(), Problem> {
        let mut new = core.visit(rt, &self.route, look, self.params.clone())?;
        if let (Some(old), true) = (self.doc(), new.doc().is_some()) {
            // As much of each list as was there.
            fn long(n: &Node, out: &mut Vec<(String, usize)>) {
                if n.props.object("more").is_some() || n.children.len() > 20 {
                    out.push((n.id.clone(), n.children.len()));
                }
                n.children.iter().for_each(|c| long(c, out));
            }
            let mut lists = Vec::new();
            long(&old.root, &mut lists);
            for (id, many) in lists {
                new.grow(core, rt, &id, many)?;
            }
            let typed = typed && self.changed;
            if let Some(doc) = new.doc_mut() {
                // What was opened, paused and switched on the page itself.
                doc.keep(old);
                if typed {
                    for (name, v) in &values(&old.root) {
                        doc.set_value(name, v);
                    }
                }
            }
            new.changed = typed;
            // A command's faster rereads go on, and what just came isn't due yet.
            new.rereads = self.rereads.clone();
            let now = clock();
            new.live().iter().for_each(|id| new.rereads.done(id, now));
            new.near = std::mem::take(&mut self.near);
        }
        *self = new;
        Ok(())
    }

    /// Sets one of the page's filters, its sort or its tab, and asks for it again.
    pub fn param(&mut self, core: &Arc<Core>, rt: &Handle, look: &Look, set: &BTreeMap<String, String>) -> Result<(), Problem> {
        let before = self.params.clone();
        for (k, v) in set {
            // An empty one takes the page's own away too.
            self.params.insert(k.clone(), v.clone());
        }
        let asked = self.again(core, rt, look, false);
        if asked.is_err() {
            self.params = before;
        }
        asked
    }

    /// The page's live sections.
    fn live(&self) -> Vec<String> {
        fn walk(n: &Node, out: &mut Vec<String>) {
            if n.live.is_some() {
                out.push(n.id.clone());
            }
            n.children.iter().for_each(|c| walk(c, out));
        }
        let mut out = Vec::new();
        self.doc().iter().for_each(|d| walk(&d.root, &mut out));
        out
    }

    /// How many seconds ago the page came.
    pub fn elapsed(&self) -> i64 {
        (clock() - self.came) as i64
    }

    /// Hears what happened since it last did: the sections that follow it are due.
    pub fn catch_up(&mut self, core: &Core) {
        let now = clock();
        let since = core.since(self.heard);
        if let What::Page { doc, .. } = &self.what {
            since.iter().for_each(|topic| self.rereads.changed(doc, topic));
        }
        self.heard = now;
    }

    /// What the countdowns that ran out ask for, each once, and what is to be asked for again now.
    pub fn due(&mut self, core: &Core) -> (Vec<(String, Action)>, Again) {
        self.catch_up(core);
        let elapsed = self.elapsed();
        let What::Page { doc, .. } = &mut self.what else { return Default::default() };
        let asks = doc.expired(elapsed);
        asks.iter().for_each(|(id, _)| doc.ran_out(id));
        let near: Vec<&str> = self.near.iter().map(String::as_str).collect();
        (asks, self.rereads.due(doc, &near, false, clock()))
    }

    /// Asks for a section again as it is now, with as much of its list as was there. One that isn't on the
    /// page any more goes.
    pub fn reread(&mut self, core: &Arc<Core>, rt: &Handle, node: &str) -> Result<(), Problem> {
        let Some(many) = self.doc().and_then(|d| d.find(node)).map(|n| n.children.len()) else { return Ok(()) };
        let got = match self.section(core, rt, node, 0, "") {
            Err(p) if p.status == 404 => {
                self.drop_section(node);
                Ok(())
            }
            Ok(()) => self.grow(core, rt, node, many),
            e => e,
        };
        self.rereads.done(node, clock());
        got
    }

    /// Asks again for what an answer says.
    pub fn refresh(&mut self, core: &Arc<Core>, rt: &Handle, look: &Look, what: &Refresh, typed: bool) -> Result<(), Problem> {
        match what {
            Refresh::None => Ok(()),
            Refresh::Page => self.again(core, rt, look, typed),
            Refresh::Sections(ids) => {
                self.changed &= typed;
                ids.iter().try_for_each(|id| self.reread(core, rt, id))
            }
        }
    }

    /// Fetches a list until it is as long as it was, or there is no more of it.
    fn grow(&mut self, core: &Arc<Core>, rt: &Handle, node: &str, many: usize) -> Result<(), Problem> {
        for _ in 0..MOST_PAGES {
            let Some(n) = self.doc().and_then(|d| d.find(node)).filter(|n| n.children.len() < many) else { break };
            let Some(url) = n.props.object("more").map(|m| m.text("url").to_owned()) else { break };
            self.more(core, rt, node, &url)?;
        }
        Ok(())
    }

    fn drop_section(&mut self, node: &str) {
        fn drop_from(n: &mut Node, id: &str) {
            n.children.retain(|c| c.id != id);
            n.children.iter_mut().for_each(|c| drop_from(c, id));
        }
        if let Some(d) = self.doc_mut() {
            drop_from(&mut d.root, node);
        }
    }

    /// Gets the rest of a list, or one that waited until it was near the window.
    pub fn more(&mut self, core: &Arc<Core>, rt: &Handle, node: &str, url: &str) -> Result<(), Problem> {
        let What::Page { page, .. } = &self.what else { return Ok(()) };
        let (path, mut asked) = split(url);
        // Only a list of this page is asked for, whatever the address says.
        if !path.contains(&format!("/screens/{}/sections/", page.id)) {
            return Err(gone("that isn't a part of this page"));
        }
        let offset = asked.remove("cursor").and_then(|c| c.parse().ok()).unwrap_or(0);
        let season = asked.remove("season").unwrap_or_default();
        self.section(core, rt, node, offset, &season)
    }

    /// Gets a section from `offset` on, or with 0 as it is now, and puts it into the page.
    fn section(&mut self, core: &Arc<Core>, rt: &Handle, node: &str, offset: usize, season: &str) -> Result<(), Problem> {
        let (look, elapsed) = (self.look.clone(), self.elapsed());
        let What::Page { page, doc } = &mut self.what else { return Ok(()) };
        let libraries = rt.block_on(core.libraries());
        let mut given = BTreeMap::new();
        core.leads(rt, &self.route, &libraries, &mut given)?;
        let shelf = Shelf { core, rt: rt.clone(), libraries: &libraries, params: &given };
        let ctx = core.context(&look, &shelf, &given, &self.params);
        let mut got = render_section(page, node, offset, season, &ctx).map_err(failed)?;
        core.prune_section(&mut got);
        core.follow_all(&Node { live: got.live.clone(), children: got.items.clone(), ..Node::default() });
        let there = doc.find(node);
        // A section that has nothing, and says nothing about it, isn't on the page unless it may fill up again.
        let says = |p: &witty_screens::Props| p.contains_key("emptyText") || p.contains_key("emptyAction");
        let waits = got.live.is_some() || there.is_some_and(|n| n.live.is_some() || says(&n.props)) || says(&got.props);
        if got.state == "empty" && !waits {
            self.drop_section(node);
            return Ok(());
        }
        if !got.replace {
            // Two answers to one question don't show anything twice.
            let ids: std::collections::HashSet<&str> = there.iter().flat_map(|n| &n.children).map(|c| c.id.as_str()).collect();
            got.items.retain(|c| !ids.contains(c.id.as_str()));
        }
        // What someone is typing in it stays.
        let typed = there.filter(|_| self.changed && got.replace).map(values).unwrap_or_default();
        doc.apply(got, elapsed);
        for (name, v) in &typed {
            doc.set_value(name, v);
        }
        Ok(())
    }

    /// Brings a list as far as the first title that starts with a letter. The answer is its node.
    pub fn jump(&mut self, core: &Arc<Core>, rt: &Handle, list: &str, letter: &str) -> Result<Option<String>, Problem> {
        let starts = |n: &Node| {
            let first = n.props.text("title").chars().next();
            if letter == "#" {
                first.is_some_and(|c| !c.is_alphabetic())
            } else {
                first.is_some_and(|c| c.to_uppercase().eq(letter.chars()))
            }
        };
        for _ in 0..=MOST_PAGES {
            let Some(n) = self.doc().and_then(|d| any(&d.root, &|n| n.id == list)) else { return Ok(None) };
            if let Some(c) = n.children.iter().find(|c| starts(c)) {
                return Ok(Some(c.id.clone()));
            }
            let Some(url) = n.props.object("more").map(|m| m.text("url").to_owned()) else { return Ok(None) };
            self.more(core, rt, list, &url)?;
        }
        Ok(None)
    }

    /// The choices a dock's button opens: those of the filter bar of its list.
    pub fn choices(&self, sort: bool, target: &str) -> Vec<Value> {
        let bar = self.doc().and_then(|d| {
            any(&d.root, &|n| {
                n.component == "FilterBar" && (target.is_empty() || n.props.text("target") == target || n.props.text("target").is_empty())
            })
        });
        let Some(bar) = bar else { return Vec::new() };
        if sort {
            return crate::draw::choice(bar, "sort").into_iter().collect();
        }
        let fields = bar.props.get("fields").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object);
        fields.filter_map(|f| crate::draw::choice(bar, f.text("id"))).collect()
    }

    /// Changes a control, and answers the action that keeps it at once, if it has one, with what the
    /// control was. Checks and radios that share a name are one choice, and its value is all of it.
    pub fn set(&mut self, node: &str, value: &Value) -> Option<(Action, Value)> {
        let doc = self.doc_mut()?;
        let was = {
            let c = doc.find(node)?.props.object("control")?;
            if c.flag("disabled", false) {
                return None;
            }
            let mut all = Vec::new();
            controls(&doc.root, &mut all);
            value_of(&all, c.text("name"))
        };
        let c = find(&mut doc.root, node)?.props.get_mut("control")?.as_object_mut()?;
        c.insert("value".into(), value.clone());
        c.remove("error");
        let (name, kind, option) = (c.text("name").to_owned(), c.text("type").to_owned(), c.text("option").to_owned());
        let (save, keeps) = (c.get("save").cloned(), c.flag("keep", false));
        let whole = if kind == "radio" && *value == true {
            option.into()
        } else {
            let mut all = Vec::new();
            controls(&doc.root, &mut all);
            value_of(&all, &name)
        };
        // What follows it comes or goes with it.
        if !name.is_empty() {
            doc.set_value(&name, &whole);
        }
        let Some(save) = save else {
            // One the page keeps for itself is never sent, so nothing waits to be kept.
            self.changed |= !keeps;
            return None;
        };
        let mut save: Action = serde_json::from_value(save).ok()?;
        save.params.insert("name".into(), name.clone().into());
        save.params.insert("value".into(), whole.clone());
        save.params.insert("values".into(), json!({ name: whole }));
        Some((save, was))
    }

    /// Puts a control back to what it was.
    pub fn put_back(&mut self, node: &str, was: &Value) {
        if let Some(d) = self.doc_mut()
            && let Some(name) = d.find(node).and_then(|n| n.props.object("control")).map(|c| c.text("name").to_owned())
        {
            d.set_value(&name, was);
        }
    }

    /// What sending a form asks: its command with what was typed, or what is wrong with it, which the
    /// page then shows.
    pub fn send(&mut self, node: &str) -> Result<Action, bool> {
        let form = self.doc().and_then(|d| any(&d.root, &|n| n.id == node)).ok_or(false)?;
        let values = witty_screens::form_values(form);
        let wrong = act::check(&rows(form), &values);
        if !wrong.is_empty() {
            self.errors(&wrong);
            return Err(true);
        }
        let mut a = form.action.as_deref().cloned().ok_or(false)?;
        a.params.insert("values".into(), values.into());
        self.errors(&BTreeMap::new());
        Ok(a)
    }

    /// Shows what is wrong by the controls it is about, and takes away what was wrong before.
    fn errors(&mut self, wrong: &BTreeMap<String, String>) {
        if let Some(d) = self.doc_mut() {
            each_control(&mut d.root, &mut |c| match wrong.get(c.text("name")) {
                Some(why) => drop(c.insert("error".into(), why.clone().into())),
                None => drop(c.remove("error")),
            });
        }
    }

    /// Sets controls by name: what a picker answered.
    pub fn fill(&mut self, set: &BTreeMap<String, Value>) {
        if set.is_empty() {
            return;
        }
        self.changed = true;
        if let Some(d) = self.doc_mut() {
            for (name, v) in set {
                d.set_value(name, v);
            }
            each_control(&mut d.root, &mut |c| {
                if set.contains_key(c.text("name")) {
                    c.remove("error");
                }
            });
        }
    }

    pub fn overview(&mut self, node: &str) {
        if let Some(d) = self.doc_mut() {
            d.toggle_overview(node);
        }
    }

    /// Stops asking for a live section again, or goes on.
    pub fn pause(&mut self, node: &str) {
        if let Some(d) = self.doc_mut() {
            d.toggle_pause(node);
        }
    }

    /// Does what an answer says of the page itself, and gives what is to be asked for again.
    pub fn answered(&mut self, core: &Core, a: &Answer) -> Refresh {
        self.errors(&a.errors);
        if !a.errors.is_empty() {
            return Refresh::None;
        }
        self.changed = false;
        self.rereads.answered(a, clock());
        let elapsed = self.elapsed();
        if let Some(d) = self.doc_mut() {
            for n in &a.replace {
                let mut n = n.clone();
                core.prune(&mut n);
                core.follow_all(&n);
                let Some(there) = find(&mut d.root, &n.id) else { continue };
                (there.component, there.show_if, there.live) = (n.component, n.show_if, n.live.clone());
                let next = n.props.object("more").map(|m| m.text("url").to_owned()).unwrap_or_default();
                let got = SectionItems {
                    section: n.id,
                    items: n.children,
                    props: n.props,
                    action: n.action,
                    live: n.live,
                    state: n.state,
                    replace: true,
                    next,
                    ..SectionItems::default()
                };
                d.apply(got, elapsed);
            }
        }
        match &a.refresh {
            Some(Value::Bool(true)) => Refresh::Page,
            Some(Value::Array(l)) if !l.is_empty() => Refresh::Sections(l.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
            _ => Refresh::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_with_what_it_gives() {
        let (path, q) = split("/view/play?item=a%20b&x=1+2&z");
        assert_eq!(path, "/view/play");
        assert_eq!((q["item"].as_str(), q["x"].as_str(), q["z"].as_str()), ("a b", "1 2", ""));
    }

    fn page(root: Value) -> Visit {
        let doc: Document =
            serde_json::from_value(json!({"version": 9, "page": {"id": "m-p", "kind": "custom", "title": "P"}, "root": root})).unwrap();
        Visit {
            route: "/page/m-p".into(),
            title: "P".into(),
            what: What::Page { page: Box::default(), doc: Box::new(doc) },
            menu: Menu::default(),
            look: Look::default(),
            current: String::new(),
            params: BTreeMap::new(),
            changed: false,
            came: clock(),
            rereads: Rereads::new(clock()),
            near: Vec::new(),
            heard: clock(),
            plays: None,
        }
    }

    #[test]
    fn a_form_is_sent_with_what_was_typed_and_not_while_it_is_wrong() {
        let row = |id: &str, c: Value| json!({"type": "ListItem", "id": id, "props": {"title": id, "control": c}});
        let mut v = page(json!({"type": "Stack", "id": "root", "children": [{
            "type": "Form", "id": "f", "action": {"type": "command", "op": "m:save"},
            "children": [{"type": "List", "id": "l", "children": [
                row("a", json!({"type": "field", "name": "a", "required": true, "value": ""})),
                row("r1", json!({"type": "radio", "name": "r", "option": "1", "value": true})),
                row("r2", json!({"type": "radio", "name": "r", "option": "2", "value": false})),
            ]}],
        }]}));
        assert_eq!(v.send("f"), Err(true));
        assert!(v.set("a", &json!("x")).is_none() && v.set("r2", &json!(true)).is_none());
        assert!(v.changed);
        assert_eq!(v.send("f").unwrap().params["values"], json!({"a": "x", "r": "2"}));
    }

    #[test]
    fn what_is_kept_at_once_can_be_put_back() {
        let c = json!({"type": "switch", "name": "s", "value": false, "save": {"type": "command", "op": "m:keep"}});
        let mut v = page(json!({"type": "List", "id": "root", "children": [{"type": "ListItem", "id": "a", "props": {"control": c}}]}));
        let (save, was) = v.set("a", &json!(true)).unwrap();
        assert_eq!(
            (save.params["value"].clone(), save.params["values"].clone(), was.clone()),
            (json!(true), json!({"s": true}), json!(false))
        );
        v.put_back("a", &was);
        assert_eq!(v.doc().unwrap().root.children[0].props["control"]["value"], false);
    }

    #[test]
    fn a_choice_that_could_not_be_kept_is_the_one_before_again() {
        let radio = |o: &str, on: bool| {
            let c = json!({"type": "radio", "name": "r", "option": o, "value": on, "save": {"type": "command", "op": "m:keep"}});
            json!({"type": "ListItem", "id": o, "props": {"control": c}})
        };
        let mut v = page(json!({"type": "List", "id": "root", "children": [radio("one", true), radio("two", false)]}));
        let (save, was) = v.set("two", &json!(true)).unwrap();
        assert_eq!((save.params["value"].clone(), was.clone()), (json!("two"), json!("one")));
        v.put_back("two", &was);
        assert_eq!(values(&v.doc().unwrap().root)["r"], "one");
    }

    #[test]
    fn a_countdown_that_ran_out_asks_once() {
        let mut v = page(json!({"type": "Page", "id": "root", "children": [
            {"type": "Countdown", "id": "c", "props": {"seconds": 5, "expired": {"type": "command", "op": "refresh"}}}]}));
        assert_eq!(v.doc().unwrap().expires(v.elapsed()), Some(5));
        v.came -= 6.0;
        assert_eq!(v.doc().unwrap().expired(v.elapsed()).len(), 1);
        v.doc_mut().unwrap().ran_out("c");
        assert_eq!(v.doc().unwrap().expires(v.elapsed()), None);
    }
}
