//! A server-driven page in the app. WittyScreens decides what goes where; this turns that into a [`Scene`], and keeps
//! where the page is scrolled, so coming back to it finds it as it was.

use std::collections::HashMap;

use self_cell::self_cell;
use witty_scene::{
    Access, Action, Align, Axis, Checked, Direction, Family, Fill, Focus, Insets, NodeId, Paint, Range, Rect, Rgba,
    Role, Scene, Scroller, TextStyle, Theme, When, spatial,
};
use witty_screens::{Document, Node, Props, PropsExt, SectionItems, Stage, scene as screens};

mod frame;
pub mod timegrid;

pub use frame::{Chrome, CornerEnd, framed, parse_menu};

/// Room kept around a node when it's scrolled to, as a part of the window: what comes next is in sight too.
const PEEK: f32 = 0.12;
/// No scene has this ID for a node, so nothing finds one that's only for looking at.
const UNNAMED: NodeId = NodeId(0);

struct Laid<'d> {
    stage: Stage<'d>,
    scene: screens::Scene<'d>,
    /// The page's dock, which doesn't scroll with it.
    dock: Option<witty_screens::DockScene<'d>>,
}

self_cell!(
    struct Sheet {
        owner: Document,
        #[covariant]
        dependent: Laid,
    }
);

/// What the page is laid out for.
#[derive(Clone, Debug, PartialEq)]
pub struct Space {
    pub size: (f32, f32),
    pub insets: Insets,
    /// How much larger a person wants text. 1 is usual.
    pub text_scale: f32,
    pub right_to_left: bool,
    /// What the person asked of their system: WittyScreens lays pages out and draws them for these.
    pub reduce_motion: bool,
    pub high_contrast: bool,
    pub bold_text: bool,
    /// Which typefaces the text is set in: a number that is another one when they change, so that it's all laid out again.
    pub letters: u64,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            size: (0.0, 0.0),
            insets: Insets::default(),
            text_scale: 1.0,
            right_to_left: false,
            reduce_motion: false,
            high_contrast: false,
            bold_text: false,
            letters: 0,
        }
    }
}

/// The button that opens a page's dock as a sheet, when the window is too small for a bar, and the press that closes it.
pub const OPTIONS: &str = "page/options";
/// The sheet itself: pressing it does nothing, so that only what's outside it closes it.
pub const OPTIONS_SHEET: &str = "page/options/sheet";

/// What a page's own command is called that shows all of an overview, or its first lines again. It isn't the server's: the
/// app does it, with [`Page::toggle_overview`].
pub const OVERVIEW: &str = "page/overview";

pub struct Page {
    sheet: Sheet,
    /// Overviews to open or close when the page is next drawn.
    toggled: Vec<String>,
    /// The dock's sheet is open.
    options: bool,
    space: Space,
    theme: screens::Theme,
    view: screens::View,
    /// The page goes back to its top when it is next drawn.
    rise: bool,
}

/// Measures with the app's letters, in WittyScreens' words.
struct Measure<'a>(&'a mut dyn witty_scene::TextMeasure);

impl screens::TextMeasure for Measure<'_> {
    fn measure(&mut self, text: &str, style: &screens::TextStyle, width: f32, lines: u32) -> screens::TextSize {
        let style = text_style(style, screens::Colour::default(), lines, Align::Start);
        let size = self.0.measure(text, &style, width);
        screens::TextSize { width: size.width, lines: size.lines }
    }
}

/// Reads a page. The words of an error are for a log.
pub fn parse(json: &[u8]) -> Result<Document, String> {
    let version = serde_json::from_slice::<serde_json::Value>(json).map_err(|error| error.to_string())?;
    if version["version"] != witty_screens::VERSION {
        return Err(format!("the page is version {}, not {}", version["version"], witty_screens::VERSION));
    }
    serde_json::from_value(version).map_err(|error| error.to_string())
}

/// Reads some of a section's items, as [`Page::wanted`] asks for.
pub fn parse_items(json: &[u8]) -> Result<SectionItems, String> {
    serde_json::from_slice(json).map_err(|error| error.to_string())
}

/// Puts a section's next items in a document.
fn add(document: &mut Document, mut items: SectionItems) {
    let sections = &mut document.root.children;
    let Some(at) = sections.iter().position(|section| section.id == items.section) else { return };
    let section = &mut sections[at];
    if items.replace {
        section.children.clear();
    }
    if items.state == "empty" && section.children.is_empty() {
        sections.remove(at);
        return;
    }
    section.state.clear();
    section.props.remove("more");
    section.props.append(&mut items.props);
    if !items.next.is_empty() {
        section.props.insert("more".into(), serde_json::json!({ "url": items.next }));
    }
    section.children.append(&mut items.items);
    let mut order = 0;
    number(&mut document.root, &mut order);
}

/// Numbers what takes focus in the order it's read, which is where Tab goes. Items that came later have no number yet.
fn number(node: &mut Node, order: &mut u32) {
    if let Some(focus) = &mut node.focus {
        *order += 1;
        focus.order = *order;
    }
    for child in &mut node.children {
        number(child, order);
    }
}

impl Page {
    /// Where the items are that the page needs soon, for what was last drawn.
    pub fn wanted(&self) -> impl Iterator<Item = &str> {
        self.sheet.borrow_dependent().scene.wanted.iter().map(|wanted| wanted.url)
    }

    /// Takes items that came.
    pub fn fill(&mut self, items: SectionItems, text: &mut dyn witty_scene::TextMeasure) {
        let mut document = self.document().clone();
        add(&mut document, items);
        self.replace(document, text);
    }

    pub fn new(
        document: Document,
        space: Space,
        theme: &screens::Theme,
        text: &mut dyn witty_scene::TextMeasure,
    ) -> Self {
        let sheet = Sheet::new(document, |document| lay_out(document, &space, theme, text));
        let view = screens::View::default();
        Self { sheet, toggled: Vec::new(), options: false, space, theme: theme.clone(), view, rise: false }
    }

    /// Draws in other colours from now on, if they're not the ones it has. For a theme that changed, such as when
    /// contrast is asked for.
    pub fn set_theme(&mut self, theme: &screens::Theme, text: &mut dyn witty_scene::TextMeasure) {
        if self.theme != *theme {
            self.theme = theme.clone();
            let document = self.document().clone();
            self.replace(document, text);
        }
    }

    /// Opens or closes the sheet of the page's dock, which a window too small for a bar has behind an Options button.
    pub fn set_options(&mut self, open: bool) {
        self.options = open;
    }

    /// How high the dock is when it is a bar at the foot, as the scene last made has it. 0: it has none there, or it is
    /// a button that opens a sheet.
    pub fn dock_height(&self) -> f32 {
        self.sheet
            .borrow_dependent()
            .dock
            .as_ref()
            .filter(|dock| !dock.sheet && !dock.side)
            .map_or(0.0, |dock| dock.scene.height)
    }

    /// How wide and high the dock is when the look puts it at the side, as a column at the end edge: where it goes is
    /// the frame's to say ([`Chrome::dock_at`]), and [`Page::place_side_dock`] puts it there.
    pub fn side_dock(&self) -> Option<(f32, f32)> {
        let dock = self.sheet.borrow_dependent().dock.as_ref().filter(|dock| dock.side && !dock.sheet)?;
        Some((dock.width, dock.scene.height))
    }

    /// Adds the dock that is a column at the side to a scene of the page, in the place the frame gave it.
    pub fn place_side_dock(&self, scene: &mut Scene, at: Rect) {
        let Some(dock) = self.sheet.borrow_dependent().dock.as_ref().filter(|dock| dock.side && !dock.sheet) else {
            return;
        };
        let base = scene.scrollers.len();
        let how = How {
            rtl: self.space.right_to_left,
            document: Some(self.document()),
            prefix: "dock/",
            none: None,
            base,
            frame: false,
            top: at.y,
            left: at.x,
            sections: None,
        };
        append(scene, &dock.scene, &how);
    }

    /// Whether the dock's sheet is open, which Back closes.
    pub fn options_open(&self) -> bool {
        self.options && self.sheet.borrow_dependent().dock.as_ref().is_some_and(|dock| dock.sheet)
    }

    pub fn document(&self) -> &Document {
        self.sheet.borrow_owner()
    }

    /// Shows all of the overview of this node, or its first lines again, from when the page is next drawn.
    pub fn toggle_overview(&mut self, node: &str) {
        self.toggled.push(node.to_owned());
    }

    /// Puts a newer version of the page in its place, scrolled as it was, with what someone opened still open.
    pub fn replace(&mut self, mut document: Document, text: &mut dyn witty_scene::TextMeasure) {
        document.keep_overviews(self.document());
        self.lay_again(document, text);
    }

    fn lay_again(&mut self, document: Document, text: &mut dyn witty_scene::TextMeasure) {
        self.sheet = Sheet::new(document, |document| lay_out(document, &self.space, &self.theme, text));
    }

    /// The page as it is now. `before` is the scene on the screen, which knows how far people have scrolled.
    pub fn scene(&mut self, space: &Space, before: Option<&Scene>, text: &mut dyn witty_scene::TextMeasure) -> Scene {
        if self.space != *space {
            self.space = space.clone();
            let document = self.document().clone();
            self.replace(document, text);
        }
        if !self.toggled.is_empty() {
            let mut document = self.document().clone();
            for node in std::mem::take(&mut self.toggled) {
                document.toggle_overview(&node);
            }
            self.lay_again(document, text);
        }
        let id = self.id();
        if let Some(before) = before.filter(|before| before.id == id) {
            self.view = self.view_of(before);
        }
        if std::mem::take(&mut self.rise) {
            self.view.page = 0.0;
        }
        let view = &mut self.view;
        self.sheet.with_dependent_mut(|_, laid| {
            view.page = view.page.clamp(0.0, (laid.stage.height - space.size.1).max(0.0));
            laid.scene = laid.stage.scene(view, &mut Measure(text));
            laid.dock = laid.stage.dock(view, &mut Measure(text));
        });
        self.convert(id)
    }

    /// Scrolls the page to its top, from when it is next drawn.
    pub fn to_top(&mut self) {
        self.rise = true;
    }

    /// The node of the page that a stop of its scene is of, or is a part of.
    pub fn node_at(&self, id: NodeId) -> Option<&Node> {
        fn find<'n>(node: &'n Node, id: &str) -> Option<&'n Node> {
            if node.id == id { Some(node) } else { node.children.iter().find_map(|child| find(child, id)) }
        }
        let laid = &self.sheet.borrow_dependent().scene;
        let stop = laid.stops.iter().find(|stop| part_id("", stop.node, stop.part) == id)?;
        find(&self.document().root, stop.node)
    }

    /// The section of the page a node is in, by its ID, for a command that says where it was pressed.
    pub fn section_of(&self, node: &str) -> String {
        sections_of(self.document()).remove(node).unwrap_or_default()
    }

    /// Where focus goes along a line that has nothing more that way: to what is on another line, from a stop that is in
    /// no row.
    pub fn stray(&self, scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
        let alone = scene.node(from)?.focus.as_ref()?.group.is_none();
        let sideways = matches!(direction, Direction::Left | Direction::Right);
        (alone && sideways).then(|| self.by_place(scene, from, direction, true)).flatten()
    }

    /// Where focus goes on the page by where things are, back into a row where it was left.
    fn by_place(&self, scene: &Scene, from: NodeId, direction: Direction, strays: bool) -> Option<NodeId> {
        let stops: std::collections::HashSet<NodeId> =
            self.sheet.borrow_dependent().scene.stops.iter().map(|stop| part_id("", stop.node, stop.part)).collect();
        if !stops.contains(&from) {
            return None;
        }
        let best = spatial::nearest(scene, from, direction, strays, |node| stops.contains(&node.id))?;
        let left = |row: &str| self.view.remembered.get(row).map(|node| part_id("", node, ""));
        Some(spatial::enter(scene, from, best, direction, &left))
    }

    /// Remembers how far a scene of this page is scrolled, as the page is about to go out of sight. Another page's
    /// scene says nothing about this one.
    pub fn leave(&mut self, scene: &Scene) {
        if scene.id == self.id() {
            self.view = self.view_of(scene);
        }
    }

    /// Notes that focus is on a node, so coming into its row again goes back to it.
    pub fn focused(&mut self, scene: &Scene, id: NodeId) {
        let mut view = self.view_of(scene);
        let laid = &self.sheet.borrow_dependent().scene;
        if let Some(stop) = laid.stops.iter().position(|stop| part_id("", stop.node, stop.part) == id) {
            view.focused(laid, stop);
        }
        self.view = view;
    }

    /// Scrolls a scene of this page so a node is in sight. Rows go as far as they need; the page goes where the page's
    /// rules say, by what is on the first line of stops and a tenth of the window.
    pub fn reveal(&self, scene: &mut Scene, id: NodeId) {
        scene.reveal(id);
        let laid = &self.sheet.borrow_dependent().scene;
        let Some(stop) = laid.stops.iter().position(|stop| part_id("", stop.node, stop.part) == id) else { return };
        let (view, window) = (self.view_of(scene), window(&self.space));
        let offset = laid.reveal(stop, &view, &window);
        if let Some(page) = scene.scrollers.first_mut() {
            page.offset = offset;
        }
    }

    /// Where focus goes from a node, by the rules every app and the editor share.
    pub fn next(&self, scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
        let towards = match direction {
            Direction::Up => screens::Towards::Up,
            Direction::Down => screens::Towards::Down,
            Direction::Left => screens::Towards::Left,
            Direction::Right => screens::Towards::Right,
            Direction::Next | Direction::Previous => return None,
        };
        let dock = self.sheet.borrow_dependent().dock.as_ref().filter(|dock| !dock.sheet);
        if let Some(dock) = dock {
            let id = |stop: &screens::Stop| part_id("dock/", stop.node, stop.part);
            // In the dock: along it, or out of it, into the page.
            if let Some(at) = dock.scene.stops.iter().position(|stop| id(stop) == from) {
                let within =
                    dock.scene.next(at, towards, &screens::View::default()).map(|next| id(&dock.scene.stops[next]));
                return within.or_else(|| {
                    let out = if dock.side { self.end(Direction::Left) } else { Direction::Up };
                    let here = scene.node(from).map(|node| scene.on_screen(node).0)?;
                    (direction == out).then(|| self.towards(scene, here, direction)).flatten()
                });
            }
        }
        let laid = &self.sheet.borrow_dependent().scene;
        let page = self.by_place(scene, from, direction, false).or_else(|| {
            laid.stops
            .iter()
            .position(|stop| part_id("", stop.node, stop.part) == from)
            .and_then(|from| laid.next(from, towards, &self.view_of(scene)))
            .map(|next| part_id("", laid.stops[next].node, laid.stops[next].part))
        });
        // Past the page's last stop that way: into the dock, at the foot or at the side.
        page.or_else(|| {
            let dock = dock?;
            let into = if dock.side { self.end(Direction::Right) } else { Direction::Down };
            let here = scene.node(from).map(|node| scene.on_screen(node).0)?;
            (direction == into)
                .then(|| {
                    nearest(scene, here, dock.scene.stops.iter().map(|stop| part_id("dock/", stop.node, stop.part)))
                })
                .flatten()
        })
    }

    /// The way towards the end edge, as the language is read: right, or left from the right.
    fn end(&self, towards_end_when_ltr: Direction) -> Direction {
        match (self.space.right_to_left, towards_end_when_ltr) {
            (true, Direction::Right) => Direction::Left,
            (true, Direction::Left) => Direction::Right,
            (_, direction) => direction,
        }
    }

    /// Where focus goes coming into the page from a place outside it, `from` on the screen: the stop nearest that way.
    pub fn towards(&self, scene: &Scene, from: Rect, direction: Direction) -> Option<NodeId> {
        let towards = match direction {
            Direction::Up => screens::Towards::Up,
            Direction::Down => screens::Towards::Down,
            Direction::Left => screens::Towards::Left,
            Direction::Right => screens::Towards::Right,
            Direction::Next | Direction::Previous => return None,
        };
        let laid = &self.sheet.borrow_dependent().scene;
        let from = screens::Rect { x: from.x, y: from.y, w: from.w, h: from.h };
        let stop = &laid.stops[laid.towards(from, towards, &self.view_of(scene))?];
        Some(part_id("", stop.node, stop.part))
    }

    fn id(&self) -> NodeId {
        let page = &self.document().page;
        NodeId::of(&format!("page/{}/{}", page.id, page.route))
    }

    /// How far everything in a scene of this page is scrolled. Rows that are out of sight keep what they had.
    fn view_of(&self, scene: &Scene) -> screens::View {
        let mut view = self.view.clone();
        view.page = scene.scrollers.first().map_or(0.0, |page| page.offset);
        for row in &self.sheet.borrow_dependent().scene.scrollers {
            let id = NodeId::of(row.node);
            if let Some(now) = scene.scrollers.iter().find(|scroller| scroller.id == id) {
                view.rows.insert(row.node.to_owned(), now.offset);
            }
        }
        view
    }

    /// The dock: a bar fixed at the foot, or on a small window a button that opens it as a sheet over the page.
    fn add_dock(&self, scene: &mut Scene, dock: &witty_screens::DockScene<'_>) {
        let (width, height) = self.space.size;
        let rtl = self.space.right_to_left;
        let shown = Rect::new(0.0, 0.0, width, height);
        let role = |name: &str| rgba(self.theme.role("Dock", name));
        let put = |scene: &mut Scene| {
            let how = How {
                rtl,
                document: Some(self.document()),
                prefix: "dock/",
                none: None,
                base: scene.scrollers.len(),
                frame: false,
                top: height - dock.scene.height,
                left: 0.0,
                sections: None,
            };
            append(scene, &dock.scene, &how);
        };
        if !dock.sheet {
            return put(scene);
        }
        if self.options {
            let scrim = scene.push(
                "page/options/scrim",
                shown,
                None,
                Paint::Box { fill: Fill::Solid(Rgba([0, 0, 0, 140])), radius: 0.0, border: None },
            );
            scrim.action = Some(Action::App(OPTIONS));
            let sheet = Rect::new(0.0, height - dock.scene.height, width, dock.scene.height);
            let backing = scene.push("page/options/sheet", sheet, None, Paint::None);
            backing.action = Some(Action::App(OPTIONS_SHEET));
            put(scene);
            let first = scene.nodes.iter().find(|node| node.focus.is_some() && node.rect.y >= sheet.y);
            scene.default_focus = first.map(|node| node.id).or(scene.default_focus);
            return;
        }
        let title = self
            .document()
            .root
            .children
            .iter()
            .find(|node| node.component == "Dock")
            .map_or("Options", |dock| dock.props.text_or("title", "Options"));
        let size = 16.0 * self.space.text_scale;
        let button = Rect::new(0.0, 0.0, title.chars().count() as f32 * size * 0.6 + size * 2.5, size * 2.75);
        let gap = size;
        let x = if rtl { gap } else { width - button.w - gap };
        let button = Rect { x, y: height - self.space.insets.bottom - button.h - gap, ..button };
        let node = scene.push(
            "page/options",
            button,
            None,
            Paint::Box {
                fill: Fill::Solid(role("background")),
                radius: button.h / 2.0,
                border: Some((1.0, role("border"))),
            },
        );
        node.access = Some(Access::new(Role::Button, title));
        node.focus = Some(Focus { order: u32::MAX, group: Some("options".into()) });
        node.action = Some(Action::App(OPTIONS));
        let at = Rect::new(button.x, button.y + (button.h - size * 1.25) / 2.0, button.w, size * 1.25);
        let label = TextStyle {
            size,
            line: 0.0,
            weight: 600,
            italic: false,
            family: Family::Body,
            color: role("text"),
            align: Align::Center,
            max_lines: 1,
        };
        let text = scene.push("", at, None, Paint::Text { text: title.to_owned(), style: label });
        text.id = UNNAMED;
    }

    fn convert(&self, id: NodeId) -> Scene {
        let laid = self.sheet.borrow_dependent();
        let (stage, from) = (&laid.stage, &laid.scene);
        let document = self.document();
        let mut scene = Scene::new(document.page.title.as_str(), self.space.size, &app_theme(&self.theme));
        (scene.id, scene.ring) = (id, None);
        let (width, height) = self.space.size;
        let window = Rect::new(0.0, 0.0, width, height);
        scene.scrollers.push(Scroller {
            id: NodeId::of("page"),
            parent: None,
            viewport: window,
            axis: Axis::Vertical,
            content: stage.height,
            offset: self.view.page,
            margin: height * PEEK,
            reversed: false,
            covers: from.covers.into(),
        });
        for row in &from.scrollers {
            let viewport = rect(row.rect);
            scene.scrollers.push(Scroller {
                id: NodeId::of(row.node),
                parent: Some(0),
                viewport,
                axis: Axis::Horizontal,
                content: row.content,
                offset: self.view.rows.get(row.node).copied().unwrap_or(0.0),
                margin: viewport.w * PEEK,
                reversed: row.from_right,
                covers: row.covers.into(),
            });
        }
        let how = How {
            rtl: self.space.right_to_left,
            document: Some(document),
            prefix: "",
            none: Some(0),
            base: 1,
            frame: false,
            top: 0.0,
            left: 0.0,
            sections: Some(&sections_of(self.document())),
        };
        append(&mut scene, from, &how);
        let start = from.stops.iter().find(|stop| stop.focus.is_some_and(|focus| focus.default));
        scene.default_focus = start.or(from.stops.first()).map(|stop| part_id("", stop.node, stop.part));
        // A column at the side is put where the frame says, once the frame is known.
        if let Some(dock) = laid.dock.as_ref().filter(|dock| !dock.side) {
            self.add_dock(&mut scene, dock);
        }
        scene
    }
}

/// How a scene of WittyScreens' is put into one of ours.
struct How<'d> {
    rtl: bool,
    /// The page the scene is of, which says what its entries are for when their roles can't: whether a switch is on.
    document: Option<&'d Document>,
    /// The section each node of the page is in, by the node's ID, for the commands that say where they were pressed.
    sections: Option<&'d HashMap<String, String>>,
    /// What the IDs of what it holds start with, so a page's and the frame's can't be mistaken for each other.
    prefix: &'static str,
    /// Where what is in no scroller of its own goes: the page scrolls, the frame doesn't.
    none: Option<usize>,
    /// Where its scrollers start among ours.
    base: usize,
    /// What it holds is the frame's: its stops are asked of the frame.
    frame: bool,
    /// How far down the window what is in no scroller starts.
    top: f32,
    /// How far from the window's left it starts.
    left: f32,
}

/// Adds what a scene of WittyScreens' paints, and what can be reached and read in it, to a scene.
fn append(scene: &mut Scene, from: &screens::Scene, how: &How<'_>) {
    // Places in a row are from the page's corner; a scene's are from the row's.
    let place = |at: screens::Rect, row: Option<usize>| {
        let origin = row.map_or((0.0, 0.0), |row| (from.scrollers[row].rect.x, from.scrollers[row].rect.y));
        (rect(at).translated(-origin.0 + how.left, -origin.1 + how.top), row.map(|row| row + how.base).or(how.none))
    };
    let id = |node: &str, part: &str| part_id(how.prefix, node, part);
    for piece in &from.pieces {
        let Some(paint) = paint(&piece.paint, how.rtl) else { continue };
        let (rect, scroller) = place(piece.rect, piece.scroller);
        let node = scene.push("", rect, scroller, paint);
        let of = id(piece.node, piece.part);
        node.id = UNNAMED;
        node.when = match piece.when {
            screens::When::Always => When::Always,
            screens::When::Focused => When::Focused(of),
            screens::When::Hovered => When::Hovered(of),
            screens::When::Pressed => When::Pressed(of),
        };
    }

    let act = |at: usize, stop: &screens::Stop| match how.frame {
        true => Some(Action::Frame(at)),
        false => stop.action.as_deref().and_then(|from| {
            let section = how.sections.and_then(|sections| sections.get(stop.node)).map_or("", String::as_str);
            action(from, section)
        }),
    };
    let mut stops: HashMap<NodeId, (usize, &screens::Stop)> =
        from.stops.iter().enumerate().map(|(at, stop)| (id(stop.node, stop.part), (at, stop))).collect();
    let nodes = Nodes::new(how.document);
    for entry in &from.access {
        let this = id(entry.node, entry.part);
        let (rect, scroller) = place(entry.rect, entry.scroller);
        let node = scene.push("", rect, scroller, Paint::None);
        node.id = this;
        node.access =
            access(entry, nodes.get(entry.node), |parent| id(from.access[parent].node, from.access[parent].part));
        if let Some((at, stop)) = stops.remove(&this) {
            (node.focus, node.action) = (focus(stop, how.frame), act(at, stop));
        }
    }
    // Every stop should have words. One that doesn't can still be reached, and says so in the log.
    for (at, stop) in from.stops.iter().enumerate().filter(|(_, stop)| stops.contains_key(&id(stop.node, stop.part))) {
        log::debug!("{} {} has no words for a screen reader", stop.node, stop.part);
        let (rect, scroller) = place(stop.rect, stop.scroller);
        let node = scene.push("", rect, scroller, Paint::None);
        node.id = id(stop.node, stop.part);
        (node.focus, node.action) = (focus(stop, how.frame), act(at, stop));
    }
}

/// The slot of a view the page puts in its place (a `NativeView`): the app puts the view there.
fn native_slot(name: &str, library: &str) -> String {
    format!("{}{name}?library={library}", witty_scene::NATIVE)
}

/// The view and library a slot of [`native_slot`] names. `None` for any other slot.
pub fn native_view(slot: &str) -> Option<(&str, &str)> {
    let rest = slot.strip_prefix(witty_scene::NATIVE)?;
    let (name, library) = rest.split_once("?library=")?;
    Some((name, library))
}

fn paint(paint: &screens::Paint, rtl: bool) -> Option<Paint> {
    Some(match paint {
        screens::Paint::Box { fill, line, thick, corner } => Paint::Box {
            fill: Fill::Solid(rgba(*fill)),
            radius: *corner,
            border: (*thick > 0.0).then(|| (*thick, rgba(*line))),
        },
        screens::Paint::Fade { from, to, down, corner } => {
            let (from, to) = (rgba(*from), rgba(*to));
            let fill = match (down, rtl) {
                (true, _) => Fill::Vertical(from, to),
                (false, false) => Fill::Horizontal(from, to),
                (false, true) => Fill::Horizontal(to, from),
            };
            Paint::Box { fill, radius: *corner, border: None }
        }
        screens::Paint::Text { text, style, colour, lines, align } => {
            let align = match (align, rtl) {
                (screens::Align::Centre, _) => Align::Center,
                (screens::Align::Start, false) | (screens::Align::End, true) => Align::Left,
                (screens::Align::Start, true) | (screens::Align::End, false) => Align::Right,
            };
            Paint::Text { text: text.clone().into_owned(), style: text_style(style, *colour, *lines, align) }
        }
        screens::Paint::Picture { url, fill, corner, before } => {
            Paint::Image { url: (*url).to_owned(), fill: *fill, radius: *corner, placeholder: rgba(*before) }
        }
        screens::Paint::Icon { name, colour } => Paint::Icon { name: (*name).to_owned(), color: rgba(*colour) },
        screens::Paint::Code { value, route: false } => Paint::Code { text: (*value).to_owned() },
        screens::Paint::View { name, library } => Paint::View { slot: native_slot(name, library) },
        // A route needs the server's address, which a page doesn't know yet.
        screens::Paint::Code { .. } => return None,
    })
}

pub(crate) fn window(space: &Space) -> screens::Window {
    let Insets { top, right, bottom, left } = space.insets;
    screens::Window {
        width: space.size.0,
        height: space.size.1,
        insets: [top, right, bottom, left],
        text_scale: space.text_scale,
        right_to_left: space.right_to_left,
        reduce_motion: space.reduce_motion,
        high_contrast: space.high_contrast,
        bold_text: space.bold_text,
    }
}

fn lay_out<'d>(
    document: &'d Document,
    space: &Space,
    theme: &screens::Theme,
    text: &mut dyn witty_scene::TextMeasure,
) -> Laid<'d> {
    let window = window(space);
    Laid {
        stage: Stage::new(document, &window, theme, &mut Measure(text)),
        scene: screens::Scene::default(),
        dock: None,
    }
}

/// The app's own screens in the colours of the server's pages.
pub fn app_theme(theme: &screens::Theme) -> Theme {
    let color = |token: &str| rgba(theme.colour(token));
    Theme {
        background: color("bg"),
        card: color("bg3"),
        border: color("border"),
        text: color("fg"),
        text_secondary: color("fg2"),
        accent: color("accent"),
        on_accent: color("accentFg"),
        danger: color("danger"),
        focus: color("focus"),
    }
}

fn part_id(prefix: &str, node: &str, part: &str) -> NodeId {
    match part.is_empty() {
        true => NodeId::of(&format!("{prefix}{node}")),
        false => NodeId::of(&format!("{prefix}{node}#{part}")),
    }
}

/// Of some nodes, the one whose middle is nearest a place on the screen.
fn nearest(scene: &Scene, from: Rect, among: impl Iterator<Item = NodeId>) -> Option<NodeId> {
    let middle = |rect: Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let (x, y) = middle(from);
    among
        .filter_map(|id| {
            let at = middle(scene.on_screen(scene.node(id)?).0);
            Some((id, (at.0 - x).powi(2) + (at.1 - y).powi(2)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

fn rect(from: screens::Rect) -> Rect {
    Rect::new(from.x, from.y, from.w, from.h)
}

fn rgba(from: screens::Colour) -> Rgba {
    Rgba(from.parts())
}

fn text_style(style: &screens::TextStyle, colour: screens::Colour, lines: u32, align: Align) -> TextStyle {
    TextStyle {
        size: style.size,
        line: style.line,
        weight: style.weight,
        italic: false,
        family: match style.family {
            screens::Family::Body => Family::Body,
            screens::Family::Display => Family::Display,
            screens::Family::Narrow => Family::Narrow,
            screens::Family::Mono => Family::Mono,
            screens::Family::Serif => Family::Serif,
        },
        color: rgba(colour),
        align,
        max_lines: lines as usize,
    }
}

fn focus(stop: &screens::Stop, frame: bool) -> Option<Focus> {
    // A stop with several parts gives them all its own place, so they keep the order they come in. The frame's come
    // first, as the menu does on a web page.
    let order = if frame { 0 } else { stop.focus.map_or(u32::MAX, |focus| focus.order) };
    let group = stop.focus.map(|focus| focus.group.clone()).filter(|group| !group.is_empty());
    Some(Focus { order, group })
}

/// The nodes of a page by their IDs, made when the first is asked for: most pages have nothing to ask.
struct Nodes<'d> {
    document: Option<&'d Document>,
    found: std::cell::OnceCell<HashMap<&'d str, &'d Node>>,
}

impl<'d> Nodes<'d> {
    fn new(document: Option<&'d Document>) -> Self {
        Self { document, found: std::cell::OnceCell::new() }
    }

    fn get(&self, id: &str) -> Option<&'d Node> {
        let document = self.document?;
        self.found
            .get_or_init(|| {
                let mut all = HashMap::new();
                let mut todo = vec![&document.root];
                while let Some(node) = todo.pop() {
                    all.insert(node.id.as_str(), node);
                    todo.extend(&node.children);
                }
                all
            })
            .get(id)
            .copied()
    }
}

/// What a role of WittyScreens' is to a screen reader, or `None` for what is only drawn: a divider. The roles are
/// WAI-ARIA's, and a heading comes with its level after it: "heading 2".
///
/// What WittyScreens says is a group is one: a slide, a banner that does nothing, a view of a module. Everything else
/// has a role of its own, so that a screen reader says what it is.
pub fn role_of(name: &str) -> Option<Role> {
    Some(match name {
        "main" => Role::Main,
        "heading" => Role::Heading,
        "button" => Role::Button,
        "link" => Role::Link,
        "img" | "image" => Role::Image,
        // A grid of cards is a list of them: a screen reader's grid is a table, with cells to move between.
        "list" | "grid" => Role::List,
        "listitem" => Role::ListItem,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        "toolbar" => Role::Toolbar,
        "progressbar" | "meter" => Role::Progress,
        "textbox" => Role::TextField,
        "searchbox" => Role::SearchField,
        "slider" => Role::Slider,
        "alert" => Role::Alert,
        "status" => Role::Status,
        "navigation" => Role::Navigation,
        "timer" => Role::Timer,
        "checkbox" => Role::Checkbox,
        "switch" => Role::Switch,
        "radio" => Role::Radio,
        "radiogroup" => Role::RadioGroup,
        "combobox" => Role::ComboBox,
        "region" => Role::Region,
        "form" => Role::Form,
        "row" => Role::Row,
        "gridcell" => Role::Cell,
        "text" | "paragraph" => Role::Text,
        "group" => Role::Group,
        "none" | "separator" => return None,
        other => {
            log::warn!("Nothing says what {other} is to a screen reader");
            Role::Group
        }
    })
}

fn access(entry: &screens::Access, node: Option<&Node>, id: impl Fn(usize) -> NodeId) -> Option<Access> {
    let (name, level) = entry.role.split_once(' ').unwrap_or((&entry.role, ""));
    let mut access = Access::new(role_of(name)?, entry.label.as_str());
    access.level = level.parse().unwrap_or(0);
    access.parent = entry.parent.map(id);
    access.place = entry.place.map(|[at, all]| (at, all));
    match (access.role, entry.progress) {
        (Role::Progress, Some(percent)) => access.range = Some(Range::percent(percent as f64)),
        (_, Some(percent)) => access.value = Some(format!("{percent}%")),
        _ => {}
    }
    (access.selected, access.expanded) = (entry.selected, entry.expanded);
    access.checked = entry.checked.map(Checked::from);
    if let Some(node) = node {
        refine(&mut access, entry, node);
    }
    Some(access)
}

/// What the page's node says that its entry doesn't: whether a switch is on, which tab is shown, what a menu holds.
fn refine(access: &mut Access, entry: &screens::Access, node: &Node) {
    let p = &node.props;
    match (node.component.as_str(), entry.part) {
        ("Tab", "") => {
            // The label says it for those who read it: a tab that is shown is a state, not a name.
            access.label = p.text("label").to_owned();
            access.selected = p.flag("selected", false);
        }
        // A row of a form: its control is part of it, and is what it is to use.
        ("ListItem", "") => {
            let Some(control) = p.object("control") else { return };
            access.disabled = control.flag("disabled", false);
            if control.text("type") == "switch" {
                access.role = Role::Switch;
                access.checked = Some(control.flag("value", false).into());
            } else {
                access.role = Role::ComboBox;
                access.value = Some(chosen(control).unwrap_or_default().to_owned());
                access.expanded = Some(false);
            }
        }
        // The seasons of a show are buttons, of which the one that is shown is chosen.
        ("SeasonList", url) if !url.is_empty() => {
            access.selected =
                objects(p, "seasons").any(|season| season.text("url") == url && season.flag("selected", false));
        }
        // What is filtered by, and how it is sorted, are lists to choose from.
        ("FilterBar", part) if !part.is_empty() => {
            let menu = if part == "sort" {
                p.object("sort")
            } else {
                objects(p, "fields").find(|field| field.text("id") == part)
            };
            if let Some(menu) = menu {
                access.role = Role::ComboBox;
                access.label = if part == "sort" { "Sort".to_owned() } else { menu.text("label").to_owned() };
                access.value = Some(chosen(menu).unwrap_or("Any").to_owned());
                access.expanded = Some(false);
            }
        }
        _ => {}
    }
}

/// The words of the option a control has chosen.
fn chosen(control: &Props) -> Option<&str> {
    let value = control.text("value");
    objects(control, "options").find(|option| option.text("value") == value).map(|option| option.text("label"))
}

fn objects<'a>(props: &'a Props, key: &str) -> impl Iterator<Item = &'a Props> {
    props.array(key).iter().filter_map(|value| value.as_object())
}

/// The section of the page each node is in, by the node's ID: the page's top-level nodes are its sections.
fn sections_of(document: &Document) -> HashMap<String, String> {
    fn walk(node: &Node, section: &str, into: &mut HashMap<String, String>) {
        into.insert(node.id.clone(), section.to_owned());
        for child in &node.children {
            walk(child, section, into);
        }
    }
    let mut into = HashMap::new();
    for section in &document.root.children {
        walk(section, &section.id, &mut into);
    }
    into
}

/// The op of a list that is played in another order, which the app does itself.
pub const SHUFFLED: &str = "app:shuffled";

/// What an action of WittyScreens' does in this app. `section` is where on the page it was pressed.
pub fn action(from: &witty_screens::Action, section: &str) -> Option<Action> {
    Some(match from.kind.as_str() {
        "navigate" => Action::Navigate(from.to.clone()),
        // The list is to be played in another order: it goes to the app as it is, and nothing of it is the server's.
        "play" if from.params.flag("shuffle", false) && !from.params.array("queue").is_empty() => Action::Command {
            op: SHUFFLED.to_owned(),
            item: from.item.clone(),
            section: section.to_owned(),
            params: serde_json::to_string(from.params.array("queue")).ok()?,
            confirm: String::new(),
        },
        "play" => Action::Play {
            item: from.item.clone(),
            resume: from.params.flag("resume", false),
            queue: from.params.array("queue").iter().filter_map(|id| id.as_str().map(str::to_owned)).collect(),
            start: usize::try_from(from.params.int("start", -1)).ok(),
        },
        "back" => Action::Back,
        "overview" => Action::Command {
            op: OVERVIEW.to_owned(),
            item: from.to.clone(),
            section: String::new(),
            params: String::new(),
            confirm: String::new(),
        },
        "command" => Action::Command {
            op: from.op.clone(),
            item: from.item.clone(),
            section: section.to_owned(),
            params: if from.params.is_empty() { String::new() } else { serde_json::to_string(&from.params).ok()? },
            confirm: from.confirm.clone(),
        },
        // A button of a title's page that is about the title (Download) says which, so the app can open its own screen for it.
        "native" => {
            let item = if from.item.is_empty() { from.params.text("item") } else { from.item.as_str() };
            Action::Navigate(if item.is_empty() {
                format!("native:{}", from.to)
            } else {
                format!("native:{}/{item}", from.to)
            })
        }
        "external" => Action::Navigate(from.url.clone()),
        other => {
            log::warn!("Nothing does {other}");
            return None;
        }
    })
}

/// For what needs a page with nothing scrolled, such as a picture of it.
pub fn still(
    document: Document,
    space: Space,
    theme: &screens::Theme,
    text: &mut dyn witty_scene::TextMeasure,
) -> Scene {
    Page::new(document, space.clone(), theme, text).scene(&space, None, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_native_view_is_a_slot_the_app_can_read_back() {
        let slot = native_slot("timeline", "photos-1");
        assert!(slot.starts_with(witty_scene::NATIVE));
        assert_eq!(native_view(&slot), Some(("timeline", "photos-1")));
        assert_eq!(native_view("visualizer"), None);
        assert_eq!(native_view("native:no-library"), None);
        let painted = paint(&screens::Paint::View { name: "timeline", library: "photos-1" }, false);
        assert!(matches!(painted, Some(Paint::View { slot: ref at }) if *at == slot));
    }

    #[test]
    fn a_command_keeps_where_it_was_pressed_what_it_declared_and_what_it_asks_first() {
        let document: Document = serde_json::from_value(serde_json::json!({
            "version": 9,
            "page": {"id": "home", "kind": "home", "title": "Home"},
            "root": {"type": "Page", "id": "page", "children": [
                {"type": "Row", "id": "featured", "children": [{"type": "Button", "id": "b1"}]},
                {"type": "Row", "id": "later", "children": [{"type": "Button", "id": "b2"}]}
            ]}
        }))
        .unwrap();
        let sections = sections_of(&document);
        assert_eq!((sections["b1"].as_str(), sections["b2"].as_str()), ("featured", "later"));
        let from: witty_screens::Action = serde_json::from_value(serde_json::json!({
            "type": "command", "op": "guide:greet", "item": "104", "params": {"shuffle": true}, "confirm": "Sure?"
        }))
        .unwrap();
        let Some(Action::Command { op, item, section, params, confirm }) = action(&from, &sections["b1"]) else {
            panic!("a command is a command");
        };
        assert_eq!((op.as_str(), item.as_str(), section.as_str()), ("guide:greet", "104", "featured"));
        assert_eq!((params.as_str(), confirm.as_str()), (r#"{"shuffle":true}"#, "Sure?"));
    }
}
