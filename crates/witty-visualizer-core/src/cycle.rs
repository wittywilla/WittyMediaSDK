// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which effect comes next.

use crate::rng::{Rng, XorShift64};
use crate::settings::Settings;
use serde::{Deserialize, Serialize};

/// Choices for "change effect every": 0 stays on one effect, the rest are seconds.
pub const CYCLE_CHOICES: [u32; 7] = [0, 10, 15, 30, 60, 120, 300];

/// How lively an effect moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    /// Fine in calm mode.
    Gentle,
    /// Left out in calm mode.
    Lively,
}

/// What the cycle needs to know of an effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CycleItem {
    /// The effect's id.
    pub id: String,
    /// Gentle or lively.
    pub motion: Motion,
    /// How hard it works the graphics card, 1 to 3.
    pub cost: u8,
}

/// The effects that are in the running right now: calm leaves out lively ones, favourites
/// narrow to those (if any are left), a weak machine leaves out cost 3. A choice that leaves
/// nothing isn't taken literally: then it is all of them.
pub fn eligible_by<'a>(all: &'a [CycleItem], favourites: &[String], favourites_only: bool, calm: bool, weak: bool) -> Vec<&'a CycleItem> {
    let mut list: Vec<&CycleItem> = all.iter().collect();
    if calm {
        list.retain(|e| e.motion == Motion::Gentle);
    }
    if favourites_only && !favourites.is_empty() {
        let f: Vec<&CycleItem> = list.iter().copied().filter(|e| favourites.contains(&e.id)).collect();
        if !f.is_empty() {
            list = f;
        }
    }
    if weak {
        let cheap: Vec<&CycleItem> = list.iter().copied().filter(|e| e.cost < 3).collect();
        if !cheap.is_empty() {
            list = cheap;
        }
    }
    if list.is_empty() { all.iter().collect() } else { list }
}

/// [`eligible_by`] with the favourites from the settings.
pub fn eligible<'a>(all: &'a [CycleItem], settings: &Settings, calm: bool, weak: bool) -> Vec<&'a CycleItem> {
    eligible_by(all, &settings.favourites, settings.favourites_only, calm, weak)
}

/// Moves through effects. In random order it plays each one before any comes round again,
/// and never the same one twice in a row. A history makes "previous" really go back.
#[derive(Debug, Clone)]
pub struct Cycle<R: Rng = XorShift64> {
    queue: Vec<String>,
    past: Vec<String>,
    /// The effect now, if any has been chosen.
    pub current: Option<String>,
    rng: R,
}

impl Cycle<XorShift64> {
    /// A cycle with a repeatable shuffle.
    pub fn seeded(seed: u64) -> Self {
        Self::new(XorShift64::new(seed))
    }
}

impl<R: Rng> Cycle<R> {
    /// A cycle drawing its shuffle from `rng`.
    pub fn new(rng: R) -> Self {
        Self { queue: vec![], past: vec![], current: None, rng }
    }

    fn current_or_empty(&self) -> String {
        self.current.clone().unwrap_or_default()
    }

    fn shuffled<S: AsRef<str>>(&mut self, ids: &[S]) -> Vec<String> {
        let mut a: Vec<String> = ids.iter().map(|s| s.as_ref().to_owned()).filter(|id| Some(id) != self.current.as_ref()).collect();
        for i in (1..a.len()).rev() {
            let j = (self.rng.next_f64() * (i + 1) as f64).floor() as usize;
            a.swap(i, j.min(i));
        }
        a
    }

    /// The next effect: in random order, or in the order of `ids`. With no `ids`, the current one.
    pub fn next<S: AsRef<str>>(&mut self, ids: &[S], random: bool) -> String {
        if ids.is_empty() {
            return self.current_or_empty();
        }
        let has = |q: &str| ids.iter().any(|i| i.as_ref() == q);
        let n = if random {
            self.queue.retain(|q| has(q));
            if self.queue.is_empty() {
                self.queue = self.shuffled(ids);
            }
            if self.queue.is_empty() { ids[0].as_ref().to_owned() } else { self.queue.remove(0) }
        } else {
            let i = self.current.as_deref().and_then(|c| ids.iter().position(|x| x.as_ref() == c));
            let at = self.current.as_ref().map_or(0, |_| i.map_or(0, |i| i + 1));
            ids[at % ids.len()].as_ref().to_owned()
        };
        if let Some(c) = self.current.take() {
            self.past.push(c);
            if self.past.len() > 32 {
                self.past.remove(0);
            }
        }
        self.current = Some(n.clone());
        n
    }

    /// The one before: really the one that was shown, in random order.
    pub fn previous<S: AsRef<str>>(&mut self, ids: &[S], random: bool) -> String {
        if ids.is_empty() {
            return self.current_or_empty();
        }
        if random {
            while let Some(p) = self.past.pop() {
                if ids.iter().any(|i| i.as_ref() == p) && Some(&p) != self.current.as_ref() {
                    if let Some(c) = self.current.take().filter(|c| !c.is_empty()) {
                        self.queue.insert(0, c);
                    }
                    self.current = Some(p.clone());
                    return p;
                }
            }
        }
        let i = self.current.as_deref().and_then(|c| ids.iter().position(|x| x.as_ref() == c)).unwrap_or(0);
        let n = ids[(i + ids.len() - 1) % ids.len()].as_ref().to_owned();
        self.current = Some(n.clone());
        n
    }

    /// Someone chose this one.
    pub fn select(&mut self, id: &str) {
        if let Some(c) = &self.current
            && c != id
        {
            self.past.push(c.clone());
        }
        self.current = Some(id.to_owned());
    }
}
