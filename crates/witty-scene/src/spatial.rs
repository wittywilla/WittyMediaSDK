//! Which control is next in a direction, by where things are: the lowest score wins, by the numbers every client shares
//! (`nav.weights` in the server's themes/tokens.json). A remote, a controller's stick and the arrow keys all go by it.

use crate::{Direction, Node, NodeId, Rect, Role, Scene};

/// How much each thing counts against a control, going up, down, left and right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weights {
    /// For each point it is off to the side.
    pub off_line: [f32; 4],
    /// For each point the middle of where focus is, is from being over it.
    pub off_centre: [f32; 4],
    /// For being off to the side at all.
    pub leaves_line: [f32; 4],
}

impl Default for Weights {
    fn default() -> Self {
        WEIGHTS
    }
}

/// `nav.weights` of the tokens, for a theme that sends none. Along a line, staying on it matters most; up and down, the eye shifts sideways gladly.
pub const WEIGHTS: Weights = Weights {
    off_line: [1.2, 1.2, 4.0, 4.0],
    off_centre: [0.3, 0.3, 0.1, 0.1],
    leaves_line: [0.0, 0.0, 4000.0, 4000.0],
};

/// Where a direction is in the weights. `None` for reading order, which has no place on the screen.
fn at(direction: Direction) -> Option<usize> {
    Some(match direction {
        Direction::Up => 0,
        Direction::Down => 1,
        Direction::Left => 2,
        Direction::Right => 3,
        Direction::Next | Direction::Previous => return None,
    })
}

/// How far off to the side one place is of another: nothing when they overlap across the way that is gone.
fn aside(from: &Rect, to: &Rect, direction: Direction) -> f32 {
    let (near, far, near_to, far_to) = match direction {
        Direction::Left | Direction::Right => (from.y, from.bottom(), to.y, to.bottom()),
        _ => (from.x, from.right(), to.x, to.right()),
    };
    (near.max(near_to) - far.min(far_to)).max(0.0)
}

/// How far one place is from another in a direction, smaller being better. `None` when it isn't that way at all.
pub fn score(from: &Rect, to: &Rect, direction: Direction, weights: &Weights) -> Option<f32> {
    let way = at(direction)?;
    let middle = |rect: &Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let ((x, y), (to_x, to_y)) = (middle(from), middle(to));
    // To the nearest part of it: a programme in a guide can be as wide as the screen, and its middle says nothing.
    let off = |at: f32, low: f32, high: f32| if at < low { low - at } else { (at - high).max(0.0) };
    let (ahead, gap, centre) = match direction {
        Direction::Right => (to_x > x + 1.0, to.x - from.right(), off(y, to.y, to.bottom())),
        Direction::Left => (to_x < x - 1.0, from.x - to.right(), off(y, to.y, to.bottom())),
        Direction::Down => (to_y > y + 1.0, to.y - from.bottom(), off(x, to.x, to.right())),
        _ => (to_y < y - 1.0, from.y - to.bottom(), off(x, to.x, to.right())),
    };
    let aside = aside(from, to, direction);
    let leaves = if aside > 0.0 { weights.leaves_line[way] } else { 0.0 };
    ahead.then(|| gap.max(0.0) + aside * weights.off_line[way] + leaves + centre * weights.off_centre[way])
}

/// The group a stop is in.
fn group(node: &Node) -> Option<&str> {
    node.focus.as_ref()?.group.as_deref().filter(|group| !group.is_empty())
}

/// Whether a node is scrolled out of sight in something that `from` isn't in. It still has a place, which can be right
/// over something else, so it isn't chosen from outside.
fn hidden(scene: &Scene, node: &Node, from: Option<usize>) -> bool {
    let above = |mut scroller: Option<usize>, wanted: usize| {
        while let Some(at) = scroller {
            if at == wanted {
                return true;
            }
            scroller = scene.scrollers.get(at).and_then(|scroller| scroller.parent);
        }
        false
    };
    let rect = scene.on_screen(node).0;
    let mut inside = node.scroller;
    while let Some(at) = inside {
        if above(from, at) {
            return false;
        }
        let Some(scroller) = scene.scrollers.get(at) else { return false };
        // Its own window, not what is left of that on the screen: a row under the screen's edge is only as far away as
        // the page has to scroll.
        let (x, y) = scene.frame(scroller.parent).0;
        if rect.intersect(&scroller.viewport.translated(x, y)).is_empty() {
            return true;
        }
        inside = scroller.parent;
    }
    false
}

/// The stop nearest in a direction from the one that has focus, of those `may` lets through. `strays`: going along a
/// line, one that is on another line will do when nothing else is that way.
pub fn nearest(
    scene: &Scene,
    from: NodeId,
    direction: Direction,
    strays: bool,
    may: impl Fn(&Node) -> bool,
) -> Option<NodeId> {
    let start = scene.node(from)?;
    let here = scene.on_screen(start).0;
    let sideways = matches!(direction, Direction::Left | Direction::Right);
    let row = group(start);
    let mut best: Option<(bool, f32, NodeId)> = None;
    for node in scene.nodes.iter().filter(|node| node.focus.is_some() && node.id != from && may(node)) {
        let there = scene.on_screen(node).0;
        let Some(score) = score(&here, &there, direction, &scene.weights) else { continue };
        if there.is_empty() || sideways && !strays && aside(&here, &there, direction) > 0.0 {
            continue;
        }
        // What stands beside it isn't above or under it, however much their heights differ.
        let beside = there.bottom().min(here.bottom()) - there.y.max(here.y) > here.h.min(there.h) / 2.0;
        if !sideways && beside && (group(node) == row || there.intersect(&here).is_empty()) {
            continue;
        }
        if hidden(scene, node, start.scroller) {
            continue;
        }
        // A list is gone along to its end before it is left for what stands over or under it.
        let elsewhere = !sideways && start.scroller.is_some() && node.scroller != start.scroller && {
            let list = start.scroller.and_then(|at| scene.scrollers.get(at));
            list.is_some_and(|list| list.axis == crate::Axis::Vertical)
                && !inside_of(scene, node.scroller, start.scroller)
        };
        if best.is_none_or(|(away, least, _)| (elsewhere, score) < (away, least)) {
            best = Some((elsewhere, score, node.id));
        }
    }
    best.map(|(.., id)| id)
}

/// Whether a scroller is in another, or is it.
fn inside_of(scene: &Scene, mut scroller: Option<usize>, outer: Option<usize>) -> bool {
    while let Some(at) = scroller {
        if Some(at) == outer {
            return true;
        }
        scroller = scene.scrollers.get(at).and_then(|scroller| scroller.parent);
    }
    outer.is_none()
}

/// The stop a group is entered at, coming from outside it at `best`: where it was left, when that is the way the arrow
/// goes, or the choice that is made in it, for a set of choices.
pub fn enter(
    scene: &Scene,
    from: NodeId,
    best: NodeId,
    direction: Direction,
    left: &dyn Fn(&str) -> Option<NodeId>,
) -> NodeId {
    let (Some(start), Some(found)) = (scene.node(from), scene.node(best)) else { return best };
    let Some(row) = group(found).filter(|row| group(start) != Some(*row)) else { return best };
    let here = scene.on_screen(start).0;
    let fits = |id: &NodeId| {
        scene.node(*id).is_some_and(|node| {
            group(node) == Some(row)
                && score(&here, &scene.on_screen(node).0, direction, &scene.weights).is_some()
                && !hidden(scene, node, start.scroller)
        })
    };
    if let Some(id) = left(row).filter(fits) {
        return id;
    }
    let chosen = |node: &&Node| {
        group(node) == Some(row)
            && node.access.as_ref().is_some_and(|access| {
                matches!(access.role, Role::Radio | Role::Tab)
                    && (access.selected || access.checked == Some(crate::Checked::Yes))
            })
    };
    scene.nodes.iter().find(chosen).map(|node| node.id).filter(fits).unwrap_or(best)
}

/// The stop closest to a place, whichever way it is: for when what had focus has gone.
pub fn closest(scene: &Scene, from: Rect) -> Option<NodeId> {
    let middle = |rect: &Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let (x, y) = middle(&from);
    let far = |node: &Node| {
        let (to_x, to_y) = middle(&scene.on_screen(node).0);
        (to_x - x).hypot(to_y - y)
    };
    let stops = scene.nodes.iter().filter(|node| node.focus.is_some() && !hidden(scene, node, None));
    stops.min_by(|a, b| far(a).total_cmp(&far(b))).map(|node| node.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Focus, Paint, Theme};

    fn scene() -> Scene {
        let mut scene = Scene::new("Test", (1000.0, 1000.0), &Theme::default());
        let stops = [
            ("a1", (0.0, 0.0), "a"),
            ("a2", (120.0, 0.0), "a"),
            ("b1", (0.0, 120.0), "b"),
            ("b2", (120.0, 120.0), "b"),
            ("b3", (240.0, 120.0), "b"),
        ];
        for (index, (key, (x, y), group)) in stops.into_iter().enumerate() {
            scene.push(key, Rect::new(x, y, 100.0, 100.0), None, Paint::None).focus =
                Some(Focus { order: index as u32 + 1, group: Some(group.to_owned()) });
        }
        scene
    }

    #[test]
    fn the_nearest_that_way_wins_and_a_line_is_not_left() {
        let scene = scene();
        let go = |from: &str, direction| nearest(&scene, NodeId::of(from), direction, false, |_| true);
        assert_eq!(go("a2", Direction::Down), Some(NodeId::of("b2")));
        assert_eq!(go("b3", Direction::Up), Some(NodeId::of("a2")));
        assert_eq!(go("a2", Direction::Right), None);
        let stray = nearest(&scene, NodeId::of("a2"), Direction::Right, true, |_| true);
        assert_eq!(stray, Some(NodeId::of("b3")));
        assert_eq!(go("b1", Direction::Down), None);
    }

    #[test]
    fn a_row_is_entered_where_it_was_left() {
        let scene = scene();
        let (from, best) = (NodeId::of("a1"), NodeId::of("b1"));
        let left = |row: &str| (row == "b").then(|| NodeId::of("b3"));
        assert_eq!(enter(&scene, from, best, Direction::Down, &left), NodeId::of("b3"));
        assert_eq!(enter(&scene, from, best, Direction::Down, &|_| None), best);
    }
}
