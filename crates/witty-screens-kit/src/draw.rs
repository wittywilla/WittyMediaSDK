// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Drawing a file's pages as a server and an app would, with sample data: for previews and for
//! the linter.

use crate::file::{Content, File};
use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::path::Path;
use witty_screens::{
    Document, Each, EnumOption, Facet, Item, ModuleSet, Page, Programme, PropsExt, RenderContext, RenderError, Resolver, SourceError,
    SourceRequest, SourceResult, Viewport,
    canned::Data,
    catalogue::{catalogue, experience, source},
    profile_for, render,
    scene::Window,
};

/// A device pages are drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Frame {
    /// phone, tablet, tv or desktop.
    pub id: &'static str,
    /// What people call it.
    pub label: &'static str,
    /// Its form factor.
    pub form: &'static str,
    /// Its window's width, in points.
    pub width: u32,
    /// Its window's height.
    pub height: u32,
}

/// The devices, smallest first.
pub const FRAMES: [Frame; 4] = [
    Frame { id: "phone", label: "Phone", form: "phone", width: 390, height: 844 },
    Frame { id: "tablet", label: "Tablet", form: "tablet", width: 820, height: 1180 },
    Frame { id: "tv", label: "Television", form: "tv", width: 1920, height: 1080 },
    Frame { id: "desktop", label: "Desktop", form: "web", width: 1440, height: 900 },
];

/// One of [`FRAMES`].
pub fn frame(id: &str) -> Option<Frame> {
    FRAMES.into_iter().find(|f| f.id == id)
}

impl Frame {
    /// Its window, with nothing covered.
    pub fn window(&self) -> Window {
        Window::new(self.width as f32, self.height as f32)
    }
}

/// What the sample data is like.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Every source has items.
    #[default]
    Full,
    /// None has any, as on the first day.
    Empty,
    /// All of them fail.
    Error,
    /// Titles are long, as a translation can make them.
    Long,
}

/// For whom, and with what, a page is drawn.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Options {
    /// The sample data.
    pub state: State,
    /// adult, kids or guest; "" is adult.
    pub profile: String,
    /// Whether the person administers the server.
    pub admin: bool,
    /// A look's ID, "" for the device's own.
    pub look: String,
}

/// The sample data a module brings for its own sources, beside its SDUI file. It is written like
/// the data of a conformance case.
pub const MOCK: &str = "sdui.mock.json";

/// Reads the sample data beside a file; `None` when there is none.
pub fn mock(dir: &Path, path: &str) -> Result<Option<Data>, String> {
    let at = dir.join(path).with_file_name(MOCK);
    match std::fs::read_to_string(at) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// A Friday evening, which most conditions on the time are written for.
const EVENING: i64 = 1_780_689_600;

/// Renders one of a file's pages as a server would.
pub fn draw(f: &File, page: &Page, on: Frame, o: &Options, mock: Option<&Data>) -> Result<Document, RenderError> {
    if let Content::Document(d) = &f.content {
        return Ok((**d).clone());
    }
    let modules = f.modules();
    let vars = [
        ("library", "1"),
        ("libraryKind", "movies"),
        ("libraryName", "Movies"),
        ("item", "1"),
        ("show", "1"),
        ("query", "river"),
        ("title", TITLES[0]),
    ];
    let every = catalogue().page_kinds.iter().flat_map(|k| &k.variables).map(|v| (v.trim_start_matches('$').to_owned(), "1".to_owned()));
    let sample = Sample { state: o.state, mock, modules: &modules, page };
    let ctx = RenderContext {
        platform: match on.form {
            "web" => "web",
            "tv" => "tvos",
            _ => "ios",
        }
        .into(),
        profile: profile_for(on.form, ""),
        viewport: Viewport { width: i64::from(on.width), height: i64::from(on.height) },
        locale: "en".into(),
        profile_kind: if o.profile.is_empty() { "adult".into() } else { o.profile.clone() },
        admin: o.admin,
        user_name: "Sam".into(),
        server_name: "Home".into(),
        library_kinds: catalogue().lists.library_kinds.clone(),
        modules: modules.modules().iter().map(|m| m.module.clone()).collect(),
        scopes: modules.scopes(),
        flags: [("librariesEmpty".to_owned(), o.state == State::Empty)].into(),
        now: Timestamp::from_second(EVENING).unwrap_or_default().to_zoned_datetime(TimeZone::UTC),
        // Every $variable a page can have, so that nothing is left out for want of one.
        vars: every.chain(vars.map(|(k, v)| (k.to_owned(), v.to_owned()))).collect(),
        resolver: Some(&sample),
        ui: Some(&modules),
        experience: experience(&o.look),
        source: "draft".into(),
        ..RenderContext::default()
    };
    render(page, &ctx)
}

/// Answers every source: from the module's own sample data when that has an answer, else with
/// made-up titles of the kind the source gives.
struct Sample<'a> {
    state: State,
    mock: Option<&'a Data>,
    modules: &'a ModuleSet,
    page: &'a Page,
}

const TITLES: [&str; 12] = [
    "The Quiet Harbour",
    "Paper Lanterns",
    "North of Winter",
    "A Map of Small Rivers",
    "Second Sunrise",
    "The Clockmaker's Garden",
    "Salt and Cedar",
    "Ten Doors Down",
    "The Long Way Back",
    "Glasshouse",
    "Low Tide",
    "Every Other Tuesday",
];
const PEOPLE: [&str; 6] = ["Ada Field", "Ben Okoro", "Chloe Marsh", "Dev Patil", "Elin Strand", "Farah Nasser"];
const LIBRARIES: [(&str, &str); 6] =
    [("Movies", "movies"), ("Shows", "shows"), ("Music", "music"), ("Photos", "photos"), ("Books", "books"), ("Games", "games")];

impl Sample<'_> {
    fn item(&self, kind: &str, i: usize, from: &str) -> Item {
        let title = |t: &str| {
            if self.state == State::Long {
                format!("{t}, and the Extraordinarily Long Name That a Translation Gave It")
            } else {
                t.to_owned()
            }
        };
        let picture = |shape: &str| (shape.to_owned(), format!("/sample/{shape}/{i}"));
        let mut it = Item {
            id: format!("{kind}-{}", i + 1),
            kind: kind.into(),
            title: title(TITLES[i % TITLES.len()]),
            subtitle: (1990 + i).to_string(),
            year: 1990 + i as i64,
            overview: "A quiet story about people who find what they were looking for close to home.".into(),
            genres: vec!["Drama".into(), "Family".into()],
            runtime_sec: 4800.0 + 300.0 * i as f64,
            route: format!("/item/{}", i + 1),
            images: ["poster", "backdrop", "thumb", "still"].map(picture).into(),
            ..Item::default()
        };
        match kind {
            "channel" => {
                (it.number, it.subtitle) = ((i + 2).to_string(), String::new());
                it.now = Some(Programme {
                    title: title(TITLES[(i + 3) % TITLES.len()]),
                    start: EVENING as _,
                    end: (EVENING + 3600) as _,
                    ..Programme::default()
                });
            }
            "person" => {
                (it.title, it.subtitle) = (PEOPLE[i % PEOPLE.len()].into(), "Friend".into());
                if from == "credits" {
                    it.group = catalogue().lists.credit_groups.get(i / 8).map_or("", |g| g.value.as_str()).into();
                }
            }
            "episode" => (it.season, it.episode) = (1, i as i64 + 1),
            "library" => it.title = LIBRARIES[i % LIBRARIES.len()].0.into(),
            _ => {}
        }
        if matches!(from, "continueWatching" | "nextUp") {
            it.progress = 0.2 + 0.07 * (i % 10) as f64;
        }
        it
    }
}

impl Resolver for Sample<'_> {
    fn items(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        match self.state {
            State::Empty => return Ok(SourceResult::default()),
            State::Error => return Err(SourceError::Failed("the sample source fails in this state".into())),
            _ => {}
        }
        if let Some(m) = self.mock.filter(|m| m.sources.iter().any(|s| s.answers(req))) {
            return m.items(req);
        }
        let name = req.source.text("type");
        let Some(spec) = source(name).or_else(|| self.modules.source(name)) else { return Ok(SourceResult::default()) };
        let kind = spec.yields.first().map_or("movie", String::as_str);
        let most = req.source.loose_int("limit");
        let total = if most > 0 { 24.min(most as usize) } else { 24 };
        let items: Vec<Item> = (req.offset..total).take(req.limit).map(|i| self.item(kind, i, name)).collect();
        let more = req.offset + items.len() < total;
        Ok(SourceResult { items, more, total, reason: format!("Because you liked {}", TITLES[0]), ..SourceResult::default() })
    }

    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<Each>, SourceError> {
        if let Some(m) = self.mock.filter(|m| m.each.contains_key(over)) {
            return m.each(over, kinds, limit);
        }
        if over == "personParts" {
            let parts = catalogue().lists.credit_groups.iter().take(2);
            return Ok(parts.map(|g| Each { key: g.value.clone(), label: g.label.clone(), ..Each::default() }).collect());
        }
        if over != "libraries" {
            let each = |i: usize| Each { key: format!("{}", i + 1), label: TITLES[i].into(), ..Each::default() };
            return Ok((0..3.min(limit.max(1))).map(each).collect());
        }
        let all = LIBRARIES.iter().enumerate().filter(|(_, l)| kinds.is_empty() || kinds.iter().any(|k| k == l.1));
        Ok(all.map(|(i, l)| Each { key: format!("{}", i + 1), label: l.0.into(), kind: l.1.into(), ..Each::default() }).collect())
    }

    fn subject(&self) -> Result<Item, SourceError> {
        if let Some(s) = self.mock.and_then(|m| m.subject.clone()) {
            return Ok(s);
        }
        let kind = self.page.matches.as_ref().map_or("", |m| m.media_kind.as_str());
        let it = self.item(if kind.is_empty() { "movie" } else { kind }, 0, "");
        Ok(Item { play_id: "1".into(), tagline: "Home was the adventure.".into(), content_rating: "PG".into(), rating: 7.4, ..it })
    }

    fn seasons(&self, show: &str) -> Result<Vec<Item>, SourceError> {
        if let Some(m) = self.mock.filter(|m| !m.seasons.is_empty()) {
            return m.seasons(show);
        }
        let season = |n: i64| Item {
            id: format!("s{n}"),
            kind: "season".into(),
            title: format!("Season {n}"),
            season: n,
            count: 8,
            ..Item::default()
        };
        Ok(vec![season(1), season(2)])
    }

    fn facets(&self, library: &str, fields: &[String]) -> Result<Vec<Facet>, SourceError> {
        if let Some(m) = self.mock.filter(|m| !m.facets.is_empty()) {
            return m.facets(library, fields);
        }
        let option = |v: &str, l: &str| EnumOption { value: v.into(), label: l.into(), ..EnumOption::default() };
        let label = |f: &str| f[..1].to_uppercase() + &f[1..];
        let facet = |f: &String| Facet { id: f.clone(), label: label(f), options: vec![option("a", "Drama"), option("b", "Family")] };
        Ok(fields.iter().filter(|f| !f.is_empty()).map(facet).collect())
    }
}
