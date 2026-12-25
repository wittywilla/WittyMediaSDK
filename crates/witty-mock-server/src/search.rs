//! Search on the made-up server: titles of every kind in libraries of every kind, and what each account searched for
//! lately. The titles and names are made up.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use super::{State, body, refuse, reply, say};

/// The libraries: the id, the name and what it holds.
const LIBRARIES: [(&str, &str, &str); 11] = [
    ("1", "Movies", "movies"),
    ("2", "Shows", "shows"),
    ("3", "Songs", "music"),
    ("4", "Read aloud", "audiobooks"),
    ("5", "Talks", "podcasts"),
    ("6", "Shelves", "books"),
    ("7", "Arcade", "games"),
    ("8", "Albums", "photos"),
    ("9", "Stations", "radio"),
    ("10", "Clips", "videos"),
    ("11", "Attic", "something-new"),
];

/// The titles: the id, the library, the kind, the title, the year, and somebody in it. Each kind has a lantern.
const TITLES: [(&str, &str, &str, &str, i32, &str); 15] = [
    ("901", "11", "something-new", "Lantern in the attic", 0, ""),
    ("902", "1", "movie", "The Paper Lantern", 1987, "Ottoline Quickwater"),
    ("903", "2", "show", "Lantern Street", 2011, "Barnaby Threlk"),
    ("904", "3", "track", "Lantern Waltz", 2003, "The Tin Umbrellas"),
    ("905", "4", "track", "A Lantern for Winter", 1999, "Ottoline Quickwater"),
    ("906", "5", "track", "Lantern Talk", 2020, ""),
    ("907", "6", "book", "Lantern Keepers", 1954, "Barnaby Threlk"),
    ("908", "7", "something-new", "Lantern Maze", 1992, ""),
    ("909", "8", "photo", "Lantern festival", 2018, ""),
    ("910", "9", "something-new", "Lantern FM", 0, ""),
    ("911", "10", "video", "Folding a lantern", 2016, ""),
    ("912", "1", "movie", "Lantern Bay", 1972, "Barnaby Threlk"),
    ("913", "1", "movie", "Seven Tin Moons", 1995, "Ottoline Quickwater"),
    ("914", "3", "album", "Tin Moon Dances", 2001, "The Tin Umbrellas"),
    ("915", "2", "episode", "The Lantern Thief", 2012, "Barnaby Threlk"),
];
/// How many reels there are: more than a page of results.
const REELS: usize = 130;
/// The first reel's id.
const REEL: usize = 2001;
/// The most searches an account keeps.
const RECENT: usize = 10;

/// What tests may change of it, and what was searched for.
#[derive(Default)]
pub(crate) struct Kept {
    recent: Mutex<HashMap<String, Vec<String>>>,
    fails: AtomicBool,
    forgetting_fails: AtomicBool,
    slow: Mutex<Option<(String, Duration)>>,
}

impl super::Mock {
    /// Makes searching fail, as a busy server does, or stop failing.
    pub fn searching_fails(&self, fails: bool) {
        self.state.search.fails.store(fails, Ordering::Relaxed);
    }

    /// Makes forgetting a recent search fail, or stop failing.
    pub fn forgetting_fails(&self, fails: bool) {
        self.state.search.forgetting_fails.store(fails, Ordering::Relaxed);
    }

    /// Makes the answer for exactly these words take this long.
    pub fn slow_search(&self, words: &str, wait: Duration) {
        *self.state.search.slow.lock().unwrap() = Some((words.to_owned(), wait));
    }

    /// What an account searched for lately, the newest first.
    pub fn recent_searches(&self, who: &str) -> Vec<String> {
        self.state.search.recent.lock().unwrap().get(who).cloned().unwrap_or_default()
    }

    /// Makes an account have searched for these, the newest first.
    pub fn searched_for(&self, who: &str, words: &[&str]) {
        let words = words.iter().map(|words| (*words).to_owned()).collect();
        self.state.search.recent.lock().unwrap().insert(who.to_owned(), words);
    }
}

/// The name of a title that can be found.
pub(crate) fn named(item: &str) -> Option<String> {
    let made = TITLES.iter().find(|title| title.0 == item).map(|title| title.3.to_owned());
    made.or_else(|| {
        let at = item.parse::<usize>().ok()?.checked_sub(REEL).filter(|at| *at < REELS)?;
        Some(reel(at))
    })
}

fn reel(at: usize) -> String {
    format!("Reel {:03}", at + 1)
}

/// Whether search's calls include this address.
pub(crate) fn handles(path: &str) -> bool {
    matches!(path, "/api/v2/search" | "/api/v2/search/recent" | "/api/v2/libraries")
}

/// A value of the query, as it was before it was put in an address.
fn asked(query: &str, name: &str) -> Option<String> {
    let value = query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name)?.1;
    let bytes = value.as_bytes();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let hex = value.get(at + 1..at + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 2;
            }
            (b'+', _) => out.push(b' '),
            (byte, _) => out.push(byte),
        }
        at += 1;
    }
    String::from_utf8(out).ok()
}

/// The titles these words find, by title: every word is one of the title's or of a name's, and the last may be a start.
fn find(words: &str) -> Vec<Value> {
    let words = words.to_lowercase();
    let words: Vec<&str> = words.split_whitespace().collect();
    let matches = |said: &str| {
        let said = said.to_lowercase();
        let said: Vec<&str> = said.split_whitespace().collect();
        words.iter().enumerate().all(|(at, word)| {
            let last = at + 1 == words.len();
            said.iter().any(|said| said == word || last && said.starts_with(word))
        })
    };
    let item = |id: &str, library: &str, kind: &str, title: &str| json!({"id": id, "libraryId": library, "kind": kind, "title": title, "addedAt": "2026-01-01T00:00:00Z"});
    let made = TITLES.iter().filter(|(.., title, _, name)| matches(&format!("{title} {name}")));
    let mut found: Vec<Value> = made
        .map(|&(id, library, kind, title, year, _)| {
            let mut found = item(id, library, kind, title);
            if year > 0 {
                found["year"] = json!(year);
            }
            // One has no picture.
            if id != "912" {
                found["pictures"] = json!({"poster": format!("search-{id}")});
            }
            found
        })
        .collect();
    let reels = (0..REELS).filter(|at| matches(&reel(*at)));
    found.extend(reels.map(|at| item(&(REEL + at).to_string(), "1", "movie", &reel(at))));
    found.sort_by_key(|item| item["title"].as_str().unwrap_or_default().to_lowercase());
    found
}

pub(crate) fn answer(mut request: Request, path: &str, query: &str, state: &State, me: &str) {
    let kept = &state.search;
    let words = asked(query, "q");
    match (request.method().clone(), path) {
        (Method::Get, "/api/v2/libraries") => {
            let libraries: Vec<Value> = LIBRARIES
                .iter()
                .map(|(id, name, kind)| {
                    json!({"id": id, "name": name, "kind": kind, "titles": 1, "createdAt": "2026-01-01T00:00:00Z"})
                })
                .collect();
            say(request, 200, &json!({"libraries": libraries}));
        }
        (Method::Get, "/api/v2/search") => {
            let Some(words) = words.filter(|words| (1..=200).contains(&words.chars().count())) else {
                return refuse(request, 422, "Say what to look for.");
            };
            let slow = kept.slow.lock().unwrap().clone();
            if let Some((_, wait)) = slow.filter(|(slow, _)| *slow == words) {
                std::thread::sleep(wait);
            }
            if kept.fails.load(Ordering::Relaxed) {
                return refuse(request, 503, "The search is being made ready. Try again in a moment.");
            }
            let found = find(&words);
            let number = |name: &str| asked(query, name).and_then(|number| number.parse::<usize>().ok());
            let (from, limit) = (number("cursor").unwrap_or(0), number("limit").unwrap_or(50).clamp(1, 200));
            let items: Vec<&Value> = found.iter().skip(from).take(limit).collect();
            let mut page = json!({"items": items, "total": found.len()});
            if from + limit < found.len() {
                page["nextCursor"] = json!((from + limit).to_string());
            }
            say(request, 200, &page);
        }
        (Method::Get, "/api/v2/search/recent") => {
            let recent = kept.recent.lock().unwrap().get(me).cloned().unwrap_or_default();
            say(request, 200, &json!({"recent": recent}));
        }
        (Method::Post, "/api/v2/search/recent") => {
            let asked = body(&mut request, state);
            let Some(words) = asked["q"].as_str().filter(|words| !words.trim().is_empty()) else {
                return refuse(request, 422, "Say what was searched for.");
            };
            let mut recent = kept.recent.lock().unwrap();
            let recent = recent.entry(me.to_owned()).or_default();
            // One that carries on from the newest takes its place.
            if recent.first().is_some_and(|newest| words.starts_with(newest.as_str())) {
                recent.remove(0);
            }
            recent.retain(|had| had != words);
            recent.insert(0, words.to_owned());
            recent.truncate(RECENT);
            reply(request, 204, "", Vec::new());
        }
        (Method::Delete, "/api/v2/search/recent") => {
            if kept.forgetting_fails.load(Ordering::Relaxed) {
                return refuse(request, 503, "The server is busy. Try again in a moment.");
            }
            if let Some(recent) = kept.recent.lock().unwrap().get_mut(me) {
                recent.retain(|had| words.as_ref().is_some_and(|words| words != had));
            }
            reply(request, 204, "", Vec::new());
        }
        _ => refuse(request, 405, "Not that."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(words: &str) -> Vec<String> {
        find(words).iter().map(|item| item["title"].as_str().unwrap_or_default().to_owned()).collect()
    }

    #[test]
    fn words_find_titles_and_people_and_the_last_may_be_a_start() {
        assert_eq!(titles("tin moo"), ["Seven Tin Moons", "Tin Moon Dances"]);
        assert_eq!(titles("ti moons"), Vec::<String>::new(), "only the last word may be a start");
        assert_eq!(titles("quickw").len(), 3);
        assert_eq!(titles("reel").len(), REELS);
        assert_eq!(titles("lantern").len(), 13);
    }

    #[test]
    fn a_query_is_read_as_it_was_typed() {
        assert_eq!(asked("limit=5&q=tin+moon%20%C3%A9", "q").as_deref(), Some("tin moon é"));
        assert_eq!(asked("limit=5", "q"), None);
    }
}
