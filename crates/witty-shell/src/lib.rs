//! Puts an [`App`]'s scenes in a window, on every system.
//!
//! The shell turns keys, remotes, touch and screen readers into the same few events, moves focus, scrolls, and draws
//! **only when something changed**: an app that sits still costs nothing.

mod access;
#[cfg(target_os = "android")]
mod activity;
// On a Mac only a controller's light and movement are the framework's: the rest is read as on other computers.
#[cfg(target_os = "android")]
mod android_pads;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos"))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod apple_pads;
#[cfg(target_vendor = "apple")]
mod bright;
mod clock;
mod comfort;
mod draw;
#[cfg(vega)]
mod draw_host;
mod drops;
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
mod frame;
mod geometry;
mod hands;
#[cfg(vega)]
pub mod host;
#[cfg(not(vega))]
pub mod hosted;
#[cfg(any(target_os = "android", test))]
mod key_pads;
mod keys;
#[cfg(target_os = "macos")]
mod links;
mod opening;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod pads;
#[cfg(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "ios",
    target_os = "tvos",
    target_os = "android"
))]
mod power;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod presses;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod scenes;
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", not(vega)), target_os = "freebsd"))]
mod single;
pub mod speech;
pub mod system;
#[cfg(any(target_os = "android", test))]
mod typing;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod uikit_input;
mod window;

use std::path::PathBuf;
use std::time::Instant;

use witty_paint::{Handles, Pictures, Text, Video, Views};
use witty_scene::{Action, Direction, Insets, NodeId, Rect, Scene};

pub use access::{announcer, said, tree, unnamed};
pub use clock::local_time;
pub use comfort::{Comfort, MOST_TEXT};
pub use geometry::Geometry;
pub use hands::{GamePads, Held, Input, MOUSE, Phase, Rumble, Sense};
#[cfg(vega)]
pub use host::Host;
#[cfg(not(vega))]
pub use hosted::Hosted;
pub use keys::{Key, NamedKey};

/// The maker whose controllers confirm with the button on the right.
#[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "android"))]
pub(crate) const RIGHT_CONFIRMS: u16 = 0x057e;

static SWAPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The person wants a controller's confirm and back buttons the other way round from how they would be.
pub fn swap_confirm(swapped: bool) {
    SWAPPED.store(swapped, std::sync::atomic::Ordering::Relaxed);
}

pub fn confirm_swapped() -> bool {
    SWAPPED.load(std::sync::atomic::Ordering::Relaxed)
}
pub use opening::{address, arguments, on_open, opened};
pub use raw_window_handle::RawWindowHandle;
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", not(vega)), target_os = "freebsd"))]
pub use single::handed_over;
pub use window::{Options, Waker, run};
#[cfg(target_os = "android")]
pub use winit::platform::android::activity::AndroidApp;

/// The window, as an app needs to know it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// In points.
    pub size: (f32, f32),
    /// Pixels per point.
    pub scale: f32,
    /// What the system covers at each edge.
    pub insets: Insets,
    /// A television, watched from across the room. Every TV is 1296 points high, so all of them look the same.
    pub tv: bool,
    /// What the person asked of the system to make the screen easier on them.
    pub comfort: Comfort,
}

/// What someone points and presses with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pointer {
    /// A mouse or a trackpad.
    Mouse,
    /// A finger.
    Touch,
    /// A pen, on the screen or on a tablet beside it.
    Pen,
}

/// A view the app puts in the window itself, such as a module's web view, where the scene has a slot for it (a
/// `Paint::View` whose name starts with [`witty_scene::NATIVE`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// The slot's name.
    pub slot: String,
    /// Where it is in the window, in points, scrolled as the scene is.
    pub rect: Rect,
    /// What of it can be seen: the window, or the scroller it is in.
    pub clip: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The Back button, Escape, or a remote's Menu button.
    Back,
    PlayPause,
    /// Someone asked to arrange the page: C on a keyboard, or Menu or Options held down on a remote.
    Customise,
    /// What can be done with this, which the event names: a right click or a finger held on it, or with focus on it the
    /// Menu key, Shift and F10, a remote's Menu button held down or a controller's Options button. A key or button the app
    /// doesn't take for this is what it was without it.
    Context(NodeId),
    /// Delete or Backspace, with focus on this, which isn't a field. What the app doesn't take comes as [`Event::Key`].
    Remove(NodeId),
    /// A finger swiped along this, from right to left, where nothing scrolled that way. What the app doesn't take comes as
    /// [`Event::Right`].
    Swiped(NodeId),
    /// A direction nothing on the screen took, such as left in the player. A screen reader's Decrement on a slider is
    /// this, and its Increment is [`Event::Right`]: the same steps as the keys.
    Left,
    Right,
    Up,
    Down,
    /// Typed into the field that has focus, which this names.
    Type(NodeId, String),
    /// The last character of the field that has focus goes away.
    Erase(NodeId),
    /// A screen reader set a slider, which this names, to a number of its own range.
    SetValue(NodeId, f64),
    /// The app is going out of sight, and may be ended there without another word. On a computer: nothing of its window
    /// can be seen.
    Hidden,
    Shown,
    /// Files or folders are being dragged over the window, this many of them. An app that wants them takes this; when it
    /// doesn't, the system shows that they can't be dropped here, and neither of the next two comes. Never on a phone or
    /// TV.
    FilesOver(usize),
    /// The files that were over the window went away without being dropped.
    FilesLeft,
    /// The files that were over the window were dropped on it. Folders come as themselves, not as what is in them.
    FilesDropped(Vec<PathBuf>),
    /// The system opened the app with these files or folders: from its file manager, or on the command line it was
    /// started with. It comes once there is a window, and again whenever more are opened while the app runs, and the
    /// window comes to the front for an app that takes it. What an app doesn't take goes to [`on_open`].
    FilesOpened(Vec<PathBuf>),
    /// OK was pressed on this field, which has nothing typed into it yet, on a television or with a controller in hand:
    /// the app may put a keyboard on the screen for it. When it doesn't take it, the system's comes, where it has one.
    Typing(NodeId),
    /// A button of a game controller. The triggers page the screen, and the right stick goes to its top, when the app
    /// doesn't take them.
    Button(Button),
    /// A key the shell has no event for. A key held down repeats it. Anything pressed with the platform's command key
    /// (`ctrl` is Control, and on a Mac Command too) always comes here, and so does every key the shell would take for itself when
    /// [`Options::own_keys`] is set. Text for a field with focus is [`Event::Type`] instead.
    Key {
        key: Key,
        ctrl: bool,
        shift: bool,
        alt: bool,
    },
}

/// A button of a game controller that isn't a key of a remote, by what it is for everywhere but in the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    /// The left of the four: what can be done with this.
    Options,
    /// The top of the four.
    Search,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    /// Start.
    Menu,
    /// The right stick, pressed in.
    RightStick,
}

impl Button {
    /// The key of a page it is (`witty_screens::Document::key_action`). The triggers and the stick are the app's.
    pub fn page_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Options => "x",
            Self::Search => "y",
            Self::LeftBumper => "l1",
            Self::RightBumper => "r1",
            Self::Menu => "start",
            Self::LeftTrigger | Self::RightTrigger | Self::RightStick => return None,
        })
    }
}

/// What a person has in hand, by what they used last: the keys an app names on the screen are that one's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Hand {
    /// A mouse or a finger.
    #[default]
    Pointer,
    Keyboard,
    Remote,
    Pad(Pad),
}

/// What is printed on a controller's four buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pad {
    /// A at the bottom confirms, B at the right goes back; X at the left, Y at the top.
    #[default]
    Letters,
    /// A at the right confirms, B at the bottom goes back; Y at the left, X at the top.
    Crossed,
    /// A cross, a circle, a square and a triangle.
    Shapes,
}

/// What a field takes, for the system's keyboard: what it offers to fill in, and whether it hides what is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FieldHint {
    #[default]
    Text,
    Search,
    Username,
    Password,
    NewPassword,
    /// Digits that are hidden.
    Pin,
    /// Something hidden that is none of these.
    Secret,
    /// A code that works once, such as two-step sign-in's.
    OneTimeCode,
    Email,
    Url,
}

impl FieldHint {
    pub fn secret(self) -> bool {
        matches!(self, Self::Password | Self::NewPassword | Self::Pin | Self::Secret)
    }

    /// What a field is by its role, its label and how it says what it holds, in English. An app that knows better
    /// says so with [`App::field_hint`].
    pub fn of(scene: &Scene, field: NodeId) -> Self {
        let Some(access) = scene.node(field).and_then(|node| node.access.as_ref()) else { return Self::Text };
        if access.role == witty_scene::Role::SearchField {
            return Self::Search;
        }
        let label = access.label.to_lowercase();
        let word = |one: &str| label.split(|c: char| !c.is_alphanumeric()).any(|word| word == one);
        let password = |label: &str| label.to_lowercase().contains("password");
        if password(&label) {
            let new = word("new") || word("repeat");
            return if new { Self::NewPassword } else { Self::Password };
        }
        if word("pin") {
            return Self::Pin;
        }
        if word("code") {
            return Self::OneTimeCode;
        }
        if access.value.as_deref().and_then(hidden_count).is_some() {
            return Self::Secret;
        }
        if word("email") {
            return Self::Email;
        }
        if word("url") || (word("address") && !word("ip")) {
            return Self::Url;
        }
        // A name beside a password is who signs in.
        let signs_in =
            || scene.nodes.iter().any(|node| node.access.as_ref().is_some_and(|other| password(&other.label)));
        if (word("name") || word("username")) && signs_in() {
            return Self::Username;
        }
        Self::Text
    }
}

/// How many characters a hidden field says it holds ("6 characters").
pub(crate) fn hidden_count(value: &str) -> Option<usize> {
    value.strip_suffix(" characters").or_else(|| value.strip_suffix(" character"))?.parse().ok()
}

/// What an app may ask of the shell.
#[derive(Debug, Default)]
pub struct Ask {
    pub(crate) layout: bool,
    pub(crate) redraw: bool,
    pub(crate) quit: bool,
    pub(crate) focus: Option<NodeId>,
    pub(crate) announce: Option<String>,
    pub(crate) fullscreen: Option<bool>,
    pub(crate) dark: Option<(bool, [witty_scene::Rgba; 3])>,
    pub(crate) title: Option<String>,
    pub(crate) link: Option<String>,
    pub(crate) copy: Option<String>,
    pub(crate) press: Vec<NamedKey>,
    pub(crate) rumble: Vec<Rumble>,
    pub(crate) sense: Option<Sense>,
    pub(crate) keyboard: bool,
    pub(crate) front: bool,
    pub(crate) shown: Option<bool>,
    pub(crate) small: Option<bool>,
    pub(crate) frame: Option<FrameDo>,
    pub(crate) paste: bool,
    pub(crate) haptic: bool,
}

/// What a title bar the app draws itself asks of its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameDo {
    /// Moves the window with the mouse button that is down, until it is let go.
    Drag,
    Minimize,
    /// As large as the screen, or as it was.
    ToggleMaximize,
    /// As the system's close button does.
    Close,
}

impl Ask {
    /// Something changed: ask for the scene again, and draw it.
    pub fn refresh(&mut self) {
        self.layout = true;
    }

    /// Only a picture arrived, or a frame of the film: draw the same scene again.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Moves focus. It's taken after the next scene, so it may be a node that scene will have.
    pub fn focus(&mut self, id: NodeId) {
        self.focus = Some(id);
    }

    /// Says something to people who can't see the screen, without moving focus: a toast, a result, a change that
    /// happened by itself. Said politely, so it waits for what the screen reader is saying.
    pub fn announce(&mut self, words: impl Into<String>) {
        self.announce = Some(words.into());
    }

    /// Draws the window's own title bar dark or light, to go with what is in it, and where the system lets an app say
    /// so, in these colours: the bar's, its words' and the window's edge.
    pub fn dark_window(&mut self, dark: bool, colours: [witty_scene::Rgba; 3]) {
        self.dark = Some((dark, colours));
    }

    /// Makes the window fill the screen it is on, without a border, or puts it back. Does nothing on a phone or TV,
    /// which are always full.
    pub fn fullscreen(&mut self, on: bool) {
        self.fullscreen = Some(on);
    }

    /// Names the window, in its title bar and in the list of windows. Does nothing where windows have no title.
    pub fn title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Opens a web address in the system's browser ([`system::can_open`] says whether there is one).
    pub fn open_link(&mut self, url: impl Into<String>) {
        self.link = Some(url.into());
    }

    /// Puts words on the system's clipboard ([`system::can_copy`] says whether there is one).
    pub fn copy(&mut self, words: impl Into<String>) {
        self.copy = Some(words.into());
    }

    /// Presses a key as if it was pressed on this device's keyboard: a remote on another device did. It goes to what has
    /// focus once the app is done.
    pub fn press(&mut self, key: NamedKey) {
        self.press.push(key);
    }

    /// Says what is wanted of controllers besides their buttons, until it is said again. Only some systems can.
    pub fn sense(&mut self, sense: Sense) {
        self.sense = Some(sense);
    }

    /// Shakes a controller, where the system can.
    pub fn rumble(&mut self, rumble: Rumble) {
        self.rumble.push(rumble);
    }

    /// A short tap felt under the finger, for a button drawn on the screen. Only an iPhone can.
    pub fn haptic(&mut self) {
        self.haptic = true;
    }

    /// Brings up the system's own keyboard, which may listen too, for the field [`App::types_into`] names. Does nothing
    /// where the system has none ([`system::has_keyboard`]).
    pub fn keyboard(&mut self) {
        self.keyboard = true;
    }

    pub fn quit(&mut self) {
        self.quit = true;
    }

    /// Brings the window to the front, from behind others, from the dock or the tray. Does nothing on a phone or TV.
    pub fn front(&mut self) {
        self.front = true;
    }

    /// Takes the window off the desktop, or puts it back: for an app that goes on in the tray.
    pub fn show_window(&mut self, on: bool) {
        self.shown = Some(on);
    }

    /// Makes the window a small one in a corner of the screen that stays over the others, or puts it back as it was:
    /// picture in picture on a computer. Phones have their own.
    pub fn small_window(&mut self, on: bool) {
        self.small = Some(on);
    }

    /// Asks the window for what its own title bar was pressed for. Does nothing on a phone or TV.
    pub fn frame(&mut self, what: FrameDo) {
        self.frame = Some(what);
    }

    /// Types what is on the clipboard into the field that has focus, as Control or Command with V does.
    pub fn paste(&mut self) {
        self.paste = true;
    }

    /// What the app asked of its window's frame, which a test of an app can read.
    pub fn framing(&self) -> Option<FrameDo> {
        self.frame
    }

    /// The address the app asked to open, which a test of an app can read.
    pub fn linking(&self) -> Option<&str> {
        self.link.as_deref()
    }

    /// The words the app asked to copy, which a test of an app can read.
    pub fn copying(&self) -> Option<&str> {
        self.copy.as_deref()
    }

    /// What the app asked to have said, which a test of an app can read.
    pub fn announcing(&self) -> Option<&str> {
        self.announce.as_deref()
    }

    /// The keys the app asked to have pressed, which a test of an app can read.
    pub fn pressing(&self) -> &[NamedKey] {
        &self.press
    }

    /// Where the app asked focus to go, which a test of an app can read.
    pub fn focusing(&self) -> Option<NodeId> {
        self.focus
    }
}

pub trait App {
    /// The whole screen as it is now. Called when the window or the app changed, or when someone scrolled past what the
    /// last scene holds; never to redraw the same thing. `before` is the scene on the screen, and how far it's scrolled.
    fn scene(&mut self, viewport: &Viewport, before: Option<&Scene>, text: &mut Text) -> Scene;

    /// Where focus goes from a node. `None` leaves it to the shell, which follows the scene's focus order.
    fn next(&self, _scene: &Scene, _from: NodeId, _direction: Direction) -> Option<NodeId> {
        None
    }

    /// Whether typing a letter at a node jumps in the list it is in, so the window keeps none for itself.
    fn long_list(&self, _id: NodeId) -> bool {
        false
    }

    /// Left was held down where there is nothing further left. `true` when the app did something with that.
    fn held_left(&mut self, _from: NodeId, _ask: &mut Ask) -> bool {
        false
    }

    /// Whether an arrow is the app's own at a node, and moves no focus: it comes as [`Event::Left`] and the like.
    fn keeps(&self, _scene: &Scene, _from: NodeId, _direction: Direction) -> bool {
        false
    }

    /// The field that takes what is typed on a keyboard while no field has focus, such as a search's: `words` is what
    /// was typed, and empty for Backspace. `None` leaves the keys what they are, so that Space presses what has focus.
    fn types_into(&self, _focused: Option<NodeId>, _words: &str) -> Option<NodeId> {
        None
    }

    /// Someone clicked or tapped a node at this place, in points of the window. `true` when the app took the press for
    /// what is there, so the node's action isn't done.
    fn pointed(&mut self, _id: NodeId, _x: f32, _y: f32, _ask: &mut Ask) -> bool {
        false
    }

    /// Focus has moved to a node, however it got there. `true` when the screen changes with it, such as a menu that
    /// opens, so the scene is asked for again.
    fn focused(&mut self, _scene: &Scene, _id: NodeId) -> bool {
        false
    }

    /// The pointer is on a node, or on none. `true` when the screen changes with it.
    fn hovered(&mut self, _scene: &Scene, _id: Option<NodeId>) -> bool {
        false
    }

    /// Puts what the app has over every screen on the one [`App::scene`] just made.
    fn dress(&mut self, scene: Scene, _viewport: &Viewport, _before: Option<&Scene>, _text: &mut Text) -> Scene {
        scene
    }

    /// Whether something can be done with a node besides pressing it, so that OK held down on it asks what
    /// ([`Event::Context`]) and OK pressed waits to be let go.
    fn offers(&self, _id: NodeId) -> bool {
        false
    }

    /// Whether the page on screen has a use of its own for a button of a controller, so that it is told of it before
    /// the button does what it usually does.
    fn uses_button(&self, _button: Button) -> bool {
        false
    }

    /// Another kind of thing is in someone's hand than before. `true` when the screen changes with it.
    fn in_hand(&mut self, _hand: Hand) -> bool {
        false
    }

    /// How tall the title bar is that the app draws itself, in points, and 0 when it has none or it is out of the way.
    /// The window's top inset has it, so that screens stand below it. See [`Options::own_frame`].
    fn title_bar(&self) -> f32 {
        0.0
    }

    /// Scrolls a scene so a node is in sight. The app may know better than the scene's margins do.
    fn reveal(&self, scene: &mut Scene, id: NodeId) {
        scene.reveal(id);
    }

    /// Something scrolled, or focus moved to what scrolled it. `true` when the screen changes with it, such as a bar that
    /// takes a surface once the page is under it.
    fn scrolled(&mut self, _scene: &Scene) -> bool {
        false
    }

    /// A press begins, with this. It comes before anything else the press leads to, and what it says holds until the
    /// next one: a double tap can tell a finger from a mouse.
    fn pressed_with(&mut self, _pointer: Pointer) {}

    /// A finger moved over what scrolls nowhere, by this much in points, since the last call. `true` when the app took
    /// it (a picture that pans); what it doesn't take adds up to a swipe, which comes as [`Event::Left`] or
    /// [`Event::Right`] when the finger lifts.
    fn dragged(&mut self, _dx: f32, _dy: f32, _ask: &mut Ask) -> bool {
        false
    }

    /// Two fingers moved apart or together around this place, in points of the window: `by` is how many times as far
    /// apart they are as at the last call. A trackpad's pinch comes here too, and the wheel with Control held.
    fn pinched(&mut self, _by: f32, _x: f32, _y: f32, _ask: &mut Ask) -> bool {
        false
    }

    /// The wheel turned over what scrolls nowhere, by this much in points (down and right are more than 0).
    fn wheeled(&mut self, _dx: f32, _dy: f32, _ask: &mut Ask) -> bool {
        false
    }

    /// Where a finger is held, or a mouse's right button was pressed: [`Event::Context`] follows for what is there.
    fn pointing(&mut self, _x: f32, _y: f32) {}

    /// Whether a mouse that is held down and moved drags what is on the screen as a finger does.
    fn pans(&self) -> bool {
        false
    }

    /// Someone closes the window. `false`: the app goes on without it, and has asked for it to be hidden.
    fn may_close(&mut self, _ask: &mut Ask) -> bool {
        true
    }

    /// Whether a press on this node holds on to it, such as the knob of a bar: until it is let go, where the finger or
    /// the mouse is comes to [`App::grabbed`], and nothing scrolls and no action is done.
    fn grabs(&self, _scene: &Scene, _id: NodeId) -> bool {
        false
    }

    /// What was pressed and held on to is at this place of the window now. `done` once it is let go.
    fn grabbed(&mut self, _id: NodeId, _x: f32, _y: f32, _done: bool, _ask: &mut Ask) {}

    /// How hard what [`App::grabbed`] tells of next is pressed, from 0 to 1. `None`: a mouse, or a screen that doesn't
    /// feel it.
    fn pressed_by(&mut self, _force: Option<f32>) {}

    /// The mouse moved over the window.
    fn stirred(&mut self, _ask: &mut Ask) {}

    /// Whether there is nothing but a picture to look at, so the mouse pointer and the system's own bars go away.
    fn bare(&self) -> bool {
        false
    }

    /// Where the views the app puts in the window are, on every frame that has any, and once more with none when the
    /// last of them has gone. Called only when something is there or was, so a screen without them costs nothing.
    fn placed(&mut self, _views: &[Placed]) {}

    fn pictures(&mut self) -> &mut Pictures;

    /// What the window draws from: the pictures, and the film's newest frame when an engine draws into memory.
    fn sources(&mut self) -> (&mut Pictures, Option<Video<'_>>) {
        (self.pictures(), None)
    }

    /// What the app draws itself into the slots of the scene (see `Paint::View`), asked on every frame. `gpu` is there
    /// when the window draws with a GPU, and the app may make textures with it; without it, only plain shapes show.
    fn views(&mut self, _gpu: Option<&Handles>, _views: &mut Views) {}

    /// A picture is on the screen, or nearly, at this many pixels. Called on every frame it's there for, so an app knows
    /// what to fetch first and what it can let go.
    fn showing(&mut self, _url: &str, _width: u32, _height: u32) {}

    /// Someone pressed, tapped or asked a screen reader for something.
    fn act(&mut self, action: Action, ask: &mut Ask);

    /// Returns whether the app took it. What it doesn't take, the shell may use.
    fn event(&mut self, event: Event, ask: &mut Ask) -> bool;

    /// Whether a game is played now, which takes keys, fingers and controllers as they are ([`App::played`]).
    fn plays(&self) -> bool {
        false
    }

    /// While a game is on screen, its menu included: what it wants of the system's controllers. Their buttons then do
    /// nothing of the system's own.
    fn game_pads(&self) -> Option<GamePads> {
        None
    }

    /// Something the hands did, while [`App::plays`]. `true` when the app took it; otherwise it is what it is everywhere
    /// else.
    fn played(&mut self, _input: Input, _ask: &mut Ask) -> bool {
        false
    }

    /// Whether [`Event::Back`] would do something now. When it wouldn't, Back leaves the app, as the system wants.
    /// Whether a field is typed in just as it is: no capitals put in by a phone's keyboard, as for a search.
    fn plain_typing(&self, _field: NodeId) -> bool {
        false
    }

    /// What a field takes, for the system's keyboard on a phone, a tablet or an Apple TV.
    fn field_hint(&self, scene: &Scene, field: NodeId) -> FieldHint {
        FieldHint::of(scene, field)
    }

    fn goes_back(&self) -> bool;

    /// Another thread called [`Waker::wake`], or the time from [`App::alarm`] has come.
    fn wake(&mut self, ask: &mut Ask);

    /// When to call [`App::wake`] next, if nothing else happens. `None` lets the app sleep.
    fn alarm(&self) -> Option<Instant> {
        None
    }

    /// The window is about to close, with the place it had in the desktop, for an app that wants it back there next time
    /// (see [`Options`]). Called once, on a window that closes by itself or because the app quit. Not called on a
    /// phone or TV, where the system ends an app without asking.
    fn closing(&mut self, _geometry: &Geometry) {}

    /// Whether a computer is used as a television: its screen is then laid out as one. A TV always is.
    fn television(&self) -> bool {
        false
    }

    /// The window is there, and video can be put under it. Called again if the system makes a new one.
    fn attach(&mut self, _window: RawWindowHandle) {}
}
