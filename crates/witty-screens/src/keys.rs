// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the keys of a remote and a keyboard do on a page besides moving and selecting: the page's
//! own keys, playing the highlighted row, and moving through a guide by pages and by days. An app
//! says which key was pressed and does what is answered, so a key does the same everywhere.

use crate::render::query_escape;
use crate::{Action, Document, KeyAction, Node, Props, PropsExt};
use serde::Deserialize;
use serde_json::Value;

/// The keys a page may give something to do. The colour keys are a remote's A, B, C and D. x and y
/// are the left and the top one of a controller's four buttons, whatever is printed on them; l1 and
/// r1 its shoulders, start and select the two in its middle.
pub const PAGE_KEYS: [&str; 13] = ["red", "green", "yellow", "blue", "play", "info", "menu", "x", "y", "l1", "r1", "start", "select"];

/// The key of a remote or a keyboard that stands for a controller's, and the other way round: a page
/// that names one gets both.
const TWINS: [(&str, &str); 4] = [("x", "blue"), ("y", "yellow"), ("start", "menu"), ("select", "info")];

fn twin(key: &str) -> Option<&'static str> {
    TWINS.iter().find_map(|(a, b)| {
        if *a == key {
            Some(*b)
        } else if *b == key {
            Some(*a)
        } else {
            None
        }
    })
}

/// What a person has in hand, for the names of keys on the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Held {
    /// A keyboard.
    #[default]
    Keyboard,
    /// A television's remote.
    Remote,
    /// A controller with X at the left and Y at the top.
    Letters,
    /// A controller with Y at the left and X at the top.
    Crossed,
    /// A controller with a square at the left and a triangle at the top.
    Shapes,
}

/// The page key a letter or sign of a keyboard stands for, by the name keyboards give it. An app asks
/// [`Document::key_action`] for it where nobody is typing, and lets the key be when nothing is answered.
pub fn letter_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "x" | "X" => "x",
        "y" | "Y" => "y",
        "[" => "l1",
        "]" => "r1",
        "m" | "M" => "start",
        "i" | "I" => "select",
        _ => return None,
    })
}

/// What is printed on one of the keys a controller has ([`PAGE_KEYS`] from `x` on), or on the key that stands for it
/// on what is in hand. A page's `yellow`, `blue`, `menu` and `info` are named so too while a controller is in hand.
/// "": it is none of them.
pub fn key_cap(key: &str, held: Held) -> &'static str {
    let pad = !matches!(held, Held::Keyboard | Held::Remote);
    let key = if pad { TWINS.iter().find(|(_, b)| *b == key).map_or(key, |(a, _)| *a) } else { key };
    match (key, held) {
        ("x", Held::Keyboard | Held::Letters) | ("y", Held::Crossed) => "X",
        ("y", Held::Keyboard | Held::Letters) | ("x", Held::Crossed) => "Y",
        ("x", Held::Shapes) => "Square",
        ("y", Held::Shapes) => "Triangle",
        ("x", Held::Remote) => "Blue",
        ("y", Held::Remote) => "Yellow",
        ("l1", Held::Keyboard) => "[",
        ("r1", Held::Keyboard) => "]",
        ("l1", Held::Letters) => "LB",
        ("r1", Held::Letters) => "RB",
        ("l1", Held::Crossed) => "L",
        ("r1", Held::Crossed) => "R",
        ("l1", Held::Shapes) => "L1",
        ("r1", Held::Shapes) => "R1",
        ("start", Held::Keyboard) => "M",
        ("select", Held::Keyboard) => "I",
        ("start", Held::Remote) => "Menu",
        ("select", Held::Remote) => "Info",
        ("start", _) => "Start",
        ("select", _) => "Select",
        _ => "",
    }
}

/// A way through a guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideMove {
    /// The rows above those in view: Page up, Channel up.
    PageUp,
    /// The rows below: Page down, Channel down.
    PageDown,
    /// The first row.
    First,
    /// The last row.
    Last,
    /// The time before what is in view.
    Earlier,
    /// The time after it.
    Later,
    /// The same time the day before.
    DayBack,
    /// The same time the day after.
    DayOn,
    /// Now.
    Now,
}

impl GuideMove {
    /// What a key does in a guide, by the name keyboards and remotes give it (`KeyboardEvent.key`), so it
    /// does the same in every app. `None`: the key is for something else.
    pub fn of_key(key: &str, shift: bool) -> Option<Self> {
        Some(match (key, shift) {
            ("PageUp" | "ChannelUp", false) => Self::PageUp,
            ("PageDown" | "ChannelDown", false) => Self::PageDown,
            ("Home", false) => Self::First,
            ("End", false) => Self::Last,
            ("ArrowLeft", true) | ("MediaRewind", false) => Self::Earlier,
            ("ArrowRight", true) | ("MediaFastForward", false) => Self::Later,
            ("PageUp", true) | ("MediaTrackPrevious", false) => Self::DayBack,
            ("PageDown", true) | ("MediaTrackNext", false) => Self::DayOn,
            ("Home", true) | ("Guide", false) => Self::Now,
            _ => return None,
        })
    }
}

/// What moving through a guide comes to.
#[derive(Debug, Clone, PartialEq)]
// One is made for a press of a key and matched at once, never kept: a box would cost every app a change for nothing.
#[allow(clippy::large_enum_variant)]
pub enum GuideGo {
    /// Focus goes to this node.
    Focus(String),
    /// This is carried out: the page is asked for at another time.
    Run(Box<Action>),
}

/// An action with a value of the app's own put in: in its address for a place in the app, else
/// among its values.
pub(crate) fn given(mut a: Action, key: &str, value: impl Into<Value>) -> Action {
    let value = value.into();
    if a.kind != "navigate" {
        a.params.insert(key.into(), value);
        return a;
    }
    let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let (path, query) = a.to.split_once('?').unwrap_or((&a.to, ""));
    let mut parts: Vec<String> =
        query.split('&').filter(|q| !q.is_empty() && q.split('=').next() != Some(key)).map(str::to_owned).collect();
    parts.push(format!("{key}={}", query_escape(&text)));
    a.to = format!("{path}?{}", parts.join("&"));
    a
}

/// The nodes from the page down to the one with this ID.
fn way<'n>(n: &'n Node, id: &str, out: &mut Vec<&'n Node>) -> bool {
    out.push(n);
    if n.id == id || n.children.iter().any(|c| way(c, id, out)) {
        return true;
    }
    out.pop();
    false
}

fn action(p: &Props, key: &str) -> Option<Action> {
    Action::deserialize(p.get(key)?).ok()
}

fn keys(p: &Props) -> impl Iterator<Item = KeyAction> {
    p.array("keys").iter().filter_map(|k| KeyAction::deserialize(k).ok())
}

impl Document {
    /// What a key does while focus is on `focused` (a node's ID, or "" for none): what the parts
    /// around it say, the nearest first, then what the page's key legend says. `play` on a guide
    /// plays the highlighted row. `None`: the app does what the key usually does.
    pub fn key_action(&self, focused: &str, key: &str) -> Option<Action> {
        self.key_said(focused, key).or_else(|| self.key_said(focused, twin(key)?))
    }

    fn key_said(&self, focused: &str, key: &str) -> Option<Action> {
        let mut path = Vec::new();
        if !focused.is_empty() {
            way(&self.root, focused, &mut path);
        }
        if path.is_empty() {
            path.push(&self.root);
        }
        let about = |c: &str| path.iter().rev().find(|n| n.component == c).map_or("", |n| n.props.text("itemId"));
        let (row, slot) = (about("TimeRow"), about("TimeSlot"));
        for n in path.iter().rev() {
            if let Some(a) = keys(&n.props).find(|k| k.key == key).and_then(|k| k.action) {
                return Some(filled(a, row, slot));
            }
            if key == "play"
                && let Some(a) = action(&n.props, "play")
            {
                return Some(a);
            }
        }
        fn legend(n: &Node, key: &str) -> Option<Action> {
            let own = || keys(&n.props).find(|k| k.key == key).and_then(|k| k.action);
            if n.component == "KeyLegend" { own() } else { n.children.iter().find_map(|c| legend(c, key)) }
        }
        legend(&self.root, key).map(|a| filled(a, row, slot))
    }

    /// The guide around a node: its `TimeGrid`, whose children are its rows.
    pub fn guide_around(&self, focused: &str) -> Option<&Node> {
        let mut path = Vec::new();
        way(&self.root, focused, &mut path);
        path.into_iter().find(|n| n.component == "TimeGrid")
    }

    /// Whether the page has a guide on it.
    pub fn has_guide(&self) -> bool {
        fn any(n: &Node) -> bool {
            n.component == "TimeGrid" || n.children.iter().any(any)
        }
        any(&self.root)
    }

    /// Where a move through the guide around `focused` leads. `page` is how many rows are in view.
    /// `None`: there is no guide there, or it can't go that way.
    pub fn guide_move(&self, focused: &str, to: GuideMove, page: usize) -> Option<GuideGo> {
        let mut path = Vec::new();
        way(&self.root, focused, &mut path);
        let at = path.iter().position(|n| n.component == "TimeGrid")?;
        let grid = path[at];
        let (start, end) = (grid.props.int("start", 0), grid.props.int("end", 0));
        let shift = |to: Value| action(&grid.props, "shift").map(|a| GuideGo::Run(Box::new(given(a, "at", to))));
        const DAY: i64 = 86_400;
        match to {
            GuideMove::Earlier => return shift((start - (end - start)).into()),
            GuideMove::Later => return shift(end.into()),
            GuideMove::DayBack => return shift((start - DAY).into()),
            GuideMove::DayOn => return shift((start + DAY).into()),
            GuideMove::Now => return shift("now".into()),
            _ => {}
        }
        let row = path.get(at + 1)?;
        let from = grid.children.iter().position(|r| r.id == row.id)?;
        let last = grid.children.len().checked_sub(1)?;
        let target = match to {
            GuideMove::PageUp => from.saturating_sub(page.max(1)),
            GuideMove::PageDown => (from + page.max(1)).min(last),
            GuideMove::First => 0,
            _ => last,
        };
        // The same time on the other row: the slot that is on when the highlighted one starts.
        let when = path.get(at + 2).map_or(start, |s| s.props.int("start", 0)).max(start);
        let up = target < from;
        let mut rows: Vec<usize> = if up { (target..from).collect() } else { (from + 1..=target).rev().collect() };
        rows.dedup();
        rows.into_iter().find_map(|r| {
            let stops = || grid.children[r].children.iter().filter(|s| s.focus.is_some());
            let on = stops().find(|s| s.props.int("start", 0) <= when && when < s.props.int("end", 0));
            on.or_else(|| stops().min_by_key(|s| (s.props.int("start", 0) - when).abs())).map(|s| GuideGo::Focus(s.id.clone()))
        })
    }
}

/// A grid's key action about what is highlighted: `{item}` in an address is the slot and `{row}`
/// its row; a command without an item is about the slot, and is told the row.
fn filled(mut a: Action, row: &str, slot: &str) -> Action {
    let item = if slot.is_empty() { row } else { slot };
    if a.kind == "navigate" {
        a.to = a.to.replace("{item}", &query_escape(item)).replace("{row}", &query_escape(row));
    } else if a.item.is_empty() && !item.is_empty() {
        a.item = item.into();
        a.params.entry("row").or_insert_with(|| row.into());
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_key_goes_one_way_through_a_guide() {
        assert_eq!(GuideMove::of_key("ChannelDown", false), Some(GuideMove::PageDown));
        assert_eq!(GuideMove::of_key("PageDown", true), Some(GuideMove::DayOn));
        assert_eq!(GuideMove::of_key("ArrowLeft", false), None, "an arrow alone moves the highlight");
    }

    #[test]
    fn a_value_goes_into_an_address_or_among_the_values() {
        assert_eq!(given(Action::navigate("/m/x/guide?at=1&set=a"), "at", 5).to, "/m/x/guide?set=a&at=5");
        assert_eq!(given(Action::command("x:go", ""), "set", "news").params["set"], json!("news"));
    }
}
