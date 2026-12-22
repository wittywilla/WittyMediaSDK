// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Canned data: what data sources answer in a conformance case, a preview or a test, and the
//! case itself.

use crate::catalogue::experience;
use crate::{
    Document, Each, Facet, Item, ModuleSet, ModuleUi, Normalised, Page, Personal, Props, PropsExt, RenderContext, RenderError, Resolver,
    SectionItems, SourceError, SourceRequest, SourceResult, Viewport, normalise, profile_for, render, render_section,
};
use jiff::{Timestamp, ZonedDateTime, fmt::temporal::DateTimeParser, tz::TimeZone};
use serde_json::Value;
use std::collections::BTreeMap;

wire! {
    /// One conformance case: an input, the document a server makes of it, and the layout a
    /// renderer makes of that.
    Case {
        /// The version of SDUI it is for.
        sdui: u32,
        /// Its name, and its file's.
        id: String,
        /// What it is about.
        title: String,
        /// What it pins down.
        checks: Vec<String>,
        /// What the render depends on.
        input: Input,
        /// What comes out.
        expected: Expected,
        ;
    }
}

wire! {
    /// Everything a render depends on.
    Input {
        /// The page as it is written.
        page: Page,
        /// Who asks, and on what.
        request: Request,
        /// What the data sources answer.
        data: Data,
        ;
        /// The modules in use.
        #[serde(rename = "moduleUI")]
        module_ui: Vec<ModuleUi>,
        /// The web views each module's manifest declares: module ID, then view name and title.
        module_views: BTreeMap<String, BTreeMap<String, String>>,
        /// The kinds of library each module's manifest declares, by module ID.
        module_library_kinds: BTreeMap<String, Vec<String>>,
    }
}

wire! {
    /// Who asks for a page, and on what.
    Request {
        /// The device.
        form_factor: String,
        /// The server's clock, RFC 3339.
        now: String,
        /// adult, kids or guest.
        profile_kind: String,
        /// The profile's name.
        user_name: String,
        /// The server's name.
        server_name: String,
        /// Whether the profile may arrange pages.
        can_personalise: bool,
        ;
        /// hd or 4k, for a television.
        device_class: String,
        /// The app.
        platform: String,
        /// The window: "1440x900".
        viewport: String,
        /// The app's language.
        locale: String,
        /// The profile's spacing for every page: compact, comfortable or spacious.
        density: String,
        /// The views the app has built in: coverFlow.
        native_views: Vec<String>,
        /// What the app can do.
        capabilities: Vec<String>,
        /// The look.
        experience: String,
        /// Whether the profile administers.
        admin: bool,
        /// What the profile may not use.
        cannot: Vec<String>,
        /// The kinds of library it can open.
        library_kinds: Vec<String>,
        /// Its own arrangement.
        personal: Option<Personal>,
        /// The server's features.
        features: Vec<String>,
        /// The modules that are on.
        modules: Vec<String>,
        /// The programs the server can start.
        tools: Vec<String>,
        /// What the server knows is so.
        flags: BTreeMap<String, bool>,
        /// The colours of theme scopes.
        scopes: BTreeMap<String, BTreeMap<String, String>>,
        /// What the page was opened with.
        vars: BTreeMap<String, String>,
        /// The page's filters, sort and tab.
        params: BTreeMap<String, String>,
    }
}

wire! {
    /// What the data sources answer.
    Data {
        ;
        /// Tried in order: the first whose match is in the source asked for answers it. A source
        /// nothing matches is empty.
        sources: Vec<CannedSource>,
        /// What repeated sections go over, by `over`.
        each: BTreeMap<String, Vec<CannedEach>>,
        /// The title a detail page is about.
        subject: Option<Item>,
        /// A show's seasons.
        seasons: Vec<Item>,
        /// A library's filter choices.
        facets: Vec<Facet>,
    }
}

wire! {
    /// The answer to every source `match` describes.
    CannedSource {
        /// The source's type and any of its parameters; "filter" matches the page's filters.
        #[serde(rename = "match")]
        matches: Props,
        /// What it gives.
        #[serde(default)]
        items: Vec<Item>,
        ;
        /// How many there are in all, when that is more.
        total: usize,
        /// It fails.
        fails: bool,
        /// Why, in words for the person; "" for a failure with nothing to say.
        says: String,
        /// The season it chose.
        selected: String,
        /// Why it chose these.
        reason: String,
        /// How its own settings say it is shown.
        options: Props,
    }
}

wire! {
    /// One thing a repeated section goes over.
    CannedEach {
        /// Stands for $each.
        key: String,
        /// Stands for {each}.
        label: String,
        ;
        /// A library's kind.
        kind: String,
        /// Ends the copy's ID.
        id: String,
    }
}

wire! {
    /// What comes out of a case.
    Expected {
        ;
        /// The page can't be shown: what it is about isn't there.
        not_found: bool,
        /// The document.
        document: Option<Document>,
        /// The layout a renderer makes of it.
        layout: Option<Normalised>,
        /// What sections' cursors answer.
        more: Vec<SectionAnswer>,
    }
}

wire! {
    /// What one section's cursor answers.
    SectionAnswer {
        /// The section.
        section: String,
        /// The cursor.
        cursor: usize,
        /// The answer.
        answer: SectionItems,
        ;
        /// The season asked for.
        season: String,
    }
}

/// A time with its own offset, which says what hour it is for the server.
fn clock(s: &str) -> ZonedDateTime {
    static PARSER: DateTimeParser = DateTimeParser::new();
    let pieces = PARSER.parse_pieces(s).ok().and_then(|p| p.to_numeric_offset());
    s.parse::<Timestamp>().unwrap_or_default().to_zoned_datetime(pieces.map_or(TimeZone::UTC, TimeZone::fixed))
}

impl CannedSource {
    /// Whether this answers a request.
    pub fn answers(&self, req: &SourceRequest) -> bool {
        self.matches.iter().all(|(k, want)| match want.as_object().filter(|_| k == "filter") {
            Some(filter) => filter.iter().all(|(k, v)| req.filter.get(k).map_or("", String::as_str) == v.as_str().unwrap_or("")),
            None => same(req.source.get(k), want),
        })
    }
}

/// 3 and "3" are the same ID.
fn same(have: Option<&Value>, want: &Value) -> bool {
    let text = |v: &Value| Props::from_iter([("v".to_owned(), v.clone())]).id("v");
    have == Some(want) || have.is_some_and(|h| !text(h).is_empty() && text(h) == text(want))
}

impl Resolver for Data {
    fn items(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        let Some(s) = self.sources.iter().find(|s| s.answers(req)) else { return Ok(SourceResult::default()) };
        if s.fails {
            return Err(match s.says.as_str() {
                "" => SourceError::Failed("the source failed".into()),
                words => SourceError::Said(words.into()),
            });
        }
        let total = s.total.max(s.items.len());
        let items: Vec<Item> = s.items.iter().skip(req.offset).take(req.limit).cloned().collect();
        let more = !items.is_empty() && req.offset + items.len() < total;
        Ok(SourceResult {
            more,
            items,
            total,
            selected: s.selected.clone(),
            reason: s.reason.clone(),
            refresh_sec: 0,
            options: s.options.clone(),
        })
    }

    fn each(&self, over: &str, kinds: &[String], _limit: usize) -> Result<Vec<Each>, SourceError> {
        let wanted = self.each.get(over).into_iter().flatten().filter(|e| kinds.is_empty() || kinds.contains(&e.kind));
        Ok(wanted.map(|e| Each { key: e.key.clone(), label: e.label.clone(), kind: e.kind.clone(), id: e.id.clone() }).collect())
    }

    fn subject(&self) -> Result<Item, SourceError> {
        self.subject.clone().ok_or(SourceError::NotFound)
    }

    fn seasons(&self, _show: &str) -> Result<Vec<Item>, SourceError> {
        Ok(self.seasons.clone())
    }

    fn facets(&self, _library: &str, fields: &[String]) -> Result<Vec<Facet>, SourceError> {
        Ok(fields.iter().flat_map(|f| self.facets.iter().filter(move |h| h.id == *f)).cloned().collect())
    }
}

impl Input {
    /// The modules of the case.
    pub fn modules(&self) -> ModuleSet {
        let set = ModuleSet::new(self.module_ui.clone());
        let set = self.module_views.iter().fold(set, |set, (module, views)| set.with_views(module, views));
        self.module_library_kinds.iter().fold(set, |set, (module, kinds)| set.with_library_kinds(module, kinds))
    }

    /// Who the case renders for, with its data.
    pub fn context<'a>(&'a self, modules: &'a ModuleSet) -> RenderContext<'a> {
        let r = self.request.clone();
        let size = r.viewport.split_once('x').and_then(|(w, h)| Some(Viewport { width: w.parse().ok()?, height: h.parse().ok()? }));
        RenderContext {
            platform: r.platform,
            profile: profile_for(&r.form_factor, &r.device_class),
            viewport: size.unwrap_or_default(),
            locale: r.locale,
            capabilities: r.capabilities,
            native_views: r.native_views,
            profile_kind: r.profile_kind,
            admin: r.admin,
            user_name: r.user_name,
            server_name: r.server_name,
            features: r.features,
            modules: r.modules,
            tools: r.tools,
            cannot: r.cannot,
            library_kinds: r.library_kinds,
            flags: r.flags,
            now: clock(&r.now),
            vars: r.vars,
            params: r.params,
            scopes: r.scopes,
            personal: r.personal,
            can_personalise: r.can_personalise,
            density: r.density,
            resolver: Some(&self.data),
            ui: Some(modules),
            experience: experience(&r.experience),
            source: "builtin".into(),
            ..RenderContext::default()
        }
    }

    /// Renders the case: what a server answers, and the layout a renderer makes of it.
    pub fn run(&self) -> Result<Expected, RenderError> {
        let modules = self.modules();
        match render(&self.page, &self.context(&modules)) {
            Ok(doc) => Ok(Expected { layout: Some(normalise(&doc)), document: Some(doc), ..Expected::default() }),
            Err(RenderError::NotFound) => Ok(Expected { not_found: true, ..Expected::default() }),
            Err(e) => Err(e),
        }
    }

    /// Answers one section's cursor.
    pub fn run_section(&self, section: &str, cursor: usize, season: &str) -> Result<SectionItems, RenderError> {
        let modules = self.modules();
        render_section(&self.page, section, cursor, season, &self.context(&modules))
    }
}

/// One golden frame: a look's frame on one device, for one menu and one state, with a golden
/// case's page inside it.
#[cfg(feature = "scene")]
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FrameCase {
    /// Its name, and its file's.
    pub id: String,
    /// What it is about.
    pub title: String,
    /// The look.
    pub look: String,
    /// The device.
    pub form_factor: String,
    /// The window, in points.
    pub width: f32,
    /// Its height.
    pub height: f32,
    /// What a notch or a system bar covers: top, right, bottom, left.
    #[serde(default)]
    pub insets: [f32; 4],
    /// How much larger text is; 0 is 1.
    #[serde(default)]
    pub text_scale: f32,
    /// The language is read from the right.
    #[serde(default)]
    pub right_to_left: bool,
    /// The server's name.
    pub server: crate::ServerName,
    /// The libraries the profile can open.
    #[serde(default)]
    pub libraries: Vec<CannedLibrary>,
    /// The server's features.
    #[serde(default)]
    pub features: Vec<String>,
    /// The profile's own arrangement of the menu.
    #[serde(default)]
    pub personal: Option<Personal>,
    /// The administrator's and the profile's changes to where the regions are.
    #[serde(default)]
    pub placements: crate::RegionPlacements,
    /// What the frame shows now.
    #[serde(default)]
    pub state: crate::FrameState,
    /// The golden case whose page is inside it; none: an empty page.
    #[serde(default)]
    pub page: String,
    /// What the page puts into the frame, over the page's own.
    #[serde(default)]
    pub regions: Option<crate::PageRegions>,
}

/// A library of a frame case.
#[cfg(feature = "scene")]
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CannedLibrary {
    /// Its ID.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its kind.
    pub kind: String,
    /// How many titles it holds.
    #[serde(default)]
    pub count: i64,
}

#[cfg(feature = "scene")]
impl FrameCase {
    /// The menu a server sends for it.
    pub fn menu(&self) -> crate::Menu {
        let libraries: Vec<crate::MenuLibrary> = self
            .libraries
            .iter()
            .map(|l| crate::MenuLibrary { id: l.id, name: l.name.clone(), kind: l.kind.clone(), count: l.count })
            .collect();
        let ctx = RenderContext {
            profile: profile_for(&self.form_factor, ""),
            features: self.features.clone(),
            library_kinds: self.libraries.iter().map(|l| l.kind.clone()).collect(),
            personal: self.personal.clone(),
            can_personalise: self.personal.is_some(),
            experience: experience(&self.look),
            ..RenderContext::default()
        };
        let mut menu =
            crate::render_navigation(&crate::catalogue::catalogue().stock_navigation, &crate::catalogue::stock_page, &libraries, &ctx);
        menu.shell = Some(self.shell());
        menu
    }

    /// How its look draws the frame on its device.
    pub fn shell(&self) -> crate::Shell {
        let look = experience(&self.look).cloned().unwrap_or_default();
        let mut shell = crate::shell_for(&look, &self.form_factor);
        shell.placements = crate::merge_placements(&[&shell.placements, &self.placements]);
        shell
    }

    /// The document of the page inside it, made from the golden case in `<dir>/cases` it names,
    /// with the regions it puts into the frame. `None`: an empty screen.
    pub fn document(&self, dir: &std::path::Path) -> std::io::Result<Option<Document>> {
        if self.page.is_empty() {
            return Ok(self.regions.clone().map(|regions| Document { regions: Some(regions), ..Document::default() }));
        }
        let text = std::fs::read_to_string(dir.join("cases").join(format!("{}.json", self.page)))?;
        let inner: Case = serde_json::from_str(&text).map_err(std::io::Error::other)?;
        let mut doc = inner.input.run().map_err(|e| std::io::Error::other(e.to_string()))?.document;
        if let (Some(d), Some(r)) = (&mut doc, &self.regions) {
            d.regions = Some(r.clone());
        }
        // The page is in the frame's look, as a server sends it.
        if let Some(l) = doc.as_mut().and_then(|d| d.layout.as_mut()) {
            l.shell = Some(self.shell());
        }
        Ok(doc)
    }

    /// Its window.
    pub fn window(&self) -> crate::scene::Window {
        crate::scene::Window {
            width: self.width,
            height: self.height,
            insets: self.insets,
            text_scale: if self.text_scale > 0.0 { self.text_scale } else { 1.0 },
            right_to_left: self.right_to_left,
            ..crate::scene::Window::new(self.width, self.height)
        }
    }
}
