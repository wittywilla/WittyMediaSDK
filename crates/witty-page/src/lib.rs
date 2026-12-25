//! A server-driven page in the app. WittyScreens decides what goes where; this turns that into a [`Scene`], and keeps
//! where the page is scrolled, so coming back to it finds it as it was.

use std::collections::{HashMap, HashSet};

use std::time::{Duration, Instant};

use self_cell::self_cell;
use witty_scene::{
    Access, Action, Align, Axis, Checked, Direction, Enter, Family, Fill, Flow, Focus, Insets, Keyboard, Look, NodeId,
    Paint, Pulse, Range, Rect, Rgba, Role, Scene, Scroller, Shadow, TextStyle, Theme, Turn, When, spatial,
};
use witty_screens::{Answer, Document, Node, Props, PropsExt, Rereads, SectionItems, Stage, scene as screens};

mod controls;
mod dress;
mod frame;
mod picker;
mod split;
pub mod timegrid;

pub use controls::{Deed, Outcome};
pub use frame::{Chrome, CornerEnd, framed, parse_menu};

/// Room kept around a node when it's scrolled to, as a part of the window: what comes next is in sight too.
const PEEK: f32 = 0.12;
/// The group of the app's own buttons at the foot of a page.
const FOOT: &str = "page/foot";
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
    /// The least a thing that is pressed measures either way, in points: 44 in a headset, where a hand or a look points
    /// from afar. 0 leaves each device its own sizes.
    pub min_target: f32,
    pub right_to_left: bool,
    /// What the person asked of their system: WittyScreens lays pages out and draws them for these.
    pub reduce_motion: bool,
    pub high_contrast: bool,
    pub bold_text: bool,
    pub reduce_transparency: bool,
    /// Which typefaces the text is set in: a number that is another one when they change, so that it's all laid out again.
    pub letters: u64,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            size: (0.0, 0.0),
            insets: Insets::default(),
            text_scale: 1.0,
            min_target: 0.0,
            right_to_left: false,
            reduce_motion: false,
            high_contrast: false,
            bold_text: false,
            reduce_transparency: false,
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
/// The same for a live section, which it stops or lets go on: [`Page::toggle_pause`] does it. The page does it itself when
/// its button is pressed, so an app only meets it where it carries out an action from elsewhere.
pub const PAUSE: &str = "page/pause";
/// A menu's "Start a station", which the app does itself.
pub const STATION: &str = "station.start";

pub struct Page {
    sheet: Sheet,
    /// What the scene of this page is called, which a newer version of it at another address keeps.
    name: NodeId,
    /// The page as someone changed it since it was last drawn.
    edited: Option<Box<Document>>,
    /// What someone did to it that the server doesn't know of yet, and what is open over it.
    hand: controls::Hand,
    /// Some of a section's items came since the page was last woken.
    filled: bool,
    /// The app's own buttons after the last section: what each says, and what it is called when it is pressed.
    foot: Vec<(&'static str, &'static str)>,
    /// Overviews to open or close when the page is next drawn.
    toggled: Vec<String>,
    /// The dock's sheet is open.
    options: bool,
    space: Space,
    theme: screens::Theme,
    device: Option<witty_screens::Held>,
    view: screens::View,
    /// Where the page's sections were before some of their items came, when it hasn't been drawn since.
    held: Vec<(String, f32, f32)>,
    /// The page goes back to its top when it is next drawn.
    rise: bool,
    /// When the page came: what counts down on it does so from then.
    came: Instant,
    /// When each of its live sections is asked for again.
    live: Rereads,
    /// When something on it that follows the clock is drawn again.
    tick: Option<Instant>,
    /// Its window can't be seen, so nothing is asked for again.
    hidden: bool,
}

/// Measures with the app's letters, in WittyScreens' words.
pub struct Measure<'a>(pub &'a mut dyn witty_scene::TextMeasure);

impl screens::TextMeasure for Measure<'_> {
    fn measure(&mut self, text: &str, style: &screens::TextStyle, width: f32, lines: u32) -> screens::TextSize {
        let style = text_style(style, screens::Colour::default(), lines, Align::Start);
        // Spaces alone are none of them left out by some measures, and are counted once here.
        let words = if lines <= 1 { text.trim_end_matches(' ') } else { text };
        let size = self.0.measure(words, &style, width);
        // One line is as wide as it is drawn up to where the next thing begins: its last spaces too.
        let spaces = if lines <= 1 { end_spaces(&mut *self.0, text, &style) } else { 0.0 };
        screens::TextSize { width: size.width + spaces, lines: size.lines }
    }
}

/// The room the spaces at the end of a line take. A measure leaves them out, as nothing is drawn there; but the
/// server's name is drawn part by part, each where the one before it ends, and "Lantern " measured without its space
/// put "House" right against it. Measured between two bars, the spaces are in the middle of a line and so are counted.
fn end_spaces(measure: &mut dyn witty_scene::TextMeasure, text: &str, style: &TextStyle) -> f32 {
    let spaces = &text[text.trim_end_matches(' ').len()..];
    if spaces.is_empty() {
        return 0.0;
    }
    let mut fenced = |inside: &str| measure.measure(&format!("|{inside}|"), style, f32::INFINITY).width;
    (fenced(spaces) - fenced("")).max(0.0)
}

/// Reads a page. The words of an error are for a log.
pub fn parse(json: &[u8]) -> Result<Document, String> {
    let version = serde_json::from_slice::<serde_json::Value>(json).map_err(|error| error.to_string())?;
    if version["version"] != witty_screens::VERSION {
        return Err(format!("the page is version {}, not {}", version["version"], witty_screens::VERSION));
    }
    let mut document: Document = serde_json::from_value(version).map_err(|error| error.to_string())?;
    photos(&mut document.root);
    say_time_is_over(&mut document);
    Ok(document)
}

/// Reads some of a section's items, as [`Page::wanted`] asks for.
pub fn parse_items(json: &[u8]) -> Result<SectionItems, String> {
    let mut items: SectionItems = serde_json::from_slice(json).map_err(|error| error.to_string())?;
    items.items.iter_mut().for_each(photos);
    Ok(items)
}

/// A profile whose time for playing is over is told so at the top of every page it can still look at.
fn say_time_is_over(document: &mut Document) {
    let Some(words) = document.screen_time.as_ref().map(|time| time.message.clone()).filter(|words| !words.is_empty())
    else {
        return;
    };
    let notice = serde_json::json!({"type": "Notice", "id": "screen-time", "props": {"tone": "info", "title": words}});
    if let Ok(notice) = serde_json::from_value::<Node>(notice) {
        document.root.children.insert(0, notice);
    }
}

/// The card of a photo opens the photo itself, not a page about it.
fn photos(node: &mut Node) {
    if node.props.get("kind").and_then(serde_json::Value::as_str) == Some("photo")
        && let Some(action) = &mut node.action
        && let Some(item) = action.to.strip_prefix("/item/")
    {
        action.to = format!("/photo/{item}");
    }
    node.children.iter_mut().for_each(photos);
}

/// Puts a section's next items in a document.
fn add(document: &mut Document, mut items: SectionItems) {
    let Some(section) = controls::find_mut(&mut document.root, &items.section) else { return };
    if items.replace {
        section.children.clear();
    }
    // Nothing came at all: the section says so and offers to try again, at the address it keeps.
    if items.state == "error" && section.children.is_empty() {
        section.state = "error".into();
        return;
    }
    if items.state == "empty" && section.children.is_empty() {
        document.root.children.retain(|section| section.id != items.section);
        // One inside another part of the page stays, and says that it is empty.
        if let Some(section) = controls::find_mut(&mut document.root, &items.section) {
            section.state = "empty".into();
            section.props.remove("more");
            section.props.append(&mut items.props);
        }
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

/// The section that waits for the items at `url` and has none yet.
fn waiting_for<'n>(node: &'n Node, url: &str) -> Option<&'n Node> {
    let more = node.props.get("more").and_then(|more| more.get("url")).and_then(serde_json::Value::as_str);
    if more == Some(url) && node.children.is_empty() {
        return Some(node);
    }
    node.children.iter().find_map(|child| waiting_for(child, url))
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

    /// What to fill in when the items at `url` couldn't be had: a section with nothing to show says so. `None` when
    /// no section is empty for it, as when it was the rest of a row.
    pub fn lost(&self, url: &str) -> Option<SectionItems> {
        let section = waiting_for(&self.now().root, url)?.id.clone();
        let items = serde_json::json!({ "version": witty_screens::VERSION, "section": section, "state": "error" });
        serde_json::from_value(items).ok()
    }

    /// Takes items that came.
    pub fn fill(&mut self, items: SectionItems, text: &mut dyn witty_scene::TextMeasure) {
        let mut document = self.now().clone();
        self.live.done(&items.section, self.age(Instant::now()));
        let live = document.find(&items.section).is_some_and(|section| section.live.is_some());
        let shown = document.find(&items.section).is_some_and(|section| !section.children.is_empty());
        if live && shown && items.state == "error" {
            // What is shown stays: it is asked for again before long.
            return;
        }
        // A live section as it is now takes the place of what it was, also when it says that it is empty.
        if live && (items.replace || items.state == "empty") {
            document.apply(items, self.age(Instant::now()) as i64);
        } else {
            add(&mut document, items);
        }
        if self.held.is_empty() {
            self.held = self.sheet.borrow_dependent().stage.sections().collect();
        }
        self.put(document, text);
        self.filled = true;
    }

    /// Puts the app's own buttons after the last section, where they scroll with the page.
    pub fn set_foot(&mut self, foot: Vec<(&'static str, &'static str)>) {
        self.foot = foot;
    }

    /// How far from the window's foot the dock stands: on what covers it. A world's menu shares the foot with a page's keys.
    fn dock_foot(&self) -> f32 {
        let document = self.document();
        match document.layout.as_ref().filter(|_| dress::in_world(document) && !document.dock_has_buttons()) {
            Some(layout) => layout.safe_area.bottom as f32,
            None => self.space.insets.bottom,
        }
    }

    /// How much higher the page is for them.
    fn foot_height(&self) -> f32 {
        if self.foot.is_empty() {
            return 0.0;
        }
        let size = 16.0 * self.space.text_scale;
        (size * 5.0).max(self.space.min_target + size * 2.0)
    }

    pub fn new(
        document: Document,
        space: Space,
        theme: &screens::Theme,
        text: &mut dyn witty_scene::TextMeasure,
    ) -> Self {
        let name = NodeId::of(&format!("page/{}/{}", document.page.id, document.page.route));
        let mut document = document;
        like_all(&mut document.root);
        split::apply(&mut document, &space);
        let sheet = Sheet::new(document, |document| lay_out(document, &space, theme, text));
        let (view, hand) = (screens::View::default(), controls::Hand::default());
        Self {
            sheet,
            name,
            edited: None,
            hand,
            filled: false,
            foot: Vec::new(),
            toggled: Vec::new(),
            options: false,
            space,
            theme: theme.clone(),
            device: None,
            view,
            held: Vec::new(),
            rise: false,
            came: Instant::now(),
            live: Rereads::new(0.0),
            tick: None,
            hidden: false,
        }
    }

    /// What the person has in hand: the page's keys are named as they are printed on it from the next scene on. Until
    /// it is said, a television's are a remote's and any other's a keyboard's.
    pub fn set_held(&mut self, held: witty_screens::Held) {
        self.device = Some(held);
    }

    /// Draws in other colours from now on, if they're not the ones it has. For a theme that changed, such as when
    /// contrast is asked for.
    pub fn set_theme(&mut self, theme: &screens::Theme, text: &mut dyn witty_scene::TextMeasure) {
        if self.theme != *theme {
            self.theme = theme.clone();
            let document = self.now().clone();
            self.put(document, text);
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

    /// Whether a stop is one of the dock's, the page's tools.
    pub fn in_dock(&self, id: NodeId) -> bool {
        let dock = self.sheet.borrow_dependent().dock.as_ref();
        dock.is_some_and(|dock| dock.scene.stops.iter().any(|stop| part_id("dock/", stop.node, stop.part) == id))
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

    /// Puts a newer version of the page, as the server just sent it, in its place: scrolled as it was, with what someone
    /// opened still open. What counts down on it does so from now.
    pub fn replace(&mut self, document: Document, text: &mut dyn witty_scene::TextMeasure) {
        (self.came, self.live) = (Instant::now(), Rereads::new(0.0));
        self.put(document, text);
    }

    pub(crate) fn put(&mut self, mut document: Document, text: &mut dyn witty_scene::TextMeasure) {
        // What someone opened, paused and set on the page itself stays so.
        document.keep(self.document());
        self.lay_changes(&mut document);
        self.edited = None;
        self.lay_again(document, text);
    }

    fn lay_again(&mut self, mut document: Document, text: &mut dyn witty_scene::TextMeasure) {
        like_all(&mut document.root);
        split::apply(&mut document, &self.space);
        self.sheet = Sheet::new(document, |document| lay_out(document, &self.space, &self.theme, text));
    }

    /// The page as it is now. `before` is the scene on the screen, which knows how far people have scrolled.
    pub fn scene(&mut self, space: &Space, before: Option<&Scene>, text: &mut dyn witty_scene::TextMeasure) -> Scene {
        if self.space != *space {
            self.space = space.clone();
            let document = self.now().clone();
            self.put(document, text);
        }
        if let Some(document) = self.edited.take() {
            self.lay_again(*document, text);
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
        let held = std::mem::take(&mut self.held);
        self.view.page = self.sheet.borrow_dependent().stage.held(&held, self.view.page);
        if std::mem::take(&mut self.rise) {
            self.view.page = 0.0;
        }
        if let Some(card) = self.hand.seek.take() {
            self.seek(&card, text);
        }
        self.time_slides();
        self.view.elapsed = self.age(Instant::now()) as i64;
        let foot = self.foot_height();
        let view = &mut self.view;
        let theme = &self.theme;
        let held = self.device;
        self.sheet.with_dependent_mut(|document, laid| {
            view.page = view.page.clamp(0.0, (laid.stage.height + foot - space.size.1).max(0.0));
            laid.scene = laid.stage.scene(view, &mut Measure(text));
            laid.dock = laid.stage.dock(view, &mut Measure(text));
            let theme = dress::theme_of(theme, document);
            let window = dress::page_window(space, document);
            dress::page(&mut laid.scene, document, &theme, &window, &mut Measure(text));
            if let Some(dock) = &mut laid.dock {
                let theme = witty_screens::guide::page_look(document, &theme).unwrap_or(theme);
                dress::buttons(&mut dock.scene, document, &theme, &mut Measure(text));
                let from = dock.keys_from;
                dress::legend(&mut dock.scene, document, &theme, &window, held, from, &mut Measure(text));
            }
        });
        let ticks = self.sheet.borrow_dependent().scene.ticks;
        self.tick = (ticks > 0).then(|| Instant::now() + Duration::from_secs(ticks.into()));
        self.convert(id)
    }

    /// How long ago the page came, in seconds.
    pub(crate) fn age(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.came).as_secs_f64()
    }

    /// Says whether the page's window can be seen. While it can't, no live section is asked for again.
    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// A command from the page was answered: it may ask for its sections to be read again faster for a while.
    pub fn answered(&mut self, answer: &Answer) {
        self.live.answered(answer, self.age(Instant::now()));
    }

    /// The server said that something changed: the live sections that follow it are asked for again.
    pub fn changed(&mut self, topic: &str) {
        let mut live = std::mem::take(&mut self.live);
        live.changed(self.now(), topic);
        self.live = live;
    }

    /// Stops a live section, or lets it go on, from when the page is next drawn.
    pub fn toggle_pause(&mut self, node: &str) {
        self.edit(|document| _ = document.toggle_pause(node));
    }

    /// When a live section, something that follows the clock or a countdown that asks for something is next due.
    fn live_alarm(&self) -> Option<Instant> {
        let scene = &self.sheet.borrow_dependent().scene;
        let (now, age) = (Instant::now(), self.age(Instant::now()));
        let after = |seconds: f64| now + Duration::from_secs_f64(seconds.clamp(0.0, 86_400.0));
        let again = self.live.next(self.now(), &scene.refresh, age).filter(|_| !self.hidden).map(after);
        // One that ran out and asks for nothing that can be done isn't waited for.
        let expires = self.now().expires(age as i64);
        let expires = expires.filter(|left| *left > 0 || !self.now().expired(age as i64).is_empty());
        let expires = expires.map(|seconds| after(seconds as f64));
        self.tick.filter(|_| !self.hidden).into_iter().chain(again).chain(expires).min()
    }

    /// Asks for what is due again, and does what countdowns that ran out ask for.
    fn live_wake(&mut self, now: Instant) -> Vec<Outcome> {
        if self.tick.is_some_and(|tick| tick <= now) {
            self.tick = None;
        }
        let (age, mut live) = (self.age(now), std::mem::take(&mut self.live));
        let again = live.due(self.now(), &self.sheet.borrow_dependent().scene.refresh, self.hidden, age);
        self.live = live;
        let mut out: Vec<Outcome> = again.sections.into_iter().map(|(_, url)| Outcome::Reread(url)).collect();
        if again.page {
            out.push(Outcome::RereadPage);
        }
        for (node, action) in self.now().expired(age as i64) {
            self.edit(|document| document.ran_out(&node));
            out.extend(self.asked_by(&node, action));
        }
        out
    }

    /// Scrolls so that a node is in sight, wherever on the page it is. What is far off isn't laid out until it is near,
    /// so the page is gone through from the top until it is found.
    fn seek(&mut self, node: &str, text: &mut dyn witty_scene::TextMeasure) {
        let laid = self.sheet.borrow_dependent();
        let window = self.space.size.1.max(1.0);
        let most = (laid.stage.height - window).max(0.0);
        let mut view = self.view.clone();
        view.page = 0.0;
        loop {
            let scene = laid.stage.scene(&view, &mut Measure(text));
            if let Some(stop) = scene.stops.iter().find(|stop| stop.node == node) {
                self.view.page = (stop.rect.y - window * 0.25).clamp(0.0, most);
                return;
            }
            if view.page >= most {
                return;
            }
            view.page = (view.page + window).min(most);
        }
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

    /// Notes that focus is on a node, so coming into its row again goes back to it. Answers whether the page is to be
    /// drawn again: the panel under a row with `detail` shows what focus is on.
    pub fn focused(&mut self, scene: &Scene, id: NodeId) -> bool {
        self.note_focus(id);
        if self.is_asking() {
            return false;
        }
        let mut view = self.view_of(scene);
        let laid = &self.sheet.borrow_dependent().scene;
        if let Some(stop) = laid.stops.iter().position(|stop| part_id("", stop.node, stop.part) == id) {
            view.focused(laid, stop);
        }
        let moved = view.remembered != self.view.remembered;
        self.view = view;
        moved && has_detail(&self.document().root)
    }

    /// Scrolls a scene of this page so a node is in sight. Rows go as far as they need; the page goes where the page's
    /// rules say, by what is on the first line of stops and a tenth of the window.
    pub fn reveal(&self, scene: &mut Scene, id: NodeId) {
        let before = self.view_of(scene);
        scene.reveal(id);
        if self.is_asking() {
            return;
        }
        let laid = &self.sheet.borrow_dependent().scene;
        let Some(stop) = laid.stops.iter().position(|stop| part_id("", stop.node, stop.part) == id) else { return };
        let (view, window) = (self.view_of(scene), dress::page_window(&self.space, self.document()));
        let offset = laid.reveal(stop, &view, &window);
        if let Some(page) = scene.scrollers.first_mut() {
            page.offset = offset;
        }
        // A row that rests with one of its cards in the middle goes to where this one is.
        let row = laid.stops[stop].scroller.filter(|row| laid.snaps.iter().any(|snap| snap.scroller == *row));
        if let Some((name, to)) = row.and_then(|_| laid.along(stop, &before))
            && let Some(row) = scene.scrollers.iter_mut().find(|row| row.id == NodeId::of(name))
        {
            row.offset = to;
        }
    }

    /// Brings a row that rests with one of its cards in the middle, a carousel or a cover flow, to the nearest of them,
    /// after a finger, a wheel or a pointer has let go of it. Answers whether anything moved.
    pub fn settle(&self, scene: &mut Scene) -> bool {
        let laid = &self.sheet.borrow_dependent().scene;
        let mut moved = false;
        for snap in &laid.snaps {
            let id = NodeId::of(laid.scrollers[snap.scroller].node);
            if let Some(row) = scene.scrollers.iter_mut().find(|row| row.id == id) {
                let to = (row.offset / snap.every).round() * snap.every;
                moved |= (to - row.offset).abs() > 0.5;
                row.offset = to;
            }
        }
        moved
    }

    /// What a row of a list does as the highlight comes to it, and as it leaves without the row being chosen: a list of
    /// looks shows each on the page it is for, and takes it back.
    pub fn on_highlight(&self, id: NodeId, leaving: bool) -> Option<Action> {
        let node = self.node_at(id)?;
        let does = node.props.object(if leaving { "onLeave" } else { "onHighlight" })?;
        action(&serde_json::from_value(does.clone().into()).ok()?, &self.section_of(&node.id))
    }

    /// Where focus goes from a node, by the rules every app and the editor share.
    pub fn next(&self, scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
        if self.is_asking() {
            return self.next_in_card(from, direction);
        }
        if let Some(on) = lies_on(scene, from, direction) {
            return Some(on);
        }
        let page = self.next_on_page(scene, from, direction).filter(|next| *next != from);
        page.or_else(|| self.next_added(scene, from, direction))
    }

    /// To, from and between the buttons the app adds to the page: a hero's, and a search box's from anywhere else.
    fn next_added(&self, scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
        if matches!(direction, Direction::Next | Direction::Previous) {
            return None;
        }
        let added: Vec<NodeId> =
            scene.nodes.iter().filter(|node| is_added(node) && node.focus.is_some()).map(|node| node.id).collect();
        let at = |id: NodeId| scene.node(id).map(|node| scene.on_screen(node).0);
        let here = at(from)?;
        let along = |id: &NodeId| {
            let there = at(*id).unwrap_or_default();
            let level = there.y < here.bottom() && here.y < there.bottom();
            *id != from
                && match direction {
                    Direction::Right => level && there.x >= here.right() - 1.0,
                    Direction::Left => level && there.right() <= here.x + 1.0,
                    _ => false,
                }
        };
        if direction == Direction::Down && !added.contains(&from) {
            let foot = scene.nodes.iter().find(|node| is_foot(node)).map(|node| node.id);
            // Only from the last line of the page: there is nothing else under it.
            return foot.filter(|foot| at(*foot).is_some_and(|foot| foot.y >= here.bottom() - 1.0));
        }
        if let Some(next) = nearest(scene, here, added.iter().copied().filter(along)) {
            return Some(next);
        }
        added.contains(&from).then(|| self.towards(scene, here, direction)).flatten()
    }

    fn next_on_page(&self, scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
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
        self.name
    }

    /// How far everything in a scene of this page is scrolled. Rows that are out of sight keep what they had.
    fn view_of(&self, scene: &Scene) -> screens::View {
        let mut view = self.view.clone();
        view.page = scene.scrollers.first().map_or(0.0, |page| page.offset);
        for row in &self.sheet.borrow_dependent().scene.scrollers {
            let id = NodeId::of(row.node);
            if let Some(now) = scene.scrollers.iter().find(|scroller| scroller.id == id) {
                // One that stands where it stands by itself goes on doing so: a log at its newest line.
                if row.start > 0.0 && (now.offset - row.start).abs() < 1.0 {
                    view.rows.remove(row.node);
                } else {
                    view.rows.insert(row.node.to_owned(), now.offset);
                }
            }
        }
        view
    }

    /// The theme what the app adds to the page is drawn in: its own, or that of the module's world the page is in.
    fn look(&self) -> std::borrow::Cow<'_, screens::Theme> {
        dress::scoped(&self.theme, self.document())
    }

    /// The dock: a bar fixed at the foot, or on a small window a button that opens it as a sheet over the page.
    fn add_dock(&self, scene: &mut Scene, dock: &witty_screens::DockScene<'_>) {
        let (width, height) = self.space.size;
        let rtl = self.space.right_to_left;
        let shown = Rect::new(0.0, 0.0, width, height);
        let theme = self.look();
        let role = |name: &str| rgba(theme.role("Dock", name));
        let ground = if dress::tv(self.document()) { theme.colour("bg") } else { theme.role("Dock", "background") };
        let put = |scene: &mut Scene| {
            let how = How {
                rtl,
                document: Some(self.document()),
                prefix: "dock/",
                none: None,
                base: scene.scrollers.len(),
                frame: false,
                // A bar stands above what covers the foot: a bar of the frame's, its key hints, or the system's own.
                top: height - dock.scene.height - if dock.sheet { 0.0 } else { self.dock_foot() },
                left: 0.0,
                sections: None,
            };
            append(scene, &dock.scene, &how);
        };
        if !dock.sheet {
            let under = self.space.insets.bottom;
            // In a module's world the page goes on around the menu.
            // A television's dock has the page's ground under it itself.
            if under > 0.0 && !dress::in_world(self.document()) && !dress::tv(self.document()) {
                // The bar's own ground goes to the edge, so nothing of the page shows below it.
                let paint = Paint::Box { fill: Fill::Solid(rgba(ground)), radius: 0.0, border: None };
                scene.push("page/dock/ground", Rect::new(0.0, height - under, width, under), None, paint);
            }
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
            scrim.access = Some(Access::new(Role::Button, "Close the options"));
            let sheet = Rect::new(0.0, height - dock.scene.height, width, dock.scene.height);
            let backing = scene.push("page/options/sheet", sheet, None, Paint::None);
            backing.action = Some(Action::App(OPTIONS_SHEET));
            backing.access = Some(Access::hidden());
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
        let least = self.space.min_target;
        let button = Rect { w: button.w.max(least), h: button.h.max(least), ..button };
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

    /// The buttons a page needs that the server's drawing of it leaves to the app: what clears a search box, and what
    /// turns a hero's slides and makes them stand still.
    fn add_buttons(&self, scene: &mut Scene, from: &screens::Scene<'_>) {
        let rtl = self.space.right_to_left;
        for stop in from.stops.iter().filter(|stop| stop.part.is_empty()) {
            let Some(node) = controls::find(&self.document().root, stop.node) else { continue };
            if node.component != "SearchBox" || node.props.text("query").is_empty() {
                continue;
            }
            let Some((field, scroller)) =
                scene.node(part_id("", stop.node, "")).map(|field| (field.rect, field.scroller))
            else {
                continue;
            };
            let x = if rtl { field.x } else { field.right() - field.h };
            let at = Rect::new(x, field.y, field.h, field.h);
            let button = scene.push(&format!("{}#{}", stop.node, controls::CLEAR), at, scroller, Paint::None);
            button.access = Some(Access::new(Role::Button, "Clear the search"));
            button.focus = Some(Focus { order: stop.focus.map_or(u32::MAX, |focus| focus.order), group: None });
            button.action = Some(Action::Control { node: stop.node.into(), part: controls::CLEAR.into() });
        }
        let heroes = from.access.iter().filter(|entry| entry.role == "group" && entry.part == "slide");
        for (entry, [_, count]) in heroes.filter_map(|entry| Some((entry, entry.place?))) {
            let hero = controls::find(&self.document().root, entry.node).filter(|node| node.component == "Hero");
            let Some(hero) = hero.filter(|_| count > 1) else { continue };
            self.add_slide_controls(scene, from, hero, rect(entry.rect), count);
        }
    }

    /// A hero's controls, as the web has them: a button that holds the slides still, and a dot for each slide. The
    /// slide before and after have no drawn button; a screen reader still has one for each.
    fn add_slide_controls(&self, scene: &mut Scene, from: &screens::Scene<'_>, hero: &Node, whole: Rect, count: usize) {
        let (rtl, tv) = (self.space.right_to_left, dress::tv(self.document()));
        let theme = self.look();
        let ink = rgba(theme.colour("fg"));
        let quiet = rgba(theme.colour("fg2"));
        let ring_colour = if tv { ink } else { rgba(theme.colour("focus")) };
        let mirrored = |x: f32, w: f32| if rtl { whole.x * 2.0 + whole.w - x - w } else { x };
        // WittyScreens' own dots can't be pressed, so these take their place, at the same end of the column.
        let dots: Vec<Rect> = from
            .pieces
            .iter()
            .filter(|piece| {
                let side = piece.rect.w;
                piece.node == hero.id
                    && (side == 6.0 || side == 8.0)
                    && piece.rect.h == side
                    && matches!(piece.paint, screens::Paint::Box { .. })
            })
            .map(|piece| rect(piece.rect))
            .collect();
        if dots.is_empty() {
            return;
        }
        scene.nodes.retain(|node| !(matches!(node.paint, Paint::Box { .. }) && dots.contains(&node.rect)));
        let dots_y = dots[0].y + dots[0].h / 2.0;
        let end = dots.iter().map(|dot| mirrored(dot.x, dot.w)).fold(f32::MIN, f32::max) + 14.0;
        let by_itself = hero.props.num("autoAdvanceSec").is_some_and(|sec| sec > 0.0) && !self.space.reduce_motion;
        let held = self.hand.held.iter().any(|id| *id == hero.id);
        let now = self.view.slides.get(&hero.id).copied().unwrap_or(0) % count;
        let usual: f32 = if tv { 48.0 } else { 24.0 };
        let (side, gap) = (usual.max(self.space.min_target), 2.0);
        // Where a press needs more room, what is drawn in it is larger too.
        let larger = side / usual;
        let pause = if by_itself { side + 4.0 + gap } else { 0.0 };
        // Of more dots than there is room for, those around the slide that is shown.
        let room = if larger > 1.0 { end - whole.x - 16.0 - pause + gap } else { f32::MAX };
        let dots = count.min(((room / (side + gap)) as usize).max(1));
        let first = now.saturating_sub(dots / 2).min(count - dots);
        let mut x = end - pause - dots as f32 * (side + gap) + gap;
        // They stand in the row under the hero's buttons that its dots are in.
        let y = dots_y - side / 2.0;
        let order = hero.focus.as_ref().map_or(u32::MAX, |focus| focus.order);
        let add = |scene: &mut Scene, part: String, label: String, at: Rect, focusable: bool| {
            let id = format!("{}#{part}", hero.id);
            let button = scene.push(&id, at, Some(0), Paint::None);
            button.access = Some(Access::new(Role::Button, label));
            // A remote passes over these, as on the web: its left and right turn the slides.
            button.focus = (focusable && !tv).then_some(Focus { order, group: None });
            button.action = Some(Action::Control { node: hero.id.clone(), part });
            if focusable {
                let ring = Paint::Box {
                    fill: Fill::Solid(Rgba::TRANSPARENT),
                    radius: at.h / 2.0,
                    border: Some((2.0, ring_colour)),
                };
                scene.push(&format!("{id}/ring"), at, Some(0), ring).when = When::Focused(NodeId::of(&id));
            }
        };
        let hidden = |x: f32| Rect::new(mirrored(x, 1.0), y + side / 2.0, 1.0, 1.0);
        add(scene, controls::SLIDE_BACK.into(), "The slide before".into(), hidden(x - 1.0), false);
        if by_itself {
            let at = Rect::new(mirrored(x, side), y, side, side);
            let label = if held { "Let the slides change by themselves" } else { "Hold the slides still" };
            add(scene, controls::SLIDE_HOLD.into(), label.into(), at, true);
            let high = 16.0 * larger;
            let mark = Rect::new(at.x + (side - high) / 2.0, at.y + (side - high) / 2.0, high, high);
            if held {
                scene.push("", mark, Some(0), Paint::Icon { name: "play".into(), color: quiet }).id = UNNAMED;
            } else {
                for left in [0.25, 0.6] {
                    let bar =
                        Rect::new(mark.x + mark.w * left, mark.y + 2.0 * larger, 3.0 * larger, mark.h - 4.0 * larger);
                    let fill = Paint::Box { fill: Fill::Solid(quiet), radius: 1.0, border: None };
                    scene.push("", bar, Some(0), fill).id = UNNAMED;
                }
            }
            x += pause;
        }
        for slide in first..first + dots {
            let at = Rect::new(mirrored(x, side), y, side, side);
            let part = format!("{}{slide}", controls::SLIDE_TO);
            add(scene, part, format!("Show featured title {}", slide + 1), at, true);
            let (wide, colour) = if slide == now { (18.0, ink) } else { (8.0, ink.with_opacity(0.45)) };
            let (wide, high) = (wide * larger, 8.0 * larger);
            let dot = Rect::new(at.x + (side - wide) / 2.0, at.y + (side - high) / 2.0, wide, high);
            let fill = Paint::Box { fill: Fill::Solid(colour), radius: high / 2.0, border: None };
            scene.push("", dot, Some(0), fill).id = UNNAMED;
            x += side + gap;
        }
        add(scene, controls::SLIDE_ON.into(), "The next slide".into(), hidden(x), false);
    }

    fn add_foot(&self, scene: &mut Scene, top: f32) {
        let size = 16.0 * self.space.text_scale;
        let theme = self.look();
        let colour = |token: &str| rgba(theme.colour(token));
        let (insets, least) = (&self.space.insets, self.space.min_target);
        let widths: Vec<f32> = self
            .foot
            .iter()
            .map(|(words, _)| (words.chars().count() as f32 * size * 0.6 + size * 2.5).max(least))
            .collect();
        let whole = widths.iter().sum::<f32>() + size * widths.len().saturating_sub(1) as f32;
        let free = self.space.size.0 - insets.left - insets.right;
        let mut x = insets.left + ((free - whole) / 2.0).max(0.0);
        // The page ends with the room its frame needs, so they stand in that and the room they add.
        let y = top - insets.bottom + size * 0.5;
        for ((words, key), width) in self.foot.iter().zip(widths) {
            let at = Rect::new(x, y, width, (size * 2.75).max(least));
            x += width + size;
            let radius = at.h / 2.0;
            let ground = Paint::Box { fill: Fill::Solid(colour("bg3")), radius, border: Some((1.0, colour("border"))) };
            let button = scene.push(key, at, Some(0), ground);
            button.access = Some(Access::new(Role::Button, *words));
            button.focus = Some(Focus { order: u32::MAX - 1, group: Some(FOOT.into()) });
            button.action = Some(Action::App(key));
            let label = TextStyle {
                size,
                line: 0.0,
                weight: 600,
                italic: false,
                family: Family::Body,
                color: colour("fg"),
                align: Align::Center,
                max_lines: 1,
            };
            let line = Rect::new(at.x, at.y + (at.h - size * 1.25) / 2.0, at.w, size * 1.25);
            scene.push(&format!("{key}/words"), line, Some(0), Paint::Text { text: (*words).to_owned(), style: label });
            let clear = Fill::Solid(Rgba([0, 0, 0, 0]));
            let ring = Paint::Box { fill: clear, radius, border: Some((3.0, colour("focus"))) };
            scene.push(&format!("{key}/ring"), at, Some(0), ring).when = When::Focused(NodeId::of(key));
        }
    }

    fn convert(&self, id: NodeId) -> Scene {
        let laid = self.sheet.borrow_dependent();
        let (stage, from) = (&laid.stage, &laid.scene);
        let document = self.document();
        let mut scene = Scene::new(document.page.title.as_str(), self.space.size, &app_theme(&self.look()));
        (scene.id, scene.ring) = (id, None);
        let (width, height) = self.space.size;
        let window = Rect::new(0.0, 0.0, width, height);
        scene.scrollers.push(Scroller {
            id: NodeId::of("page"),
            parent: None,
            viewport: window,
            axis: Axis::Vertical,
            content: stage.height + self.foot_height(),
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
                axis: if row.down { Axis::Vertical } else { Axis::Horizontal },
                content: row.content,
                offset: self.view.rows.get(row.node).copied().unwrap_or(row.start),
                margin: if row.down { 0.0 } else { viewport.w * PEEK },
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
        self.add_buttons(&mut scene, from);
        self.add_foot(&mut scene, stage.height);
        // The row itself before the buttons in it: a press on opening does what the row says, never what a button beside it does.
        let default = |stop: &&screens::Stop| stop.focus.is_some_and(|focus| focus.default);
        let start = from
            .stops
            .iter()
            .filter(default)
            .find(|stop| stop.part.is_empty())
            .or_else(|| from.stops.iter().find(default));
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
    let light = {
        let [r, g, b, _] = scene.background.0.map(u32::from);
        r * 3 + g * 6 + b >= 1280
    };
    let raised: HashMap<usize, Shadow> = from
        .raised
        .iter()
        .map(|raised| {
            let witty_screens::Elevation { y, blur, alpha } = witty_screens::elevation(raised.level);
            (raised.piece, Shadow { down: y, blur, alpha: alpha[usize::from(light)] })
        })
        .collect();
    let pulses: HashSet<usize> = from.pulses.iter().copied().collect();
    if !pulses.is_empty() {
        // WittyScreens names none where less motion is asked for.
        let witty_screens::Loading { ms, from, to, after_ms } = witty_screens::loading(false);
        scene.pulse = Some(Pulse { ms, from, to, after_ms });
    }
    // Which of our turns each turned piece is turned by, and each node whose cover is in a flow.
    let mut turned: HashMap<usize, (usize, bool)> = HashMap::new();
    let mut flowing: HashMap<&str, usize> = HashMap::new();
    for turn in &from.turns {
        let [first, last] = turn.pieces;
        let Some(piece) = from.pieces.get(first) else { continue };
        let (about, scroller) = place(screens::Rect::new(turn.about[0], turn.about[1], 0.0, 0.0), piece.scroller);
        let screens::Flow { every, apart, yaw, size, eye } = turn.flow.unwrap_or_default();
        scene.turns.push(Turn {
            about: (about.x, about.y),
            scroller,
            tilt: turn.tilt,
            flow: turn.flow.map(|_| Flow { every, apart, yaw, size, eye }),
        });
        let which = scene.turns.len() - 1;
        // What has focus in a flow grows with all of its own cover, and with nothing of its neighbours'.
        let which = if turn.flow.is_some() { *flowing.entry(piece.node).or_insert(which) } else { which };
        turned.extend((first..last).map(|at| (at, (which, turn.shaded && at + 1 == last))));
    }
    for (at, piece) in from.pieces.iter().enumerate() {
        let Some(paint) = paint(&piece.paint, how.rtl) else { continue };
        let (rect, scroller) = place(piece.rect, piece.scroller);
        let node = scene.push("", rect, scroller, paint);
        let of = id(piece.node, piece.part);
        node.id = UNNAMED;
        node.look = Look {
            tint: match &piece.paint {
                screens::Paint::Picture { tint, .. } => tint.map(rgba),
                _ => None,
            },
            whole: matches!(&piece.paint, screens::Paint::Picture { whole: true, .. }),
            shadow: raised.get(&at).copied(),
            pulses: pulses.contains(&at),
            turn: turned.get(&at).map(|(which, _)| *which),
            shades: turned.get(&at).is_some_and(|(_, shades)| *shades),
        };
        node.when = match piece.when {
            screens::When::Always => When::Always,
            screens::When::Focused => When::Focused(of),
            screens::When::Hovered => When::Hovered(of),
            screens::When::Pressed => When::Pressed(of),
        };
    }

    let nodes = Nodes::new(how.document);
    let act = |at: usize, stop: &screens::Stop| match how.frame {
        true => Some(Action::Frame(at)),
        false => {
            let node = nodes.get(stop.node);
            let of_page = || Some(Action::Control { node: stop.node.to_owned(), part: stop.part.to_owned() });
            match stop.action.as_deref() {
                Some(_) if is_control(node, stop.part) => of_page(),
                Some(from) if !for_the_page(from) => {
                    let section = how.sections.and_then(|sections| sections.get(stop.node)).map_or("", String::as_str);
                    action(from, section)
                }
                Some(_) => of_page(),
                // One that is off, or only shows something, does nothing.
                None if node.is_none_or(|node| matches!(node.component.as_str(), "Button" | "NativeView")) => None,
                None => of_page(),
            }
        }
    };
    // What a row's control is, by its node: the row is what is reached and used, so it says so itself.
    let controls: HashMap<&str, &screens::Access> =
        from.access.iter().filter(|entry| entry.part == "control").map(|entry| (entry.node, entry)).collect();
    let mut stops: HashMap<NodeId, (usize, &screens::Stop)> =
        from.stops.iter().enumerate().map(|(at, stop)| (id(stop.node, stop.part), (at, stop))).collect();
    for entry in from.access.iter().filter(|entry| entry.part != "control") {
        let this = id(entry.node, entry.part);
        let (rect, scroller) = place(entry.rect, entry.scroller);
        let node = scene.push("", rect, scroller, Paint::None);
        node.id = this;
        node.look.turn = flowing.get(entry.node).filter(|_| entry.part.is_empty()).copied();
        node.access =
            access(entry, nodes.get(entry.node), |parent| id(from.access[parent].node, from.access[parent].part));
        if let (Some(access), "", Some(control)) = (&mut node.access, entry.part, controls.get(entry.node)) {
            as_control(access, control, nodes.get(entry.node));
        }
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

/// The way from a search box to the button that clears it, and back. The button lies on the box, so nothing that looks
/// for what stands beside it finds it.
fn lies_on(scene: &Scene, from: NodeId, direction: Direction) -> Option<NodeId> {
    let is_box = |n: &witty_scene::Node| n.access.as_ref().is_some_and(|a| a.role == Role::SearchField);
    let here = scene.node(from)?;
    let stops = || scene.nodes.iter().filter(|n| n.focus.is_some() && n.id != from && n.scroller == here.scroller);
    let on = |a: &Rect, b: &Rect| {
        a.x >= b.x - 1.0 && a.right() <= b.right() + 1.0 && a.y >= b.y - 1.0 && a.bottom() <= b.bottom() + 1.0
    };
    match direction {
        Direction::Right if is_box(here) => stops().find(|n| on(&n.rect, &here.rect)).map(|n| n.id),
        Direction::Left if !is_box(here) => stops().find(|n| is_box(n) && on(&here.rect, &n.rect)).map(|n| n.id),
        _ => None,
    }
}

/// Whether a node is a button the app added to a page: see [`Page::add_buttons`].
fn is_added(node: &witty_scene::Node) -> bool {
    is_foot(node) || matches!(&node.action, Some(Action::Control { part, .. }) if part.starts_with("app/"))
}

fn is_foot(node: &witty_scene::Node) -> bool {
    node.focus.as_ref().is_some_and(|focus| focus.group.as_deref() == Some(FOOT))
}

/// Whether a stop is a control the page changes itself: a row with one, or a form's Save.
fn is_control(node: Option<&Node>, part: &str) -> bool {
    node.is_some_and(|node| match node.component.as_str() {
        "ListItem" => part.is_empty() && controls::control(node).is_some(),
        "Form" => part == "submit",
        _ => false,
    })
}

/// Whether an action is carried out by the page, or by way of it: one that a scene can't say all of, one that asks
/// something first, or one about the page itself.
fn for_the_page(action: &witty_screens::Action) -> bool {
    !action.reauth.is_empty()
        || !action.phrase.is_empty()
        || (!action.confirm.is_empty() && action.kind != "command")
        || match action.kind.as_str() {
            "upload" | "download" | "copy" | "pause" => true,
            // A stream, a queue of them or something of a module's own: more than a scene can say.
            "play" => !action.params.text("key").is_empty() || streams(action),
            "navigate" => action.present == "layer",
            "command" => matches!(action.op.as_str(), "control.open" | "selectTab" | "refresh" | "section.retry"),
            _ => false,
        }
}

/// Whether what an action plays has a stream of the server's in it, not only titles.
fn streams(action: &witty_screens::Action) -> bool {
    !action.url.is_empty() || action.params.array("queue").iter().any(serde_json::Value::is_object)
}

/// A row that has a control is that control to who can't see it.
fn as_control(access: &mut Access, control: &screens::Access, node: Option<&Node>) {
    let Some(role) = role_of(&control.role) else { return };
    (access.role, access.label, access.disabled) = (role, control.label.clone(), control.disabled);
    access.checked = control.checked.map(Checked::from);
    (access.keyboard, access.enter) = match (control.input, role) {
        (_, Role::SearchField) => (Keyboard::Words, Enter::Search),
        ("pin", _) => (Keyboard::Pin, Enter::Done),
        _ if control.secret => (Keyboard::Password, Enter::Done),
        ("password", _) => (Keyboard::Password, Enter::Done),
        ("number", _) => (Keyboard::Number, Enter::Done),
        ("url", _) => (Keyboard::Url, Enter::Done),
        ("email", _) => (Keyboard::Email, Enter::Done),
        _ => Default::default(),
    };
    let props = node.and_then(controls::control);
    if let Some(range) = &control.range {
        let step = props.and_then(|props| props.num("step")).filter(|step| *step > 0.0).unwrap_or(1.0);
        access.range = Some(Range { min: range.min, max: range.max, now: range.now, step: Some(step) });
        access.value = Some(range.text.clone());
        return;
    }
    let Some(props) = props else { return };
    access.value = match access.role {
        Role::ComboBox => {
            access.expanded = Some(false);
            Some(chosen(props).unwrap_or_default().to_owned())
        }
        // What is typed in a secret is never said, only how much of it there is.
        Role::TextField if control.secret => Some(format!("{} characters", props.text("value").chars().count())),
        Role::TextField => Some(props.id("value")),
        _ => None,
    };
    if props.text("type") == "colour" {
        access.role = Role::ComboBox;
        access.expanded = Some(false);
    }
}

/// A scene of WittyScreens' that is no page, such as a page of a book an app draws itself, as one of ours that fills the
/// window and scrolls nowhere. `title` names it.
pub fn still_scene(from: &screens::Scene, title: &str, space: &Space, theme: &screens::Theme) -> Scene {
    let mut scene = Scene::new(title, space.size, &app_theme(theme));
    let how = How {
        rtl: space.right_to_left,
        document: None,
        prefix: "",
        none: None,
        base: 0,
        frame: false,
        top: 0.0,
        left: 0.0,
        sections: None,
    };
    append(&mut scene, from, &how);
    scene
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
        screens::Paint::Glow { colour } => Paint::Box { fill: Fill::Glow(rgba(*colour)), radius: 0.0, border: None },
        screens::Paint::Shape { path, fill, to, down, line, thick } => Paint::Shape {
            path: path.clone(),
            fill: match (to, down) {
                (None, _) => Fill::Solid(rgba(*fill)),
                (Some(to), true) => Fill::Vertical(rgba(*fill), rgba(*to)),
                (Some(to), false) => Fill::Horizontal(rgba(*fill), rgba(*to)),
            },
            line: (*thick > 0.0).then(|| (*thick, rgba(*line))),
        },
        screens::Paint::Text { text, style, colour, lines, align } => {
            let align = match (align, rtl) {
                (screens::Align::Centre, _) => Align::Center,
                (screens::Align::Start, false) | (screens::Align::End, true) => Align::Left,
                (screens::Align::Start, true) | (screens::Align::End, false) => Align::Right,
            };
            Paint::Text { text: text.clone().into_owned(), style: text_style(style, *colour, *lines, align) }
        }
        screens::Paint::Picture { url, fill, corner, before, .. } => {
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
        min_target: space.min_target,
        right_to_left: space.right_to_left,
        reduce_motion: space.reduce_motion,
        high_contrast: space.high_contrast,
        bold_text: space.bold_text,
        reduce_transparency: space.reduce_transparency,
    }
}

fn lay_out<'d>(
    document: &'d Document,
    space: &Space,
    theme: &screens::Theme,
    text: &mut dyn witty_scene::TextMeasure,
) -> Laid<'d> {
    let window = dress::page_window(space, document);
    let theme = dress::theme_of(theme, document);
    Laid {
        stage: Stage::new(document, &window, &theme, &mut Measure(text)),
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
        button: theme.shape.get("button").copied().unwrap_or(10.0),
    }
}

/// Whether a row anywhere in a page has a panel that follows focus.
fn has_detail(node: &Node) -> bool {
    node.props.flag("detail", false) || node.children.iter().any(has_detail)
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
        italic: style.italic,
        family: match style.family {
            screens::Family::Body => Family::Body,
            screens::Family::Display => Family::Display,
            screens::Family::Narrow => Family::Narrow,
            screens::Family::Mono => Family::Mono,
            screens::Family::Serif => Family::Serif,
            screens::Family::Book(id) => Family::Book(id),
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
        // A table is a list of rows, and a log a list of lines.
        "table" | "log" => Role::List,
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
    access.checked = if entry.mixed { Some(Checked::Mixed) } else { entry.checked.map(Checked::from) };
    access.disabled = entry.disabled;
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
        ("SearchBox", "") | ("Credits", "find") => access.value = Some(p.text("query").to_owned()),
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
    // What a row says besides its name, such as how a task stands, is told after it.
    if entry.part.is_empty()
        && access.value.is_none()
        && matches!(access.role, Role::Button | Role::Link | Role::ListItem)
    {
        let more = ["subtitle", "trailing"].map(|key| p.text(key));
        let more: Vec<&str> =
            more.into_iter().filter(|words| !words.is_empty() && !access.label.contains(*words)).collect();
        if !more.is_empty() {
            access.value = Some(more.join(", "));
        }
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

/// The op of liking (or, with `on` false, no longer liking) all of an album's `items`, which the app does itself.
pub const LIKE_ALL: &str = "app:likeAll";

/// Gives an album's header "Like all", for the songs whose rows offer a heart. It says "Liked" once all of them are, and
/// pressed again takes the hearts back.
fn like_all(root: &mut Node) {
    fn hearts(node: &Node, all: &mut Vec<String>, unliked: &mut Vec<String>) {
        for button in node.props.array("actions").iter().filter(|button| button["id"] == "like") {
            let does = &button["action"];
            let (Some(op @ ("song.like" | "song.unlike")), Some(item)) = (does["op"].as_str(), does["item"].as_str())
            else {
                continue;
            };
            if !all.iter().any(|each| each == item) {
                all.push(item.to_owned());
                if op == "song.like" {
                    unliked.push(item.to_owned());
                }
            }
        }
        node.children.iter().for_each(|child| hearts(child, all, unliked));
    }
    fn album(node: &mut Node) -> Option<&mut Node> {
        if node.component == "DetailHeader" && node.props.text("kind") == "album" {
            return Some(node);
        }
        node.children.iter_mut().find_map(album)
    }
    let (mut all, mut unliked) = (Vec::new(), Vec::new());
    hearts(root, &mut all, &mut unliked);
    let Some(header) = album(root) else { return };
    let item = header.props.id("itemId");
    let mut buttons = header.props.array("actions").to_vec();
    buttons.retain(|button| button["id"] != "likeAll");
    if !all.is_empty() {
        let on = !unliked.is_empty();
        let does =
            witty_screens::Action::command(LIKE_ALL, item).with("items", if on { unliked } else { all }).with("on", on);
        let label = if on { "Like all" } else { "Liked" };
        buttons.push(
            serde_json::json!({"id": "likeAll", "label": label, "icon": "heart", "pressed": !on, "action": does}),
        );
    }
    if !buttons.is_empty() {
        header.props.insert("actions".into(), buttons.into());
    }
}

/// The [`Action::App`] of a world's way back: the app goes to the place in the server the person came from
/// ([`witty_screens::way_back`]), or to its Home.
pub const LEAVE_WORLD: &str = "app:leaveWorld";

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
        "back" if from.leaves_world() => Action::App(LEAVE_WORLD),
        "back" => Action::Back,
        "overview" | "pause" => Action::Command {
            op: if from.kind == "pause" { PAUSE } else { OVERVIEW }.to_owned(),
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
    fn a_page_says_that_the_time_for_playing_is_over() {
        let page = serde_json::json!({"version": witty_screens::VERSION, "page": {"id": "home", "kind": "home", "title": "Home"},
            "root": {"type": "Page", "id": "page"}, "screenTime": {"message": "Good night."}});
        let document = parse(page.to_string().as_bytes()).expect("a page");
        let first = document.root.children.first().expect("a notice");
        assert_eq!((first.component.as_str(), first.props.text("title")), ("Notice", "Good night."));
    }

    /// Measures as the app's letters do: ten wide each, and the spaces a line ends in aren't counted, but those of a
    /// line that has nothing else are.
    struct Trimming;

    impl witty_scene::TextMeasure for Trimming {
        fn measure(&mut self, text: &str, _: &TextStyle, _: f32) -> witty_scene::TextSize {
            witty_scene::TextSize {
                width: Some(text.trim_end_matches(' ')).filter(|t| !t.is_empty()).unwrap_or(text).chars().count()
                    as f32
                    * 10.0,
                height: 20.0,
                lines: 1,
            }
        }
    }

    #[test]
    fn an_albums_header_likes_all_of_its_songs() {
        let row = |item: &str, op: &str| {
            serde_json::json!({"type": "ListItem", "id": item, "props": {"actions": [
                {"id": "like", "label": "Like", "action": {"type": "command", "op": op, "item": item}}]}})
        };
        let page = |first: &str| -> Node {
            serde_json::from_value(serde_json::json!({"type": "Page", "id": "p", "children": [
                {"type": "DetailHeader", "id": "h", "props": {"kind": "album", "itemId": "9"}},
                {"type": "List", "id": "l", "children": [row("1", first), row("2", "song.unlike")]}]}))
            .expect("a page")
        };
        let button = |root: &mut Node| {
            like_all(root);
            like_all(root);
            let buttons = root.children[0].props.array("actions").to_vec();
            assert_eq!(buttons.len(), 1);
            buttons[0].clone()
        };
        let some = button(&mut page("song.like"));
        assert_eq!(some["label"], "Like all");
        assert_eq!(some["action"]["params"], serde_json::json!({"items": ["1"], "on": true}));
        let every = button(&mut page("song.unlike"));
        assert_eq!(every["label"], "Liked");
        assert_eq!(every["action"]["params"], serde_json::json!({"items": ["1", "2"], "on": false}));
    }

    #[test]
    fn a_part_of_the_servers_name_keeps_the_space_it_ends_in() {
        use screens::TextMeasure as _;
        let style =
            screens::TextStyle { size: 20.0, line: 26.0, weight: 700, family: screens::Family::Display, italic: false };
        let wide = |text: &str| Measure(&mut Trimming).measure(text, &style, f32::INFINITY, 1).width;
        // The parts of a coloured name, measured one by one, are as wide together as the name is whole: the second
        // word begins a space after the first.
        assert_eq!(wide("Lantern "), 80.0);
        assert_eq!(wide("Lantern ") + wide("House"), wide("Lantern House"));
        assert_eq!(wide("Lantern") + wide(" ") + wide("House"), wide("Lantern House"));
        assert_eq!(wide("Lantern  "), 90.0);
        // Nothing else changes: no space at the end, nothing added; and text of several lines is left alone.
        assert_eq!(wide("Lantern"), 70.0);
        assert_eq!(wide(""), 0.0);
        assert_eq!(Measure(&mut Trimming).measure("Lantern ", &style, 200.0, 2).width, 70.0);
    }

    #[test]
    fn a_photos_card_opens_the_photo() {
        let card = |kind: &str| {
            let items = serde_json::json!({"version": 9, "section": "all", "items": [{"type": "Card", "id": "a",
                "props": {"kind": kind}, "action": {"type": "navigate", "to": "/item/12"}}]});
            let items = parse_items(items.to_string().as_bytes()).unwrap();
            items.items[0].action.as_ref().unwrap().to.clone()
        };
        assert_eq!(card("photo"), "/photo/12");
        assert_eq!(card("movie"), "/item/12");
    }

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
