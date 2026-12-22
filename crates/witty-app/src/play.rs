// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays: a stream a page has, a queue of them, or an item or a key of the
//! module's, which the module says the stream of (`playOpen`). The app has the player; here is what it
//! plays, what comes next, what is on now, a fresh address in time, and how far the person is.

use crate::{
    core::{App, Core, ME, Opens, locked},
    own,
    place::Done,
};
use axum::{
    body::Body,
    http::{Response, header},
};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Duration};
use witty_api::{
    Problem, host as api,
    module::{self, PlayingKind},
};
use witty_screens::{Action, PlayRef, PropsExt, Queued, Stream};

/// How long an address of a stream is good for. The app asks for a fresh one before then.
const LASTS: Duration = Duration::from_secs(6 * 3600);
/// Where the app answers for what plays: `<session>` what is on now, `<session>/fresh` new addresses.
const PLAYING: &str = "/api/v2/playing/";

fn listed<S: Serializer>(queue: &[Queued], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(queue.iter().map(|q| match q {
        Queued::Item(id) => Value::from(id.clone()),
        Queued::Stream(q) => json!(q),
    }))
}

/// What the app's own player is to play.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Play {
    /// What plays now, from `at` seconds in.
    pub stream: Stream,
    /// What plays one after another. Empty: after this one comes its `next`, which [`App::play`] opens.
    #[serde(serialize_with = "listed", skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<Queued>,
    /// Where in the queue this one is.
    pub start: usize,
    /// The rest of the queue plays in any order.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shuffle: bool,
}

/// Something of the module's that plays: the routes behind its addresses.
#[derive(Debug, Clone)]
pub(crate) struct Running {
    /// As the player got it.
    stream: Stream,
    /// The module's route of the stream.
    route: String,
    /// The addresses its pictures were given, by route, so one that stays the same is the same address.
    pictures: HashMap<String, String>,
}

fn unplayable(why: &str) -> Problem {
    Problem::new(502, "WM4058", "There is nothing the player can play", why.to_owned())
}

/// Where an item is played by one of the module's views.
fn route_to(item: &str, at: Option<f64>) -> String {
    // From the beginning is said as such: 0 on its own is where nothing was seen yet.
    let (at, resume) = match at {
        Some(a) if a > 0.0 => (a.to_string(), ""),
        Some(_) => (String::new(), "false"),
        None => (String::new(), ""),
    };
    own::address(&format!("/play/{}", witty_api::rt::escape(item)), &[("at", &at), ("resume", resume)])
}

impl Core {
    fn base(&self) -> String {
        format!("/api/v2/modules/{}", self.setup.manifest.id)
    }

    /// Whether the app answers at an address a page wants played.
    pub fn serves(&self, url: &str) -> bool {
        url.strip_prefix(&self.base()).is_some_and(|r| r.starts_with('/')) || url.starts_with(PLAYING)
    }

    /// Whether the module says what to play for a key of its own.
    pub fn opens_keys(&self) -> bool {
        self.setup.manifest.extends.players.iter().any(|p| p.open)
    }

    /// The address of one of the module's routes, with a ticket for the person.
    fn address(&self, route: &str) -> String {
        let ticket = self.host.mint_ticket(route.split('?').next().unwrap_or_default(), Some(self.me.clone()), LASTS);
        format!("{}{route}{}ticket={ticket}", self.base(), if route.contains('?') { '&' } else { '?' })
    }

    /// Opens an item or a key with the module, for the app's own player.
    async fn start(&self, what: &PlayRef, at: Option<f64>) -> Result<Stream, Problem> {
        let some = |s: &str| Some(s.to_owned()).filter(|s| !s.is_empty());
        let asked = module::PlayRef { item: some(&what.item), key: some(&what.key), title: None };
        let opened = self.host.open_play(&self.me, &asked, at).await?;
        let (p, session) = (opened.playing, opened.session);
        let then = |r: Option<module::PlayRef>| {
            r.map(|r| PlayRef { item: r.item.unwrap_or_default(), key: r.key.unwrap_or_default(), title: r.title.unwrap_or_default() })
        };
        let mut pictures = HashMap::new();
        let picture = p.picture.as_ref().map(|r| pictures.entry(r.clone()).or_insert_with(|| self.address(r)).clone());
        let stream = Stream {
            url: self.address(&p.stream),
            kind: if p.kind == PlayingKind::Music { "music" } else { "video" }.into(),
            content_type: p.content_type.unwrap_or_default(),
            title: p.title,
            subtitle: p.subtitle.unwrap_or_default(),
            picture: picture.unwrap_or_default(),
            live: p.live == Some(true),
            duration: p.duration.unwrap_or_default(),
            at: opened.at,
            keep: p.keep == Some(true),
            item: what.item.clone(),
            now_playing: format!("{PLAYING}{session}"),
            ttl: LASTS.as_secs() as u32,
            renew: format!("{PLAYING}{session}/fresh"),
            next: then(p.next),
            previous: then(p.previous),
            session: session.clone(),
            ..Stream::default()
        };
        if !stream.sound() {
            self.host.stop_play(&session);
            return Err(unplayable("what the module answered isn't an address or a title a player takes"));
        }
        locked(&self.running).insert(session, Running { stream: stream.clone(), route: p.stream, pictures });
        Ok(stream)
    }

    /// Plays an item or a key: in the app's own player, or in the module's view for such an item, which is a
    /// place to go to. `at` is where to begin; without it, where the person stopped.
    pub async fn plays(&self, what: &PlayRef, at: Option<f64>) -> Result<Done, Problem> {
        if !what.item.is_empty() {
            match self.opens(&self.item(&what.item).await?) {
                Some(Opens::Shared) => {}
                Some(_) => return Ok(Done::go(Action::navigate(route_to(&what.item, at)))),
                None => return Err(Problem::not_answered("playing this: nothing in the module opens it")),
            }
        }
        let stream = self.start(what, at).await?;
        Ok(Done { play: Some(Box::new(Play { stream, ..Play::default() })), ..Done::default() })
    }

    /// Does what a `play` action says.
    pub async fn play_action(&self, a: &Action) -> Result<Done, Problem> {
        let (queue, start) = a.queued().unwrap_or_default();
        let at = a.params.num("at").filter(|t| t.is_finite() && *t >= 0.0);
        let at = at.or((!a.params.flag("resume", true)).then_some(0.0));
        let mut done = if !a.url.is_empty() {
            let stream =
                a.as_stream().filter(|s| self.serves(&s.url)).ok_or_else(|| unplayable("the page has no address of this app's for it"))?;
            Done { play: Some(Box::new(Play { stream, ..Play::default() })), ..Done::default() }
        } else if !a.item.is_empty() {
            let first = match queue.get(start) {
                Some(Queued::Item(id)) => id.clone(),
                _ => a.item.clone(),
            };
            self.plays(&PlayRef { item: first, ..PlayRef::default() }, at).await?
        } else {
            if a.params.text("module") != self.setup.manifest.id {
                return Err(Problem::not_answered("playing something of another module's, which a server does"));
            }
            self.plays(&PlayRef { key: a.params.text("key").into(), ..PlayRef::default() }, at).await?
        };
        if let Some(p) = &mut done.play {
            (p.queue, p.start, p.shuffle) = (queue, start, a.params.flag("shuffle", false));
        }
        Ok(done)
    }

    /// What is asked of [`PLAYING`]: what a session shows now, or its stream with fresh addresses.
    pub fn playing(&self, address: &str) -> Option<Result<Response<Body>, Problem>> {
        let of = address.split('?').next()?.strip_prefix(PLAYING)?;
        let (session, fresh) = of.strip_suffix("/fresh").map_or((of, false), |s| (s, true));
        let said = self.on(session, fresh).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", "this doesn't play any more"));
        Some(said.and_then(|v| {
            let r = Response::builder().header(header::CONTENT_TYPE, "application/json").header(header::CACHE_CONTROL, "no-store");
            r.body(Body::from(v.to_string())).map_err(|e| Problem::mismatch(e.to_string()))
        }))
    }

    fn on(&self, session: &str, fresh: bool) -> Option<Value> {
        let now = self.host.play(session);
        let mut all = locked(&self.running);
        let Some(now) = now else {
            all.remove(session);
            return None;
        };
        let r = all.get_mut(session)?;
        if fresh {
            r.pictures.clear();
        }
        let picture = now.picture.map(|p| r.pictures.entry(p.clone()).or_insert_with(|| self.address(&p)).clone());
        r.stream.title.clone_from(&now.title);
        r.stream.subtitle = now.subtitle.unwrap_or_default();
        r.stream.picture = picture.unwrap_or_default();
        if fresh {
            r.stream.url = self.address(&r.route);
            r.stream.at = now.position.filter(|_| !r.stream.live).unwrap_or(r.stream.at);
            return Some(json!(r.stream));
        }
        Some(json!({"title": r.stream.title, "subtitle": r.stream.subtitle, "picture": r.stream.picture}))
    }

    /// Notes how far the player is.
    async fn played(&self, s: &Stream, at: f64, ended: bool) -> Result<(), Problem> {
        if !at.is_finite() || at < 0.0 {
            return Err(Problem::mismatch("at is 0 or more"));
        }
        let keeps = s.keep && !s.live;
        if keeps && !s.item.is_empty() {
            let h = api::HistoryPut { person: ME.into(), position: Some(if ended { 0.0 } else { at }), done: Some(ended) };
            return self.client().put_history(&s.item, &h).await;
        }
        if s.session.is_empty() {
            return Ok(());
        }
        // One that was heard to its end starts again the next time.
        self.host.play_at(&s.session, if ended && keeps { 0.0 } else { at })
    }
}

impl App {
    /// Plays an item or a key of the module's: what a stream's `next` or `previous` names, an item of a
    /// queue, or a file that was opened. `at` is where to begin, in seconds; without it, where the person
    /// stopped. It gives what to play, the place to go to when a view of the module's plays it, or a note
    /// saying why it can't be played.
    pub async fn play(&self, what: &PlayRef, at: Option<f64>) -> Done {
        self.0.plays(what, at).await.unwrap_or_else(|p| Done::told(&p))
    }

    /// Says how far the player is, in seconds: every ten seconds or so while it plays, as it is paused and
    /// as it is closed; `ended` when it came to its end. What says `keep` goes on from there the next time.
    pub async fn played(&self, stream: &Stream, at: f64, ended: bool) -> Result<(), Problem> {
        self.0.played(stream, at, ended).await
    }

    /// Says that the player has let go of a stream: its session ends, and the module is told.
    pub fn stopped(&self, stream: &Stream) {
        if locked(&self.0.running).remove(&stream.session).is_some() {
            self.0.host.stop_play(&stream.session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_told_where_to_begin() {
        assert_eq!(route_to("a b", None), "/play/a%20b");
        assert_eq!(route_to("7", Some(0.0)), "/play/7?resume=false");
        assert_eq!(route_to("7", Some(12.5)), "/play/7?at=12.5");
    }

    #[test]
    fn a_queue_is_written_as_an_action_has_it() {
        let song = Stream { url: "/api/v2/modules/sample/1".into(), ..Stream::default() };
        let p = Play { queue: vec![Queued::Item("7".into()), Queued::Stream(Box::new(song.clone()))], stream: song, ..Play::default() };
        let v = json!(p);
        assert_eq!((v["queue"][0].as_str(), v["queue"][1]["url"].as_str()), (Some("7"), Some("/api/v2/modules/sample/1")));
    }
}
