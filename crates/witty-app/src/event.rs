// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app is told as things happen.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use tokio::sync::broadcast::{Receiver, error::RecvError};
use witty_api::Problem;

/// Something to tell the person, in plain words.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// A heading, when there is one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// What to say.
    pub text: String,
    /// A place in the app it leads to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// More, for someone who looks into it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    /// The code of a problem, such as WM4001.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// info, success, warning or danger.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tone: String,
}

impl Note {
    pub(crate) fn new(text: impl Into<String>, tone: &str) -> Self {
        Self { text: text.into(), tone: tone.into(), ..Self::default() }
    }

    pub(crate) fn of(p: &Problem) -> Self {
        let tone = if p.status == 501 { "info" } else { "danger" };
        Self { title: p.title.clone(), code: p.code.clone(), ..Self::new(p.detail.clone(), tone) }
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    /// Open this place: a file was handed over, or a view leads there.
    Go {
        /// The place.
        route: String,
        /// `layer` over what shows, `replace` in place of it, or empty.
        #[serde(default, rename = "as")]
        present: String,
    },
    /// Say this.
    Note(Note),
    /// A folder is being read, or has been.
    Scan {
        /// Its library, as pages know it.
        library: String,
        /// What it is called.
        name: Option<String>,
        /// It goes on.
        running: bool,
        /// Files read so far.
        done: i64,
        /// Items found so far.
        found: i64,
    },
    /// What pages show has changed: draw again, with [`Place::again`](crate::Place::again).
    Changed,
    /// Something happened that a live section of a page follows: call [`Place::tick`](crate::Place::tick) for
    /// the places that show.
    Live {
        /// What happened, as the section names it.
        topic: String,
    },
    /// The person chose how the app looks: `light`, `dark`, or empty to follow the system.
    Look {
        /// Which.
        look: String,
    },
    /// The module's settings changed.
    Settings,
    /// A view that was opened by its address has done what it was opened for.
    Closed {
        /// Its place.
        route: String,
    },
    /// A queue stopped before its end and waits, or none does any more: [`App::queue`](crate::App::queue).
    Queue {
        /// Where it goes on.
        waiting: Option<crate::Waiting>,
    },
    /// The app is stopping, or the person asked it to.
    Quit {
        /// The person asked: stop the app.
        #[serde(default)]
        asked: bool,
    },
}

/// What happens from when it was asked for, after what waited for someone to listen. It costs nothing
/// while nothing happens.
#[derive(Debug)]
pub struct Events {
    pub(crate) waited: VecDeque<Event>,
    pub(crate) now: Receiver<Event>,
}

impl Events {
    /// The next thing that happens. `None` once the app is gone.
    pub async fn next(&mut self) -> Option<Event> {
        if let Some(e) = self.waited.pop_front() {
            return Some(e);
        }
        loop {
            match self.now.recv().await {
                Ok(e) => return Some(e),
                // It fell behind, so what it knows may be old.
                Err(RecvError::Lagged(_)) => return Some(Event::Changed),
                Err(RecvError::Closed) => return None,
            }
        }
    }
}
