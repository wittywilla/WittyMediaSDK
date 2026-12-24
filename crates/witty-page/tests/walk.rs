//! Walks through whole pages as a remote does, laying them out again only when the shell would.

use std::collections::BTreeSet;

use witty_page::{Page, Space, parse, parse_items};
use witty_scene::{Direction, Fill, NodeId, Paint, Scene};
use witty_screens::scene::Theme;
use witty_text::Text;

const PAGES: [(&str, &str, (f32, f32)); 3] =
    [("desktop", "desktop", (1440.0, 900.0)), ("tv", "tv", (1920.0, 1080.0)), ("phone", "phone", (393.0, 852.0))];

struct Walk {
    page: Page,
    space: Space,
    scene: Scene,
    at: NodeId,
    text: Text,
    layouts: usize,
}

impl Walk {
    fn new(page: &[u8], size: (f32, f32), right_to_left: bool) -> Self {
        let space = Space { size, right_to_left, ..Space::default() };
        let mut text = Text::default();
        let mut page = Page::new(parse(page).unwrap(), space.clone(), &Theme::sample(), &mut text);
        let scene = page.scene(&space, None, &mut text);
        let at = scene.default_focus.unwrap();
        let mut walk = Self { page, space, scene, at, text, layouts: 1 };
        walk.fill();
        walk
    }

    /// Gives rows that are near what they ask for, six cards each, as a server would a moment later.
    fn fill(&mut self) {
        let wanted: Vec<String> = self.page.wanted().map(str::to_owned).collect();
        for url in &wanted {
            let name = url.rsplit('/').nth(1).unwrap();
            let row = self.page.document().root.children.iter().find(|row| row.id == name).unwrap();
            let style = row.props["cardStyle"].as_str().unwrap().to_owned();
            let cards: Vec<String> = (0..6)
                .map(|at| {
                    format!(
                        r#"{{"type": "Card", "id": "{name}:{at}", "props": {{"title": "Card {at}", "style": "{style}"}},
                            "focus": {{"group": "{name}", "order": 0}},
                            "action": {{"type": "navigate", "to": "/item/{at}"}}}}"#
                    )
                })
                .collect();
            let json = format!(r#"{{"version": 9, "section": "{name}", "items": [{}]}}"#, cards.join(","));
            self.page.fill(parse_items(json.as_bytes()).unwrap(), &mut self.text);
        }
        if !wanted.is_empty() {
            self.scene = self.page.scene(&self.space, Some(&self.scene), &mut self.text);
        }
    }

    fn go(&mut self, direction: Direction) -> bool {
        let Some(next) = self.page.next(&self.scene, self.at, direction) else { return false };
        self.at = next;
        self.page.focused(&self.scene, next);
        self.page.reveal(&mut self.scene, next);
        if self.scene.outgrown() {
            self.scene = self.page.scene(&self.space, Some(&self.scene), &mut self.text);
            self.layouts += 1;
            self.fill();
        }
        let node = self.scene.node(next).expect("what has focus is in the scene");
        let (rect, clip) = self.scene.on_screen(node);
        let seen = rect.intersect(&clip);
        assert!(seen.w > rect.w * 0.5 && seen.h > rect.h.min(clip.h) * 0.5, "focus went out of sight: {node:?}");
        true
    }
}

#[test]
fn a_remote_reaches_the_end_of_every_page_and_comes_back() {
    for (name, form, size) in PAGES {
        let mut walk = Walk::new(&witty_mock_server::page("home", form, "").unwrap(), size, false);
        let start = walk.at;
        let mut rows = 0;
        // Rows with something to stop at, and those it stopped in.
        let (mut there, mut stopped) = (BTreeSet::new(), BTreeSet::new());
        while walk.go(Direction::Down) {
            rows += 1;
            for node in walk.scene.nodes.iter().filter(|node| node.focus.is_some()) {
                there.extend(node.scroller.map(|at| walk.scene.scrollers[at].id));
            }
            stopped
                .extend(walk.scene.node(walk.at).and_then(|node| node.scroller).map(|at| walk.scene.scrollers[at].id));
            assert!(rows < 200, "{name} goes round in circles");
        }
        assert!(rows > 5, "{name} has only {rows} rows");
        there.remove(&walk.scene.scrollers[0].id);
        let missed: Vec<_> = there.difference(&stopped).collect();
        assert!(missed.is_empty(), "{name}: going down passed {} of {} rows by", missed.len(), there.len());
        assert!(walk.layouts < rows, "{name} was laid out {} times for {rows} rows", walk.layouts);
        while walk.go(Direction::Up) {}
        assert_eq!(walk.scene.scrollers[0].offset, 0.0, "{name} doesn't show its top");
        let top = walk.scene.node(walk.at).unwrap().rect.y;
        assert!(top <= walk.scene.node(start).unwrap().rect.y, "{name} didn't come back to its top");
    }
}

#[test]
fn rows_go_to_their_end_in_both_reading_directions() {
    for (right_to_left, on, back) in
        [(false, Direction::Right, Direction::Left), (true, Direction::Left, Direction::Right)]
    {
        let mut walk = Walk::new(&witty_mock_server::page("home", PAGES[1].1, "").unwrap(), PAGES[1].2, right_to_left);
        // Recommended is long enough to scroll.
        while !walk.scene.scrollers.iter().any(|row| {
            let here = walk.scene.node(walk.at).and_then(|node| node.scroller);
            row.content > row.viewport.w
                && here.is_some_and(|here| walk.scene.scrollers[here].id == row.id)
                && here != Some(0)
        }) {
            assert!(
                walk.go(Direction::Down),
                "no row scrolls, at {:?}: {:?}",
                walk.scene.node(walk.at).and_then(|node| node.scroller),
                walk.scene.scrollers.iter().map(|row| (row.content, row.viewport.w)).collect::<Vec<_>>()
            );
        }
        let mut seen = BTreeSet::from([walk.at]);
        while walk.go(on) {
            assert!(seen.insert(walk.at), "right to left: {right_to_left}: it goes round in circles");
        }
        assert!(seen.len() > 3, "right to left: {right_to_left}: only {} in the row", seen.len());
        while walk.go(back) {}
        assert_eq!(Some(walk.at), seen.iter().copied().find(|id| *id == walk.at));
    }
}

/// Every other page the made-up server answers, for each shape of window it knows.
fn served() -> Vec<(String, Vec<u8>, (f32, f32))> {
    let shapes = [("desktop", (1440.0, 900.0)), ("tv", (1920.0, 1080.0)), ("phone", (393.0, 852.0))];
    let mut pages = Vec::new();
    for (form, size) in shapes {
        for (screen, about) in [("detail", "104"), ("library", "1")] {
            let page = witty_mock_server::page(screen, form, about).expect("the server answers it");
            pages.push((format!("{screen} on {form}"), page, size));
        }
    }
    pages
}

#[test]
fn a_remote_reaches_the_end_of_every_page_the_server_makes_and_comes_back() {
    for (name, json, size) in served() {
        let mut walk = Walk::new(&json, size, false);
        let start = walk.at;
        let mut seen = BTreeSet::from([start]);
        let mut steps = 0;
        // Down as far as it goes, then along what is there, so every row and the grid are crossed.
        while walk.go(Direction::Down) {
            seen.insert(walk.at);
            steps += 1;
            assert!(steps < 200, "{name} goes round in circles");
        }
        while walk.go(Direction::Right) {
            assert!(seen.insert(walk.at), "{name}: Right goes round in circles");
        }
        while walk.go(Direction::Left) {}
        while walk.go(Direction::Up) {}
        assert_eq!(walk.scene.scrollers[0].offset, 0.0, "{name} doesn't show its top");
        assert_eq!(walk.at, start, "{name} didn't come back to where it began");
        assert!(seen.len() > 3, "{name} has only {} places to go", seen.len());
    }
}

/// "Resume" with "Start over" beside it opens on Resume: one press never throws away where a person was.
#[test]
fn a_page_opens_on_a_row_and_not_on_a_button_in_it() {
    let page = r#"{"version": 9, "page": {"id": "item", "kind": "detail", "title": "A game"},
        "root": {"type": "Page", "id": "page", "children": [{"type": "List", "id": "play", "children": [
            {"type": "ListItem", "id": "resume", "props": {"title": "Resume", "actions": [
                {"label": "Start over", "action": {"type": "navigate", "to": "/item/1?again=1"}}]},
             "focus": {"group": "play", "order": 0, "default": true},
             "action": {"type": "navigate", "to": "/item/1"}}]}]}}"#;
    for (_, _, size) in PAGES {
        let space = Space { size, ..Space::default() };
        let mut text = Text::default();
        let mut page = Page::new(parse(page.as_bytes()).unwrap(), space.clone(), &Theme::sample(), &mut text);
        let scene = page.scene(&space, None, &mut text);
        assert!(scene.node(NodeId::of("resume#Start over")).is_some(), "the button is there too");
        assert_eq!(scene.default_focus, Some(NodeId::of("resume")));
    }
}

/// The two fades under a phone's slideshow go over into each other: a step between them is a band across the picture.
#[test]
fn a_phones_slideshow_has_no_band_across_its_picture() {
    let (_, form, size) = PAGES[2];
    let walk = Walk::new(&witty_mock_server::page("home", form, "").unwrap(), size, false);
    let mut fades: Vec<_> = (walk.scene.nodes.iter())
        .filter(|node| node.rect.w >= size.0)
        .filter_map(|node| match &node.paint {
            Paint::Box { fill: Fill::Vertical(from, to), .. } => Some((node.rect, *from, *to)),
            _ => None,
        })
        .collect();
    fades.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
    let [(above, _, ends), (below, starts, _)] = fades[..] else { panic!("two fades: {fades:?}") };
    assert_eq!(ends, starts);
    assert_eq!(above.y + above.h, below.y);
}
