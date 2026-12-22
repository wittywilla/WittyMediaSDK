// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module's parental switches, held to for every person who asks: what a server does before the
//! module hears of anything. A person's switches are read when they ask, not when they signed in,
//! so a page or an address from before a change is held to the change.

use crate::WittyHost;
use serde_json::Value;
use witty_api::{Problem, module::Person};
use witty_hostkit::socket::Over;
use witty_manifest::{
    Manifest,
    parental::{Guards, Limits, Part},
};

/// What a route that is off answers. Whatever is in a list is left out instead, and asking for it
/// answers as for one that isn't there.
pub(crate) fn turned_off(operation: &str) -> Problem {
    Problem::new(403, "WM2012", "Turned off for this profile", format!("a parental switch turns {operation} off for this person"))
}

/// What is answered about a view that isn't there, and about one that is off.
pub(crate) fn no_view(view: &str) -> Problem {
    Problem::mismatch(format!("there is no view {view:?}"))
}

impl WittyHost {
    /// What the module's parental switches guard.
    pub fn guards(&self) -> &Guards {
        &self.0.guards
    }

    /// The limits of a person as they are now. `None` when the host has no such person.
    fn limits_now(&self, person: &str) -> Option<Limits> {
        self.state().people.iter().find(|p| p.id == person).map(|p| Limits {
            switches: p.limits.clone(),
            kinds_off: p.kinds_off.iter().map(|k| format!("{k:?}").to_lowercase()).collect(),
        })
    }

    /// Whether a part of the module is left out for who asks. `None` is a call with no person, a
    /// job or an event, which the switches don't guard. Someone the host doesn't know has every
    /// switch off.
    pub fn hidden(&self, person: Option<&Person>, part: Part, name: &str) -> bool {
        let Some(p) = person else { return false };
        self.0.guards.guarded(part, name) && self.0.guards.hidden(part, name, self.limits_now(&p.id).as_ref())
    }

    /// The manifest as a person gets it: what is off for them is in none of its lists.
    pub fn manifest_for(&self, person: &Person) -> Manifest {
        self.0.guards.manifest_for(self.manifest(), self.limits_now(&person.id).as_ref())
    }

    /// A screens file of the module's as a person gets it.
    pub fn screens_for(&self, person: &Person, screens: &Value) -> Value {
        let mut s = self.0.guards.screens_for(screens, self.limits_now(&person.id).as_ref());
        let allowed: Vec<&str> = self.manifest().launches.iter().map(|l| l.android.as_str()).collect();
        witty_screens::launch::clean(&mut s, &allowed);
        s
    }

    /// Resolves when one of these parts goes off for the person, to end what is open of it. `None`
    /// when no switch guards any of them, so nothing can.
    pub(crate) fn until_off(&self, person: &Person, parts: &[(Part, &str)]) -> Option<Over> {
        let parts: Vec<(Part, String)> =
            parts.iter().filter(|(part, name)| self.0.guards.guarded(*part, name)).map(|(p, n)| (*p, (*n).to_owned())).collect();
        if parts.is_empty() {
            return None;
        }
        // Subscribed before the first look, so a change between the two isn't missed.
        let mut changed = self.0.changed.subscribe();
        let (host, person) = (std::sync::Arc::downgrade(&self.0), person.clone());
        Some(Box::pin(async move {
            loop {
                let Some(host) = host.upgrade().map(WittyHost) else { return };
                if parts.iter().any(|(part, name)| host.hidden(Some(&person), *part, name)) {
                    return;
                }
                drop(host);
                if changed.changed().await.is_err() {
                    return;
                }
            }
        }))
    }

    /// Refuses a view that is off as one that isn't there.
    ///
    /// # Errors
    /// It is off for this person.
    pub fn may_open(&self, person: &Person, view: &str) -> Result<(), Problem> {
        match self.hidden(Some(person), Part::View, view) {
            true => Err(no_view(view)),
            false => Ok(()),
        }
    }
}
