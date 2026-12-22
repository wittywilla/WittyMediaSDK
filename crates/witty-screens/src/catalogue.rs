// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The catalogue: every component, data source, command, card style and look there is, as data.
//!
//! It is written by hand in `schemas/sdui/9/catalogue/*.json` and read here once. The schemas,
//! the bindings, the reference pages, the validator and the editor all come from it.

use crate::{EnumOption, Experience, Layout, Navigation, Page, Props, Region, Section};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

wire! {
    /// One property of a component, or one parameter of a data source.
    PropSpec {
        /// Its name.
        name: String,
        /// Its type: string, text, markdown, int, bool, enum, enumList, icon, route, image, url,
        /// section, library, ref, scope; and, in what only the server makes, number, object,
        /// list, any, stringList, action or time.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        ;
        /// What it does, in a sentence.
        help: String,
        /// What is assumed when it is left out.
        default: Option<Value>,
        /// Whether it can't be left out.
        required: bool,
        /// The choices of an enum or enumList.
        options: Vec<EnumOption>,
        /// The smallest number it may be.
        min: Option<i64>,
        /// The largest number it may be.
        max: Option<i64>,
        /// The most characters it may hold.
        max_length: usize,
        /// The form factors it has an effect on; empty: all.
        form_factors: Vec<String>,
        /// The shape an object holds, or each thing in a list.
        shape: String,
    }
}

wire! {
    /// One component.
    ComponentSpec {
        /// Its name: Shelf, Hero, Grid.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        /// What it is for.
        description: String,
        /// Its icon in an editor.
        icon: String,
        /// Its group in an editor's palette.
        category: String,
        /// False for what only the server makes (Page, Card, Track).
        authored: bool,
        /// Whether it takes a data source: none, optional or required.
        data: String,
        /// Whether it holds other sections.
        container: bool,
        /// How it takes focus: none, item, group or stop.
        focus: String,
        ;
        /// The data sources it takes; empty: any.
        accepts: Vec<String>,
        /// The components it holds; empty: any.
        children: Vec<String>,
        /// The form factors it is shown on; empty: all.
        form_factors: Vec<String>,
        /// The properties a page may set.
        props: Vec<PropSpec>,
        /// The properties the server adds to a node besides `props`.
        rendered: Vec<PropSpec>,
        /// How each form factor draws it, in words.
        renders: BTreeMap<String, String>,
        /// What is drawn while it loads, when it is empty and when it fails.
        states: BTreeMap<String, String>,
        /// Its accessibility role and how its label is made.
        a11y: String,
        /// A section that uses it.
        example: Option<Value>,
        /// The module it comes from.
        module: String,
        /// The catalogue component a module's component is made of.
        expands: String,
        /// The kinds of page it may be used on; empty: any.
        page_kinds: Vec<String>,
        /// The theme tokens it is drawn with.
        tokens: Option<Value>,
    }
}

wire! {
    /// One way a card is drawn.
    CardStyleSpec {
        /// Its name.
        style: String,
        /// What an editor calls it.
        label: String,
        /// What it is for.
        description: String,
        /// Its shape: poster, landscape, square, circle or chip.
        shape: String,
        /// The picture's aspect ratio, "2/3".
        aspect: String,
        /// What it shows of an item, in reading order.
        shows: Vec<String>,
        /// The most lines of its title.
        title_lines: i64,
        /// The most lines of its subtitle.
        subtitle_lines: i64,
        ;
        /// The order an item's pictures are tried in.
        image: Vec<String>,
        /// The kinds of item it suits.
        kinds: Vec<String>,
        /// How a badge is drawn, by its text.
        badge_tones: BTreeMap<String, String>,
        /// The theme tokens it is drawn with.
        tokens: Option<Value>,
    }
}

wire! {
    /// One data source.
    SourceSpec {
        /// Its name: recentlyAdded, or `<module>.<name>`.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        /// The kinds of item it gives.
        yields: Vec<String>,
        /// The card style "auto" means.
        card_style: String,
        ;
        /// What it gives.
        description: String,
        /// Its icon in an editor.
        icon: String,
        /// Its group in an editor.
        category: String,
        /// Its parameters.
        params: Vec<PropSpec>,
        /// The kinds of page it works on; empty: any.
        page_kinds: Vec<String>,
        /// Whether there is more after its first page.
        paged: bool,
        /// The route "See all" opens, with {param} placeholders.
        see_all: String,
        /// A good title for a section that uses it.
        title: String,
        /// The source written out.
        example: Option<Value>,
        /// The module that answers it.
        module: String,
        /// Whether a module offers it for the tvOS Top Shelf.
        top_shelf: bool,
        /// Whether a module offers it for Home: the built-in Home has a row of it, under its title.
        home: bool,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// One thing a condition can ask.
    ConditionSpec {
        /// The field of a condition.
        field: String,
        /// The same name, as a property.
        name: String,
        /// Its type.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        ;
        /// What it asks.
        help: String,
        /// What is assumed when it is left out.
        default: Option<Value>,
        /// The choices.
        options: Vec<EnumOption>,
        /// The smallest number.
        min: Option<i64>,
        /// The largest number.
        max: Option<i64>,
        /// The most characters.
        max_length: usize,
        /// The form factors it has an effect on.
        form_factors: Vec<String>,
    }
}

wire! {
    /// One kind of page.
    PageKindSpec {
        /// Its name: home, library, detail.
        kind: String,
        /// What an editor calls it.
        label: String,
        /// What it is for.
        description: String,
        /// Its place in the app.
        route: String,
        ;
        /// The parameters it is opened with.
        params: Vec<String>,
        /// The $variables its sources may use.
        variables: Vec<String>,
        /// The fields of `match` that narrow it.
        #[serde(rename = "match")]
        matches: Vec<String>,
    }
}

wire! {
    /// A value a command takes besides its item.
    CommandParam {
        /// Its name.
        name: String,
        /// string, int, bool, ints or object.
        #[serde(rename = "type")]
        kind: String,
        /// What it is.
        label: String,
        ;
        /// Whether it can't be left out.
        required: bool,
    }
}

wire! {
    /// One command and the request that carries it out.
    CommandSpec {
        /// Its name: watched.set, or `<module>:<name>` for a module's. An app posts it to
        /// `/api/v2/commands/{op}`.
        op: String,
        /// What a button for it says.
        label: String,
        ;
        /// In a module's file: the operationId of the module's own route it calls, in place of a
        /// method and a path. A server fills those in from the module's routes document. With no
        /// call or path: the module's uiCommand (`POST /v1/ui/commands/{name}`), given
        /// `{screen, section?, item?, params?}` and answering an Answer. The catalogue's own
        /// commands have none of call, method, path or body: the server runs each with a handler
        /// of its own.
        call: String,
        /// In a module's file: the request's method.
        method: String,
        /// In a module's file: the request's path, with {item} and {param} placeholders.
        path: String,
        /// What it does.
        description: String,
        /// In a module's file: the request's body, with the same placeholders inside strings.
        body: String,
        /// Its parameters.
        params: Vec<CommandParam>,
        /// It runs only when the person has just given their password. The app asks for it, whatever
        /// the button says, and sends it as `params.confirm`; the server checks it, never passes it
        /// on, and refuses the command without it (WM4062). The route a `call` names says
        /// `x-witty-confirm`.
        reauth: bool,
        /// The module it belongs to.
        module: String,
        /// The server doesn't carry it out yet: the shape is agreed, and posting it answers 501
        /// until it does.
        pending: bool,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// A screen every app draws itself.
    NativeScreenSpec {
        /// Its name.
        screen: String,
        /// What a menu calls it.
        label: String,
        /// What it is.
        description: String,
        /// Its place in the app.
        route: String,
        /// Its icon.
        icon: String,
        ;
        /// Whether a menu entry may open it.
        menu: bool,
    }
}

wire! {
    /// The shape of an object inside rendered properties.
    ShapeSpec {
        /// Its name.
        name: String,
        /// What it is.
        description: String,
        /// Its fields.
        fields: Vec<PropSpec>,
        ;
    }
}

wire! {
    /// One kind of action and its fields.
    ActionSpec {
        /// navigate, play, native, external, back or command.
        #[serde(rename = "type")]
        kind: String,
        /// What an editor calls it.
        label: String,
        /// What it does.
        description: String,
        /// Its fields.
        fields: Vec<PropSpec>,
        ;
    }
}

wire! {
    /// Something ready-made an administrator applies and then changes.
    Preset {
        /// Its name.
        id: String,
        /// What an editor calls it.
        label: String,
        /// What it makes.
        description: String,
        /// Its icon in an editor.
        icon: String,
        /// page or section.
        kind: String,
        ;
        /// The kinds of page it suits; empty: any.
        page_kinds: Vec<String>,
        /// The page it makes.
        page: Option<Page>,
        /// The section it makes.
        section: Option<Section>,
        /// The module that offers it.
        module: String,
    }
}

wire! {
    /// One icon: a shape every app draws the same way.
    Icon {
        /// Its name, as a page or a menu entry names it.
        name: String,
        /// Its shape: an SVG path (the commands M, L, H, V, C, S, Q, T, A and Z, upper or lower
        /// case) on a square of [`IconSet::view_box`] units, filled with the icon's colour.
        path: String,
        ;
    }
}

wire! {
    /// Every icon there is, and the licence of their shapes.
    IconSet {
        /// Where the shapes come from and under which licence they may be used.
        licence: String,
        /// The side of the square the paths are drawn on.
        view_box: u32,
        /// The icons, by name.
        icons: Vec<Icon>,
        ;
    }
}

/// The short lists and words the rest is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[allow(missing_docs)] // each is named for what it lists
pub struct Lists {
    pub native_views: Vec<EnumOption>,
    pub music: Value,
    pub placeholders: Vec<EnumOption>,
    pub repeats: Vec<EnumOption>,
    pub live_topics: Vec<String>,
    pub form_factors: Vec<String>,
    pub platforms: Vec<String>,
    pub profile_kinds: Vec<String>,
    pub library_kinds: Vec<String>,
    pub media_kinds: Vec<String>,
    pub item_kinds: Vec<String>,
    pub personal_kinds: Vec<EnumOption>,
    pub placements: Vec<EnumOption>,
    pub spacing: Vec<String>,
    pub limits: BTreeMap<String, usize>,
    pub nav_styles: Vec<String>,
    pub can_features: Vec<String>,
    pub card_sizes: Vec<String>,
    pub credit_groups: Vec<EnumOption>,
    pub densities: Vec<String>,
    pub flags: Vec<String>,
    pub map_fields: Vec<String>,
    pub map_props: Vec<String>,
    pub module_page_kinds: Vec<String>,
    pub regions: Vec<Region>,
    pub search_groups: Vec<String>,
    pub weekdays: Vec<String>,
}

/// The whole catalogue.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Catalogue {
    /// The version of SDUI: [`crate::VERSION`].
    pub sdui: u32,
    /// The components.
    pub components: Part<Vec<ComponentSpec>>,
    /// The card styles.
    pub card_styles: Part<Vec<CardStyleSpec>>,
    /// The data sources.
    pub sources: Part<Vec<SourceSpec>>,
    /// What conditions can ask.
    pub conditions: Part<Vec<ConditionSpec>>,
    /// The kinds of page.
    pub page_kinds: Part<Vec<PageKindSpec>>,
    /// The app's routes and what each opens.
    pub routes: Part<Vec<crate::RouteSpec>>,
    /// The commands.
    pub commands: Part<Vec<CommandSpec>>,
    /// The screens every app draws itself.
    pub native_screens: Part<Vec<NativeScreenSpec>>,
    /// The kinds of action.
    pub actions: Part<Vec<ActionSpec>>,
    /// The shapes of objects in rendered properties.
    pub shapes: Part<Vec<ShapeSpec>>,
    /// The looks.
    pub experiences: Part<Vec<Experience>>,
    /// The device profiles, by form factor; "tv-4k" is a television of that class.
    pub profiles: Part<BTreeMap<String, Layout>>,
    /// What the theme tokens of components mean.
    pub theme: Part<Value>,
    /// The built-in themes and the design tables every theme shares.
    pub themes: Part<crate::themes::ThemeSet>,
    /// The looks of live TV.
    pub tv_themes: Part<Value>,
    /// The keys of the remote.
    pub remote: Part<Value>,
    /// How much of each screen a television offers.
    pub tv_levels: Part<crate::TvLevels>,
    /// The settings menu.
    pub settings_menu: Part<crate::SettingsMenu>,
    /// The built-in pages.
    pub stock_pages: Part<Vec<Page>>,
    /// The built-in menu.
    pub stock_navigation: Part<Navigation>,
    /// The presets.
    pub presets: Part<Vec<Preset>>,
    /// The icons and their shapes.
    pub icons: Part<IconSet>,
    /// The words the renderer writes itself, in every language it ships.
    pub words: Part<crate::words::Words>,
    /// The short lists.
    #[serde(flatten)]
    pub lists: Part<Lists>,
}

/// A part of the catalogue: the built-in one, read when it is first used, or one of its own (a
/// copy with what the modules add). It reads as what it holds.
#[derive(Debug)]
pub enum Part<T: 'static> {
    /// The built-in part.
    Packed(&'static LazyLock<T>),
    /// A part of its own.
    Own(T),
}

impl<T> std::ops::Deref for Part<T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Self::Packed(p) => p,
            Self::Own(t) => t,
        }
    }
}

/// Changing a built-in part makes a copy of it first.
impl<T: Clone> std::ops::DerefMut for Part<T> {
    fn deref_mut(&mut self) -> &mut T {
        if let Self::Packed(p) = self {
            *self = Self::Own(T::clone(p));
        }
        match self {
            Self::Own(t) => t,
            Self::Packed(_) => unreachable!("it was copied"),
        }
    }
}

impl<T: Clone> Clone for Part<T> {
    /// A built-in part stays shared; one of its own is copied.
    fn clone(&self) -> Self {
        match self {
            Self::Packed(p) => Self::Packed(p),
            Self::Own(t) => Self::Own(t.clone()),
        }
    }
}

impl<T: PartialEq> PartialEq for Part<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Serialize> Serialize for Part<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(s)
    }
}

impl<'a, T> IntoIterator for &'a Part<T>
where
    &'a T: IntoIterator,
{
    type Item = <&'a T as IntoIterator>::Item;
    type IntoIter = <&'a T as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        (**self).into_iter()
    }
}

#[cfg(feature = "schema")]
impl<T: schemars::JsonSchema> schemars::JsonSchema for Part<T> {
    fn inline_schema() -> bool {
        T::inline_schema()
    }
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }
    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(g)
    }
}

/// A part of the catalogue, as the build packed it (`build.rs`): unpacked and read once.
macro_rules! part {
    ($name:literal) => {
        serde_json::from_slice(&unpack(include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".json.z"))))
            .unwrap_or_else(|e| panic!(concat!("catalogue/", $name, ".json: {}"), e))
    };
}

/// A deflated part of the catalogue, unpacked.
fn unpack(packed: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::with_capacity(packed.len() * 8);
    flate2::read::DeflateDecoder::new(packed).read_to_end(&mut out).expect("the build packed the catalogue");
    out
}

static COMPONENTS_PART: LazyLock<Vec<ComponentSpec>> = LazyLock::new(|| part!("components"));
static CARD_STYLES_PART: LazyLock<Vec<CardStyleSpec>> = LazyLock::new(|| part!("cardStyles"));
static SOURCES_PART: LazyLock<Vec<SourceSpec>> = LazyLock::new(|| part!("sources"));
static CONDITIONS_PART: LazyLock<Vec<ConditionSpec>> = LazyLock::new(|| part!("conditions"));
static PAGE_KINDS_PART: LazyLock<Vec<PageKindSpec>> = LazyLock::new(|| part!("pageKinds"));
static ROUTES_PART: LazyLock<Vec<crate::RouteSpec>> = LazyLock::new(|| part!("routes"));
static COMMANDS_PART: LazyLock<Vec<CommandSpec>> = LazyLock::new(|| part!("commands"));
static NATIVE_SCREENS_PART: LazyLock<Vec<NativeScreenSpec>> = LazyLock::new(|| part!("nativeScreens"));
static ACTIONS_PART: LazyLock<Vec<ActionSpec>> = LazyLock::new(|| part!("actions"));
static SHAPES_PART: LazyLock<Vec<ShapeSpec>> = LazyLock::new(|| part!("shapes"));
static EXPERIENCES_PART: LazyLock<Vec<Experience>> = LazyLock::new(|| part!("experiences"));
static PROFILES_PART: LazyLock<BTreeMap<String, Layout>> = LazyLock::new(|| part!("profiles"));
static THEME_PART: LazyLock<Value> = LazyLock::new(|| part!("theme"));
static THEMES_PART: LazyLock<crate::themes::ThemeSet> = LazyLock::new(|| part!("themes"));
static TV_THEMES_PART: LazyLock<Value> = LazyLock::new(|| part!("tvThemes"));
static REMOTE_PART: LazyLock<Value> = LazyLock::new(|| part!("remote"));
static TV_LEVELS_PART: LazyLock<crate::TvLevels> = LazyLock::new(|| part!("tvLevels"));
static SETTINGS_MENU_PART: LazyLock<crate::SettingsMenu> = LazyLock::new(|| part!("settingsMenu"));
static STOCK_PAGES_PART: LazyLock<Vec<Page>> =
    LazyLock::new(|| stock_page_ids().map(|id| stock_page(id).expect("each stock page reads").clone()).collect());
static STOCK_NAVIGATION_PART: LazyLock<Navigation> = LazyLock::new(|| part!("stockNavigation"));
static PRESETS_PART: LazyLock<Vec<Preset>> = LazyLock::new(|| part!("presets"));
static ICONS_PART: LazyLock<IconSet> = LazyLock::new(|| part!("icons"));
static WORDS_PART: LazyLock<crate::words::Words> = LazyLock::new(|| part!("words"));
static LISTS_PART: LazyLock<Lists> = LazyLock::new(|| part!("lists"));

/// The catalogue: each part read when it is first used, so that a server keeps only what it
/// renders with.
static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| Catalogue {
    sdui: crate::VERSION,
    components: Part::Packed(&COMPONENTS_PART),
    card_styles: Part::Packed(&CARD_STYLES_PART),
    sources: Part::Packed(&SOURCES_PART),
    conditions: Part::Packed(&CONDITIONS_PART),
    page_kinds: Part::Packed(&PAGE_KINDS_PART),
    routes: Part::Packed(&ROUTES_PART),
    commands: Part::Packed(&COMMANDS_PART),
    native_screens: Part::Packed(&NATIVE_SCREENS_PART),
    actions: Part::Packed(&ACTIONS_PART),
    shapes: Part::Packed(&SHAPES_PART),
    experiences: Part::Packed(&EXPERIENCES_PART),
    profiles: Part::Packed(&PROFILES_PART),
    theme: Part::Packed(&THEME_PART),
    themes: Part::Packed(&THEMES_PART),
    tv_themes: Part::Packed(&TV_THEMES_PART),
    remote: Part::Packed(&REMOTE_PART),
    tv_levels: Part::Packed(&TV_LEVELS_PART),
    settings_menu: Part::Packed(&SETTINGS_MENU_PART),
    stock_pages: Part::Packed(&STOCK_PAGES_PART),
    stock_navigation: Part::Packed(&STOCK_NAVIGATION_PART),
    presets: Part::Packed(&PRESETS_PART),
    icons: Part::Packed(&ICONS_PART),
    words: Part::Packed(&WORDS_PART),
    lists: Part::Packed(&LISTS_PART),
});

static ICONS: LazyLock<HashMap<&str, &Icon>> = LazyLock::new(|| ICONS_PART.icons.iter().map(|i| (i.name.as_str(), i)).collect());
static COMPONENTS: LazyLock<HashMap<&str, &ComponentSpec>> =
    LazyLock::new(|| COMPONENTS_PART.iter().map(|c| (c.kind.as_str(), c)).collect());
static SOURCES: LazyLock<HashMap<&str, &SourceSpec>> = LazyLock::new(|| SOURCES_PART.iter().map(|s| (s.kind.as_str(), s)).collect());
static STYLES: LazyLock<HashMap<&str, &CardStyleSpec>> = LazyLock::new(|| CARD_STYLES_PART.iter().map(|s| (s.style.as_str(), s)).collect());

// The first of a name wins, as a scan finds it.
static PAGE_KINDS: LazyLock<HashMap<&str, &PageKindSpec>> =
    LazyLock::new(|| PAGE_KINDS_PART.iter().rev().map(|k| (k.kind.as_str(), k)).collect());
static COMMANDS: LazyLock<HashMap<&str, &CommandSpec>> = LazyLock::new(|| COMMANDS_PART.iter().rev().map(|c| (c.op.as_str(), c)).collect());
static EXPERIENCES: LazyLock<HashMap<&str, &Experience>> =
    LazyLock::new(|| EXPERIENCES_PART.iter().rev().map(|e| (e.id.as_str(), e)).collect());

// What draws asks for a part by itself. `catalogue()` holds every part, so a program that calls it
// carries them all, with the code that reads them; the browser's frame needs few.

/// What the theme tokens of components mean.
pub(crate) fn theme() -> &'static Value {
    &THEME_PART
}

/// The device profiles, by form factor.
pub(crate) fn profiles() -> &'static BTreeMap<String, Layout> {
    &PROFILES_PART
}

/// The short lists.
pub(crate) fn lists() -> &'static Lists {
    &LISTS_PART
}

/// The words the renderer writes itself.
pub(crate) fn words() -> &'static crate::words::Words {
    &WORDS_PART
}

/// The built-in themes.
pub(crate) fn themes() -> &'static crate::themes::ThemeSet {
    &THEMES_PART
}

/// Each component's colour roles, and the theme's token for each.
#[cfg(feature = "scene")]
pub(crate) fn colour_roles() -> &'static HashMap<String, HashMap<String, String>> {
    static ROLES: LazyLock<HashMap<String, HashMap<String, String>>> = LazyLock::new(|| part!("tokens"));
    &ROLES
}

/// How a look of the app draws its frame, by form factor: [`Experience::wire`] alone.
#[cfg(feature = "scene")]
pub(crate) fn wire(experience: &str) -> Option<&'static Value> {
    static WIRES: LazyLock<HashMap<String, Value>> = LazyLock::new(|| part!("wires"));
    WIRES.get(experience)
}

/// How close together a look of the app sets things: [`Experience::density`] alone, or "" for none it knows.
#[cfg(feature = "scene")]
pub(crate) fn density(experience: &str) -> &'static str {
    static DENSITIES: LazyLock<HashMap<String, String>> = LazyLock::new(|| part!("densities"));
    DENSITIES.get(experience).map_or("", String::as_str)
}

/// The catalogue, without any module's additions (see [`crate::ModuleSet::catalogue`]).
pub fn catalogue() -> &'static Catalogue {
    &CATALOGUE
}

/// An icon by its name.
pub fn icon(name: &str) -> Option<&'static Icon> {
    ICONS.get(name).copied()
}

/// A component by its name.
pub fn component(name: &str) -> Option<&'static ComponentSpec> {
    COMPONENTS.get(name).copied()
}

/// A data source by its name.
pub fn source(name: &str) -> Option<&'static SourceSpec> {
    SOURCES.get(name).copied()
}

/// A card style by its name.
pub fn card_style(name: &str) -> Option<&'static CardStyleSpec> {
    STYLES.get(name).copied()
}

/// A kind of page by its name.
pub fn page_kind(name: &str) -> Option<&'static PageKindSpec> {
    PAGE_KINDS.get(name).copied()
}

impl CommandSpec {
    /// A module's command with no call and no route of its own: its uiCommand runs it.
    pub fn ui_command(&self) -> bool {
        self.call.is_empty() && self.method.is_empty() && self.path.is_empty()
    }
}

/// A command of the server's, by its name.
pub fn command(op: &str) -> Option<&'static CommandSpec> {
    COMMANDS.get(op).copied()
}

include!(concat!(env!("OUT_DIR"), "/stock_pages.rs"));

/// The built-in pages, each read when it is first asked for.
static STOCK_READ: LazyLock<Box<[std::sync::OnceLock<Page>]>> =
    LazyLock::new(|| STOCK_PAGES.iter().map(|_| std::sync::OnceLock::new()).collect());

/// The choices of a command property (Button's op, Notice's dismissOp): the catalogue's commands,
/// pending ones too. The components don't hold them, so that what renders stays small; the
/// validator, the schemas and an editor's catalogue ([`crate::ModuleSet::catalogue`]) ask here.
pub fn command_choices() -> Vec<EnumOption> {
    catalogue().commands.iter().map(|c| EnumOption { value: c.op.clone(), label: c.label.clone(), ..EnumOption::default() }).collect()
}

/// Whether a property of a component takes a command.
pub fn takes_command(p: &PropSpec) -> bool {
    matches!(p.name.as_str(), "op" | "dismissOp") && p.kind == "enum"
}

/// A built-in page by its ID. Only that page is read.
pub fn stock_page(id: &str) -> Option<&'static Page> {
    let i = STOCK_PAGES.iter().position(|(page, _)| *page == id)?;
    Some(
        STOCK_READ[i]
            .get_or_init(|| serde_json::from_slice(&unpack(STOCK_PAGES[i].1)).unwrap_or_else(|e| panic!("the stock page {id}: {e}"))),
    )
}

/// Reads every part of the catalogue and every built-in page now, rather than when each is first
/// used: for what would rather pay once at start (an editor), and for measuring what comes after.
pub fn read_all() {
    let c = catalogue();
    let _ = (&*c.components, &*c.card_styles, &*c.sources, &*c.conditions, &*c.page_kinds, &*c.routes, &*c.commands);
    let _ = (&*c.native_screens, &*c.actions, &*c.shapes, &*c.experiences, &*c.profiles, &*c.theme, &*c.themes, &*c.tv_themes);
    let _ =
        (&*c.remote, &*c.tv_levels, &*c.settings_menu, &*c.stock_pages, &*c.stock_navigation, &*c.presets, &*c.icons, &*c.lists, &*c.words);
    stock_page_ids().for_each(|id| {
        let _ = stock_page(id);
    });
    let _ = (icon(""), component(""), source(""), card_style(""), page_kind(""), command(""), experience(""));
}

/// The IDs of the built-in pages, in the catalogue's order, without reading any of them.
pub fn stock_page_ids() -> impl Iterator<Item = &'static str> {
    STOCK_PAGES.iter().map(|(id, _)| *id)
}

/// A look by its ID.
pub fn experience(id: &str) -> Option<&'static Experience> {
    EXPERIENCES.get(id).copied()
}

impl ComponentSpec {
    /// A property of it by its name.
    pub fn prop(&self, name: &str) -> Option<&PropSpec> {
        self.props.iter().find(|p| p.name == name)
    }

    /// The default of a list property.
    pub(crate) fn default_list(&self, name: &str) -> Vec<String> {
        let texts = |v: &Value| v.as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect());
        self.prop(name).and_then(|p| p.default.as_ref()).and_then(texts).unwrap_or_default()
    }
}

/// The properties a section written from the catalogue starts with: each required one, filled
/// with its default or an example.
pub fn example_props(specs: &[PropSpec]) -> Props {
    let value = |s: &PropSpec| -> Value {
        if let Some(d) = s.default.as_ref().filter(|d| !d.is_null()) {
            return d.clone();
        }
        let first = || s.options.first().map(|o| o.value.clone());
        match s.kind.as_str() {
            "int" => s.min.unwrap_or(1).into(),
            "bool" => false.into(),
            "enum" => first().into(),
            "enumList" => first().into_iter().collect::<Vec<_>>().into(),
            "icon" => "star".into(),
            "route" => "/".into(),
            "image" => "/api/example.png".into(),
            "url" => "https://example.org/".into(),
            "library" | "ref" => "1".into(),
            "section" | "scope" => "example".into(),
            _ => "Example".into(),
        }
    };
    specs.iter().map(|s| (s.name.clone(), value(s))).collect()
}
