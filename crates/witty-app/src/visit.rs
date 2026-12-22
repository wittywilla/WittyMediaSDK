// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The places that are open in the app: which page or view an address is, and the page as it is
//! now, with what was typed into it and the rest of its lists.

use crate::{
    act,
    core::{Core, Opens, locked, number},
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
    Action, Answer, Document, Menu, MenuLibrary, NavItem, Navigation, Node, Page, PropsExt, RenderContext, RenderError, Viewport,
    catalogue, profile_for, render, render_navigation, render_section, select_page, shell_for,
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
                    Some(Opens::Route(r)) if split(&r).0 != path => self.leads(rt, &r, libraries, given),
                    _ => self.missing(given, &format!("{} opens nothing of this kind on its own.", self.name)),
                };
            }
            ("settings", _) => return own_page(own::SETTINGS, given).ok_or_else(|| gone("there are no settings")),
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
        let page = select_page(
            pages,
            kind,
            library.map_or(0, |l| number(&l.id)),
            of.map_or("", |l| &l.kind),
            item.as_ref().map_or("", |i| &i.kind),
        );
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

    /// The place the app starts at: the first page for one that has no folder yet, a server's home over
    /// its folders for a module that scans, else the module's own first page or view.
    fn first(&self, given: &mut BTreeMap<String, String>) -> Option<Leads> {
        let boxed = |p: Page| Leads::Page(Box::new(p));
        if !self.kinds().is_empty() {
            if !self.config().welcomed {
                return own::page(self, own::WELCOME, given).map(boxed);
            }
            let mut home = self.ui.with_inserts(catalogue::stock_page("home")?.clone());
            home.sections.retain(|s| !matches!(s.id.as_str(), "setup" | "welcome"));
            if self.config().folders.is_empty() {
                home.sections.insert(0, self.no_folders());
            }
            return Some(boxed(home));
        }
        let page = self
            .ui
            .navigation()
            .find_map(|n| self.ui.page(&n.page))
            .or_else(|| self.ui.pages().find(|p| p.id.split('-').next() != Some(own::MODULE)));
        if let Some(p) = page {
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
            library_kinds: shelf.libraries.iter().map(|l| l.kind.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect(),
            flags: flags.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            now: jiff::Timestamp::now().to_zoned(zone),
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
        Ok(Visit { route: route.into(), title, what, menu, look: look.clone(), current, params: kept, changed: false })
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
                for _ in 0..MOST_PAGES {
                    let n = new.doc().and_then(|d| any(&d.root, &|n| n.id == id));
                    let Some(n) = n.filter(|n| n.children.len() < many) else { break };
                    let Some(url) = n.props.object("more").map(|m| m.text("url").to_owned()) else { break };
                    new.more(core, rt, &id, &url)?;
                }
            }
            let mut values = BTreeMap::new();
            if typed && self.changed {
                let mut old = old.root.clone();
                each_control(&mut old, &mut |c| {
                    drop(values.insert((c.text("name").to_owned(), c.text("option").to_owned()), c.get("value").cloned()))
                });
            }
            if let (Some(old), Some(doc)) = (self.doc(), new.doc_mut()) {
                doc.keep_overviews(old);
                each_control(&mut doc.root, &mut |c| {
                    if let Some(Some(v)) = values.get(&(c.text("name").to_owned(), c.text("option").to_owned())) {
                        c.insert("value".into(), v.clone());
                    }
                });
            }
            new.changed = typed && self.changed;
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

    /// Gets the rest of a list, or one that waited until it was near the window.
    pub fn more(&mut self, core: &Arc<Core>, rt: &Handle, node: &str, url: &str) -> Result<(), Problem> {
        let look = self.look.clone();
        let What::Page { page, doc } = &mut self.what else { return Ok(()) };
        let (path, mut asked) = split(url);
        // Only a list of this page is asked for, whatever the address says.
        if !path.contains(&format!("/screens/{}/sections/", page.id)) {
            return Err(gone("that isn't a part of this page"));
        }
        let offset = asked.remove("cursor").and_then(|c| c.parse().ok()).unwrap_or(0);
        let season = asked.remove("season").unwrap_or_default();
        let libraries = rt.block_on(core.libraries());
        let mut given = BTreeMap::new();
        core.leads(rt, &self.route, &libraries, &mut given)?;
        let shelf = Shelf { core, rt: rt.clone(), libraries: &libraries, params: &given };
        let ctx = core.context(&look, &shelf, &given, &self.params);
        let mut got = render_section(page, node, offset, &season, &ctx).map_err(failed)?;
        got.items = core.pruned(got.items);
        if got.state == "empty" {
            fn drop_from(n: &mut Node, id: &str) {
                n.children.retain(|c| c.id != id);
                n.children.iter_mut().for_each(|c| drop_from(c, id));
            }
            drop_from(&mut doc.root, node);
            return Ok(());
        }
        let Some(n) = find(&mut doc.root, node) else { return Ok(()) };
        if got.replace || offset == 0 {
            n.children = got.items;
        } else {
            // Two answers to one question don't show anything twice.
            let there: std::collections::HashSet<String> = n.children.iter().map(|c| c.id.clone()).collect();
            n.children.extend(got.items.into_iter().filter(|c| !there.contains(&c.id)));
        }
        n.state = got.state;
        n.props.extend(got.props);
        if got.next.is_empty() {
            n.props.remove("more");
        } else {
            n.props.insert("more".into(), json!({"url": got.next}));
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
    /// control was.
    pub fn set(&mut self, node: &str, value: &Value) -> Option<(Action, Value)> {
        self.changed = true;
        let doc = self.doc_mut()?;
        let (name, kind, option, save, was) = {
            let c = find(&mut doc.root, node)?.props.get_mut("control")?.as_object_mut()?;
            if c.flag("disabled", false) {
                return None;
            }
            let was = c.insert("value".into(), value.clone()).unwrap_or(Value::Null);
            c.remove("error");
            (c.text("name").to_owned(), c.text("type").to_owned(), c.text("option").to_owned(), c.get("save").cloned(), was)
        };
        if kind == "radio" && *value == true {
            each_control(&mut doc.root, &mut |c| {
                if c.text("name") == name && c.text("option") != option {
                    c.insert("value".into(), false.into());
                }
            });
        }
        let mut save: Action = serde_json::from_value(save?).ok()?;
        self.changed = false;
        // Checks and radios that share a name are one choice: what is kept is all of it.
        let all: Vec<Node> = {
            let mut found = Vec::new();
            fn walk(n: &Node, name: &str, out: &mut Vec<Node>) {
                if n.props.object("control").is_some_and(|c| c.text("name") == name) {
                    out.push(n.clone());
                }
                n.children.iter().for_each(|c| walk(c, name, out));
            }
            walk(&self.doc()?.root, &name, &mut found);
            found
        };
        let whole = witty_screens::value_of(&all, &name);
        save.params.insert("name".into(), name.clone().into());
        save.params.insert("value".into(), whole.clone());
        save.params.insert("values".into(), json!({ name: whole }));
        Some((save, was))
    }

    /// Puts a control back to what it was.
    pub fn put_back(&mut self, node: &str, was: Value) {
        if let Some(Value::Object(c)) = self.doc_mut().and_then(|d| find(&mut d.root, node)).and_then(|n| n.props.get_mut("control")) {
            c.insert("value".into(), was);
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
            each_control(&mut d.root, &mut |c| {
                if let Some(v) = set.get(c.text("name")) {
                    c.insert("value".into(), v.clone());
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

    /// Does what an answer says of the page itself. `true`: the page is to be asked for again.
    pub fn answered(&mut self, a: &Answer) -> bool {
        self.errors(&a.errors);
        if !a.errors.is_empty() {
            return false;
        }
        self.changed = false;
        if let Some(d) = self.doc_mut() {
            for n in &a.replace {
                if let Some(there) = find(&mut d.root, &n.id) {
                    *there = n.clone();
                }
            }
        }
        a.refresh.as_ref().is_some_and(|r| *r == true || r.as_array().is_some_and(|l| !l.is_empty()))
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
        v.put_back("a", was);
        assert_eq!(v.doc().unwrap().root.children[0].props["control"]["value"], false);
    }
}
