// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One theme for one profile: the theme, the administrator's colours for everyone, each module
//! scope's colours, and the profile's own, laid over each other in that order. Each layer brings
//! the colours worked out from it ([`derive`]), so a layer that sets only the accent gets a hover,
//! tints and a focus ring to match. Text a layer makes hard to read is reported with the layer
//! that did it.

use super::colour::{ContrastIssue, Palette, check_contrast, derive, normalise_colour};
use super::{
    AUTO_LOOKS, AUTO_THEME, DEFAULT_THEME, Density, ElevationStep, Finish, Scene, Shape, ThemeData, ThemeError, Tv, TypeTokens, built_in,
    colour_tokens, density, is_colour_token,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The most colours one set of overrides holds.
pub const MAX_OVERRIDES: usize = 64;

/// The most module scopes a profile colours.
pub const MAX_SCOPES: usize = 16;

/// Checks and normalises a set of colour overrides: known token names, real colours, at most
/// [`MAX_OVERRIDES`]. The error names everything wrong.
pub fn check_overrides(input: &BTreeMap<String, String>) -> Result<Palette, ThemeError> {
    if input.len() > MAX_OVERRIDES {
        return Err(ThemeError::one(format!("too many tokens: at most {MAX_OVERRIDES}")));
    }
    let mut out = Palette::new();
    let mut bad = Vec::new();
    for (k, v) in input {
        if !is_colour_token(k) {
            bad.push(format!("{k}: not a colour token themes have"));
        } else if let Some(c) = normalise_colour(v) {
            out.insert(k.clone(), c);
        } else {
            bad.push(format!("{k}: not a colour (#rrggbb, #rrggbbaa or rgb()/rgba())"));
        }
    }
    if bad.is_empty() {
        return Ok(out);
    }
    bad.push(format!("known tokens: {}", colour_tokens().join(", ")));
    Err(ThemeError(bad))
}

/// Whether a name is a module scope: a module's ID, lower-case letters, digits, `-` and `_`.
pub fn valid_scope(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_-".contains(c))
}

/// A profile's own colours: over whichever theme it sees, and over each module scope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PersonalColours {
    /// Its colours over the whole theme.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tokens: BTreeMap<String, String>,
    /// Its colours over each module scope.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, BTreeMap<String, String>>,
}

impl PersonalColours {
    /// The most a request to set them may hold, in bytes: [`MAX_SCOPES`] scopes of
    /// [`MAX_OVERRIDES`] colours fit.
    pub const MAX_BODY: usize = 32 << 10;

    /// Reads them strictly from a request's body.
    pub fn read(body: &[u8]) -> Result<Self, ThemeError> {
        if body.len() > Self::MAX_BODY {
            return Err(ThemeError::one(format!("at most {} bytes", Self::MAX_BODY)));
        }
        let p: Self = serde_json::from_slice(body).map_err(|e| {
            ThemeError::one(format!(
                r#"expected {{"tokens": {{"<token>": "<colour>"}}, "modules": {{"<scope>": {{"<token>": "<colour>"}}}}}}: {e}"#
            ))
        })?;
        p.checked()
    }

    /// The same colours checked and normalised, scopes without colours left out.
    pub fn checked(&self) -> Result<Self, ThemeError> {
        let tokens = check_overrides(&self.tokens)?;
        if self.modules.len() > MAX_SCOPES {
            return Err(ThemeError::one(format!("too many module scopes: at most {MAX_SCOPES}")));
        }
        let mut modules = BTreeMap::new();
        for (scope, colours) in &self.modules {
            if !valid_scope(scope) {
                return Err(ThemeError::one(format!("modules: {scope}: a scope is a module id, lower-case letters, digits, - and _")));
            }
            let c = check_overrides(colours).map_err(|e| ThemeError::one(format!("modules: {scope}: {e}")))?;
            if !c.is_empty() {
                modules.insert(scope.clone(), c);
            }
        }
        Ok(Self { tokens, modules })
    }

    /// Whether it sets nothing.
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty() && self.modules.is_empty()
    }
}

/// The colours laid over a theme, each already checked ([`check_overrides`]).
#[derive(Debug, Clone, Copy)]
pub struct Layers<'a> {
    /// The administrator's colours for everyone. Leave it empty when the profile chose its own
    /// theme: they were chosen for the server's.
    pub global: &'a Palette,
    /// Each module scope's own colours (its screens file), by scope.
    pub scopes: &'a BTreeMap<String, Palette>,
    /// The administrator's colours for each module scope, laid over the scope's own.
    pub module_overrides: &'a BTreeMap<String, Palette>,
    /// The profile's own colours.
    pub personal: &'a PersonalColours,
}

/// Text a layer makes hard to read.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeWarning {
    /// `global`, `module:<scope>`, `personal` (the profile's own colours) or `personal:<scope>`
    /// (its own for a scope).
    pub scope: String,
    /// `dark` or `light` for one of the automatic theme's two looks; empty for a theme with one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variant: String,
    /// What is hard to read on what.
    #[serde(flatten)]
    pub issue: ContrastIssue,
}

/// One look of a resolved theme: the theme behind it and everything in its colours.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    /// The theme behind it.
    pub id: String,
    /// Its colours with the overrides for everyone and the profile's own laid over them.
    pub tokens: Palette,
    /// Each module scope's whole palette.
    pub modules: BTreeMap<String, Palette>,
    /// Its corners and focus ring.
    pub shape: Shape,
    /// Its typefaces and weights.
    #[serde(rename = "type")]
    pub type_tokens: TypeTokens,
    /// Its ten-foot colours, in these colours.
    pub tv: Tv,
    /// Its elevation table, in these colours.
    pub elevation: BTreeMap<String, ElevationStep>,
    /// Its glass and gloss.
    pub finish: Finish,
    /// Its background.
    pub scene: Scene,
}

/// The theme resolved for a profile.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    /// The theme asked for: an ID, or `auto`.
    pub id: String,
    /// `dark` or `light`, or `auto` for the automatic theme, whose first look is its dark one.
    pub scheme: String,
    /// The first look's colours.
    pub tokens: Palette,
    /// The first look's palette of each module scope.
    pub modules: BTreeMap<String, Palette>,
    /// The first look's corners.
    pub shape: Shape,
    /// The first look's type.
    #[serde(rename = "type")]
    pub type_tokens: TypeTokens,
    /// The first look's ten-foot colours and units.
    pub tv: Tv,
    /// The first look's elevation table.
    pub elevation: BTreeMap<String, ElevationStep>,
    /// The spacing steps.
    pub density: Density,
    /// The first look's glass and gloss.
    pub finish: Finish,
    /// The first look's background.
    pub scene: Scene,
    /// Each look by its scheme: one for an ordinary theme, `dark` and `light` for the automatic
    /// one. A device that follows its own setting picks from here.
    pub variants: BTreeMap<String, Variant>,
    /// Text the layers make hard to read, in each look.
    pub warnings: Vec<ThemeWarning>,
    /// A tag that changes when anything above does.
    pub etag: String,
}

impl Resolved {
    /// The warnings about the profile's own colours: a profile's own are refused when there are
    /// any, as it chooses for itself and nobody else would see them.
    pub fn personal_warnings(&self) -> Vec<&ThemeWarning> {
        self.warnings.iter().filter(|w| w.scope == "personal" || w.scope.starts_with("personal:")).collect()
    }

    /// What each module scope's palette has that the profile's own tokens don't: what a scope's
    /// nodes carry in a rendered page, so that a renderer laying them over the resolved theme
    /// draws exactly the scope's palette.
    pub fn scope_differences(&self) -> BTreeMap<String, Palette> {
        let mut out = BTreeMap::new();
        for (scope, pal) in &self.modules {
            let diff: Palette = pal.iter().filter(|(k, v)| self.tokens.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
            if !diff.is_empty() {
                out.insert(scope.clone(), diff);
            }
        }
        out
    }
}

/// `over` laid on `pal` with the colours worked out from it, and the colours it changed.
fn layer(pal: &Palette, over: &Palette) -> (Palette, Palette) {
    let changed = derive(pal, over);
    let mut out = pal.clone();
    out.extend(changed.iter().map(|(k, v)| (k.clone(), v.clone())));
    (out, changed)
}

/// Resolves a theme for a profile. `id` is the theme in use (the server's, or the profile's own
/// choice), or `auto`; `installed` finds a theme someone made, and a theme that is neither
/// installed nor built in is the house theme. The order, lowest first:
///
/// 1. the theme;
/// 2. the administrator's colours for everyone;
/// 3. for a module scope, its own colours, then the administrator's for it;
/// 4. the profile's own colours, then its own for the scope.
pub fn resolve<'a>(id: &str, installed: impl Fn(&str) -> Option<&'a ThemeData>, layers: &Layers<'_>) -> Resolved {
    let find = |id: &str| installed(id).or_else(|| built_in(id)).or_else(|| built_in(DEFAULT_THEME)).expect("the house theme is built in");
    let looks: Vec<(String, &ThemeData)> = if id == AUTO_THEME {
        AUTO_LOOKS.iter().map(|(s, id)| (s.as_str().to_owned(), find(id))).collect()
    } else {
        let t = find(id);
        vec![(t.file.scheme.as_str().to_owned(), t)]
    };
    let scheme = if id == AUTO_THEME { AUTO_THEME.to_owned() } else { looks[0].0.clone() };
    let personal = layers.personal;
    let mut scopes: BTreeMap<String, Palette> = layers.scopes.clone();
    for (k, v) in layers.module_overrides {
        scopes.entry(k.clone()).or_default().extend(v.iter().map(|(a, b)| (a.clone(), b.clone())));
    }
    let names: BTreeSet<&String> = scopes.keys().chain(personal.modules.keys()).collect();
    let empty = Palette::new();
    let mut warnings = Vec::new();
    let mut variants = BTreeMap::new();
    for (scheme_name, theme) in &looks {
        let label = if looks.len() > 1 { scheme_name.clone() } else { String::new() };
        let mut warn = |scope: String, colours: &Palette, changed: &Palette| {
            for issue in check_contrast(colours, Some(changed)) {
                warnings.push(ThemeWarning { scope: scope.clone(), variant: label.clone(), issue });
            }
        };
        let (admin, g) = layer(&theme.colours, layers.global);
        if !layers.global.is_empty() {
            warn("global".into(), &admin, &g);
        }
        let (tokens, p) = layer(&admin, &personal.tokens);
        if !personal.tokens.is_empty() {
            warn("personal".into(), &tokens, &p);
        }
        let mut modules = BTreeMap::new();
        for scope in &names {
            let own = scopes.get(*scope).unwrap_or(&empty);
            let (module, m) = layer(&admin, own);
            if !own.is_empty() {
                warn(format!("module:{scope}"), &module, &m);
            }
            let mine = personal.modules.get(*scope).unwrap_or(&empty);
            let (with_own, p2) = layer(&module, &personal.tokens);
            let (last, pm) = layer(&with_own, mine);
            let mut changed = p2;
            changed.extend(pm);
            if !changed.is_empty() && (!personal.tokens.is_empty() || !mine.is_empty()) {
                warn(format!("personal:{scope}"), &last, &changed);
            }
            modules.insert((*scope).clone(), last);
        }
        variants.insert(
            scheme_name.clone(),
            Variant {
                id: theme.file.id.clone(),
                tv: theme.tv_for(&tokens),
                elevation: theme.elevation_for(&tokens),
                tokens,
                modules,
                shape: theme.shape,
                type_tokens: theme.type_tokens.clone(),
                finish: theme.finish.clone(),
                scene: theme.scene.clone(),
            },
        );
    }
    let first = variants[&looks[0].0].clone();
    let mut out = Resolved {
        id: id.into(),
        scheme,
        tokens: first.tokens,
        modules: first.modules,
        shape: first.shape,
        type_tokens: first.type_tokens,
        tv: first.tv,
        elevation: first.elevation,
        density: density(),
        finish: first.finish,
        scene: first.scene,
        variants,
        warnings: dedupe(warnings),
        etag: String::new(),
    };
    let sum = Sha256::digest(serde_json::to_vec(&out).unwrap_or_default());
    let hex: String = sum.iter().take(16).map(|b| format!("{b:02x}")).collect();
    out.etag = format!("W/\"theme-{hex}\"");
    out
}

/// Drops a scope's personal warning that the profile's own warning already gives for the same
/// pair and look.
fn dedupe(all: Vec<ThemeWarning>) -> Vec<ThemeWarning> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for w in all {
        let key = format!("{}|{}|{}|{:.2}", w.variant, w.issue.text, w.issue.surface, w.issue.ratio);
        if w.scope.starts_with("personal:") && seen.contains(&format!("personal|{key}")) {
            continue;
        }
        seen.insert(format!("{}|{key}", w.scope));
        out.push(w);
    }
    out
}
