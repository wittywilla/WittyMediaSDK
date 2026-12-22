// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::sync::broadcast;

/// What kind of thing happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The module printed a line.
    Log,
    /// A process started, stopped or crashed.
    State,
    /// The module called the host.
    HostCall,
    /// Someone called one of the module's routes.
    RouteCall,
    /// An event was delivered.
    Event,
    /// The module sent an event of its own.
    Emitted,
    /// A job ran.
    Job,
    /// An administrator's check ran.
    Check,
    /// The module asked for a connection to the network.
    Network,
    /// The module sent a notification.
    Notification,
}

/// One thing that happened.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Counts up from 1.
    pub id: u64,
    /// When.
    pub time: Timestamp,
    /// What kind.
    pub kind: Kind,
    /// Which of the module's processes, when one is known.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub process: String,
    /// What happened.
    pub data: Value,
}

/// How many entries are kept.
const KEPT: usize = 5000;

/// The last few thousand things that happened. Clones are the same record.
#[derive(Debug, Clone)]
pub struct Record(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    /// The log topics the module declares.
    topics: Vec<String>,
    /// Those of them that are on.
    on: Mutex<Vec<String>>,
    kept: Mutex<Kept>,
    live: broadcast::Sender<Entry>,
}

#[derive(Debug, Default)]
struct Kept {
    last: u64,
    entries: VecDeque<Entry>,
}

impl Default for Record {
    fn default() -> Self {
        Self::of(vec![])
    }
}

impl Record {
    /// A record for a module that declares these log topics (`declares.logTopics`).
    pub(crate) fn of(topics: Vec<String>) -> Self {
        Self(Arc::new(Shared { topics, on: Mutex::default(), kept: Mutex::default(), live: broadcast::Sender::new(1024) }))
    }

    /// Says which topics are on: a line of any other is dropped, unless it is a warning or an error.
    pub(crate) fn turn(&self, on: Vec<String>) {
        *self.0.on.lock().expect("never held over a panic") = on;
    }

    pub(crate) fn topics_on(&self) -> Vec<String> {
        self.0.on.lock().expect("never held over a panic").clone()
    }

    pub(crate) fn add(&self, kind: Kind, process: &str, data: Value) {
        let mut l = self.0.kept.lock().expect("never held over a panic");
        l.last += 1;
        let e = Entry { id: l.last, time: Timestamp::now(), kind, process: process.into(), data };
        if l.entries.len() == KEPT {
            l.entries.pop_front();
        }
        l.entries.push_back(e.clone());
        let _ = self.0.live.send(e); // nobody may be listening
    }

    /// Adds a line a module printed: the SDK's are JSON, and anything else is as it is. A line's
    /// `topic` is told apart when the module declares it, and is a field like any other when not.
    pub(crate) fn log(&self, process: &str, line: &str) {
        let data = match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(mut o)) => {
                let level = o.remove("level").and_then(|l| l.as_str().map(str::to_lowercase)).unwrap_or_else(|| "info".into());
                let text = o.remove("message").or_else(|| o.remove("msg")).unwrap_or_default();
                o.remove("timestamp");
                let declared = o.get("topic").and_then(Value::as_str).is_some_and(|t| self.0.topics.iter().any(|d| d == t));
                let topic = declared.then(|| o.remove("topic")).flatten();
                let mut data = json!({"level": level, "text": text, "fields": o});
                if let Some(t) = topic {
                    let on = self.0.on.lock().expect("never held over a panic").iter().any(|o| t == o.as_str());
                    if !on && !matches!(data["level"].as_str(), Some("error" | "warn" | "warning")) {
                        return;
                    }
                    data["topic"] = t;
                }
                data
            }
            _ => json!({"level": "info", "text": line}),
        };
        self.add(Kind::Log, process, data);
    }

    /// What happened after an entry, oldest first. 0 is everything that is kept.
    pub fn since(&self, id: u64) -> Vec<Entry> {
        self.0.kept.lock().expect("never held over a panic").entries.iter().filter(|e| e.id > id).cloned().collect()
    }

    /// Hears everything from now on.
    pub fn follow(&self) -> broadcast::Receiver<Entry> {
        self.0.live.subscribe()
    }
}
