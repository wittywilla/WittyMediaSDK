// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look a profile has: what an administrator requires of it, else its own choice for the
//! device, else the server's, else the app's.

use crate::catalogue::{catalogue, experience};
use crate::{EnumOption, Issue, RegionPlacements, Severity, suggest};
use std::collections::BTreeMap;

/// The look of a server nobody changed.
pub const DEFAULT_EXPERIENCE: &str = "lumen";

wire! {
    /// The looks a server has: which each kind of device starts with, and which may be chosen.
    ExperiencePolicy {
        ;
        /// The look each form factor starts with.
        default: BTreeMap<String, String>,
        /// The administrator's changes to a look's regions, by look and region.
        placements: BTreeMap<String, RegionPlacements>,
        /// The looks profiles may choose; empty: every one.
        allowed: Vec<String>,
        /// What is required of profiles.
        required: Option<RequiredPolicy>,
        /// Profiles may bring themes of their own.
        profile_themes: bool,
    }
}

wire! {
    /// What is required of whom. The most specific wins, part by part.
    RequiredPolicy {
        ;
        /// Of everyone.
        everyone: Option<Requirement>,
        /// Of every child's profile.
        kids: Option<Requirement>,
        /// Of one profile, by its ID.
        profiles: BTreeMap<String, Requirement>,
    }
}

wire! {
    /// A look, a theme or both that an administrator requires.
    Requirement {
        ;
        /// The look.
        experience: String,
        /// The theme.
        theme: String,
        /// Who required it.
        by: String,
        /// When, RFC 3339.
        at: String,
    }
}

wire! {
    /// One required value as an app is told it.
    RequiredPart {
        /// The look or the theme.
        value: String,
        /// Of whom: profile, kids or everyone.
        scope: String,
        ;
        /// Who required it.
        by: String,
        /// When, RFC 3339.
        at: String,
    }
}

impl RequiredPolicy {
    /// The look and the theme required of a profile.
    pub fn resolve(&self, profile: &str, kids: bool) -> (Option<RequiredPart>, Option<RequiredPart>) {
        let layers =
            [("profile", self.profiles.get(profile)), ("kids", self.kids.as_ref().filter(|_| kids)), ("everyone", self.everyone.as_ref())];
        let part = |of: fn(&Requirement) -> &String| {
            layers.iter().filter_map(|(scope, r)| Some((scope, (*r)?))).find(|(_, r)| !of(r).is_empty()).map(|(scope, r)| RequiredPart {
                value: of(r).clone(),
                scope: (*scope).into(),
                by: r.by.clone(),
                at: r.at.clone(),
            })
        };
        (part(|r| &r.experience), part(|r| &r.theme))
    }

    fn all(&self) -> impl Iterator<Item = (String, &Requirement)> {
        let named = self.profiles.iter().map(|(id, r)| (format!("/profiles/{id}"), r));
        self.everyone.iter().map(|r| ("/everyone".to_owned(), r)).chain(self.kids.iter().map(|r| ("/kids".to_owned(), r))).chain(named)
    }

    /// Every theme that is required, to check against those installed.
    pub fn themes(&self) -> impl Iterator<Item = &str> {
        self.all().map(|(_, r)| r.theme.as_str()).filter(|t| !t.is_empty())
    }
}

impl ExperiencePolicy {
    fn allows(&self, id: &str) -> bool {
        experience(id).is_some() && (self.allowed.is_empty() || self.allowed.iter().any(|a| a == id))
    }

    /// The look in force: the required one, else the profile's own choice, else the server's for the
    /// form factor. One that isn't allowed, or isn't there any more, is passed over.
    pub fn choose(&self, required: &str, own: &str, form_factor: &str) -> &str {
        if let Some(look) = experience(required) {
            return &look.id;
        }
        let server = self.default.get(form_factor).map_or("", String::as_str);
        let first = self.allowed.first().map_or("", String::as_str);
        let found = [own, server, DEFAULT_EXPERIENCE, first].into_iter().find(|id| self.allows(id)).and_then(experience);
        found.map_or(DEFAULT_EXPERIENCE, |look| &look.id)
    }

    /// The looks a profile may choose from. Where a look is required of the profile, that is the
    /// only one: the choice is shown locked, whatever else is allowed.
    pub fn options(&self, profile: &str, kids: bool) -> Vec<EnumOption> {
        let required = self.required.as_ref().and_then(|r| r.resolve(profile, kids).0);
        let required = required.as_ref().and_then(|r| experience(&r.value));
        catalogue()
            .experiences
            .iter()
            .filter(|e| required.map_or_else(|| self.allows(&e.id), |r| r.id == e.id))
            .map(|e| EnumOption { value: e.id.clone(), label: e.name.clone(), ..EnumOption::default() })
            .collect()
    }

    #[cfg(feature = "tools")]
    /// Checks what an administrator chose.
    pub fn validate(&self) -> Vec<Issue> {
        let all: Vec<_> = catalogue().experiences.iter().map(|e| e.id.clone()).collect();
        let mut out = Vec::new();
        let mut err = |path: String, fix: String, message: String| out.push(Issue { path, severity: Severity::Error, message, fix });
        let mut look = |path: String, id: &str| {
            let known = experience(id).is_some();
            if !known {
                err(path, suggest(id, &all), format!("{id:?} is not a look; the looks are {}", all.join(", ")));
            }
            known
        };
        for (i, id) in self.allowed.iter().enumerate() {
            look(format!("/allowed/{i}"), id);
        }
        for (path, r) in self.required.iter().flat_map(RequiredPolicy::all).filter(|(_, r)| !r.experience.is_empty()) {
            look(format!("/required{path}/experience"), &r.experience);
        }
        let mut denied = Vec::new();
        for (ff, id) in &self.default {
            if look(format!("/default/{ff}"), id) && !self.allows(id) {
                denied.push((ff, id));
            }
        }
        let known: Vec<_> = self.placements.iter().filter(|(id, _)| look(format!("/placements/{id}"), id)).collect();
        let form_factors = &catalogue().lists.form_factors;
        for (ff, id) in denied {
            err(
                format!("/default/{ff}"),
                "Allow it, or choose an allowed look.".into(),
                format!("{id:?} is the default on {ff} but isn't among the allowed looks"),
            );
        }
        for ff in self.default.keys().filter(|ff| !form_factors.contains(ff)) {
            err(format!("/default/{ff}"), suggest(ff, form_factors), format!("{ff:?} is not a form factor"));
        }
        for (id, placements) in known {
            out.extend(crate::validate_placements(placements, &format!("/placements/{id}")));
        }
        out
    }
}
