// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The events waiting for one process of a module. They are kept in a file, so they outlive a
//! crash or restart of the host, and each is delivered at least once and in its order.
//!
//! A power cut can lose the last moments: waiting for the disk at every event would wear out the
//! small computers this runs on.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::sync::Notify;
use witty_api::module::Event;

/// How much waits, and for how long.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most events. The oldest go first.
    pub events: usize,
    /// The most bytes of them all.
    pub bytes: usize,
    /// How long one is kept.
    pub age: Duration,
    /// How often one is tried that the module refuses.
    pub tries: u32,
    /// The pause after the first failure. It doubles.
    pub pause: Duration,
    /// The longest pause.
    pub longest: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            events: 1000,
            bytes: 1 << 20,
            age: Duration::from_secs(24 * 3600),
            tries: 5,
            pause: Duration::from_millis(200),
            longest: Duration::from_secs(300),
        }
    }
}

/// What came of delivering an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    /// The module has it.
    Yes,
    /// The module answered that it failed. After a few tries the event is given up, so one bad
    /// event can't hold up the rest.
    Refused,
    /// The module couldn't be reached. It is tried until the event is too old.
    Unreachable,
    /// The process isn't running, and this event doesn't start it. It waits for
    /// [`nudge`](Outbox::nudge).
    Asleep,
}

/// A line of the file.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    Event(Event),
    Done(String),
}

/// The waiting events of one process. Clones are the same ones.
#[derive(Debug, Clone)]
pub struct Outbox(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    path: Option<PathBuf>,
    limits: Limits,
    queue: Mutex<Queue>,
    changed: Notify,
}

#[derive(Debug, Default)]
struct Queue {
    /// Each with its length in the file.
    all: VecDeque<(Event, usize)>,
    bytes: usize,
    file: Option<File>,
    lines: usize,
}

impl Outbox {
    /// Opens the file of one, with what still waits in it. Without a file, nothing outlives it.
    pub fn open(path: Option<&Path>, limits: Limits) -> io::Result<Self> {
        let mut q = Queue::default();
        let text = match path.map(std::fs::read) {
            Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            Some(Ok(b)) => String::from_utf8_lossy(&b).into_owned(),
            _ => String::new(),
        };
        // A line that can't be read was cut off when the host was.
        for l in text.lines() {
            match serde_json::from_str(l) {
                Ok(Line::Event(e)) => q.add(e, l.len()),
                Ok(Line::Done(id)) => q.remove(&id),
                Err(_) => {}
            }
        }
        let o = Self(Arc::new(Inner { path: path.map(Into::into), limits, queue: Mutex::new(q), changed: Notify::new() }));
        o.compact(&mut o.queue())?;
        o.nudge();
        Ok(o)
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.0.queue.lock().expect("never held over a panic")
    }

    /// How many wait.
    pub fn len(&self) -> usize {
        self.queue().all.len()
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Adds an event. Gives how many old ones were dropped to make room. An error means it waits
    /// in memory only.
    pub fn push(&self, e: Event) -> io::Result<usize> {
        let line = serde_json::to_string(&Line::Event(e.clone()))?;
        let mut q = self.queue();
        let before = q.all.len();
        while q.all.len() >= self.0.limits.events || (!q.all.is_empty() && q.bytes + line.len() > self.0.limits.bytes) {
            let Some((old, _)) = q.all.front() else { break };
            let id = old.id.clone();
            q.remove(&id);
        }
        let dropped = before - q.all.len();
        q.add(e, line.len());
        let wrote = if dropped > 0 { self.compact(&mut q) } else { q.write(&line) };
        drop(q);
        self.nudge();
        wrote.map(|()| dropped)
    }

    /// Tries again now: the process started, or something else changed.
    pub fn nudge(&self) {
        self.0.changed.notify_one();
    }

    fn done(&self, id: &str) -> io::Result<()> {
        let mut q = self.queue();
        q.remove(id);
        // Written anew now and then, so the file stays as small as what waits.
        if q.all.is_empty() || q.lines > 2 * q.all.len() + 64 {
            return self.compact(&mut q);
        }
        q.write(&serde_json::to_string(&Line::Done(id.into()))?)
    }

    fn compact(&self, q: &mut Queue) -> io::Result<()> {
        let Some(path) = &self.0.path else { return Ok(()) };
        q.file = None;
        let new = path.with_extension("new");
        let mut f = create(&new)?;
        let mut text = String::new();
        for (e, _) in &q.all {
            text += &serde_json::to_string(&Line::Event(e.clone()))?;
            text.push('\n');
        }
        f.write_all(text.as_bytes())?;
        drop(f);
        std::fs::rename(&new, path)?;
        q.lines = q.all.len();
        q.file = Some(OpenOptions::new().append(true).open(path)?);
        Ok(())
    }

    /// Delivers the events, one at a time, for as long as it is polled.
    pub async fn run<F: Future<Output = Sent>>(&self, deliver: impl Fn(Event) -> F, log: impl Fn(String)) {
        let (limits, mut tries, mut pause) = (self.0.limits, 0, self.0.limits.pause);
        loop {
            let first = self.queue().all.front().map(|(e, _)| e.clone());
            let Some(e) = first else {
                self.0.changed.notified().await;
                continue;
            };
            let age = Duration::try_from(Timestamp::now().duration_since(e.time)).unwrap_or_default();
            let sent = if age > limits.age { None } else { Some(deliver(e.clone()).await) };
            let gone = match sent {
                Some(Sent::Yes) => true,
                Some(Sent::Refused) => {
                    tries += 1;
                    tries >= limits.tries
                }
                Some(Sent::Unreachable) => false,
                Some(Sent::Asleep) => {
                    self.0.changed.notified().await;
                    continue;
                }
                None => true,
            };
            if gone {
                if sent != Some(Sent::Yes) {
                    log(format!(
                        "the event {} ({}) was given up: {}",
                        e.r#type,
                        e.id,
                        if sent.is_none() { "it is too old" } else { "the module refuses it" }
                    ));
                }
                if let Err(e) = self.done(&e.id) {
                    log(format!("the waiting events can't be written: {e}"));
                }
                (tries, pause) = (0, limits.pause);
                continue;
            }
            let _ = tokio::time::timeout(pause, self.0.changed.notified()).await;
            pause = (pause * 2).min(limits.longest);
        }
    }
}

impl Queue {
    fn add(&mut self, e: Event, len: usize) {
        self.bytes += len;
        self.all.push_back((e, len));
    }

    fn remove(&mut self, id: &str) {
        if let Some(i) = self.all.iter().position(|(e, _)| e.id == id) {
            let (_, len) = self.all.remove(i).expect("it was found");
            self.bytes -= len;
        }
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        self.lines += 1;
        match &mut self.file {
            // In one write, so a crash can't leave half of two lines as one.
            Some(f) => f.write_all(format!("{line}\n").as_bytes()),
            None => Ok(()),
        }
    }
}

/// Makes a file only this account can read: events say what people did.
fn create(path: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(id: &str) -> Event {
        Event { id: id.into(), r#type: "a.b".into(), time: Timestamp::now(), source: "host".into(), data: json!({"n": 1}) }
    }

    fn quick() -> Limits {
        Limits { pause: Duration::from_millis(1), longest: Duration::from_millis(2), ..Default::default() }
    }

    /// Delivers until nothing waits, and gives what was tried.
    async fn run(o: &Outbox, answer: impl Fn(&str, usize) -> Sent) -> Vec<String> {
        let tried = Mutex::new(vec![]);
        let deliver = |e: Event| {
            let mut t = tried.lock().unwrap();
            let before = t.iter().filter(|i| **i == e.id).count();
            t.push(e.id.clone());
            std::future::ready(answer(&e.id, before))
        };
        let empty = async {
            while !o.is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        tokio::select! {
            () = o.run(deliver, |_| {}) => {}
            () = empty => {}
            () = tokio::time::sleep(Duration::from_secs(5)) => panic!("they still wait: {}", o.len()),
        }
        tried.into_inner().unwrap()
    }

    #[tokio::test]
    async fn what_waits_outlives_the_host() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("main.jsonl");
        let o = Outbox::open(Some(&p), quick()).unwrap();
        for id in ["a", "b", "c"] {
            o.push(event(id)).unwrap();
        }
        o.done("a").unwrap();
        drop(o);
        // The host was cut off in the middle of a line.
        OpenOptions::new().append(true).open(&p).unwrap().write_all(b"{\"event\":{\"id").unwrap();
        let o = Outbox::open(Some(&p), quick()).unwrap();
        assert_eq!(run(&o, |_, _| Sent::Yes).await, ["b", "c"]);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 0);
        assert!(Outbox::open(Some(&p), quick()).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_refused_event_is_given_up_and_an_unreachable_module_is_not() {
        let o = Outbox::open(None, quick()).unwrap();
        for id in ["bad", "down", "good"] {
            o.push(event(id)).unwrap();
        }
        let tried = run(&o, |id, before| match id {
            "bad" => Sent::Refused,
            "down" if before < 8 => Sent::Unreachable,
            _ => Sent::Yes,
        })
        .await;
        let n = |id| tried.iter().filter(|t| *t == id).count();
        assert_eq!((n("bad"), n("down"), n("good")), (5, 9, 1));
        assert_eq!(tried.last().unwrap(), "good");
    }

    #[tokio::test]
    async fn it_waits_for_a_process_that_sleeps() {
        let o = Outbox::open(None, quick()).unwrap();
        o.push(event("a")).unwrap();
        let nudges = async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            o.nudge();
            std::future::pending::<()>().await;
        };
        tokio::select! {
            tried = run(&o, |_, before| if before < 2 { Sent::Asleep } else { Sent::Yes }) => assert_eq!(tried, ["a", "a", "a"]),
            () = nudges => {}
        }
    }

    #[tokio::test]
    async fn it_stays_small() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("main.jsonl");
        let o = Outbox::open(Some(&p), Limits { events: 10, ..quick() }).unwrap();
        let dropped: usize = (0..500).map(|i| o.push(event(&i.to_string())).unwrap()).sum();
        assert_eq!((dropped, o.len()), (490, 10));
        assert!(std::fs::metadata(&p).unwrap().len() < 20_000);
        let o = Outbox::open(None, Limits { bytes: 1000, ..quick() }).unwrap();
        (0..50).for_each(|i| drop(o.push(event(&i.to_string()))));
        assert!(o.queue().bytes <= 1000 && o.len() > 1);
        let old = Event { time: Timestamp::now() - jiff::SignedDuration::from_hours(25), ..event("old") };
        let o = Outbox::open(None, quick()).unwrap();
        o.push(old).unwrap();
        assert!(run(&o, |_, _| Sent::Yes).await.is_empty());
    }
}
