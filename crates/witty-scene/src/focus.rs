//! Moving focus with a remote, a game controller or arrow keys on a screen the app drew itself: by where things are
//! ([`crate::spatial`]), and in reading order where nothing is that way, so that every stop can be reached.

use crate::{Node, NodeId, Scene, spatial};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
    /// Tab and a screen reader's next: reading order, through everything.
    Next,
    Previous,
}

fn row_of(node: &Node) -> Option<&str> {
    node.focus.as_ref()?.group.as_deref()
}

/// Where focus goes from `from` on a screen the app drew itself, or `None` when it stays put. Pages of the server
/// have their own rules, in WittyScreens.
pub fn step(scene: &Scene, from: Option<NodeId>, direction: Direction) -> Option<NodeId> {
    step_with(scene, from, direction, &|_| None)
}

/// [`step`], with where focus last was in each group: `left` is asked with the group's name.
pub fn step_with(
    scene: &Scene,
    from: Option<NodeId>,
    direction: Direction,
    left: &dyn Fn(&str) -> Option<NodeId>,
) -> Option<NodeId> {
    if let Some(from) = from
        && let Some(best) = spatial::nearest(scene, from, direction, false, |_| true)
    {
        return Some(spatial::enter(scene, from, best, direction, left));
    }
    in_order(scene, from, direction)
}

/// Where focus goes by reading order alone.
fn in_order(scene: &Scene, from: Option<NodeId>, direction: Direction) -> Option<NodeId> {
    let mut stops: Vec<(u32, &Node)> =
        scene.nodes.iter().filter_map(|node| Some((node.focus.as_ref()?.order, node))).collect();
    stops.sort_by_key(|(order, _)| *order);
    let stops: Vec<&Node> = stops.into_iter().map(|(_, node)| node).collect();
    let Some(at) = from.and_then(|id| stops.iter().position(|node| node.id == id)) else {
        return scene.default_focus.or_else(|| stops.first().map(|node| node.id));
    };

    let here = row_of(stops[at]);
    let together = |node: &Node| here.is_some() && row_of(node) == here;
    let next = match direction {
        Direction::Next => stops.get(at + 1).copied(),
        Direction::Previous => at.checked_sub(1).map(|index| stops[index]),
        Direction::Right => stops.get(at + 1).copied().filter(|node| together(node)),
        Direction::Left => at.checked_sub(1).map(|index| stops[index]).filter(|node| together(node)),
        Direction::Down => stops[at..].iter().copied().find(|node| node.id != stops[at].id && !together(node)),
        Direction::Up => stops[..at].iter().rev().copied().find(|node| !together(node)),
    }?;
    if !matches!(direction, Direction::Up | Direction::Down) {
        return Some(next.id);
    }
    // Into a row from above or below, at its first member.
    let Some(row) = row_of(next) else { return Some(next.id) };
    stops.iter().find(|node| row_of(node) == Some(row)).map(|node| node.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Focus, Paint, Rect, Theme};

    fn scene() -> Scene {
        let mut scene = Scene::new("Test", (100.0, 100.0), &Theme::default());
        let stops = [("hero", None), ("a1", Some("a")), ("a2", Some("a")), ("b1", Some("b")), ("b2", Some("b"))];
        for (index, (key, group)) in stops.into_iter().enumerate() {
            scene.push(key, Rect::default(), None, Paint::None).focus =
                Some(Focus { order: index as u32 + 1, group: group.map(str::to_owned) });
        }
        scene
    }

    #[test]
    fn rows_keep_left_and_right() {
        let scene = scene();
        let id = NodeId::of;
        let go = |from: &str, direction| step(&scene, Some(id(from)), direction);

        assert_eq!(step(&scene, None, Direction::Down), Some(id("hero")));
        assert_eq!(go("hero", Direction::Right), None);
        assert_eq!(go("hero", Direction::Down), Some(id("a1")));
        assert_eq!(go("a1", Direction::Right), Some(id("a2")));
        assert_eq!(go("a2", Direction::Right), None);
        assert_eq!(go("a2", Direction::Down), Some(id("b1")));
        assert_eq!(go("b2", Direction::Up), Some(id("a1")));
        assert_eq!(go("b2", Direction::Down), None);
        assert_eq!(go("a2", Direction::Next), Some(id("b1")));
    }
}
