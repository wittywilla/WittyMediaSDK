// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person's limits leave out, asked so that no answer leaves out everything.

use crate::{
    Cx,
    module::{Person, PersonChannelsOff, PersonKindsOff, PersonLimits},
};
use std::time::Duration;

/// How long the host has to say what the limits are.
const WITHIN: Duration = Duration::from_secs(5);

/// A person's limits, as they are now or, when the host didn't say, as if everything were left out.
/// There is no way to see that it didn't and carry on as if there were no limits.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits(Option<PersonLimits>);

impl Limits {
    /// The limits of someone nothing is known about: everything is left out.
    pub const UNKNOWN: Self = Self(None);

    /// Whether the person has any limit.
    pub fn limited(&self) -> bool {
        self.0.as_ref().is_none_or(|l| l.limited)
    }

    /// The oldest rating they may see, in years. `None` when they have no age ceiling; 0 when nothing is
    /// known.
    pub fn max_age(&self) -> Option<i64> {
        self.0.as_ref().map_or(Some(0), |l| l.max_age)
    }

    /// Whether they may not use a kind of media.
    pub fn kind_off(&self, kind: PersonKindsOff) -> bool {
        self.0.as_ref().is_none_or(|l| l.kinds_off.contains(&kind))
    }

    /// Whether they may not see a kind of channel.
    pub fn channel_off(&self, kind: PersonChannelsOff) -> bool {
        self.0.as_ref().is_none_or(|l| l.channels_off.contains(&kind))
    }

    /// Whether one of the module's own `declares.parental` is off for them, by its id in the manifest.
    pub fn parental_off(&self, id: &str) -> bool {
        self.0
            .as_ref()
            .is_none_or(|l| l.limits.iter().any(|q| q.strip_prefix(crate::module_id()).and_then(|q| q.strip_prefix('.')) == Some(id)))
    }
}

impl From<&Person> for Limits {
    fn from(p: &Person) -> Self {
        Self(Some(PersonLimits {
            limits: p.limits.clone(),
            limited: p.limited,
            max_age: p.max_age,
            kinds_off: p.kinds_off.clone(),
            channels_off: p.channels_off.clone(),
        }))
    }
}

impl From<PersonLimits> for Limits {
    fn from(l: PersonLimits) -> Self {
        Self(Some(l))
    }
}

impl Cx {
    /// Whether the person who asked may see where photos and videos were taken ([`Person::sees_places`]). No when
    /// nobody is there, or the server doesn't say.
    pub fn sees_places(&self) -> bool {
        self.person().is_some_and(|p| p.sees_places == Some(true))
    }

    /// What a person's limits are now, for a job, an event, or a stream that runs on
    /// (`GET /v1/users/{id}/limits`, with `users.read`). When the host doesn't say within 5 seconds,
    /// refuses, or doesn't know the person, they are [`Limits::UNKNOWN`]: everything is left out. For the
    /// person of a request, [`Cx::person_limits`] needs no call.
    pub async fn limits_of(&self, person: &str) -> Limits {
        match tokio::time::timeout(WITHIN, self.host_as_module().get_user_limits(person)).await {
            Ok(Ok(l)) => l.into(),
            Ok(Err(_)) | Err(_) => Limits::UNKNOWN,
        }
    }

    /// The limits of the person who asked, as they were when they did. With nobody there, everything is
    /// left out.
    pub fn person_limits(&self) -> Limits {
        self.person().map_or(Limits::UNKNOWN, Limits::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_nothing_is_known_about_may_see_nothing() {
        let l = Limits::UNKNOWN;
        assert!(l.limited() && l.max_age() == Some(0) && l.parental_off("anything"));
        assert!(l.kind_off(PersonKindsOff::Game) && l.kind_off(PersonKindsOff::Read));
        assert!(l.channel_off(PersonChannelsOff::Library) && l.channel_off(PersonChannelsOff::Tuner));
    }

    #[test]
    fn a_person_s_limits_are_what_they_are() {
        let p = Person { limited: true, channels_off: vec![PersonChannelsOff::Tuner], ..Default::default() };
        let l = Limits::from(&p);
        assert!(l.limited() && l.channel_off(PersonChannelsOff::Tuner) && !l.channel_off(PersonChannelsOff::Library));
        assert!(!l.kind_off(PersonKindsOff::Video) && l.max_age().is_none() && !l.parental_off("adult"));
        assert!(!Limits::from(&Person::default()).limited());
    }
}
