// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's own full-screen world: pages with a menu, a look and a background of their own, and
//! one way back to the server that is always in the same place. A module says what its worlds are
//! in `worlds` of its module-ui.json; a page is in one by `world`. The document of such a page
//! carries the world's menu in `layout.shell.world` and the person's theme of it in
//! `theme.world`, and [`crate::Frame`] draws both.

use crate::themes::{self, CONTRAST_AA, CONTRAST_LINE, Palette, Scheme, Seeds, ThemeData, ThemeFile, TypeTokens};
use crate::{Action, Condition, DockEntry, ModuleSet, RenderContext, Shell, evaluate};
use serde_json::Value;
use std::collections::BTreeMap;

/// The ways a world's menu is drawn.
pub const WORLD_NAVS: [&str; 5] = ["dock", "bottomTabs", "topTabs", "rail", "sidebar"];
/// The devices a world says one for.
pub const WORLD_DEVICES: [&str; 6] = ["tv", "web", "desktop", "tablet", "phone", "headset"];
/// The typefaces a world's theme may name, and the family of each.
pub const WORLD_FONTS: [(&str, &str); 4] =
    [("plain", "Inter"), ("narrow", "Witty Narrow"), ("mono", "Witty Mono"), ("serif", "Witty Serif")];
/// The kinds of background a world's theme may have.
pub const WORLD_BACKGROUNDS: [&str; 4] = ["plain", "gradient", "glow", "picture"];
/// How wide a world's content may be, in points: the least, the most, and what one that says nothing has.
pub const WORLD_WIDTH: [i64; 3] = [960, 1600, 1600];
/// Where [`Action`] `back` with this in `to` goes: the place in the server the person came into the world from.
pub const BACK_TO_SERVER: &str = "server";

/// The strongest a glow gets, and the least a picture is covered by the page's colour.
const GLOW: f64 = 0.5;
const VEIL: f64 = 0.55;

wire! {
    /// A module's own full-screen world.
    World {
        /// Its name.
        id: String,
        /// What it is called.
        title: String,
        /// Its icon.
        icon: String,
        /// The route of its first page.
        home: String,
        ;
        /// Its menu: up to eight places inside it.
        menu: Vec<WorldEntry>,
        /// How the menu is drawn on each device (tv, web, desktop, tablet, phone, headset): dock,
        /// bottomTabs, topTabs, rail or sidebar. Left out: bottomTabs on a phone, dock elsewhere.
        nav: BTreeMap<String, String>,
        /// The widest its content gets, in points, in the middle of a wide window: 960 to 1600.
        /// 0: 1600. A television's fills the screen.
        width: i64,
        /// Its looks, the first of which a person starts with.
        themes: Vec<WorldTheme>,
        /// The module's own setting, one each person sets, that holds the ID of the theme they chose.
        theme_setting: String,
        /// The one that holds the accent they chose, `#rrggbb`.
        accent_setting: String,
        /// The one that holds the background they chose: a theme's ID for that theme's, or still,
        /// moving or plain.
        background_setting: String,
    }
}

wire! {
    /// One entry of a world's menu.
    WorldEntry {
        /// Its name.
        id: String,
        /// What it is called.
        label: String,
        /// Its icon.
        icon: String,
        /// The place it opens, inside the world.
        route: String,
        ;
        /// Who and what it is for. It is also left out when the page it opens isn't for them.
        when: Option<Condition>,
        /// The switch of the module's `declares.parental` that guards it: it is left out while the
        /// switch is off for the person.
        parental: String,
    }
}

wire! {
    /// One look of a world, made as the server's own are.
    WorldTheme {
        /// Its name.
        id: String,
        /// What it is called.
        label: String,
        /// The colours it is made from, each `#rrggbb`: every other is worked out from these.
        seeds: Seeds,
        ;
        /// dark or light.
        scheme: Scheme,
        /// Colours it sets itself instead, by token.
        overrides: BTreeMap<String, String>,
        /// The medium corner, in points, which the others follow. Left out: 10.
        radius: Option<f64>,
        /// The corner of buttons and fields.
        control_radius: Option<f64>,
        /// How thick the ring around what has focus is.
        focus_width: Option<f64>,
        /// What is read in: plain, narrow, mono or serif.
        body: String,
        /// What headings are in.
        heading: String,
        /// What is behind its pages.
        background: WorldBackground,
        /// Up to 40 plain words, numbers and switches for the module's own views and drawings.
        values: BTreeMap<String, Value>,
    }
}

wire! {
    /// What is behind a world's pages, the whole window wide.
    WorldBackground {
        ;
        /// plain (the page's colour), gradient, glow or picture.
        kind: String,
        /// The colours of a gradient, from the top (two), or of a glow (up to three), each `#rrggbb`.
        colours: Vec<String>,
        /// The file of the module's package a picture is.
        picture: String,
        /// It moves, slowly, where the person and the device let it.
        moves: bool,
    }
}

wire! {
    /// The world a document's page is in, as the frame draws it.
    WorldShell {
        /// The module it is of.
        module: String,
        /// Its name.
        id: String,
        /// What it is called.
        title: String,
        /// Its icon.
        icon: String,
        /// The route of its first page.
        home: String,
        ;
        /// The widest its content gets, in points.
        width: i64,
        /// This is its first page: Back leaves the world.
        at_home: bool,
        /// The entry of the menu the page is, or belongs under.
        current: String,
        /// What is in the menu for this person.
        menu: Vec<DockEntry>,
        /// The way back to the server. None: the app has no server.
        back: Option<WorldBack>,
    }
}

wire! {
    /// The way back to the server.
    WorldBack {
        /// What it says, the server's name in it: "Back to Riverside".
        label: String,
        ;
    }
}

wire! {
    /// The look a world's page is drawn in, besides its colours, which are the scope's `tokens`.
    WorldLook {
        /// The theme's name.
        id: String,
        /// What it is called.
        label: String,
        /// dark or light.
        scheme: Scheme,
        ;
        /// Its corners and its focus ring, in points, by part.
        shape: BTreeMap<String, f64>,
        /// The weights of its type: body, medium, strong and heading.
        weights: BTreeMap<String, u16>,
        /// What is read in: plain, narrow, mono or serif.
        body: String,
        /// What headings are in.
        heading: String,
        /// What is behind its pages. None: the page's colour alone.
        background: Option<WorldBackdrop>,
        /// Plain words, numbers and switches for the module's own views and drawings.
        values: BTreeMap<String, Value>,
    }
}

wire! {
    /// What is behind a world's page, ready to draw: every text of the theme can be read on it.
    WorldBackdrop {
        /// gradient, glow or picture.
        kind: String,
        ;
        /// A gradient's from the top; a glow's, as see-through as they are drawn; what covers a picture.
        colours: Vec<String>,
        /// Where a picture is.
        url: String,
        /// An app that can move it for next to nothing may, slowly.
        moves: bool,
    }
}

/// The colours of text that must be read on whatever is behind a page.
const TEXTS: [&str; 7] = ["fg", "fg2", "fg3", "accentText", "danger", "ok", "warn"];

/// Whether every text of a palette that can be read on its page can be read on this too.
fn reads(pal: &Palette, on: &str) -> bool {
    let bg = pal.get("bg").map_or("", String::as_str);
    TEXTS.iter().filter_map(|t| pal.get(*t)).all(|t| {
        // A colour that can't be read on the page itself is the palette's own mistake, which the check of it names.
        let need = themes::contrast_ratio(t, bg).unwrap_or(0.0).min(CONTRAST_AA);
        themes::contrast_ratio(t, on).is_none_or(|r| r >= need)
    })
}

/// The most of these colours, up to `most`, that can lie on the page with every text still read:
/// one of them, or two where they meet.
fn share(pal: &Palette, colours: &[String], most: f64) -> f64 {
    let bg = pal.get("bg").cloned().unwrap_or_default();
    let steps = (most * 50.0).round() as u32;
    let fits = |s: f64| {
        colours.iter().all(|a| {
            let Some(one) = themes::mix_rgb(&bg, a, s) else {
                return false;
            };
            reads(pal, &one) && colours.iter().filter(|b| *b != a).all(|b| themes::mix_rgb(&one, b, s).is_some_and(|two| reads(pal, &two)))
        })
    };
    (1..=steps).rev().map(|k| f64::from(k) / 50.0).find(|s| fits(*s)).unwrap_or(0.0)
}

impl World {
    /// How its menu is drawn on a device.
    pub fn nav_on(&self, form_factor: &str) -> &str {
        let own = self.nav.get(form_factor).or_else(|| self.nav.get("web").filter(|_| form_factor == "desktop"));
        match own.map(String::as_str).filter(|n| WORLD_NAVS.contains(n)) {
            Some(n) => n,
            None if form_factor == "phone" => "bottomTabs",
            None => "dock",
        }
    }

    /// The widest its content gets.
    pub fn widest(&self) -> i64 {
        let [least, most, usual] = WORLD_WIDTH;
        if self.width == 0 { usual } else { self.width.clamp(least, most) }
    }

    /// The theme a person chose, or its first when they chose none it has.
    pub fn theme(&self, chosen: &str) -> Option<&WorldTheme> {
        self.themes.iter().find(|t| t.id == chosen).or(self.themes.first())
    }

    /// The colours and the look of the theme chosen, with the accent and the background chosen over
    /// it. What isn't one of the choices is as if it weren't there. `picture` answers where a file
    /// of the module's package is.
    pub fn look(&self, choice: &WorldChoice, picture: &dyn Fn(&str) -> String) -> Option<(Palette, WorldLook)> {
        let theme = self.theme(&choice.theme)?;
        let data = theme.data();
        let mut colours = data.colours;
        if themes::is_plain_hex(&choice.accent) {
            let dark = theme.scheme == Scheme::Dark;
            let on: Vec<String> = ["bg", "bg2", "bg3"].iter().filter_map(|k| colours.get(*k).cloned()).collect();
            // A button in it can be told from the page, whatever colour was chosen.
            if let Some(accent) = themes::readable_on(&choice.accent, &on, CONTRAST_LINE, dark) {
                let own = themes::derive(&colours, &[("accent".to_owned(), accent)].into());
                colours.extend(own);
            }
        }
        let from = self.themes.iter().find(|t| t.id == choice.background).unwrap_or(theme);
        let mut background = from.background.drawn(&colours, picture);
        match (choice.background.as_str(), &mut background) {
            ("plain", b) => *b = None,
            ("still", Some(b)) => b.moves = false,
            ("moving", Some(b)) => b.moves = true,
            _ => {}
        }
        let look = WorldLook {
            id: theme.id.clone(),
            label: theme.label.clone(),
            scheme: theme.scheme,
            shape: data.shape.each().iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            weights: data.type_tokens.weights,
            body: font(&theme.body).0.into(),
            heading: font(&theme.heading).0.into(),
            background,
            values: theme.values.clone(),
        };
        Some((colours, look))
    }
}

/// What a person chose for a world, as their settings of the module say it: nothing of it is trusted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorldChoice {
    /// A theme's ID.
    pub theme: String,
    /// `#rrggbb`.
    pub accent: String,
    /// A theme's ID, still, moving or plain.
    pub background: String,
}

/// A typeface by its name; the plain one for a name there is none for.
fn font(name: &str) -> (&'static str, &'static str) {
    WORLD_FONTS.into_iter().find(|(n, _)| *n == name).unwrap_or(WORLD_FONTS[0])
}

impl WorldTheme {
    /// The theme as the server's own are written.
    pub fn file(&self) -> ThemeFile {
        let mut shape = BTreeMap::new();
        if let Some(r) = self.control_radius {
            shape.insert("button".to_owned(), r);
            // A field as round as a pill has no room for its words.
            shape.insert("field".to_owned(), r.min(16.0));
        }
        if let Some(w) = self.focus_width {
            shape.insert("focusWidth".to_owned(), w);
        }
        let family = |name: &str| vec![font(name).1.to_owned(), "sans-serif".to_owned()];
        ThemeFile {
            id: self.id.clone(),
            name: self.label.clone(),
            scheme: self.scheme,
            seeds: self.seeds.clone(),
            overrides: self.overrides.clone(),
            radius: self.radius.unwrap_or(10.0),
            shape,
            type_tokens: Some(TypeTokens { display: family(&self.heading), body: family(&self.body), ..TypeTokens::default() }),
            ..ThemeFile::default()
        }
    }

    /// The theme worked out: every colour and corner.
    pub fn data(&self) -> ThemeData {
        ThemeData::of(self.file(), false)
    }
}

impl WorldBackground {
    /// It ready to draw on a palette. None: the page's colour alone.
    fn drawn(&self, pal: &Palette, picture: &dyn Fn(&str) -> String) -> Option<WorldBackdrop> {
        let bg = pal.get("bg")?;
        let given: Vec<String> = self.colours.iter().filter(|c| themes::is_plain_hex(c)).cloned().collect();
        let out = WorldBackdrop { kind: self.kind.clone(), moves: self.moves, ..WorldBackdrop::default() };
        match self.kind.as_str() {
            "gradient" if given.len() > 1 => {
                let colours = given.iter().take(2).filter_map(|c| themes::mix_rgb(bg, c, share(pal, std::slice::from_ref(c), 1.0)));
                Some(WorldBackdrop { colours: colours.collect(), moves: false, ..out })
            }
            "glow" if !given.is_empty() => {
                let given = &given[..given.len().min(3)];
                let alpha = (share(pal, given, GLOW) * 255.0).floor() as u8;
                Some(WorldBackdrop { colours: given.iter().filter_map(|c| themes::with_alpha(c, alpha)).collect(), ..out })
            }
            "picture" => {
                let url = Some(picture(&self.picture)).filter(|u| !u.is_empty())?;
                // As much of the page's colour over it as lets every text be read on white and on black.
                let any = ["#FFFFFF".to_owned(), "#000000".to_owned()];
                let seen = any.iter().map(|c| share(pal, std::slice::from_ref(c), 1.0 - VEIL)).fold(1.0, f64::min);
                let veil = themes::with_alpha(bg, ((1.0 - seen) * 255.0).ceil() as u8)?;
                Some(WorldBackdrop { colours: vec![veil], url, ..out })
            }
            _ => None,
        }
    }

    /// Whether every text of a palette can be read on the colours as they are written.
    #[cfg(feature = "tools")]
    pub(crate) fn unread(&self, pal: &Palette) -> Option<&String> {
        self.colours.iter().filter(|_| self.kind == "gradient").find(|c| !reads(pal, c))
    }
}

impl ModuleSet {
    /// A module's world.
    pub fn world(&self, module: &str, id: &str) -> Option<&World> {
        self.modules().iter().find(|ui| ui.module == module)?.worlds.iter().find(|w| w.id == id)
    }

    /// The world a page is in, and the module it is of.
    pub fn world_of(&self, page: &crate::Page) -> Option<(&str, &World)> {
        let module = self.page_module(&page.id).filter(|_| !page.world.is_empty())?;
        Some((module, self.world(module, &page.world)?))
    }

    /// The first page of the world a page is in. None for a page of no world.
    pub fn world_home(&self, page: &crate::Page) -> Option<&crate::Page> {
        self.page_at(&self.world_of(page)?.1.home)
    }

    /// The page of a module's a route opens.
    pub(crate) fn page_at(&self, route: &str) -> Option<&crate::Page> {
        let path = route.split('?').next().unwrap_or_default();
        match path.strip_prefix("/page/") {
            Some(id) => self.page(id),
            None => self.route(route).and_then(|f| self.page(&f.page)),
        }
    }
}

/// The frame of a world for one of its pages, `route` where the page is.
pub(crate) fn shell(module: &str, world: &World, page: &crate::Page, route: &str, ctx: &RenderContext<'_>) -> Shell {
    let ui = ctx.ui;
    let plain = |r: &str| r.split('?').next().unwrap_or_default().to_owned();
    let on = |switch: &str| switch.is_empty() || ctx.switches_on.iter().any(|s| s.split_once('.') == Some((module, switch)));
    // An entry is there only when the page it opens is: what a page isn't for, the menu doesn't name.
    let open = |e: &&WorldEntry| {
        let holds = |c: &Option<Condition>| c.as_ref().is_none_or(|c| evaluate(c, ctx));
        let to = ui.and_then(|ui| ui.page_at(&e.route));
        holds(&e.when) && on(&e.parental) && to.is_some_and(|p| p.world == world.id && holds(&p.when) && on(&p.parental))
    };
    let mut menu: Vec<DockEntry> = world
        .menu
        .iter()
        .filter(open)
        .take(crate::limits::WORLD_MENU)
        .map(|e| DockEntry {
            id: e.id.clone(),
            label: e.label.clone(),
            icon: e.icon.clone(),
            route: e.route.clone(),
            ..DockEntry::default()
        })
        .collect();
    let here = |e: &DockEntry| plain(&e.route) == plain(route) || ui.and_then(|ui| ui.page_at(&e.route)).is_some_and(|p| p.id == page.id);
    let current = menu.iter().position(|e| e.route == route).or_else(|| menu.iter().position(here));
    let current = current.map(|i| {
        menu[i].current = true;
        menu[i].id.clone()
    });
    let at_home = plain(&world.home) == plain(route) || ui.and_then(|ui| ui.page_at(&world.home)).is_some_and(|p| p.id == page.id);
    let back = ctx.resolver.is_none_or(crate::Resolver::has_server).then(|| {
        let own = ctx.server_name.trim();
        let name = if own.is_empty() { crate::words::word(&ctx.locale, "server") } else { own };
        WorldBack { label: crate::words::fill(&ctx.locale, "backTo", &[("name", name)]) }
    });
    Shell {
        nav: world.nav_on(&ctx.profile.form_factor).into(),
        world: Some(WorldShell {
            module: module.into(),
            id: world.id.clone(),
            title: world.title.clone(),
            icon: world.icon.clone(),
            home: world.home.clone(),
            width: world.widest(),
            at_home,
            current: current.unwrap_or_default(),
            menu,
            back,
        }),
        ..Shell::default()
    }
}

/// What the person chose for a world, from their settings of its module.
pub(crate) fn choice(module: &str, world: &World, ctx: &RenderContext<'_>) -> WorldChoice {
    let own = |key: &str| {
        let value = ctx.resolver.filter(|_| !key.is_empty()).and_then(|r| r.setting(module, key));
        value.as_ref().and_then(Value::as_str).unwrap_or_default().trim().to_owned()
    };
    WorldChoice { theme: own(&world.theme_setting), accent: own(&world.accent_setting), background: own(&world.background_setting) }
}

/// Where the way back to the server goes: the last place of the app's history, oldest first, that
/// is in no world, and how many places from the end it is (1: the one before the page on screen).
/// `world` answers which world a place is in, "" for none. None: there is no such place, as when a
/// link opened the world or the app was started again in it; the app then goes to the server's
/// Home, `/`.
pub fn way_back<P>(history: &[P], world: impl Fn(&P) -> bool) -> Option<(usize, &P)> {
    history.iter().rev().enumerate().find(|(_, p)| !world(p))
}

impl Action {
    /// Leaves a world for the server.
    pub fn back_to_server() -> Self {
        Self { kind: "back".into(), to: BACK_TO_SERVER.into(), ..Self::default() }
    }

    /// Whether it leaves a world for the server ([`way_back`] says where to), and isn't one step back.
    pub fn leaves_world(&self) -> bool {
        self.kind == "back" && self.to == BACK_TO_SERVER
    }
}
