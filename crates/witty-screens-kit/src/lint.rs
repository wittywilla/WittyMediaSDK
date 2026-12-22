// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether a file that a server takes is also good: every page is drawn on every device, with
//! sample data, and what comes out is checked for accessibility, focus, blank pages and cost.

use crate::{
    codes,
    draw::{FRAMES, Frame, Options, State, draw, mock},
    file::{Content, File, locate, open},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::LazyLock,
};
use witty_diag::{Code, Diagnostic, Severity};
use witty_screens::{
    Document, Node, Page, Section, Stage,
    canned::Data,
    normalise,
    scene::{Colour, Paint, RoughMeasure, Scene, Theme, Towards, View},
};

/// What a page may cost on the slowest computer there is support for.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Weight {
    /// The document's size, in bytes.
    pub document_bytes: usize,
    /// Its nodes.
    pub nodes: usize,
    /// What the pictures near the window take when decoded, in bytes.
    pub picture_bytes: usize,
    /// The sections whose data is fetched before the page shows.
    pub eager_sections: usize,
    /// The seconds between one refresh and the next.
    pub refresh_sec: i64,
}

/// The weights the linter holds pages to, from `schemas/sdui/9/budgets.json`.
pub static WEIGHT: LazyLock<Weight> = LazyLock::new(|| {
    let all: serde_json::Value = serde_json::from_str(include_str!("../../../schemas/sdui/9/budgets.json")).expect("the budgets are JSON");
    Weight::deserialize(&all["page"]).expect("the budgets say what a page may weigh")
});

/// Checks a file and then draws every page of it on every device.
pub fn lint(dir: &Path, path: &str) -> Vec<Diagnostic> {
    let (f, mut found) = open(dir, path);
    let Some(f) = f.filter(|_| found.iter().all(|d| d.severity != Severity::Error)) else {
        return found; // what would be drawn isn't what was written
    };
    match mock(dir, path) {
        Ok(m) => found.extend(lint_file(&f, m.as_ref())),
        Err(e) => found.push(Diagnostic::new(&codes::JSON, crate::file::sentence(&e)).at(crate::draw::MOCK, "")),
    }
    found
}

/// Lints a file that has no errors.
pub fn lint_file(f: &File, mock: Option<&Data>) -> Vec<Diagnostic> {
    let mut l = Linter { f, places: BTreeMap::new(), found: Vec::new() };
    match &f.content {
        Content::Document(d) => {
            places(&d.root, "/root".into(), &mut l.places);
            let tv = d.layout.as_ref().is_some_and(|l| l.focus_engine);
            l.document(d, FRAMES[if tv { 2 } else { 3 }], "/root", "");
        }
        Content::Page(p) => l.page(p, "", mock),
        Content::Module(m) => {
            l.theme(&m.theme.tokens);
            for p in f.pages() {
                match m.pages.iter().position(|own| own.id == p.id) {
                    Some(i) => l.page(&p, &format!("/pages/{i}"), mock),
                    None => l.inserted(&p, mock),
                }
            }
        }
    }
    l.finish()
}

struct Found {
    d: Diagnostic,
    /// The devices it was found on.
    on: Vec<&'static str>,
}

struct Linter<'f> {
    f: &'f File,
    /// The file's sections of the page being looked at, by ID.
    places: BTreeMap<String, String>,
    found: Vec<Found>,
}

fn places(n: &Node, at: String, into: &mut BTreeMap<String, String>) {
    for (i, c) in n.children.iter().enumerate() {
        places(c, format!("{at}/children/{i}"), into);
    }
    into.insert(n.id.clone(), at);
}

fn sections(list: &[Section], at: &str, into: &mut BTreeMap<String, String>) {
    for (i, s) in list.iter().enumerate() {
        let at = format!("{at}/{i}");
        sections(&s.children, &format!("{at}/children"), into);
        into.insert(s.id.clone(), at);
    }
}

impl Linter<'_> {
    /// Adds a problem once, however many devices have it.
    fn add(&mut self, d: Diagnostic, at: &str, on: &'static str) {
        let d = d.at(self.f.path.as_str(), at);
        let same = self.found.iter_mut().find(|f| f.d.code == d.code && f.d.pointer == d.pointer && f.d.message == d.message);
        let on = Some(on).filter(|o| !o.is_empty());
        match same {
            Some(f) => f.on.extend(on.filter(|o| !f.on.contains(o))),
            None => self.found.push(Found { d, on: on.into_iter().collect() }),
        }
    }

    fn warn(&mut self, code: &Code, at: &str, on: &'static str, message: String) {
        self.add(Diagnostic::new(code, message).warning(), at, on);
    }

    fn finish(self) -> Vec<Diagnostic> {
        let each = self.found.into_iter().map(|Found { mut d, on }| {
            if !on.is_empty() && on.len() < FRAMES.len() && !matches!(self.f.content, Content::Document(_)) {
                d.message = format!("{} ({}).", d.message.trim_end_matches('.'), on.join(", "));
            }
            locate(d, &self.f.text)
        });
        each.collect()
    }

    /// Where the section is that a node came from. A node has its section's ID, or one that
    /// begins with it: "section:item" for a card, "section-key" for a repeated copy.
    fn place(&self, id: &str) -> Option<String> {
        if let Some(p) = self.places.get(id) {
            return Some(p.clone());
        }
        let begins = |s: &str| id.strip_prefix(s).is_some_and(|rest| rest.starts_with([':', '-']));
        self.places.iter().filter(|(s, _)| begins(s)).max_by_key(|(s, _)| s.len()).map(|(_, p)| p.clone())
    }

    /// One of the file's own pages, on every device.
    fn page(&mut self, p: &Page, at: &str, mock: Option<&Data>) {
        self.places.clear();
        sections(&p.sections, &format!("{at}/sections"), &mut self.places);
        sections(&p.actions, &format!("{at}/actions"), &mut self.places);
        for (i, v) in p.variants.iter().enumerate() {
            sections(&v.sections, &format!("{at}/variants/{i}/sections"), &mut self.places);
        }
        let every: Vec<Section> = p.sections.iter().chain(p.variants.iter().flat_map(|v| &v.sections)).cloned().collect();
        self.written(&every);
        let shown = self.everywhere(p, at, mock, true);
        self.never(&every, &shown);
        for on in FRAMES {
            let empty = Options { state: State::Empty, ..Options::default() };
            if draw(self.f, p, on, &empty, mock).is_ok_and(|d| !says(&d.root)) {
                self.warn(&codes::BLANK, at, on.id, format!("The page {:?} shows nothing while its data sources are empty.", p.id));
            }
        }
    }

    /// What the file puts on a built-in page: only that is the file's to answer for.
    fn inserted(&mut self, p: &Page, mock: Option<&Data>) {
        self.places.clear();
        let Content::Module(m) = &self.f.content else { return };
        let mut every = Vec::new();
        for (i, s) in m.inserts.iter().enumerate().filter(|(_, i)| i.page == p.id) {
            let at = format!("/inserts/{i}/section");
            sections(&s.section.children, &format!("{at}/children"), &mut self.places);
            self.places.insert(s.section.id.clone(), at);
            every.push(s.section.clone());
        }
        self.written(&every);
        let shown = self.everywhere(p, "", mock, false);
        self.never(&every, &shown);
    }

    /// What can be seen in the file itself.
    fn written(&mut self, list: &[Section]) {
        for s in list {
            let at = self.places.get(&s.id).cloned().unwrap_or_default();
            if s.component == "Image" && !s.props.contains_key("alt") {
                self.warn(&codes::NO_ALT, &format!("{at}/props"), "", format!("The picture {:?} doesn't say what it shows.", s.id));
            }
            let view = s.props.get("view").and_then(|v| v.as_str()).unwrap_or_default();
            if s.component == "NativeView" && s.children.is_empty() && !witty_screens::module_of(view).is_empty() {
                let why = format!("The module view {view:?} in {:?} has nothing in its place for apps that can't draw web views.", s.id);
                self.add(Diagnostic::new(&codes::MODULE_VIEW_FALLBACK, why), &at, "");
            } else if s.component == "NativeView" && s.children.is_empty() {
                let why = format!("The view in {:?} has nothing in its place for apps that can't draw it.", s.id);
                self.warn(&codes::TV_FALLBACK, &at, "", why);
            }
            self.written(&s.children);
        }
    }

    /// Draws a page for everyone on every device, and answers the IDs that were on any.
    fn everywhere(&mut self, p: &Page, at: &str, mock: Option<&Data>, own: bool) -> BTreeSet<String> {
        let mut shown = BTreeSet::new();
        let kids = Options { profile: "kids".into(), ..Options::default() };
        let admin = Options { admin: true, ..Options::default() };
        for on in FRAMES {
            // A page only administrators use has something for them to select; that is enough.
            let mut selectable = on.form != "tv" || p.tv == "desktopOnly";
            for (i, o) in [Options::default(), kids.clone(), admin.clone()].iter().enumerate() {
                match draw(self.f, p, on, o, mock) {
                    Ok(d) => {
                        ids(&d.root, &mut shown);
                        each(&d.root, &mut |n| selectable |= n.focus.is_some());
                        if i == 0 {
                            self.document(&d, on, at, on.id);
                            if own {
                                self.weigh(&d, p, on, at);
                            }
                        }
                    }
                    Err(e) => self.add(Diagnostic::new(&codes::RENDER, format!("The page {:?} can't be drawn: {e}.", p.id)), at, on.id),
                }
            }
            if !selectable {
                self.add(Diagnostic::new(&codes::NO_FOCUS, format!("The page {:?} has nothing a remote can select.", p.id)), at, on.id);
            }
        }
        shown
    }

    fn never(&mut self, list: &[Section], shown: &BTreeSet<String>) {
        for s in list.iter().filter(|s| s.when.is_none()) {
            let copies = |id: &String| id.strip_prefix(&s.id).is_some_and(|r| r.starts_with('-'));
            if !shown.contains(&s.id) && !shown.iter().any(copies) {
                let at = self.places.get(&s.id).cloned().unwrap_or_default();
                let why = format!("The section {:?} was on no device when the page was drawn with sample data.", s.id);
                self.warn(&codes::NEVER_SHOWN, &at, "", why);
            }
        }
    }

    fn document(&mut self, d: &Document, on: Frame, page: &str, name: &'static str) {
        let mut labels: BTreeMap<(String, String), String> = BTreeMap::new();
        for e in normalise(d).visible {
            let Some(at) = self.place(&e.id) else { continue };
            let unnamed = e.label.trim().is_empty();
            match e.role.as_str() {
                "button" | "tab" | "searchbox" | "link" => {
                    if unnamed {
                        let why = format!("{} {:?} can be selected but has nothing to read out.", e.kind, e.id);
                        self.add(Diagnostic::new(&codes::NO_LABEL, why), &at, name);
                    }
                    if e.kind == "Button" && !e.action.is_empty() {
                        let was = labels.insert((at.clone(), e.label.clone()), e.action.clone());
                        if was.is_some_and(|w| w != e.action) {
                            self.warn(
                                &codes::SAME_LABEL,
                                &at,
                                name,
                                format!("Two buttons are both called {:?} and do different things.", e.label),
                            );
                        }
                    }
                }
                "list" | "grid" if unnamed && e.state != "empty" => {
                    self.warn(&codes::LIST_LABEL, &at, name, format!("The {} {:?} has no title to announce.", e.kind.to_lowercase(), e.id));
                }
                _ => {}
            }
        }
        self.walk(&d.root, on.form == "tv", name);
        let window = on.window();
        let stage = Stage::new(d, &window, &Theme::sample(), &mut RoughMeasure);
        if on.form == "tv" {
            self.focus(d, &stage, page, name);
        }
    }

    fn walk(&mut self, n: &Node, tv: bool, on: &'static str) {
        let mut ops: Vec<&str> = n.action.iter().filter(|a| a.kind == "command").map(|a| a.op.as_str()).collect();
        let actions_in = |v: Option<&serde_json::Value>| -> Vec<String> {
            let mut out = Vec::new();
            let mut look = |a: &serde_json::Value| {
                if a["type"] == "command"
                    && let Some(op) = a["op"].as_str()
                {
                    out.push(op.to_owned());
                }
            };
            match v {
                Some(serde_json::Value::Array(list)) => list.iter().for_each(|b| look(&b["action"])),
                Some(c @ serde_json::Value::Object(_)) => ["save", "browse"].iter().for_each(|k| look(&c[*k])),
                _ => {}
            }
            out
        };
        let more: Vec<String> = [n.props.get("actions"), n.props.get("control")].into_iter().flat_map(actions_in).collect();
        ops.extend(more.iter().map(String::as_str));
        let unknown: Vec<&str> = ops.into_iter().filter(|op| !self.serves(op)).collect();
        for op in unknown {
            let at = self.place(&n.id).unwrap_or_default();
            self.warn(
                &codes::UNKNOWN_COMMAND,
                &at,
                on,
                format!("{:?} runs {op:?}, which neither the catalogue nor this module serves.", n.id),
            );
        }
        if let Some(at) = self.place(&n.id) {
            if tv && n.action.as_ref().is_some_and(|a| a.kind == "external") {
                self.warn(&codes::TV_LINK, &at, on, format!("{:?} opens a web address, which a television can't.", n.id));
            }
            // Only the file's own titles: an item's is the data's, and is cut by design.
            let title = n.props.get("title").and_then(|t| t.as_str()).filter(|t| self.places.contains_key(&n.id) && t.ends_with('…'));
            if let Some(t) = title {
                self.warn(&codes::CUT, &at, on, format!("The title of {:?} is cut to {t:?}, {} characters.", n.id, t.chars().count()));
            }
        }
        n.children.iter().for_each(|c| self.walk(c, tv, on));
    }

    /// Whether a command is the catalogue's, or (in a module's file) the module's own. A page on
    /// its own may run any module's.
    fn serves(&self, op: &str) -> bool {
        if witty_screens::catalogue::command(op).is_some() {
            return true;
        }
        match &self.f.content {
            Content::Module(m) => m.commands.iter().any(|c| c.op == op),
            _ => op.split_once(':').is_some_and(|(m, rest)| !m.is_empty() && !rest.is_empty()),
        }
    }

    /// A remote travels the whole page, so this looks at all of it.
    fn focus(&mut self, d: &Document, stage: &Stage<'_>, page: &str, on: &'static str) {
        let (mut orders, mut starts) = (BTreeMap::new(), 0);
        let mut twice = Vec::new();
        each(&d.root, &mut |n| {
            if let Some(f) = &n.focus {
                starts += usize::from(f.default);
                if let Some(was) = orders.insert(f.order, n.id.clone()) {
                    twice.push((was, n.id.clone(), f.order));
                }
            }
        });
        for (a, b, order) in twice {
            let at = self.place(&b).unwrap_or_else(|| page.to_owned());
            self.add(Diagnostic::new(&codes::FOCUS_ORDER, format!("{a:?} and {b:?} both have focus order {order}.")), &at, on);
        }
        let id = &d.page.id;
        if orders.is_empty() {
            if matches!(self.f.content, Content::Document(_)) {
                self.add(Diagnostic::new(&codes::NO_FOCUS, format!("The page {id:?} has nothing a remote can select.")), page, on);
            }
            return;
        }
        if let Some(gap) = (1..=orders.len() as u32).find(|i| !orders.contains_key(i)) {
            self.add(Diagnostic::new(&codes::FOCUS_ORDER, format!("The focus order of {id:?} has no {gap}.")), page, on);
        }
        if starts != 1 {
            let why = format!("Focus on the page {id:?} starts in {starts} places, not one.");
            self.add(Diagnostic::new(&codes::FOCUS_START, why), page, on);
        }
        let view = View::default();
        let s = stage.scene(&view, &mut RoughMeasure);
        for lost in unreachable(&s, &view) {
            let node = s.stops[lost].node;
            if let Some(at) = self.place(node) {
                self.add(Diagnostic::new(&codes::UNREACHABLE, format!("No press of a remote leads to {node:?}.")), &at, on);
            }
        }
    }

    /// What the page costs a slow computer.
    fn weigh(&mut self, d: &Document, p: &Page, on: Frame, at: &str) {
        let (w, id) = (&*WEIGHT, &p.id);
        let bytes = serde_json::to_vec(d).map_or(0, |b| b.len());
        if bytes > w.document_bytes {
            let why =
                format!("The page {id:?} is {} KB when drawn; a slow computer takes {} KB well.", bytes / 1024, w.document_bytes / 1024);
            self.warn(&codes::TOO_BIG, at, on.id, why);
        }
        let mut nodes = 0;
        each(&d.root, &mut |_| nodes += 1);
        if nodes > w.nodes {
            self.warn(&codes::NODES, at, on.id, format!("The page {id:?} has {nodes} parts; a slow computer draws {} well.", w.nodes));
        }
        if d.layout.as_ref().is_some_and(|l| l.truncated) {
            self.warn(
                &codes::TRUNCATED,
                at,
                on.id,
                format!("The page {id:?} has more sections than a device is sent, so the last are left out."),
            );
        }
        let scale = d.layout.as_ref().map_or(1, |l| l.scale.max(1)) as f32;
        let stage = Stage::new(d, &on.window(), &Theme::sample(), &mut RoughMeasure);
        let held = picture_bytes(&stage.scene(&View::default(), &mut RoughMeasure), scale);
        if held > w.picture_bytes {
            let why = format!(
                "The pictures near the top of {id:?} take {} MB in memory; a slow computer has {} MB for them.",
                held >> 20,
                w.picture_bytes >> 20
            );
            self.warn(&codes::PICTURES, at, on.id, why);
        }
        let eager = d.root.children.iter().filter(|n| n.state != "deferred" && !n.children.is_empty()).count();
        if eager > w.eager_sections {
            self.warn(
                &codes::EAGER,
                at,
                on.id,
                format!("{eager} sections of {id:?} are fetched before it shows; {} is plenty.", w.eager_sections),
            );
        }
        // The whole page is never asked for again by itself, only what is live on it.
        fn often<'n>(n: &'n Node, out: &mut Vec<(&'n str, i64)>) {
            out.extend(n.live.as_ref().filter(|l| l.every_sec > 0 && !l.pausable).map(|l| (n.id.as_str(), l.every_sec)));
            n.children.iter().for_each(|c| often(c, out));
        }
        let mut live = Vec::new();
        often(&d.root, &mut live);
        for (section, sec) in live.into_iter().filter(|(_, sec)| *sec < w.refresh_sec) {
            self.warn(
                &codes::REFRESH,
                at,
                on.id,
                format!("{section:?} on {id:?} asks again every {sec} seconds; {} is often enough, or make it pausable.", w.refresh_sec),
            );
        }
    }

    /// Whether what a module's colours are read on is far enough from them.
    fn theme(&mut self, own: &BTreeMap<String, String>) {
        let (base, all) = (Theme::sample(), Theme::sample().with(own));
        let ground = all.colour("bg");
        for (ink, on) in [("accentFg", "accent"), ("fg", "bg"), ("fg2", "bg"), ("fg", "bg2"), ("fg2", "bg2"), ("accentText", "bg")] {
            if !own.contains_key(ink) && !own.contains_key(on) || all.colour(ink) == base.colour(ink) && all.colour(on) == base.colour(on) {
                continue;
            }
            let c = all.colour(ink).over(all.colour(on)).contrast(all.colour(on).over(ground));
            if c < 4.5 {
                let which = if own.contains_key(ink) { ink } else { on };
                let why = format!("{ink} on {on} has a contrast of {c:.1} to 1; text needs 4.5.");
                self.warn(&codes::CONTRAST, &format!("/theme/tokens/{which}"), "", why);
            }
        }
        for (token, value) in own.iter().filter(|(_, v)| Colour::parse(v).is_none()) {
            let why = format!("{value:?} isn't a colour.");
            self.add(Diagnostic::new(&codes::VALUE, why), &format!("/theme/tokens/{token}"), "");
        }
    }
}

/// The stops no press of a key leads to, from the one focus starts on.
pub fn unreachable(s: &Scene<'_>, view: &View) -> Vec<usize> {
    let first = s.stops.iter().position(|s| s.focus.is_some_and(|f| f.default)).unwrap_or(0);
    let mut seen = BTreeSet::from([first]);
    let mut todo = vec![first];
    while let Some(i) = todo.pop() {
        for t in [Towards::Left, Towards::Right, Towards::Up, Towards::Down] {
            todo.extend(s.next(i, t, view).filter(|n| seen.insert(*n)));
        }
    }
    (0..s.stops.len()).filter(|i| !seen.contains(i)).collect()
}

/// What a scene's pictures take in memory when each is decoded at the size it is shown: four
/// bytes a pixel. The same picture twice is held once.
pub fn picture_bytes(s: &Scene<'_>, scale: f32) -> usize {
    let mut held = BTreeMap::new();
    for p in &s.pieces {
        if let Paint::Picture { url, .. } = p.paint {
            let bytes = (p.rect.w * scale) as usize * (p.rect.h * scale) as usize * 4;
            held.entry((url, p.rect.w as u32)).or_insert(bytes);
        }
    }
    held.values().sum()
}

fn each(n: &Node, f: &mut impl FnMut(&Node)) {
    f(n);
    n.children.iter().for_each(|c| each(c, f));
}

fn ids(n: &Node, into: &mut BTreeSet<String>) {
    each(n, &mut |n| {
        into.insert(n.id.clone());
    });
}

/// Whether a page shows anything a person can read.
fn says(n: &Node) -> bool {
    match n.component.as_str() {
        "Page" | "Stack" | "Split" | "Tabs" | "Tab" | "CrossBar" | "WidgetGrid" => n.children.iter().any(says),
        "Dock" | "KeyLegend" | "Divider" | "Spacer" => false,
        _ => true,
    }
}
