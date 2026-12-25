//! The made-up server's play queue, as the real one keeps it: one per sign-in, changed at a version, with the shuffled
//! order kept here, and at most 1000 entries and 100 played ones.
//!
//! Made-up titles: a number is a film (101 is Movie 1), `song-A-B` a song, `ep-N` an episode of a made-up show, and
//! `album-N` stands for the songs `song-N-1` to `song-N-3`.

use std::collections::HashMap;

use serde_json::{Value, json};

const MOST: usize = 1000;
const MOST_PLAYED: usize = 100;
const COUNTDOWN: u32 = 8;

/// What a made-up title is.
pub struct Title {
    pub id: String,
    pub name: String,
    pub subtitle: Option<String>,
    /// `track`, `movie` or `episode`.
    pub kind: &'static str,
    pub has_video: bool,
    pub runtime_ms: i64,
}

impl Title {
    pub fn picture(&self) -> String {
        format!("{}-poster", self.id)
    }

    /// The kind a playback says: `music`, `film` or `episode`.
    pub fn playing(&self) -> &'static str {
        match self.kind {
            "track" => "music",
            "episode" => "episode",
            _ => "film",
        }
    }
}

/// The title with this id, if the made-up server has one.
pub fn title(id: &str) -> Option<Title> {
    let made = |name: String, subtitle: Option<String>, kind: &'static str, has_video: bool| Title {
        id: id.to_owned(),
        name,
        subtitle,
        kind,
        has_video,
        runtime_ms: 20_000,
    };
    if let Some(rest) = id.strip_prefix("song-") {
        return Some(made(format!("Song {rest}"), Some("Made-up Band".into()), "track", false));
    }
    if let Some(number) = id.strip_prefix("ep-").and_then(|number| number.parse::<u32>().ok()) {
        return Some(made(format!("Episode {number}"), Some(format!("Made-up Show · E{number}")), "episode", true));
    }
    let number = id.parse::<u32>().ok()?;
    Some(made(format!("Movie {}", number % 100), None, "movie", true))
}

/// What a title stands for: an album is its songs.
fn expand(id: &str) -> Option<Vec<String>> {
    if let Some(album) = id.strip_prefix("album-") {
        return Some((1..=3).map(|song| format!("song-{album}-{song}")).collect());
    }
    title(id).map(|_| vec![id.to_owned()])
}

#[derive(Clone, Debug)]
struct Entry {
    id: u64,
    item: String,
    played: bool,
    base: f64,
}

/// One sign-in's queue.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    pub version: i64,
    entries: Vec<Entry>,
    current: Option<u64>,
    shuffle: bool,
    repeat: String,
    seed: u64,
    made: u64,
}

fn rank(seed: u64, id: u64) -> u64 {
    let mut x = seed ^ id.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Why a change was refused: the status, the code, and the queue as it is when it was stale.
pub struct Refused {
    pub status: u16,
    pub code: &'static str,
    pub detail: &'static str,
    pub current: Option<Value>,
}

fn refused(status: u16, code: &'static str, detail: &'static str) -> Refused {
    Refused { status, code, detail, current: None }
}

impl Queue {
    fn index_of(&self, entry: u64) -> Option<usize> {
        self.entries.iter().position(|each| each.id == entry)
    }

    fn settle(&mut self) {
        if !self.shuffle {
            for (at, entry) in self.entries.iter_mut().enumerate() {
                entry.base = at as f64;
            }
        }
    }

    fn prune(&mut self) {
        let current = self.current;
        let played = self.entries.iter().filter(|entry| entry.played && Some(entry.id) != current).count();
        let mut extra = played.saturating_sub(MOST_PLAYED);
        self.entries.retain(|entry| {
            if extra > 0 && entry.played && Some(entry.id) != current {
                extra -= 1;
                false
            } else {
                true
            }
        });
    }

    fn shuffle_tail(&mut self) {
        let from = self.current.and_then(|current| self.index_of(current)).map_or(0, |at| at + 1);
        let seed = self.seed;
        self.entries[from..].sort_by_key(|entry| (rank(seed, entry.id), entry.id));
    }

    fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        if on {
            self.seed = 7919 + self.version as u64 * 31;
            self.shuffle = true;
            self.shuffle_tail();
        } else {
            self.entries.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.id.cmp(&b.id)));
            self.shuffle = false;
            self.settle();
        }
    }

    fn add(&mut self, items: &[String], next: bool) -> Result<(), Refused> {
        self.prune();
        if self.entries.len() + items.len() > MOST {
            return Err(refused(413, "queue_full", "The queue holds 1000 titles at most."));
        }
        let at = if next {
            self.current.and_then(|current| self.index_of(current)).map_or(self.entries.len(), |at| at + 1)
        } else {
            self.entries.len()
        };
        let from = if next {
            if at == 0 { f64::NEG_INFINITY } else { self.entries[at - 1].base }
        } else {
            self.entries.iter().map(|entry| entry.base).fold(f64::NEG_INFINITY, f64::max)
        };
        let to = self.entries.iter().map(|entry| entry.base).filter(|base| *base > from).fold(f64::INFINITY, f64::min);
        let mut first = None;
        for (at_item, item) in items.iter().enumerate() {
            self.made += 1;
            let id = self.made;
            let n = at_item as f64;
            let base = match (from.is_finite(), to.is_finite()) {
                (true, true) => from + (to - from) * (n + 1.0) / (items.len() as f64 + 1.0),
                (true, false) => from + n + 1.0,
                (false, true) => to - (items.len() as f64 - n),
                (false, false) => n,
            };
            self.entries.insert(at + at_item, Entry { id, item: item.clone(), played: false, base });
            first.get_or_insert(id);
        }
        if self.current.is_none() {
            self.current = first;
        }
        self.settle();
        Ok(())
    }

    /// The queue as the contract has it.
    pub fn json(&self) -> Value {
        let items: Vec<Value> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let made = title(&entry.item)?;
                Some(json!({"entryId": entry.id.to_string(), "itemId": entry.item, "title": made.name,
                    "subtitle": made.subtitle, "picture": made.picture(), "kind": made.kind,
                    "hasVideo": made.has_video, "runtimeMs": made.runtime_ms, "played": entry.played}))
            })
            .collect();
        let mut queue = json!({"version": self.version, "items": items, "shuffle": self.shuffle,
            "repeat": if self.repeat.is_empty() { "off" } else { &self.repeat }});
        if let Some(current) = self.current.filter(|current| self.index_of(*current).is_some()) {
            queue["current"] = json!(current.to_string());
        }
        queue
    }

    /// The titles in order, and the one that plays.
    pub fn items(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.item.clone()).collect()
    }

    pub fn current_item(&self) -> Option<&str> {
        let at = self.current.and_then(|current| self.index_of(current))?;
        Some(&self.entries[at].item)
    }

    pub fn current_entry(&self) -> Option<String> {
        self.current.map(|current| current.to_string())
    }

    fn save(&mut self) {
        self.prune();
        self.version += 1;
    }

    /// Takes a change, at a version. A change that doesn't say its version is refused, and so is one that is old.
    fn edit(
        &mut self,
        wanted: Option<i64>,
        change: impl FnOnce(&mut Queue) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let Some(wanted) = wanted else {
            return Err(refused(428, "version_needed", "Say which version of the queue this is based on."));
        };
        if wanted != self.version {
            return Err(Refused {
                status: 412,
                code: "stale_queue",
                detail: "The queue changed since that version.",
                current: Some(self.json()),
            });
        }
        // A refused change leaves the queue as it was.
        let kept = self.clone();
        match change(self) {
            Ok(()) => {
                self.save();
                Ok(())
            }
            Err(refusal) => {
                *self = kept;
                Err(refusal)
            }
        }
    }

    fn start(&mut self, items: &[String], start: Option<usize>, shuffle: bool) -> Result<(), Refused> {
        let mut all = Vec::new();
        let mut starts = Vec::new();
        for item in items {
            let held = expand(item).ok_or_else(|| refused(404, "not_found", "There is no such title."))?;
            starts.push(all.len());
            all.extend(held);
        }
        if all.len() > MOST {
            return Err(refused(413, "queue_full", "The queue holds 1000 titles at most."));
        }
        let first = match start {
            Some(at) => *starts.get(at).ok_or_else(|| refused(422, "invalid", "There is no title at that index."))?,
            None => 0,
        };
        self.entries.clear();
        self.current = None;
        self.shuffle = false;
        self.add(&all, false)?;
        self.current = self.entries.get(first).map(|entry| entry.id);
        if shuffle && !self.entries.is_empty() {
            let chosen = self.entries.remove(first.min(self.entries.len() - 1));
            self.entries.insert(0, chosen);
            self.set_shuffle(true);
        }
        Ok(())
    }

    /// Another sign-in's queue, as a copy of its own.
    fn copied(from: &Queue) -> Queue {
        let mut copy =
            Queue { shuffle: from.shuffle, repeat: from.repeat.clone(), seed: from.seed, ..Queue::default() };
        for entry in &from.entries {
            copy.made += 1;
            let id = copy.made;
            if from.current == Some(entry.id) {
                copy.current = Some(id);
            }
            copy.entries.push(Entry { id, item: entry.item.clone(), played: entry.played, base: entry.base });
        }
        copy
    }
}

/// One sign-in: whose it is, what it is called, and its queue.
#[derive(Clone, Debug, Default)]
pub struct Session {
    pub account: String,
    pub device: String,
    pub queue: Queue,
    /// A made-up clock: higher is newer.
    pub changed: u64,
}

/// What a request to the queue's routes came to: the status and the body, and the version to tell the live stream of.
pub struct Answer {
    pub status: u16,
    pub body: Value,
    pub changed: Option<i64>,
}

#[derive(Default)]
pub struct Queues {
    sessions: HashMap<String, Session>,
    clock: u64,
}

fn problem(refusal: Refused) -> Answer {
    let mut body = json!({"title": "It can't be done", "status": refusal.status, "code": refusal.code,
        "detail": refusal.detail});
    if let Some(current) = refusal.current {
        body["current"] = current;
    }
    Answer { status: refusal.status, body, changed: None }
}

fn number(text: &str) -> Result<u64, Refused> {
    text.parse().map_err(|_| refused(404, "not_found", "There is no such entry."))
}

impl Queues {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// A made-up sign-in of an account with a queue of its own, as another device would have.
    pub fn seed(&mut self, session: &str, account: &str, device: &str, items: &[&str], current: usize) {
        let mut queue = Queue::default();
        let items: Vec<String> = items.iter().map(|item| (*item).to_owned()).collect();
        let _ = queue.start(&items, Some(current), false);
        queue.version = 1;
        let changed = self.tick();
        self.sessions.insert(
            session.to_owned(),
            Session { account: account.to_owned(), device: device.to_owned(), queue, changed },
        );
    }

    /// The session, started as a copy of the account's newest queue when it has none.
    fn ensure(&mut self, session: &str, account: &str) -> &mut Session {
        if !self.sessions.contains_key(session) {
            let newest = self
                .sessions
                .values()
                .filter(|other| other.account == account)
                .max_by_key(|other| other.changed)
                .map(|other| Queue::copied(&other.queue));
            let changed = self.tick();
            self.sessions.insert(
                session.to_owned(),
                Session {
                    account: account.to_owned(),
                    device: "This device".into(),
                    queue: newest.unwrap_or_default(),
                    changed,
                },
            );
        }
        self.sessions.get_mut(session).expect("just made")
    }

    /// What the session's queue is, for tests to look at.
    pub fn of(&mut self, session: &str, account: &str) -> Value {
        self.ensure(session, account).queue.json()
    }

    /// A change made as another screen of the same sign-in would make it: no version to check.
    pub fn elsewhere(&mut self, session: &str, account: &str, change: impl FnOnce(&mut Queue) -> Result<(), Refused>) {
        let at = self.tick();
        let found = self.ensure(session, account);
        let version = Some(found.queue.version);
        let _ = found.queue.edit(version, change);
        found.changed = at;
    }

    /// A page command's add: what the title stands for goes right after the one that plays, or at the end. The version
    /// it made, or `None` for a title that isn't there.
    pub fn add_title(&mut self, session: &str, account: &str, item: &str, next: bool) -> Option<i64> {
        let all = expand(item)?;
        let at = self.tick();
        let found = self.ensure(session, account);
        let version = Some(found.queue.version);
        found.queue.edit(version, |queue| queue.add(&all, next)).ok()?;
        found.changed = at;
        Some(found.queue.version)
    }

    /// The titles an `add` of this made-up id would put in.
    pub fn add_elsewhere(&mut self, session: &str, account: &str, item: &str, next: bool) {
        let items = [item.to_owned()];
        self.elsewhere(session, account, |queue| queue.add(&items, next));
    }

    /// An entry taken out as another screen of the same sign-in would.
    pub fn remove_elsewhere(&mut self, session: &str, account: &str, entry: &str) {
        let entry = entry.to_owned();
        self.elsewhere(session, account, |queue| {
            let id = number(&entry)?;
            let at = queue.index_of(id).ok_or_else(|| refused(404, "not_found", "There is no such entry."))?;
            queue.entries.remove(at);
            if queue.current == Some(id) {
                queue.current = queue.entries.get(at).map(|entry| entry.id);
            }
            queue.settle();
            Ok(())
        });
    }

    /// The next entry, as a second player of the same sign-in would ask for it when its title ends.
    pub fn advance_elsewhere(&mut self, session: &str, account: &str) {
        let from = self.ensure(session, account).queue.current_entry();
        if let Some(from) = from {
            self.advance(session, account, "next", &from, None);
        }
    }

    pub fn sessions_of(&self, account: &str, except: &str) -> Value {
        let mut found: Vec<(&String, &Session)> = self
            .sessions
            .iter()
            .filter(|(id, session)| {
                session.account == account && id.as_str() != except && !session.queue.entries.is_empty()
            })
            .collect();
        found.sort_by_key(|(_, session)| std::cmp::Reverse(session.changed));
        let queues: Vec<Value> = found
            .into_iter()
            .map(|(id, session)| {
                let mut summary = json!({"sessionId": id, "deviceName": session.device,
                    "changedAt": format!("2026-01-01T00:{:02}:{:02}Z", session.changed / 60 % 60, session.changed % 60)});
                if let Some(made) = session.queue.current_item().and_then(title) {
                    summary["current"] = json!({"title": made.name, "subtitle": made.subtitle, "picture": made.picture()});
                }
                summary
            })
            .collect();
        json!({"queues": queues})
    }

    /// `advanceQueue`: the queue, and the title to play when it moved. `ended` at the end with repeat off.
    pub fn advance(
        &mut self,
        session: &str,
        account: &str,
        direction: &str,
        from: &str,
        version: Option<i64>,
    ) -> Answer {
        let at = self.tick();
        let found = self.ensure(session, account);
        found.changed = at;
        if let Some(version) = version
            && version != found.queue.version
        {
            return problem(Refused {
                status: 412,
                code: "stale_queue",
                detail: "The queue changed since that version.",
                current: Some(found.queue.json()),
            });
        }
        let queue = &mut found.queue;
        let seen: Vec<u64> = queue.entries.iter().map(|entry| entry.id).collect();
        let here = from
            .parse::<u64>()
            .ok()
            .filter(|from| queue.current == Some(*from))
            .and_then(|from| seen.iter().position(|id| *id == from));
        let Some(here) = here else {
            return Answer { status: 200, body: json!({"queue": queue.json()}), changed: None };
        };
        let next = direction == "next";
        let repeat = queue.repeat.as_str();
        let target = if next {
            match repeat {
                "one" => Some(seen[here]),
                _ if here + 1 < seen.len() => Some(seen[here + 1]),
                "all" => Some(seen[0]),
                _ => None,
            }
        } else {
            match here {
                0 if repeat == "all" => seen.last().copied(),
                0 => Some(seen[0]),
                n => Some(seen[n - 1]),
            }
        };
        let Some(target) = target else {
            return Answer { status: 200, body: json!({"queue": queue.json(), "ended": true}), changed: None };
        };
        let wrapped = next && repeat == "all" && here + 1 == seen.len();
        let from = seen[here];
        if wrapped {
            for entry in &mut queue.entries {
                entry.played = false;
            }
        }
        if target != from || queue.repeat != "one" {
            if next
                && !wrapped
                && let Some(old) = queue.index_of(from)
            {
                queue.entries[old].played = true;
            }
            if let Some(new) = queue.index_of(target) {
                queue.entries[new].played = false;
            }
        }
        queue.current = Some(target);
        let item = queue.entries[queue.index_of(target).unwrap_or(0)].item.clone();
        let moved = target != from;
        if moved {
            queue.save();
        }
        Answer {
            status: 200,
            body: json!({"queue": queue.json(), "play": item}),
            changed: moved.then_some(queue.version),
        }
    }

    /// What plays after a title, for a playback's answer: the queue's next entry, or else the next episode.
    pub fn next_for(&mut self, session: &str, account: &str, item: &str) -> Option<Value> {
        let queue = &self.ensure(session, account).queue;
        let seen = &queue.entries;
        let here = queue
            .current
            .and_then(|current| seen.iter().position(|entry| entry.id == current && entry.item == item))
            .or_else(|| seen.iter().position(|entry| entry.item == item));
        let from_queue = here.and_then(|here| {
            let next = match queue.repeat.as_str() {
                "one" => seen.get(here),
                repeat => seen.get(here + 1).or_else(|| (repeat == "all").then(|| &seen[0])),
            };
            next.map(|entry| (entry.id, entry.item.clone()))
        });
        let (entry, next, reason) = match from_queue {
            Some((entry, next)) => (Some(entry), next, "queue"),
            None => {
                let number = item.strip_prefix("ep-")?.parse::<u32>().ok()?;
                (None, (number < 3).then(|| format!("ep-{}", number + 1))?, "episode")
            }
        };
        let made = title(&next)?;
        let mut up = json!({"itemId": next, "title": made.name, "subtitle": made.subtitle, "picture": made.picture(),
            "kind": made.kind, "reason": reason, "autoplay": true,
            "countdownSec": if made.kind == "track" { 0 } else { COUNTDOWN }});
        if let Some(entry) = entry {
            up["entryId"] = json!(entry.to_string());
        }
        Some(up)
    }

    /// The queue's routes, for one session: `method`, the path after `/api/v2`, the query, the body.
    pub fn answer(
        &mut self,
        (session, account): (&str, &str),
        method: &str,
        path: &str,
        query: &str,
        body: &Value,
    ) -> Option<Answer> {
        let version =
            query.split('&').find_map(|part| part.strip_prefix("version=")).and_then(|v| v.parse::<i64>().ok());
        let at = self.tick();
        let done = |answer: Result<(), Refused>, found: &mut Session| match answer {
            Ok(()) => {
                found.changed = at;
                Answer { status: 200, body: found.queue.json(), changed: Some(found.queue.version) }
            }
            Err(refusal) => problem(refusal),
        };
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .map(|list| list.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect())
                .unwrap_or_default()
        };
        match (method, path) {
            ("GET", "/queue") => {
                let found = self.ensure(session, account);
                // A sign-in that starts as a copy keeps it from now on, and says so.
                let copied = found.queue.version == 0 && !found.queue.entries.is_empty();
                if copied {
                    found.queue.save();
                }
                let (body, version) = (found.queue.json(), found.queue.version);
                Some(Answer { status: 200, body, changed: copied.then_some(version) })
            }
            ("GET", "/queues") => Some(Answer { status: 200, body: self.sessions_of(account, session), changed: None }),
            ("PUT", "/queue") => {
                let from = body["from"].as_str().map(str::to_owned);
                let source = from
                    .as_ref()
                    .and_then(|from| self.sessions.get(from))
                    .filter(|other| other.account == account)
                    .map(|other| other.queue.clone());
                let found = self.ensure(session, account);
                let asked = if let Some(from) = from {
                    let Some(source) = source else {
                        return Some(problem(refused(404, "not_found", "There is no such queue.")));
                    };
                    if !body["items"].is_null() || !body["start"].is_null() || !body["shuffle"].is_null() {
                        return Some(problem(refused(400, "invalid", "Give items, or from, and nothing else.")));
                    }
                    let _ = from;
                    found.queue.edit(version, |queue| {
                        let copy = Queue::copied(&source);
                        (queue.entries, queue.current, queue.shuffle, queue.repeat, queue.seed, queue.made) =
                            (copy.entries, copy.current, copy.shuffle, copy.repeat, copy.seed, copy.made);
                        Ok(())
                    })
                } else {
                    let items = strings(&body["items"]);
                    let start = body["start"].as_u64().map(|start| start as usize);
                    let shuffle = body["shuffle"].as_bool().unwrap_or(false);
                    found.queue.edit(version, |queue| queue.start(&items, start, shuffle))
                };
                Some(done(asked, found))
            }
            ("PATCH", "/queue") => {
                let found = self.ensure(session, account);
                let asked = found.queue.edit(version, |queue| {
                    if let Some(on) = body["shuffle"].as_bool() {
                        queue.set_shuffle(on);
                    }
                    if let Some(repeat) = body["repeat"].as_str() {
                        queue.repeat = repeat.to_owned();
                    }
                    Ok(())
                });
                Some(done(asked, found))
            }
            ("POST", "/queue/items") => {
                let items = strings(&body["items"]);
                let next = body["at"] == "next";
                let found = self.ensure(session, account);
                let asked = found.queue.edit(version, |queue| {
                    let mut all = Vec::new();
                    for item in &items {
                        all.extend(expand(item).ok_or_else(|| refused(404, "not_found", "There is no such title."))?);
                    }
                    queue.add(&all, next)
                });
                Some(done(asked, found))
            }
            ("PUT", "/queue/current") => {
                let entry = number(body["entryId"].as_str().unwrap_or_default());
                let found = self.ensure(session, account);
                let asked = found.queue.edit(version, |queue| {
                    let entry = entry?;
                    let at =
                        queue.index_of(entry).ok_or_else(|| refused(404, "not_found", "There is no such entry."))?;
                    if let Some(old) = queue.current.and_then(|current| queue.index_of(current)) {
                        queue.entries[old].played = true;
                    }
                    queue.entries[at].played = false;
                    queue.current = Some(entry);
                    Ok(())
                });
                Some(done(asked, found))
            }
            ("POST", "/queue/advance") => {
                let direction = body["direction"].as_str().unwrap_or("next").to_owned();
                let from = body["from"].as_str().unwrap_or_default().to_owned();
                // The title to play, when it moved, is in `play`; the route that has the playback's words adds it.
                Some(self.advance(session, account, &direction, &from, version))
            }
            _ => {
                let rest = path.strip_prefix("/queue/items/")?;
                let (entry, position) = match rest.strip_suffix("/position") {
                    Some(entry) => (entry, true),
                    None => (rest, false),
                };
                let entry = number(entry);
                let found = self.ensure(session, account);
                let asked = match (method, position) {
                    ("DELETE", false) => found.queue.edit(version, |queue| {
                        let entry = entry?;
                        let at = queue
                            .index_of(entry)
                            .ok_or_else(|| refused(404, "not_found", "There is no such entry."))?;
                        queue.entries.remove(at);
                        if queue.current == Some(entry) {
                            queue.current = queue
                                .entries
                                .get(at)
                                .or_else(|| at.checked_sub(1).and_then(|before| queue.entries.get(before)))
                                .map(|entry| entry.id);
                        }
                        queue.settle();
                        Ok(())
                    }),
                    ("PUT", true) => {
                        let index = body["index"].as_u64().unwrap_or(0) as usize;
                        found.queue.edit(version, |queue| {
                            let entry = entry?;
                            let at = queue
                                .index_of(entry)
                                .ok_or_else(|| refused(404, "not_found", "There is no such entry."))?;
                            let moved = queue.entries.remove(at);
                            queue.entries.insert(index.min(queue.entries.len()), moved);
                            queue.settle();
                            Ok(())
                        })
                    }
                    _ => return None,
                };
                Some(done(asked, found))
            }
        }
    }
}
