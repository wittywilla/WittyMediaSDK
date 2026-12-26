// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rendering: a page, as it is written, becomes a document for one profile on one device.

use crate::cards::{
    clean_actions, clean_control, count_text, first_image, format_runtime, in_progress, round3, sound, sound_actions, titles_text,
    top_genres,
};
use crate::catalogue::{self, CardStyleSpec, SourceSpec, card_style, catalogue, component};
use crate::experience::{object, shell_for, styled, zoned};
use crate::words;
use crate::{
    Action, Condition, Document, Experience, Facet, Item, Layout, Meta, ModuleSet, Node, Page, PageInfo, PageRegions, Personal,
    PersonalInfo, PersonalSection, Props, PropsExt, RegionPlacements, ScreenTime, Section, ThemeScope, VERSION, Viewport, aspect_height,
    evaluate, focus, limits, module_of, profile_for, truncate, valid_route, valid_url,
};
use jiff::ZonedDateTime;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

mod parts;

/// Why a data source has no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// What the page is about isn't there, or isn't this profile's to see.
    #[error("not found")]
    NotFound,
    /// The source failed; the section says so and offers to try again.
    #[error("{0}")]
    Failed(String),
    /// As [`SourceError::Failed`], in words meant for whoever looks at the page: the section shows them.
    #[error("{0}")]
    Said(String),
}

/// Why a page, or a section of one, can't be rendered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// What it is about isn't there, or isn't this profile's to see.
    #[error("not found")]
    NotFound,
    /// The section's data source failed.
    #[error("the section's source failed: {0}")]
    Source(String),
}

impl From<SourceError> for RenderError {
    fn from(e: SourceError) -> Self {
        match e {
            SourceError::NotFound => Self::NotFound,
            SourceError::Failed(m) | SourceError::Said(m) => Self::Source(m),
        }
    }
}

/// One question to a [`Resolver`].
#[derive(Debug, Clone, Default)]
pub struct SourceRequest {
    /// The data source, every $variable filled in.
    pub source: Props,
    /// The page's filters and sort, for a source that follows them.
    pub filter: BTreeMap<String, String>,
    /// How many items to pass over.
    pub offset: usize,
    /// The most items to give.
    pub limit: usize,
}

/// A [`Resolver`]'s answer.
#[derive(Debug, Clone, Default)]
pub struct SourceResult {
    /// What was found.
    pub items: Vec<Item>,
    /// Whether there are items after these.
    pub more: bool,
    /// How many there are in all; 0 when it isn't known.
    pub total: usize,
    /// Why these were chosen, in a line.
    pub reason: String,
    /// The season an "episodes" source chose when none was named.
    pub selected: String,
    /// What these show is changing now: ask again after this many seconds. 0: it isn't.
    pub refresh_sec: i64,
    /// How the person has chosen to see it, over the section's props: a TimeGrid takes its look and
    /// its preview's settings from here, by the names its props have.
    pub options: Props,
}

/// One thing a section is repeated over.
#[derive(Debug, Clone, Default)]
pub struct Each {
    /// Stands for $each in the section's source.
    pub key: String,
    /// Stands for {each} in its title.
    pub label: String,
    /// A library's kind.
    pub kind: String,
    /// Ends the copy's ID in place of the key, when the key is text two copies could share once cut.
    pub id: String,
}

/// Where a page's data comes from. One answers for one request, with the profile's limits applied.
pub trait Resolver {
    /// Answers a data source.
    fn items(&self, req: &SourceRequest) -> Result<SourceResult, SourceError>;
    /// Lists what a section is repeated over.
    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<Each>, SourceError>;
    /// The title a detail page is about.
    fn subject(&self) -> Result<Item, SourceError>;
    /// A show's seasons.
    fn seasons(&self, show: &str) -> Result<Vec<Item>, SourceError>;
    /// The choices of each filter for a library.
    fn facets(&self, library: &str, fields: &[String]) -> Result<Vec<Facet>, SourceError>;
    /// What the person set for one of a module's own settings, one each person sets. None: nothing,
    /// or it isn't one: the setting's default then is the answer, if it has one.
    fn setting(&self, module: &str, key: &str) -> Option<Value> {
        let _ = (module, key);
        None
    }
    /// Whether there is a server around the module's worlds to go back to. An app that is a module
    /// on its own says no.
    fn has_server(&self) -> bool {
        true
    }
    /// Where the app gets a picture of a module's package from, for the background of a world.
    /// Empty: it can't, and the page's colour alone is behind it.
    fn world_picture(&self, module: &str, file: &str) -> String {
        let _ = (module, file);
        String::new()
    }
}

/// Who a page is rendered for, on what, with what.
pub struct RenderContext<'a> {
    /// The app: web, tvos, ios, android, androidtv or desktop.
    pub platform: String,
    /// The device's profile.
    pub profile: Layout,
    /// The window, when the app said how big it is.
    pub viewport: Viewport,
    /// The app's language.
    pub locale: String,
    /// What the app can do: hdr, touch, reducedMotion, moduleViews (it can draw a module's web view).
    pub capabilities: Vec<String>,
    /// The built-in views the app has: coverFlow.
    pub native_views: Vec<String>,
    /// adult, kids or guest.
    pub profile_kind: String,
    /// Whether the profile administers the server.
    pub admin: bool,
    /// Whether the person signs in with a second factor, so a command that asks for the password
    /// asks for the code too.
    pub second_factor: bool,
    /// Stands for {user}.
    pub user_name: String,
    /// Stands for {server}.
    pub server_name: String,
    /// The server's features.
    pub features: Vec<String>,
    /// The modules that are installed and on.
    pub modules: Vec<String>,
    /// The programs the server can start for its modules, by name: ffmpeg.
    pub tools: Vec<String>,
    /// What the profile may not use.
    pub cannot: Vec<String>,
    /// The modules' own parental switches that are on for the person, each as `<module>.<switch>`. What
    /// a module offers for Home behind a switch that isn't here is left out: not said is off.
    pub switches_on: Vec<String>,
    /// The kinds of library the profile can open.
    pub library_kinds: Vec<String>,
    /// What the server knows is so.
    pub flags: BTreeMap<String, bool>,
    /// The server's clock, in its own time zone.
    pub now: ZonedDateTime,
    /// What the page was opened with: library, libraryKind, libraryName, item, show, query.
    pub vars: BTreeMap<String, String>,
    /// The page's filters, sort and tab.
    pub params: BTreeMap<String, String>,
    /// The colours of theme scopes.
    pub scopes: BTreeMap<String, BTreeMap<String, String>>,
    /// The arrangement of the page: the profile's own, or the one an administrator made for everyone.
    pub personal: Option<Personal>,
    /// Whether the profile may make one. One that may not still sees the arrangement it is given.
    pub can_personalise: bool,
    /// The profile's spacing for every page: compact, comfortable or spacious. Empty: the page's own.
    pub density: String,
    /// Says the profile's time for playing is over.
    pub screen_time: Option<ScreenTime>,
    /// Answers the page's data sources. Without one, sections that need data fail.
    pub resolver: Option<&'a dyn Resolver>,
    /// The modules in use.
    pub ui: Option<&'a ModuleSet>,
    /// The look.
    pub experience: Option<&'a Experience>,
    /// The look of live TV the chosen theme suggests, its `tvTheme`. Empty: it suggests none.
    pub tv_theme: String,
    /// The administrator's and the profile's changes to where the frame's regions are.
    pub placements: RegionPlacements,
    /// Where the SDUI routes are.
    pub base_path: String,
    /// Where the page came from: builtin, config or draft.
    pub source: String,
    /// The revision of the configuration.
    pub config_revision: i64,
}

impl Default for RenderContext<'_> {
    fn default() -> Self {
        Self {
            platform: "web".into(),
            profile: profile_for("web", ""),
            viewport: Viewport::default(),
            locale: String::new(),
            capabilities: Vec::new(),
            native_views: Vec::new(),
            profile_kind: "adult".into(),
            admin: false,
            second_factor: false,
            user_name: String::new(),
            server_name: String::new(),
            features: Vec::new(),
            modules: Vec::new(),
            tools: Vec::new(),
            cannot: Vec::new(),
            switches_on: Vec::new(),
            library_kinds: Vec::new(),
            flags: BTreeMap::new(),
            now: ZonedDateTime::now(),
            vars: BTreeMap::new(),
            params: BTreeMap::new(),
            scopes: BTreeMap::new(),
            personal: None,
            can_personalise: false,
            density: String::new(),
            screen_time: None,
            resolver: None,
            ui: None,
            experience: None,
            tv_theme: String::new(),
            placements: RegionPlacements::new(),
            base_path: "/api/v2".into(),
            source: String::new(),
            config_revision: 0,
        }
    }
}

impl RenderContext<'_> {
    pub(crate) fn var(&self, name: &str) -> &str {
        self.vars.get(name).map_or("", String::as_str)
    }

    fn param(&self, name: &str) -> &str {
        self.params.get(name).map_or("", String::as_str)
    }
}

/// How often a page may ask to be drawn again, at the least.
const MAX_REFRESH_SEC: i64 = 300;
/// The most of a synopsis a title's page is sent, in characters: all of one, so More has the rest to
/// show. An app shows a few lines of it until then.
const WHOLE_OVERVIEW: usize = 4000;
/// The most of a name a title's own page is sent, in characters. The page wraps it.
const WHOLE_TITLE: usize = 400;

/// The page parameters a source that follows filters takes.
const FILTERS: [&str; 26] = [
    "sort",
    "desc",
    "genre",
    "decade",
    "year",
    "content",
    "resolution",
    "watched",
    "studio",
    "network",
    "tag",
    "service",
    "series",
    "kind",
    "disc",
    "minRating",
    "within",
    "audio",
    "subtitle",
    "audioFormat",
    "platform",
    "format",
    "reading",
    "edition",
    "search",
    "seed",
];

/// One section to draw: the section as written and, for a copy of a repeated one, what it is for.
#[derive(Clone)]
struct Instance<'p> {
    sec: &'p Section,
    id: String,
    each: Option<Each>,
}

pub(crate) struct Renderer<'a> {
    pub(crate) ctx: &'a RenderContext<'a>,
    page: &'a Page,
    pub(crate) l: Rc<Layout>,
    /// The repeated sections whose list couldn't be told, and why when that is for people to read.
    broken: HashMap<String, Option<String>>,
    /// The data sections that arrived filled so far, and those whose source was asked.
    eager: usize,
    asked: usize,
    /// A condition looked at the time.
    clock: bool,
    /// The soonest of what the section being drawn is waiting for.
    waiting: i64,
    /// The column a Table was asked to be sorted by, and whether from the last to the first: told to
    /// the next source asked.
    sort: Option<(String, bool)>,
    ids: HashSet<String>,
    totals: HashMap<String, usize>,
}

/// Renders a page: chooses the variant, drops the sections whose conditions don't hold, makes the
/// copies of repeated ones, applies the profile's own arrangement, asks for each section's items
/// within the device's budget, and stamps the focus order and the ETag.
///
/// A page should have passed [`crate::validate_page`]. One that hasn't is rendered without what
/// makes no sense.
pub fn render(page: &Page, ctx: &RenderContext<'_>) -> Result<Document, RenderError> {
    if page.when.as_ref().is_some_and(|c| !evaluate(c, ctx)) {
        return Err(RenderError::NotFound);
    }
    let page = zoned(dressed(page, ctx), &ctx.profile.form_factor);
    let mut r = Renderer::new(&page, ctx);
    let (sections, variant) = r.sections();
    let top = r.expand(sections, true)?;
    let (mut top, mut info) = r.personalise(top);
    // A title's page on a phone or a television offers no Customise: nobody comes there for it.
    if page.kind == "detail" && matches!(r.l.form_factor.as_str(), "phone" | "tv") {
        info = None;
    }
    let title = r.fill(&page.title, None, None);
    let mut root = Node { component: "Page".into(), id: "page".into(), props: object(json!({"title": title})), ..Node::default() };
    if r.l.density != "comfortable" {
        root.props.insert("density".into(), r.l.density.clone().into());
    }
    let truncated = top.len() > r.l.budget.max_sections;
    top.truncate(r.l.budget.max_sections);
    let mut shown = HashSet::new();
    for section in &top {
        if let Some(n) = r.build(section, 1)? {
            root.children.push(n);
            shown.insert(section.id.as_str());
        }
    }
    let buttons = r.page_actions();
    if !buttons.is_empty() {
        root.props.insert("actions".into(), buttons.into());
    }
    let keys = r.keys(&object(json!({"keys": page.keys})), None);
    if !keys.is_empty() {
        root.props.insert("keys".into(), keys.into());
    }
    r.finish_filters(&mut root);
    r.finish_docks(&mut root);
    join_docks(&mut root);
    r.ensure_legend(&mut root);
    parts::legend_keys(&mut root);
    apply_tv_level(&mut root, &page, &r.route(), &r.l.form_factor);
    crate::controls::judge(&mut root);
    if !crate::launch::platform(&ctx.platform) {
        crate::launch::prune(&mut root);
    }
    focus::stamp(&mut root);
    for s in info.iter_mut().flat_map(|i| &mut i.sections) {
        s.empty = !s.hidden && !shown.contains(s.id.as_str());
    }
    let own = world_of(&page, ctx);
    let mut doc = Document {
        version: VERSION,
        page: PageInfo {
            id: page.id.clone(),
            kind: page.kind.clone(),
            title,
            icon: page.icon.clone(),
            route: r.address(),
            variant,
            params: r.page_params(),
            tv: page.tv.clone(),
            frame: if own.is_some() && !r.fullscreen() { "world".into() } else { page.frame.clone() },
            world: own.map_or_else(String::new, |(_, w)| w.id.clone()),
        },
        root,
        layout: Some(Layout { truncated, ..(*r.l).clone() }),
        theme: scope_of(&page, ctx),
        personal: info,
        regions: page.regions.as_ref().filter(|_| own.is_none() && !r.fullscreen()).and_then(|x| r.regions(x)),
        screen_time: ctx.screen_time.clone(),
        meta: Meta {
            source: ctx.source.clone(),
            config_revision: ctx.config_revision,
            ttl_seconds: r.ttl(),
            language: words::language(&ctx.locale).into(),
            ..Meta::default()
        },
    };
    doc.meta.etag = crate::etag(&doc);
    doc.meta.generated_at = Some(ctx.now.timestamp());
    Ok(doc)
}

/// The world of a module's the page is in.
fn world_of<'c>(page: &Page, ctx: &RenderContext<'c>) -> Option<(&'c str, &'c crate::World)> {
    ctx.ui.and_then(|ui| ui.world_of(page))
}

/// The page with its presets and rows written out, as the server's look changes it. In a world it is as its module wrote it.
fn dressed(page: &Page, ctx: &RenderContext<'_>) -> Page {
    let whole = expanded(page, ctx);
    if world_of(page, ctx).is_some() { whole } else { styled(whole, ctx.experience, &ctx.placements) }
}

/// The scope a page is in: its module's colours, or in a world every colour and the look of the theme the person chose.
fn scope_of(page: &Page, ctx: &RenderContext<'_>) -> Option<ThemeScope> {
    let look = world_of(page, ctx).and_then(|(module, world)| {
        let picture = |file: &str| ctx.resolver.map_or_else(String::new, |r| r.world_picture(module, file));
        world.look(&crate::world::choice(module, world, ctx), &picture)
    });
    match look {
        Some((tokens, look)) => Some(ThemeScope { scope: page.scope.clone(), tokens, world: Some(look) }),
        None => (!page.scope.is_empty()).then(|| ThemeScope {
            scope: page.scope.clone(),
            tokens: ctx.scopes.get(&page.scope).cloned().unwrap_or_default(),
            world: None,
        }),
    }
}

fn expanded(page: &Page, ctx: &RenderContext<'_>) -> Page {
    let mut page = ctx.ui.map_or_else(|| page.clone(), |ui| ui.expand_page(page));
    home_rows(&mut page.sections, ctx);
    page.variants.iter_mut().for_each(|v| home_rows(&mut v.sections, ctx));
    page
}

/// Writes out a section repeated over `homeSources`: one for each source a module offers for Home.
fn home_rows(list: &mut Vec<Section>, ctx: &RenderContext<'_>) {
    let is_home = |s: &Section| s.repeat.as_ref().is_some_and(|r| r.over == "homeSources");
    if !list.iter().any(|s| is_home(s) || !s.children.is_empty()) {
        return;
    }
    let mut out = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        if !is_home(&s) {
            home_rows(&mut s.children, ctx);
            out.push(s);
            continue;
        }
        let most = match s.repeat.take().map_or(0, |r| r.limit) {
            0 => ctx.profile.budget.repeats,
            n => ctx.profile.budget.repeats.min(n.max(0) as usize),
        };
        let offered = ctx.ui.into_iter().flat_map(ModuleSet::home).filter(|x| offered_to(x, ctx));
        out.extend(offered.take(most).map(|x| {
            let title = first_of(&[&x.title, &x.label]);
            let each = Each { key: x.kind.clone(), ..Each::default() };
            let mut row = Section { id: copy_id(&s.id, &each), ..s.clone() };
            row.source.insert("type".into(), x.kind.clone().into());
            row.props.insert("title".into(), s.props.text_or("title", "{each}").replace("{each}", title).into());
            if row.scope.is_empty() {
                row.scope.clone_from(&x.module);
            }
            row
        }));
    }
    *list = out;
}

/// Whether a module's source for Home is for this profile: its module is on, and the profile may use
/// what every kind of item it gives belongs to. The source itself leaves out single titles.
fn offered_to(x: &SourceSpec, ctx: &RenderContext<'_>) -> bool {
    let barred = |what: &str| ctx.cannot.iter().any(|c| c == what);
    let kept = |kind: &String| match kind.as_str() {
        "channel" => barred("liveTv"),
        "recording" => barred("recordings"),
        "game" => barred("games"),
        _ => false,
    };
    let switched = x.parental.is_empty() || ctx.switches_on.iter().any(|s| s.split_once('.') == Some((&x.module, &x.parental)));
    ctx.modules.contains(&x.module) && switched && !x.yields.iter().any(kept)
}

wire! {
    /// A page of one section's items: what its props.more.url answers, and a season's url.
    SectionItems {
        /// The version of SDUI.
        version: u32,
        /// The node the items belong to.
        section: String,
        /// The items, to add after the ones the app has.
        #[serde(default)]
        items: Vec<Node>,
        ;
        /// "empty": there turned out to be nothing, and the app takes the section off the page.
        state: String,
        /// The section's own properties as they are now.
        props: Props,
        /// The items go in place of the ones the app has.
        replace: bool,
        /// Where the page after this one is.
        next: String,
        /// How the section is kept as it is now, from here on.
        live: Option<Box<crate::LiveUpdate>>,
        /// What activating the section itself does now: a Banner's, a Form's.
        action: Option<Box<Action>>,
    }
}

/// Answers one page of a section's items, or with `offset` 0 the section as it is now. `node` is the
/// ID the section had in the document, `offset` the cursor, and `season` chooses a season of a
/// SeasonList. [`Document::apply`] puts the answer into the page.
pub fn render_section(page: &Page, node: &str, offset: usize, season: &str, ctx: &RenderContext<'_>) -> Result<SectionItems, RenderError> {
    if page.when.as_ref().is_some_and(|c| !evaluate(c, ctx)) {
        return Err(RenderError::NotFound);
    }
    let page = dressed(page, ctx);
    let mut r = Renderer::new(&page, ctx);
    let (sections, _) = r.sections();
    let found = r.find(sections, node).ok_or(RenderError::NotFound)?;
    r.waiting = 0;
    let mut sec = found.sec.clone();
    if sec.component == "SeasonList" && !season.is_empty() {
        sec.source.insert("season".into(), season.into());
    }
    let this = Instance { sec: &sec, id: found.id, each: found.each };
    let mut out = SectionItems { version: VERSION, section: node.into(), ..SectionItems::default() };
    let mut n = Node { component: sec.component.clone(), id: node.into(), ..Node::default() };
    r.ids.insert(node.into());
    out.replace = offset == 0;
    let sourced = !sec.source_type().is_empty();
    let shown = match sec.component.as_str() {
        "Shelf" | "Grid" | "List" | "Carousel" | "NumberedRow" if sourced => {
            let limit = if offset == 0 { r.first_page(&sec) } else { r.l.budget.page_size };
            r.collection_page(&mut n, &this, offset, limit, false)?
        }
        // Show all: everyone, in place of the first few of each part.
        "Credits" => offset == 0 && r.credits(&mut n, &this, true)?,
        "SeasonList" if offset == 0 => r.seasons(&mut n, &this)?,
        "SeasonList" => {
            let (res, _) = r.ask(&sec.source, this.each.as_ref(), offset, r.l.budget.page_size)?;
            for it in &res.items {
                let card = r.card(node, "episode", "m", it, &sec.source);
                n.children.push(card);
            }
            if res.more {
                n.props.insert("more".into(), json!({"url": r.more_url(node, offset + res.items.len(), &[("season", season)])}));
            }
            true
        }
        "Table" => r.table(&mut n, &this, offset)?,
        // Any other section, as it is now: a guide, a progress, a list of controls.
        _ if offset == 0 && component(&sec.component).is_some() => r.draw(&mut n, &this, 1)?,
        _ => return Err(RenderError::NotFound),
    };
    if n.state == "error" {
        return Err(RenderError::Source("try again".into()));
    }
    if !shown || n.state == "empty" {
        out.state = "empty".into();
    }
    if let Some(more) = n.props.remove("more") {
        out.next = more["url"].as_str().unwrap_or("").into();
    }
    if offset == 0 {
        out.live = r.live(&sec, node);
        out.action = n.action.take();
        out.props = std::mem::take(&mut n.props);
    }
    // What arrives later is in its section's focus group. Its order is 0: it comes after what the
    // group has already, in the order given, until the app has put it into the page.
    fn ungrouped(n: &mut Node, group: &str) {
        if crate::focus::focusable(n, false) {
            n.focus = Some(crate::Focus { order: 0, group: group.into(), default: false });
        }
        n.children.iter_mut().for_each(|c| ungrouped(c, group));
    }
    n.children.iter_mut().for_each(|c| ungrouped(c, node));
    out.items = n.children;
    if !crate::launch::platform(&ctx.platform) {
        let mut held = Node {
            children: std::mem::take(&mut out.items),
            props: std::mem::take(&mut out.props),
            action: out.action.take(),
            ..Node::default()
        };
        crate::launch::prune(&mut held);
        (out.items, out.props, out.action) = (held.children, held.props, held.action);
    }
    Ok(out)
}

/// Answers `Ok` with what a source gave, `Err` when the page's subject is missing, and the
/// failure inside for anything else, which is the section's alone.
/// The marks a time grid's slot may carry.
/// One of a TimeGrid's settings: the source's own, which is the person's, over the page's. What the
/// catalogue has no such choice for is as if it weren't there.
fn guide_choice(p: &Props, own: &Props, key: &str) -> Option<Value> {
    let spec = component("TimeGrid").and_then(|c| c.prop(key))?;
    let fits = |v: &Value| match spec.kind.as_str() {
        "enum" => v.as_str().filter(|s| spec.options.iter().any(|o| o.value == *s)).map(Value::from),
        "bool" => v.as_bool().map(Value::from),
        "int" => v.as_i64().map(|n| n.clamp(spec.min.unwrap_or(i64::MIN), spec.max.unwrap_or(i64::MAX)).into()),
        _ => Some(v.clone()),
    };
    own.get(key).and_then(fits).or_else(|| p.get(key).and_then(fits))
}

/// The look a TimeGrid is drawn in. The page's colours go with the page's look: a person who
/// chooses another starts from that one's own.
fn guide_look(p: &Props, own: &Props, ctx: &RenderContext<'_>) -> Props {
    let mut look = Props::new();
    let experience = ctx.experience.map_or("", |e| e.tv_theme.as_str());
    // What the owner chose: the source says it, or it is the page's.
    let page = p.text("look");
    let owner = [own.text("ownerLook"), page].into_iter().find(|l| crate::tv_look(l, "", "", "") == *l).unwrap_or("");
    let name = crate::tv_look(own.text("look"), &ctx.tv_theme, owner, experience);
    look.insert("name".into(), name.into());
    let theirs = if crate::tv_look(page, "", "", "") == page { page } else { crate::tv_look("", &ctx.tv_theme, "", experience) };
    let other = name != theirs;
    let none = Props::new();
    for (key, name) in crate::tvlook::LOOK_PROPS {
        // These go with the look they were chosen for.
        let page = if other && !SHARED_LOOK.contains(&key) { &none } else { p };
        if let Some(v) = guide_choice(page, own, key).filter(|v| v.as_str() != Some("auto")) {
            look.insert(name.into(), v);
        }
    }
    let colours: Props = [if other { None } else { p.object("colors") }, own.object("colors")]
        .into_iter()
        .flatten()
        .flatten()
        .filter(|(k, v)| GUIDE_COLOURS.contains(&k.as_str()) && v.as_str().is_some_and(is_hex))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !colours.is_empty() {
        look.insert("colors".into(), colours.into());
    }
    look
}

/// The sets of channels a guide offers, from its source's options `sets` ({value, label} each) and
/// `set` (the one these rows are of): each with what choosing it does, the page's `chooseSet` with
/// `set` put in.
fn guide_sets(p: &Props, own: &Props) -> Vec<Value> {
    let Some(choose) = p.get("chooseSet").and_then(|a| <Action as serde::Deserialize>::deserialize(a).ok()).filter(sound) else {
        return Vec::new();
    };
    let sets = own.array("sets").iter().filter_map(Value::as_object).filter(|s| !s.text("label").is_empty());
    let one = |s: &Props| {
        let (value, label) = (s.id("value"), truncate(s.text("label"), 40));
        let mut m = json!({"value": value, "label": label, "action": crate::keys::given(choose.clone(), "set", value.clone())});
        if value == own.id("set") {
            m["selected"] = true.into();
        }
        m
    };
    sets.take(60).map(one).collect()
}

/// The colours of a guide a person may choose.
pub(crate) const GUIDE_COLOURS: [&str; 7] = ["background", "programmes", "onNow", "highlight", "accent", "text", "panel"];

/// A page's choices for its guide that hold in any look.
const SHARED_LOOK: [&str; 11] = [
    "density",
    "nowLine",
    "showProgress",
    "episodeNames",
    "descriptions",
    "previewDetails",
    "logos",
    "art",
    "previewSide",
    "logoLook",
    "showNames",
];

/// `#rrggbb`.
pub(crate) fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

const SLOT_FLAGS: [&str; 6] = ["new", "live", "recording", "reminder", "encrypted", "favourite"];

/// Where clocks are read with twelve hours.
const TWELVE_HOURS: [&str; 9] = ["en", "en-US", "en-CA", "en-AU", "en-NZ", "en-PH", "en-IN", "hi", "hi-IN"];

/// What was answered, or the words to show in its place (none for a failure that isn't for people).
fn or_missing<T>(r: Result<T, SourceError>) -> Result<Result<T, Option<String>>, RenderError> {
    match r {
        Ok(v) => Ok(Ok(v)),
        Err(SourceError::NotFound) => Err(RenderError::NotFound),
        Err(SourceError::Failed(_)) => Ok(Err(None)),
        Err(SourceError::Said(m)) => Ok(Err(Some(m))),
    }
}

fn first_of<'s>(list: &[&'s str]) -> &'s str {
    list.iter().find(|s| !s.is_empty()).copied().unwrap_or("")
}

/// Copies the properties that say something.
fn copy(to: &mut Props, from: &Props, keys: &[&str]) {
    for k in keys {
        if let Some(v) = from.get(*k).filter(|v| !v.is_null() && v.as_str() != Some("")) {
            to.insert((*k).into(), v.clone());
        }
    }
}

fn list_or_default(component_name: &str, p: &Props, key: &str) -> Vec<String> {
    p.texts(key).unwrap_or_else(|| component(component_name).map(|c| c.default_list(key)).unwrap_or_default())
}

/// Whether a tab is anywhere in these sections.
fn holds_tab(list: &[Section], id: &str) -> bool {
    !id.is_empty() && list.iter().any(|s| (s.component == "Tab" && s.id == id) || holds_tab(&s.children, id))
}

/// Whether something in these sections follows the page's filters.
fn follows_filters(list: &[Section]) -> bool {
    list.iter().any(|s| s.source.flag("filterable", false) || follows_filters(&s.children))
}

fn list_like(c: &str) -> bool {
    matches!(c, "List" | "NumberedRow")
}

impl<'a> Renderer<'a> {
    fn new(page: &'a Page, ctx: &'a RenderContext<'a>) -> Self {
        let mut l = ctx.profile.clone().with_viewport(&ctx.viewport);
        let own = world_of(page, ctx);
        let look = ctx.experience.filter(|_| own.is_none());
        if let Some(look) = look {
            l = l.with_density(look.pages.density.trim());
        }
        // The profile's spacing for every page, then this page's own choice over it.
        l = l.with_density(&ctx.density);
        let mut r = Self {
            ctx,
            page,
            l: Rc::default(),
            eager: 0,
            asked: 0,
            broken: HashMap::new(),
            clock: false,
            waiting: 0,
            sort: None,
            ids: HashSet::new(),
            totals: HashMap::new(),
        };
        if let Some(p) = r.personal("density") {
            l = l.with_density(&p.density);
        }
        l.shell = match own {
            _ if page.frame == "fullscreen" => None,
            Some((module, world)) => Some(crate::world::shell(module, world, page, &r.address(), ctx)),
            None => look.map(|look| shell_for(look, &l.form_factor).arranged(&ctx.placements, &l.form_factor)),
        };
        l.reduced_motion |= ctx.capabilities.iter().any(|c| c == "reducedMotion");
        r.l = Rc::new(l);
        r
    }

    /// The server's look, which a page in a module's world has nothing of.
    fn look(&self) -> Option<&'a Experience> {
        self.ctx.experience.filter(|_| world_of(self.page, self.ctx).is_none())
    }

    /// Whether the page is drawn without the app's bars.
    fn fullscreen(&self) -> bool {
        self.page.frame == "fullscreen"
    }

    /// The arrangement, when this about the page can be arranged.
    fn personal(&self, what: &str) -> Option<&'a Personal> {
        self.ctx.personal.as_ref().filter(|_| self.open(what))
    }

    /// Whether the page lets this about it be arranged.
    fn open(&self, what: &str) -> bool {
        self.page.personal.as_ref().is_none_or(|p| p.allow.iter().any(|a| a == what))
    }

    /// Whether the profile may change this about the page.
    fn may(&self, what: &str) -> bool {
        self.ctx.can_personalise && self.open(what)
    }

    /// How the profile chose to see a section, if it is one of the ways the section has.
    fn view(&self, id: &str, ways: &[&str]) -> Option<&'a str> {
        let own = self.personal("view").and_then(|p| p.view.get(id))?;
        ways.contains(&own.as_str()).then_some(own.as_str())
    }

    /// The sections in force: the first variant's whose condition holds, or the page's own.
    fn sections(&mut self) -> (&'a [Section], String) {
        for v in &self.page.variants {
            if self.holds(v.when.as_ref()) {
                return (&v.sections, v.id.clone());
            }
        }
        (&self.page.sections, String::new())
    }

    fn holds(&mut self, c: Option<&Condition>) -> bool {
        self.clock |= c.is_some_and(Condition::uses_clock);
        c.is_none_or(|c| evaluate(c, self.ctx))
    }

    /// Drops the sections whose conditions don't hold and makes the copies of repeated ones.
    fn expand<'p>(&mut self, sections: &'p [Section], repeats: bool) -> Result<Vec<Instance<'p>>, RenderError> {
        let mut out = Vec::new();
        for s in sections {
            if !self.holds(s.when.as_ref()) {
                continue;
            }
            let Some(rep) = &s.repeat else {
                out.push(Instance { sec: s, id: s.id.clone(), each: None });
                continue;
            };
            let Some(resolver) = self.ctx.resolver.filter(|_| repeats) else { continue };
            let mut limit = self.l.budget.repeats;
            if rep.limit > 0 {
                limit = limit.min(rep.limit as usize);
            }
            let found = if rep.over == "items" { self.each_item(rep, limit) } else { resolver.each(&rep.over, &rep.kinds, limit) };
            let found = or_missing(found)?;
            // What it is repeated over can't be told: the page says so in its place, not nothing.
            if let Err(words) = found {
                if !matches!(s.component.as_str(), "Tab" | "Widget" | "ListItem") {
                    self.broken.insert(s.id.clone(), words);
                    out.push(Instance { sec: s, id: s.id.clone(), each: Some(Each::default()) });
                }
                continue;
            }
            // Repeated over nothing at all, a section that has something to say then says it once.
            if found.as_ref().is_ok_and(Vec::is_empty) && s.props.text("empty") == "message" {
                out.push(Instance { sec: s, id: s.id.clone(), each: Some(Each::default()) });
                continue;
            }
            let each = found.unwrap_or_default();
            out.extend(each.into_iter().take(limit).map(|e| Instance { sec: s, id: copy_id(&s.id, &e), each: Some(e) }));
        }
        Ok(out)
    }

    /// Applies the profile's own arrangement to the top-level sections: hidden ones go, pinned ones
    /// come first in the order they were pinned, then the rest in the profile's order, and those it
    /// never placed after them. A locked section is never hidden and never moves: the others flow
    /// around it.
    fn personalise<'p>(&self, top: Vec<Instance<'p>>) -> (Vec<Instance<'p>>, Option<PersonalInfo>) {
        let ctx = self.ctx;
        if !ctx.can_personalise && ctx.personal.is_none() && top.is_empty() {
            return (top, None);
        }
        let mut info = PersonalInfo {
            editable: ctx.can_personalise,
            url: format!("{}/screens/{}/personal", ctx.base_path, self.page.id),
            ..PersonalInfo::default()
        };
        // Live TV is the guide from edge to edge: nothing on it is the profile's to move.
        if ctx.can_personalise && self.page.kind != "livetv" {
            let policy = self.page.personal.as_ref();
            let kinds = catalogue().lists.personal_kinds.iter().map(|k| &k.value);
            info.allow = kinds.filter(|k| policy.is_none_or(|p| p.allow.contains(k))).cloned().collect();
        }
        let nothing = Personal::default();
        let p = ctx.personal.as_ref().unwrap_or(&nothing);
        info.density.clone_from(&p.density);
        let fixed = self.page.kind == "livetv";
        let allowed = |what: &str, list: &'a [String]| if !fixed && self.open(what) { list } else { &[] };
        let (hidden, pinned, order) = match ctx.personal.as_ref() {
            Some(p) => (allowed("hide", &p.hidden), allowed("pin", &p.pinned), allowed("reorder", &p.order)),
            None => (&[][..], &[][..], &[][..]),
        };
        let place = |list: &[String], id: &str| list.iter().position(|x| x == id);
        let rank = |i: usize, s: &Instance<'_>| {
            if let Some(n) = place(pinned, &s.id) {
                return (0, n, i);
            }
            // A copy of a repeated section the profile never placed sits with its siblings.
            let own = place(order, &s.id).or_else(|| s.each.as_ref().and_then(|_| place(order, &s.sec.id)));
            own.map_or((2, i, i), |n| (1, n, i))
        };
        let mut free: Vec<_> = top.iter().enumerate().filter(|(_, s)| !s.sec.locked).map(|(i, s)| (rank(i, s), s.clone())).collect();
        free.sort_by_key(|(rank, _)| *rank);
        let mut free = free.into_iter().map(|(_, s)| s);
        let mut out = Vec::with_capacity(top.len());
        for s in top {
            let locked = s.sec.locked;
            let s = if locked { s } else { free.next().expect("one for each that isn't locked") };
            let row = PersonalSection {
                id: s.id.clone(),
                title: self.section_title(&s),
                locked,
                pinned: !locked && pinned.contains(&s.id),
                hidden: !locked && hidden.contains(&s.id),
                empty: false,
            };
            if !row.hidden {
                out.push(s);
            }
            info.sections.push(row);
        }
        (out, Some(info))
    }

    /// What a "Customise" list calls a section.
    fn section_title(&self, s: &Instance<'_>) -> String {
        let source = self.source_spec(s.sec.source_type());
        let title = first_of(&[s.sec.props.text("title"), source.map_or("", |s| &s.title)]);
        if title.is_empty() {
            return component(&s.sec.component).map_or(&s.sec.component, |c| &c.label).clone();
        }
        self.fill(title, s.each.as_ref(), Some(&s.sec.source))
    }

    /// How long an app may keep the page, never long when a condition looked at the time.
    fn ttl(&self) -> i64 {
        let ttl = match self.page.kind.as_str() {
            _ if self.page.ttl_seconds > 0 => self.page.ttl_seconds,
            "home" | "livetv" => 60,
            "search" => 0,
            _ => 300,
        };
        if self.clock && (ttl == 0 || ttl > 60) { 60 } else { ttl }
    }

    fn route(&self) -> String {
        let v = |k: &str| self.ctx.var(k);
        let id = &self.page.id;
        match self.page.kind.as_str() {
            "home" => "/".into(),
            "library" => format!("/library/{}", v("library")),
            "custom" => format!("/page/{id}"),
            "detail" if !v("person").is_empty() => format!("/person/{}", v("person")),
            "detail" if !v("collection").is_empty() => format!("/collections/{}", v("collection")),
            "detail" if !v("album").is_empty() => {
                format!("/album/{}?artist={}&album={}", v("library"), query_escape(v("artist")), query_escape(v("album")))
            }
            "detail" if !v("item").is_empty() => format!("/item/{}", v("item")),
            "detail" if !v("show").is_empty() => format!("/show/{}", v("show")),
            "detail" if !v("artist").is_empty() => format!("/artist/{}?name={}", v("library"), query_escape(v("artist"))),
            kind => catalogue::page_kind(kind).map_or_else(|| format!("/page/{id}"), |k| k.route.clone()),
        }
    }

    /// The page's address with what it was opened at: a custom page's title, name and what it is of,
    /// and the tab, so that a link to it opens the same.
    fn address(&self) -> String {
        let route = self.route();
        let custom = route.starts_with("/page/");
        let about = ["item", "name", "of"].into_iter().filter(|_| custom).map(|k| (k, self.ctx.var(k)));
        let mut q: Vec<String> = about
            .chain([("tab", self.ctx.param("tab"))])
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={}", query_escape(v)))
            .collect();
        if q.is_empty() {
            return route;
        }
        let join = if route.contains('?') { "&" } else { "?" };
        q[0].insert_str(0, join);
        route + &q.join("&")
    }

    /// What the page was opened with, as an app sends it back.
    fn page_params(&self) -> BTreeMap<String, String> {
        let names = ["library", "item", "show", "season", "collection", "artist", "album", "person", "name", "of"];
        let mut out: BTreeMap<_, _> = names.iter().map(|k| ((*k).to_owned(), self.ctx.var(k).to_owned())).collect();
        out.insert("q".into(), self.ctx.var("query").into());
        out.extend(self.ctx.params.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.clone())));
        out.retain(|_, v| !v.is_empty());
        out
    }

    /// Where more of a section's items are.
    fn more_url(&self, id: &str, offset: usize, extra: &[(&str, &str)]) -> String {
        let mut q = self.page_params();
        q.remove("tab");
        q.extend(extra.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        q.insert("cursor".into(), offset.to_string());
        format!("{}/screens/{}/sections/{}/items?{}", self.ctx.base_path, self.page.id, path_escape(id), more_query(q))
    }

    /// A word the renderer writes, in the app's language.
    fn word(&self, id: &str) -> &'static str {
        words::word(&self.ctx.locale, id)
    }

    /// A word with its braces filled in.
    fn word_with(&self, id: &str, values: &[(&str, &str)]) -> String {
        words::fill(&self.ctx.locale, id, values)
    }

    /// Fills in the placeholders of a written text. One that isn't known stays as it is.
    fn fill(&self, s: &str, each: Option<&Each>, source: Option<&Props>) -> String {
        if !s.contains('{') {
            return s.into();
        }
        // A greeting to nobody, such as in an app with no profiles, has no comma left over.
        let unnamed = self.ctx.user_name.is_empty().then(|| s.replace(", {user}", ""));
        let (mut out, mut rest) = (String::new(), unnamed.as_deref().unwrap_or(s));
        while let Some((before, after)) = rest.split_once('{') {
            out += before;
            let known = after.split_once('}').and_then(|(name, tail)| Some((self.placeholder(name, each, source)?, tail)));
            match known {
                Some((value, tail)) => {
                    out += &value;
                    rest = tail;
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        (out + rest).trim().into()
    }

    fn placeholder(&self, name: &str, each: Option<&Each>, source: Option<&Props>) -> Option<String> {
        Some(match name {
            "user" => self.ctx.user_name.clone(),
            "server" => self.ctx.server_name.clone(),
            "greeting" => greeting(&self.ctx.locale, &self.ctx.now).into(),
            "library" => self.ctx.var("libraryName").into(),
            "title" | "query" | "name" => self.ctx.var(name).into(),
            "each" => each.map(|e| e.label.clone()).unwrap_or_default(),
            "genre" | "studio" | "tag" | "network" => source.map(|s| self.resolve(&s.id(name), each)).unwrap_or_default(),
            _ => return None,
        })
    }

    /// What a "$name" stands for; any other value is itself.
    fn resolve(&self, s: &str, each: Option<&Each>) -> String {
        match s.strip_prefix('$') {
            Some("each") => each.map(|e| e.key.clone()).unwrap_or_default(),
            Some(name) => self.ctx.var(name).into(),
            None => s.into(),
        }
    }

    /// A value with the $variable in it filled in.
    fn resolve_value(&self, v: &Value) -> Value {
        v.as_str().map_or_else(|| v.clone(), |s| self.resolve(s, None).into())
    }

    /// The source with every $variable filled in; `None` when one it needs stands for nothing.
    fn resolved(&self, source: &Props, each: Option<&Each>) -> Option<Props> {
        let spec = self.source_spec(source.text("type"));
        let mut out = Props::new();
        for (k, v) in source {
            let Some(name) = v.as_str().filter(|s| s.starts_with('$')) else {
                out.insert(k.clone(), v.clone());
                continue;
            };
            let value = self.resolve(name, each);
            if !value.is_empty() {
                out.insert(k.clone(), value.into());
            } else if spec.is_some_and(|s| s.params.iter().any(|p| p.name == *k && p.required)) {
                return None;
            }
        }
        Some(out)
    }

    pub(crate) fn unique_id(&mut self, id: &str) -> String {
        let base = clip_id(id);
        let mut id = base.clone();
        for n in 2.. {
            if !self.ids.contains(&id) {
                break;
            }
            id = format!("{base}~{n}");
        }
        self.ids.insert(id.clone());
        id
    }

    pub(crate) fn scope(&self, n: &mut Node, scope: &str) {
        if !scope.is_empty() {
            n.scope = scope.into();
            n.tokens = self.ctx.scopes.get(scope).cloned().unwrap_or_default();
        }
    }

    /// A source's description: the catalogue's, or a module's in use.
    fn source_spec(&self, name: &str) -> Option<&'a SourceSpec> {
        self.ctx.ui.and_then(|ui| ui.source(name)).or_else(|| catalogue::source(name))
    }

    /// Draws one section; `None` when there is nothing to show.
    fn build(&mut self, at: &Instance<'_>, depth: usize) -> Result<Option<Node>, RenderError> {
        let s = at.sec;
        if depth > limits::DEPTH || component(&s.component).is_none() {
            return Ok(None);
        }
        let mut n = Node { component: s.component.clone(), id: self.unique_id(&at.id), ..Node::default() };
        self.scope(&mut n, &s.scope);
        if let Some(words) = self.broken.get(&s.id).filter(|_| nothing(at.each.as_ref())).cloned() {
            self.broke(&mut n, at, words);
            return Ok(Some(n));
        }
        let outer = std::mem::take(&mut self.waiting);
        let drawn = self.draw(&mut n, at, depth)?;
        n.live = self.live(s, &n.id);
        self.waiting = outer;
        if drawn {
            n.show_if = s.show_if.clone().map(Box::new);
            return Ok(Some(n));
        }
        self.ids.remove(&n.id);
        Ok(None)
    }

    /// How a section is kept as it is now: as the page says, and as often as its source asks while
    /// something in it is in progress.
    fn live(&self, s: &Section, id: &str) -> Option<Box<crate::LiveUpdate>> {
        let mut live = s.live.clone().unwrap_or_default();
        if self.waiting > 0 && (live.every_sec == 0 || self.waiting < live.every_sec) {
            live.every_sec = self.waiting;
        }
        if live.every_sec == 0 && live.topic.is_empty() {
            return None;
        }
        live.every_sec = live.every_sec.clamp(0, MAX_REFRESH_SEC);
        live.url = self.more_url(id, 0, &[]);
        Some(Box::new(live))
    }

    /// The items a section is repeated over.
    fn each_item(&mut self, rep: &crate::Repeat, limit: usize) -> Result<Vec<Each>, SourceError> {
        let (res, _) = self.ask(&rep.source, None, 0, limit)?;
        Ok(res.items.into_iter().map(|it| Each { key: it.id, label: it.title, kind: it.kind, id: String::new() }).collect())
    }

    fn draw(&mut self, n: &mut Node, at: &Instance<'_>, depth: usize) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let each = at.each.as_ref();
        let has_source = !s.source_type().is_empty();
        // A text with its placeholders filled in, set when it says something.
        macro_rules! fill {
            ($key:literal) => {{
                let t = self.fill(p.text($key), each, None);
                let says = !t.is_empty();
                if says {
                    n.props.insert($key.into(), t.into());
                }
                says
            }};
        }
        Ok(match s.component.as_str() {
            "Shelf" | "Grid" | "Carousel" | "NumberedRow" => self.collection(n, at)?,
            "CrossBar" | "Tabs" => self.tabs(n, at, depth)?,
            "WidgetGrid" => {
                n.props.insert("columns".into(), p.int("columns", 4).into());
                copy(&mut n.props, p, &["flow"]);
                self.children(n, at, depth)?
            }
            "Widget" => self.widget(n, at)?,
            "List" => {
                let shown = if has_source {
                    self.collection(n, at)?
                } else {
                    fill!("title");
                    if !matches!(p.text("headingStyle"), "" | "plain") {
                        copy(&mut n.props, p, &["headingStyle"]);
                    }
                    self.children(n, at, depth)?
                };
                if p.flag("dense", false) {
                    n.props.insert("dense".into(), true.into());
                }
                shown
            }
            "Hero" => self.hero(n, at)?,
            "SeasonList" => self.seasons(n, at)?,
            "TrackList" => self.tracks(n, at)?,
            "TimeGrid" => self.time_grid(n, at)?,
            "Table" => self.table(n, at, 0)?,
            "LogView" => self.log(n, at)?,
            "Progress" => self.progress(n, at)?,
            "Code" => self.code(n, at)?,
            "Countdown" => self.countdown(n, at)?,
            "Credits" => self.credits(n, at, false)?,
            "Banner" => self.banner(n, at)?,
            "DetailHeader" => self.header(n, at)?,
            "FilterBar" => self.filter_bar(n, at)?,
            "Dock" => {
                self.dock(n, at, depth)?;
                true
            }
            "KeyLegend" => {
                let keys = self.keys(p, each);
                if !keys.is_empty() {
                    n.props.insert("keys".into(), keys.into());
                }
                key_legend(&self.ctx.locale, n, p) || n.props.contains_key("keys")
            }
            "Text" => {
                copy(&mut n.props, p, &["format", "role", "align", "maxLines"]);
                fill!("text")
            }
            "Notice" => {
                if !self.notice(n, at)? {
                    return Ok(false);
                }
                if !p.text("dismissLabel").is_empty() && !p.text("dismissOp").is_empty() {
                    let mut d = json!({"label": p.text("dismissLabel"), "op": p.text("dismissOp")});
                    if let Some(m) = p.object("dismissParams").filter(|m| !m.is_empty()) {
                        d["params"] = m.iter().map(|(k, v)| (k.clone(), self.resolve_value(v))).collect();
                    }
                    n.props.insert("dismiss".into(), d);
                }
                true
            }
            "Button" => {
                n.props.insert("label".into(), self.fill(p.text("label"), each, None).into());
                copy(&mut n.props, p, &["icon", "variant"]);
                n.action = self.link(p).map(Box::new);
                // A command the server doesn't carry out yet is drawn, and can't be pressed.
                if catalogue::command(p.text("op")).is_some_and(|c| c.pending) {
                    n.props.insert("disabled".into(), true.into());
                }
                n.action.is_some()
            }
            "ListItem" => {
                n.props.insert("title".into(), self.fill(p.text("title"), each, None).into());
                copy(&mut n.props, p, &["subtitle", "icon", "trailing", "guideLook"]);
                for key in ["onHighlight", "onLeave"] {
                    let does = p.get(key).and_then(|a| <Action as serde::Deserialize>::deserialize(a).ok());
                    if let Some(does) = does.filter(sound) {
                        n.props.insert(key.into(), json!(does));
                    }
                }
                n.action = self.link(p).map(Box::new);
                true
            }
            "Image" => {
                let (src, aspect) = (p.text("src"), p.text_or("aspect", "16/9"));
                if src.is_empty() {
                    return Ok(false);
                }
                copy(&mut n.props, p, &["alt", "fit", "rounded"]);
                n.props.insert("aspect".into(), aspect.into());
                n.props.insert("image".into(), self.picture(src, self.l.canvas.width.clamp(430, 960), aspect, "image"));
                n.action = self.link(p).map(Box::new);
                true
            }
            "SearchBox" => {
                copy(&mut n.props, p, &["placeholder", "autofocus"]);
                n.props.insert("clearLabel".into(), self.word("clearSearch").into());
                if p.text("target").is_empty() {
                    if !self.ctx.var("query").is_empty() {
                        n.props.insert("query".into(), self.ctx.var("query").into());
                    }
                    n.action = Some(Box::new(Action::navigate("/search")));
                } else {
                    // In place: the app asks for this page again with search set, after the pause.
                    n.props.insert("target".into(), p.text("target").into());
                    n.props.insert("param".into(), "search".into());
                    let or = |key: &str, usual: i64, low: i64, high: i64| {
                        if p.contains_key(key) { p.loose_int(key).clamp(low, high) } else { usual }
                    };
                    n.props.insert("debounceMs".into(), or("debounceMs", 300, 150, 2000).into());
                    n.props.insert("minLength".into(), or("minLength", 2, 1, 10).into());
                    if !self.ctx.param("search").is_empty() {
                        n.props.insert("query".into(), self.ctx.param("search").into());
                    }
                }
                true
            }
            "Divider" => {
                copy(&mut n.props, p, &["inset"]);
                true
            }
            "Spacer" => {
                n.props.insert("size".into(), p.text_or("size", "m").into());
                true
            }
            "QR" => self.qr(n, at)?,
            "Form" => {
                fill!("title");
                n.props.insert("submitLabel".into(), p.text_or("submitLabel", self.word("save")).into());
                copy(&mut n.props, p, &["cancelLabel", "sendAsIs"]);
                n.action = Some(Box::new(self.command_of(p, self.resolve(&p.id("item"), each))));
                self.children(n, at, depth)? && !p.text("op").is_empty()
            }
            "Stack" | "Split" | "Tab" => {
                copy(&mut n.props, p, &["direction", "gap", "align", "wrap", "ratio", "stackBelow"]);
                self.children(n, at, depth)?
            }
            "NativeView" if self.has_view(p.text("view")) => {
                n.props.insert("view".into(), p.text("view").into());
                let library = self.resolve(&p.id("library"), each);
                if !library.is_empty() {
                    n.props.insert("library".into(), library.into());
                }
                // The rest are the view's own: a module's web view gets them as its `params`.
                for (k, v) in p.iter().filter(|(k, _)| !matches!(k.as_str(), "view" | "library")) {
                    n.props.insert(k.clone(), self.resolve_value(v));
                }
                if !module_of(p.text("view")).is_empty() {
                    self.opened_with(&mut n.props);
                }
                true
            }
            "NativeView" => {
                // The app has no such view: the page's own sections stand in.
                n.component = "Stack".into();
                self.children(n, at, depth)?
            }
            _ => false,
        })
    }

    /// Adds what the page was opened with, by the names its kind and its module's routes declare. What
    /// the section says itself stays, and all of it stays within what a view may be opened with.
    fn opened_with(&self, props: &mut Props) {
        const MOST: usize = 4096;
        let kind = crate::catalogue::page_kind(&self.page.kind).map_or(&[][..], |k| &k.params);
        let routes = self.ctx.ui.map_or(&[][..], |ui| ui.routes()).iter().filter(|r| r.page == self.page.id);
        let mut size = serde_json::to_string(props).map_or(MOST, |s| s.len());
        for name in kind.iter().chain(routes.flat_map(|r| r.params.keys())) {
            let value = first_of(&[self.ctx.param(name), self.ctx.var(name)]);
            // The name, the value as it is written, two more quotes, a colon and a comma.
            let more = name.len() + Value::from(value).to_string().len() + 4;
            if value.is_empty() || props.contains_key(name) || name == "view" || size + more > MOST {
                continue;
            }
            size += more;
            props.insert(name.clone(), value.into());
        }
    }

    /// Whether the app draws this view: one it has built in, or a module's web view when the app
    /// hosts web views (`moduleViews`) and the module has it.
    fn has_view(&self, view: &str) -> bool {
        if module_of(view).is_empty() {
            self.ctx.native_views.iter().any(|v| v == view)
        } else {
            self.ctx.capabilities.iter().any(|c| c == "moduleViews") && self.ctx.ui.is_some_and(|ui| ui.has_view(view))
        }
    }

    /// The buttons in the page's title row. One whose command the server doesn't carry out yet is
    /// left out: a title's row holds nothing that can't be pressed.
    fn page_actions(&mut self) -> Vec<Value> {
        let page = self.page;
        let mut out = Vec::new();
        for s in page.actions.iter().filter(|s| s.component == "Button") {
            let p = &s.props;
            if !self.holds(s.when.as_ref()) || catalogue::command(p.text("op")).is_some_and(|c| c.pending) {
                continue;
            }
            let label = self.fill(p.text("label"), None, None);
            let Some(action) = self.link(p).filter(|_| !label.is_empty()) else { continue };
            let mut b = json!({"id": s.id, "label": label, "action": action});
            if catalogue::icon(p.text("icon")).is_some() {
                b["icon"] = p.text("icon").into();
            }
            if matches!(p.text("variant"), "" | "primary") {
                b["primary"] = true.into();
            }
            out.push(b);
        }
        out
    }

    /// Draws the sections inside a container; whether there are any.
    fn children(&mut self, n: &mut Node, at: &Instance<'_>, depth: usize) -> Result<bool, RenderError> {
        for mut c in self.expand(&at.sec.children, true)? {
            c.each = c.each.or_else(|| at.each.clone());
            n.children.extend(self.build(&c, depth + 1)?);
        }
        Ok(!n.children.is_empty())
    }

    /// What a button-like section does: the one of op, back, to, native and url that is set.
    /// The command a section runs: its op, item and params, the questions asked first (confirm,
    /// reauth, phrase), and with `upload` a file asked for and sent before it runs.
    fn command_of(&self, p: &Props, item: String) -> Action {
        let mut a = Action::command(p.text("op"), item);
        a.confirm = p.text("confirm").into();
        a.phrase = p.text("phrase").into();
        if matches!(p.text("reauth"), "password" | "passwordAndCode") {
            a.reauth = p.text("reauth").into();
        }
        // A command that needs the password says so itself: a page can't leave the question out.
        let needs = self.ctx.ui.and_then(|ui| ui.command(&a.op)).is_some_and(|c| c.reauth);
        if a.reauth.is_empty() && needs {
            a.reauth = "password".into();
        }
        if a.reauth == "password" && self.ctx.second_factor {
            a.reauth = "passwordAndCode".into();
        }
        a.params = p.object("params").into_iter().flatten().map(|(k, v)| (k.clone(), self.resolve_value(v))).collect();
        // Only the app puts the person's password there, so a page can't send guesses of its own.
        a.params.remove("confirm");
        if let Some(u) = p.object("upload") {
            a.kind = "upload".into();
            for key in ["name", "accept", "maxMb"] {
                if let Some(v) = u.get(key) {
                    a.params.insert(key.into(), v.clone());
                }
            }
        }
        a
    }

    fn link(&self, p: &Props) -> Option<Action> {
        let item = || self.resolve(&p.id("item"), None);
        if !p.text("op").is_empty() {
            return Some(self.command_of(p, item())).filter(sound);
        }
        if !p.text("download").is_empty() {
            let mut a = Action { kind: "download".into(), url: p.text("download").into(), ..Action::default() };
            if !p.text("filename").is_empty() {
                a.params.insert("filename".into(), p.text("filename").into());
            }
            return Some(a).filter(sound);
        }
        if !p.text("copy").is_empty() {
            let text = self.fill(p.text("copy"), None, None);
            return Some(Action { kind: "copy".into(), ..Action::default() }.with("text", text)).filter(sound);
        }
        if p.flag("back", false) {
            return Some(Action { kind: "back".into(), ..Action::default() });
        }
        if !p.text("to").is_empty() {
            return Some(Action::navigate(p.text("to")));
        }
        if !p.text("native").is_empty() {
            let a = Action::native(p.text("native"));
            // A module's settings are the page's own module's unless it names another.
            if a.to == "moduleSettings" {
                let own = self.ctx.ui.and_then(|ui| ui.page_module(&self.page.id)).unwrap_or(&self.page.scope);
                let module = first_of(&[&item(), own]).to_owned();
                return (!module.is_empty()).then(|| Action::module_settings(module));
            }
            return Some(if item().is_empty() { a } else { a.with("item", item()) });
        }
        let url = p.text("url");
        (!url.is_empty() && self.l.external_links).then(|| Action { kind: "external".into(), url: url.into(), ..Action::default() })
    }

    fn qr(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let mut value = self.fill(p.text("value"), at.each.as_ref(), None);
        let mut label = self.fill(p.text("label"), at.each.as_ref(), None);
        if !s.source_type().is_empty() {
            let found = or_missing(self.ask(&s.source, at.each.as_ref(), 0, 1))?.ok().and_then(|(res, _)| res.items.into_iter().next());
            let Some(it) = found else { return Ok(false) };
            value = it.link;
            if label.is_empty() {
                label = it.title;
            }
        }
        if !valid_route(&value) && !valid_url(&value) {
            return Ok(false);
        }
        n.props = object(json!({"isRoute": value.starts_with('/'), "value": value, "size": p.text_or("size", "m")}));
        if !label.is_empty() {
            n.props.insert("label".into(), label.into());
        }
        Ok(true)
    }

    /// How many items a section's first page asks for.
    fn first_page(&self, s: &Section) -> usize {
        let budget = &self.l.budget;
        let mut n = match s.component.as_str() {
            "Grid" => budget.grid_items,
            "List" | "NumberedRow" | "TrackList" | "SeasonList" | "Table" => budget.list_items,
            _ => budget.shelf_items,
        };
        for most in [s.props.int("maxItems", 0), s.source.loose_int("limit")] {
            if most > 0 {
                n = n.min(most as usize);
            }
        }
        n
    }

    /// Asks the resolver. Answers with the source as it was asked, its variables filled in.
    fn ask(&mut self, source: &Props, each: Option<&Each>, offset: usize, mut limit: usize) -> Result<(SourceResult, Props), SourceError> {
        let Some(resolver) = self.ctx.resolver else { return Err(SourceError::Failed("there is nowhere to get data from".into())) };
        let kind = source.text("type");
        if nothing(each) && source.values().any(|v| v == "$each") {
            return Ok(Default::default());
        }
        // A source that isn't known is a module's that isn't in use: there is nothing in it.
        let (Some(asked), true) = (self.resolved(source, each), kind.is_empty() || self.source_spec(kind).is_some()) else {
            return Ok(Default::default());
        };
        let most = source.loose_int("limit").max(0) as usize;
        if most > 0 {
            if offset >= most {
                return Ok((SourceResult { total: most, ..SourceResult::default() }, asked));
            }
            limit = limit.min(most - offset);
        }
        let mut filter = BTreeMap::new();
        if let Some((key, desc)) = self.sort.take() {
            filter.insert("sort".to_owned(), key);
            if desc {
                filter.insert("desc".to_owned(), "true".to_owned());
            }
        }
        if source.flag("filterable", false) {
            filter.extend(FILTERS.iter().map(|k| ((*k).to_owned(), self.ctx.param(k).to_owned())).filter(|(_, v)| !v.is_empty()));
        }
        let req = SourceRequest { source: asked, filter, offset, limit };
        let mut res = resolver.items(&req)?;
        let refresh = res.refresh_sec.min(MAX_REFRESH_SEC);
        if refresh > 0 && (self.waiting == 0 || refresh < self.waiting) {
            self.waiting = refresh;
        }
        if res.items.len() > limit {
            res.items.truncate(limit);
            res.more = true;
        }
        res.more &= most == 0 || offset + res.items.len() < most;
        // An item goes only where there is a page: an address no route opens (a module's that
        // isn't in use, or a mistake) leaves it with no link rather than a dead one.
        if let Some(ui) = self.ctx.ui {
            for it in res.items.iter_mut().filter(|it| it.route.starts_with('/') && ui.route(&it.route).is_none()) {
                it.route.clear();
            }
        }
        Ok((res, req.source))
    }

    /// The style of a section's cards: its own choice, or its source's usual one.
    fn style_for(&self, p: &Props, source: &Props, each: Option<&Each>) -> String {
        if let Some(CardStyleSpec { style, .. }) = card_style(p.text("cardStyle")) {
            return style.clone();
        }
        let Some(spec) = self.source_spec(source.text("type")) else { return "poster".into() };
        if spec.card_style != "poster" {
            return spec.card_style.clone();
        }
        // A source that gives whatever a library holds takes the style of that: an album's cover
        // is square, a game's box upright.
        let kind = match (source.id("library").as_str(), each) {
            ("$each", Some(e)) => &e.kind,
            ("$library", _) => self.ctx.var("libraryKind"),
            _ => "",
        };
        // A module's choice for the kind wins over the built-in one.
        if let Some(own) = self.ctx.ui.and_then(|ui| ui.card_style_for(kind)) {
            return own.into();
        }
        match kind {
            "music" | "audiobooks" | "podcasts" => return "album".into(),
            "books" => return "book".into(),
            "games" => return "game".into(),
            "photos" => return "photo".into(),
            // Their pictures are frames of the video.
            "channels" | "musicvideos" | "videos" | "commercials" => return "landscape".into(),
            _ => {}
        }
        // A look with cards of its own draws films and shows in them.
        let look = self.look().map_or("", |l| &l.pages.card_style);
        let wide = spec.yields.iter().any(|y| matches!(y.as_str(), "movie" | "show" | "episode" | "video" | "recording"));
        if !look.is_empty() && wide { look.into() } else { spec.card_style.clone() }
    }

    /// Whether these cards are wide only because the look draws films and shows so.
    fn widened(&self, style: &str, source: &Props) -> bool {
        let look = self.look().map_or("", |l| &l.pages.card_style);
        look == style
            && self.source_spec(source.text("type")).is_some_and(|spec| spec.card_style == "poster")
            && card_style(style).is_some_and(|c| c.image.first().is_some_and(|kind| kind == "backdrop"))
    }

    /// The size of a section's cards: the profile's choice, or the section's.
    fn card_size(&self, at: &Instance<'_>) -> String {
        let own = self.personal("cardSize").and_then(|p| p.card_size.get(&at.id));
        own.filter(|s| matches!(s.as_str(), "s" | "m" | "l")).cloned().unwrap_or_else(|| at.sec.props.text_or("cardSize", "m").into())
    }

    /// Says how big a section's cards are.
    fn card_props(&self, n: &mut Node, style: &str, size: &str) {
        let Some(m) = self.l.cards.get(style) else { return };
        let width = m.width.get(size).copied().unwrap_or(0);
        let mut card = json!({"width": width, "shape": m.shape});
        if !m.aspect.is_empty() {
            card["height"] = aspect_height(width, &m.aspect).into();
            card["aspect"] = m.aspect.clone().into();
        }
        n.props.insert("cardStyle".into(), style.into());
        n.props.insert("cardSize".into(), size.into());
        n.props.insert("card".into(), card);
        if n.component == "Grid" {
            n.props.insert("columns".into(), self.l.grid_columns(style, size).into());
        }
    }

    /// Fills a row, a grid or a list from its source.
    fn collection(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let limit = self.first_page(at.sec);
        self.collection_page(n, at, 0, limit, true)
    }

    fn collection_page(
        &mut self,
        n: &mut Node,
        at: &Instance<'_>,
        offset: usize,
        limit: usize,
        may_defer: bool,
    ) -> Result<bool, RenderError> {
        let (s, p, each) = (at.sec, &at.sec.props, at.each.as_ref());
        let rows = list_like(&s.component);
        let shelf = s.component == "Shelf";
        let mut style = self.style_for(p, &s.source, each);
        // A profile can see a grid of games as boxed cases, cartridges or spines.
        if s.component == "Grid" && style == "game" {
            style = match self.view(&at.id, &["cases", "carts", "spines"]) {
                Some("cases") => "case",
                Some("carts") => "cart",
                Some("spines") => "spine",
                _ => "game",
            }
            .into();
        }
        let size = self.card_size(at);
        if s.component == "Grid" && self.view(&at.id, &["list"]).is_some() {
            n.props.insert("view".into(), "list".into());
        }
        // The one copy that stands for none has no name to put into its title.
        let nameless = nothing(each) && p.text("title").contains("{each}");
        let title = if nameless { String::new() } else { self.fill(p.text("title"), each, Some(&s.source)) };
        if !title.is_empty() {
            n.props.insert("title".into(), truncate(&title, self.l.text_limits.title).into());
        }
        let subtitle = self.fill(p.text("subtitle"), each, Some(&s.source));
        if !subtitle.is_empty() && !subtitle.contains("{reason}") {
            n.props.insert("subtitle".into(), subtitle.into());
        }
        if !matches!(p.text("headingStyle"), "" | "plain") {
            copy(&mut n.props, p, &["headingStyle"]);
        }
        if !rows {
            self.card_props(n, &style, &size);
            // Two of a phone's libraries and some of the next stand beside each other.
            if style == "tile" && shelf && s.source_type() == "libraries" && self.l.form_factor == "phone" {
                n.props.entry("card").and_modify(|card| {
                    let width = card["width"].as_i64().unwrap_or(0) * 2 / 3;
                    card["width"] = width.into();
                    card["height"] = aspect_height(width, card["aspect"].as_str().unwrap_or("16/9")).into();
                });
            }
            if !p.flag("showTitles", true) {
                n.props.insert("showTitles".into(), false.into());
            }
            if shelf && p.text("layout") == "flow" {
                n.props.insert("layout".into(), "flow".into());
            }
            for k in ["numbered", "focusGrow", "detail"] {
                if p.flag(k, false) && (shelf || k == "numbered") {
                    n.props.insert(k.into(), true.into());
                }
            }
        }
        let stops = p.flag("focusable", false);
        if stops {
            n.props.insert("focusable".into(), true.into());
        }
        let grouped = s.component == "Grid" && p.flag("groups", false);
        if grouped {
            n.props.insert("groups".into(), true.into());
        }
        // Past the device's budget of sections that arrive filled, a row is sent empty with where
        // to ask for it. So is one after many empty ones: a page of empty rows mustn't cost a
        // small server a query for each.
        let eager = self.l.budget.eager_sections;
        if may_defer && !rows && !nothing(each) && (self.eager >= eager || self.asked >= 3 * eager) {
            n.state = "deferred".into();
            drop_count(n);
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, 0, &[])}));
            return Ok(true);
        }
        self.asked += 1;
        let (res, asked) = match or_missing(self.ask(&s.source, each, offset, limit))? {
            Ok(answered) => answered,
            Err(words) => {
                drop_count(n);
                self.failed(n, offset, words);
                return Ok(true);
            }
        };
        if res.items.is_empty() && offset == 0 {
            drop_count(n);
            if p.text("empty") != "message" {
                return Ok(false);
            }
            n.state = "empty".into();
            n.props.insert("emptyText".into(), self.fill(p.text_or("emptyText", self.word("nothingHere")), each, Some(&s.source)).into());
            let hint = self.fill(p.text("emptyHint"), each, Some(&s.source));
            if !hint.is_empty() {
                n.props.insert("emptyHint".into(), hint.into());
            }
            if let Some(a) = p.object("emptyAction").and_then(|a| self.empty_action(a, each)) {
                n.props.insert("emptyAction".into(), a);
            }
            return Ok(true);
        }
        // A playlist of songs is drawn in square covers, unless the page chose a style.
        let auto = matches!(p.text("cardStyle"), "" | "auto");
        if style == "poster" && auto && !rows && !res.items.is_empty() && res.items.iter().all(|i| i.kind == "track") {
            style = "album".into();
            self.card_props(n, &style, &size);
        }
        // A look's wide cards are for titles with wide art: a row or grid where one has none is of posters. What it is
        // drawn in is settled by its first cards, so that the ones asked for later are the same.
        if auto && !rows && self.widened(&style, &s.source) {
            let bare = |items: &[Item]| items.iter().any(|it| first_image(it, &["backdrop"]).is_none());
            let posters =
                if offset == 0 { bare(&res.items) } else { self.ask(&s.source, each, 0, limit).is_ok_and(|(first, _)| bare(&first.items)) };
            if posters {
                style = "poster".into();
                self.card_props(n, &style, &size);
            }
        }
        self.eager += 1;
        let count = if res.total > 0 { res.total } else { res.items.len() };
        if n.props.text("title").contains("{count}") {
            let t = n.props.text("title").replace("{count}", &count.to_string());
            n.props.insert("title".into(), t.trim().into());
        }
        if p.text("subtitle").contains("{reason}") && !res.reason.is_empty() {
            n.props.insert("subtitle".into(), p.text("subtitle").replace("{reason}", &res.reason).trim().into());
        }
        for (i, it) in res.items.iter().enumerate() {
            let place = offset + i + 1;
            let mut c = if rows { self.list_item(&n.id, it) } else { self.card(&n.id, &style, &size, it, &s.source) };
            if s.component == "NumberedRow" {
                let own = !it.number.is_empty() && matches!(p.text("numbers"), "" | "auto");
                c.props.insert("number".into(), if own { it.number.clone() } else { place.to_string() }.into());
            }
            if stops {
                c.props.insert("focusable".into(), true.into());
            }
            if grouped && !it.group.is_empty() {
                c.props.insert("group".into(), truncate(&it.group, self.l.text_limits.title).into());
            }
            if !rows && p.flag("numbered", false) {
                c.props.insert("rank".into(), place.into());
            }
            n.children.push(c);
        }
        if res.total > 0 {
            n.props.insert("total".into(), res.total.into());
            self.totals.insert(at.id.clone(), res.total);
        }
        let spec = self.source_spec(s.source_type());
        if res.more && spec.is_some_and(|s| s.paged) {
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, offset + res.items.len(), &[])}));
        }
        if shelf {
            if let Some(route) = spec.and_then(|spec| see_all(spec, &asked, p.text("seeAll"), res.more)) {
                n.props.insert("seeAll".into(), json!({"route": route, "label": self.word("seeAll")}));
                if self.see_all_card(p) {
                    n.props.insert("seeAllCard".into(), true.into());
                }
            }
            if !p.flag("peek", true) {
                n.props.insert("peek".into(), false.into());
            }
        }
        Ok(true)
    }

    /// Whether See all is a row's last card: the section's choice, else so on a television and in
    /// the looks that ask for it.
    fn see_all_card(&self, p: &Props) -> bool {
        match p.text("seeAllCard") {
            "always" => true,
            "never" => false,
            _ => self.l.form_factor == "tv" || self.look().is_some_and(|l| l.pages.see_all_card),
        }
    }

    /// The button an empty section offers, when its condition holds.
    fn empty_action(&self, m: &Props, each: Option<&Each>) -> Option<Value> {
        let label = self.fill(m.text("label"), each, None);
        if label.is_empty() {
            return None;
        }
        if let Some(when) = m.get("when") {
            let c = <Condition as serde::Deserialize>::deserialize(when).ok()?;
            if !evaluate(&c, self.ctx) {
                return None;
            }
        }
        let mut a = self.link(m)?;
        if a.kind == "navigate" && m.text("as") == "layer" {
            a.present = "layer".into();
        }
        Some(json!({"label": label, "action": a}))
    }

    fn list_item(&mut self, parent: &str, it: &Item) -> Node {
        let lim = self.l.text_limits.clone();
        let mut n = Node { component: "ListItem".into(), id: self.unique_id(&format!("{parent}:{}", safe_id(&it.id))), ..Node::default() };
        let p = &mut n.props;
        *p = object(json!({"title": truncate(&it.title, lim.title), "itemId": it.id, "kind": it.kind}));
        if !it.subtitle.is_empty() {
            p.insert("subtitle".into(), truncate(&it.subtitle, lim.subtitle).into());
        }
        if !it.icon.is_empty() {
            p.insert("icon".into(), it.icon.clone().into());
        }
        let trailing = match it.kind.as_str() {
            _ if !it.trailing.is_empty() => truncate(&it.trailing, lim.subtitle),
            _ if it.count > 0 => it.count.to_string(),
            "track" => format_runtime(it.runtime_sec),
            _ => String::new(),
        };
        if !trailing.is_empty() {
            p.insert("trailing".into(), trailing.into());
        }
        // The picture keeps the item's own shape at the row's height.
        let wide = first_image(it, &["backdrop"]).filter(|_| matches!(it.kind.as_str(), "episode" | "video" | "recording" | "channel"));
        let upright = first_image(it, &["poster"]).filter(|_| matches!(it.kind.as_str(), "movie" | "show" | "season" | "book" | "game"));
        let image = match (wide, upright, first_image(it, &["square", "poster"])) {
            (Some((_, src)), ..) => Some(self.picture(src, 100, "16/9", "backdrop")),
            (_, Some((_, src)), _) => Some(self.picture(src, 38, "2/3", "poster")),
            (_, _, Some((_, src))) => Some(self.picture(src, 56, "1/1", "square")),
            _ => None,
        };
        if let Some(image) = image {
            p.insert("image".into(), image);
        }
        if in_progress(it.progress) {
            p.insert("progress".into(), round3(it.progress));
        }
        if !it.badges.is_empty() {
            p.insert("badges".into(), json!(&it.badges[..it.badges.len().min(2)]));
        }
        if let Some(c) = clean_control(it.control.as_ref()) {
            p.insert("control".into(), json!(c));
        }
        if let Some(look) = &it.guide_look {
            p.insert("guideLook".into(), look.clone().into());
        }
        for (key, does) in [("onHighlight", &it.on_highlight), ("onLeave", &it.on_leave)] {
            if let Some(does) = does.as_ref().filter(|a| sound(a)) {
                p.insert(key.into(), json!(does));
            }
        }
        let actions = clean_actions(&it.actions);
        if !actions.is_empty() {
            p.insert("actions".into(), json!(actions));
        }
        n.action = match it {
            Item { action: Some(a), .. } => Some(a.clone()),
            Item { route, .. } if !route.is_empty() => Some(Action::navigate(route)),
            _ => it.play_action(false),
        }
        .map(Box::new);
        n
    }

    /// Fills a Hero: each title a card with its backdrop, facts, synopsis and buttons.
    fn hero(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p, l) = (at.sec, &at.sec.props, self.l.clone());
        // One that goes on is about one title.
        let goes_on = p.text("style") == "continue";
        let limit = if goes_on { 1 } else { (p.int("maxItems", 5).max(0) as usize).min(l.budget.hero_items) };
        let Ok((res, _)) = or_missing(self.ask(&s.source, at.each.as_ref(), 0, limit))? else { return Ok(false) };
        if res.items.is_empty() {
            return Ok(false);
        }
        self.eager += 1;
        n.props.insert("style".into(), p.text_or("style", "billboard").into());
        let title = self.fill(p.text("title"), at.each.as_ref(), Some(&s.source));
        if !title.is_empty() {
            n.props.insert("title".into(), title.into());
        }
        let advance = p.int("autoAdvanceSec", 8);
        if advance > 0 && !l.reduced_motion && !goes_on {
            n.props.insert("autoAdvanceSec".into(), advance.into());
        }
        n.props.insert("size".into(), json!({"width": l.hero.width, "height": l.hero.height}));
        // The next slide's edge shows where the spotlight is swiped.
        if p.flag("peek", false) && matches!(l.form_factor.as_str(), "phone" | "tablet") {
            n.props.insert("peek".into(), true.into());
        }
        let want = list_or_default("Hero", p, "actions");
        for it in &res.items {
            let mut c = Node { component: "Card".into(), id: self.unique_id(&format!("{}:{}", n.id, safe_id(&it.id))), ..Node::default() };
            c.props = object(
                json!({"style": "hero", "shape": "landscape", "title": truncate(&it.title, l.text_limits.title), "itemId": it.id, "kind": it.kind}),
            );
            // Only a real backdrop: a poster is never stretched into a slide.
            if let Some((_, src)) = first_image(it, &["backdrop"]) {
                c.props.insert("image".into(), self.backdrop(src, l.hero.width.min(l.window_width())));
            }
            if let Some((_, src)) = first_image(it, &["logo"]).filter(|_| p.flag("showLogo", true)) {
                c.props.insert("logo".into(), self.picture(src, l.hero.width / 3, "", "logo"));
            }
            let mut facts = facts(&self.ctx.locale, it, &["year", "runtime", "contentRating", "genres"]);
            if goes_on {
                self.goes_on(&mut c, it);
                // What the source says of it, such as where and when it was played, comes in place of what it is.
                if !it.subtitle.is_empty() {
                    facts = vec![json!({"id": "subtitle", "value": truncate(&it.subtitle, l.text_limits.synopsis)})];
                }
            }
            if !facts.is_empty() {
                c.props.insert("facts".into(), facts.into());
            }
            if p.flag("showSynopsis", true) && !it.overview.is_empty() {
                c.props.insert("synopsis".into(), truncate(&it.overview, l.text_limits.synopsis * 2).into());
            }
            let can = |what: &str| it.can.iter().any(|c| c == what);
            let mut buttons = Vec::new();
            for a in &want {
                match a.as_str() {
                    "play" if it.playable() && can("play") => {
                        let (label, icon) = play_label(&self.ctx.locale, it);
                        buttons.extend(it.play_action(true).map(|a| button("play", label, icon, a)));
                    }
                    "details" if !it.route.is_empty() => {
                        buttons.push(button("details", self.word("moreInfo"), "info", Action::navigate(&it.route)))
                    }
                    "watchLater" if can("watchLater") => buttons.push(watch_later(&self.ctx.locale, it)),
                    _ => {}
                }
            }
            // The source's own buttons come in place of the usual ones.
            if goes_on {
                let own = sound_actions(&it.actions, 3);
                if !own.is_empty() {
                    buttons = own.iter().filter_map(|a| Some(button(&a.id, &a.label, &a.icon, a.action.clone()?))).collect();
                }
            }
            set_buttons(&mut c, buttons);
            if !it.route.is_empty() {
                c.action = Some(Box::new(Action::navigate(&it.route)));
            }
            n.children.push(c);
        }
        Ok(true)
    }

    /// What the slide of a Hero that goes on has besides: the cover and its form, and what was on the screen.
    fn goes_on(&self, c: &mut Node, it: &Item) {
        c.props.remove("image");
        if let Some((kind, src)) = first_image(it, &["poster", "square"]) {
            c.props.insert("image".into(), self.picture(src, self.l.cards["case"].width["l"], "7/10", kind));
        }
        if let Some((kind, src)) = first_image(it, &["screen", "backdrop"]) {
            c.props.insert("screen".into(), self.picture(src, self.l.hero.width / 3, "4/3", kind));
        }
        crate::cards::form(it, |k, v| drop(c.props.insert(k.into(), v)));
        if in_progress(it.progress) {
            c.props.insert("progress".into(), round3(it.progress));
        }
    }

    /// Fills a SeasonList: the show's seasons, and the chosen one's episodes.
    fn seasons(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let (Some(asked), Some(resolver)) = (self.resolved(&s.source, at.each.as_ref()), self.ctx.resolver) else { return Ok(false) };
        let Ok(list) = or_missing(resolver.seasons(&asked.id("show")))? else { return Ok(false) };
        if list.is_empty() {
            return Ok(false);
        }
        let limit = self.first_page(s);
        let Ok((res, _)) = or_missing(self.ask(&s.source, at.each.as_ref(), 0, limit))? else { return Ok(false) };
        self.eager += 1;
        let (own, first) = (asked.id("season"), list[0].season.to_string());
        let selected = first_of(&[&own, &res.selected, &first]).to_owned();
        let seasons = list.iter().map(|se| {
            let num = se.season.to_string();
            let title = if se.title.is_empty() { self.word_with("season", &[("num", &num)]) } else { se.title.clone() };
            let mut m =
                json!({"number": se.season, "title": title, "count": se.count, "url": self.more_url(&n.id, 0, &[("season", &num)])});
            if se.unwatched > 0 {
                m["unwatched"] = se.unwatched.into();
            }
            if num == selected {
                m["selected"] = true.into();
            }
            m
        });
        let seasons: Vec<Value> = seasons.collect();
        let style = self.view(&at.id, &["cards", "list"]).unwrap_or(p.text_or("style", "cards"));
        n.props = object(json!({"seasons": seasons, "style": style, "title": self.word("episodes")}));
        // Sent only when off: an app draws a playlist's pictures unless told not to.
        if !p.flag("playlistPictures", true) {
            n.props.insert("playlistPictures".into(), false.into());
        }
        let m = &self.l.cards["episode"];
        let width = m.width["m"];
        n.props.insert(
            "card".into(),
            json!({"width": width, "height": aspect_height(width, &m.aspect), "aspect": m.aspect, "shape": m.shape}),
        );
        for it in &res.items {
            let mut c = self.card(&n.id, "episode", "m", it, &s.source);
            if !p.flag("showSynopsis", true) {
                c.props.remove("synopsis");
            }
            n.children.push(c);
        }
        if res.more {
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, res.items.len(), &[("season", &selected)])}));
        }
        Ok(true)
    }

    fn tracks(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let Ok((res, _)) = or_missing(self.ask(&s.source, at.each.as_ref(), 0, 500))? else { return Ok(false) };
        if res.items.is_empty() {
            return Ok(false);
        }
        self.eager += 1;
        copy(&mut n.props, p, &["showNumbers", "showArtist", "showDuration"]);
        // A release on more than one disc: each song says its disc, and the list how many there are.
        let discs: BTreeSet<i64> = res.items.iter().map(|i| i.disc.max(1)).collect();
        // The album's artist is the one most of its songs have; a song by someone else says so.
        let mut artists = BTreeMap::<&str, i64>::new();
        res.items.iter().for_each(|i| *artists.entry(&i.artist).or_default() += 1);
        let main = artists.iter().rev().max_by_key(|(_, k)| **k).map_or("", |(a, _)| *a);
        let limit = self.l.text_limits.subtitle;
        for (i, it) in res.items.iter().enumerate() {
            let mut t = self.track(&n.id, it, i);
            if discs.len() > 1 {
                t.props.insert("disc".into(), it.disc.max(1).into());
            }
            if !it.artist.is_empty() && it.artist != main {
                t.props.insert("credit".into(), truncate(&it.artist, limit).into());
            }
            n.children.push(t);
        }
        if discs.len() > 1 {
            n.props.insert("discs".into(), discs.len().into());
        }
        n.props.insert("count".into(), res.items.len().into());
        let total: f64 = res.items.iter().map(|i| i.runtime_sec).sum();
        if total > 0.0 {
            n.props.insert("durationSec".into(), ((total + 0.5) as i64).into());
        }
        Ok(true)
    }

    /// Fills a TimeGrid: its window of time, the times along its top, and one row per item, each
    /// holding the slots of its schedule that are in the window.
    fn time_grid(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let phone = self.ctx.profile.form_factor == "phone";
        let now = self.ctx.now.timestamp().as_second();
        let asked = self.fill(p.text("start"), at.each.as_ref(), Some(&s.source));
        let half = now - now.rem_euclid(1800);
        let given = asked.trim().parse::<i64>().ok().filter(|t| *t > 0);
        let mut span = p.int("span", if phone { 90 } else { 120 }).clamp(30, 360) * 60;
        // A window twice as wide as it is high and more shows more hours, and starts early enough for now to be
        // near its middle.
        let view = &self.ctx.viewport;
        let wide = !phone && view.height >= 600 && view.width * 10 >= view.height * 22;
        if wide {
            span = (span * view.width / 1440 / 1800 * 1800).clamp(span, 360 * 60);
        }
        let from = |span: i64| given.unwrap_or(if wide { half - (span * 2 / 5) / 1800 * 1800 } else { half });
        let mut start = from(span);
        // The source is told the window, so that it sends only what is in it.
        let mut source = s.source.clone();
        source.insert("from".into(), start.into());
        source.insert("to".into(), (start + span).into());
        let rows = match p.int("rowsPerPage", 0) {
            r if r > 0 => r.min(500) as usize,
            _ => 500,
        };
        let Ok((mut res, _)) = or_missing(self.ask(&source, at.each.as_ref(), 0, rows))? else { return Ok(false) };
        if res.items.is_empty() {
            return Ok(false);
        }
        // The person's own hours, which the source sent what is on for.
        if let Some(own) = guide_choice(&Props::new(), &res.options, "span").and_then(|v| v.as_i64()) {
            span = own * 60;
            if from(span) != start {
                start = from(span);
                source.insert("from".into(), start.into());
                source.insert("to".into(), (start + span).into());
                let Ok((again, _)) = or_missing(self.ask(&source, at.each.as_ref(), 0, rows))? else { return Ok(false) };
                res = again;
            }
        }
        let look = guide_look(p, &res.options, self.ctx);
        // Beside a large picture there is room for fewer hours, unless someone chose how many.
        let chosen = guide_choice(&Props::new(), &res.options, "span").is_some() || p.contains_key("span");
        if look.text("name") == "bigpicture" && !(wide || phone || chosen) {
            span = if self.ctx.profile.form_factor == "tv" { 3600 } else { 5400 };
        }
        let end = start + span;
        self.eager += 1;
        copy(&mut n.props, p, &["shift"]);
        n.props.insert("look".into(), look.into());
        let keys = self.keys(p, at.each.as_ref());
        if !keys.is_empty() {
            n.props.insert("keys".into(), keys.into());
        }
        let sets = guide_sets(p, &res.options);
        if !sets.is_empty() {
            n.props.insert("sets".into(), sets.into());
        }
        let pick = |key: &str| guide_choice(p, &res.options, key);
        let mode = pick("preview").and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_else(|| "highlight".into());
        let preview = mode != "off";
        if preview {
            let width = pick("previewWidth").and_then(|v| v.as_i64()).unwrap_or(0);
            let width = match pick("previewSize").as_ref().and_then(Value::as_str) {
                _ if width > 0 => width,
                Some("s") => 220,
                Some("m") => 320,
                Some("l") => 460,
                Some("xl") => 640,
                Some("xxl") => 880,
                _ => 0,
            };
            let mut m = json!({
                "mode": mode,
                "settleMs": pick("settleMs").and_then(|v| v.as_i64()).unwrap_or(600),
                "sound": pick("previewSound").and_then(|v| v.as_bool()).unwrap_or(false),
                "bar": pick("previewBar").unwrap_or_else(|| "over".into()),
            });
            if width > 0 {
                m["width"] = width.into();
            }
            if pick("fullPage").and_then(|v| v.as_bool()).unwrap_or(false) {
                m["corner"] = true.into();
            }
            n.props.insert("preview".into(), m);
        }
        n.props.insert("start".into(), start.into());
        n.props.insert("end".into(), end.into());
        n.props.insert("day".into(), self.day_of(start).into());
        n.props.insert("now".into(), now.into());
        let ticks: Vec<Value> = (0..)
            .map(|i| start - start.rem_euclid(1800) + i * 1800)
            .skip_while(|t| *t < start)
            .take_while(|t| *t < end)
            .map(|t| json!({"at": t, "label": self.time_of_day(t)}))
            .collect();
        n.props.insert("ticks".into(), ticks.into());
        let limit = self.l.text_limits.title;
        for it in &res.items {
            let mut row =
                Node { component: "TimeRow".into(), id: self.unique_id(&format!("{}:{}", n.id, safe_id(&it.id))), ..Node::default() };
            row.props = object(json!({"title": truncate(&it.title, limit), "itemId": it.id}));
            if !it.number.is_empty() {
                row.props.insert("number".into(), it.number.clone().into());
            }
            if let Some((_, src)) = first_image(it, &["logo"]) {
                row.props.insert("logo".into(), self.picture(src, 120, "", "logo"));
            }
            if it.dim {
                row.props.insert("dim".into(), true.into());
            }
            if is_hex(&it.accent) {
                row.props.insert("accent".into(), it.accent.clone().into());
            }
            // What the Play key does while the row is highlighted.
            let play = it.play_action(true).or_else(|| (!it.live.is_empty() && valid_route(&it.live)).then(|| Action::navigate(&it.live)));
            if let Some(a) = play.filter(|a| !it.dim && sound(a)) {
                row.props.insert("play".into(), json!(a));
            }
            if preview {
                row.props.insert("preview".into(), self.row_preview(it, now));
            }
            for pr in it.schedule.iter().filter(|pr| pr.end > start && pr.start < end && pr.end > pr.start) {
                let key = if pr.id.is_empty() { format!("{}", pr.start) } else { safe_id(&pr.id) };
                let id = self.unique_id(&format!("{}:{key}", row.id));
                let gap = pr.kind == "gap";
                let mut slot = Node { component: "TimeSlot".into(), id, ..Node::default() };
                slot.props = object(json!({"title": truncate(&pr.title, limit), "start": pr.start, "end": pr.end}));
                let time = format!("{} to {}", self.time_of_day(pr.start), self.time_of_day(pr.end));
                slot.props.insert("time".into(), time.into());
                if !pr.subtitle.is_empty() {
                    slot.props.insert("subtitle".into(), truncate(&pr.subtitle, self.l.text_limits.subtitle).into());
                }
                if !pr.details.is_empty() {
                    slot.props.insert("details".into(), truncate(&pr.details, self.l.text_limits.subtitle).into());
                }
                if !pr.description.is_empty() {
                    slot.props.insert("description".into(), truncate(&pr.description, self.l.text_limits.synopsis).into());
                }
                if !pr.rating.is_empty() {
                    slot.props.insert("rating".into(), truncate(&pr.rating, 16).into());
                }
                if gap {
                    slot.props.insert("kind".into(), "gap".into());
                }
                let flags: Vec<&String> = pr.flags.iter().filter(|f| SLOT_FLAGS.contains(&f.as_str())).collect();
                if !flags.is_empty() {
                    slot.props.insert("flags".into(), json!(flags));
                }
                if !gap && pr.start <= now && now < pr.end {
                    slot.props.insert("progress".into(), round3((now - pr.start) as f64 / (pr.end - pr.start) as f64));
                }
                if !pr.id.is_empty() {
                    slot.props.insert("itemId".into(), pr.id.clone().into());
                }
                let actions = clean_actions(&pr.actions);
                if !actions.is_empty() {
                    slot.props.insert("actions".into(), json!(actions));
                }
                slot.action = pr.action.clone().filter(sound).map(Box::new);
                row.children.push(slot);
            }
            n.children.push(row);
        }
        n.props.insert("count".into(), n.children.len().into());
        if res.more {
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, res.items.len(), &[])}));
        }
        Ok(true)
    }

    /// What a time grid's preview shows for a channel: what is on now, its picture, and the live
    /// stream to play once the highlight settles. A gap now shows the back-soon slate.
    fn row_preview(&self, it: &Item, now: i64) -> Value {
        let on = it.schedule.iter().find(|pr| pr.start <= now && now < pr.end);
        let gap = on.is_some_and(|pr| pr.kind == "gap");
        let mut m = json!({"title": truncate(on.map_or(&it.title, |pr| &pr.title), self.l.text_limits.title)});
        if let Some(pr) = on.filter(|pr| !pr.subtitle.is_empty()) {
            m["text"] = truncate(&pr.subtitle, self.l.text_limits.subtitle).into();
        }
        if let Some(pr) = on.filter(|pr| pr.kind != "gap") {
            if !pr.description.is_empty() {
                m["description"] = truncate(&pr.description, self.l.text_limits.synopsis).into();
            }
            if !pr.rating.is_empty() {
                m["rating"] = truncate(&pr.rating, 16).into();
            }
        }
        if let Some(pr) = on {
            m["time"] = format!("{} to {}", self.time_of_day(pr.start), self.time_of_day(pr.end)).into();
        }
        if let Some(pr) = it.schedule.iter().filter(|pr| pr.start > now && pr.kind != "gap").min_by_key(|pr| pr.start) {
            let next = format!("{} {}", self.time_of_day(pr.start), pr.title);
            m["next"] = truncate(&next, self.l.text_limits.title).into();
        }
        if let Some((_, src)) = first_image(it, &["backdrop", "still", "poster", "logo"]) {
            m["picture"] = self.picture(src, self.l.canvas.width.clamp(430, 960), "16:9", "backdrop");
        }
        if gap {
            m["slate"] = true.into();
            m["slateText"] = "Back soon".into();
        } else if it.live.starts_with('/') && !it.dim && valid_route(&it.live) {
            m["live"] = it.live.clone().into();
        }
        m
    }

    /// A moment as the person's clock says it: "8:30 PM" where clocks have twelve hours, "20:30"
    /// elsewhere, in the time zone of the page.
    /// The day a moment is on, in the person's time zone: its weekday, day and month.
    fn day_of(&self, at: i64) -> String {
        let Ok(t) = jiff::Timestamp::from_second(at) else { return String::new() };
        t.to_zoned_datetime(self.ctx.now.time_zone().clone()).strftime("%A %-d %B").to_string()
    }

    fn time_of_day(&self, at: i64) -> String {
        let Ok(t) = jiff::Timestamp::from_second(at) else { return String::new() };
        let z = t.to_zoned_datetime(self.ctx.now.time_zone().clone());
        let (h, m) = (z.hour(), z.minute());
        let locale = self.ctx.locale.as_str();
        let twelve = locale.is_empty() || TWELVE_HOURS.iter().any(|l| locale.eq_ignore_ascii_case(l));
        if twelve {
            let hour = if h % 12 == 0 { 12 } else { h % 12 };
            format!("{hour}:{m:02} {}", if h < 12 { "AM" } else { "PM" })
        } else {
            format!("{h:02}:{m:02}")
        }
    }

    fn track(&mut self, parent: &str, it: &Item, i: usize) -> Node {
        let mut n = Node { component: "Track".into(), id: self.unique_id(&format!("{parent}:{}", safe_id(&it.id))), ..Node::default() };
        let number = if it.track == 0 { i as i64 + 1 } else { it.track };
        n.props = object(json!({"title": truncate(&it.title, self.l.text_limits.title), "itemId": it.id, "number": number}));
        if !it.artist.is_empty() {
            n.props.insert("artist".into(), it.artist.clone().into());
        }
        if it.runtime_sec > 0.0 {
            n.props.insert("durationSec".into(), ((it.runtime_sec + 0.5) as i64).into());
        }
        if in_progress(it.progress) {
            n.props.insert("progress".into(), round3(it.progress));
        }
        // What is heard an episode at a time says which were heard; a song doesn't.
        if it.kind != "track" && it.watched {
            n.props.insert("note".into(), "\u{2713}".into());
        }
        if let Some(a) = it.play_action(false) {
            n.action = Some(Box::new(a));
        }
        n
    }

    /// Fills a Banner: written by hand, or from its source's first item.
    fn banner(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p, l) = (at.sec, &at.sec.props, self.l.clone());
        let (mut title, mut text, mut image) = (p.text("title").to_owned(), p.text("text").to_owned(), p.text("image").to_owned());
        copy(&mut n.props, p, &["icon"]);
        n.props.insert("style".into(), p.text_or("style", "promo").into());
        n.action = self.link(p).map(Box::new);
        if !s.source_type().is_empty() {
            let found = or_missing(self.ask(&s.source, at.each.as_ref(), 0, 1))?.ok().and_then(|(res, _)| res.items.into_iter().next());
            let Some(it) = found else { return Ok(false) };
            self.eager += 1;
            let overview = truncate(&it.overview, l.text_limits.synopsis);
            let of_item = |s: &str| replace_each(s, &[("{title}", &it.title), ("{subtitle}", &it.subtitle), ("{overview}", &overview)]);
            title = of_item(first_of(&[&title, "{title}"]));
            text = of_item(&text);
            if let Some((_, src)) = first_image(&it, &["backdrop"]).filter(|_| image.is_empty()) {
                image = src.into(); // never a poster stretched to 16/9
            }
            n.props.insert("itemId".into(), it.id.clone().into());
            ambient(&mut n.props, p, &it.accent);
            if n.action.is_none() {
                let play = p.text("action") == "play" && it.playable() && it.can.iter().any(|c| c == "play");
                n.action =
                    if play { it.play_action(true) } else { (!it.route.is_empty()).then(|| Action::navigate(&it.route)) }.map(Box::new);
            }
        }
        let title = self.fill(&title, at.each.as_ref(), Some(&s.source));
        let text = self.fill(&text, at.each.as_ref(), Some(&s.source));
        if title.is_empty() && text.is_empty() {
            return Ok(false);
        }
        if !title.is_empty() {
            n.props.insert("title".into(), truncate(&title, l.text_limits.title).into());
        }
        if !text.is_empty() {
            n.props.insert("text".into(), text.into());
        }
        if !image.is_empty() {
            n.props.insert("image".into(), self.picture(&image, l.hero.width.min(1280), "16/9", "backdrop"));
        }
        if n.action.is_some() {
            copy(&mut n.props, p, &["buttonLabel"]);
        }
        Ok(true)
    }

    /// Fills a DetailHeader from what the page is about.
    fn header(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (p, l) = (&at.sec.props, self.l.clone());
        let Some(resolver) = self.ctx.resolver else { return Ok(false) };
        let it = resolver.subject().map_err(|_| RenderError::NotFound)?;
        n.props = object(
            json!({"layout": p.text_or("layout", "backdrop"), "title": truncate(&it.title, WHOLE_TITLE), "itemId": it.id, "kind": it.kind}),
        );
        if !it.tagline.is_empty() && p.flag("showTagline", true) {
            n.props.insert("tagline".into(), truncate(&it.tagline, l.text_limits.subtitle).into());
        }
        if !it.overview.is_empty() && p.flag("showOverview", true) {
            n.props.insert("overview".into(), truncate(&it.overview, WHOLE_OVERVIEW).into());
        }
        let want = list_or_default("DetailHeader", p, "facts");
        let facts = facts(&self.ctx.locale, &it, &want.iter().map(String::as_str).collect::<Vec<_>>());
        if !facts.is_empty() {
            n.props.insert("facts".into(), facts.into());
        }
        if in_progress(it.progress) {
            n.props.insert("progress".into(), round3(it.progress));
        }
        let mut images = Props::new();
        if let Some((_, src)) = first_image(&it, &["backdrop"]) {
            images.insert("backdrop".into(), self.backdrop(src, l.window_width()));
        }
        let cover = if matches!(it.kind.as_str(), "album" | "track" | "artist" | "podcast" | "audiobook") { "square" } else { "poster" };
        if let Some((_, src)) = first_image(&it, &[cover, "poster", "square"]) {
            let m = &l.cards[cover];
            images.insert("poster".into(), self.picture(src, m.width["l"], &m.aspect, cover));
        }
        if let Some((_, src)) = first_image(&it, &["logo"]) {
            images.insert("logo".into(), self.picture(src, l.hero.width / 3, "", "logo"));
        }
        if !images.is_empty() {
            n.props.insert("images".into(), images.into());
        }
        ambient(&mut n.props, p, &it.accent);
        let queues = catalogue::command(PLAY_ALL).is_some_and(|c| !c.pending);
        let mut want = list_or_default("DetailHeader", p, "actions");
        // A television has nothing to share with, and keeps nothing for later.
        if self.l.form_factor == "tv" {
            want.retain(|a| a != "share" && a != "download");
        }
        let mut buttons = header_buttons(&self.ctx.locale, &it, &want, queues);
        // A module's button may be for some kinds of title only.
        let fits = |a: &&crate::ItemAction| a.kinds.is_empty() || a.kinds.iter().any(|k| *k == it.kind || it.kinds.contains(k));
        let own: Vec<_> = it.actions.iter().filter(fits).cloned().collect();
        buttons.extend(sound_actions(&own, MODULE_BUTTONS).iter().map(|a| json!(a)));
        // The first few buttons stand on their own; the rest go in a More menu.
        let menu = p.int("menuAfter", 0);
        if menu > 0 && (menu as usize) < buttons.len() {
            n.props.insert("menuAfter".into(), menu.into());
        }
        set_buttons(n, buttons);
        Ok(true)
    }

    /// Fills Tabs: every tab's label, and the chosen tab's content.
    fn tabs(&mut self, n: &mut Node, at: &Instance<'_>, depth: usize) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        let tabs = self.expand(&at.sec.children, false)?;
        let Some(first) = tabs.first() else { return Ok(false) };
        let own = self.personal("defaultTab").and_then(|x| x.default_tab.get(&at.id)).map_or("", String::as_str);
        let wanted = [self.ctx.param("tab"), own, p.text("default")];
        // A tab inside another opens the one that holds it too.
        let of = |w: &str| tabs.iter().find(|t| t.id == w).or_else(|| tabs.iter().find(|t| holds_tab(&t.sec.children, w)));
        let mut chosen = wanted.into_iter().find_map(of).unwrap_or(first);
        // A page asked for with a filter or an order shows what follows it, unless it names a tab.
        if of(self.ctx.param("tab")).is_none()
            && FILTERS.iter().any(|f| !self.ctx.param(f).is_empty())
            && !follows_filters(&chosen.sec.children)
        {
            chosen = tabs.iter().find(|t| follows_filters(&t.sec.children)).unwrap_or(chosen);
        }
        // Where only one of several tabs is for this person there is nothing to choose: what is in it
        // stands on the page.
        if tabs.len() == 1 && at.sec.children.len() > 1 && n.component == "Tabs" {
            let only = Instance { sec: first.sec, id: first.id.clone(), each: at.each.clone() };
            n.component = "Stack".into();
            n.props = object(json!({"gap": "l"}));
            return self.children(n, &only, depth + 1);
        }
        let selected = chosen.id.clone();
        n.props = object(json!({"style": p.text_or("style", "tabs"), "selected": selected}));
        for mut t in tabs.into_iter().filter(|t| t.sec.component == "Tab") {
            let mut tab = Node { component: "Tab".into(), id: self.unique_id(&t.id), ..Node::default() };
            tab.props.insert("label".into(), self.fill(t.sec.props.text("label"), at.each.as_ref(), None).into());
            copy(&mut tab.props, &t.sec.props, &["icon"]);
            tab.action = Some(Box::new(Action::command("selectTab", "").with("tab", t.id.clone())));
            if t.id == selected {
                tab.props.insert("selected".into(), true.into());
                t.each.clone_from(&at.each);
                self.children(&mut tab, &t, depth + 1)?;
            }
            n.children.push(tab);
        }
        Ok(!n.children.is_empty())
    }

    /// Fills a FilterBar: each filter's choices, and what is chosen now.
    fn filter_bar(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        n.props.insert("target".into(), p.text("target").into());
        let want = list_or_default("FilterBar", p, "fields");
        let mut fields = Vec::new();
        if let Some(resolver) = self.ctx.resolver.filter(|_| !want.is_empty()) {
            let facets = or_missing(resolver.facets(self.ctx.var("library"), &want))?.unwrap_or_default();
            for f in facets.into_iter().filter(|f| !f.options.is_empty()) {
                let mut m = json!({"id": f.id, "label": f.label, "options": f.options});
                if !self.ctx.param(&f.id).is_empty() {
                    m["value"] = self.ctx.param(&f.id).into();
                }
                fields.push(m);
            }
        }
        let sorts = self.sort_options(p);
        let shown = !fields.is_empty() || sorts.len() > 1;
        if !fields.is_empty() {
            n.props.insert("fields".into(), fields.into());
        }
        if let Some(usual) = sorts.first() {
            let now = sorts.iter().find(|o| o["value"] == self.ctx.param("sort")).unwrap_or(usual);
            // Turned around by the page's parameter, else as the order starts.
            let desc = match self.ctx.param("desc") {
                "1" => true,
                "0" => false,
                _ => now["descFirst"] == true,
            };
            let mut m = json!({"value": now["value"], "options": sorts});
            if desc {
                m["desc"] = true.into();
            }
            n.props.insert("sort".into(), m);
        }
        if p.flag("showCount", true) {
            n.props.insert("showCount".into(), true.into());
        }
        Ok(shown)
    }

    /// A FilterBar's orders: the server's it names, then the page's own (a module's fields).
    fn sort_options(&self, p: &Props) -> Vec<Value> {
        let all = component("FilterBar").and_then(|c| c.prop("sorts")).map_or(&[][..], |p| &p.options);
        let server = list_or_default("FilterBar", p, "sorts");
        let mut out: Vec<Value> = server
            .iter()
            .filter_map(|s| all.iter().find(|o| o.value == *s))
            .map(|o| {
                let mut m = json!({"value": o.value, "label": o.label});
                if matches!(o.value.as_str(), "added" | "released" | "rating" | "year" | "quality") {
                    m["descFirst"] = true.into();
                }
                m
            })
            .collect();
        for o in p.array("ownSorts").iter().filter_map(Value::as_object) {
            let (value, label) = (o.text("value"), o.text("label"));
            if sort_value(value) && !label.is_empty() && !out.iter().any(|x| x["value"] == value) {
                let mut m = json!({"value": value, "label": self.fill(label, None, None)});
                if o.flag("descFirst", false) {
                    m["descFirst"] = true.into();
                }
                out.push(m);
            }
        }
        out
    }

    /// Gives each FilterBar the count of what its grid found.
    fn finish_filters(&self, n: &mut Node) {
        if n.component == "FilterBar" {
            let wanted = n.props.remove("showCount").is_some();
            if let Some(total) = self.totals.get(n.props.text("target")).filter(|_| wanted) {
                n.props.insert("count".into(), (*total).into());
                n.props.insert("countText".into(), titles_text(*total).into());
            }
        }
        n.children.iter_mut().for_each(|c| self.finish_filters(c));
    }

    /// Draws a Dock's own children. Its generated controls come once the page's filter bars are
    /// made (`finish_docks`).
    fn dock(&mut self, n: &mut Node, at: &Instance<'_>, depth: usize) -> Result<(), RenderError> {
        let p = &at.sec.props;
        let title = self.fill(p.text("title"), at.each.as_ref(), None);
        n.props = object(json!({"title": first_of(&[&title, self.word("options")]), "placement": self.l.dock.placement}));
        copy(&mut n.props, p, &["target", "controls"]);
        n.props.insert("legend".into(), p.flag("legend", true).into());
        self.children(n, at, depth)?;
        Ok(())
    }

    /// Makes each Dock's controls from the filter bar that drives its target, adds its key legend,
    /// and takes away one with nothing in it.
    fn finish_docks(&mut self, root: &mut Node) {
        fn filter_bar(n: &Node) -> Option<&Node> {
            if n.component == "FilterBar" { Some(n) } else { n.children.iter().find_map(filter_bar) }
        }
        let bar = filter_bar(root).map(|b| b.props.clone()).unwrap_or_default();
        self.walk_docks(root, &bar);
    }

    fn walk_docks(&mut self, n: &mut Node, bar: &Props) {
        for mut c in std::mem::take(&mut n.children) {
            if c.component != "Dock" {
                self.walk_docks(&mut c, bar);
            } else if !self.fill_dock(&mut c, bar) {
                self.ids.remove(&c.id);
                continue;
            }
            n.children.push(c);
        }
    }

    /// Whether the Dock has anything to show.
    fn fill_dock(&mut self, d: &mut Node, bar: &Props) -> bool {
        let target = d.props.text("target").to_owned();
        let controls = d.props.texts("controls").unwrap_or_default();
        let legend = d.props.flag("legend", false);
        d.props.remove("controls");
        d.props.remove("legend");
        let mut made = Vec::new();
        if !target.is_empty() && bar.text("target") == target {
            let (sort, fields) = (bar.object("sort"), bar.array("fields"));
            for key in &controls {
                let (label, icon) = match (key.as_str(), sort) {
                    ("sort", Some(s)) => (self.word_with("sortBy", &[("value", &option_label(s, s.text("value")))]), "sort"),
                    ("filter", _) if !fields.is_empty() => {
                        let chosen = fields.iter().filter_map(Value::as_object).filter(|f| !f.text("value").is_empty()).count();
                        (
                            if chosen > 0 {
                                self.word_with("filterCount", &[("count", &chosen.to_string())])
                            } else {
                                self.word("filter").into()
                            },
                            "filter",
                        )
                    }
                    ("view", _) if self.may("view") => (self.word("view").into(), "grid"),
                    ("jump", Some(s)) if s.text("value") == "title" => (self.word("jumpToLetter").into(), "list"),
                    _ => continue,
                };
                made.push(Node {
                    component: "Button".into(),
                    id: self.unique_id(&format!("{}:{key}", d.id)),
                    props: object(json!({"label": label, "icon": icon, "variant": "secondary"})),
                    action: Some(Box::new(Action::command("control.open", "").with("control", key.clone()).with("target", target.clone()))),
                    ..Node::default()
                });
            }
        }
        // Written buttons keep their place after the generated controls.
        made.append(&mut d.children);
        d.children = made;
        let shown = !d.children.is_empty();
        // A phone's dock is a sheet: there are no keys to show.
        if legend && shown && self.l.dock.placement == "bottom" && !d.children.iter().any(|c| c.component == "KeyLegend") {
            let id = format!("{}:keys", d.id);
            d.children.push(self.legend(&id));
        }
        shown
    }

    fn legend(&mut self, id: &str) -> Node {
        let mut n = Node { component: "KeyLegend".into(), id: self.unique_id(id), ..Node::default() };
        key_legend(&self.ctx.locale, &mut n, &Props::new());
        n
    }

    /// Gives every page on a television or a headset a Dock with the key legend: the keys are what
    /// a person with a remote looks for. A page that has a Dock keeps its own.
    fn ensure_legend(&mut self, root: &mut Node) {
        fn has_dock(n: &Node) -> bool {
            n.component == "Dock" || n.children.iter().any(has_dock)
        }
        if !matches!(self.l.form_factor.as_str(), "tv" | "headset") || has_dock(root) {
            return;
        }
        let id = self.unique_id("dock");
        let legend = self.legend(&format!("{id}:keys"));
        let props = object(json!({"title": self.word("options"), "placement": self.l.dock.placement}));
        root.children.push(Node { component: "Dock".into(), id, props, children: vec![legend], ..Node::default() });
    }

    /// Finds the section a node of the document came from.
    fn find<'p>(&mut self, sections: &'p [Section], node: &str) -> Option<Instance<'p>> {
        let ctx = self.ctx;
        for s in sections.iter().filter(|s| s.when.as_ref().is_none_or(|c| evaluate(c, ctx))) {
            match &s.repeat {
                None if s.id == node => return Some(Instance { sec: s, id: node.into(), each: None }),
                Some(_) if s.id == node && s.props.text("empty") == "message" => {
                    return Some(Instance { sec: s, id: node.into(), each: Some(Each::default()) });
                }
                Some(rep) if node.starts_with(&format!("{}-", s.id)) => {
                    let most = self.l.budget.repeats;
                    let each = if rep.over == "items" {
                        self.each_item(rep, if rep.limit > 0 { most.min(rep.limit as usize) } else { most }).ok()
                    } else {
                        self.ctx.resolver.and_then(|r| r.each(&rep.over, &rep.kinds, most).ok())
                    }
                    .unwrap_or_default();
                    if let Some(e) = each.into_iter().find(|e| copy_id(&s.id, e) == node) {
                        return Some(Instance { sec: s, id: node.into(), each: Some(e) });
                    }
                }
                _ => {}
            }
            if let Some(found) = self.find(&s.children, node) {
                return Some(found);
            }
        }
        None
    }

    /// Makes a node say that its section couldn't be loaded, whatever it would have been, with a button
    /// that asks for the page again: there is no one list to ask for the rest of.
    fn broke(&self, n: &mut Node, at: &Instance<'_>, words: Option<String>) {
        n.component = "Shelf".into();
        self.failed(n, 0, words);
        n.props.remove("more");
        let again = json!({"label": self.word("tryAgain"), "action": Action::command("refresh", "")});
        n.props.insert("emptyAction".into(), again);
        let title = at.sec.props.text("title");
        if !title.contains("{each}") {
            let title = self.fill(title, at.each.as_ref(), Some(&at.sec.source));
            if !title.is_empty() {
                n.props.insert("title".into(), truncate(&title, self.l.text_limits.title).into());
            }
        }
    }

    /// Marks a section whose source failed: where to try again from `offset`, and why when that is for people to read.
    fn failed(&self, n: &mut Node, offset: usize, words: Option<String>) {
        n.state = "error".into();
        n.props.insert("more".into(), json!({"url": self.more_url(&n.id, offset, &[])}));
        if let Some(words) = words {
            // At most what emptyText holds.
            n.props.insert("emptyText".into(), words.chars().take(200).collect::<String>().into());
        }
    }

    /// Fills Credits: the cast and guests, then each department, a few of each unless `all`.
    fn credits(&mut self, n: &mut Node, at: &Instance<'_>, all: bool) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let res = match or_missing(self.ask(&s.source, at.each.as_ref(), 0, 500))? {
            Ok((res, _)) => res,
            Err(_) => {
                self.failed(n, 0, None);
                return Ok(true);
            }
        };
        let departments = list_or_default("Credits", p, "departments");
        let mut order = Vec::new();
        for part in list_or_default("Credits", p, "parts") {
            match part.as_str() {
                "cast" | "guests" => order.push(part),
                "crew" => order.extend(departments.iter().cloned()),
                _ => {}
            }
        }
        let limit_of = |key: &str, usual: i64, none: usize| match p.int(key, usual) {
            n if n > 0 => n as usize,
            _ => none,
        };
        let (cast, crew) = (limit_of("castLimit", 20, self.l.budget.shelf_items), limit_of("crewLimit", 6, 6));
        let size = self.card_size(at);
        let (mut groups, mut total, mut truncated) = (Vec::new(), 0, false);
        for g in &order {
            let people: Vec<&Item> = res.items.iter().filter(|i| i.group == *g).collect();
            if people.is_empty() {
                continue;
            }
            let role = if matches!(g.as_str(), "cast" | "guests") { g } else { "crew" };
            let shown = if all { people.len() } else { people.len().min(if role == "crew" { crew } else { cast }) };
            truncated |= shown < people.len();
            total += people.len();
            let label = catalogue().lists.credit_groups.iter().find(|o| o.value == *g).map_or(g, |o| &o.label);
            groups.push(json!({"id": g, "label": label, "role": role, "total": people.len(), "shown": shown}));
            for it in &people[..shown] {
                let mut c = self.card(&n.id, "person", &size, it, &s.source);
                c.props.insert("group".into(), g.clone().into());
                n.children.push(c);
            }
        }
        if groups.is_empty() {
            let message = p.text("empty") == "message";
            n.state = if message { "empty".into() } else { String::new() };
            return Ok(message);
        }
        self.eager += 1;
        let title = self.fill(p.text_or("title", self.word("castAndCrew")), at.each.as_ref(), Some(&s.source));
        if !title.is_empty() {
            n.props.insert("title".into(), truncate(&title, self.l.text_limits.title).into());
        }
        self.card_props(n, "person", &size);
        n.props.insert("groups".into(), groups.into());
        n.props.insert("total".into(), total.into());
        self.totals.insert(at.id.clone(), total);
        if truncated {
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, 0, &[]), "label": self.word("showAll")}));
        }
        Ok(true)
    }

    /// Fills a Widget: its place in the grid, its heading, and the cards of its kind's source.
    fn widget(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        let kind = p.text_or("kind", "continue");
        let (title, source, style) = match kind {
            "continue" => (self.word("continueWatching"), json!({"type": "continueWatching", "media": "watch"}), "progress"),
            "stats" => (self.word("mostWatched"), json!({"type": "statistics", "stat": "titles", "period": "month"}), "poster"),
            "serverStatus" => (self.word("server"), json!({"type": "serverStatus"}), "tile"),
            "clock" => (self.word("clock"), Value::Null, ""),
            _ => return Ok(false),
        };
        let own = self.fill(p.text("title"), at.each.as_ref(), None);
        let (w, h) = (p.int("w", 1).max(1), p.int("h", 1).max(1));
        n.props = object(json!({"kind": kind, "x": p.int("x", 0), "y": p.int("y", 0), "w": w, "h": h, "title": first_of(&[&own, title])}));
        if kind == "clock" {
            return Ok(true);
        }
        let source = if s.source_type().is_empty() { object(source) } else { s.source.clone() };
        let limit = self.l.budget.shelf_items.min(4 + 2 * w as usize);
        let Ok((res, _)) = or_missing(self.ask(&source, at.each.as_ref(), 0, limit))? else { return Ok(false) };
        if res.items.is_empty() {
            return Ok(false);
        }
        self.eager += 1;
        n.props.insert("cardStyle".into(), style.into());
        for it in &res.items {
            let c = if kind == "serverStatus" { self.list_item(&n.id, it) } else { self.card(&n.id, style, "m", it, &source) };
            n.children.push(c);
        }
        Ok(true)
    }

    /// What the page puts into the app's frame, its placeholders filled in.
    fn regions(&self, r: &PageRegions) -> Option<PageRegions> {
        let mut out = r.clone();
        out.status_bar.iter_mut().for_each(|i| i.text = self.fill(&i.text, None, None));
        out.system_dock.iter_mut().filter(|d| d.present != "layer").for_each(|d| d.present.clear());
        (out != PageRegions::default()).then_some(out)
    }
}

/// The route a row's "See all" opens.
fn see_all(spec: &SourceSpec, source: &Props, policy: &str, more: bool) -> Option<String> {
    if spec.see_all.is_empty() || policy == "never" || (policy != "always" && !more) {
        return None;
    }
    let (mut out, mut rest) = (String::new(), spec.see_all.as_str());
    while let Some((before, after)) = rest.split_once('{') {
        let (name, tail) = after.split_once('}')?;
        let value = source.id(name);
        if value.is_empty() {
            return None;
        }
        out += before;
        out += &if before.ends_with('=') { query_escape(&value) } else { value };
        rest = tail;
    }
    Some(out + rest)
}

fn greeting(loc: &str, t: &ZonedDateTime) -> &'static str {
    words::word(
        loc,
        match t.hour() {
            5..12 => "goodMorning",
            12..18 => "goodAfternoon",
            _ => "goodEvening",
        },
    )
}

fn button(id: &str, label: &str, icon: &str, action: Action) -> Value {
    json!({"id": id, "label": label, "icon": icon, "action": action})
}

/// Puts buttons on a node, the first one the primary one.
fn set_buttons(n: &mut Node, mut buttons: Vec<Value>) {
    if let Some(first) = buttons.first_mut() {
        first["primary"] = true.into();
        n.props.insert("actions".into(), buttons.into());
    }
}

/// Adds a title to Watch later, or says it is there and takes it off.
fn watch_later(loc: &str, it: &Item) -> Value {
    let (label, icon, op) =
        if it.in_watch_later { ("inWatchLater", "check", "watchLater.remove") } else { ("watchLater", "clock", "watchLater.add") };
    let mut b = button("watchLater", words::word(loc, label), icon, Action::command(op, &it.id));
    b["pressed"] = it.in_watch_later.into();
    b
}

/// What the main button says: a book is read, anything else is played.
fn play_label(loc: &str, it: &Item) -> (&'static str, &'static str) {
    let (id, icon) = match (it.kind == "book", it.resume_sec > 0.0) {
        (true, true) => ("continueReading", "book"),
        (true, false) if it.watched => ("readAgain", "book"),
        (true, false) => ("read", "book"),
        (false, true) => ("resume", "play"),
        (false, false) => ("play", "play"),
    };
    (words::word(loc, id), icon)
}

/// How many buttons modules can add to a title's page.
const MODULE_BUTTONS: usize = 12;

/// What an address of more items names itself; anything else is in its `query`.
const MORE_NAMES: [&str; 12] =
    ["cursor", "season", "item", "show", "library", "collection", "person", "album", "artist", "name", "of", "q"];

/// The query of an address of more items: what the page is about by name, and the rest of its address (the filters and
/// the order) as one.
fn more_query(all: BTreeMap<String, String>) -> String {
    let pairs = |q: &BTreeMap<String, String>| {
        q.iter().map(|(k, v)| format!("{}={}", query_escape(k), query_escape(v))).collect::<Vec<_>>().join("&")
    };
    let (mut named, rest): (BTreeMap<_, _>, BTreeMap<_, _>) = all.into_iter().partition(|(k, _)| MORE_NAMES.contains(&k.as_str()));
    if !rest.is_empty() {
        named.insert("query".into(), pairs(&rest));
    }
    pairs(&named)
}

/// A header's wash, when its page asks for one: that it has one, and the item's own colour for it.
fn ambient(to: &mut Props, p: &Props, accent: &str) {
    if p.flag("ambient", false) {
        to.insert("ambient".into(), true.into());
        if is_hex(accent) {
            to.insert("accent".into(), accent.into());
        }
    }
}

/// The command that puts all of an album, an artist's songs, a list or a music library in the queue.
const PLAY_ALL: &str = "queue.play";

/// What `queue.play` is sent for what a page is about: a list's `collection-<n>`, an album's or an
/// artist's own number. A bare number for a list would play the title of that number.
fn all_of(it: &Item) -> Option<String> {
    match it.kind.as_str() {
        "collection" | "playlist" if it.id.starts_with("collection-") => Some(it.id.clone()),
        "collection" | "playlist" if !it.id.is_empty() => Some(format!("collection-{}", it.id)),
        "album" | "artist" if !it.id.is_empty() => Some(it.id.clone()),
        _ => None,
    }
}

/// The buttons a DetailHeader offers: those asked for that the item can do, in that order. When the
/// server `queues` all of something, that is what playing an album, an artist or a list does.
fn header_buttons(loc: &str, it: &Item, want: &[String], queues: bool) -> Vec<Value> {
    let play = first_of(&[&it.next_id, &it.play_id]);
    let all = all_of(it).filter(|_| queues).map(|id| Action::command(PLAY_ALL, id));
    let can = |what: &str| it.can.iter().any(|c| c == what);
    let native =
        |id: &str, label: &str, icon: &str| Some(button(id, words::word(loc, label), icon, Action::native(id).with("item", it.id.clone())));
    let one = |a: &String| -> Option<Value> {
        let a = a.as_str();
        // Shuffle and Add to queue are kinds of playing; Go to artist needs only an artist.
        if !can(a) && a != "artist" && !(matches!(a, "restart" | "shuffle" | "queue") && can("play")) {
            return None;
        }
        match (a, &all) {
            // What was begun goes on from where it was left.
            ("play", Some(all)) if it.resume_sec <= 0.0 => {
                let (label, icon) = play_label(loc, it);
                return Some(button(a, label, icon, all.clone()));
            }
            ("shuffle", Some(all)) => return Some(button(a, words::word(loc, "shuffle"), "shuffle", all.clone().with("shuffle", true))),
            _ => {}
        }
        match a {
            "play" | "restart" | "shuffle" | "queue" if play.is_empty() => None,
            "play" => {
                let (label, icon) = play_label(loc, it);
                Some(button(a, label, icon, Action::play(play).with("resume", true)))
            }
            "restart" if it.resume_sec <= 0.0 => None,
            "restart" => {
                let label = words::word(loc, if it.kind == "book" { "readFromStart" } else { "playFromStart" });
                Some(button(a, label, "play", Action::play(play).with("resume", false)))
            }
            "shuffle" => {
                Some(button(a, words::word(loc, "shuffle"), "shuffle", Action::play(play).with("resume", false).with("shuffle", true)))
            }
            "queue" => Some(button(a, words::word(loc, "addToQueue"), "plus", Action::command("queue.add", play))),
            "artist" if it.artist_route.is_empty() => None,
            "artist" => Some(button(a, words::word(loc, "goToArtist"), "artist", Action::navigate(&it.artist_route))),
            "watchLater" => Some(watch_later(loc, it)),
            "watched" if it.watched => {
                Some(button(a, words::word(loc, "markUnwatched"), "check", Action::command("watched.clear", &it.id)))
            }
            "watched" => Some(button(a, words::word(loc, "markWatched"), "check", Action::command("watched.set", &it.id))),
            "download" => native(a, "download", "download"),
            "share" => native(a, "share", "share"),
            "playOn" => native(a, "playOn", "devices"),
            "watchParty" => native(a, "watchParty", "users"),
            _ => None,
        }
    };
    want.iter().filter_map(one).collect()
}

/// Which episode it is: "S1 E3", and in words for one of the specials, which are season 0.
pub(crate) fn numbered(loc: &str, it: &Item) -> String {
    if it.season > 0 {
        return format!("S{} E{}", it.season, it.episode);
    }
    words::fill(loc, "special", &[("num", &it.episode.to_string())])
}

/// The line of facts about an item, leaving out what it doesn't have.
pub(crate) fn facts(loc: &str, it: &Item, want: &[&str]) -> Vec<Value> {
    let prefixed = |id: &str, v: &str| if v.is_empty() { String::new() } else { words::fill(loc, id, &[("value", v)]) };
    let value = |f: &str| match f {
        "year" if it.year > 0 => it.year.to_string(),
        "runtime" => format_runtime(it.runtime_sec),
        "contentRating" => it.content_rating.clone(),
        "rating" if it.rating > 0.0 => format!("{:.1}", (it.rating * 10.0 + 0.5).floor() / 10.0),
        "genres" => top_genres(it),
        "studio" => it.studio.clone(),
        "artist" => it.artist.clone(),
        "count" => count_text(it),
        "season" if it.season > 0 || it.episode > 0 => numbered(loc, it),
        "knownFor" => it.known_for.clone(),
        "born" => prefixed("born", &it.born),
        "died" => prefixed("died", &it.died),
        _ => String::new(),
    };
    want.iter().map(|f| (f, value(f))).filter(|(_, v)| !v.is_empty()).map(|(f, v)| json!({"id": f, "value": v})).collect()
}

fn key_legend(loc: &str, n: &mut Node, p: &Props) -> bool {
    let hints = [
        ("select", "keySelect"),
        ("back", "keyBack"),
        ("options", "options"),
        ("search", "search"),
        ("tabs", "keyTabs"),
        ("page", "keyPage"),
        ("play", "play"),
        ("day", "keyDay"),
        ("top", "keyTop"),
        ("dock", "keyDock"),
        ("help", "keyHelp"),
    ];
    let want = list_or_default("KeyLegend", p, "actions");
    let entries: Vec<_> = want
        .iter()
        .filter_map(|a| hints.iter().find(|h| h.0 == a))
        .map(|(a, id)| json!({"action": a, "label": words::word(loc, id)}))
        .collect();
    let shown = !entries.is_empty();
    n.props.insert("entries".into(), entries.into());
    shown
}

/// The label of one choice among `options`, or the value itself.
pub(crate) fn option_label(m: &Props, value: &str) -> String {
    let found = m.array("options").iter().filter_map(Value::as_object).find(|o| o.text("value") == value);
    found.map_or(value, |o| o.text("label")).into()
}

/// Takes "{count}" out of a title that has no count to show: "Movies ({count})" is "Movies".
fn drop_count(n: &mut Node) {
    let title = n.props.text("title");
    if title.contains("{count}") {
        let title = title.replace(" ({count})", "").replace("{count}", "");
        n.props.insert("title".into(), title.trim().into());
    }
}

/// Replaces each name once over, so a value that looks like a name stays as it is.
fn replace_each(s: &str, pairs: &[(&str, &str)]) -> String {
    let (mut out, mut rest) = (String::new(), s);
    'next: while !rest.is_empty() {
        for (name, value) in pairs {
            if let Some(tail) = rest.strip_prefix(name) {
                out += value;
                rest = tail;
                continue 'next;
            }
        }
        let c = rest.chars().next().expect("it isn't empty");
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The characters of `s` an ID may have.
/// Whether a page's own order can be sent as sort: a short name of letters and digits.
pub(crate) fn sort_value(s: &str) -> bool {
    (1..=32).contains(&s.len()) && s.starts_with(|c: char| c.is_ascii_lowercase()) && s.chars().all(|c| c.is_ascii_alphanumeric())
}

pub(crate) fn safe_id(s: &str) -> String {
    let out: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')).take(48).collect();
    if out.is_empty() { "x".into() } else { out }
}

fn clip_id(s: &str) -> String {
    s.chars().take(limits::NODE_ID).collect()
}

/// Whether this is the copy that stands for there being nothing to repeat a section over.
fn nothing(each: Option<&Each>) -> bool {
    each.is_some_and(|e| e.key.is_empty())
}

fn copy_id(section: &str, e: &Each) -> String {
    clip_id(&format!("{section}-{}", safe_id(first_of(&[&e.id, &e.key]))))
}

fn escape(s: &str, keep: &str, space: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b' ' if !space.is_empty() => out += space,
            _ if b.is_ascii_alphanumeric() || keep.as_bytes().contains(&b) => out.push(b.into()),
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

pub(crate) fn query_escape(s: &str) -> String {
    escape(s, "-_.~", "+")
}

fn path_escape(s: &str) -> String {
    escape(s, "-_.~$&+=:@", "")
}

/// Joins a page's Docks into its first: a page has one dock, whose buttons come in the order the
/// Docks came, with one key legend, at the end.
fn join_docks(root: &mut Node) {
    let mut at = root.children.iter().enumerate().filter(|(_, n)| n.component == "Dock").map(|(i, _)| i);
    let Some(first) = at.next() else { return };
    let rest: Vec<usize> = at.collect();
    if rest.is_empty() {
        return;
    }
    let mut moved = Vec::new();
    for i in rest.into_iter().rev() {
        let d = root.children.remove(i);
        moved.splice(0..0, d.children);
    }
    let dock = &mut root.children[first];
    dock.children.extend(moved);
    let mut legend = None;
    dock.children.retain_mut(|c| {
        if c.component != "KeyLegend" {
            return true;
        }
        if legend.is_none() {
            legend = Some(std::mem::take(c));
        }
        false
    });
    dock.children.extend(legend);
}

/// How much of a page a television offers: what the page says of itself, else what the television
/// table says of its address.
fn tv_level_of_page(page: &Page, route: &str) -> (crate::TvLevel, String) {
    use crate::TvLevel;
    let screen = crate::tv_screen_for(route);
    let title = screen.map_or_else(String::new, |s| s.title.clone());
    let level = match page.tv.as_str() {
        "full" => TvLevel::Full,
        "view" => TvLevel::View,
        "desktopOnly" => TvLevel::DesktopOnly,
        _ => screen.map_or(TvLevel::Full, |s| s.level),
    };
    (level, title)
}

/// Whether a node's action changes something: any command but the one that opens a control.
fn changes(n: &Node) -> bool {
    n.action.as_ref().is_some_and(|a| a.kind == "command" && a.op != "control.open")
}

/// Makes a node and what is in it read-only: controls shown and not changeable, and what would
/// change something left out.
fn read_only(n: &mut Node) {
    n.children.retain(|c| !(matches!(c.component.as_str(), "Button" | "ListItem") && changes(c)));
    if let Some(Value::Object(control)) = n.props.get_mut("control") {
        control.insert("disabled".into(), true.into());
    }
    match n.component.as_str() {
        "Form" => {
            n.action = None;
            n.props.remove("submitLabel");
            n.props.remove("cancelLabel");
            n.props.remove("sendAsIs");
        }
        // A remote still walks the rows, to read them and to move down the page.
        "ListItem" if n.action.is_none() => _ = n.props.insert("focusable".into(), true.into()),
        "Notice" => {
            n.props.remove("dismiss");
            if changes(n) {
                n.action = None;
                n.props.remove("buttonLabel");
            }
        }
        _ => {}
    }
    n.children.iter_mut().for_each(read_only);
}

/// What a television offers of this page: all of it, all of it to look at, or one card that says
/// to use a computer. Anything but a television has all of it.
fn apply_tv_level(root: &mut Node, page: &Page, route: &str, form_factor: &str) {
    use crate::TvLevel;
    if form_factor != "tv" {
        return;
    }
    let (level, title) = tv_level_of_page(page, route);
    match level {
        TvLevel::Full => {}
        TvLevel::View => read_only(root),
        TvLevel::DesktopOnly => {
            let title = if title.is_empty() { root.props.text("title").to_owned() } else { title };
            let props = object(json!({
                "tone": "info",
                "icon": "devices",
                "title": title,
                "text": catalogue().tv_levels.note,
                "buttonLabel": "Back",
            }));
            let card = Node {
                component: "Notice".into(),
                id: "on-a-computer".into(),
                props,
                action: Some(Box::new(Action { kind: "back".into(), ..Action::default() })),
                ..Node::default()
            };
            root.children = vec![card];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(component: &str, id: &str) -> Node {
        Node { component: component.into(), id: id.into(), ..Node::default() }
    }

    /// Play all names what to play as the server reads it: with a list's bare number another title plays.
    #[test]
    fn playing_all_of_something_names_it_as_the_server_reads_it() {
        let it = |kind: &str, id: &str| Item {
            id: id.into(),
            kind: kind.into(),
            play_id: "6000".into(),
            can: vec!["play".into()],
            ..Item::default()
        };
        let want = ["play".to_owned(), "shuffle".to_owned()];
        for (kind, id, sent) in [
            ("collection", "collection-12", "collection-12"),
            ("collection", "12", "collection-12"),
            ("playlist", "13", "collection-13"),
            ("album", "5002", "5002"),
            ("artist", "5001", "5001"),
        ] {
            let b = header_buttons("en", &it(kind, id), &want, true);
            assert_eq!(b.len(), 2, "{kind}");
            for (b, shuffled) in b.iter().zip([Value::Null, true.into()]) {
                assert_eq!((&b["action"]["op"], &b["action"]["item"]), (&json!("queue.play"), &json!(sent)), "{kind} {id}");
                assert_eq!(b["action"]["params"]["shuffle"], shuffled, "{kind} {id}");
            }
            let before = serde_json::to_string(&header_buttons("en", &it(kind, id), &want, false)).unwrap();
            assert!(!before.contains("queue.play"), "{kind}: not until the server serves it");
        }
        let film = serde_json::to_string(&header_buttons("en", &it("movie", "7"), &want, true)).unwrap();
        assert!(!film.contains("queue.play"));
        let hidden = Item { can: Vec::new(), ..it("collection", "12") };
        assert!(header_buttons("en", &hidden, &want, true).is_empty(), "nothing in it for this person to play");
    }

    #[test]
    fn more_of_a_filtered_list_is_asked_for_with_its_filters() {
        let query = |pairs: &[(&str, &str)]| more_query(pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect());
        assert_eq!(query(&[("cursor", "48"), ("library", "1")]), "cursor=48&library=1");
        let filtered = query(&[("cursor", "48"), ("library", "1"), ("sort", "added"), ("genre", "A&B")]);
        assert_eq!(filtered, format!("cursor=48&library=1&query={}", query_escape(&format!("genre={}&sort=added", query_escape("A&B")))));
    }

    #[test]
    fn a_page_that_isn_t_for_someone_isn_t_there_for_them() {
        let page: Page = serde_json::from_value(json!({
            "id": "arcade", "kind": "custom", "title": "Arcade", "when": {"can": "games"},
            "sections": [{"id": "t", "component": "Text", "props": {"role": "body", "text": "Games"}}],
        }))
        .unwrap();
        let may = RenderContext::default();
        assert!(render(&page, &may).is_ok());
        let not = RenderContext { cannot: vec!["games".into()], ..RenderContext::default() };
        assert!(matches!(render(&page, &not), Err(RenderError::NotFound)));
        assert!(matches!(render_section(&page, "t", 0, "", &not), Err(RenderError::NotFound)));
    }

    #[test]
    fn a_page_s_docks_are_joined_with_one_legend_at_the_end() {
        let dock = |id: &str, children: Vec<Node>| Node { children, ..node("Dock", id) };
        let mut root = Node {
            children: vec![
                dock("a", vec![node("KeyLegend", "a:keys")]),
                node("Grid", "g"),
                dock("b", vec![node("Button", "b1"), node("KeyLegend", "b:keys"), node("Button", "b2")]),
            ],
            ..node("Column", "root")
        };
        join_docks(&mut root);
        let ids: Vec<_> = root.children.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["a", "g"]);
        let inside: Vec<_> = root.children[0].children.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(inside, ["b1", "b2", "a:keys"]);
    }
}
