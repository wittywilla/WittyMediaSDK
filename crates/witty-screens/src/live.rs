// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A page while it is open, the same in every app: which sections are asked for again and when,
//! what an answer changes, and what the page itself remembers (a pause, a switch kept on the page,
//! an open overview) through all of it.

use crate::controls::{judge, set_among};
use crate::{Action, Answer, Document, Node, Props, PropsExt, SectionItems, focus, value_of};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The property of a section the person paused. No page is sent it: [`Document::toggle_pause`] sets it.
pub(crate) const PAUSED: &str = "paused";
/// The property that has all of an overview, or a covered Code, shown.
pub(crate) const OPEN: &str = "overviewOpen";
/// The property that says when a part that counts came, in seconds after the page did.
pub(crate) const ARRIVED: &str = "arrived";
/// What the app itself puts among a node's properties.
const OWN: [&str; 3] = [PAUSED, OPEN, ARRIVED];

/// The least and the most seconds between two rereads.
const EVERY: (i64, i64) = (1, 300);
/// How long a command's faster rereads last when it doesn't say, and at the most.
const SOON: (i64, i64) = (120, 600);

fn found<'n>(n: &'n mut Node, id: &str) -> Option<&'n mut Node> {
    if n.id == id { Some(n) } else { n.children.iter_mut().find_map(|c| found(c, id)) }
}

fn look<'n>(n: &'n Node, id: &str) -> Option<&'n Node> {
    if n.id == id { Some(n) } else { n.children.iter().find_map(|c| look(c, id)) }
}

fn each<'n>(n: &'n Node, f: &mut dyn FnMut(&'n Node)) {
    f(n);
    n.children.iter().for_each(|c| each(c, f));
}

fn arrived(n: &mut Node, elapsed: i64) {
    if elapsed > 0 && matches!(n.component.as_str(), "Countdown" | "TimeGrid") {
        n.props.insert(ARRIVED.into(), elapsed.into());
    }
    n.children.iter_mut().for_each(|c| arrived(c, elapsed));
}

/// The value of every control the page keeps, by name.
fn kept(root: &Node) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    each(root, &mut |n| {
        for c in n.children.iter().filter_map(|c| c.props.object("control")).filter(|c| c.flag("keep", false)) {
            let name = c.text("name");
            if !name.is_empty() && !out.contains_key(name) {
                out.insert(name.to_owned(), value_of(&n.children, name));
            }
        }
    });
    out
}

/// What the app put on each node of a page.
fn owned(root: &Node) -> Vec<(String, Props)> {
    let mut out = Vec::new();
    each(root, &mut |n| {
        let own: Props = OWN.iter().filter_map(|k| Some(((*k).to_owned(), n.props.get(*k)?.clone()))).collect();
        if !own.is_empty() {
            out.push((n.id.clone(), own));
        }
    });
    out
}

impl Document {
    /// A node of the page, by its ID.
    pub fn find(&self, id: &str) -> Option<&Node> {
        look(&self.root, id)
    }

    /// Shows all of the overview, or the covered text of a Code, of the node with this ID, or hides
    /// it again: what an action of the kind `overview` asks for, of the node in its `to`. Says
    /// whether there is such a node; the page is then laid out again.
    pub fn toggle_overview(&mut self, id: &str) -> bool {
        self.toggle(id, OPEN)
    }

    /// Stops a live section, or lets it go on: what an action of the kind `pause` asks for, of the
    /// node in its `to`. Says whether there is such a node; the page is then laid out again.
    pub fn toggle_pause(&mut self, id: &str) -> bool {
        self.toggle(id, PAUSED)
    }

    fn toggle(&mut self, id: &str, key: &str) -> bool {
        let Some(n) = found(&mut self.root, id) else { return false };
        if n.props.flag(key, false) {
            n.props.remove(key);
        } else {
            n.props.insert(key.into(), true.into());
        }
        true
    }

    /// Gives a control its value: for a choice of checks the list of what is chosen, for radios the
    /// one chosen. Sections whose `showIf` follows it come or go, and the page is then laid out
    /// again. Says whether there is such a control.
    pub fn set_value(&mut self, name: &str, value: &Value) -> bool {
        let set = set_among(&mut self.root, name, value);
        if set && judge(&mut self.root) {
            focus::stamp(&mut self.root);
        }
        set
    }

    /// Takes over what the person did to the page this one takes the place of: the overviews they
    /// opened, the sections they paused and the controls the page keeps.
    pub fn keep(&mut self, before: &Document) {
        self.restore(&kept(&before.root), owned(&before.root));
    }

    fn restore(&mut self, values: &BTreeMap<String, Value>, own: Vec<(String, Props)>) {
        for (id, props) in own {
            if let Some(n) = found(&mut self.root, &id) {
                n.props.extend(props.into_iter().filter(|(k, _)| k != ARRIVED));
            }
        }
        for (name, value) in values {
            set_among(&mut self.root, name, value);
        }
        judge(&mut self.root);
        focus::stamp(&mut self.root);
    }

    /// Puts a section's items, or the section as it is now, into the page. `elapsed`: how many
    /// seconds ago the page came. Says whether the section is on the page.
    pub fn apply(&mut self, got: SectionItems, elapsed: i64) -> bool {
        let (values, own) = (kept(&self.root), owned(&self.root));
        let Some(n) = found(&mut self.root, &got.section) else { return false };
        let empty = got.state == "empty";
        let mut items = got.items;
        items.iter_mut().for_each(|c| arrived(c, elapsed));
        if got.replace || empty {
            n.props = got.props;
            n.children = items;
            n.action = got.action;
            n.live = got.live.or_else(|| n.live.take().filter(|_| empty));
            n.state = got.state;
            arrived(n, elapsed);
        } else {
            n.props.extend(got.props);
            n.children.extend(items);
            n.state.clear();
        }
        if got.next.is_empty() {
            n.props.remove("more");
        } else {
            n.props.insert("more".into(), json!({"url": got.next}));
        }
        self.restore(&values, own);
        true
    }
}

/// Faster rereads a command asked for.
#[derive(Debug, Clone, PartialEq)]
struct Soon {
    every: f64,
    until: f64,
    /// These sections; none: the whole page.
    sections: Option<Vec<String>>,
}

/// What to ask the server for again now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Again {
    /// The whole page.
    pub page: bool,
    /// Each section and the address to ask, when it isn't the whole page.
    pub sections: Vec<(String, String)>,
}

/// Keeps count of when each live section of a page is asked for again. An app makes one with each
/// page it opens, tells it of every answer, and asks it what is [`Rereads::due`]. Its times are
/// seconds of any clock that only goes forward.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rereads {
    /// When each section was last asked for.
    asked: BTreeMap<String, f64>,
    opened: f64,
    page: f64,
    soon: Option<Soon>,
}

impl Rereads {
    /// For a page that came at `now`.
    pub fn new(now: f64) -> Self {
        Self { opened: now, page: now, ..Self::default() }
    }

    /// A command was answered: it may ask for faster rereads for a while.
    pub fn answered(&mut self, answer: &Answer, now: f64) {
        if answer.refresh_sec <= 0 {
            return;
        }
        let during = if answer.refresh_for_sec > 0 { answer.refresh_for_sec.min(SOON.1) } else { SOON.0 };
        let sections = answer.refresh.as_ref().and_then(Value::as_array);
        self.soon = Some(Soon {
            every: answer.refresh_sec.clamp(EVERY.0, EVERY.1) as f64,
            until: now + during as f64,
            sections: sections.map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
        });
    }

    /// The server's event stream said something changed. The sections that follow it are due the
    /// next time they are asked about.
    pub fn changed(&mut self, doc: &Document, topic: &str) {
        each(&doc.root, &mut |n| {
            if n.live.as_ref().is_some_and(|l| !topic.is_empty() && l.topic == topic) {
                self.asked.insert(n.id.clone(), f64::NEG_INFINITY);
            }
        });
    }

    /// A section was answered, or failed: it is asked for again only so long after.
    pub fn done(&mut self, section: &str, now: f64) {
        self.asked.insert(section.into(), now);
    }

    /// What to ask for now. `seen` are the live sections in the window ([`crate::scene::Scene`]'s
    /// `refresh`); with `hidden`, the window isn't shown, and nothing is asked. Each is taken as
    /// asked for at once, so that a slow answer isn't asked for twice.
    pub fn due(&mut self, doc: &Document, seen: &[&str], hidden: bool, now: f64) -> Again {
        let mut out = Again::default();
        if hidden {
            return out;
        }
        if self.soon.as_ref().is_some_and(|s| now >= s.until) {
            self.soon = None;
        }
        if let Some(s) = self.soon.as_ref().filter(|s| s.sections.is_none())
            && now - self.page >= s.every
        {
            self.page = now;
            self.asked.clear();
            self.opened = now;
            return Again { page: true, ..out };
        }
        each(&doc.root, &mut |n| {
            let Some(live) = n.live.as_ref().filter(|l| !l.url.is_empty()) else { return };
            let sooner = self.soon.as_ref().filter(|s| s.sections.as_ref().is_some_and(|l| l.contains(&n.id)));
            if n.props.flag(PAUSED, false) || (!seen.contains(&n.id.as_str()) && sooner.is_none()) {
                return;
            }
            let last = self.asked.get(&n.id).copied().unwrap_or(self.opened);
            let every = sooner.map(|s| s.every).or((live.every_sec > 0).then(|| live.every_sec.clamp(EVERY.0, EVERY.1) as f64));
            if last == f64::NEG_INFINITY || every.is_some_and(|e| now - last >= e) {
                out.sections.push((n.id.clone(), live.url.clone()));
            }
        });
        for (id, _) in &out.sections {
            self.asked.insert(id.clone(), now);
        }
        out
    }

    /// In how many seconds something is due again, for a timer; none while nothing is live.
    pub fn next(&self, doc: &Document, seen: &[&str], now: f64) -> Option<f64> {
        let mut soonest: Option<f64> = self.soon.as_ref().filter(|s| s.sections.is_none()).map(|s| self.page + s.every);
        each(&doc.root, &mut |n| {
            let Some(live) = n.live.as_ref().filter(|_| !n.props.flag(PAUSED, false)) else { return };
            let sooner = self.soon.as_ref().filter(|s| s.sections.as_ref().is_some_and(|l| l.contains(&n.id)));
            if !seen.contains(&n.id.as_str()) && sooner.is_none() {
                return;
            }
            let every = sooner.map(|s| s.every).or((live.every_sec > 0).then_some(live.every_sec as f64));
            let last = self.asked.get(&n.id).copied().unwrap_or(self.opened);
            if let Some(at) = every.map(|e| last + e).or((last == f64::NEG_INFINITY).then_some(now)) {
                soonest = Some(soonest.map_or(at, |s| s.min(at)));
            }
        });
        soonest.map(|at| (at - now).max(0.0))
    }
}

impl Document {
    /// What the countdowns that have run out ask for, each once: an app runs these and calls
    /// [`Document::ran_out`] for each. `elapsed`: how many seconds ago the page came.
    pub fn expired(&self, elapsed: i64) -> Vec<(String, Action)> {
        let mut out = Vec::new();
        each(&self.root, &mut |n| {
            if n.component == "Countdown" && left(&n.props, elapsed) == 0 && !n.props.flag("ranOut", false) {
                let action = n.props.get("expired").and_then(|a| serde_json::from_value(a.clone()).ok());
                out.extend(action.map(|a| (n.id.clone(), a)));
            }
        });
        out
    }

    /// In how many seconds the next countdown that asks for something runs out, also one that isn't in
    /// the window. `None`: none does.
    pub fn expires(&self, elapsed: i64) -> Option<i64> {
        let mut next: Option<i64> = None;
        each(&self.root, &mut |n| {
            if n.component == "Countdown" && n.props.contains_key("expired") && !n.props.flag("ranOut", false) {
                let at = left(&n.props, elapsed);
                next = Some(next.map_or(at, |s| s.min(at)));
            }
        });
        next
    }

    /// Notes that what a countdown asks for was run.
    pub fn ran_out(&mut self, id: &str) {
        if let Some(n) = found(&mut self.root, id) {
            n.props.insert("ranOut".into(), true.into());
        }
    }
}

/// How many seconds a countdown has left.
pub(crate) fn left(p: &Props, elapsed: i64) -> i64 {
    (p.int("seconds", 0) - (elapsed - p.int(ARRIVED, 0)).max(0)).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(v: Value) -> Document {
        Document { root: serde_json::from_value(v).unwrap(), ..Document::default() }
    }

    fn page() -> Document {
        doc(json!({"type": "Page", "id": "page", "children": [
            {"type": "Table", "id": "now", "live": {"everySec": 15, "url": "/now", "pausable": true}},
            {"type": "List", "id": "opts", "children": [{"type": "ListItem", "id": "opts:d",
                "props": {"control": {"type": "switch", "name": "desktop", "value": false, "keep": true}}}]},
            {"type": "Text", "id": "extra", "showIf": {"name": "desktop"}, "hidden": true, "props": {"text": "More"}},
        ]}))
    }

    #[test]
    fn a_live_section_is_asked_for_while_it_is_seen_and_not_paused() {
        let (mut d, mut r) = (page(), Rereads::new(0.0));
        assert_eq!(r.due(&d, &["now"], false, 10.0), Again::default());
        assert_eq!(r.due(&d, &["now"], true, 20.0), Again::default(), "the window is hidden");
        assert_eq!(r.due(&d, &[], false, 20.0), Again::default(), "it is scrolled away");
        assert_eq!(r.due(&d, &["now"], false, 20.0).sections, [("now".to_owned(), "/now".to_owned())]);
        assert!(d.toggle_pause("now"));
        assert_eq!(r.due(&d, &["now"], false, 99.0), Again::default());
    }

    #[test]
    fn a_command_can_ask_for_faster_rereads_for_a_while() {
        let (d, mut r) = (page(), Rereads::new(0.0));
        r.answered(&Answer::refresh_sections(["now"]).with_refresh_every(4, 120), 0.0);
        assert_eq!(r.due(&d, &["now"], false, 4.0).sections.len(), 1);
        assert_eq!(r.due(&d, &["now"], false, 125.0).sections.len(), 1);
        assert!(r.due(&d, &["now"], false, 130.0).sections.is_empty(), "its own pace again");
    }

    #[test]
    fn a_countdown_says_when_it_runs_out_and_asks_once() {
        let mut d = doc(json!({"type": "Page", "id": "page", "children": [
            {"type": "Countdown", "id": "c", "props": {"seconds": 30, "expired": {"type": "command", "op": "refresh"}}},
            {"type": "Countdown", "id": "quiet", "props": {"seconds": 5}},
        ]}));
        assert_eq!((d.expires(10), d.expired(10).len()), (Some(20), 0));
        assert_eq!((d.expires(40), d.expired(40).len()), (Some(0), 1));
        d.ran_out("c");
        assert_eq!((d.expires(40), d.expired(40).len()), (None, 0));
    }

    #[test]
    fn a_switch_kept_on_the_page_lasts_through_a_refresh() {
        let mut d = page();
        assert!(d.set_value("desktop", &true.into()));
        assert!(!d.find("extra").unwrap().hidden);
        let mut again = page();
        again.keep(&d);
        assert!(!again.find("extra").unwrap().hidden);
    }
}
