// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Changes of items, gathered into one `library.items.changed` for each library and kind.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most ids in each list of one event.
pub const MOST: usize = 500;

/// What happened to an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Changed,
    Removed,
}

/// The changes that wait, by library and kind.
#[derive(Debug, Default)]
pub struct Gathered(BTreeMap<(String, String), Lists>);

#[derive(Debug, Default)]
struct Lists {
    added: BTreeSet<String>,
    changed: BTreeSet<String>,
    removed: BTreeSet<String>,
}

impl Gathered {
    /// Takes one in. Whether nothing waited before it.
    pub fn add(&mut self, library: String, kind: String, item: String, change: Change) -> bool {
        let first = self.0.is_empty();
        let l = self.0.entry((library, kind)).or_default();
        match change {
            // One that went and came back is there, and may be another.
            Change::Added if l.removed.remove(&item) => drop(l.changed.insert(item)),
            Change::Added => drop(l.added.insert(item)),
            Change::Changed if l.added.contains(&item) => {}
            Change::Changed => drop(l.changed.insert(item)),
            // One that came and went was never there for the module.
            Change::Removed if l.added.remove(&item) => {}
            Change::Removed => {
                l.changed.remove(&item);
                l.removed.insert(item);
            }
        }
        first
    }

    /// Takes them all, as the data of the events that say them.
    pub fn take(&mut self) -> Vec<Value> {
        let mut out = vec![];
        for ((library, kind), l) in std::mem::take(&mut self.0) {
            let lists = [l.added, l.changed, l.removed].map(|s| s.into_iter().collect::<Vec<_>>());
            let events = lists.iter().map(|l| l.len().div_ceil(MOST)).max().unwrap_or(0);
            for i in 0..events {
                let [added, changed, removed] = [0, 1, 2].map(|n| lists[n].chunks(MOST).nth(i).unwrap_or_default());
                out.push(json!({"library": library, "kind": kind, "added": added, "changed": changed, "removed": removed}));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_happened_to_an_item_is_said_once() {
        let mut g = Gathered::default();
        let mut add = |i: &str, c| g.add("l".into(), "comic".into(), i.into(), c);
        assert!(add("new", Change::Added), "the first");
        assert!(!add("new", Change::Changed));
        add("came and went", Change::Added);
        add("came and went", Change::Removed);
        add("old", Change::Changed);
        add("gone", Change::Changed);
        add("gone", Change::Removed);
        add("back", Change::Removed);
        add("back", Change::Added);
        let all = json!([{"library": "l", "kind": "comic", "added": ["new"], "changed": ["back", "old"], "removed": ["gone"]}]);
        assert_eq!(json!(g.take()), all);
        assert!(g.take().is_empty());
    }

    #[test]
    fn a_large_scan_is_a_few_events() {
        let mut g = Gathered::default();
        for i in 0..1200 {
            g.add("l".into(), "song".into(), format!("{i:04}"), Change::Added);
        }
        g.add("l".into(), "song".into(), "x".into(), Change::Removed);
        g.add("m".into(), "comic".into(), "y".into(), Change::Added);
        let all = g.take();
        let count = |e: &Value, k: &str| e[k].as_array().unwrap().len();
        assert_eq!(
            all.iter().map(|e| (count(e, "added"), count(e, "removed"))).collect::<Vec<_>>(),
            [(500, 1), (500, 0), (200, 0), (1, 0)]
        );
    }
}
