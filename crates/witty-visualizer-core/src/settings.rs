// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The settings model. Settings come back from a server and from storage, so they are read
//! with care: a bad value is reset to its default, a number is clamped into its range.
//!
//! The same fields arrive from the module's settings form, whose choices are strings and
//! whose amounts are percentages (`intensityPct`, `sensitivityPct`, `speedPct`); both forms
//! are read. Any serde format works: [`Settings`] reads whatever shape it is given through
//! [`Loose`].

use crate::budget::SCALE_CHOICES;
use crate::cycle::CYCLE_CHOICES;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use std::fmt;

/// What the module's `effect` setting says when the effect is one of someone's own. No effect
/// has this id.
pub const OWN_EFFECT: &str = "own";
/// The longest effect id.
pub const MAX_ID_LEN: usize = 40;
/// The most favourites.
pub const MAX_FAVOURITES: usize = 64;

/// Calm mode: slower, softer, no lively effects, stricter flash limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Calm {
    /// Follows the device's reduce-motion setting (-1).
    #[default]
    Device,
    /// Off (0).
    Off,
    /// On (1).
    On,
}

impl Calm {
    /// -1 device, 0 off, 1 on; any other number is clamped into that range.
    pub fn from_int(v: i64) -> Self {
        match v.clamp(-1, 1) {
            -1 => Self::Device,
            0 => Self::Off,
            _ => Self::On,
        }
    }

    /// -1 device, 0 off, 1 on.
    pub fn as_int(self) -> i32 {
        match self {
            Self::Device => -1,
            Self::Off => 0,
            Self::On => 1,
        }
    }

    /// Whether calm applies, given what the device says.
    pub fn resolve(self, device_wants_less_motion: bool) -> bool {
        match self {
            Self::Device => device_wants_less_motion,
            Self::Off => false,
            Self::On => true,
        }
    }
}

// Stored as null (device), false or true, as the web version keeps it.
impl Serialize for Calm {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Device => s.serialize_none(),
            Self::Off => s.serialize_bool(false),
            Self::On => s.serialize_bool(true),
        }
    }
}

/// Which colours the effects use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    /// The effects' own colour families.
    #[default]
    Effect,
    /// The theme's accent.
    Theme,
}

/// Everything someone can set.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Has read the notice about flashing.
    pub notice: bool,
    /// Shows with the full player.
    pub on: bool,
    /// The last effect, or a pinned one when cycling is off.
    pub effect: Option<String>,
    /// That effect is one of someone's own. The module's settings page only knows its own, so
    /// the id is then kept by the player ([`PlayerValues::own_effect`]).
    pub own: bool,
    /// Random order.
    pub random: bool,
    /// Seconds between effects; 0 stays on one.
    pub cycle_sec: u32,
    /// Up to [`MAX_FAVOURITES`] effect ids.
    pub favourites: Vec<String>,
    /// Only the favourites are in the running.
    pub favourites_only: bool,
    /// How strongly it reacts, 0.3 to 1.5.
    pub intensity: f64,
    /// How easily it hears the music, 0.25 to 2.
    pub sensitivity: f64,
    /// Calm mode.
    pub calm: Calm,
    /// 0 adapts by itself; otherwise the share of full resolution (one of [`SCALE_CHOICES`]).
    pub scale: f64,
    /// Show the frame rate and resolution.
    pub stats: bool,
    /// How fast the effects move, 0.5 to 2.
    pub speed: f64,
    /// The effects' own colours or the theme's accent.
    pub colour: Colour,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notice: false,
            on: false,
            effect: None,
            own: false,
            random: true,
            cycle_sec: 0,
            favourites: vec![],
            favourites_only: false,
            intensity: 1.0,
            sensitivity: 1.0,
            calm: Calm::Device,
            scale: 0.0,
            stats: false,
            speed: 1.0,
            colour: Colour::Effect,
        }
    }
}

/// Any value a settings file or a form might hold, whatever format it came in.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Loose {
    /// Nothing.
    #[default]
    Null,
    /// A yes or no.
    Bool(bool),
    /// A number.
    Num(f64),
    /// Text.
    Str(String),
    /// A list.
    List(Vec<Loose>),
    /// Named values, in order; the last of a repeated name counts.
    Map(Vec<(String, Loose)>),
}

impl Loose {
    fn get(&self, key: &str) -> Option<&Loose> {
        match self {
            Self::Map(m) => m.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct LooseVisitor;

impl<'de> Visitor<'de> for LooseVisitor {
    type Value = Loose;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("any value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Loose, E> {
        Ok(Loose::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Loose, E> {
        Ok(Loose::Num(v as f64))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Loose, E> {
        Ok(Loose::Num(v as f64))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Loose, E> {
        Ok(Loose::Num(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Loose, E> {
        Ok(Loose::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Loose, E> {
        Ok(Loose::Str(v))
    }
    fn visit_unit<E>(self) -> Result<Loose, E> {
        Ok(Loose::Null)
    }
    fn visit_none<E>(self) -> Result<Loose, E> {
        Ok(Loose::Null)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Loose, D::Error> {
        Loose::deserialize(d)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Loose, A::Error> {
        let mut out = vec![];
        while let Some(v) = seq.next_element()? {
            out.push(v);
        }
        Ok(Loose::List(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Loose, A::Error> {
        let mut out = vec![];
        while let Some(k) = map.next_key::<String>()? {
            out.push((k, map.next_value()?));
        }
        Ok(Loose::Map(out))
    }
}

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(LooseVisitor)
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Loose::deserialize(d).map(|v| normalize_settings(&v)).map_err(de::Error::custom)
    }
}

fn in_range(v: Option<&Loose>, lo: f64, hi: f64, fallback: f64) -> f64 {
    match v {
        Some(Loose::Num(n)) if n.is_finite() => n.clamp(lo, hi),
        _ => fallback,
    }
}

/// A number, or a string holding one (the form's choices are strings).
fn num(v: Option<&Loose>) -> Option<f64> {
    match v {
        Some(Loose::Num(n)) => Some(*n),
        Some(Loose::Str(s)) => {
            let t = s.trim();
            if t.is_empty() { None } else { t.parse::<f64>().ok().filter(|n| n.is_finite()) }
        }
        _ => None,
    }
}

fn short_text(v: &Loose) -> Option<&str> {
    match v {
        Loose::Str(s) if s.encode_utf16().count() <= MAX_ID_LEN => Some(s),
        _ => None,
    }
}

/// Reads settings from anything, resetting what is bad to its default.
///
/// - `calm` is `true`/`false`, `"on"`/`"off"`, or a number as the desktop stores it
///   (-1, 0, 1; others clamped); anything else, such as `"system"`, follows the device.
/// - `intensityPct`, `sensitivityPct` and `speedPct` (numbers) win over `intensity`,
///   `sensitivity` and `speed`.
/// - `effect` longer than 40 characters is dropped; [`OWN_EFFECT`] stands for the one in
///   `ownEffect`. `favourites` keeps strings of up to 40, at most 64.
pub fn normalize_settings(v: &Loose) -> Settings {
    let d = Settings::default();
    let get = |k: &str| v.get(k);
    let pct = |k: &str| match get(k) {
        Some(Loose::Num(n)) => Some(Loose::Num(n / 100.0)),
        _ => None,
    };
    let pick = |pct_key: &str, key: &str, lo: f64, hi: f64, fallback: f64| {
        let p = pct(pct_key);
        in_range(p.as_ref().or(get(key)), lo, hi, fallback)
    };
    let calm = match get("calm") {
        Some(Loose::Bool(true)) => Calm::On,
        Some(Loose::Bool(false)) => Calm::Off,
        Some(Loose::Str(s)) if s == "on" => Calm::On,
        Some(Loose::Str(s)) if s == "off" => Calm::Off,
        Some(Loose::Num(n)) if n.is_finite() => Calm::from_int(n.trunc() as i64),
        _ => Calm::Device,
    };
    let is_true = |k: &str| matches!(get(k), Some(Loose::Bool(true)));
    let text = |k: &str| get(k).and_then(short_text);
    // The module's page says "own" for one of someone's own; the player says which.
    let (effect, own) = match text("effect") {
        Some(OWN_EFFECT) => match text("ownEffect") {
            Some(id) => (Some(id), true),
            None => (None, false),
        },
        id => (id, id.is_some() && is_true("own")),
    };
    Settings {
        notice: is_true("notice"),
        on: is_true("on"),
        effect: effect.map(str::to_owned).or(d.effect),
        own,
        random: match get("random") {
            Some(Loose::Bool(b)) => *b,
            _ => d.random,
        },
        cycle_sec: num(get("cycleSec")).and_then(|n| CYCLE_CHOICES.iter().copied().find(|c| f64::from(*c) == n)).unwrap_or(d.cycle_sec),
        favourites: match get("favourites") {
            Some(Loose::List(l)) => l.iter().filter_map(short_text).take(MAX_FAVOURITES).map(str::to_owned).collect(),
            _ => vec![],
        },
        favourites_only: is_true("favouritesOnly"),
        intensity: pick("intensityPct", "intensity", 0.3, 1.5, d.intensity),
        sensitivity: pick("sensitivityPct", "sensitivity", 0.25, 2.0, d.sensitivity),
        calm,
        scale: num(get("scale")).and_then(|n| SCALE_CHOICES.iter().copied().find(|c| *c == n)).unwrap_or(d.scale),
        stats: is_true("stats"),
        speed: pick("speedPct", "speed", 0.5, 2.0, d.speed),
        colour: if matches!(get("colour"), Some(Loose::Str(s)) if s == "theme") { Colour::Theme } else { Colour::Effect },
    }
}

impl Settings {
    /// [`normalize_settings`].
    pub fn from_loose(v: &Loose) -> Self {
        normalize_settings(v)
    }

    /// The fields in the form the module's settings rows hold them: what an app saves through
    /// the module settings route when a choice is made in the visualizer itself.
    pub fn module_setting_values(&self) -> ModuleSettingValues {
        module_setting_values(self)
    }
}

/// What isn't a row of the module's settings page: what the player itself keeps for a person.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerValues {
    /// Has read the notice about flashing.
    pub notice: bool,
    /// Shows with the full player.
    pub on: bool,
    /// Favourite effects.
    pub favourites: Vec<String>,
    /// The effect of their own that was shown last.
    pub own_effect: Option<String>,
}

impl Settings {
    /// What the player keeps beside the module's own settings.
    pub fn player_values(&self) -> PlayerValues {
        let own_effect = self.effect.clone().filter(|_| self.own);
        PlayerValues { notice: self.notice, on: self.on, favourites: self.favourites.clone(), own_effect }
    }
}

/// The module's settings rows: choices as strings, amounts as whole percentages.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleSettingValues {
    /// The effect id (`skyline` when none is set).
    pub effect: String,
    /// Random order.
    pub random: bool,
    /// Seconds, as text.
    pub cycle_sec: String,
    /// Only favourites.
    pub favourites_only: bool,
    /// `system`, `on` or `off`.
    pub calm: String,
    /// Intensity in percent.
    pub intensity_pct: i64,
    /// Sensitivity in percent.
    pub sensitivity_pct: i64,
    /// The resolution share, as text.
    pub scale: String,
    /// Show the stats.
    pub stats: bool,
    /// Speed in percent.
    pub speed_pct: i64,
    /// `effect` or `theme`.
    pub colour: Colour,
}

/// See [`Settings::module_setting_values`].
pub fn module_setting_values(s: &Settings) -> ModuleSettingValues {
    ModuleSettingValues {
        effect: if s.own { OWN_EFFECT.into() } else { s.effect.clone().unwrap_or_else(|| "skyline".into()) },
        random: s.random,
        cycle_sec: s.cycle_sec.to_string(),
        favourites_only: s.favourites_only,
        calm: match s.calm {
            Calm::Device => "system",
            Calm::On => "on",
            Calm::Off => "off",
        }
        .into(),
        intensity_pct: (s.intensity * 100.0).round() as i64,
        sensitivity_pct: (s.sensitivity * 100.0).round() as i64,
        scale: s.scale.to_string(),
        stats: s.stats,
        speed_pct: (s.speed * 100.0).round() as i64,
        colour: s.colour,
    }
}
