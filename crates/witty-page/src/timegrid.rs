//! A TV guide on a page (a `TimeGrid`): what the app has to do with it that no other part of a page needs. WittyScreens
//! draws the rows and the slots, and moves the highlight between them; the time it shows is moved by asking for the page
//! again with another left edge, the line at now moves as time passes, and the highlighted channel plays in a box.

use std::time::Instant;

use witty_scene::{Access, Action, Fill, Focus, NodeId, Paint, Rect, Role, Scene, TextMeasure, TextStyle, Theme, When};
use witty_screens::{Action as Asked, Document, Node, PropsExt, scene as screens};

use crate::{Page, UNNAMED, action, part_id, rect};

/// Half an hour: how far one step past an edge goes, and where the times along the top stand.
pub const STEP: i64 = 1800;
/// A day.
pub const DAY: i64 = 86_400;

/// The guide of a page, as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The times at its edges, and now, in seconds since 1970.
    pub start: i64,
    pub end: i64,
    pub now: i64,
    /// The route that shows other times, with `at` put in.
    pub shift: String,
    /// The node of the guide itself.
    pub node: String,
}

/// One programme in a guide.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: NodeId,
    /// The channel's node, and the route that plays it now. None for one that can't be played.
    pub row: String,
    pub live: Option<String>,
    pub channel: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    /// What can be done with it, in words.
    pub actions: Vec<(String, Action)>,
}

/// The box the highlighted channel plays in.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub row: String,
    pub route: String,
    /// On the page, which may be scrolled. Empty when it plays in the corner of the window.
    pub rect: Rect,
    /// Where its buttons go.
    pub controls: Rect,
    pub corner: bool,
    pub muted: bool,
    pub settle_ms: u64,
    /// It goes on when the highlight leaves the channel.
    pub keep: bool,
}

/// Where the parts of a guide are on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// Above the channels' names, left of the times.
    pub head: Rect,
    /// The rows, from the first to the last.
    pub rows: Rect,
    /// How wide one second is.
    pub second: f32,
}

fn grid_in(node: &Node) -> Option<&Node> {
    if node.component == "TimeGrid" { Some(node) } else { node.children.iter().find_map(grid_in) }
}

fn grid_in_mut(node: &mut Node) -> Option<&mut Node> {
    if node.component == "TimeGrid" { Some(node) } else { node.children.iter_mut().find_map(grid_in_mut) }
}

/// A route with another left edge: what else its query says stays, and so does what the page now asks for that the shift
/// doesn't say (such as the words the channels are found by).
pub fn shifted(shift: &str, page: &str, at: &str) -> String {
    // A guide that doesn't say moves on its own address.
    let shift = if shift.is_empty() { page } else { shift };
    let (path, own) = shift.split_once('?').unwrap_or((shift, ""));
    let (page_path, asked) = page.split_once('?').unwrap_or((page, ""));
    let name = |pair: &str| pair.split('=').next().unwrap_or_default().to_owned();
    let mut query: Vec<String> =
        own.split('&').filter(|pair| !pair.is_empty() && name(pair) != "at").map(str::to_owned).collect();
    if page_path == path {
        for pair in asked.split('&').filter(|pair| !pair.is_empty() && name(pair) != "at") {
            if !query.iter().any(|known| name(known) == name(pair)) {
                query.push(pair.to_owned());
            }
        }
    }
    query.push(format!("at={at}"));
    format!("{path}?{}", query.join("&"))
}

/// Moves the line at now, and how much of what is on has gone by. Whether anything is different.
fn move_on(document: &mut Document, now: i64) -> bool {
    let Some(grid) = grid_in_mut(&mut document.root) else { return false };
    if grid.props.int("now", 0) == now {
        return false;
    }
    grid.props.insert("now".into(), now.into());
    for row in &mut grid.children {
        for slot in &mut row.children {
            let (start, end) = (slot.props.int("start", 0), slot.props.int("end", 0));
            // A slot that is cut off by the edge says how much of the whole has gone by only when the server drew it.
            if start <= now && now < end {
                let part = (now - start) as f64 / (end - start) as f64;
                let known = slot.props.num("progress").unwrap_or(0.0);
                slot.props.insert("progress".into(), part.max(known).into());
            } else {
                slot.props.remove("progress");
            }
        }
    }
    true
}

impl Page {
    fn grid_node(&self) -> Option<&Node> {
        grid_in(&self.document().root)
    }

    /// The guide on this page, when it has one.
    pub fn grid(&self) -> Option<Grid> {
        let node = self.grid_node()?;
        let p = &node.props;
        let shift = p.object("shift").map(|shift| shift.text_or("to", "")).unwrap_or("");
        Some(Grid {
            start: p.int("start", 0),
            end: p.int("end", 0),
            now: p.int("now", 0) + self.age(Instant::now()) as i64,
            shift: shift.to_owned(),
            node: node.id.clone(),
        })
    }

    /// The first address under this one that a control of the page goes to.
    pub fn link_under(&self, under: &str) -> Option<String> {
        fn find<'a>(node: &'a Node, under: &str) -> Option<&'a str> {
            let own = node.action.as_ref().map(|action| action.to.as_str());
            let to = [own, Some(node.props.text("to"))].into_iter().flatten().find(|to| to.starts_with(under));
            to.or_else(|| node.children.iter().find_map(|child| find(child, under)))
        }
        find(&self.document().root, under).map(str::to_owned)
    }

    /// The programme a node of the scene is.
    pub fn grid_slot(&self, id: NodeId) -> Option<Slot> {
        let grid = self.grid_node()?;
        grid.children.iter().find_map(|row| {
            let slot = row.children.iter().find(|slot| part_id("", &slot.id, "") == id)?;
            let actions = slot.props.array("actions").iter().filter_map(|offer| {
                let offer = offer.as_object()?;
                let does: Asked = serde_json::from_value(offer.get("action")?.clone()).ok()?;
                Some((offer.text("label").to_owned(), action(&does, &grid.id)?))
            });
            let live = row.props.text("live");
            Some(Slot {
                id,
                row: row.id.clone(),
                live: (!live.is_empty()).then(|| live.to_owned()),
                channel: [row.props.text("number"), row.props.text("title")].join(" ").trim().to_owned(),
                title: slot.props.text("title").to_owned(),
                start: slot.props.int("start", 0),
                end: slot.props.int("end", 0),
                actions: actions.collect(),
            })
        })
    }

    /// The slot of a channel (its node, or the route that plays it) that is on at a time, to put the highlight on: the
    /// nearest of those that can have it.
    pub fn grid_at(&self, channel: &str, at: i64) -> Option<NodeId> {
        let grid = self.grid_node()?;
        let row = grid.children.iter().find(|row| row.id == channel || row.props.text("live") == channel)?;
        let away = |slot: &&Node| {
            let (start, end) = (slot.props.int("start", 0), slot.props.int("end", 0));
            if at < start { start - at } else { (at - end + 1).max(0) }
        };
        let near = row.children.iter().filter(|slot| slot.action.is_some()).min_by_key(away)?;
        Some(part_id("", &near.id, ""))
    }

    /// The slot some rows above or below another, on at the same time: a page of channels up or down.
    pub fn grid_rows_on(&self, from: NodeId, by: i32) -> Option<NodeId> {
        let slot = self.grid_slot(from)?;
        let grid = self.grid_node()?;
        let here = grid.children.iter().position(|row| row.id == slot.row)? as i64;
        let to = (here + i64::from(by)).clamp(0, grid.children.len() as i64 - 1);
        if to == here {
            return None;
        }
        let at = slot.start.max(self.grid()?.start);
        // A row with nothing to press is passed over.
        let step = i64::from(by.signum());
        let (mut row, end) = (to, if by > 0 { grid.children.len() as i64 } else { -1 });
        while row != end {
            if let Some(found) = self.grid_at(&grid.children[row as usize].id, at) {
                return Some(found);
            }
            row += step;
        }
        None
    }

    /// Moves the line at now to this time. `false` when it is there already, or there is no guide.
    pub fn grid_now(&mut self, now: i64, text: &mut dyn TextMeasure) -> bool {
        if self.grid_node().is_none() {
            return false;
        }
        // The line goes on by itself from where it was when the page came: only a clock that was wrong moves it here.
        let came = now - self.age(Instant::now()) as i64;
        if self.grid_node().is_some_and(|grid| (grid.props.int("now", 0) - came).abs() < 30) {
            return false;
        }
        let mut document = self.document().clone();
        let moved = move_on(&mut document, came);
        if moved {
            self.put(document, text);
        }
        moved
    }

    /// The box the highlighted channel plays in, as the page was last drawn.
    pub fn grid_preview(&self) -> Option<Preview> {
        let live: &screens::Live<'_> = self.sheet.borrow_dependent().scene.live.first()?;
        Some(Preview {
            row: live.node.to_owned(),
            route: live.route.to_owned(),
            rect: rect(live.rect),
            controls: rect(live.controls),
            corner: live.corner,
            muted: live.muted,
            settle_ms: live.settle_ms.clamp(0, 10_000) as u64,
            keep: live.keep,
        })
    }

    /// Where the guide is on the page, as it was last drawn. `None` before anything of it is.
    pub fn grid_places(&self) -> Option<Places> {
        let grid = self.grid_node()?;
        let (start, end) = (grid.props.int("start", 0), grid.props.int("end", 0));
        let scene = &self.sheet.borrow_dependent().scene;
        let rows: Vec<(usize, &screens::Rect)> = scene
            .access
            .iter()
            .filter(|entry| entry.role == "row")
            .filter_map(|entry| Some((grid.children.iter().position(|row| row.id == entry.node)?, &entry.rect)))
            .collect();
        let (at, first) = rows.first()?;
        // The slots begin where the channels' names end.
        let slots = scene.access.iter().filter(|entry| entry.role == "gridcell");
        let left = slots.map(|entry| entry.rect.x).min_by(f32::total_cmp)?;
        let top = first.y - *at as f32 * first.h;
        let high = (16.0 * self.space.text_scale * 1.9).max(26.0).max(self.space.min_target);
        Some(Places {
            head: Rect::new(first.x, top - high - 2.0, left - first.x, high),
            rows: Rect::new(first.x, top, first.w, first.h * grid.children.len() as f32),
            second: (first.x + first.w - left) / (end - start).max(1) as f32,
        })
    }
}

/// A button the app puts on a page, which scrolls with it.
pub struct Button<'a> {
    pub key: &'static str,
    pub words: &'a str,
    /// What a screen reader says.
    pub spoken: &'a str,
    pub at: Rect,
}

/// Draws the app's own buttons, reached after everything the page has.
pub fn buttons(scene: &mut Scene, theme: &Theme, group: &str, buttons: &[Button<'_>]) {
    for (order, button) in buttons.iter().enumerate() {
        let id = NodeId::of(button.key);
        let ground = |color, border| Paint::Box { fill: Fill::Solid(color), radius: button.at.h / 2.0, border };
        let node = scene.push(button.key, button.at, Some(0), ground(theme.card, Some((1.0, theme.border))));
        node.access = Some(Access::new(Role::Button, button.spoken));
        node.focus = Some(Focus { order: u32::MAX - 100 + order as u32, group: Some(group.to_owned()) });
        node.action = Some(Action::App(button.key));
        let size = (button.at.h * 0.5).max(11.0);
        let words = Rect::new(button.at.x, button.at.y + (button.at.h - size * 1.3) / 2.0, button.at.w, size * 1.3);
        let mut put = |rect, when, paint| {
            let node = scene.push("", rect, Some(0), paint);
            (node.id, node.when) = (UNNAMED, when);
        };
        let set =
            |color| Paint::Text { text: button.words.to_owned(), style: TextStyle::new(size, color).bold().centered() };
        put(words, When::Always, set(theme.text));
        put(button.at, When::Focused(id), ground(theme.accent, None));
        put(words, When::Focused(id), set(theme.on_accent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_in_time_keeps_what_the_page_was_asked_for() {
        assert_eq!(shifted("/grid", "/grid", "1800"), "/grid?at=1800");
        assert_eq!(shifted("/grid", "/grid?find=news&at=now", "3600"), "/grid?find=news&at=3600");
        assert_eq!(shifted("/grid?set=1", "/grid?set=2&at=5", "now"), "/grid?set=1&at=now");
        assert_eq!(shifted("/grid", "/elsewhere?find=news", "now"), "/grid?at=now");
    }
}
