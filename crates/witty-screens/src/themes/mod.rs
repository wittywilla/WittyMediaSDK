// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Themes: the colours, corners, type, ten-foot colours, finish and scene every app draws with.
//!
//! A theme is a [`ThemeFile`]: a handful of seed colours, the few colours it sets itself where
//! the rules would give another, its corner radius and what else it changes. Everything else is
//! worked out from those ([`ThemeData`]), the same way on every platform. The fifteen built-in
//! themes are in the catalogue (`catalogue/themes.json`), with the design tables every theme
//! shares; a theme someone made comes as a file in the same shape, made in the theme maker
//! ([`make`]) or uploaded in a package ([`ThemePackage`]). Colours an administrator, a module's
//! scope or a profile lays over a theme are resolved by [`resolve`].

mod colour;
#[cfg(feature = "package")]
mod package;
mod resolve;

pub use colour::{
    CONTRAST_AA, CONTRAST_LINE, ContrastIssue, DERIVED_FROM, Palette, check_contrast, contrast_ratio, derive, is_dark, is_plain_hex,
    normalise_colour,
};
#[cfg(feature = "package")]
pub use package::{
    MAX_FILE_BYTES, MAX_FILES, MAX_UNPACKED_BYTES, MAX_ZIP_BYTES, ThemePackage, built_in_package, content_type, theme_file_path,
};
pub use resolve::{
    Layers, MAX_OVERRIDES, MAX_SCOPES, PersonalColours, Resolved, ThemeWarning, Variant, check_overrides, resolve, valid_scope,
};

use crate::catalogue::{self, catalogue};
use colour::{for_distance, opaque_rgb, same_colour};
pub(crate) use colour::{mix_rgb, readable_on, with_alpha};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

/// Dark or light: which way text and outlines move to stay readable, and which a device that
/// follows its own setting picks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    /// Light text on dark surfaces.
    #[default]
    Dark,
    /// Dark text on light surfaces.
    Light,
}

impl Scheme {
    /// "dark" or "light".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

/// The colours a theme is made from: everything else is worked out from these.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seeds {
    /// The page.
    pub bg: String,
    /// Side menus, panels and dialogs.
    pub bg2: String,
    /// Fields, cards and hovered rows.
    pub bg3: String,
    /// Pressed buttons and scroll bars.
    pub bg4: String,
    /// Main text.
    pub fg: String,
    /// Secondary text.
    pub fg2: String,
    /// Hints and captions.
    pub fg3: String,
    /// Buttons, highlights, progress and what is selected.
    pub accent: String,
    /// Errors and what can't be undone.
    pub danger: String,
    /// What went well.
    pub ok: String,
    /// What needs a look.
    pub warn: String,
}

impl Seeds {
    /// The names of the seed colours.
    pub const NAMES: [&'static str; 11] = ["bg", "bg2", "bg3", "bg4", "fg", "fg2", "fg3", "accent", "danger", "ok", "warn"];

    /// Each seed by its name.
    pub fn each(&self) -> [(&'static str, &str); 11] {
        let s = self;
        [
            ("bg", &s.bg),
            ("bg2", &s.bg2),
            ("bg3", &s.bg3),
            ("bg4", &s.bg4),
            ("fg", &s.fg),
            ("fg2", &s.fg2),
            ("fg3", &s.fg3),
            ("accent", &s.accent),
            ("danger", &s.danger),
            ("ok", &s.ok),
            ("warn", &s.warn),
        ]
        .map(|(k, v)| (k, v.as_str()))
    }
}

/// A theme's typefaces and weights. Sizes are the device's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TypeTokens {
    /// Page titles and headings: families, best first, ending in a generic one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub display: Vec<String>,
    /// Everything else.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body: Vec<String>,
    /// Code.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mono: Vec<String>,
    /// body, medium, strong and heading: 100 to 900.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub weights: BTreeMap<String, u16>,
}

/// A theme's own ten-foot colours. What it leaves out is worked out from its text colour.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TvOwn {
    /// The focus ring on a screen across the room; the text colour when left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ring_color: String,
    /// Body text a step stronger for distance; worked out from the text colour when left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tv_text: String,
    /// How solid the scrim in the page colour behind words over a picture is, above 0 to 1;
    /// 0.8 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hero_scrim: Option<f64>,
}

/// One glass recipe: a top and a bottom fill, an edge and a shadow colour.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Glass {
    /// The top fill.
    pub hi: String,
    /// The bottom fill.
    pub lo: String,
    /// The edge.
    pub edge: String,
    /// The shadow.
    pub shadow: String,
}

/// How a theme finishes surfaces and controls. Renderers draw it at the level the experience's
/// effects say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Finish {
    /// The glass recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glass: Option<Glass>,
    /// A glossy button's five stops: highlight, upper body, lower body, glow and edge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gloss: Vec<String>,
}

/// The background behind the page and under the menu: layers drawn bottom first, places in
/// percent of the window. Each layer is an object whose `type` is `gradient` (`angle` in
/// degrees, `stops` with `at` in percent and `color`), `radial` (a soft light at `x`, `y`, `w`
/// by `h`, `color`, `fade`), `shape` (a `kind` of `circle` or `hill` at `x`, `y` of `size`, with
/// a `color` or `stops`) or `image` (a `file` of the theme's package, with `fit` of `cover` or
/// `contain`). On modest hardware, and with reduced transparency or motion, only the first is
/// drawn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scene {
    /// The layers.
    pub layers: Vec<Value>,
}

/// The colour of a theme's drop shadows and how strong they are: what lifted surfaces cast.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShadowTone {
    /// The colour, opaque.
    pub color: String,
    /// How strong the shadow of panels, menus and dialogs is (elevation 3), 0 to 1.
    pub panel: f64,
    /// How strong the shadow of cards is (elevation 2), 0 to 1.
    pub card: f64,
}

/// A typeface a theme's package carries: its `type` names the family.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontFace {
    /// The family it is one face of.
    pub family: String,
    /// The font file in the package: woff2, woff, ttf or otf.
    pub file: String,
    /// Its weight, 100 to 900; 400 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    /// Whether it is the italic face.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
}

/// A theme as it is written: the built-in ones in the catalogue, and a theme someone made in its
/// package's `theme.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeFile {
    /// Its ID: lower-case letters, digits, dots, dashes and underscores, up to 64. A package may
    /// leave it out: its file's name is used.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// What a menu calls it.
    pub name: String,
    /// What it looks like.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Who made it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    /// Its version.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// Dark or light.
    #[serde(default)]
    pub scheme: Scheme,
    /// The colours it is made from, each `#rrggbb`.
    pub seeds: Seeds,
    /// Colours it sets itself instead of having them worked out, by token name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, String>,
    /// The medium corner, in points: every other corner follows it. 10 when left out.
    #[serde(default = "ten", skip_serializing_if = "is_ten")]
    pub radius: f64,
    /// Corners it sets itself, by part, in points.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shape: BTreeMap<String, f64>,
    /// Its typefaces and weights; what it leaves out is the house type.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub type_tokens: Option<TypeTokens>,
    /// Its ten-foot colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tv: Option<TvOwn>,
    /// Its glass and gloss; worked out from its colours when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<Finish>,
    /// Its background scene; a gradient of its page colours when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Scene>,
    /// Its drop shadows; black when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShadowTone>,
    /// The look of live TV it suggests (`tvThemes`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tv_theme: String,
    /// The typefaces its package carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontFace>,
}

fn ten() -> f64 {
    10.0
}

fn is_ten(v: &f64) -> bool {
    *v == 10.0
}

/// The themes part of the catalogue: the house type and shadow, the design tables every theme
/// shares, and the built-in themes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ThemeSet {
    /// The house type: what a theme that sets none has.
    #[serde(rename = "type")]
    pub type_tokens: TypeTokens,
    /// The house shadow.
    pub shadow: ShadowTone,
    /// The design tables every theme shares: type scale, spacing, layout, elevation, density,
    /// layers, the corner scale, depth, motion, controls, cards, focus, input, navigation, the
    /// ten-foot units, poster tilt and ten-foot adjustments.
    pub design: Value,
    /// The built-in themes, the house theme first.
    pub themes: Vec<ThemeFile>,
}

/// A theme's corners and focus ring, in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // each part is named for what it rounds
pub struct Shape {
    /// The medium corner every other follows.
    pub radius: f64,
    pub card: f64,
    pub button: f64,
    pub field: f64,
    pub row: f64,
    pub thumb: f64,
    pub chip: f64,
    pub badge: f64,
    pub image: f64,
    pub sheet: f64,
    pub dialog: f64,
    /// Fully round, whatever the size.
    pub pill: f64,
    /// The focus ring's width.
    pub focus_width: f64,
    /// The gap between the ring and what it rings.
    pub focus_offset: f64,
    /// How much a focused card grows.
    pub focus_scale: f64,
}

impl Shape {
    /// The parts of a shape, by the names a component's shape token uses.
    pub const PARTS: [&'static str; 15] = [
        "radius",
        "card",
        "button",
        "field",
        "row",
        "thumb",
        "chip",
        "badge",
        "image",
        "sheet",
        "dialog",
        "pill",
        "focusWidth",
        "focusOffset",
        "focusScale",
    ];

    /// Each part by its name.
    pub fn each(&self) -> [(&'static str, f64); 15] {
        let s = self;
        let v = [
            s.radius,
            s.card,
            s.button,
            s.field,
            s.row,
            s.thumb,
            s.chip,
            s.badge,
            s.image,
            s.sheet,
            s.dialog,
            s.pill,
            s.focus_width,
            s.focus_offset,
            s.focus_scale,
        ];
        let mut i = 0;
        Self::PARTS.map(|k| {
            i += 1;
            (k, v[i - 1])
        })
    }

    fn part_mut(&mut self, name: &str) -> Option<&mut f64> {
        Some(match name {
            "radius" => &mut self.radius,
            "card" => &mut self.card,
            "button" => &mut self.button,
            "field" => &mut self.field,
            "row" => &mut self.row,
            "thumb" => &mut self.thumb,
            "chip" => &mut self.chip,
            "badge" => &mut self.badge,
            "image" => &mut self.image,
            "sheet" => &mut self.sheet,
            "dialog" => &mut self.dialog,
            "pill" => &mut self.pill,
            "focusWidth" => &mut self.focus_width,
            "focusOffset" => &mut self.focus_offset,
            "focusScale" => &mut self.focus_scale,
            _ => return None,
        })
    }

    /// The shape worked out from one radius: each part takes its step of the corner scale
    /// (`design.shape`), with the usual focus ring (`design.focus`).
    pub fn for_radius(radius: f64) -> Self {
        let radius = radius.max(0.0);
        let d = design();
        let pill = d["shape"]["pill"].as_f64().unwrap_or(999.0);
        let step = |part: &str| match d["shape"]["roles"][part].as_str() {
            Some("pill") | None => pill,
            Some(s) => round2(radius * d["shape"]["radiusMultiple"][s].as_f64().unwrap_or(1.0)),
        };
        let focus = |k: &str, or: f64| d["focus"][k].as_f64().unwrap_or(or);
        Self {
            radius,
            card: step("card"),
            button: step("button"),
            field: step("field"),
            row: step("row"),
            thumb: step("thumb"),
            chip: step("chip"),
            badge: step("badge"),
            image: step("image"),
            sheet: step("sheet"),
            dialog: step("dialog"),
            pill,
            focus_width: focus("width", 2.0),
            focus_offset: focus("offset", 2.0),
            focus_scale: focus("scale", 1.0),
        }
    }
}

fn round2(f: f64) -> f64 {
    (f * 100.0 + 0.5).floor() / 100.0
}

/// A theme's ten-foot colours, worked out for the palette in use, and the units every ten-foot
/// screen uses (`design.tv`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tv {
    /// The focus ring.
    pub ring_color: String,
    /// How solid the scrim behind words over a picture is, 0 to 1.
    pub hero_scrim: f64,
    /// Body text, a step stronger.
    pub tv_text: String,
    /// The ten-foot units: 1 unit is 1 point on Apple TV at 1920 by 1080, 0.5 dp on Android TV.
    pub units: Value,
}

/// The usual scrim behind words over a picture.
pub const DEFAULT_HERO_SCRIM: f64 = 0.8;

/// One layer of a drop shadow.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowLayer {
    /// How far down, in points.
    pub y: f64,
    /// How soft, in points.
    pub blur: f64,
    /// How strong, 0 to 1.
    pub opacity: f64,
    /// Its colour.
    pub color: String,
}

/// One step of the elevation table: the surface it fills with, the line it takes and its shadow.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElevationStep {
    /// The colour token it fills with.
    pub fill_token: String,
    /// That colour.
    pub fill: String,
    /// The colour token of its line; none for no line.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub line_token: String,
    /// That colour.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub line: String,
    /// Its shadow, bottom layer first; none for no shadow (Apple TV draws none).
    pub shadow: Vec<ShadowLayer>,
}

/// The spacing table, and which step a device starts with.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Density {
    /// The step a device starts with.
    pub default: String,
    /// The step a television starts with.
    pub tv_default: String,
    /// Each step: how much of the usual spacing (`space`) and control size (`control`) it has.
    pub steps: BTreeMap<String, BTreeMap<String, f64>>,
}

/// The four colours that stand for a theme in a list.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// The page.
    pub bg: String,
    /// A raised surface.
    pub surface: String,
    /// Text.
    pub text: String,
    /// The accent.
    pub accent: String,
}

/// What every problem with a theme says, all at once.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}", .0.join("; "))]
pub struct ThemeError(
    /// Each problem.
    pub Vec<String>,
);

impl ThemeError {
    pub(crate) fn one(s: impl Into<String>) -> Self {
        Self(vec![s.into()])
    }
}

/// A theme worked out: every colour, its shape, type, finish and scene.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeData {
    /// The theme as written.
    pub file: ThemeFile,
    /// Whether it is one of the built-in themes.
    pub built_in: bool,
    /// Every colour token, normalised.
    pub colours: Palette,
    /// Its corners and focus ring.
    pub shape: Shape,
    /// Its typefaces and weights, the house type filling what it leaves out.
    pub type_tokens: TypeTokens,
    /// Its glass and gloss, worked out from its colours when it has none.
    pub finish: Finish,
    /// Its background, a gradient of its page colours when it has none.
    pub scene: Scene,
}

/// The themes part of the catalogue.
pub fn theme_set() -> &'static ThemeSet {
    catalogue::themes()
}

/// The design tables every theme shares.
pub fn design() -> &'static Value {
    &theme_set().design
}

/// The colour tokens every theme has (`theme.json` in the catalogue, `colorTokens`).
pub fn colour_tokens() -> Vec<&'static str> {
    catalogue::theme()["colorTokens"].as_array().map(|l| l.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// Whether a name is one of the colour tokens.
pub fn is_colour_token(name: &str) -> bool {
    catalogue::theme()["colorTokens"].as_array().is_some_and(|l| l.iter().any(|t| t == name))
}

static BUILT_IN: LazyLock<HashMap<&'static str, ThemeData>> = LazyLock::new(|| {
    theme_set().themes.iter().map(|f| (f.id.as_str(), ThemeData::work_out(f.clone(), true).expect("a built-in theme is a theme"))).collect()
});

/// A built-in theme, worked out once.
pub fn built_in(id: &str) -> Option<&'static ThemeData> {
    BUILT_IN.get(id)
}

/// The IDs of the built-in themes, the house theme first.
pub fn built_in_ids() -> impl Iterator<Item = &'static str> {
    theme_set().themes.iter().map(|t| t.id.as_str())
}

/// Whether an ID is a built-in theme's: those can't be removed or replaced.
pub fn is_built_in(id: &str) -> bool {
    theme_set().themes.iter().any(|t| t.id == id)
}

/// The house theme.
pub const DEFAULT_THEME: &str = "default";

/// The automatic theme: dark or light as the device is.
pub const AUTO_THEME: &str = "auto";

/// The built-in themes the automatic theme is, dark and light.
pub const AUTO_LOOKS: [(Scheme, &str); 2] = [(Scheme::Dark, "default"), (Scheme::Light, "light")];

/// The pattern of a theme's ID.
pub fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(c))
}

/// The scene layer kinds.
const LAYER_KINDS: [&str; 4] = ["gradient", "radial", "shape", "image"];

/// What a theme may hold, at most.
const MOST_LAYERS: usize = 32;
const MOST_FONTS: usize = 32;
const MOST_FAMILIES: usize = 16;
const LONGEST_NAME: usize = 80;
const LONGEST_TEXT: usize = 400;

/// The words of a name with what isn't printable taken out.
fn tidy(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ThemeFile {
    /// Everything wrong with it, at once. `files` are the files of its package, which its scene
    /// and fonts may name; a theme without a package names none.
    pub fn check(&self, files: &BTreeSet<String>) -> Result<(), ThemeError> {
        let mut bad = Vec::new();
        if !self.id.is_empty() && !valid_id(&self.id) {
            bad.push(format!("id {:?}: lower-case letters, digits, dots, dashes and underscores, up to 64", self.id));
        }
        if tidy(&self.name).is_empty() || self.name.chars().count() > LONGEST_NAME || self.name.chars().any(char::is_control) {
            bad.push(format!("name: up to {LONGEST_NAME} printable characters, and not empty"));
        }
        for (field, text, most) in
            [("description", &self.description, LONGEST_TEXT), ("author", &self.author, LONGEST_NAME), ("version", &self.version, 32)]
        {
            if text.chars().count() > most || text.chars().any(char::is_control) {
                bad.push(format!("{field}: up to {most} printable characters"));
            }
        }
        for (k, v) in self.seeds.each() {
            if !is_plain_hex(v) {
                bad.push(format!("seeds.{k}: a colour like #336699"));
            }
        }
        if self.overrides.len() > MAX_OVERRIDES {
            bad.push(format!("overrides: at most {MAX_OVERRIDES}"));
        }
        for (k, v) in &self.overrides {
            if Seeds::NAMES.contains(&k.as_str()) {
                bad.push(format!("overrides.{k}: a seed; set it in seeds"));
            } else if !is_colour_token(k) {
                bad.push(format!("overrides.{k}: not a colour token themes have ({})", colour_tokens().join(", ")));
            } else if normalise_colour(v).is_none() {
                bad.push(format!("overrides.{k}: not a colour (#rrggbb, #rrggbbaa, rgb() or rgba())"));
            }
        }
        if !(0.0..=48.0).contains(&self.radius) {
            bad.push("radius: 0 to 48 points".into());
        }
        for (k, v) in &self.shape {
            if !Shape::PARTS.contains(&k.as_str()) {
                bad.push(format!("shape.{k}: not a part of a shape ({})", Shape::PARTS.join(", ")));
            } else if !(0.0..=999.0).contains(v) {
                bad.push(format!("shape.{k}: 0 to 999 points"));
            }
        }
        if let Some(t) = &self.type_tokens {
            for (k, l) in [("display", &t.display), ("body", &t.body), ("mono", &t.mono)] {
                let fine =
                    |f: &String| !f.trim().is_empty() && f.len() <= 64 && !f.chars().any(|c| c.is_control() || "\"';{}<>\\".contains(c));
                if l.len() > MOST_FAMILIES || !l.iter().all(fine) {
                    bad.push(format!("type.{k}: up to {MOST_FAMILIES} family names of up to 64 characters, without quotes or punctuation"));
                }
            }
            for (k, w) in &t.weights {
                if !["body", "medium", "strong", "heading"].contains(&k.as_str()) || !(100..=900).contains(w) {
                    bad.push(format!("type.weights.{k}: body, medium, strong or heading, 100 to 900"));
                }
            }
        }
        if let Some(tv) = &self.tv {
            for (k, c) in [("ringColor", &tv.ring_color), ("tvText", &tv.tv_text)] {
                if !c.is_empty() && opaque_rgb(c).is_none() {
                    bad.push(format!("tv.{k}: an opaque colour"));
                }
            }
            if tv.hero_scrim.is_some_and(|s| s.is_nan() || s <= 0.0 || s > 1.0) {
                bad.push("tv.heroScrim: above 0, up to 1".into());
            }
        }
        if let Some(f) = &self.finish {
            if let Some(g) = &f.glass {
                for (k, c) in [("hi", &g.hi), ("lo", &g.lo), ("edge", &g.edge), ("shadow", &g.shadow)] {
                    if normalise_colour(c).is_none() {
                        bad.push(format!("finish.glass.{k}: a colour"));
                    }
                }
            }
            if !f.gloss.is_empty() && (f.gloss.len() != 5 || f.gloss.iter().any(|c| normalise_colour(c).is_none())) {
                bad.push("finish.gloss: five colours: highlight, upper body, lower body, glow and edge".into());
            }
        }
        if let Some(s) = &self.scene {
            if s.layers.len() > MOST_LAYERS {
                bad.push(format!("scene.layers: at most {MOST_LAYERS}"));
            }
            for (i, l) in s.layers.iter().enumerate() {
                check_layer(i, l, files, &mut bad);
            }
        }
        if let Some(s) = &self.shadow
            && (opaque_rgb(&s.color).is_none() || !(0.0..=1.0).contains(&s.panel) || !(0.0..=1.0).contains(&s.card))
        {
            bad.push("shadow: an opaque color, and panel and card from 0 to 1".into());
        }
        if !self.tv_theme.is_empty()
            && !catalogue().tv_themes.as_array().is_some_and(|l| l.iter().any(|t| t["id"] == self.tv_theme.as_str()))
        {
            bad.push(format!("tvTheme {:?}: not a look of live TV", self.tv_theme));
        }
        if self.fonts.len() > MOST_FONTS {
            bad.push(format!("fonts: at most {MOST_FONTS}"));
        }
        for (i, f) in self.fonts.iter().enumerate() {
            let font = [".woff2", ".woff", ".ttf", ".otf"].iter().any(|e| f.file.to_ascii_lowercase().ends_with(e));
            if !font || !files.contains(&f.file) {
                bad.push(format!("fonts[{i}].file {:?}: a woff2, woff, ttf or otf file in the package", f.file));
            }
            if tidy(&f.family).is_empty() || f.family.len() > 64 || f.weight.is_some_and(|w| !(100..=900).contains(&w)) {
                bad.push(format!("fonts[{i}]: a family of up to 64 characters, and a weight of 100 to 900"));
            }
        }
        if bad.is_empty() { Ok(()) } else { Err(ThemeError(bad)) }
    }

    /// Every colour, worked out from its seeds and what it sets itself.
    pub fn palette(&self) -> Palette {
        let mut own: Palette = self.seeds.each().iter().filter_map(|(k, v)| Some(((*k).into(), normalise_colour(v)?))).collect();
        own.extend(self.overrides.iter().filter_map(|(k, v)| Some((k.clone(), normalise_colour(v)?))));
        let mut pal = derive(&Palette::new(), &own);
        let overlay = if self.scheme == Scheme::Dark { "#00000099" } else { "#14182073" };
        for (k, v) in [("onImage", "#FFFFFF"), ("scrim", "#000000AD"), ("overlay", overlay)] {
            pal.entry(k.into()).or_insert_with(|| v.into());
        }
        pal
    }
}

fn check_layer(i: usize, l: &Value, files: &BTreeSet<String>, bad: &mut Vec<String>) {
    let at = format!("scene.layers[{i}]");
    let Some(m) = l.as_object() else {
        bad.push(format!("{at}: an object"));
        return;
    };
    let kind = m.get("type").and_then(Value::as_str).unwrap_or("");
    if !LAYER_KINDS.contains(&kind) {
        bad.push(format!("{at}.type: one of {}", LAYER_KINDS.join(", ")));
    }
    let colour_ok = |v: &Value| v.as_str().is_some_and(|c| normalise_colour(c).is_some());
    for (k, v) in m {
        let fine = match k.as_str() {
            "type" => true,
            "color" => colour_ok(v),
            "stops" => v.as_array().is_some_and(|s| {
                s.len() <= 16 && s.iter().all(|s| s["at"].as_f64().is_some_and(|a| (0.0..=100.0).contains(&a)) && colour_ok(&s["color"]))
            }),
            "angle" => v.as_f64().is_some_and(|a| (-360.0..=360.0).contains(&a)),
            "x" | "y" | "w" | "h" | "size" | "fade" => v.as_f64().is_some_and(|a| (-100.0..=200.0).contains(&a)),
            "kind" => v == "circle" || v == "hill",
            "fit" => v == "cover" || v == "contain",
            "file" => v.as_str().is_some_and(|f| files.contains(f) && is_image(f)),
            "opacity" => v.as_f64().is_some_and(|a| (0.0..=1.0).contains(&a)),
            _ => false,
        };
        if !fine {
            bad.push(format!("{at}.{k}: {}", layer_help(k)));
        }
    }
    if kind == "image" && !m.contains_key("file") {
        bad.push(format!("{at}.file: an image layer names a picture in the package"));
    }
}

fn layer_help(k: &str) -> &'static str {
    match k {
        "color" => "a colour",
        "stops" => "up to 16 stops, each with at (0 to 100) and a color",
        "angle" => "degrees, -360 to 360",
        "x" | "y" | "w" | "h" | "size" | "fade" => "percent, -100 to 200",
        "kind" => "circle or hill",
        "fit" => "cover or contain",
        "file" => "a picture in the package",
        "opacity" => "0 to 1",
        _ => "not something a layer has",
    }
}

pub(crate) fn is_image(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif", ".svg"].iter().any(|e| n.ends_with(e))
}

/// The house type, each part filled.
pub fn default_type() -> TypeTokens {
    theme_set().type_tokens.clone()
}

fn fill_type(own: Option<&TypeTokens>) -> TypeTokens {
    let d = default_type();
    let Some(t) = own else { return d };
    let body = if t.body.is_empty() { d.body.clone() } else { t.body.clone() };
    let display = if t.display.is_empty() { body.clone() } else { t.display.clone() };
    let mono = if t.mono.is_empty() { d.mono.clone() } else { t.mono.clone() };
    let mut weights = d.weights;
    weights.extend(t.weights.iter().filter(|(_, w)| (100..=900).contains(*w)).map(|(k, w)| (k.clone(), *w)));
    TypeTokens { display, body, mono, weights }
}

impl ThemeData {
    /// Works a theme out, once it is checked.
    pub fn work_out(file: ThemeFile, built_in: bool) -> Result<Self, ThemeError> {
        file.check(&file.fonts.iter().map(|f| f.file.clone()).chain(scene_files(&file)).collect())?;
        Ok(Self::of(file, built_in))
    }

    /// Works out a theme that is known to be good.
    pub(crate) fn of(file: ThemeFile, built_in: bool) -> Self {
        let colours = file.palette();
        let mut shape = Shape::for_radius(file.radius);
        for (k, v) in &file.shape {
            if let Some(p) = shape.part_mut(k) {
                *p = *v;
            }
        }
        let type_tokens = fill_type(file.type_tokens.as_ref());
        let mut finish = file.finish.clone().unwrap_or_default();
        if finish.glass.is_none() {
            let [hi, lo, edge, shadow] = match file.scheme {
                Scheme::Dark => ["rgba(255,255,255,.22)", "rgba(255,255,255,.08)", "rgba(255,255,255,.38)", "rgba(0,0,0,.4)"],
                Scheme::Light => ["rgba(255,255,255,.9)", "rgba(255,255,255,.5)", "#ffffff", "rgba(20,120,200,.25)"],
            }
            .map(String::from);
            finish.glass = Some(Glass { hi, lo, edge, shadow });
        }
        let accent = colours["accent"].clone();
        if finish.gloss.is_empty() {
            let m = |to: &str, t: f64| mix_rgb(&accent, to, t).unwrap_or_else(|| accent.clone());
            finish.gloss = vec![m("#FFFFFF", 0.5), accent.clone(), m("#000000", 0.15), m("#FFFFFF", 0.2), m("#000000", 0.3)];
        }
        let mut scene = file.scene.clone().unwrap_or_default();
        if scene.layers.is_empty() {
            scene.layers = vec![json!({"type": "gradient", "angle": 180, "stops": [
                {"at": 0, "color": file.seeds.bg}, {"at": 100, "color": file.seeds.bg2}]})];
        }
        Self { file, built_in, colours, shape, type_tokens, finish, scene }
    }

    /// Its ID.
    pub fn id(&self) -> &str {
        &self.file.id
    }

    /// Its ten-foot colours for a palette laid over it (`tokens`): its own where the text colour
    /// is still its own, worked out again where an override changed it.
    pub fn tv_for(&self, tokens: &Palette) -> Tv {
        let own = self.file.tv.clone().unwrap_or_default();
        let fg = tokens.get("fg").cloned().unwrap_or_default();
        let same = same_colour(&fg, &self.colours["fg"]);
        let ring_color = if own.ring_color.is_empty() || !same { fg.clone() } else { own.ring_color };
        let tv_text =
            if own.tv_text.is_empty() || !same { for_distance(&fg, tokens.get("bg").map_or("", String::as_str)) } else { own.tv_text };
        let hero_scrim = own.hero_scrim.filter(|s| *s > 0.0 && *s <= 1.0).unwrap_or(DEFAULT_HERO_SCRIM);
        Tv { ring_color, hero_scrim, tv_text, units: design()["tv"].clone() }
    }

    /// The elevation table resolved against a palette, with this theme's shadows.
    pub fn elevation_for(&self, tokens: &Palette) -> BTreeMap<String, ElevationStep> {
        let tone = self.file.shadow.clone().unwrap_or_else(|| theme_set().shadow.clone());
        let mut out = BTreeMap::new();
        for (k, e) in design()["elevation"].as_object().into_iter().flatten() {
            let fill_token = e["fill"].as_str().unwrap_or("").to_owned();
            let line_token = e["line"].as_str().unwrap_or("").to_owned();
            let strength = match k.as_str() {
                "2" => Some(tone.card),
                "3" => Some(tone.panel),
                _ => None,
            };
            let shadow = e["shadow"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| ShadowLayer {
                    y: s["y"].as_f64().unwrap_or(0.0),
                    blur: s["blur"].as_f64().unwrap_or(0.0),
                    opacity: strength.unwrap_or_else(|| s["opacity"].as_f64().unwrap_or(0.0)),
                    color: normalise_colour(&tone.color).unwrap_or_else(|| "#000000".into()),
                })
                .collect();
            let colour = |t: &str| tokens.get(t).cloned().unwrap_or_default();
            out.insert(k.clone(), ElevationStep { fill: colour(&fill_token), line: colour(&line_token), fill_token, line_token, shadow });
        }
        out
    }

    /// The four colours that stand for it in a list.
    pub fn preview(&self) -> Preview {
        let c = |k: &str| self.colours[k].clone();
        Preview { bg: c("bg"), surface: c("bg3"), text: c("fg"), accent: c("accent") }
    }

    /// Text that would be hard to read in it.
    pub fn warnings(&self) -> Vec<ContrastIssue> {
        check_contrast(&self.colours, None)
    }

    /// What a theme list shows of it. `size` and `modified` (seconds since 1970) are its
    /// package's, for an installed theme.
    pub fn meta(&self, size: u64, modified: i64) -> ThemeMeta {
        let f = &self.file;
        ThemeMeta {
            id: f.id.clone(),
            name: f.name.clone(),
            description: f.description.clone(),
            author: f.author.clone(),
            version: f.version.clone(),
            scheme: f.scheme,
            builtin: self.built_in,
            colors: self.colours.clone(),
            radius: f.radius,
            shape: self.shape,
            type_tokens: self.type_tokens.clone(),
            tv: self.tv_for(&self.colours),
            finish: self.finish.clone(),
            scene: self.scene.clone(),
            preview: self.preview(),
            fonts: f.fonts.clone(),
            size,
            mod_time: modified,
        }
    }

    /// Its colour, shape and type tokens as data, for apps that are not browsers.
    pub fn tokens(&self) -> ThemeTokens {
        ThemeTokens {
            id: self.file.id.clone(),
            name: self.file.name.clone(),
            scheme: self.file.scheme,
            colors: self.colours.clone(),
            shape: self.shape,
            type_tokens: self.type_tokens.clone(),
            fonts: self.file.fonts.clone(),
        }
    }
}

fn scene_files(f: &ThemeFile) -> Vec<String> {
    f.scene.iter().flat_map(|s| &s.layers).filter_map(|l| l["file"].as_str().map(str::to_owned)).collect()
}

/// One theme as a list of themes shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // as in ThemeData and ThemeFile
pub struct ThemeMeta {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    pub scheme: Scheme,
    pub builtin: bool,
    pub colors: Palette,
    pub radius: f64,
    pub shape: Shape,
    #[serde(rename = "type")]
    pub type_tokens: TypeTokens,
    pub tv: Tv,
    pub finish: Finish,
    pub scene: Scene,
    pub preview: Preview,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontFace>,
    /// Its package's size in bytes; 0 for a built-in theme.
    pub size: u64,
    /// When its package last changed, in seconds since 1970; 0 for a built-in theme.
    pub mod_time: i64,
}

/// A theme's tokens, for apps that are not browsers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // as in ThemeData
pub struct ThemeTokens {
    pub id: String,
    pub name: String,
    pub scheme: Scheme,
    pub colors: Palette,
    pub shape: Shape,
    #[serde(rename = "type")]
    pub type_tokens: TypeTokens,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontFace>,
}

/// Every theme there is: the built-in ones and those installed, the house theme first, then the
/// other built-in ones, then the rest by name. An installed theme someone made under a built-in
/// one's ID stands in its place.
pub fn list(installed: Vec<ThemeMeta>) -> Vec<ThemeMeta> {
    let mine: BTreeSet<String> = installed.iter().map(|m| m.id.clone()).collect();
    let mut out: Vec<ThemeMeta> =
        built_in_ids().filter(|id| !mine.contains(*id)).filter_map(built_in).map(|t| t.meta(0, 0)).chain(installed).collect();
    out.sort_by(|a, b| {
        (b.id == DEFAULT_THEME)
            .cmp(&(a.id == DEFAULT_THEME))
            .then(b.builtin.cmp(&a.builtin))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// The density table.
pub fn density() -> Density {
    let d = &design()["density"];
    let text = |k: &str| d[k].as_str().unwrap_or("comfortable").to_owned();
    let steps = d["steps"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.as_object().into_iter().flatten().filter_map(|(a, b)| Some((a.clone(), b.as_f64()?))).collect()))
        .collect();
    Density { default: text("default"), tv_default: text("tvDefault"), steps }
}

/// A theme made in the theme maker: its name, dark or light, its seeds, what it sets itself and
/// its corners.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Made {
    /// Up to 40 characters.
    pub name: String,
    /// Dark or light.
    pub scheme: Scheme,
    /// The colours it is made from, each `#rrggbb`.
    pub seeds: Seeds,
    /// Colours it sets itself, each `#rrggbb`: accentHover, accentFg, accentText, controlLine
    /// and the like. What it leaves out is worked out.
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
    /// The medium corner, 0 to 24 points.
    pub radius: f64,
}

/// The longest name the theme maker takes.
pub const MADE_NAME: usize = 40;

/// The most the theme maker rounds a corner.
pub const MADE_RADIUS: f64 = 24.0;

/// A theme made in the theme maker, as a theme file: ID `custom-` and its name, its author the
/// app. Only plain `#rrggbb` colours get through.
pub fn make(m: &Made) -> Result<ThemeFile, ThemeError> {
    let name = tidy(&m.name);
    let mut bad = Vec::new();
    if name.is_empty() || name.chars().count() > MADE_NAME {
        bad.push(format!("a name of up to {MADE_NAME} characters is required"));
    }
    if !(0.0..=MADE_RADIUS).contains(&m.radius) {
        bad.push(format!("corners are 0 to {MADE_RADIUS} points"));
    }
    for (k, v) in m.seeds.each().into_iter().chain(m.overrides.iter().map(|(k, v)| (k.as_str(), v.as_str()))) {
        if !is_plain_hex(v) {
            bad.push(format!("{k} needs to be a colour like #336699"));
        }
    }
    if !bad.is_empty() {
        return Err(ThemeError(bad));
    }
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut id = format!("custom-{}", slug.trim_matches('-'));
    if id == "custom-" {
        id = "custom-theme".into();
    }
    id.truncate(64);
    let id = id.trim_end_matches('-').to_owned();
    let file = ThemeFile {
        id,
        name,
        author: "Made in the app".into(),
        scheme: m.scheme,
        seeds: m.seeds.clone(),
        overrides: m.overrides.clone(),
        radius: m.radius,
        ..ThemeFile::default()
    };
    file.check(&BTreeSet::new())?;
    Ok(file)
}

/// What a store of installed themes keeps of each, worked out once: while its package's size and
/// time are the same it is not read again. At most [`MEMO_SIZE`] are kept; past that the store
/// starts again.
#[derive(Debug, Default)]
pub struct ThemeMemo {
    kept: Mutex<HashMap<String, Kept>>,
}

/// A kept theme: its package's size and time, and the theme.
type Kept = (u64, i64, Arc<ThemeData>);

/// The most themes a [`ThemeMemo`] keeps.
pub const MEMO_SIZE: usize = 256;

impl ThemeMemo {
    /// A new, empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The theme kept for a package of this size and time, or the one `read` gives, kept.
    pub fn get_or_read<E>(
        &self,
        id: &str,
        size: u64,
        modified: i64,
        read: impl FnOnce() -> Result<ThemeData, E>,
    ) -> Result<Arc<ThemeData>, E> {
        if let Some((s, m, t)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).get(id)
            && *s == size
            && *m == modified
        {
            return Ok(t.clone());
        }
        let t = Arc::new(read()?);
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if kept.len() >= MEMO_SIZE && !kept.contains_key(id) {
            kept.clear();
        }
        kept.insert(id.into(), (size, modified, t.clone()));
        Ok(t)
    }

    /// Forgets a theme: it was removed.
    pub fn forget(&self, id: &str) {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// How many are kept.
    pub fn len(&self) -> usize {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Whether none are.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(feature = "scene")]
impl crate::scene::Theme {
    /// A built-in theme by its ID.
    pub fn named(id: &str) -> Option<Self> {
        built_in(id).map(Self::of)
    }

    /// A theme someone made: its seeds and what it sets itself, checked, with everything else
    /// worked out.
    pub fn derive(file: &ThemeFile) -> Result<Self, ThemeError> {
        file.check(&file.fonts.iter().map(|f| f.file.clone()).chain(scene_files(file)).collect())?;
        Ok(Self::of(&ThemeData::of(file.clone(), false)))
    }

    /// What a page is drawn with out of a worked-out theme.
    pub fn of(t: &ThemeData) -> Self {
        use crate::scene::Colour;
        let colours = t.colours.iter().filter_map(|(k, v)| Some((k.clone(), Colour::parse(v)?))).collect();
        Self {
            roles: crate::scene::roles_of(&colours),
            colours,
            shape: t.shape.each().iter().map(|(k, v)| ((*k).to_owned(), *v as f32)).collect(),
            weights: t.type_tokens.weights.clone(),
            families: [None; 2],
        }
    }
}
