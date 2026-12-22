// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A queue whose items may be played by the module's own views, which are places and not the app's player.
//! When such a view closes with its item finished, the next one plays. Closed before that, the queue stops,
//! and waits: the person goes on with it when they like.

use crate::{
    core::{App, Core, ME, locked},
    event::Event,
    place::Done,
    play::{Play, route_to, unplayable},
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use witty_api::Problem;
use witty_screens::{PlayRef, Queued};

/// A queue that isn't in the app's own player now.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    queue: Vec<Queued>,
    /// Which of it is open in a view, or was left.
    at: usize,
    /// When its view was opened. None: it stopped, and waits.
    since: Option<Timestamp>,
}

/// A queue that waits to be gone on with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// What it goes on with.
    pub title: String,
    /// How many are left, with that one.
    pub left: usize,
}

/// A queue in any order, beginning with the one that was chosen.
pub(crate) fn shuffled(mut queue: Vec<Queued>, start: usize) -> Vec<Queued> {
    if start >= queue.len() {
        return queue;
    }
    queue.swap(0, start);
    let mut dice = vec![0u8; queue.len() * 8];
    // Without dice it stays in its order, which is an order too.
    if getrandom::fill(&mut dice).is_err() {
        return queue;
    }
    let (dice, _) = dice.as_chunks::<8>();
    for i in (2..queue.len()).rev() {
        let n = u64::from_le_bytes(dice[i]) % i as u64;
        queue.swap(i, 1 + n as usize);
    }
    queue
}

impl Line {
    /// Whether the view at an address is the one this queue is at.
    fn open_at(&self, route: &str) -> bool {
        let path = route.split('?').next().unwrap_or_default();
        self.since.is_some() && matches!(self.queue.get(self.at), Some(Queued::Item(id)) if route_to(id, None) == path)
    }
}

impl Core {
    /// Plays one of a queue, and has the rest follow: in the app's own player, which has the queue from
    /// there, or in a view, after which [`App::closed`] goes on.
    pub async fn play_in(&self, queue: Vec<Queued>, start: usize, at: Option<f64>) -> Result<Done, Problem> {
        let out = match queue.get(start) {
            None => return Err(Problem::mismatch("the queue has nothing there")),
            Some(Queued::Item(id)) => self.plays(&PlayRef { item: id.clone(), ..PlayRef::default() }, at).await,
            Some(Queued::Stream(s)) if self.serves(&s.url) => {
                Ok(Done { play: Some(Box::new(Play { stream: (**s).clone(), ..Play::default() })), ..Done::default() })
            }
            Some(Queued::Stream(_)) => Err(unplayable("the queue has no address of this app's for it")),
        };
        let mut out = out;
        let line = match &mut out {
            Ok(Done { play: Some(p), .. }) => {
                (p.queue, p.start) = (queue, start);
                None
            }
            Ok(_) => Some(Line { queue, at: start, since: Some(Timestamp::now()) }),
            // One that can't be played is passed over when the person goes on.
            Err(_) => (start + 1 < queue.len()).then_some(Line { queue, at: start + 1, since: None }),
        };
        self.waits(line).await;
        out
    }

    /// Sets the queue, and says so when what waits is different now.
    async fn waits(&self, line: Option<Line>) {
        let before = self.waiting_line().await;
        *locked(&self.line) = line;
        let waiting = self.waiting_line().await;
        if before != waiting {
            self.say(Event::Queue { waiting });
        }
    }

    pub async fn waiting_line(&self) -> Option<Waiting> {
        let line = locked(&self.line).clone().filter(|l| l.since.is_none())?;
        let title = match line.queue.get(line.at)? {
            Queued::Stream(s) => s.title.clone(),
            Queued::Item(id) => self.item(id).await.map(|i| i.title).unwrap_or_default(),
        };
        Some(Waiting { title, left: line.queue.len() - line.at })
    }

    /// Whether the person finished an item since a moment.
    fn finished(&self, item: &str, since: Timestamp) -> bool {
        self.host.history(ME).get(item).is_some_and(|r| r.done == Some(true) && r.at.is_some_and(|t| t >= since))
    }

    async fn view_closed(&self, route: &str) -> Result<Done, Problem> {
        // Taken out at once: a view that closes is told of once, however many ways it was closed.
        let line = {
            let mut l = locked(&self.line);
            if l.as_ref().is_some_and(|l| l.open_at(route)) { l.take() } else { None }
        };
        let Some(line) = line else { return Ok(Done::default()) };
        let done = matches!((&line.queue[line.at], line.since), (Queued::Item(id), Some(t)) if self.finished(id, t));
        if !done {
            self.waits(Some(Line { since: None, ..line })).await;
            return Ok(Done::default());
        }
        if line.at + 1 == line.queue.len() {
            return Ok(Done::default());
        }
        self.play_in(line.queue, line.at + 1, None).await
    }
}

impl App {
    /// Plays the one at `start` of a queue, and the rest after it. The app's own player asks for what is
    /// beside the one it plays with this, so a queue goes on in the module's view and comes back from it.
    pub async fn play_in(&self, queue: Vec<Queued>, start: usize, at: Option<f64>) -> Done {
        self.0.play_in(queue, start, at).await.unwrap_or_else(|p| Done::told(&p))
    }

    /// Says that a place that plays or reads an item was closed, by itself or by the person: its
    /// [`route`](crate::Place::route). When it was one of a queue and its item is finished, this gives the
    /// next one to play or to go to. Left before its end, the queue stops and waits ([`queue`](Self::queue)).
    /// For any other place it gives nothing to do. Call it once what the view last asked for was answered.
    pub async fn closed(&self, route: &str) -> Done {
        self.0.view_closed(route).await.unwrap_or_else(|p| Done::told(&p))
    }

    /// The queue that stopped before its end. Show it, with a way to go on and one to let it go.
    pub async fn queue(&self) -> Option<Waiting> {
        self.0.waiting_line().await
    }

    /// Goes on with the queue that waits, with the one that was left and from where it was left.
    pub async fn go_on(&self) -> Done {
        let Some(line) = locked(&self.0.line).clone().filter(|l| l.since.is_none()) else { return Done::default() };
        self.play_in(line.queue, line.at, None).await
    }

    /// Keeps the queue of the app's own player, which was closed before its end.
    pub async fn keep_queue(&self, queue: Vec<Queued>, start: usize) {
        let line = (start < queue.len()).then_some(Line { queue, at: start, since: None });
        self.0.waits(line).await;
    }

    /// Lets go of the queue that waits.
    pub async fn forget_queue(&self) {
        self.0.waits(None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<Queued> {
        (0..n).map(|i| Queued::Item(i.to_string())).collect()
    }

    #[test]
    fn a_shuffled_queue_begins_with_the_one_chosen_and_has_all_of_them() {
        let q = shuffled(items(50), 7);
        assert_eq!(q[0], Queued::Item("7".into()));
        let mut all: Vec<usize> = q.iter().map(|q| if let Queued::Item(i) = q { i.parse().unwrap() } else { 99 }).collect();
        all.sort_unstable();
        assert_eq!(all, (0..50).collect::<Vec<_>>());
        assert_eq!(shuffled(items(1), 0), items(1));
        assert_eq!(shuffled(vec![], 0), vec![]);
    }

    #[test]
    fn a_queue_goes_on_only_from_the_view_it_opened() {
        let open = Line { queue: items(3), at: 1, since: Some(Timestamp::now()) };
        assert!(open.open_at("/play/1") && open.open_at("/play/1?at=12"));
        assert!(!open.open_at("/play/2") && !open.open_at("/item/1"));
        assert!(!Line { since: None, ..open }.open_at("/play/1"), "one that waits doesn't start on its own");
    }
}
