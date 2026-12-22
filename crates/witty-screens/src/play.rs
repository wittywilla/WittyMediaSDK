// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a `play` action plays besides a title: a stream this server made, a queue of them, or
//! something of a module's own by its key. The names are those of module API 7's `Playing`,
//! `PlayOpen` and `PlayRef`, so what a module answers there is what an app is sent here.

use crate::cards::stream_path;
use crate::{Action, Props, PropsExt};
use serde::Deserialize;
use serde_json::Value;

/// How often an app asks for what is on now ([`Stream::now_playing`]) while it plays, in seconds.
pub const NOW_PLAYING_SEC: u32 = 15;
/// How long before a stream's address runs out an app asks for a fresh one, in seconds.
pub const RENEW_BEFORE_SEC: u32 = 60;
/// The most a queue holds.
const QUEUE: usize = 500;
/// The most characters of a title, a subtitle and a key, as in module API 7.
const TEXT: usize = 200;

wire! {
    /// Something of a module's to play next or before: exactly one of item and key.
    PlayRef {
        ;
        /// A title of the library.
        item: String,
        /// The module's own name of it.
        key: String,
        /// What the player shows for it before it plays.
        title: String,
    }
}

wire! {
    /// A stream this server made, as the app's own player plays it.
    Stream {
        /// Its address: a path under /api/v2/, with its ticket.
        url: String,
        ;
        /// What it counts as: video or music.
        kind: String,
        /// Its media type, such as audio/mpeg, so a player needn't guess.
        content_type: String,
        /// What the player shows.
        title: String,
        /// The line under the title.
        subtitle: String,
        /// The picture's address: a path under /api/v2/, with its ticket.
        picture: String,
        /// It has no beginning or end: no time line, and at and keep mean nothing.
        live: bool,
        /// Seconds, when known.
        #[serde(serialize_with = "crate::wire::whole")]
        duration: f64,
        /// Seconds in to begin at.
        #[serde(serialize_with = "crate::wire::whole")]
        at: f64,
        /// The app says how far it is as it does for a title: of item, else of session.
        keep: bool,
        /// The title whose history it is, and whose picture it has without one of its own.
        item: String,
        /// The play session the server made for it.
        session: String,
        /// Where what is on now is asked for while it plays: a path under /api/v2/ that answers title,
        /// subtitle and picture, each left out when it stays as it was.
        now_playing: String,
        /// How many seconds its addresses are good for, from when they came.
        ttl: u32,
        /// Where a fresh one is asked for before then: a path under /api/v2/ that answers a Stream.
        renew: String,
        /// It may be sent to another device, which plays the same addresses without signing in.
        cast: bool,
        /// It starts without sound.
        muted: bool,
        /// What the player goes on with when it ends.
        next: Option<PlayRef>,
        /// What previous plays.
        previous: Option<PlayRef>,
    }
}

/// One thing in a play queue.
#[derive(Debug, Clone, PartialEq)]
pub enum Queued {
    /// A title, by its ID.
    Item(String),
    /// A stream.
    Stream(Box<Stream>),
}

impl Queued {
    /// The queue a list is, as a play action has it in `queue`: IDs of titles and streams. `None` when
    /// something in it can't be played.
    pub fn list(v: &Value) -> Option<Vec<Self>> {
        queue(v)
    }
}

fn short(s: &str) -> bool {
    s.chars().count() <= TEXT && !s.chars().any(char::is_control)
}

impl PlayRef {
    fn sound(&self) -> bool {
        self.item.is_empty() != self.key.is_empty() && short(&self.item) && short(&self.key) && short(&self.title)
    }
}

impl Stream {
    /// Whether an app can play it: every address is a path of this server's.
    pub fn sound(&self) -> bool {
        let path = |p: &str| p.is_empty() || stream_path(p);
        let time = |s: f64| s.is_finite() && s >= 0.0;
        stream_path(&self.url)
            && [&self.picture, &self.now_playing, &self.renew].into_iter().all(|p| path(p))
            && matches!(self.kind.as_str(), "" | "video" | "music")
            && [&self.title, &self.subtitle, &self.item, &self.session, &self.content_type].into_iter().all(|s| short(s))
            && time(self.duration)
            && time(self.at)
            && [&self.next, &self.previous].into_iter().flatten().all(PlayRef::sound)
    }
}

/// A stream from an address and the values beside it, without those of the queue.
fn stream(url: &str, params: &Props) -> Option<Stream> {
    let mut all = params.clone();
    for own in ["queue", "start", "shuffle"] {
        all.remove(own);
    }
    all.insert("url".into(), url.into());
    Stream::deserialize(serde_json::to_value(all).ok()?).ok()
}

/// What a `queue` holds, when all of it can be played.
fn queue(v: &Value) -> Option<Vec<Queued>> {
    let list = v.as_array().filter(|l| !l.is_empty() && l.len() <= QUEUE)?;
    list.iter()
        .map(|q| match q {
            Value::String(id) => (!id.is_empty() && short(id)).then(|| Queued::Item(id.clone())),
            _ => Stream::deserialize(q).ok().filter(Stream::sound).map(|s| Queued::Stream(Box::new(s))),
        })
        .collect()
}

/// Whether an app can carry a play action out: it is of exactly one of a title, a stream and a
/// module's key, and what is in its queue can be played too.
pub(crate) fn sound(a: &Action) -> bool {
    let (key, module) = (a.params.text("key"), a.params.text("module"));
    let one = [a.item.as_str(), a.url.as_str(), key].into_iter().filter(|s| !s.is_empty()).count() == 1;
    let start = usize::try_from(a.params.int("start", 0)).ok();
    one && (a.url.is_empty() || stream(&a.url, &a.params).is_some_and(|s| s.sound()))
        && (key.is_empty() || (short(key) && !module.is_empty() && short(module)))
        && a.params.get("queue").is_none_or(|q| queue(q).is_some_and(|q| start.is_some_and(|s| s < q.len())))
}

impl Action {
    /// Plays a stream this server made, in the app's own player.
    pub fn stream(s: Stream) -> Self {
        let mut params: Props = serde_json::to_value(&s).ok().and_then(|v| Props::deserialize(v).ok()).unwrap_or_default();
        params.remove("url");
        Self { kind: "play".into(), url: s.url, params, ..Self::default() }
    }

    /// Plays these streams one after another, from the one at `start`. `None`: there is none there.
    pub fn streams(list: &[Stream], start: usize) -> Option<Self> {
        let first = list.get(start)?.clone();
        Some(Self::stream(first).with("queue", serde_json::to_value(list).ok()?).with("start", start as u64))
    }

    /// Plays something of a module's by the module's own name of it, such as `station/7`. The app asks
    /// the server, which asks the module (playOpen) and answers a play action of a stream.
    pub fn play_key(module: impl Into<String>, key: impl Into<String>) -> Self {
        Self { kind: "play".into(), ..Self::default() }.with("module", module.into()).with("key", key.into())
    }

    /// The stream a play action plays, when it is of one.
    pub fn as_stream(&self) -> Option<Stream> {
        if self.kind != "play" || !sound(self) || self.url.is_empty() {
            return None;
        }
        stream(&self.url, &self.params)
    }

    /// The queue a play action starts, and which of it plays first. `None`: it plays the one thing.
    pub fn queued(&self) -> Option<(Vec<Queued>, usize)> {
        if self.kind != "play" || !sound(self) {
            return None;
        }
        Some((queue(self.params.get("queue")?)?, usize::try_from(self.params.int("start", 0)).ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: u32) -> Stream {
        Stream {
            url: format!("/api/v2/modules/madeupradio/songs/{n}?ticket=t"),
            title: format!("Song {n}"),
            keep: true,
            item: n.to_string(),
            ttl: 3600,
            renew: format!("/api/v2/modules/madeupradio/songs/{n}/fresh"),
            ..Stream::default()
        }
    }

    #[test]
    fn a_queue_of_streams_is_read_back_as_it_was_written() {
        let a = Action::streams(&[song(1), song(2)], 1).unwrap();
        assert!(sound(&a));
        assert_eq!(a.as_stream(), Some(song(2)));
        let (list, start) = a.queued().unwrap();
        assert_eq!((list.len(), start), (2, 1));
        assert!(Action::streams(&[song(1)], 1).is_none());
        assert!(!sound(&a.with("start", 2)), "it starts at one it has");
    }

    #[test]
    fn no_address_of_a_stream_leaves_the_server() {
        for bad in ["https://elsewhere.example/x", "//elsewhere/x", "/api/v2/../admin", "/media/x"] {
            assert!(!sound(&Action::stream(Stream { url: bad.into(), ..song(1) })), "{bad}");
            assert!(!sound(&Action::stream(Stream { picture: bad.into(), ..song(1) })), "{bad}");
            assert!(!sound(&Action::stream(Stream { now_playing: bad.into(), ..song(1) })), "{bad}");
            assert!(!sound(&Action::stream(Stream { renew: bad.into(), ..song(1) })), "{bad}");
            let list = [song(1), Stream { url: bad.into(), ..song(2) }];
            assert!(!sound(&Action::streams(&list, 0).unwrap()), "{bad} in a queue");
        }
    }

    #[test]
    fn a_key_is_of_a_module_and_alone() {
        assert!(sound(&Action::play_key("madeupradio", "station/7")));
        assert!(!sound(&Action::play_key("", "station/7")));
        assert!(!sound(&Action { item: "7".into(), ..Action::play_key("madeupradio", "station/7") }));
    }
}
