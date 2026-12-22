// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays for a module without a page: an episode, a station, a live address
//! (`extends.players` with `open: true`, and playOpen).

use crate::{
    WittyHost,
    host::{Play, missing},
    made,
};
use std::time::Duration;
use witty_api::{
    Problem,
    module::{ModuleClient, Person, PlayOpen, PlayRef, Playing, PlayingKind},
};
use witty_hostkit::routes::{self, Auth};

/// How long the module has to say what plays.
const WITHIN: Duration = Duration::from_secs(30);

/// How long the address of a stream or its picture is good for.
const LASTS: Duration = Duration::from_secs(6 * 3600);

/// The longest a title, or a name of what plays, may be.
const MOST_TEXT: usize = 200;

/// Something of the module's that plays in the app's own player.
#[derive(Debug, Clone)]
pub struct Opened {
    /// The play session: [`WittyHost::play`] says what it shows, and
    /// [`WittyHost::stop_play`] ends it.
    pub session: String,
    /// The module's route to play, with its ticket, as [`WittyHost::request`] takes it.
    pub stream: String,
    /// The module's route of the picture, with its ticket.
    pub picture: Option<String>,
    /// Seconds in to begin at.
    pub at: f64,
    /// What the module answered.
    pub playing: Playing,
}

fn unplayable(why: impl std::fmt::Display) -> Problem {
    Problem::new(502, "WM4058", "There is nothing the player can play", format!("playOpen: {why}"))
}

/// Checks that exactly one of item and key is given, and gives it: `Ok` for an item, `Err` for a key.
fn one_of(r: &PlayRef) -> Option<Result<&str, &str>> {
    let good = |s: &&String| (1..=MOST_TEXT).contains(&s.chars().count());
    match (&r.item, &r.key) {
        (Some(i), None) => Some(i).filter(good).map(|i| Ok(i.as_str())),
        (None, Some(k)) => Some(k).filter(good).map(|k| Err(k.as_str())),
        _ => None,
    }
}

impl WittyHost {
    /// Checks a route the module names for a player: a path, with a query if need be, of a GET route of
    /// its own that takes a ticket.
    pub(crate) fn play_route(&self, route: &str, most: usize) -> Result<(), String> {
        let (path, query) = route.split_once('?').unwrap_or((route, ""));
        let bad = route.len() > most
            || !path.starts_with('/')
            || route.contains(['#', '\\'])
            || route.chars().any(|c| c.is_control() || c.is_whitespace())
            || path.split('/').skip(1).any(|p| p.is_empty() || p == "." || p == "..")
            || path.to_ascii_lowercase().contains("%2e")
            || path.to_ascii_lowercase().contains("%2f");
        if bad {
            return Err(format!("{route:?} isn't a path of a route"));
        }
        if query.split('&').any(|p| p == "ticket" || p.starts_with("ticket=")) {
            return Err(format!("{route:?} has a ticket, which the host adds"));
        }
        let op = self.routes().and_then(|r| r.find("GET", path)).ok_or_else(|| format!("{path:?} isn't a GET route of the module"))?;
        if routes::auth(op) != Auth::Ticket {
            return Err(format!("the route {} doesn't take a ticket (x-witty-auth: ticket)", op.id));
        }
        Ok(())
    }

    /// The address of a route with a ticket for a person.
    fn ticketed(&self, route: &str, person: &Person) -> String {
        let path = route.split('?').next().unwrap_or_default();
        let ticket = self.mint_ticket(path, Some(person.clone()), LASTS);
        format!("{route}{}ticket={ticket}", if route.contains('?') { '&' } else { '?' })
    }

    /// Plays an item or a key of the module's in the app's own player, as when a person presses play,
    /// next or previous, or a view says `witty.play({key})`: the module says what it is with playOpen, and
    /// a play session begins. `at` is where the person asked to begin; without it, it is where the host
    /// kept that they stopped.
    ///
    /// # Errors
    /// The person may not see or play it, no `extends.players` entry with `open: true` takes it, the module
    /// refused, or what it answered can't be played (WM4058). No session is left then.
    pub async fn open_play(&self, person: &Person, what: &PlayRef, at: Option<f64>) -> Result<Opened, Problem> {
        let which = one_of(what).ok_or_else(|| Problem::mismatch("give exactly one of item and key, of 1 to 200 characters"))?;
        if at.is_some_and(|a| !a.is_finite() || a < 0.0) {
            return Err(Problem::mismatch("at is 0 or more"));
        }
        let person = self.known(person);
        // Entries a parental switch turns off for them are as if they weren't there.
        let off: Vec<bool> = (0..self.manifest().extends.players.len())
            .map(|i| self.hidden(Some(&person), witty_manifest::parental::Part::Player, &i.to_string()))
            .collect();
        let session = format!("play-{}", &witty_hostkit::secret()[..8]);
        let kept = {
            let mut s = self.state();
            // What the kind is is known once the module answers; the rest needn't wait for it.
            s.may_play(&person, "")?;
            let mut players = self.manifest().extends.players.iter().zip(&off).filter(|(p, off)| p.open && !**off).map(|(p, _)| p);
            let (kept, takes) = match which {
                Ok(id) => {
                    let kind = s.item_for(Some(&person), id)?.kind.clone();
                    let kept = s.history.get(&person.id).and_then(|h| h.get(id)).filter(|r| r.done != Some(true)).and_then(|r| r.position);
                    (kept, players.any(|p| p.media_kinds.contains(&kind)))
                }
                Err(key) => (s.kept.get(&person.id).and_then(|k| k.get(key)).copied(), players.next().is_some()),
            };
            if !takes {
                return Err(Problem::not_answered("playing this: no extends.players entry with open: true takes it"));
            }
            // It is there before the module is asked, so what plays now can be told at once.
            let play = Play { person: person.id.clone(), item: what.item.clone(), key: what.key.clone(), ..Default::default() };
            s.plays.insert(session.clone(), play);
            kept
        };
        let opened = self.ask_play(&person, what, &session, at.or(kept)).await;
        if opened.is_err() {
            self.state().plays.remove(&session);
        }
        opened
    }

    async fn ask_play(&self, person: &Person, what: &PlayRef, session: &str, at: Option<f64>) -> Result<Opened, Problem> {
        let ask = PlayOpen { item: what.item.clone(), key: what.key.clone(), session: session.to_owned(), at };
        let c = self.process("")?.acquire().await?.client(&self.asked(Some(person), "", WITHIN))?;
        let p = ModuleClient(c.0.within(WITHIN)).play_open(&ask).await?;
        if p.title.trim().is_empty() || p.title.chars().count() > MOST_TEXT {
            return Err(unplayable("the title is 1 to 200 characters"));
        }
        if p.subtitle.as_ref().is_some_and(|s| s.chars().count() > MOST_TEXT) {
            return Err(unplayable("the subtitle is at most 200 characters"));
        }
        if p.duration.is_some_and(|d| !d.is_finite() || d < 0.0) {
            return Err(unplayable("the duration is 0 or more"));
        }
        self.play_route(&p.stream, 1024).map_err(|why| unplayable(format!("stream {why}")))?;
        if let Some(picture) = &p.picture {
            self.play_route(picture, 512).map_err(|why| unplayable(format!("picture {why}")))?;
        }
        for (name, r) in [("next", &p.next), ("previous", &p.previous)] {
            if r.as_ref().is_some_and(|r| one_of(r).is_none()) {
                return Err(unplayable(format!("{name} is exactly one of item and key")));
            }
        }
        let mut s = self.state();
        s.may_play(person, if matches!(p.kind, PlayingKind::Music) { "music" } else { "video" })?;
        if let Some(r) = p.rating.as_ref().filter(|_| crate::host::is_limited(person)) {
            // A rating the host doesn't know is held to be over any limit.
            let fine = made::rating_age(&r.system, &r.value).is_some_and(|age| person.max_age.is_none_or(|most| age <= most));
            if !fine {
                return Err(missing("item", what.item.as_deref().or(what.key.as_deref()).unwrap_or_default()));
            }
        }
        let live = p.live == Some(true);
        // The person may have been signed out, or the session ended, while the module thought.
        let play = s.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
        play.title = p.title.trim().to_owned();
        play.subtitle = p.subtitle.clone().filter(|t| !t.is_empty());
        (play.picture, play.first_picture) = (p.picture.clone(), p.picture.clone());
        (play.live, play.keep) = (live, p.keep == Some(true));
        drop(s);
        Ok(Opened {
            session: session.to_owned(),
            stream: self.ticketed(&p.stream, person),
            picture: p.picture.as_ref().map(|r| self.ticketed(r, person)),
            at: if live { 0.0 } else { at.unwrap_or(0.0) },
            playing: p,
        })
    }

    /// What a play session shows, as apps show it. `None` when it has ended.
    pub fn play(&self, session: &str) -> Option<Play> {
        self.state().plays.get(session).cloned()
    }

    /// Says how far a play session is, as the app's player does. When what plays says `keep`, that is where
    /// it begins the next time.
    pub fn play_at(&self, session: &str, position: f64) -> Result<(), Problem> {
        self.state().play_moved(session, position)
    }

    /// Ends a play session, as when the person closes the player.
    pub fn stop_play(&self, session: &str) -> bool {
        let ended = self.state().plays.remove(session).is_some();
        if ended {
            let data = serde_json::json!({"session": session, "reason": "stopped"});
            self.send(witty_api::host::events::SESSION_STOPPED, data);
        }
        ended
    }
}
