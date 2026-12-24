// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The focus order of a page: where a remote, a pad or the Tab key goes.

use crate::{Focus, Node, PropsExt, catalogue};

/// Whether a node takes focus. `in_hero` is set for the slides of a Hero, which is one stop.
pub fn focusable(n: &Node, in_hero: bool) -> bool {
    match n.component.as_str() {
        // A person with no action (a friend, a player) is no button, unless the list says so.
        "Card" if n.props.text("style") == "person" && n.action.is_none() && !n.props.flag("focusable", false) => false,
        "Card" => !in_hero,
        "Tab" | "Track" | "SearchBox" | "FilterBar" => true,
        "Form" => false, // its controls are the stops
        "ListItem" => match n.props.object("control") {
            Some(c) => !c.flag("disabled", false) || n.action.is_some(),
            // A row of a focusable list stays a stop while it has no action, so a refresh that
            // takes the action away for a while doesn't lose focus.
            None => n.action.is_some() || n.props.flag("focusable", false),
        },
        "Hero" => !n.children.is_empty(),
        "DetailHeader" | "Page" | "Progress" => n.props.contains_key("actions"),
        "Code" => n.props.flag("copyable", false) || n.props.flag("covered", false),
        "LogView" => true, // it scrolls, and a remote stops on it to read it
        _ => n.action.is_some(),
    }
}

/// Takes a node and what is in it out of the focus order.
pub(crate) fn clear(n: &mut Node) {
    n.focus = None;
    n.children.iter_mut().for_each(clear);
}

fn is_group(n: &Node) -> bool {
    catalogue::component(&n.component).is_some_and(|c| c.focus == "group") || (n.component == "Stack" && n.props.text("direction") == "row")
}

#[derive(Default)]
struct Stamper {
    order: u32,
    first: u32,
    content: u32,
    header: u32,
    search: u32,
}

#[derive(Clone, Default)]
struct Place {
    group: String,
    in_hero: bool,
    in_dock: bool,
    /// In a focusable list, whose rows without an action are stops but not where focus starts.
    passive: bool,
}

/// Numbers every node that takes focus in reading order and marks the one focus starts on: an
/// autofocused search box, else the title's header, else the first content, else the first stop.
pub(crate) fn stamp(root: &mut Node) {
    let mut s = Stamper::default();
    s.walk(root, &Place::default());
    let start = [s.search, s.header, s.content, s.first].into_iter().find(|n| *n > 0);
    if let Some(start) = start {
        mark(root, on_now(root, start).unwrap_or(start));
    }
}

/// Of a guide, the slot focus starts on: what is on now in the row, not what is over.
fn on_now(n: &Node, start: u32) -> Option<u32> {
    if n.component != "TimeGrid" {
        return n.children.iter().find_map(|c| on_now(c, start));
    }
    let now = n.props.int("now", 0);
    let order = |slot: &Node| slot.focus.as_ref().map(|f| f.order);
    let row = n.children.iter().find(|row| row.children.iter().any(|slot| order(slot) == Some(start)))?;
    row.children.iter().filter(|slot| slot.props.int("end", 0) > now).find_map(order)
}

fn mark(n: &mut Node, order: u32) -> bool {
    if let Some(f) = n.focus.as_mut().filter(|f| f.order == order) {
        f.default = true;
        return true;
    }
    n.children.iter_mut().any(|c| mark(c, order))
}

impl Stamper {
    fn walk(&mut self, n: &mut Node, at: &Place) {
        if n.hidden {
            return clear(n);
        }
        let mut at = at.clone();
        at.in_dock |= n.component == "Dock";
        if n.component != "Tab" {
            self.stamp(n, &at); // a Tab was stamped with its strip
        }
        if matches!(n.component.as_str(), "Tabs" | "CrossBar") {
            // The strip first and whole, then the chosen tab's content, so its tabs are neighbours.
            let strip = Place { group: n.id.clone(), ..at.clone() };
            for tab in &mut n.children {
                self.stamp(tab, &strip);
            }
            let inside = Place { group: String::new(), ..at };
            for tab in &mut n.children {
                for c in &mut tab.children {
                    self.walk(c, &inside);
                }
            }
            return;
        }
        if is_group(n) {
            at.group.clone_from(&n.id);
        }
        at.passive = matches!(n.component.as_str(), "List" | "NumberedRow") && n.props.flag("focusable", false);
        at.in_hero |= n.component == "Hero";
        for c in &mut n.children {
            self.walk(c, &at);
        }
    }

    fn stamp(&mut self, n: &mut Node, at: &Place) {
        n.focus = None;
        if !focusable(n, at.in_hero) {
            return;
        }
        self.order += 1;
        let order = self.order;
        n.focus = Some(Focus { order, group: at.group.clone(), default: false });
        let keep = |slot: &mut u32, when: bool| {
            if when && *slot == 0 {
                *slot = order;
            }
        };
        keep(&mut self.first, true);
        match n.component.as_str() {
            "Tab" | "FilterBar" | "Page" => {}
            "SearchBox" => keep(&mut self.search, n.props.flag("autofocus", false)),
            kind => {
                keep(&mut self.header, kind == "DetailHeader");
                keep(&mut self.content, !(at.in_dock || at.passive && n.action.is_none()));
            }
        }
    }
}
