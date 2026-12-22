// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays for a module without a page: an episode, a station, a live address
//! (`extends.players` with `open: true`, and playOpen).

use crate::{
    WittyHost,
    host::{Play, State, missing},
    made,
};
use std::time::Duration;
use witty_api::{
    Problem,
    module::{ModuleClient, NowPlaying, Person, PlayOpen, PlayRef, Playing, PlayingKind, RatingValue},
};
use witty_hostkit::routes::{self, Auth};
use witty_screens::{Action, PlayRef as PageRef, Stream};

/// How long the module has to say what plays.
const WITHIN: Duration = Duration::from_secs(30);

/// How long the address of a stream or its picture is good for.
const LASTS: Duration = Duration::from_secs(6 * 3600);

/// The most a queue may have.
const MOST_QUEUE: usize = 500;

/// The most bytes what a player asks a module's route for may be.
const MOST_ANSWER: usize = 16 << 10;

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

/// Whether a rating is within a person's limit. One the host doesn't know is held to be over any.
fn fits(person: &Person, rating: Option<&RatingValue>) -> bool {
    let Some(r) = rating.filter(|_| crate::host::is_limited(person)) else { return true };
    made::rating_age(&r.system, &r.value).is_some_and(|age| person.max_age.is_none_or(|most| age <= most))
}

/// The kind of play something counts as.
fn kind_of(p: &Playing) -> &'static str {
    if matches!(p.kind, PlayingKind::Music) { "music" } else { "video" }
}

impl Play {
    /// Takes what plays from here on.
    fn starts(&mut self, p: &Playing) {
        self.title = p.title.trim().to_owned();
        self.subtitle = p.subtitle.clone().filter(|t| !t.is_empty());
        (self.picture, self.first_picture) = (p.picture.clone(), p.picture.clone());
        (self.live, self.keep) = (p.live == Some(true), p.keep == Some(true));
        self.item = self.item.take().or_else(|| p.item.clone());
        self.kind = kind_of(p).to_owned();
        self.playing = Playing { queue: vec![], start: None, ..p.clone() };
    }
}

impl State {
    /// Whether a person may play a stream a module names now: its kind, its rating, and the item whose
    /// history it is.
    fn may_hear(&self, person: &Person, p: &Playing) -> bool {
        self.may_play(person, kind_of(p)).is_ok()
            && fits(person, p.rating.as_ref())
            && p.item.as_ref().is_none_or(|i| self.item_for(Some(person), i).is_ok())
    }

    /// Where a person stopped in an item, when they didn't finish it.
    fn left_at(&self, person: &Person, item: Option<&str>) -> Option<f64> {
        self.history.get(&person.id)?.get(item?).filter(|r| r.done != Some(true))?.position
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

    /// The address of a route with a ticket for a person, good for as long as what plays says.
    fn ticketed(&self, route: &str, person: &Person, p: &Playing) -> String {
        let path = route.split('?').next().unwrap_or_default();
        let ticket =
            self.mint_ticket(path, Some(person.clone()), p.ttl.and_then(|t| u64::try_from(t).ok()).map_or(LASTS, Duration::from_secs));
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
                    if let Some(group) = witty_manifest::media_group(&kind) {
                        s.may_play(&person, group)?;
                    }
                    let kept = s.history.get(&person.id).and_then(|h| h.get(id)).filter(|r| r.done != Some(true)).and_then(|r| r.position);
                    let library = s.item_for(Some(&person), id)?.library.clone();
                    let library = s.kind_of_library(&library).cloned().unwrap_or_default();
                    let takes =
                        players.any(|p| p.media_kinds.contains(&kind) && witty_manifest::kinds_rank(&p.kinds, &kind, &library).is_some());
                    (kept, takes)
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
        self.playable(&p)?;
        if p.item.is_some() && what.item.is_some() && p.item != what.item {
            return Err(unplayable("item is for a key, and names the item whose history it is"));
        }
        let start = usize::try_from(p.start.unwrap_or(0)).unwrap_or(usize::MAX);
        if p.queue.len() > MOST_QUEUE || (start >= p.queue.len() && !(p.queue.is_empty() && start == 0)) {
            return Err(unplayable("start is one of queue, which has at most 500"));
        }
        for q in &p.queue {
            self.playable(q)?;
            if !q.queue.is_empty() {
                return Err(unplayable("what is in a queue has no queue of its own"));
            }
        }
        if p.queue.get(start).is_some_and(|q| q.stream != p.stream) {
            return Err(unplayable("the one of queue at start is what plays"));
        }
        let mut s = self.state();
        if !s.may_hear(person, &p) {
            // Why is said only of the person's own time and kinds, never of what is over their limit.
            s.may_play(person, kind_of(&p))?;
            return Err(missing("item", what.item.as_deref().or(what.key.as_deref()).unwrap_or_default()));
        }
        let left = s.left_at(person, p.item.as_deref().filter(|_| what.item.is_none()));
        // What the person may not play is as if the module hadn't listed it.
        let mut place = 0;
        let mut queue = vec![];
        for (n, q) in p.queue.iter().enumerate() {
            if n == start {
                place = queue.len();
            }
            if n == start || s.may_hear(person, q) {
                queue.push(q.clone());
            }
        }
        // The person may have been signed out, or the session ended, while the module thought.
        let play = s.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
        play.starts(&p);
        (play.queue, play.place) = (queue, place);
        drop(s);
        Ok(self.handed(session, person, p.at.or(at).or(left), p))
    }

    /// Checks one stream a module says to play.
    fn playable(&self, p: &Playing) -> Result<(), Problem> {
        if p.title.trim().is_empty() || p.title.chars().count() > MOST_TEXT {
            return Err(unplayable("the title is 1 to 200 characters"));
        }
        if p.subtitle.as_ref().is_some_and(|s| s.chars().count() > MOST_TEXT) {
            return Err(unplayable("the subtitle is at most 200 characters"));
        }
        if [p.duration, p.at].into_iter().flatten().any(|d| !d.is_finite() || d < 0.0) {
            return Err(unplayable("the duration and at are 0 or more"));
        }
        if p.ttl.is_some_and(|t| !(120..=LASTS.as_secs()).contains(&u64::try_from(t).unwrap_or(0))) {
            return Err(unplayable("ttl is 120 to 21600 seconds"));
        }
        self.play_route(&p.stream, 1024).map_err(|why| unplayable(format!("stream {why}")))?;
        for (name, r) in [("picture", &p.picture), ("nowPlaying", &p.now_playing), ("renew", &p.renew)] {
            if let Some(r) = r {
                self.play_route(r, 512).map_err(|why| unplayable(format!("{name} {why}")))?;
            }
        }
        for (name, r) in [("next", &p.next), ("previous", &p.previous)] {
            if r.as_ref().is_some_and(|r| one_of(r).is_none()) {
                return Err(unplayable(format!("{name} is exactly one of item and key")));
            }
        }
        Ok(())
    }

    /// What an app is given to play.
    fn handed(&self, session: &str, person: &Person, at: Option<f64>, p: Playing) -> Opened {
        Opened {
            session: session.to_owned(),
            stream: self.ticketed(&p.stream, person, &p),
            picture: p.picture.as_ref().map(|r| self.ticketed(r, person, &p)),
            at: if p.live == Some(true) { 0.0 } else { at.unwrap_or(0.0) },
            playing: p,
        }
    }

    /// Goes on to what comes next, or back to what came before: through the queue, and past its ends to
    /// what the module said (`next` and `previous`), for which it is asked again. `None` when nothing comes.
    /// Within the queue the session stays the same; otherwise it ends once the other has begun.
    ///
    /// # Errors
    /// There is no such session, or what [`open_play`](Self::open_play) says; the session goes on then.
    pub async fn play_on(&self, session: &str, forward: bool) -> Result<Option<Opened>, Problem> {
        let (play, person) = self.under_way(session)?;
        let place = if forward { play.place.checked_add(1) } else { play.place.checked_sub(1) };
        if let Some((n, p)) = place.and_then(|n| Some((n, play.queue.get(n)?.clone()))) {
            let mut s = self.state();
            if !s.may_hear(&person, &p) {
                s.may_play(&person, kind_of(&p))?;
                return Err(missing("session", session));
            }
            let left = s.left_at(&person, p.item.as_deref());
            let play = s.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
            play.place = n;
            // Each has its own history, and none is the key's that began the queue.
            (play.item, play.key, play.position) = (None, None, None);
            play.starts(&p);
            drop(s);
            return Ok(Some(self.handed(session, &person, p.at.or(left), p)));
        }
        // Past an end of the queue it is what the one there says.
        let Some(what) = (if forward { play.playing.next } else { play.playing.previous }) else { return Ok(None) };
        let opened = self.open_play(&person, &what, None).await?;
        self.stop_play(session);
        Ok(Some(opened))
    }

    /// Answers a page's play action of a module's key (`{module, key}` in its params, and `at` when it says
    /// where to begin) with a play action of streams, as a server does. Its addresses are under
    /// `/api/v2/modules/<id>/`, and those of the session under `/api/v2/playbacks/`: `renew`
    /// ([`renew_play`](Self::renew_play)) and `now` ([`now_playing`](Self::now_playing)).
    ///
    /// # Errors
    /// It isn't a play action of a key of this module, or what [`open_play`](Self::open_play) says.
    pub async fn play_action(&self, person: &Person, a: &Action) -> Result<Action, Problem> {
        let text = |k: &str| a.params.get(k).and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
        let (module, key) = (text("module"), text("key"));
        if a.kind != "play" || !a.item.is_empty() || !a.url.is_empty() || key.is_empty() {
            return Err(Problem::mismatch("a play action of a module's key has module and key in its params, and no item or url"));
        }
        if module != self.manifest().id {
            return Err(missing("module", &module));
        }
        let at = a.params.get("at").and_then(serde_json::Value::as_f64);
        let o = self.open_play(person, &PlayRef { key: Some(key), ..Default::default() }, at).await?;
        let play = self.under_way(&o.session)?.0;
        let first = self.as_stream(&o);
        if play.queue.is_empty() {
            return Ok(Action::stream(first));
        }
        let list: Vec<Stream> = play
            .queue
            .iter()
            .enumerate()
            .map(|(n, p)| if n == play.place { first.clone() } else { self.as_stream(&self.handed(&o.session, person, p.at, p.clone())) })
            .collect();
        Action::streams(&list, play.place).ok_or_else(|| unplayable("nothing in its queue may be played"))
    }

    /// Something that was opened, as an app's player is given it.
    pub fn as_stream(&self, o: &Opened) -> Stream {
        let p = &o.playing;
        let ours = |route: &str| format!("/api/v2/modules/{}{route}", self.manifest().id);
        let of = |what: &str| format!("/api/v2/playbacks/{}/{what}", o.session);
        let to = |r: &PlayRef| PageRef {
            item: r.item.clone().unwrap_or_default(),
            key: r.key.clone().unwrap_or_default(),
            title: r.title.clone().unwrap_or_default(),
        };
        Stream {
            url: ours(&o.stream),
            kind: kind_of(p).into(),
            content_type: p.content_type.clone().unwrap_or_default(),
            title: p.title.trim().to_owned(),
            subtitle: p.subtitle.clone().unwrap_or_default(),
            picture: o.picture.as_deref().map(ours).unwrap_or_default(),
            live: p.live == Some(true),
            duration: p.duration.unwrap_or_default(),
            at: o.at,
            keep: p.keep == Some(true),
            item: p.item.clone().unwrap_or_default(),
            session: o.session.clone(),
            now_playing: p.now_playing.as_ref().map(|_| of("now")).unwrap_or_default(),
            ttl: p.ttl.and_then(|t| u32::try_from(t).ok()).unwrap_or(LASTS.as_secs() as u32),
            renew: of("renew"),
            cast: p.cast == Some(true),
            muted: p.muted == Some(true),
            next: p.next.as_ref().map(to),
            previous: p.previous.as_ref().map(to),
        }
    }

    /// A play session that is running, and who plays.
    fn under_way(&self, session: &str) -> Result<(Play, Person), Problem> {
        let s = self.state();
        let play = s.plays.get(session).cloned().ok_or_else(|| missing("session", session))?;
        let person = s.people.iter().find(|p| p.id == play.person).cloned().ok_or_else(|| missing("person", &play.person))?;
        Ok((play, person))
    }

    /// New addresses for a play session, 60 seconds before those it has run out. Whether the person may
    /// still play it is asked again. The module is asked when it said where (`Playing.renew`); otherwise
    /// the same routes get a new ticket.
    ///
    /// # Errors
    /// There is no such session, the person may not play it any more, or the module's answer can't be
    /// played (WM4058).
    pub async fn renew_play(&self, session: &str) -> Result<Opened, Problem> {
        let (play, person) = self.under_way(session)?;
        let mut p = play.playing;
        if let Some(route) = p.renew.clone() {
            let bytes = self.ask_route(&route, &person, &p).await?.ok_or_else(|| unplayable("renew answered nothing"))?;
            let new: Playing = serde_json::from_slice(&bytes).map_err(unplayable)?;
            self.playable(&new)?;
            (p.stream, p.content_type, p.ttl) = (new.stream, new.content_type.or(p.content_type), new.ttl);
            p.picture = new.picture.or(p.picture);
        }
        let mut s = self.state();
        s.may_play(&person, &play.kind)?;
        if play.item.as_ref().is_some_and(|i| s.item_for(Some(&person), i).is_err()) || !s.may_hear(&person, &p) {
            return Err(missing("session", session));
        }
        let play = s.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
        play.playing = p.clone();
        let (at, picture) = (play.position, play.picture.clone());
        drop(s);
        // What plays now may have a picture of its own.
        Ok(self.handed(session, &person, at, Playing { picture: picture.or(p.picture.clone()), ..p }))
    }

    /// What a route of the module's answers a player for a person: `None` for 204.
    async fn ask_route(&self, route: &str, person: &Person, p: &Playing) -> Result<Option<Vec<u8>>, Problem> {
        let ask = axum::http::Request::get(self.ticketed(route, person, p)).body(axum::body::Body::empty());
        let answer = self.request(None, ask.map_err(unplayable)?).await?;
        if answer.status() == axum::http::StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if !answer.status().is_success() {
            return Err(unplayable(format!("{route} answered {}", answer.status())));
        }
        let bytes = axum::body::to_bytes(answer.into_body(), MOST_ANSWER).await.map_err(unplayable)?;
        Ok(Some(bytes.to_vec()))
    }

    /// What plays now, as an app asks every 15 seconds: the module's route is asked when it named one
    /// (`Playing.nowPlaying`), and what changeSession said counts without one. The picture has its ticket.
    ///
    /// # Errors
    /// There is no such session, or the route's answer isn't what plays now (WM4058).
    pub async fn now_playing(&self, session: &str) -> Result<NowPlaying, Problem> {
        let (play, person) = self.under_way(session)?;
        if let Some(route) = &play.playing.now_playing
            && let Some(bytes) = self.ask_route(route, &person, &play.playing).await?
        {
            let now: NowPlaying = serde_json::from_slice(&bytes).map_err(unplayable)?;
            self.sayable(now.title.as_deref(), now.subtitle.as_deref(), now.picture.as_deref()).map_err(unplayable)?;
            let mut s = self.state();
            let play = s.plays.get_mut(session).ok_or_else(|| missing("session", session))?;
            play.says(now.title, now.subtitle, now.picture);
        }
        let (play, _) = self.under_way(session)?;
        Ok(NowPlaying {
            title: Some(play.title),
            // An empty one says that there is none any more.
            subtitle: Some(play.subtitle.unwrap_or_default()),
            picture: play.picture.as_ref().map(|r| self.ticketed(r, &person, &play.playing)),
        })
    }

    /// Checks what is to be shown of what plays now.
    pub(crate) fn sayable(&self, title: Option<&str>, subtitle: Option<&str>, picture: Option<&str>) -> Result<(), String> {
        let long = |t: &str| t.chars().count() > MOST_TEXT;
        if title.is_some_and(|t| t.trim().is_empty() || long(t)) || subtitle.is_some_and(long) {
            return Err("title is 1 to 200 characters, and subtitle at most 200".into());
        }
        picture.filter(|r| !r.is_empty()).map_or(Ok(()), |r| self.play_route(r, 512).map_err(|why| format!("picture {why}")))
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
