//! A made-up disc module. A test says what the disc answers to being opened and to each action, and reads back what the
//! player asked of it. What isn't said answers with what the disc showed last, as a module does when nothing changes.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use crate::{Mock, State, body, pattern, reply, say};

/// The modules that are installed.
const MODULES: [&str; 2] = ["wittydvd", "wittybluray"];
const SESSION: &str = "made-up-session";
/// How long a poll of a disc's programs is held when nothing happens.
const HELD: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Kept {
    /// What is answered, by `open` or an action: `press 2`, `menu title`, or only its type.
    answers: Mutex<HashMap<String, Value>>,
    now: Mutex<Value>,
    refusal: Mutex<Option<(u16, String, String)>>,
    opened: Mutex<Vec<Value>>,
    acts: Mutex<Vec<Value>>,
    closed: AtomicUsize,
    polls: Mutex<VecDeque<Value>>,
    subtitles: Mutex<Value>,
    /// Every title is a disc that a module plays at this route.
    route: Mutex<Option<String>>,
}

impl Kept {
    pub fn route(&self) -> Option<String> {
        self.route.lock().unwrap().clone()
    }
}

/// What an action is called among the answers.
fn names(act: &Value) -> [String; 2] {
    let kind = act["type"].as_str().unwrap_or_default().to_owned();
    let about = ["button", "ttn", "menu", "key", "chapter", "stream"].iter().find_map(|name| match &act[*name] {
        Value::String(word) => Some(word.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    });
    [format!("{kind} {}", about.unwrap_or_default()), kind]
}

/// Whether an address is a disc's.
pub fn handles(path: &str) -> bool {
    let Some((_, rest)) = path.strip_prefix("/api/v2/modules/").and_then(|rest| rest.split_once('/')) else {
        return false;
    };
    rest.starts_with("sessions/") || (rest.starts_with("discs/") && rest.ends_with("/sessions"))
}

fn problem(request: Request, status: u16, code: &str, words: &str) {
    let body = json!({"title": "It can't be done", "status": status, "code": code, "detail": words});
    reply(request, status, "application/problem+json", body.to_string().into_bytes());
}

pub fn answer(mut request: Request, path: &str, query: &str, state: &State) {
    let kept = &state.disc;
    let rest = path.strip_prefix("/api/v2/modules/").unwrap_or_default();
    let (module, rest) = rest.split_once('/').unwrap_or_default();
    if !MODULES.contains(&module) {
        return problem(request, 404, "not_found", "There is nothing here.");
    }
    let asked = |name: &str| {
        let pair = query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name);
        pair.and_then(|(_, value)| value.parse::<i64>().ok()).unwrap_or_default()
    };
    if rest.starts_with("discs/") {
        let how = body(&mut request, state);
        kept.opened.lock().unwrap().push(how);
        if let Some((status, code, words)) = kept.refusal.lock().unwrap().clone() {
            return problem(request, status, &code, &words);
        }
        let mut answer = kept.answers.lock().unwrap().get("open").cloned().unwrap_or_else(|| json!({}));
        answer["sessionId"] = json!(SESSION);
        kept.now.lock().unwrap().clone_from(&answer);
        return say(request, 200, &answer);
    }
    let rest = rest.strip_prefix("sessions/").unwrap_or_default();
    let (session, what) = rest.split_once('/').unwrap_or((rest, ""));
    if session != SESSION {
        return problem(request, 404, "DISC404", "That disc is not open any more.");
    }
    let what: Vec<&str> = what.split('/').collect();
    match what.as_slice() {
        [""] if *request.method() == Method::Delete => {
            kept.closed.fetch_add(1, Ordering::Relaxed);
            reply(request, 204, "application/json", Vec::new());
        }
        ["action"] => {
            let act = body(&mut request, state);
            let found = {
                let answers = kept.answers.lock().unwrap();
                names(&act).iter().find_map(|name| answers.get(name).cloned())
            };
            kept.acts.lock().unwrap().push(act);
            let mut now = kept.now.lock().unwrap();
            if let Some(mut found) = found {
                found["sessionId"] = json!(SESSION);
                *now = found;
            }
            let answer = now.clone();
            drop(now);
            say(request, 200, &answer);
        }
        ["art", ..] => {
            let side = |name: &str| u32::try_from(asked(name)).unwrap_or(0).clamp(16, 7680);
            reply(request, 200, "image/png", pattern(path, side("w"), side("h")));
        }
        ["subpic", _] => reply(request, 200, "image/png", pattern(path, 200, 40)),
        ["sound", _] => reply(request, 200, "audio/wav", b"RIFF, made up".to_vec()),
        ["subs"] => {
            let lines = kept.subtitles.lock().unwrap().clone();
            say(request, 200, &if lines.is_null() { json!([]) } else { lines });
        }
        ["bdj"] => {
            let until = Instant::now() + HELD;
            loop {
                if let Some(poll) = kept.polls.lock().unwrap().pop_front() {
                    if let Some(words) = poll["over"].as_str() {
                        return problem(request, 404, "DISC410", words);
                    }
                    return say(request, 200, &poll);
                }
                if Instant::now() >= until {
                    return say(request, 200, &json!({"change": asked("since").max(0)}));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        ["bdj", "frame"] => reply(request, 200, "image/png", pattern(path, 192, 108)),
        _ => problem(request, 404, "DISC404", "There is no such thing on this disc."),
    }
}

impl Mock {
    /// What the made-up disc answers from now on to `open`, or to an action: `press 2`, `menu title`, or `ended`.
    pub fn disc_answers(&self, to: &str, answer: Value) {
        self.state.disc.answers.lock().unwrap().insert(to.to_owned(), answer);
    }

    /// Every title is a disc from now on: playing it is answered with this route instead of a film.
    pub fn titles_are_discs_at(&self, route: &str) {
        *self.state.disc.route.lock().unwrap() = Some(route.to_owned());
    }

    /// The module refuses to open the disc, in these words.
    pub fn disc_refuses(&self, status: u16, code: &str, words: &str) {
        *self.state.disc.refusal.lock().unwrap() = Some((status, code.to_owned(), words.to_owned()));
    }

    /// The disc's own programs did something.
    pub fn disc_did(&self, poll: Value) {
        self.state.disc.polls.lock().unwrap().push_back(poll);
    }

    /// The session ended on the server, which it says in these words when it's asked about the disc's programs.
    pub fn disc_is_over(&self, words: &str) {
        self.disc_did(json!({"over": words}));
    }

    /// The subtitles of every stretch of every film on the disc.
    pub fn disc_subtitles(&self, lines: Value) {
        *self.state.disc.subtitles.lock().unwrap() = lines;
    }

    /// How the disc was asked to start, each time.
    pub fn disc_opened(&self) -> Vec<Value> {
        self.state.disc.opened.lock().unwrap().clone()
    }

    /// Every action the disc was sent.
    pub fn disc_acts(&self) -> Vec<Value> {
        self.state.disc.acts.lock().unwrap().clone()
    }

    /// How many sessions were closed.
    pub fn disc_closed(&self) -> usize {
        self.state.disc.closed.load(Ordering::Relaxed)
    }
}
