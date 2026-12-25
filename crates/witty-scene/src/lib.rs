//! A screen as plain data: positioned boxes, text and pictures, with focus, actions and accessibility.
//!
//! Everything the app shows becomes a [`Scene`], whether it came from a server-driven page or is one of the app's own
//! screens. One painter draws it, so every platform looks the same, and the accessibility tree comes from the same
//! data, so what is drawn and what is spoken can't drift apart.
//!
//! Server-driven pages are laid out by WittyScreens; `witty-page` turns what it makes into a [`Scene`].

mod ease;
mod focus;
pub mod spatial;

pub use ease::{Ease, Forced};
pub use focus::{Direction, step, step_with};

use std::hash::{DefaultHasher, Hash, Hasher};

/// A rectangle in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn translated(&self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// The part both cover. Empty (no width or height) when they don't overlap.
    pub fn intersect(&self, other: &Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = (self.right().min(other.right()) - x).max(0.0);
        let h = (self.bottom().min(other.bottom()) - y).max(0.0);
        Self::new(x, y, w, h)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
}

/// A colour: red, green, blue and opacity, not premultiplied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const TRANSPARENT: Self = Self([0; 4]);

    /// Reads `#rgb`, `#rrggbb` and `#rrggbbaa`.
    pub fn parse(hex: &str) -> Option<Self> {
        let digits = hex.strip_prefix('#')?;
        if !digits.is_ascii() {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(digits.get(at..at + 2)?, 16).ok();
        match digits.len() {
            3 => {
                let nibble = |at: usize| Some(u8::from_str_radix(digits.get(at..=at)?, 16).ok()? * 17);
                Some(Self([nibble(0)?, nibble(1)?, nibble(2)?, 255]))
            }
            6 => Some(Self([byte(0)?, byte(2)?, byte(4)?, 255])),
            8 => Some(Self([byte(0)?, byte(2)?, byte(4)?, byte(6)?])),
            _ => None,
        }
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        let [r, g, b, a] = self.0;
        Self([r, g, b, (f32::from(a) * opacity.clamp(0.0, 1.0)).round() as u8])
    }
}

/// What the system covers at each edge of the window, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// The colours every screen of the app's own is drawn with. Names follow the server's theme tokens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    pub background: Rgba,
    pub card: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub danger: Rgba,
    pub focus: Rgba,
    /// How round the corners of a button are, in points: the theme's `button` shape.
    pub button: f32,
}

impl Theme {
    /// The corner of a button that high. Across a room every button is a pill, as on the web.
    pub fn button_radius(&self, height: f32, far: bool) -> f32 {
        if far { height / 2.0 } else { self.button.min(height / 2.0) }
    }
}

/// The least a pointer's target is across, in points.
pub const TARGET: f32 = 44.0;

/// Identifies a node across redraws. The same key always gives the same ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl NodeId {
    /// The window itself, in the accessibility tree.
    pub const ROOT: Self = Self(1);

    pub fn of(key: &str) -> Self {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        // 0 and 1 are taken: no node, and the root.
        Self(hasher.finish().max(2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Align {
    /// Left for left-to-right text, right for right-to-left.
    #[default]
    Start,
    Center,
    /// Whatever the text's own direction is.
    Left,
    Right,
}

/// Which letters a text is set in. What each one is, is the theme's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    /// What is read.
    #[default]
    Body,
    /// Headings.
    Display,
    /// Narrow letters, for more on a line: a guide's.
    Narrow,
    /// Letters all as wide as each other.
    Mono,
    /// Letters as a newspaper sets them.
    Serif,
    /// Letters a book brought, by the number they were lent under.
    Book(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    /// From one line to the next. 0 is what suits the size.
    pub line: f32,
    /// 100 to 900.
    pub weight: u16,
    /// Leaning letters.
    pub italic: bool,
    pub family: Family,
    pub color: Rgba,
    pub align: Align,
    /// Text past this many lines is cut, with an ellipsis.
    pub max_lines: usize,
}

impl TextStyle {
    pub const fn new(size: f32, color: Rgba) -> Self {
        Self {
            size,
            line: 0.0,
            weight: 400,
            italic: false,
            family: Family::Body,
            color,
            align: Align::Start,
            max_lines: 1,
        }
    }

    pub const fn bold(mut self) -> Self {
        self.weight = 700;
        self
    }

    pub const fn centered(mut self) -> Self {
        self.align = Align::Center;
        self
    }

    pub const fn lines(mut self, max: usize) -> Self {
        self.max_lines = max;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextSize {
    pub width: f32,
    pub height: f32,
    pub lines: u32,
}

/// Measures text for layout. The painter implements it with the fonts it draws with, so nothing is ever measured with
/// one font and drawn with another.
pub trait TextMeasure {
    fn measure(&mut self, text: &str, style: &TextStyle, max_width: f32) -> TextSize;
}

/// How a [`Fill::Glow`] goes from its middle (0) to its edge (1), and how much of its colour is there.
pub const GLOW_STOPS: [(f32, f32); 5] = [(0.0, 1.0), (0.25, 0.78), (0.5, 0.4), (0.75, 0.11), (1.0, 0.0)];

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Rgba),
    /// From the first colour at the top to the second at the bottom.
    Vertical(Rgba, Rgba),
    /// From the first colour at the start edge to the second at the end edge.
    Horizontal(Rgba, Rgba),
    /// A soft light: the colour in the middle, nothing at the edge of the oval the box holds.
    Glow(Rgba),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// Draws nothing. Used for groups and for nodes whose content is other nodes.
    None,
    Box {
        fill: Fill,
        radius: f32,
        border: Option<(f32, Rgba)>,
    },
    /// An outline, filled and with a line along it, half of which is inside. `path` is an SVG path in points from the
    /// corner of its box; a `Horizontal` fill always runs from left to right.
    Shape {
        path: String,
        fill: Fill,
        line: Option<(f32, Rgba)>,
    },
    Text {
        text: String,
        style: TextStyle,
    },
    /// A picture from the server. `placeholder` shows until it arrives, or if it never does.
    Image {
        url: String,
        /// Cropped to fill its box, or whole inside it.
        fill: bool,
        radius: f32,
        placeholder: Rgba,
    },
    /// One of the app's icons, by the catalogue's name.
    Icon {
        name: String,
        color: Rgba,
    },
    /// A QR code, dark on light so that every camera reads it.
    Code {
        text: String,
    },
    /// Where the video shows. The platform's player draws it under the scene, so this is cut out of everything below.
    Video,
    /// A picture the app makes as it goes, by the name of its slot (such as `visualizer.skyline`): the window asks the
    /// app for what goes there each time it draws. Nothing is drawn where the app has nothing.
    View {
        slot: String,
    },
}

/// What the name of a slot starts with when the app puts a view of the system's in the window there, rather than
/// drawing a picture: a module's web view, which sits over the window where the slot is.
pub const NATIVE: &str = "native:";

#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    /// Its place in reading order.
    pub order: u32,
    /// The row or grid it belongs to. A node with no group is a group of one.
    pub group: Option<String>,
}

/// When a node is drawn. Focus and the pointer move without a new scene: what they change is in it already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    #[default]
    Always,
    /// While the node named has focus, and focus shows.
    Focused(NodeId),
    Hovered(NodeId),
    Pressed(NodeId),
}

/// What a screen reader calls a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Group,
    Heading,
    Text,
    Button,
    Link,
    Image,
    TextField,
    /// A field for words to look for.
    SearchField,
    /// Something that is moved along a range: it has a [`Access::range`].
    Slider,
    /// A message that is told at once, because something went wrong.
    Alert,
    /// A message that is told when the screen reader is free: a result, or the state of something.
    Status,
    Main,
    List,
    ListItem,
    Tab,
    /// The strip the tabs are in.
    TabList,
    Toolbar,
    /// How far something is: it has a [`Access::range`].
    Progress,
    /// A group of links to the places in the app.
    Navigation,
    /// A clock.
    Timer,
    /// A box that is ticked or not: it has [`Access::checked`].
    Checkbox,
    /// A switch that is on or off: it has [`Access::checked`].
    Switch,
    /// One of several choices, of which one is chosen: it has [`Access::checked`].
    Radio,
    /// The choices of which one is chosen.
    RadioGroup,
    /// What opens a list of choices, and says which is chosen: its [`Access::value`] and [`Access::expanded`].
    ComboBox,
    /// A part of a page that is named, so that it can be jumped to.
    Region,
    /// Fields that are filled in and sent together.
    Form,
    /// A line of a table, such as a channel in a TV guide.
    Row,
    /// One place of a line of a table.
    Cell,
}

/// Whether something is ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    No,
    Yes,
    /// Some of what it holds is ticked, and some isn't.
    Mixed,
}

impl From<bool> for Checked {
    fn from(on: bool) -> Self {
        if on { Self::Yes } else { Self::No }
    }
}

/// How far something is along a range, as a slider or a progress bar tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub now: f64,
    /// How far an arrow key moves it, when it can be moved.
    pub step: Option<f64>,
}

impl Range {
    pub fn new(min: f64, max: f64, now: f64) -> Self {
        Self { min, max, now, step: None }
    }

    /// A percentage.
    pub fn percent(now: f64) -> Self {
        Self::new(0.0, 100.0, now)
    }
}

/// What a field takes, for the keyboard a phone or a TV puts on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Keyboard {
    /// Letters just as they are typed: nothing is suggested, and the keyboard learns nothing from it.
    #[default]
    Plain,
    /// Words of a language. The access's `value` is then what the field holds, as for the web and mail addresses.
    Words,
    Password,
    Number,
    /// Digits that are kept secret.
    Pin,
    Url,
    Email,
}

/// What the Return key of that keyboard says. What it does is the field's action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Enter {
    #[default]
    Done,
    Next,
    Go,
    Search,
    Send,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub role: Role,
    pub label: String,
    /// What a field holds, or how far a slider is, in words.
    pub value: Option<String>,
    /// How deep a heading is. 0 when it isn't said.
    pub level: u8,
    /// What it's inside, which comes before it in the scene.
    pub parent: Option<NodeId>,
    /// Its place in a list, from 1, and how long the whole list is.
    pub place: Option<(usize, usize)>,
    /// It is the current one: the menu entry of the page that is open, the tab that is shown.
    pub selected: bool,
    /// It opens a list or a drawer, and whether that is open now.
    pub expanded: Option<bool>,
    /// A checkbox, switch or radio button, and whether it is on.
    pub checked: Option<Checked>,
    /// It can be seen but not used now.
    pub disabled: bool,
    /// A slider or progress bar, and how far it is.
    pub range: Option<Range>,
    /// Kept from a screen reader: a picture for looks, or a part only a pointer presses, of something that is read
    /// as a whole.
    pub hidden: bool,
    /// For a field: what is typed in it, and what the Return key says.
    pub keyboard: Keyboard,
    pub enter: Enter,
}

impl Access {
    pub fn new(role: Role, label: impl Into<String>) -> Self {
        let (keyboard, enter) = match role {
            Role::SearchField => (Keyboard::Words, Enter::Search),
            _ => Default::default(),
        };
        Self {
            keyboard,
            enter,
            role,
            label: label.into(),
            value: None,
            level: 0,
            parent: None,
            place: None,
            selected: false,
            expanded: None,
            checked: None,
            disabled: false,
            range: None,
            hidden: false,
        }
    }

    /// What a screen reader is not told of.
    pub fn hidden() -> Self {
        Self { hidden: true, ..Self::new(Role::Group, "") }
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// What a field takes, and what the Return key says there.
    pub fn typing(mut self, keyboard: Keyboard, enter: Enter) -> Self {
        (self.keyboard, self.enter) = (keyboard, enter);
        self
    }

    pub fn checked(mut self, checked: impl Into<Checked>) -> Self {
        self.checked = Some(checked.into());
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn range(mut self, range: Range) -> Self {
        self.range = Some(range);
        self
    }

    pub fn inside(mut self, parent: NodeId) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn at(mut self, place: usize, of: usize) -> Self {
        self.place = Some((place, of));
        self
    }
}

impl Action {
    /// A command with nothing but its name and what it is about.
    pub fn command(op: impl Into<String>, item: impl Into<String>) -> Self {
        Action::Command {
            op: op.into(),
            item: item.into(),
            section: String::new(),
            params: String::new(),
            confirm: String::new(),
        }
    }
}

/// What happens when a node is activated. The app carries these out; the scene only names them.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Navigate(String),
    Play {
        item: String,
        resume: bool,
        /// The titles it is one of, in order, when the page offers it as a place in a list or an album ("play from
        /// here"): they become the queue, and this one plays. Empty: just this title.
        queue: Vec<String>,
        /// Where in `queue` it starts, when the page says (`params.start`). Without it, where the title is in it.
        start: Option<usize>,
    },
    Back,
    /// A command of the server's catalogue, or a module's (`<module>:<op>`). The app sends it to the server as it is.
    Command {
        op: String,
        item: String,
        /// The section of the page it sits in, when it sits in one.
        section: String,
        /// What the page declared for it, as a JSON object; empty when there is nothing.
        params: String,
        /// A question to ask before sending it; empty when it needs none.
        confirm: String,
    },
    /// A control of a page that the app changes itself: a field, a choice, a filter. The page knows what it is by the
    /// ID of its node and the part of it that was pressed.
    Control {
        node: String,
        part: String,
    },
    /// One of the app's own, by name.
    App(&'static str),
    /// A stop of the frame around the page, by its place in the frame's stops: the app asks the frame what it does.
    Frame(usize),
}

/// The shadow under what stands above the page: black, soft at its edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// How far down it falls, and how soft it is, in points.
    pub down: f32,
    pub blur: f32,
    /// How dark it is, 0 to 1.
    pub alpha: f32,
}

/// What is done to a node as it is drawn, besides its [`Paint`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// A picture is drawn in this one colour, as much of it as the picture has of its own: a logo that reads on any
    /// ground.
    pub tint: Option<Rgba>,
    /// A picture that fills its box is fitted inside it, on its placeholder's colour, when it isn't wide itself: its
    /// width is under 1.2 times its height. An upright cover in a wide card is never cut.
    pub whole: bool,
    pub shadow: Option<Shadow>,
    /// It stands for what is still coming, and fades in and out as the scene's [`Pulse`] says.
    pub pulses: bool,
    /// Which of the scene's [`Scene::turns`] it is turned by.
    pub turn: Option<usize>,
    /// It is a shade, seen only as much as its turn is aside.
    pub shades: bool,
}

/// What some nodes are turned by together, about a point: a cover that leans, or one of a cover flow.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turn {
    /// The point, in the coordinates of `scroller`'s content, and the scroller they are in.
    pub about: (f32, f32),
    pub scroller: Option<usize>,
    /// How far they lean, in degrees clockwise.
    pub tilt: f32,
    pub flow: Option<Flow>,
}

/// How a cover of a flow stands by how far it is from the middle of its row: it follows the row's offset, so moving the
/// row takes no new scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    /// One this far from the middle is all turned.
    pub every: f32,
    /// How much further out a turned one stands.
    pub apart: f32,
    /// How far it is turned, in degrees, and how large it is then.
    pub yaw: f32,
    pub size: f32,
    /// How far away the eye is, in points.
    pub eye: f32,
}

/// How what stands for something still coming fades in and out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    /// How long there and back takes, in milliseconds. 0: it stands still at `to`.
    pub ms: u32,
    /// How much of it is seen at the least and at the most, 0 to 1.
    pub from: f32,
    pub to: f32,
    /// What comes sooner than this many milliseconds shows nothing in its place at all.
    pub after_ms: u32,
}

impl Pulse {
    /// How much is seen this many milliseconds after the scene came, 0 to 1.
    pub fn seen(&self, at: f64) -> f32 {
        if at < f64::from(self.after_ms) {
            return 0.0;
        }
        if self.ms == 0 {
            return self.to;
        }
        let along = (at - f64::from(self.after_ms)) / f64::from(self.ms);
        let wave = 0.5 - 0.5 * (along.fract() * std::f64::consts::TAU).cos();
        self.from + (self.to - self.from) * wave as f32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    /// In the coordinates of `scroller`'s content, or the window's when there is none.
    pub rect: Rect,
    pub scroller: Option<usize>,
    pub paint: Paint,
    pub look: Look,
    pub when: When,
    pub focus: Option<Focus>,
    pub action: Option<Action>,
    pub access: Option<Access>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// A part of the screen that scrolls. `viewport` is in its parent's content coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Scroller {
    pub id: NodeId,
    pub parent: Option<usize>,
    pub viewport: Rect,
    pub axis: Axis,
    pub content: f32,
    pub offset: f32,
    /// How much room to keep around a focused node when scrolling to it.
    pub margin: f32,
    /// Read from the right: it starts at its right end, and the offset goes left.
    pub reversed: bool,
    /// The offsets this scene holds everything for. Past them it takes a new scene.
    pub covers: (f32, f32),
}

impl Scroller {
    fn max_offset(&self) -> f32 {
        let size = match self.axis {
            Axis::Horizontal => self.viewport.w,
            Axis::Vertical => self.viewport.h,
        };
        (self.content - size).max(0.0)
    }
}

/// How far above a keyboard the field is that is typed in, in points.
const ABOVE: f32 = 12.0;

/// Nothing is missing from the scene, wherever it's scrolled.
pub const EVERYTHING: (f32, f32) = (0.0, f32::INFINITY);

/// One whole screen. `nodes` are in the order they're painted and read.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The same for the same screen, so coming back to it finds focus where it was.
    pub id: NodeId,
    pub title: String,
    pub size: (f32, f32),
    pub background: Rgba,
    /// The ring around what has focus. `None` when the scene has nodes that show it.
    pub ring: Option<Rgba>,
    /// It is looked at from across a room: the ring is wider, and further from what it is around.
    pub far: bool,
    /// How much larger what has focus is drawn, with everything on it. 1 is as it is.
    pub lift: f32,
    pub nodes: Vec<Node>,
    pub scrollers: Vec<Scroller>,
    /// Where focus starts.
    pub default_focus: Option<NodeId>,
    /// Where focus goes now, whatever has it: something opened over the screen, or a page was opened from the menu.
    pub claim: Option<NodeId>,
    /// Text that is filled with colours running at an angle, across all of it that is beside each other.
    pub washes: Vec<Wash>,
    /// How arrows choose between places: the theme's `nav.weights`.
    pub weights: spatial::Weights,
    /// How the nodes that stand for what is still coming fade ([`Look::pulses`]). `None` when there are none.
    pub pulse: Option<Pulse>,
    /// What nodes are turned by ([`Look::turn`]).
    pub turns: Vec<Turn>,
}

/// Colours running at an angle across text of the `marker` colour: a gradient over letters that are drawn one by one.
#[derive(Clone, Debug, PartialEq)]
pub struct Wash {
    /// Red, green and blue of the text that gets it.
    pub marker: [u8; 3],
    /// In degrees: 90 runs from left to right, 180 from the top down.
    pub angle: f32,
    pub stops: Vec<Rgba>,
}

impl Scene {
    /// The areas the wash of this colour runs over: pieces of its text that touch or follow on a line are one.
    pub fn washed(&self, marker: [u8; 3]) -> Vec<(Option<usize>, Rect)> {
        let mut out: Vec<(Option<usize>, Rect)> = Vec::new();
        for node in &self.nodes {
            let Paint::Text { style, .. } = &node.paint else { continue };
            if style.color.0[..3] != marker {
                continue;
            }
            let r = node.rect;
            let near = out.iter_mut().find(|(scroller, a)| {
                *scroller == node.scroller
                    && r.y < a.y + a.h
                    && a.y < r.y + r.h
                    && r.x <= a.x + a.w + r.h
                    && a.x <= r.x + r.w + r.h
            });
            match near {
                Some((_, a)) => {
                    let (x, y) = (a.x.min(r.x), a.y.min(r.y));
                    let (right, bottom) = ((a.x + a.w).max(r.x + r.w), (a.y + a.h).max(r.y + r.h));
                    *a = Rect::new(x, y, right - x, bottom - y);
                }
                None => out.push((node.scroller, r)),
            }
        }
        out
    }
}

impl Scene {
    pub fn new(title: impl Into<String>, size: (f32, f32), theme: &Theme) -> Self {
        let title = title.into();
        Self {
            id: NodeId::of(&title),
            title,
            size,
            background: theme.background,
            ring: Some(theme.focus),
            far: false,
            lift: 1.0,
            washes: Vec::new(),
            nodes: Vec::new(),
            scrollers: Vec::new(),
            default_focus: None,
            claim: None,
            weights: spatial::WEIGHTS,
            pulse: None,
            turns: Vec::new(),
        }
    }

    /// Adds a node and gives it back, to set the rest of it.
    pub fn push(&mut self, key: &str, rect: Rect, scroller: Option<usize>, paint: Paint) -> &mut Node {
        self.nodes.push(Node {
            id: NodeId::of(key),
            rect,
            scroller,
            paint,
            look: Look::default(),
            when: When::Always,
            focus: None,
            action: None,
            access: None,
        });
        self.nodes.last_mut().expect("just pushed")
    }

    /// Draws another scene, made small, in a box of this one: to be looked at, with nothing in it to press or to read
    /// but `label`. What scrolls in it stands where it stood.
    pub fn embed(&mut self, key: &str, small: &Self, at: Rect, scroller: Option<usize>, label: &str) {
        let k = at.w / small.size.0.max(1.0);
        // Nothing of it is drawn past the box. A wheel turns what is around the box, so this one doesn't scroll down.
        self.scrollers.push(Scroller {
            id: NodeId::of(key),
            parent: scroller,
            viewport: at,
            axis: Axis::Horizontal,
            content: at.w,
            offset: 0.0,
            margin: 0.0,
            reversed: false,
            covers: EVERYTHING,
        });
        let inside = Some(self.scrollers.len() - 1);
        let ground = Paint::Box { fill: Fill::Solid(small.background), radius: 0.0, border: None };
        self.push(key, Rect::new(0.0, 0.0, at.w, at.h), inside, ground).access = Some(Access::new(Role::Image, label));
        for (number, node) in small.nodes.iter().enumerate() {
            let (rect, clip) = small.on_screen(node);
            let hidden = rect.intersect(&clip).is_empty() || node.when != When::Always;
            let paint = match &node.paint {
                _ if hidden => continue,
                Paint::None | Paint::Video | Paint::View { .. } => continue,
                Paint::Box { fill, radius, border } => Paint::Box {
                    fill: fill.clone(),
                    radius: radius * k,
                    border: border.map(|(width, colour)| (width * k, colour)),
                },
                Paint::Text { text, style } => {
                    let style = TextStyle { size: style.size * k, line: style.line * k, ..*style };
                    Paint::Text { text: text.clone(), style }
                }
                Paint::Image { url, fill, radius, placeholder } => {
                    let (url, fill, placeholder) = (url.clone(), *fill, *placeholder);
                    Paint::Image { url, fill, radius: radius * k, placeholder }
                }
                // A path is in points of its own, so it can't be made small here.
                Paint::Shape { .. } => continue,
                other => other.clone(),
            };
            let rect = Rect::new(rect.x * k, rect.y * k, rect.w * k, rect.h * k);
            let shadow = node.look.shadow.map(|s| Shadow { down: s.down * k, blur: s.blur * k, ..s });
            self.push(&format!("{key}/{number}"), rect, inside, paint).look =
                Look { shadow, pulses: false, turn: None, shades: false, ..node.look };
        }
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Where a scroller's content starts on the screen, and the part of the screen it may draw in.
    pub fn frame(&self, scroller: Option<usize>) -> ((f32, f32), Rect) {
        let Some(scroller) = scroller.and_then(|index| self.scrollers.get(index)) else {
            return ((0.0, 0.0), Rect::new(0.0, 0.0, self.size.0, self.size.1));
        };
        let ((x, y), clip) = self.frame(scroller.parent);
        let viewport = scroller.viewport.translated(x, y);
        let origin = match scroller.axis {
            Axis::Horizontal if scroller.reversed => (viewport.x + scroller.offset, viewport.y),
            Axis::Horizontal => (viewport.x - scroller.offset, viewport.y),
            Axis::Vertical => (viewport.x, viewport.y - scroller.offset),
        };
        (origin, viewport.intersect(&clip))
    }

    /// Where a node is on the screen, and the part of the screen it may draw in.
    pub fn on_screen(&self, node: &Node) -> (Rect, Rect) {
        let ((x, y), clip) = self.frame(node.scroller);
        (node.rect.translated(x, y), clip)
    }

    /// The topmost node at a point that does something.
    pub fn hit(&self, x: f32, y: f32) -> Option<&Node> {
        let under = self.nodes.iter().rev().find(|node| {
            let (rect, clip) = self.on_screen(node);
            node.action.is_some() && rect.intersect(&clip).contains(x, y)
        });
        // A small control takes a finger that lands just beside it: from it, or from a backdrop behind everything.
        let backdrop = under.is_none_or(|node| node.rect.w >= self.size.0 && node.rect.h >= self.size.1);
        match self.near(x, y, TARGET).filter(|_| backdrop) {
            Some(id) => self.node(id),
            None => under,
        }
    }

    /// Scrolls everything at a point by a distance in points. Returns whether anything moved.
    pub fn scroll_at(&mut self, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let mut moved = false;
        for (axis, delta) in [(Axis::Horizontal, dx), (Axis::Vertical, dy)] {
            let under = (0..self.scrollers.len())
                .rev()
                .find(|&index| self.scrollers[index].axis == axis && self.frame(Some(index)).1.contains(x, y));
            if let Some(index) = under {
                let scroller = &mut self.scrollers[index];
                let delta = if scroller.reversed { -delta } else { delta };
                let offset = (scroller.offset + delta).clamp(0.0, scroller.max_offset());
                moved |= offset != scroller.offset;
                scroller.offset = offset;
            }
        }
        moved
    }

    /// Moves a box that scrolls down by itself, such as a log, when focus is on it. Answers whether it moved: at its end
    /// focus goes on instead.
    pub fn scroll_box(&mut self, focused: NodeId, direction: Direction) -> bool {
        let by = match direction {
            Direction::Up => -1.0,
            Direction::Down => 1.0,
            _ => return false,
        };
        let whole = |scroller: &Scroller| scroller.id == focused && scroller.axis == Axis::Vertical;
        let Some(scroller) = self.scrollers.iter_mut().find(|scroller| whole(scroller)) else { return false };
        let to = (scroller.offset + by * scroller.viewport.h / 3.0).clamp(0.0, scroller.max_offset());
        let moved = (to - scroller.offset).abs() > 0.5;
        scroller.offset = to;
        moved
    }

    /// Scrolls as little as needed to show a node, with the scroller's margin around it.
    pub fn reveal(&mut self, id: NodeId) {
        let Some(node) = self.node(id) else { return };
        let (mut rect, mut next) = (node.rect, node.scroller);
        while let Some(index) = next.filter(|index| *index < self.scrollers.len()) {
            let scroller = &mut self.scrollers[index];
            let (start, end, size) = match scroller.axis {
                Axis::Horizontal if scroller.reversed => {
                    (scroller.viewport.w - rect.right(), scroller.viewport.w - rect.x, scroller.viewport.w)
                }
                Axis::Horizontal => (rect.x, rect.right(), scroller.viewport.w),
                Axis::Vertical => (rect.y, rect.bottom(), scroller.viewport.h),
            };
            let (low, high) = (end + scroller.margin - size, start - scroller.margin);
            // When it doesn't fit with its margins, its start matters more than its end.
            let offset = if high < low { high } else { scroller.offset.clamp(low, high) };
            scroller.offset = offset.clamp(0.0, scroller.max_offset());
            let (dx, dy) = match scroller.axis {
                Axis::Horizontal if scroller.reversed => (scroller.offset, 0.0),
                Axis::Horizontal => (-scroller.offset, 0.0),
                Axis::Vertical => (0.0, -scroller.offset),
            };
            rect = rect.translated(scroller.viewport.x + dx, scroller.viewport.y + dy);
            next = scroller.parent;
        }
    }

    /// Moves the whole screen up, as far as a keyboard over its foot needs for this node to be seen: `foot` is how much
    /// is covered, and nothing goes further up than that.
    pub fn clear_of(&mut self, id: NodeId, foot: f32) {
        let Some((rect, clip)) = self.node(id).map(|node| self.on_screen(node)) else { return };
        let seen = rect.intersect(&clip);
        if seen.is_empty() {
            return;
        }
        let up = (seen.bottom() + ABOVE - (self.size.1 - foot)).min(seen.y).clamp(0.0, foot);
        for node in self.nodes.iter_mut().filter(|node| node.scroller.is_none()) {
            node.rect.y -= up;
        }
        for scroller in self.scrollers.iter_mut().filter(|scroller| scroller.parent.is_none()) {
            scroller.viewport.y -= up;
        }
    }

    /// Whether a node of the scene before isn't in this one only because it's far from what's on the screen.
    pub fn outgrown_by(&self, id: NodeId, before: Option<&Self>) -> bool {
        let everything = self.scrollers.iter().all(|scroller| scroller.covers == EVERYTHING);
        !everything && before.is_some_and(|before| before.id == self.id && before.node(id).is_some())
    }

    /// Whether something has scrolled past what this scene holds.
    pub fn outgrown(&self) -> bool {
        self.scrollers.iter().any(|scroller| {
            let (from, to) = scroller.covers;
            scroller.offset < from || scroller.offset > to.max(from)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrolling() -> Scene {
        let mut scene = Scene::new("Test", (100.0, 100.0), &Theme::default());
        scene.scrollers.push(Scroller {
            id: NodeId::of("page"),
            parent: None,
            viewport: Rect::new(0.0, 0.0, 100.0, 100.0),
            axis: Axis::Vertical,
            content: 400.0,
            offset: 0.0,
            margin: 10.0,
            reversed: false,
            covers: EVERYTHING,
        });
        scene.scrollers.push(Scroller {
            id: NodeId::of("row"),
            parent: Some(0),
            viewport: Rect::new(0.0, 200.0, 100.0, 50.0),
            axis: Axis::Horizontal,
            content: 300.0,
            offset: 0.0,
            margin: 10.0,
            reversed: false,
            covers: EVERYTHING,
        });
        scene.push("far", Rect::new(220.0, 0.0, 50.0, 50.0), Some(1), Paint::None).action = Some(Action::Back);
        scene
    }

    #[test]
    fn colours_parse_and_bad_ones_do_not_panic() {
        assert_eq!(Rgba::parse("#fff"), Some(Rgba([255; 4])));
        assert_eq!(Rgba::parse("#00000080"), Some(Rgba([0, 0, 0, 128])));
        for bad in ["", "fff", "#ff", "#gggggg", "#é00000"] {
            assert_eq!(Rgba::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn revealing_a_node_scrolls_every_level_it_is_in() {
        let mut scene = scrolling();
        let id = NodeId::of("far");
        let mut reversed = scene.clone();
        reversed.scrollers[1].reversed = true;
        reversed.nodes[0].rect.x = -170.0;
        reversed.reveal(id);
        assert_eq!(reversed.scrollers[1].offset, 180.0);
        assert_eq!(reversed.on_screen(&reversed.nodes[0]).0, Rect::new(10.0, 40.0, 50.0, 50.0));

        assert!(scene.hit(50.0, 50.0).is_none());
        scene.reveal(id);
        assert_eq!((scene.scrollers[0].offset, scene.scrollers[1].offset), (160.0, 180.0));
        let (rect, clip) = scene.on_screen(scene.node(id).unwrap());
        assert_eq!(rect, Rect::new(40.0, 40.0, 50.0, 50.0));
        assert_eq!(rect.intersect(&clip), rect);
        assert_eq!(scene.hit(50.0, 50.0).map(|node| node.id), Some(id));
    }

    #[test]
    fn a_field_under_a_keyboard_comes_up_above_it() {
        let mut scene = scrolling();
        scene.push("field", Rect::new(0.0, 80.0, 50.0, 10.0), None, Paint::None);
        let id = NodeId::of("field");
        let (mut low, mut inside) = (scene.clone(), scene.clone());
        scene.clear_of(id, 5.0);
        assert_eq!(scene.node(id).unwrap().rect.y, 75.0);
        assert_eq!(scene.scrollers[0].viewport.y, -5.0);
        low.clear_of(id, 0.0);
        assert_eq!(low.node(id).unwrap().rect.y, 80.0);
        // One in a scroller goes up with it, once.
        let far = NodeId::of("far");
        inside.reveal(far);
        inside.clear_of(far, 60.0);
        assert_eq!(inside.on_screen(inside.node(far).unwrap()).0.y, 0.0);
    }

    #[test]
    fn a_scene_in_a_box_is_small_and_nothing_in_it_can_be_pressed() {
        let mut small = scrolling();
        small.reveal(NodeId::of("far"));
        small.push(
            "words",
            Rect::new(0.0, 170.0, 80.0, 20.0),
            Some(0),
            Paint::Text { text: "Hello".into(), style: TextStyle::new(16.0, Rgba::default()) },
        );
        small.push("away", Rect::new(0.0, 300.0, 80.0, 20.0), Some(0), Paint::Code { text: "far down".into() });
        let mut scene = Scene::new("Around", (200.0, 200.0), &Theme::default());
        scene.embed("box", &small, Rect::new(10.0, 20.0, 50.0, 50.0), None, "A small one");
        assert_eq!(scene.nodes.len(), 2, "the ground and the words");
        let (rect, clip) = scene.on_screen(&scene.nodes[1]);
        assert_eq!(rect, Rect::new(10.0, 25.0, 40.0, 10.0));
        assert_eq!(clip, Rect::new(10.0, 20.0, 50.0, 50.0));
        assert!(matches!(&scene.nodes[1].paint, Paint::Text { style, .. } if style.size == 8.0));
        assert!(scene.hit(20.0, 30.0).is_none());
        assert_eq!(scene.nodes.iter().filter(|node| node.access.is_some()).count(), 1);
    }

    #[test]
    fn a_box_with_focus_scrolls_until_its_end() {
        let mut scene = scrolling();
        let page = NodeId::of("page");
        assert!(scene.scroll_box(page, Direction::Down));
        assert!(!scene.scroll_box(page, Direction::Right));
        assert!(!scene.scroll_box(NodeId::of("row"), Direction::Down));
        while scene.scroll_box(page, Direction::Down) {}
        assert_eq!(scene.scrollers[0].offset, 300.0);
    }

    #[test]
    fn a_pulse_waits_and_then_goes_there_and_back() {
        let pulse = Pulse { ms: 1000, from: 0.4, to: 1.0, after_ms: 200 };
        assert_eq!((pulse.seen(100.0), pulse.seen(200.0)), (0.0, 0.4));
        assert!((pulse.seen(700.0) - 1.0).abs() < 0.001);
        assert_eq!(Pulse { ms: 0, ..pulse }.seen(300.0), 1.0);
    }

    #[test]
    fn scrolling_stops_at_the_ends() {
        let mut scene = scrolling();
        assert!(scene.scroll_at(50.0, 50.0, 0.0, 9999.0));
        assert_eq!(scene.scrollers[0].offset, 300.0);
        assert!(!scene.scroll_at(50.0, 50.0, 0.0, 1.0));
    }
}
