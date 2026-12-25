// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a page is, without pixels: what is on it in what order, how big its cards are, which
//! pictures it asks for, what each thing says and to whom, and where focus goes. Two renderers
//! that agree on this for every conformance case draw the same page.

use crate::catalogue::card_style;
use crate::render::option_label;
use crate::words;
use crate::{Action, Document, Layout, Node, Props, PropsExt, Shell, profile_for};
use regex_lite::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

wire! {
    /// A page as a renderer lays it out.
    Normalised {
        /// The page's frame.
        page: NormalisedPage,
        /// Every component drawn, depth first in display order.
        visible: Vec<Element>,
        /// The focus order.
        focus: NormalisedFocus,
        ;
    }
}

wire! {
    /// A page's frame.
    NormalisedPage {
        /// Its heading.
        title: String,
        /// The device.
        form_factor: String,
        /// The window's width class.
        breakpoint: String,
        /// How tightly it is packed.
        density: String,
        /// The width its sections have.
        content_width: i64,
        /// The distance between its sections.
        section_gap: i64,
        ;
        /// Its theme scope.
        scope: String,
        /// The app's frame around it.
        shell: Option<Shell>,
    }
}

wire! {
    /// One component that is drawn.
    Element {
        /// The node's ID.
        id: String,
        /// The component.
        #[serde(rename = "type")]
        kind: String,
        /// How deep it is.
        depth: usize,
        /// What assistive technology is told it is; "none" hides it.
        role: String,
        /// What assistive technology reads.
        label: String,
        ;
        /// "", deferred, empty or error.
        state: String,
        /// What it shows, by part.
        text: BTreeMap<String, String>,
        /// The most lines of each part.
        lines: BTreeMap<String, i64>,
        /// The size of its main text.
        text_size: i64,
        /// How many cards, rows, tabs or slides it holds.
        cards: Option<usize>,
        /// How many grey placeholders it shows while it waits.
        placeholders: i64,
        /// Its cards' style.
        card_style: String,
        /// Its cards' width.
        card_width: i64,
        /// Its cards' height.
        card_height: i64,
        /// A grid's columns.
        columns: i64,
        /// It asks for more as it is scrolled.
        has_more: bool,
        /// The route its "See all" opens.
        see_all: String,
        /// See all is its last card.
        see_all_card: bool,
        /// How much of the next card shows at its end.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        peek: f64,
        /// The picture it asks for: its kind and width.
        image: String,
        /// The parts of a card that are drawn, in reading order.
        shows: Vec<String>,
        /// How full its progress bar is, in percent.
        progress: Option<i64>,
        /// It has a tick box, and whether it is ticked.
        checked: Option<bool>,
        /// Its tick box stands for several, some of them ticked.
        mixed: bool,
        /// What its tick box is read as.
        tick: String,
        /// What its tick box does, as `action` says it.
        toggle: String,
        /// What renaming it does (F2 on a keyboard), as `action` says it.
        rename: String,
        /// It is the one playing, and has the playing mark.
        playing: bool,
        /// Its row's control, what it holds and how it stands: "switch on", "field password set",
        /// "radio weekly on", "slider 40 kbps disabled". A secret's value is never in it.
        control: String,
        /// What its buttons say, the primary one with a "*".
        buttons: Vec<String>,
        /// What activating it does: "navigate /item/3", "command watched.set 3".
        action: String,
        /// Its theme scope.
        scope: String,
    }
}

wire! {
    /// The focus order of a page.
    NormalisedFocus {
        /// The nodes in order.
        order: Vec<String>,
        /// The one focus starts on.
        default: String,
        ;
        /// Each row's, grid's and bar's members.
        groups: BTreeMap<String, Vec<String>>,
    }
}

/// Describes a document the way a renderer lays it out. It reads only the document: a renderer
/// describes the views it built in the same terms, and must get the same answer.
pub fn normalise(doc: &Document) -> Normalised {
    let web;
    let l = match &doc.layout {
        Some(l) => l,
        None => {
            web = profile_for("web", "");
            &web
        }
    };
    let mut out = Normalised {
        page: NormalisedPage {
            title: doc.page.title.clone(),
            form_factor: l.form_factor.clone(),
            breakpoint: l.breakpoint.clone(),
            density: l.density.clone(),
            content_width: l.content_width(),
            section_gap: l.space(if l.breakpoint == "compact" { "m" } else { "l" }),
            scope: doc.theme.as_ref().map(|t| t.scope.clone()).unwrap_or_default(),
            shell: l.shell.clone(),
        },
        ..Normalised::default()
    };
    let n = Normaliser { l, page: &doc.page.title, lang: &doc.meta.language };
    n.walk(&doc.root, 0, None, &mut out.visible);
    let mut stops = Vec::new();
    collect_focus(&doc.root, &mut stops);
    stops.sort_by_key(|(f, _)| f.order);
    for (f, id) in stops {
        if f.default {
            out.focus.default.clone_from(id);
        }
        if !f.group.is_empty() {
            out.focus.groups.entry(f.group.clone()).or_default().push(id.clone());
        }
        out.focus.order.push(id.clone());
    }
    out
}

fn collect_focus<'n>(n: &'n Node, out: &mut Vec<(&'n crate::Focus, &'n String)>) {
    out.extend(n.focus.as_ref().map(|f| (f, &n.id)));
    n.children.iter().for_each(|c| collect_focus(c, out));
}

/// Markdown as assistive technology reads it: links by their text, marks removed.
pub fn plain_text(s: &str) -> String {
    static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("it is a pattern"));
    let s = LINKS.replace_all(s, "$1").replace(['*', '_', '`', '#', '>'], "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a time grid's slot is read as: its title, what follows it, when it is on, its marks,
/// and whether it is on now.
pub(crate) fn slot_label(lang: &str, p: &Props, on: bool) -> String {
    let flags = p.get("flags").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|f| match f {
        "new" => words::word(lang, "slotNew"),
        "live" => words::word(lang, "slotLive"),
        "recording" => words::word(lang, "slotRecording"),
        "reminder" => words::word(lang, "slotReminder"),
        "encrypted" => words::word(lang, "slotEncrypted"),
        "favourite" => words::word(lang, "slotFavourite"),
        _ => "",
    });
    let mut parts: Vec<&str> = vec![p.text("title"), p.text("subtitle"), p.text("time")];
    parts.extend(flags);
    if on {
        parts.push(words::word(lang, "onNow"));
    }
    join(&parts)
}

pub(crate) fn join(parts: &[&str]) -> String {
    parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ")
}

fn describe(a: Option<&Action>) -> String {
    let Some(a) = a else { return String::new() };
    let more = |s: String, v: &str| if v.is_empty() { s } else { format!("{s} {v}") };
    match a.kind.as_str() {
        "navigate" | "native" => format!("{} {}", a.kind, a.to),
        "play" if !a.params.flag("resume", true) => format!("play {} from the start", a.item),
        "play" if !a.params.text("key").is_empty() => format!("play {}:{}", a.params.text("module"), a.params.text("key")),
        "play" if !a.url.is_empty() => format!("play {}", a.params.text_or("title", "stream")),
        "play" => format!("play {}", a.item),
        "external" => format!("external {}", a.url),
        "command" => more(more(format!("command {}", a.op), &a.item), a.params.text("tab")),
        kind => kind.into(),
    }
}

fn image(p: &Props, key: &str) -> String {
    p.object(key).map(|m| format!("{} {}", m.text("kind"), m.int("width", 0))).unwrap_or_default()
}

fn percent(p: &Props) -> Option<i64> {
    p.num("progress").map(|f| (f * 100.0 + 0.5) as i64)
}

pub(crate) fn objects<'p>(p: &'p Props, key: &str) -> impl Iterator<Item = &'p Props> {
    p.array(key).iter().filter_map(Value::as_object)
}

fn starred(p: &Props, label: &str, flag: &str) -> String {
    if p.flag(flag, false) { format!("*{}", p.text(label)) } else { p.text(label).into() }
}

fn facts(p: &Props, sep: &str) -> String {
    objects(p, "facts").map(|f| f.text("value")).collect::<Vec<_>>().join(sep)
}

fn spoken(sec: i64) -> String {
    match (sec / 60, sec % 60) {
        (0, s) => format!("{s} seconds"),
        (m, 0) => format!("{m} minutes"),
        (m, s) => format!("{m} minutes {s} seconds"),
    }
}

pub(crate) fn clock(sec: i64) -> String {
    let (h, m, s) = (sec / 3600, sec % 3600 / 60, sec % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// What a card reads out: the parts its style shows, in the style's order.
fn card_label(lang: &str, p: &Props) -> String {
    let usual = ["title".to_owned(), "subtitle".to_owned()];
    let shows = card_style(p.text("style")).map_or(&usual[..], |s| &s.shows);
    let mut parts: Vec<String> = p.num("rank").map(|r| words::fill(lang, "rankNumber", &[("num", &r.to_string())])).into_iter().collect();
    if !shows.iter().any(|s| s == "title") {
        parts.push(p.text("title").into()); // a photo's name is read, though it isn't drawn
    }
    for s in shows {
        match s.as_str() {
            "title" | "subtitle" | "remaining" => parts.push(p.text(s).into()),
            "number" if !p.text(s).is_empty() => parts.push(words::fill(lang, "channel", &[("num", p.text(s))])),
            "now" | "next" => parts.extend(p.object(s).map(|m| format!("{s} {}", m.text("title")))),
            "progress" if p.object("now").is_none() => {
                parts.extend(percent(p).map(|pc| words::fill(lang, "percentWatched", &[("num", &pc.to_string())])))
            }
            "watched" if p.flag(s, false) => parts.push(words::word(lang, "watched").into()),
            "unwatched" => parts.extend(p.num(s).map(|c| words::fill(lang, "unwatchedCount", &[("num", &c.to_string())]))),
            "count" => parts.extend(p.num(s).map(|c| words::fill(lang, "itemCount", &[("num", &c.to_string())]))),
            "badges" => parts.extend(p.texts(s).unwrap_or_default()),
            _ => {}
        }
    }
    join(&parts.iter().map(String::as_str).collect::<Vec<_>>())
}

pub(crate) struct Normaliser<'d> {
    pub(crate) l: &'d Layout,
    pub(crate) page: &'d str,
    /// The language of the page's words: [`crate::Meta::language`].
    pub(crate) lang: &'d str,
}

impl Normaliser<'_> {
    fn word(&self, id: &str) -> &'static str {
        words::word(self.lang, id)
    }

    fn word_with(&self, id: &str, values: &[(&str, &str)]) -> String {
        words::fill(self.lang, id, values)
    }
}

/// An element being worked out. A light one is made only for what a renderer needs of it, its
/// role, its label, its progress and whether it plays, so what it says in parts is left unmade.
struct Draft {
    e: Element,
    light: bool,
}

impl std::ops::Deref for Draft {
    type Target = Element;
    fn deref(&self) -> &Element {
        &self.e
    }
}

impl std::ops::DerefMut for Draft {
    fn deref_mut(&mut self) -> &mut Element {
        &mut self.e
    }
}

/// What a renderer needs of an element to tell assistive technology of it.
pub(crate) struct Name {
    pub(crate) role: String,
    pub(crate) label: String,
    pub(crate) progress: Option<i64>,
    pub(crate) playing: bool,
}

impl Draft {
    fn says(&mut self, part: &str, text: &str) {
        if !self.light && !text.is_empty() {
            self.e.text.insert(part.into(), text.into());
        }
    }

    /// The most lines a part takes. A part with no text has none to limit.
    fn at_most(&mut self, part: &str, lines: i64) {
        if !self.light && lines > 0 && self.e.text.contains_key(part) {
            self.e.lines.insert(part.into(), lines);
        }
    }

    fn named(&mut self, role: &str, label: &str) {
        self.e.role = role.into();
        self.e.label = label.into();
    }

    fn size(&mut self, style: &str, size: Option<&Props>) {
        if let (false, Some(c)) = (self.light, size) {
            self.e.card_style = style.into();
            self.e.card_width = c.int("width", 0);
            self.e.card_height = c.int("height", 0);
        }
    }
}

impl Normaliser<'_> {
    fn walk(&self, n: &Node, depth: usize, parent: Option<&Node>, out: &mut Vec<Element>) {
        out.push(self.element(n, depth, parent));
        // A row whose condition doesn't hold isn't drawn.
        n.children.iter().filter(|c| crate::shown(c, &n.children)).for_each(|c| self.walk(c, depth + 1, Some(n), out));
    }

    fn text_size(&self, role: &str) -> i64 {
        self.l.text.get(role).copied().unwrap_or(0)
    }

    pub(crate) fn element(&self, n: &Node, depth: usize, parent: Option<&Node>) -> Element {
        let mut e = Draft {
            e: Element {
                id: n.id.clone(),
                kind: n.component.clone(),
                depth,
                role: "none".into(),
                state: n.state.clone(),
                scope: n.scope.clone(),
                action: describe(n.action.as_deref()),
                ..Element::default()
            },
            light: false,
        };
        self.describe(&mut e, n, parent);
        if n.live.as_ref().is_some_and(|l| l.pausable) {
            let paused = n.props.flag(crate::live::PAUSED, false);
            e.e.buttons.push(self.word(if paused { "resume" } else { "pause" }).into());
        }
        e.e
    }

    /// Only what `element` names a node: the same answer for the role, the label, the progress and
    /// whether it plays, without the rest.
    pub(crate) fn name(&self, n: &Node, parent: Option<&Node>) -> Name {
        let mut e = Draft { e: Element { role: "none".into(), ..Element::default() }, light: true };
        self.describe(&mut e, n, parent);
        Name { role: e.e.role, label: e.e.label, progress: e.e.progress, playing: e.e.playing }
    }

    fn describe(&self, e: &mut Draft, n: &Node, parent: Option<&Node>) {
        let p = &n.props;
        let held = Some(n.children.len());
        let title = p.text("title");
        match n.component.as_str() {
            "Page" => {
                e.named("main", title);
                e.buttons = objects(p, "actions").map(|b| starred(b, "label", "primary")).collect();
            }
            "Shelf" | "Carousel" | "Grid" => self.collection(e, n),
            "List" | "NumberedRow" => {
                e.cards = held;
                e.named("list", p.text_or("title", self.page));
                e.says("title", title);
                e.says("empty", p.text("emptyText"));
                e.has_more = p.contains_key("more");
                if n.component == "NumberedRow" {
                    e.says("numbers", &n.children.iter().map(|c| c.props.text("number")).collect::<Vec<_>>().join(" "));
                }
            }
            "Card" => card(self.lang, e, n, parent),
            "Hero" => {
                e.named("region", p.text_or("title", self.word("featured")));
                e.cards = held;
                e.size("", p.object("size"));
                if p.flag("peek", false) {
                    e.peek = self.l.peek;
                }
                if let Some(sec) = p.num("autoAdvanceSec") {
                    e.says("autoAdvance", &format!("{sec} s"));
                }
            }
            "Tabs" | "CrossBar" => {
                // The strip is named for the page: a list of tabs is never nameless.
                e.named("tablist", self.page);
                e.cards = held;
            }
            "WidgetGrid" => {
                e.named("group", self.page);
                e.columns = p.int("columns", 4);
                e.cards = held;
            }
            "Widget" => {
                e.named("region", title);
                e.says("title", title);
                e.says("kind", p.text("kind"));
                (e.columns, e.card_height) = (p.int("w", 0), p.int("h", 0));
                e.cards = held;
            }
            "Tab" => {
                let label = p.text("label");
                e.named("tab", &if p.flag("selected", false) { format!("{label}, selected") } else { label.into() });
                e.says("title", label);
                e.at_most("title", 1);
            }
            "FilterBar" => {
                e.named("toolbar", self.word("filterAndSort"));
                e.buttons.extend(p.object("sort").map(|s| self.word_with("sortBy", &[("value", &option_label(s, s.text("value")))])));
                e.buttons.extend(objects(p, "fields").map(|f| {
                    let chosen = f.text("value");
                    format!("{}: {}", f.text("label"), if chosen.is_empty() { self.word("any").into() } else { option_label(f, chosen) })
                }));
                e.says("count", p.text("countText"));
            }
            "Dock" => {
                e.named("toolbar", p.text_or("title", self.word("options")));
                e.cards = held;
                e.buttons = n.children.iter().filter(|c| c.component == "Button").map(|c| c.props.text("label").into()).collect();
                e.card_height = self.l.dock.height;
                e.says("placement", p.text("placement"));
            }
            "KeyLegend" => {
                e.says("keys", &objects(p, "entries").map(|k| k.text("label")).collect::<Vec<_>>().join(" · "));
                e.text_size = self.l.dock.hint_size;
            }
            "DetailHeader" => {
                e.named("region", title);
                for part in ["title", "tagline", "overview"] {
                    e.says(part, p.text(part));
                }
                e.says("facts", &facts(p, " · "));
                e.at_most("title", 2);
                e.at_most("overview", 4);
                e.text_size = self.text_size("pageTitle");
                e.buttons = objects(p, "actions").map(|b| starred(b, "label", "primary")).collect();
                e.progress = percent(p);
                e.image = p.object("images").map(|i| join(&[&image(i, "backdrop"), &image(i, "poster")])).unwrap_or_default();
            }
            "SeasonList" => {
                e.named("region", self.word("episodes"));
                e.cards = held;
                e.buttons = objects(p, "seasons").map(|s| starred(s, "title", "selected")).collect();
                e.has_more = p.contains_key("more");
                e.size("episode", p.object("card"));
            }
            "TrackList" => {
                e.named("list", self.word("tracks"));
                e.cards = held;
                // The list's own tick box: ticked when every track with one is, mixed when some are.
                let ticks: Vec<bool> = n
                    .children
                    .iter()
                    .filter(|t| t.props.contains_key("toggle"))
                    .filter_map(|t| t.props.get("checked").and_then(Value::as_bool))
                    .collect();
                if p.contains_key("tickAll") && !ticks.is_empty() {
                    let all = ticks.iter().all(|t| *t);
                    e.checked = Some(all);
                    e.mixed = !all && ticks.iter().any(|t| *t);
                    e.tick = p.text_or("tickAllLabel", self.word("selectEveryTrack")).into();
                    e.toggle = describe(p.get("tickAll").and_then(|v| Action::deserialize(v).ok()).as_ref());
                }
            }
            "Credits" => self.credits(e, n),
            "Track" => track(self.lang, e, p, parent),
            "TimeGrid" => {
                e.named("grid", if title.is_empty() { self.word("schedule") } else { title });
                e.cards = held;
                e.buttons = objects(p, "sets").map(|s| starred(s, "label", "selected")).collect();
                e.says(
                    "keys",
                    &objects(p, "keys").map(|k| format!("{} {}", k.text("key"), k.text("label"))).collect::<Vec<_>>().join(" · "),
                );
            }
            "TimeRow" => {
                e.named("row", &[p.text("number"), p.text("title")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "));
                e.cards = held;
            }
            "TimeSlot" => {
                e.named("gridcell", &slot_label(self.lang, p, p.contains_key("progress")));
                e.says("title", p.text("title"));
                e.says("subtitle", p.text("subtitle"));
                e.says("details", p.text("details"));
                e.says("description", p.text("description"));
                e.says("rating", p.text("rating"));
                e.at_most("title", 1);
            }
            "Banner" => {
                let (text, button) = (p.text("text"), p.text("buttonLabel"));
                e.named(if n.action.is_some() { "button" } else { "group" }, &join(&[title, text, button]));
                e.says("title", title);
                e.says("text", text);
                e.says("button", button);
                e.at_most("title", 2);
                e.at_most("text", 2);
                e.image = image(p, "image");
            }
            "Text" => {
                let (role, text) = (p.text_or("role", "body"), p.text("text"));
                e.text_size = self.text_size(role);
                let heading = match role {
                    "pageTitle" => "heading 1",
                    "heading" => "heading 2",
                    "title" => "heading 3",
                    _ => "text",
                };
                e.named(heading, &if p.text("format") == "markdown" { plain_text(text) } else { text.into() });
                e.says("text", text);
                e.at_most("text", p.int("maxLines", 0));
            }
            "Notice" => {
                let role = if matches!(p.text("tone"), "warning" | "danger") { "alert" } else { "status" };
                let text = p.text("text");
                e.named(role, &if title.is_empty() { text.into() } else { format!("{title}. {text}") });
                e.says("title", title);
                e.says("text", text);
                e.says("button", p.text("buttonLabel"));
            }
            "Button" => {
                e.named("button", p.text("label"));
                e.says("title", p.text("label"));
                e.at_most("title", 1);
            }
            "Image" => {
                e.image = image(p, "image");
                if !p.text("alt").is_empty() || n.action.is_some() {
                    e.named("img", p.text("alt"));
                }
            }
            "SearchBox" => {
                e.named("searchbox", self.word("search"));
                e.says("placeholder", p.text("placeholder"));
                e.says("query", p.text("query"));
                e.says("controls", p.text("target"));
                if !p.text("query").is_empty() {
                    e.buttons.push(p.text_or("clearLabel", self.word("clearSearch")).into());
                }
            }
            "ListItem" => {
                let c = p.object("control");
                let error = c.map_or("", |c| c.text("error"));
                let role = match c.map(|c| control_role(c.text("type"))) {
                    Some(role) => role,
                    None if n.action.is_some() => "button",
                    None => "text",
                };
                e.named(role, &join(&[title, p.text("subtitle"), p.text("trailing"), error]));
                for part in ["title", "subtitle", "trailing"] {
                    e.says(part, p.text(part));
                }
                e.says("error", error);
                if let Some(c) = c {
                    e.control = control(c, crate::enabled(n, parent.map_or(std::slice::from_ref(n), |l| &l.children)));
                }
                e.at_most("title", 1);
                e.at_most("subtitle", 1);
                e.image = image(p, "image");
            }
            "Divider" => e.role = "separator".into(),
            "NativeView" => e.named("group", p.text("view")),
            "Table" => {
                e.named("table", p.text_or("title", self.page));
                e.says("title", title);
                e.says("empty", p.text("emptyText"));
                // Facts have no headings: those are for whoever edits the page.
                if p.text("look") != "facts" {
                    e.says("columns", &objects(p, "columns").map(|c| starred(c, "label", "sortable")).collect::<Vec<_>>().join(" · "));
                }
                e.columns = p.array("columns").len() as i64;
                e.cards = held;
                e.has_more = p.contains_key("more") && n.state != "error";
            }
            "TableRow" => {
                // A fact's name says what it is: there is no heading to say.
                let parent = parent.filter(|t| t.props.text("look") != "facts");
                let heads: Vec<&str> = parent.into_iter().flat_map(|t| objects(&t.props, "columns")).map(|c| c.text("label")).collect();
                let cells = || p.array("cells").iter().filter_map(Value::as_str);
                let said: Vec<String> = cells()
                    .enumerate()
                    .filter(|(_, c)| !c.is_empty())
                    .map(|(i, c)| match heads.get(i).filter(|h| i > 0 && !h.is_empty()) {
                        Some(head) => format!("{head} {c}"),
                        None => c.into(),
                    })
                    .collect();
                e.named("row", &said.join(", "));
                e.says("cells", &cells().collect::<Vec<_>>().join(" · "));
                e.says("tone", p.text("tone"));
                e.buttons = objects(p, "actions").map(|b| b.text("label").into()).collect();
            }
            "LogView" => {
                e.named("log", p.text_or("title", self.page));
                e.says("title", title);
                e.says("empty", p.text("emptyText"));
                e.cards = held;
            }
            "LogLine" => {
                e.named("text", &join(&[p.text("time"), p.text("from"), p.text("text")]));
                e.says("text", p.text("text"));
                e.says("tone", p.text("tone"));
            }
            "Progress" => {
                e.named("progressbar", &join(&[p.text("label"), p.text("phase")]));
                e.progress = p.num("value").map(|f| (f * 100.0) as i64);
                for part in ["label", "phase", "text", "tone"] {
                    e.says(part, p.text(part));
                }
                e.buttons = objects(p, "actions").map(|b| b.text("label").into()).collect();
            }
            "Code" => {
                // A covered code is never read out until it is asked for.
                let covered = p.flag("covered", false) && !p.flag(crate::live::OPEN, false);
                let code = p.text("text");
                let spelt: String =
                    if code.chars().count() <= 16 { code.chars().map(String::from).collect::<Vec<_>>().join(" ") } else { code.into() };
                e.named("group", &join(&[p.text("label"), if covered { "" } else { &spelt }]));
                e.says("label", p.text("label"));
                e.says("text", if covered { "" } else { code });
                e.says("link", p.text("link"));
                e.buttons.extend(p.flag("copyable", false).then(|| self.word("copy").to_owned()));
                e.buttons.extend(p.flag("covered", false).then(|| self.word(if covered { "show" } else { "hide" }).to_owned()));
            }
            "Countdown" => {
                let time = clock(p.int("seconds", 0));
                e.named("timer", &join(&[p.text("label"), &self.word_with("timeLeft", &[("value", &time)])]));
                e.says("label", p.text("label"));
                e.says("time", &time);
            }
            "QR" => {
                e.named("img", &format!("QR code: {}", p.text_or("label", p.text("value"))));
                e.says("title", p.text("label"));
            }
            "Form" => {
                e.named("form", if title.is_empty() { self.page } else { title });
                e.says("title", title);
                e.cards = held;
                if n.action.is_some() {
                    e.buttons = vec![format!("*{}", p.text_or("submitLabel", self.word("save")))];
                    e.buttons.extend(Some(p.text("cancelLabel")).filter(|s| !s.is_empty()).map(str::to_owned));
                }
            }
            _ => {}
        }
    }

    fn collection(&self, e: &mut Draft, n: &Node) {
        let p = &n.props;
        e.cards = Some(n.children.len());
        e.size(p.text("cardStyle"), p.object("card"));
        if n.state == "deferred" {
            e.placeholders = self.l.placeholders(e.card_width);
        }
        e.columns = p.int("columns", 0);
        e.has_more = p.contains_key("more") && !matches!(n.state.as_str(), "deferred" | "error");
        if let Some(all) = p.object("seeAll") {
            e.see_all = all.text("route").into();
            e.see_all_card = p.flag("seeAllCard", false);
        }
        // Only a row that is drawn peeks: an empty or failed shelf shows a message instead.
        if n.component == "Shelf" && p.flag("peek", true) && !matches!(n.state.as_str(), "empty" | "error") {
            e.peek = self.l.peek;
        }
        e.says("title", p.text("title"));
        e.says("subtitle", p.text("subtitle"));
        e.says("empty", p.text("emptyText"));
        e.at_most("title", 1);
        e.text_size = self.text_size("title");
        // A grid with a pointer, or a focus engine, is moved through in two directions.
        let two_ways = self.l.focus_engine || matches!(self.l.form_factor.as_str(), "web" | "desktop");
        match n.component.as_str() {
            "Grid" if p.text("view") == "list" => {
                e.named("list", p.text_or("title", self.page));
                e.says("view", "list");
            }
            "Grid" => e.named(if two_ways { "grid" } else { "list" }, p.text_or("title", self.page)),
            _ => e.named("list", p.text("title")),
        }
        if p.flag("groups", false) {
            let runs = n.children.chunk_by(|a, b| a.props.text("group") == b.props.text("group"));
            e.says("groups", &runs.map(|r| format!("{} {}", r[0].props.text("group"), r.len())).collect::<Vec<_>>().join(" · "));
        }
    }

    fn credits(&self, e: &mut Draft, n: &Node) {
        let p = &n.props;
        e.named("region", p.text("title"));
        e.cards = Some(n.children.len());
        e.says("title", p.text("title"));
        e.at_most("title", 1);
        e.text_size = self.text_size("heading");
        let part = |g: &Props| {
            let (shown, total) = (g.int("shown", 0), g.int("total", 0));
            let of = if total > shown { format!(" of {total}") } else { String::new() };
            format!("{} {shown}{of}", g.text("label"))
        };
        e.says("groups", &objects(p, "groups").map(part).collect::<Vec<_>>().join(" · "));
        e.size("person", p.object("card"));
        if let Some(more) = p.object("more") {
            e.has_more = true;
            e.buttons = vec![more.text_or("label", self.word("showAll")).into()];
        }
    }
}

fn track(lang: &str, e: &mut Draft, p: &Props, parent: Option<&Node>) {
    let none = Props::new();
    let list = parent.map_or(&none, |n| &n.props);
    let mut parts = Vec::new();
    if list.int("discs", 0) > 1 {
        parts.extend(p.num("disc").map(|d| words::fill(lang, "disc", &[("num", &d.to_string())])));
    }
    if list.flag("showNumbers", true) {
        parts.extend(p.num("number").map(|t| words::fill(lang, "track", &[("num", &t.to_string())])));
    }
    parts.push(p.text("title").into());
    e.says("title", p.text("title"));
    e.at_most("title", 1);
    // A song's own artist when it isn't the album's, whatever showArtist says.
    let who = p.text(if list.flag("showArtist", false) { "artist" } else { "credit" });
    parts.push(who.into());
    e.says("subtitle", who);
    if let Some(d) = p.num("durationSec").filter(|_| list.flag("showDuration", true)) {
        parts.push(spoken(d as i64));
        e.says("duration", &clock(d as i64));
    }
    // A short result after the length: "Done", "40%".
    parts.push(p.text("note").into());
    e.says("note", p.text("note"));
    e.named("button", &join(&parts.iter().map(String::as_str).collect::<Vec<_>>()));
    e.progress = percent(p);
    e.playing = p.flag("playing", false);
    let action = |key: &str| describe(p.get(key).and_then(|v| Action::deserialize(v).ok()).as_ref());
    e.rename = action("rename");
    e.checked = p.get("checked").and_then(Value::as_bool);
    if e.checked.is_some() {
        e.tick = tick_label(lang, p);
        e.toggle = action("toggle");
    }
}

/// What assistive technology is told a row with a control is.
pub(crate) fn control_role(kind: &str) -> &'static str {
    match kind {
        "switch" => "switch",
        "check" => "checkbox",
        "radio" => "radio",
        "select" => "combobox",
        "slider" => "slider",
        _ => "textbox",
    }
}

/// A row's control in words, for the normalised layout.
fn control(c: &Props, enabled: bool) -> String {
    let kind = c.text("type");
    let secret = kind == "secret";
    let value = c.get("value");
    let words = |v: Option<&Value>| match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(l)) => l.iter().map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned)).collect::<Vec<_>>().join(", "),
        Some(Value::Null) | None => String::new(),
        Some(v) => v.to_string(),
    };
    let held = match kind {
        "switch" | "check" | "radio" => if value.and_then(Value::as_bool).unwrap_or(false) { "on" } else { "off" }.to_owned(),
        _ if secret => {
            if c.flag("hasValue", false) || value.is_some_and(|v| v.as_str().is_none_or(|s| !s.is_empty())) { "set" } else { "empty" }
                .to_owned()
        }
        _ => words(value),
    };
    let mut parts = vec![kind, c.text("input"), c.text("option"), &held, c.text("unit")];
    if c.flag("required", false) {
        parts.push("required");
    }
    if !enabled {
        parts.push("disabled");
    }
    parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// What a track's tick box is read as: its own `tickLabel`, else "Select track 3, Title".
pub(crate) fn tick_label(lang: &str, p: &Props) -> String {
    match p.text("tickLabel") {
        "" => words::fill(lang, "selectTrack", &[("num", &p.id("number")), ("title", p.text("title"))]),
        own => own.into(),
    }
}

fn card(lang: &str, e: &mut Draft, n: &Node, parent: Option<&Node>) {
    // A playlist without pictures draws its rows with none.
    let pictured = parent.is_none_or(|s| s.props.flag("playlistPictures", true));
    let p = &n.props;
    if pictured && !e.light {
        e.image = image(p, "image");
    }
    if parent.is_some_and(|n| n.component == "Hero") {
        // A slide is a group; what can be done with it are its buttons.
        e.named("group", &join(&[p.text("title"), &facts(p, ", ")]));
        e.says("title", p.text("title"));
        e.says("facts", &facts(p, " · "));
        e.says("synopsis", p.text("synopsis"));
        e.at_most("title", 2);
        e.at_most("synopsis", 3);
        if !e.light {
            e.buttons = objects(p, "actions").map(|b| starred(b, "label", "primary")).collect();
        }
        e.action.clear();
        return;
    }
    e.named("button", &card_label(lang, p));
    let titles = parent.is_none_or(|n| n.props.flag("showTitles", true));
    let usual = ["title".to_owned(), "subtitle".to_owned()];
    let (shows, title_lines, subtitle_lines) =
        card_style(p.text("style")).map_or((&usual[..], 1, 1), |s| (&s.shows[..], s.title_lines, s.subtitle_lines));
    if e.light {
        // Told of by its progress alone.
        if shows.iter().any(|s| s == "progress") {
            e.progress = percent(p);
        }
        return;
    }
    if let Some(rank) = p.num("rank") {
        e.says("rank", &rank.to_string());
        e.shows.push("rank".into());
    }
    for s in shows {
        let (text, lines) = match s.as_str() {
            "title" | "subtitle" if !titles => continue,
            "title" if p.flag("titled", false) => continue,
            "title" => (p.text(s).to_owned(), title_lines),
            "subtitle" => (p.text(s).to_owned(), subtitle_lines),
            "synopsis" => (p.text(s).to_owned(), 2),
            "remaining" | "number" => (p.text(s).to_owned(), 0),
            "now" | "next" => (p.object(s).map_or("", |m| m.text("title")).to_owned(), 1),
            "unwatched" | "count" => (p.num(s).map(|c| c.to_string()).unwrap_or_default(), 0),
            "badges" => (p.texts(s).unwrap_or_default().join(" "), 0),
            "progress" => {
                e.progress = percent(p);
                if e.progress.is_some() {
                    e.shows.push(s.clone());
                }
                continue;
            }
            "watched" => {
                if p.flag(s, false) {
                    e.shows.push(s.clone());
                }
                continue;
            }
            _ => continue,
        };
        if !text.is_empty() {
            e.says(s, &text);
            e.at_most(s, lines);
            e.shows.push(s.clone());
        }
    }
    if e.image.is_empty() && !p.text("icon").is_empty() {
        e.image = format!("icon {}", p.text("icon"));
    }
}
