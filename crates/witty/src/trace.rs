//! What a module writes with the `tracing` macros, in its log.

use std::fmt::{Debug, Write};
use std::sync::atomic::{AtomicU64, Ordering};

use tracing_core::field::{Field, Visit};
use tracing_core::span::{Attributes, Id, Record};
use tracing_core::{Event, Level, Metadata, Subscriber};

/// Errors and warnings of every library, and what the module itself says beyond them: `info`, and all
/// that names a topic (`cat = "library"`), which [`crate::log`] writes when that topic is on.
struct Log {
    /// How the module's own crates begin: its id, as an identifier.
    own: String,
    spans: AtomicU64,
}

/// Sends the `tracing` events of this process to the module's log, unless the program has already said where
/// they go.
pub(crate) fn to_log() {
    let log = Log { own: crate::module_id().replace('-', "_"), spans: AtomicU64::new(1) };
    let _ = tracing_core::dispatcher::set_global_default(tracing_core::Dispatch::new(log)); // the program has its own
}

#[derive(Default)]
struct Line {
    message: String,
    topic: String,
    rest: String,
}

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "message" => value.clone_into(&mut self.message),
            "cat" | "topic" => value.clone_into(&mut self.topic),
            name => {
                let _ = write!(self.rest, ", {name}: {value}"); // a String takes everything
            }
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
}

impl Log {
    fn line(&self, event: &Event<'_>) -> Option<(&'static str, String, String)> {
        let mut line = Line::default();
        event.record(&mut line);
        let level = match *event.metadata().level() {
            Level::ERROR => "error",
            Level::WARN => "warn",
            Level::INFO => "info",
            _ if line.topic.is_empty() => return None,
            _ => "debug",
        };
        // A warning is written whether its topic is on or not, and says it only when it is.
        if matches!(level, "error" | "warn") && !crate::logs(&line.topic) {
            line.topic.clear();
        }
        let text = line.message + &line.rest;
        Some((level, line.topic, text.trim_start_matches(", ").to_owned()))
    }
}

impl Subscriber for Log {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        m.is_event() && (*m.level() <= Level::WARN || (!self.own.is_empty() && m.target().starts_with(&self.own)))
    }

    fn event(&self, event: &Event<'_>) {
        if let Some((level, topic, text)) = self.line(event) {
            crate::log(level, &topic, text);
        }
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.spans.fetch_add(1, Ordering::Relaxed).max(1))
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// The lines a log would write, kept.
    struct Kept(Log, Arc<Mutex<Vec<(&'static str, String, String)>>>);

    impl Subscriber for Kept {
        fn enabled(&self, m: &Metadata<'_>) -> bool {
            self.0.enabled(m)
        }
        fn event(&self, event: &Event<'_>) {
            self.1.lock().unwrap().extend(self.0.line(event));
        }
        fn new_span(&self, a: &Attributes<'_>) -> Id {
            self.0.new_span(a)
        }
        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    #[test]
    fn what_a_module_traces_is_in_its_log() {
        let lines = Arc::default();
        let log = Kept(Log { own: "mymodule".into(), spans: AtomicU64::new(1) }, Arc::clone(&lines));
        tracing::subscriber::with_default(log, || {
            tracing::warn!(target: "somelibrary", cat = "library", item = 7, "no cover for a book");
            tracing::info!(target: "somelibrary", "nobody asked");
            tracing::info!(target: "mymodule::scan", err = %"gone", "looked again");
            tracing::debug!(target: "mymodule::scan", cat = "scan", "one file");
            tracing::debug!(target: "mymodule::scan", "chatter");
        });
        let line = |level, topic: &str, text: &str| (level, topic.to_owned(), text.to_owned());
        assert_eq!(
            *lines.lock().unwrap(),
            [
                line("warn", "", "no cover for a book, item: 7"),
                line("info", "", "looked again, err: gone"),
                line("debug", "scan", "one file")
            ]
        );
    }
}
