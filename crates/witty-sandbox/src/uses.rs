// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the programs of a room use of the processor, and how many threads they have. No system holds
//! all of a room to a number of either, so the host looks several times a second and ends a room that
//! is over. These are limits on use; they are no wall that keeps a program in.

use crate::Sandbox;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// What a room was ended for by the one who watches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Over {
    /// It held more memory than it may.
    Memory,
    /// It had more threads than it may.
    Threads,
    /// It kept the processor busier than it may.
    Processor,
}

/// How often a room is looked at.
#[cfg(unix)]
pub(crate) const LOOK: Duration = Duration::from_millis(250);

/// What a process uses now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Used {
    /// The processor time it has had so far.
    pub(crate) processor: Duration,
    pub(crate) threads: u32,
}

/// The most a room may use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Most {
    pub(crate) threads: Option<u32>,
    /// So many cores, kept busy for so long.
    pub(crate) processor: Option<(f64, Duration)>,
}

impl Most {
    /// `None` for a sandbox that is held to neither.
    pub(crate) fn of(s: &Sandbox) -> Option<Self> {
        let m = Self { threads: s.threads, processor: s.processor };
        (m.threads.is_some() || m.processor.is_some()).then_some(m)
    }
}

/// Adds up what a room uses from one look to the next.
#[derive(Debug)]
pub(crate) struct Watch {
    most: Most,
    /// What each process had used at the last look: what one that ended had used stays counted.
    each: HashMap<u32, Duration>,
    all: Duration,
    /// When it had used how much, back to the start of the time that counts.
    past: VecDeque<(Instant, Duration)>,
}

impl Watch {
    pub(crate) fn new(most: Most, now: Instant) -> Self {
        Self { most, each: HashMap::new(), all: Duration::ZERO, past: VecDeque::from([(now, Duration::ZERO)]) }
    }

    /// Says what the room is over, if it is.
    pub(crate) fn look(&mut self, now: Instant, processes: &[(u32, Used)]) -> Option<Over> {
        let threads: u32 = processes.iter().map(|(_, u)| u.threads).sum();
        if self.most.threads.is_some_and(|m| threads > m) {
            return Some(Over::Threads);
        }
        let (cores, span) = self.most.processor?;
        for (pid, u) in processes {
            let before = self.each.insert(*pid, u.processor).unwrap_or_default();
            // A number that is another process's by now starts again from nothing.
            self.all += if u.processor < before { u.processor } else { u.processor - before };
        }
        self.each.retain(|p, _| processes.iter().any(|(q, _)| q == p));
        // The one before the span began is kept, so that all of the span is counted.
        while self.past.get(1).is_some_and(|(at, _)| now.saturating_duration_since(*at) >= span) {
            self.past.pop_front();
        }
        let since = self.past.front().map_or(Duration::ZERO, |(_, had)| *had);
        if self.past.back().is_none_or(|(at, _)| now.saturating_duration_since(*at) >= span / 60) {
            self.past.push_back((now, self.all));
        }
        ((self.all - since).as_secs_f64() > cores * span.as_secs_f64()).then_some(Over::Processor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: Duration = Duration::from_millis(250);
    const MINUTE: Duration = Duration::from_secs(60);

    fn used(ms: u64, threads: u32) -> Used {
        Used { processor: Duration::from_millis(ms), threads }
    }

    /// Looks four times a second at one that keeps so many cores busy: when it is over.
    fn after(cores: f64, busy: f64, seconds: u64) -> Option<u64> {
        let start = Instant::now();
        let mut w = Watch::new(Most { threads: None, processor: Some((cores, MINUTE)) }, start);
        (1..=seconds * 4).find_map(|n| {
            let at = start + LOOK * n as u32;
            w.look(at, &[(1, used((busy * 250.0 * n as f64) as u64, 1))]).map(|o| {
                assert_eq!(o, Over::Processor);
                n / 4
            })
        })
    }

    #[test]
    fn one_that_spins_is_over_and_one_that_works_is_not() {
        assert_eq!(after(2.0, 1.9, 3600), None);
        assert!(after(2.0, 2.2, 3600).is_some_and(|s| s <= 62), "a little over, for the whole time");
        assert_eq!(after(2.0, 8.0, 3600), Some(15), "the more it takes, the sooner it ends");
    }

    #[test]
    fn a_short_burst_is_no_reason() {
        let start = Instant::now();
        let mut w = Watch::new(Most { threads: None, processor: Some((1.0, MINUTE)) }, start);
        // Four cores for ten seconds in every minute.
        for s in 0..600_u64 {
            let ms = (s / 60) * 40_000 + (s % 60).min(10) * 4_000;
            assert_eq!(w.look(start + Duration::from_secs(s), &[(1, used(ms, 1))]), None, "{s}");
        }
    }

    #[test]
    fn what_ended_stays_counted() {
        let start = Instant::now();
        let mut w = Watch::new(Most { threads: None, processor: Some((1.0, Duration::from_secs(6))) }, start);
        // One process after another, each with a second of the processor in half a second.
        let over = (1..100_u32).find(|n| w.look(start + LOOK * 2 * *n, &[(*n, used(1000, 1))]).is_some());
        assert_eq!(over, Some(7));
    }

    #[test]
    fn threads_are_counted_for_all_together() {
        let start = Instant::now();
        let mut w = Watch::new(Most { threads: Some(10), processor: None }, start);
        assert_eq!(w.look(start, &[(1, used(0, 5)), (2, used(0, 5))]), None);
        assert_eq!(w.look(start, &[(1, used(0, 6)), (2, used(0, 5))]), Some(Over::Threads));
    }
}
