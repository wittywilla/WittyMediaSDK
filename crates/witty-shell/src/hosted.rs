//! An [`App`] with no window: for a host that has a screen, a pointer and a frame loop of its own, such as a headset,
//! where the app is a panel in a room.
//!
//! It turns what the host's pointer, keys and controllers do into the same events a window's shell does, moves focus,
//! scrolls, and knows when there is something new to draw. The host says how large the panel is, asks
//! [`Hosted::needs_drawing`] before each frame, and gives a texture to draw on.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use wgpu::{CommandEncoder, Device, Queue, TextureView};
use witty_paint::{Gpu, Handles, Marks, Text, Views};
use witty_scene::{Action, Axis, Direction, Node, NodeId, Paint, Rect, Role, Scene, When};

use crate::{App, Ask, Button, Event, Hand, Input, Key, NamedKey, Pointer, Rumble, Viewport, Waker};

/// How far a held pointer moves before it scrolls and isn't a press, in points: more than for a finger on glass, as a ray
/// shakes a little with the hand.
const SLOP: f32 = 22.0;
/// How far a ray goes before the app is told that the pointer moved, in points, so that a hand held still counts as still.
const STIR: f32 = 14.0;
const HOLD: Duration = Duration::from_millis(550);
const PAGE: f32 = 0.85;
const NUDGE: f32 = 0.3;
const SWIPE: f32 = 64.0;
const PULSE: Duration = Duration::from_millis(50);

/// What only the host can do for the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Quit,
    /// The app asks for the keyboard, for the field that has focus.
    Keyboard,
    Shake(Rumble),
    /// For people who can't see the screen.
    Say(String),
}

/// The keys held down with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// The text field that has focus, for the keyboard a host shows for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub id: NodeId,
    pub label: String,
    /// What is typed, as a screen reader would have it: a password's is dots.
    pub value: String,
    pub search: bool,
    pub plain: bool,
}

struct Press {
    start: (f32, f32),
    last: (f32, f32),
    scrolls: bool,
    scrolling: bool,
    loose: (f32, f32),
    on: Option<NodeId>,
    grabbed: bool,
    held_at: Option<Instant>,
}

pub struct Hosted<A: App> {
    app: A,
    woken: Arc<AtomicBool>,
    viewport: Viewport,
    text: Text,
    views: Views,
    scene: Option<Scene>,
    places: HashMap<NodeId, NodeId>,
    rows: HashMap<(NodeId, String), NodeId>,
    hovered: Option<NodeId>,
    focused: Option<NodeId>,
    ok: Option<(NodeId, Instant)>,
    hand: Hand,
    typed_here: bool,
    ring: bool,
    pointer: Option<(f32, f32)>,
    stirred: (f32, f32),
    press: Option<Press>,
    layout: bool,
    dirty: bool,
    pulsing: Option<(NodeId, Instant)>,
    pulse_due: Option<Instant>,
    had_placed: bool,
    wishes: Vec<Wish>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pads: crate::pads::Pads,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    arrow: Option<(NamedKey, Instant)>,
}

fn is_field(node: &Node) -> bool {
    node.access.as_ref().is_some_and(|access| matches!(access.role, Role::TextField | Role::SearchField))
}

/// Gives the system's calls (the clipboard, links, the network) the activity they are made through. A window does it by
/// itself; a host without one does it once, before it makes the app.
#[cfg(target_os = "android")]
pub fn started(android: crate::AndroidApp) {
    crate::system::started(android);
}

/// What a key of the host's own window is, for [`Hosted::key`]. `None` for what has no name here.
pub fn key_of(key: &winit::keyboard::Key) -> Option<Key> {
    crate::keys::key_of(key)
}

impl<A: App> Hosted<A> {
    /// `wake` is called, from any thread, when the app wants [`Hosted::tick`] soon.
    pub fn new(viewport: Viewport, wake: impl Fn() + Send + Sync + 'static, make: impl FnOnce(Waker) -> A) -> Self {
        let woken = Arc::new(AtomicBool::new(true));
        let waker = Waker::new({
            let woken = woken.clone();
            move || {
                woken.store(true, Ordering::Release);
                wake();
            }
        });
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let pads = {
            let mut pads = crate::pads::Pads::default();
            pads.focus(true, &waker);
            pads
        };
        Self {
            app: make(waker),
            woken,
            viewport,
            text: Text::default(),
            views: Views::default(),
            scene: None,
            places: HashMap::new(),
            rows: HashMap::new(),
            hovered: None,
            focused: None,
            ok: None,
            hand: Hand::Pointer,
            typed_here: false,
            ring: false,
            pointer: None,
            stirred: (f32::MIN, f32::MIN),
            press: None,
            layout: true,
            dirty: true,
            pulsing: None,
            pulse_due: None,
            had_placed: false,
            wishes: Vec::new(),
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            pads,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            arrow: None,
        }
    }

    pub fn app(&self) -> &A {
        &self.app
    }

    /// The app, for what the host asks of it. Call [`Hosted::refresh`] when that changes the screen.
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// The text shaper, which a host that draws scenes of its own can share.
    pub fn text(&mut self) -> &mut Text {
        &mut self.text
    }

    /// What the app drew for the scene's slots on the last frame.
    pub fn views(&self) -> &Views {
        &self.views
    }

    pub fn scene(&self) -> Option<&Scene> {
        self.scene.as_ref()
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    /// The panel has another size, or the person asked for something else of it.
    pub fn set_viewport(&mut self, viewport: Viewport) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.refresh();
        }
    }

    /// Asks the app for its scene again.
    pub fn refresh(&mut self) {
        self.layout = true;
        self.dirty = true;
    }

    /// Draws the same scene again.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    pub fn take_wishes(&mut self) -> Vec<Wish> {
        std::mem::take(&mut self.wishes)
    }

    /// The app is out of sight, or in sight again.
    pub fn shown(&mut self, shown: bool) {
        if !shown {
            self.cancel();
        }
        self.tell(if shown { Event::Shown } else { Event::Hidden });
        self.dirty = true;
    }

    /// Tells the app it ends.
    pub fn close(&mut self) {
        self.app.closing(&crate::Geometry { size: self.viewport.size, position: None, fullscreen: false });
    }

    /// What the app waits for has come: another thread's word, its alarm, something held down long enough. Called on every
    /// turn of the host's loop; it costs nothing when there is nothing.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if self.woken.swap(false, Ordering::AcqRel) || self.app.alarm().is_some_and(|at| at <= now) {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            self.controllers();
            let mut ask = Ask::default();
            self.app.wake(&mut ask);
            self.after(ask);
        }
        let held = self.press.as_mut().and_then(|press| {
            if press.scrolling {
                press.held_at = None;
            }
            press.held_at.take_if(|at| *at <= now)?;
            Some((press.on?, press.last))
        });
        if let Some((id, (x, y))) = held {
            self.app.pointing(x, y);
            if self.context_of(id) {
                self.press = None;
            }
        }
        if let Some((id, _)) = self.ok.take_if(|(_, at)| *at <= now)
            && self.focused == Some(id)
            && !self.context()
        {
            self.confirm();
        }
        self.dirty |= self.pulse_due.is_some_and(|at| at <= now);
    }

    fn after(&mut self, ask: Ask) {
        if ask.paste {
            self.paste();
        }
        if let Some(url) = ask.link
            && let Err(error) = crate::system::open_link(&url)
        {
            log::warn!("The browser wouldn't open a link: {error}");
        }
        if let Some(words) = ask.copy {
            match crate::system::copy(&words) {
                Ok(()) => self.wishes.push(Wish::Say("Copied.".into())),
                Err(error) => log::warn!("The clipboard wouldn't take the words: {error}"),
            }
        }
        if ask.quit || ask.frame == Some(crate::FrameDo::Close) {
            self.wishes.push(Wish::Quit);
        }
        if let Some(words) = ask.announce {
            self.wishes.push(Wish::Say(words));
        }
        if let Some(id) = ask.focus {
            self.focused = Some(id);
            self.layout = true;
        }
        self.layout |= ask.layout;
        self.dirty |= self.layout || ask.redraw;
        if ask.keyboard {
            self.wishes.push(Wish::Keyboard);
        }
        for rumble in ask.rumble {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            self.pads.rumble(rumble);
            self.wishes.push(Wish::Shake(rumble));
        }
        for key in ask.press {
            self.key(Key::Named(key), None, false, Held::default());
            self.let_go();
        }
    }

    fn act(&mut self, action: Action) {
        let mut ask = Ask::default();
        self.app.act(action, &mut ask);
        self.after(ask);
    }

    /// Tells the app something. Returns whether it took it.
    pub fn tell(&mut self, event: Event) -> bool {
        let mut ask = Ask::default();
        let taken = self.app.event(event, &mut ask);
        self.after(ask);
        taken
    }

    fn used(&mut self, hand: Hand) {
        if self.hand != hand {
            self.hand = hand;
            if self.app.in_hand(hand) {
                self.refresh();
            }
        }
    }

    // ---- The pointer: a ray, a mouse or a finger. Places are in points of the panel. ----

    /// The pointer is here, or on nothing of the panel. Returns what it is on now, if that can be pressed and is
    /// something else than before.
    pub fn point(&mut self, at: Option<(f32, f32)>) -> Option<NodeId> {
        let before = std::mem::replace(&mut self.pointer, at);
        let Some((x, y)) = at else {
            // A press that goes on keeps the last place it had: a hand that slips over the edge doesn't let go of a slider.
            if self.press.is_none() {
                self.hover(None);
            }
            return None;
        };
        if let Some((id, true)) = self.press.as_ref().and_then(|press| Some((press.on?, press.grabbed))) {
            self.grab(id, (x, y), false);
            return None;
        }
        if (x - self.stirred.0).hypot(y - self.stirred.1) > STIR {
            self.stirred = (x, y);
            if before.is_some() || self.press.is_some() {
                let mut ask = Ask::default();
                self.app.stirred(&mut ask);
                self.after(ask);
            }
        }
        let new = if self.press.is_none() { self.hover(at) } else { None };
        let Some(press) = self.press.as_mut().filter(|press| press.scrolls) else { return new };
        press.scrolling |= (x - press.start.0).hypot(y - press.start.1) > SLOP;
        if press.scrolling {
            let (dx, dy) = (press.last.0 - x, press.last.1 - y);
            press.last = (x, y);
            let start = press.start;
            if !self.scroll_from(start, dx, dy) {
                let mut ask = Ask::default();
                let used = self.app.dragged(-dx, -dy, &mut ask);
                self.after(ask);
                if let Some(press) = self.press.as_mut().filter(|_| !used) {
                    press.loose = (press.loose.0 - dx, press.loose.1 - dy);
                }
            }
        }
        new
    }

    fn hover(&mut self, at: Option<(f32, f32)>) -> Option<NodeId> {
        let scene = self.scene.as_ref()?;
        let node = at.and_then(|(x, y)| scene.hit(x, y));
        let over = node.map(|node| node.id);
        let presses = node.is_some_and(|node| node.action.is_some() || node.focus.is_some());
        if over == self.hovered {
            return None;
        }
        let shows =
            |id: Option<NodeId>| id.is_some_and(|id| scene.nodes.iter().any(|node| node.when == When::Hovered(id)));
        let changed = shows(over) || shows(self.hovered);
        self.hovered = over;
        let changes = self.app.hovered(scene, over);
        self.layout |= changes;
        self.dirty |= changed || changes;
        over.filter(|_| presses)
    }

    /// The trigger, the pinch or the button went down where the pointer is. A mouse doesn't scroll by dragging; the others do.
    pub fn press(&mut self, with: Pointer) {
        let Some((x, y)) = self.pointer else { return };
        self.used(Hand::Pointer);
        self.app.pressed_with(with);
        self.app.pressed_by(None);
        let on = self.scene.as_ref().and_then(|scene| scene.hit(x, y)).map(|node| node.id);
        let grabbed = on.zip(self.scene.as_ref()).is_some_and(|(id, scene)| self.app.grabs(scene, id));
        let scrolls = with != Pointer::Mouse || self.app.pans();
        self.press = Some(Press {
            start: (x, y),
            last: (x, y),
            scrolls,
            scrolling: false,
            loose: (0.0, 0.0),
            on,
            grabbed,
            held_at: (scrolls && !grabbed && on.is_some()).then(|| Instant::now() + HOLD),
        });
        if let Some(id) = on.filter(|_| grabbed) {
            self.ring = false;
            self.grab(id, (x, y), false);
        }
        self.dirty = true;
    }

    /// It was let go.
    pub fn release(&mut self) {
        let Some(press) = self.press.take() else { return };
        self.dirty = true;
        let end = self.pointer.unwrap_or(press.last);
        if let (true, Some(id)) = (press.grabbed, press.on) {
            return self.grab(id, end, true);
        }
        if press.scrolling {
            let (along, across) = press.loose;
            if along.abs() > SWIPE && along.abs() > across.abs() * 2.0 {
                if along < 0.0
                    && let Some(on) = press.on
                    && self.tell(Event::Swiped(on))
                {
                    return;
                }
                self.tell(if along < 0.0 { Event::Right } else { Event::Left });
            }
            return;
        }
        let Some(scene) = &self.scene else { return };
        // A ray jumps a little as the finger closes: what it was on when it began counts.
        let hit = scene.hit(press.start.0, press.start.1).filter(|node| Some(node.id) == press.on);
        let Some((id, action, focusable, field)) =
            hit.map(|node| (node.id, node.action.clone(), node.focus.is_some(), is_field(node)))
        else {
            return;
        };
        self.ring = false;
        if focusable {
            self.focus(id);
        }
        let mut ask = Ask::default();
        let taken = self.app.pointed(id, press.start.0, press.start.1, &mut ask);
        self.after(ask);
        if taken {
            return;
        }
        if field {
            self.wishes.push(Wish::Keyboard);
        } else if let Some(action) = action {
            self.act(action);
        }
    }

    /// What was pressed isn't any more, and nothing comes of it: the hand was lost, or carries the panel.
    pub fn cancel(&mut self) {
        if let Some(press) = self.press.take() {
            if let (true, Some(id)) = (press.grabbed, press.on) {
                self.grab(id, press.last, true);
            }
            self.dirty = true;
        }
        self.ok = None;
    }

    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    fn grab(&mut self, id: NodeId, at: (f32, f32), done: bool) {
        if let Some(press) = &mut self.press {
            press.last = at;
        }
        let mut ask = Ask::default();
        self.app.grabbed(id, at.0, at.1, done, &mut ask);
        self.after(ask);
    }

    /// A stick or a wheel, by this much in points: down and right are more than 0. Returns whether something moved.
    pub fn scroll(&mut self, dx: f32, dy: f32) -> bool {
        let at = self.pointer.unwrap_or((self.viewport.size.0 / 2.0, self.viewport.size.1 / 2.0));
        if self.scroll_from(at, dx, dy) {
            return true;
        }
        let mut ask = Ask::default();
        let taken = self.app.wheeled(dx, dy, &mut ask);
        self.after(ask);
        taken
    }

    fn scroll_from(&mut self, (x, y): (f32, f32), dx: f32, dy: f32) -> bool {
        let Some(scene) = &mut self.scene else { return false };
        let moved = scene.scroll_at(x, y, dx, dy);
        if moved {
            self.layout |= scene.outgrown() | self.app.scrolled(scene);
            self.dirty = true;
        }
        moved
    }

    /// Two hands pull the picture larger or smaller about the pointer.
    pub fn pinch(&mut self, by: f32) -> bool {
        let Some((x, y)) = self.pointer else { return false };
        let mut ask = Ask::default();
        let taken = self.app.pinched(by, x, y, &mut ask);
        self.after(ask);
        taken
    }

    /// Asks what can be done with what the pointer is on, as a right click does.
    pub fn context_here(&mut self) -> bool {
        let Some((x, y)) = self.pointer else { return self.context() };
        let Some(id) = self.scene.as_ref().and_then(|scene| scene.hit(x, y)).map(|node| node.id) else { return false };
        self.app.pointing(x, y);
        self.context_of(id)
    }

    fn context(&mut self) -> bool {
        self.focused.is_some_and(|id| self.tell(Event::Context(id)))
    }

    fn context_of(&mut self, id: NodeId) -> bool {
        if self.scene.as_ref().and_then(|scene| scene.node(id)).is_some_and(|node| node.focus.is_some()) {
            self.ring = false;
            self.focus(id);
        }
        self.tell(Event::Context(id))
    }

    // ---- Keys ----

    /// The text field that has focus.
    pub fn field(&self) -> Option<Field> {
        let node = self.scene.as_ref()?.node(self.focused?).filter(|node| is_field(node))?;
        let access = node.access.as_ref()?;
        Some(Field {
            id: node.id,
            label: access.label.clone(),
            value: access.value.clone().unwrap_or_default(),
            search: access.role == Role::SearchField,
            plain: self.app.plain_typing(node.id),
        })
    }

    fn takes(&self, words: &str) -> Option<NodeId> {
        self.field().map(|field| field.id).or_else(|| self.app.types_into(self.focused, words))
    }

    /// Words from a keyboard. The end of a line presses Return.
    pub fn typed(&mut self, words: &str) {
        for part in words.split_inclusive(['\n', '\r']) {
            let line = part.trim_end_matches(['\n', '\r']);
            if let (Some(field), false) = (self.takes(line), line.is_empty() || line.chars().any(char::is_control)) {
                self.typed_here = true;
                self.tell(Event::Type(field, line.to_owned()));
            }
            if line.len() < part.len() {
                self.confirm();
            }
        }
    }

    pub fn erase(&mut self) {
        if let Some(field) = self.takes("") {
            self.tell(Event::Erase(field));
        }
    }

    /// Types the words of the clipboard, on one line.
    pub fn paste(&mut self) {
        if self.field().is_none() {
            return;
        }
        match crate::system::paste() {
            Ok(words) => {
                let words: String = words.chars().filter(|c| !c.is_control()).collect();
                self.typed(&words);
            }
            Err(error) => log::info!("Nothing to paste: {error}"),
        }
    }

    /// A key went down: `typed` is what it writes, and `again` that it repeats because it is held.
    pub fn key(&mut self, key: Key, typed: Option<&str>, again: bool, held: Held) {
        let Held { ctrl, shift, alt } = held;
        if !matches!(self.hand, Hand::Pad(_)) {
            self.used(Hand::Keyboard);
        }
        let plain = Event::Key { key, ctrl, shift, alt };
        if ctrl && self.field().is_some() && key == Key::Char('v') {
            return self.paste();
        }
        if ctrl {
            self.tell(plain);
            return;
        }
        let named = match key {
            Key::Named(named) if named != NamedKey::Space => named,
            _ => {
                match typed {
                    Some(words) if self.takes(words).is_some() => self.typed(words),
                    _ if key == Key::Named(NamedKey::Space) => self.confirm(),
                    Some("c" | "C") if !alt && !self.focused.is_some_and(|id| self.app.long_list(id)) => {
                        self.tell(Event::Customise);
                    }
                    _ if self.field().is_none() => drop(self.tell(plain)),
                    _ => {}
                }
                return;
            }
        };
        match named {
            NamedKey::ArrowUp => self.go(Direction::Up, Some(Event::Up)),
            NamedKey::ArrowDown => self.go(Direction::Down, Some(Event::Down)),
            NamedKey::ArrowLeft if crate::keys::left_goes_back(alt, self.field().is_some()) => {
                if !again {
                    self.tell(Event::Back);
                }
            }
            NamedKey::ArrowLeft => {
                if again
                    && let Some(from) = self.focused.filter(|id| self.next(Direction::Left).is_none_or(|to| to == *id))
                {
                    let mut ask = Ask::default();
                    let taken = self.app.held_left(from, &mut ask);
                    self.after(ask);
                    if taken {
                        return;
                    }
                }
                self.go(Direction::Left, Some(Event::Left));
            }
            NamedKey::ArrowRight => self.go(Direction::Right, Some(Event::Right)),
            NamedKey::Tab => self.go(if shift { Direction::Previous } else { Direction::Next }, None),
            NamedKey::Enter => self.ok(again),
            NamedKey::Escape => drop(self.tell(Event::Back)),
            NamedKey::ContextMenu => {
                if !self.context() {
                    self.tell(if again { Event::Customise } else { plain });
                }
            }
            NamedKey::F10 if shift => {
                if !self.context() {
                    self.tell(plain);
                }
            }
            NamedKey::MediaPlayPause => drop(self.tell(Event::PlayPause)),
            NamedKey::Backspace if self.takes("").is_some() => self.erase(),
            NamedKey::Backspace | NamedKey::Delete if self.field().is_none() => {
                if !self.focused.is_some_and(|id| self.tell(Event::Remove(id))) {
                    self.tell(plain);
                }
            }
            NamedKey::PageUp | NamedKey::PageDown | NamedKey::Home if self.field().is_none() => {
                if !self.tell(plain) {
                    self.page(match named {
                        NamedKey::PageUp => -PAGE,
                        NamedKey::PageDown => PAGE,
                        _ => f32::NEG_INFINITY,
                    });
                }
            }
            _ => drop(self.tell(plain)),
        }
    }

    /// Return was let go.
    pub fn let_go(&mut self) {
        if self.ok.take().is_some_and(|(id, _)| self.focused == Some(id)) {
            self.confirm();
        }
    }

    /// Back, as a controller's button is it. Returns whether the app did something with it.
    pub fn back(&mut self) -> bool {
        self.app.goes_back() && self.tell(Event::Back)
    }

    /// A button of a controller.
    pub fn button(&mut self, button: Button) {
        if button == Button::Options
            && !self.app.uses_button(button)
            && self.focused.is_some_and(|id| self.app.offers(id))
            && self.context()
        {
            return;
        }
        if !self.tell(Event::Button(button)) {
            match button {
                Button::LeftTrigger => self.page(-PAGE),
                Button::RightTrigger => self.page(PAGE),
                Button::RightStick => self.page(f32::NEG_INFINITY),
                Button::Options => drop(self.context()),
                _ => {}
            }
        }
    }

    /// A key of a game controller's or a remote's, by Android's number for it. `false` when it isn't one.
    #[cfg(target_os = "android")]
    pub fn android_pad(&mut self, code: u32, down: bool) -> bool {
        use winit::keyboard::{Key as Logical, NamedKey as Named, NativeKey};
        let key = Logical::Unidentified(NativeKey::Android(code));
        let Some(press) = crate::keys::pad_button(&key) else { return false };
        self.used(Hand::Pad(crate::Pad::Letters));
        match press {
            crate::keys::PadPress::Key(Named::Enter) if down => self.ok(false),
            crate::keys::PadPress::Key(Named::Enter) => self.let_go(),
            crate::keys::PadPress::Key(_) if down => drop(self.tell(Event::Back)),
            crate::keys::PadPress::Button(button) if down => self.button(button),
            _ => {}
        }
        true
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn controllers(&mut self) {
        use winit::keyboard::NamedKey as Named;
        let plays = self.app.plays();
        self.pads.whole(plays);
        if plays {
            let mut ask = Ask::default();
            let taken = self.app.played(Input::Pads(self.pads.held()), &mut ask);
            self.after(ask);
            if taken {
                self.pads.take();
                return;
            }
        }
        for press in self.pads.take() {
            self.used(Hand::Pad(self.pads.kind()));
            match press {
                crate::pads::Press::Key(key) => {
                    let Some(Key::Named(key)) = crate::keys::key_of(&winit::keyboard::Key::Named(match key {
                        Named::GoBack | Named::BrowserBack => Named::Escape,
                        Named::Select => Named::Enter,
                        other => other,
                    })) else {
                        continue;
                    };
                    let now = Instant::now();
                    let again = self.arrow.replace((key, now)).is_some_and(|(before, at)| {
                        before == key && now.duration_since(at) < Duration::from_millis(450)
                    });
                    self.key(
                        Key::Named(key),
                        None,
                        again && !matches!(key, NamedKey::Enter | NamedKey::Escape),
                        Held::default(),
                    );
                }
                crate::pads::Press::LetGo => self.let_go(),
                crate::pads::Press::Button(button) => self.button(button),
            }
        }
    }

    /// Something a game's hands did, while [`App::plays`].
    pub fn play(&mut self, input: Input) -> bool {
        if !self.app.plays() {
            return false;
        }
        let mut ask = Ask::default();
        let taken = self.app.played(input, &mut ask);
        self.after(ask);
        taken
    }

    fn page(&mut self, by: f32) {
        let Some(scene) = &mut self.scene else { return };
        let Some(first) = scene.scrollers.first().filter(|first| first.axis == Axis::Vertical) else { return };
        let view = first.viewport;
        let by = if by.is_finite() { view.h * by } else { -first.offset };
        self.scroll_from((view.x + view.w / 2.0, view.y + view.h / 2.0), 0.0, by);
    }

    fn focus(&mut self, id: NodeId) {
        let Some(scene) = &mut self.scene else { return };
        self.typed_here &= self.focused == Some(id);
        self.focused = Some(id);
        if let Some(row) = scene.node(id).and_then(|node| node.focus.as_ref()?.group.clone()) {
            if self.rows.len() > 512 {
                self.rows.clear();
            }
            self.rows.insert((scene.id, row), id);
        }
        self.layout |= self.app.focused(scene, id);
        self.app.reveal(scene, id);
        self.layout |= scene.outgrown() | self.app.scrolled(scene);
        self.dirty = true;
    }

    fn next(&self, direction: Direction) -> Option<NodeId> {
        let scene = self.scene.as_ref()?;
        let Some(from) = self.focused.filter(|id| scene.node(*id).is_some()) else {
            return witty_scene::step(scene, None, direction);
        };
        self.app.next(scene, from, direction).or_else(|| {
            let left = |row: &str| self.rows.get(&(scene.id, row.to_owned())).copied();
            witty_scene::step_with(scene, Some(from), direction, &left)
        })
    }

    fn go(&mut self, direction: Direction, event: Option<Event>) {
        self.ring = true;
        self.dirty = true;
        let kept = self
            .focused
            .zip(self.scene.as_ref())
            .is_some_and(|(from, scene)| scene.node(from).is_some() && self.app.keeps(scene, from, direction));
        if !kept && self.away(direction) {
            return self.page(if direction == Direction::Up { -NUDGE } else { NUDGE });
        }
        if !kept
            && let (Some(from), Some(scene)) = (self.focused, &mut self.scene)
            && scene.scroll_box(from, direction)
        {
            self.layout |= scene.outgrown() | self.app.scrolled(scene);
            return;
        }
        let next = if kept { None } else { self.next(direction) };
        let stays = next.is_some() && next == self.focused;
        match next.filter(|_| !stays) {
            Some(id) => self.focus(id),
            None => {
                let taken = !stays && event.is_some_and(|event| self.tell(event));
                match direction {
                    Direction::Up if !taken && !kept => self.page(-NUDGE),
                    Direction::Down if !taken && !kept => self.page(NUDGE),
                    _ => {}
                }
            }
        }
    }

    fn away(&self, direction: Direction) -> bool {
        let at = self.focused.zip(self.scene.as_ref()).and_then(|(id, scene)| Some(scene.on_screen(scene.node(id)?)));
        at.is_some_and(|(rect, clip)| match direction {
            Direction::Up => rect.bottom() <= clip.y,
            Direction::Down => rect.y >= clip.bottom(),
            _ => false,
        })
    }

    fn ok(&mut self, again: bool) {
        if again || self.ok.is_some() {
            return;
        }
        match self.focused.filter(|id| self.app.offers(*id)) {
            Some(id) => self.ok = Some((id, Instant::now() + HOLD)),
            None => self.confirm(),
        }
    }

    /// Presses what has focus.
    pub fn confirm(&mut self) {
        let action = self.focused.zip(self.scene.as_ref()).and_then(|(id, scene)| scene.node(id)?.action.clone());
        self.ring = true;
        self.dirty = true;
        if self.field().is_some() && !self.typed_here && matches!(self.hand, Hand::Pad(_)) {
            self.wishes.push(Wish::Keyboard);
            return;
        }
        match action {
            Some(action) => self.act(action),
            None => drop(self.tell(Event::PlayPause)),
        }
    }

    // ---- Drawing ----

    fn lay_out(&mut self) {
        self.viewport.tv = self.app.television();
        let viewport = self.viewport;
        let scene = self.app.scene(&viewport, self.scene.as_ref(), &mut self.text);
        let mut scene = self.app.dress(scene, &viewport, self.scene.as_ref(), &mut self.text);
        let there = |id: &NodeId| scene.node(*id).is_some_and(|node| node.focus.is_some());
        let same = self.scene.as_ref().is_some_and(|before| before.id == scene.id);
        if let (false, Some(before), Some(focused)) = (same, &self.scene, self.focused) {
            self.places.insert(before.id, focused);
        }
        let kept = self.focused.filter(|id| there(id) || (same && scene.outgrown_by(*id, self.scene.as_ref())));
        let near = || {
            let before = self.scene.as_ref().filter(|before| same && before.default_focus == scene.default_focus)?;
            let gone = before.node(self.focused?).map(|node| before.on_screen(node).0)?;
            witty_scene::spatial::closest(&scene, gone)
        };
        let had = self.focused;
        self.focused = scene
            .claim
            .filter(there)
            .or(kept)
            .or_else(|| self.places.get(&scene.id).copied().filter(|id| !same && there(id)))
            .or_else(near)
            .or(scene.default_focus);
        let moved = self.focused.filter(|id| Some(*id) != had && there(id));
        if let Some(id) = moved.filter(|_| same || scene.claim.is_some()) {
            self.app.reveal(&mut scene, id);
        }
        if !same && !scene.title.trim().is_empty() {
            self.wishes.push(Wish::Say(scene.title.clone()));
        }
        self.layout = false;
        if let Some(id) = moved {
            self.typed_here = false;
            self.layout |= self.app.focused(&scene, id);
        }
        self.scene = Some(scene);
        // What the pointer is on may be something else now.
        if self.press.is_none() {
            self.hover(self.pointer);
        }
    }

    /// Whether there is something new to draw.
    pub fn needs_drawing(&self) -> bool {
        self.dirty || self.layout || self.scene.is_none()
    }

    /// Draws the panel onto a texture of the viewport's size in pixels. `change` may take things out of the scene first,
    /// such as the film's picture when the host shows that itself; `film` says whether the app's video is drawn here.
    /// The host submits the encoder.
    #[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the host")]
    pub fn draw(
        &mut self,
        painter: &mut Gpu,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        film: bool,
        change: impl FnOnce(&mut Scene),
    ) -> Result<(), String> {
        if self.layout || self.scene.is_none() {
            self.lay_out();
        }
        self.dirty = self.layout;
        let Some(scene) = &self.scene else { return Ok(()) };
        for node in &scene.nodes {
            let Paint::Image { url, .. } = &node.paint else { continue };
            let (rect, clip) = scene.on_screen(node);
            let near = Rect::new(clip.x - rect.w, clip.y - rect.h, clip.w + rect.w * 2.0, clip.h + rect.h * 2.0);
            if !rect.intersect(&near).is_empty() {
                let pixels = |points: f32| (points * self.viewport.scale).ceil() as u32;
                self.app.showing(url, pixels(rect.w), pixels(rect.h));
            }
        }
        let placed: Vec<crate::Placed> = scene
            .nodes
            .iter()
            .filter_map(|node| match &node.paint {
                Paint::View { slot } if slot.starts_with(witty_scene::NATIVE) => {
                    let (rect, clip) = scene.on_screen(node);
                    Some(crate::Placed { slot: slot.clone(), rect, clip })
                }
                _ => None,
            })
            .collect();
        if !placed.is_empty() || self.had_placed {
            self.app.placed(&placed);
            self.had_placed = !placed.is_empty();
        }
        let marks = Marks {
            focused: self.focused.filter(|id| self.ring || scene.node(*id).is_some_and(is_field)),
            hovered: self.hovered,
            pressed: self.press.as_ref().filter(|press| !press.scrolling).and_then(|press| press.on),
        };
        self.views.clear();
        if scene.nodes.iter().any(|node| matches!(node.paint, Paint::View { .. })) {
            self.app.views(Some(&Handles { device: device.clone(), queue: queue.clone() }), &mut self.views);
        }
        let fades = scene.pulse.filter(|_| {
            scene.nodes.iter().any(|node| {
                let (rect, clip) = scene.on_screen(node);
                node.look.pulses && !rect.intersect(&clip).is_empty()
            })
        });
        self.pulsing = fades.map(|_| match self.pulsing {
            Some((id, since)) if id == scene.id => (id, since),
            _ => (scene.id, Instant::now()),
        });
        let seen = fades
            .zip(self.pulsing)
            .map_or(1.0, |(pulse, (_, since))| pulse.seen(since.elapsed().as_secs_f64() * 1000.0));
        self.pulse_due = fades.filter(|pulse| pulse.ms > 0 || seen < pulse.to).map(|_| Instant::now() + PULSE);
        let mut shown = scene.clone();
        change(&mut shown);
        let (pictures, video) = self.app.sources();
        let video = video.filter(|_| film);
        let more = painter.render(
            &shown,
            self.viewport.scale,
            marks,
            &mut self.text,
            pictures,
            device,
            queue,
            encoder,
            target,
            video,
            &self.views,
            seen,
        )?;
        self.dirty |= more;
        Ok(())
    }
}
