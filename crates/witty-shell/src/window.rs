use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use accesskit::Action as Asked;
#[cfg(not(vega))]
use raw_window_handle::HasWindowHandle;
use winit::application::ApplicationHandler;
use winit::data_transfer::{DataTransferId, TypedData};
use winit::dpi::PhysicalPosition;
use winit::event::{
    ButtonSource, ElementState, Ime, MouseButton, MouseScrollDelta, PointerSource, TabletToolButton, WindowEvent,
};
#[cfg(not(vega))]
use winit::event_loop::EventLoop;
use winit::event_loop::{ActiveEventLoop, AsyncRequestSerial, ControlFlow};
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Window, WindowAttributes, WindowId};
use witty_paint::{Marks, Text, Views};
use witty_scene::{Action, Axis, Direction, Insets, Node, NodeId, Paint, Rect, Role, Scene, When};

use crate::access::{Adapter, Request, Requests, announcer, arrival, said, tree};
use crate::comfort::Comfort;
use crate::draw::{Drawing, Drawn};
use crate::drops::Drag;
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
use crate::geometry::{Screen, place};
use crate::keys::{Modifiers, key_of, left_goes_back};
use crate::{App, Ask, Event, Geometry, Hand, Input, MOUSE, Phase, Pointer, Viewport};

/// How far a finger moves before it's a scroll and not a tap, in points.
const SLOP: f64 = 10.0;
/// One notch of a mouse wheel, in points.
const NOTCH: f32 = 60.0;
/// How far a finger has to go sideways, over what scrolls nowhere, to be a swipe, in points.
const SWIPE: f32 = 48.0;
/// How near the left edge a swipe has to start to mean Back, in points.
const EDGE: f64 = 28.0;
/// A TV in points, whatever its pixels. More than the 1920 by 1080 it is usually made of, which drew everything too
/// big: this way type and controls take five sixths of the room, and a fifth more fits.
const TV: (f64, f64) = (2304.0, 1296.0);
/// What a TV may cut off at the sides, and at the top and bottom. Apple TV says so itself; the rest don't.
const OVERSCAN: (f32, f32) = (115.0, 65.0);
/// How much of what the screen shows an arrow moves it by, where there is nothing that way to go to but more to see.
const NUDGE: f32 = 0.3;
/// How long to wait for a window that wasn't ready to be drawn in.
const RETRY: Duration = Duration::from_millis(100);

/// How much of what the screen shows a page key moves it by.
const PAGE: f32 = 0.85;

/// The small window that stays over the others, in points.
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
const SMALL: (f64, f64) = (480.0, 270.0);

/// Wakes the window's thread from any other.
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    /// One of a test's own, with no window.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    pub fn wake(&self) {
        (self.0)();
    }
}

/// What an app chooses about its window and its keys, before it opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Gets every key as [`Event::Key`], Space and C as well, which otherwise select and customise. Enter, arrows, Tab
    /// and Escape still move focus and go back. The play/pause key comes as a key and not as [`Event::PlayPause`].
    pub own_keys: bool,
    /// How big the window opens, in points, for a window that has a size to choose (not on a phone or TV). Made to
    /// fit the screens there are.
    pub size: Option<(f32, f32)>,
    /// Where the window opens, in points from the top left of the desktop, such as what [`App::closing`] was told. Moved
    /// onto a screen if the one it was on has gone.
    pub position: Option<(i32, i32)>,
    /// Opens full screen, as [`App::closing`] was told it was; `size` and `position` are then where it goes back to.
    /// Not on a phone or TV, which are always full screen.
    pub fullscreen: bool,
    /// The app draws its own title bar ([`App::title_bar`]), and the system's is taken away. A Mac keeps its three
    /// buttons, over the app's bar. The window's edges are still pulled to size it. Not on a phone or TV.
    pub own_frame: bool,
}

/// Opens a window and runs an app in it until it quits. On a phone or TV this never returns.
pub fn run(
    title: &str,
    options: Options,
    #[cfg(target_os = "android")] android: crate::AndroidApp,
    #[cfg(vega)] host: Box<dyn crate::Host>,
    make: impl FnOnce(Waker) -> Box<dyn App> + 'static,
) -> Result<(), String> {
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    crate::scenes::register();
    #[cfg(not(vega))]
    let mut builder = EventLoop::builder();
    #[cfg(not(target_os = "android"))]
    let tv = cfg!(any(target_os = "tvos", vega));
    #[cfg(target_os = "android")]
    let tv = android.config().ui_mode_type() == ndk::configuration::UiModeType::Television;
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        crate::system::started(android.clone());
        builder.with_android_app(android);
    }
    #[cfg(not(vega))]
    let event_loop = builder.build().map_err(|error| error.to_string())?;
    #[cfg(target_os = "macos")]
    crate::links::listen();
    #[cfg(vega)]
    let (event_loop, waker) = {
        let host = crate::host::set(host)?;
        (host, host.waker())
    };
    #[cfg(not(vega))]
    let waker = Waker::new({
        let proxy = event_loop.create_proxy();
        move || proxy.wake_up()
    });
    crate::opening::start(waker.clone());
    #[cfg(target_os = "android")]
    crate::typing::listen(waker.clone());
    let shell = Shell {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        pads: crate::pads::Pads::default(),
        #[cfg(target_os = "android")]
        key_pads: crate::key_pads::KeyPads::default(),
        #[cfg(target_os = "android")]
        pads_told: None,
        #[cfg(any(target_os = "android", target_os = "macos"))]
        senses_motion: false,
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        pads_seen: Vec::new(),
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        apple: Apple::default(),
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        apple_pads: crate::apple_pads::ApplePads::default(),
        fingers: Vec::new(),
        power_read: None,
        title: title.to_owned(),
        dressed: None,
        options,
        started: Instant::now(),
        app: make(waker.clone()),
        requests: Requests { queue: Arc::new(Mutex::new(Vec::new())), waker },
        window: None,
        drawing: None,
        views: Views::default(),
        access: None,
        text: Text::default(),
        scene: None,
        places: HashMap::new(),
        hovered: None,
        focused: None,
        rows: HashMap::new(),
        ok: None,
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        arrow: None,
        hand: Hand::Pointer,
        typed_here: false,
        tv,
        is_tv: tv,
        #[cfg(target_os = "android")]
        covered: Default::default(),
        #[cfg(target_os = "android")]
        typist: Default::default(),
        #[cfg(target_os = "android")]
        keyboard: 0,
        #[cfg(target_os = "android")]
        keyboard_for: None,
        #[cfg(target_os = "android")]
        java: None,
        ring: tv,
        modifiers: ModifiersState::empty(),
        pointer: PhysicalPosition::default(),
        press: None,
        second: None,
        drag: None,
        bare: false,
        small: None,
        title_bar: 0.0,
        edge: None,
        wants_keyboard: cfg!(not(any(
            target_os = "android",
            target_os = "ios",
            target_os = "tvos",
            target_os = "visionos"
        ))),
        layout: true,
        retry: None,
        pulsing: None,
        pulse_due: None,
        frames: 0,
        had_placed: false,
        asked: None,
        comfort: Comfort::default(),
        voice: String::new(),
        titled: String::new(),
        to_say: None,
        windowed: None,
        closed: false,
    };
    #[cfg(vega)]
    return event_loop.run(Box::new(shell));
    #[cfg(not(vega))]
    event_loop.run_app(Box::new(shell)).map_err(|error| error.to_string())
}

struct Press {
    start: PhysicalPosition<f64>,
    last: PhysicalPosition<f64>,
    touch: bool,
    scrolling: bool,
    /// How far the finger went where nothing scrolled or took the drag, in points.
    loose: (f32, f32),
    /// What it began on.
    on: Option<NodeId>,
    /// The app holds on to what it began on, and hears where it goes.
    grabbed: bool,
    /// When a finger that stays where it is asks what can be done with that. Never for a mouse, which has a button for it.
    held_at: Option<Instant>,
}

/// How long a finger is held on something to ask what can be done with it.
const HOLD: Duration = Duration::from_millis(500);

impl Press {
    /// What a finger has been held on for long enough, once.
    fn held(&mut self, now: Instant) -> Option<NodeId> {
        if self.scrolling {
            self.held_at = None;
        }
        self.held_at.take_if(|at| *at <= now)?;
        self.on
    }

    fn holds_until(&self) -> Option<Instant> {
        self.held_at.filter(|_| !self.scrolling)
    }
}

/// How often what stands for something still coming is drawn again as it fades.
const PULSE: Duration = Duration::from_millis(50);

struct Shell {
    /// The screen that has something fading on it, and since when; and when it is next drawn for that.
    pulsing: Option<(NodeId, Instant)>,
    pulse_due: Option<Instant>,
    /// How tall the app's title bar was when the screen was last laid out.
    title_bar: f32,
    /// The edge of a window without the system's frame that the pointer is over.
    #[cfg_attr(
        any(target_os = "ios", target_os = "tvos", target_os = "visionos"),
        expect(dead_code, reason = "a phone's window has no edges")
    )]
    edge: Option<winit::window::ResizeDirection>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pads: crate::pads::Pads,
    #[cfg(target_os = "android")]
    key_pads: crate::key_pads::KeyPads<Option<winit::event::DeviceId>>,
    /// How many controllers there were when the system was last asked about them, and when that was.
    #[cfg(target_os = "android")]
    pads_told: Option<(usize, Instant)>,
    #[cfg(any(target_os = "android", target_os = "macos"))]
    senses_motion: bool,
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    pads_seen: Vec<crate::Held>,
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    apple: Apple,
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    apple_pads: crate::apple_pads::ApplePads,
    /// The fingers a game took when they went down: the rest of what they do is its own.
    fingers: Vec<u64>,
    /// When the device's battery was last asked after, while a game is played.
    power_read: Option<Instant>,
    title: String,
    /// The light or dark and the colours the app last asked for its window. Kept, because the app may ask before the
    /// window is there, and asks only when they change.
    dressed: Option<(bool, [witty_scene::Rgba; 3])>,
    options: Options,
    started: Instant,
    app: Box<dyn App>,
    requests: Requests,
    window: Option<Arc<dyn Window>>,
    drawing: Option<Drawing>,
    /// What the app drew for the scene's slots, asked for again on every frame.
    views: Views,
    access: Option<Adapter>,
    text: Text,
    scene: Option<Scene>,
    /// Where focus was on each screen, for coming back to it.
    places: HashMap<NodeId, NodeId>,
    /// What the mouse is on.
    hovered: Option<NodeId>,
    focused: Option<NodeId>,
    /// Where focus last was in each group of each screen, for coming into the group again.
    rows: HashMap<(NodeId, String), NodeId>,
    /// OK is held down on this, and when that asks what can be done with it.
    ok: Option<(NodeId, Instant)>,
    /// The last arrow of a controller, and when: the same again at once is one held down.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    arrow: Option<(NamedKey, Instant)>,
    /// What the person used last.
    hand: Hand,
    /// Something was typed on a keyboard since the field got focus.
    typed_here: bool,
    /// Laid out as a television now, and whether the device is one.
    tv: bool,
    is_tv: bool,
    /// What the system covers, in pixels.
    #[cfg(target_os = "android")]
    covered: winit::dpi::PhysicalInsets<u32>,
    #[cfg(target_os = "android")]
    typist: crate::typing::Typist,
    /// How much of the window's foot the keyboard on the screen covers, in pixels.
    #[cfg(target_os = "android")]
    keyboard: u32,
    /// What had focus when the app asked for the keyboard, for the field it names while no field has focus.
    #[cfg(target_os = "android")]
    keyboard_for: Option<Option<NodeId>>,
    #[cfg(target_os = "android")]
    java: Option<crate::AndroidApp>,
    /// Whether focus shows. It does from the first key press until the next tap or click.
    ring: bool,
    modifiers: ModifiersState,
    pointer: PhysicalPosition<f64>,
    press: Option<Press>,
    /// Where a second finger is, while two are down.
    second: Option<PhysicalPosition<f64>>,
    /// The files being dragged over the window.
    drag: Option<Drag>,
    /// The pointer and the system's bars are hidden, for a picture alone.
    bare: bool,
    /// The window is a small one over the others, and where it was before.
    small: Option<Geometry>,
    /// Whether someone chose to type. A form that opens by itself doesn't bring up a phone's keyboard.
    wants_keyboard: bool,
    /// The scene is out of date.
    layout: bool,
    /// When to try drawing again, after the window wasn't ready.
    retry: Option<Instant>,
    frames: u64,
    /// The app was told of views in the window on the last frame.
    had_placed: bool,
    /// When a key was pressed that hasn't been answered with a frame yet.
    asked: Option<Instant>,
    /// What the person asked of the system.
    comfort: Comfort,
    /// What the screen reader's announcer holds, and what it's to be told next.
    voice: String,
    /// The name of the screen last drawn, so that arriving at another is told.
    titled: String,
    to_say: Option<String>,
    /// The window's place when it wasn't fullscreen.
    windowed: Option<Geometry>,
    /// The app has been told the window is closing.
    closed: bool,
}

/// What an iPhone, an iPad and an Apple TV need kept between events.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
#[derive(Default)]
struct Apple {
    /// A direction or Backspace that is held down, and when it next counts.
    repeat: Option<(NamedKey, Instant)>,
    /// The field the app asked the system's keyboard for, while focus is elsewhere.
    summoned: Option<NodeId>,
    /// How much of the window the keyboard covers from below, how far the picture was moved up for it, and what the
    /// system covered before it was.
    #[cfg(target_os = "ios")]
    keyboard: f32,
    #[cfg(target_os = "ios")]
    lifted: f32,
    #[cfg(target_os = "ios")]
    covered: Option<winit::dpi::PhysicalInsets<u32>>,
    /// The keys a controller holds or has just let go of, which the system may tell of as presses too.
    #[cfg(target_os = "ios")]
    pad_keys: Vec<(NamedKey, Option<Instant>)>,
    /// How far along a swipe has been counted, and which way it goes.
    #[cfg(target_os = "tvos")]
    swipe: (f64, f64),
    #[cfg(target_os = "tvos")]
    across: Option<bool>,
    /// What is left of a fast swipe: the direction, how many steps, when the next is, and how long after the last.
    #[cfg(target_os = "tvos")]
    fling: Option<(NamedKey, u32, Instant, Duration)>,
}

/// How long a key is held before it counts again, and how often after that.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
const REPEAT: (Duration, Duration) = (Duration::from_millis(400), Duration::from_millis(90));

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
fn repeats(key: NamedKey) -> bool {
    matches!(
        key,
        NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Backspace
    )
}

/// Where a window is, in points.
fn geometry(window: &dyn Window) -> Geometry {
    let scale = window.scale_factor();
    let size = window.surface_size();
    Geometry {
        size: ((f64::from(size.width) / scale) as f32, (f64::from(size.height) / scale) as f32),
        position: window
            .outer_position()
            .ok()
            .map(|at| ((f64::from(at.x) / scale) as i32, (f64::from(at.y) / scale) as i32)),
        fullscreen: window.fullscreen().is_some(),
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// The screens, in points. Those that don't say where they are are left out.
fn screens(event_loop: &dyn ActiveEventLoop) -> Vec<Screen> {
    let primary = event_loop.primary_monitor();
    let mut screens: Vec<_> = event_loop
        .available_monitors()
        .filter_map(|monitor| {
            let (at, mode) = (monitor.position()?, monitor.current_video_mode()?);
            let scale = monitor.scale_factor().max(0.1);
            let size = mode.size();
            let first = primary.as_ref() == Some(&monitor);
            Some((
                first,
                Screen {
                    x: (f64::from(at.x) / scale) as i32,
                    y: (f64::from(at.y) / scale) as i32,
                    w: (f64::from(size.width) / scale) as f32,
                    h: (f64::from(size.height) / scale) as f32,
                },
            ))
        })
        .collect();
    // The main screen first, which is where a lost window goes.
    screens.sort_by_key(|(first, _)| !first);
    screens.into_iter().map(|(_, screen)| screen).collect()
}

fn is_field(node: &Node) -> bool {
    node.access.as_ref().is_some_and(|access| matches!(access.role, Role::TextField | Role::SearchField))
}

impl Shell {
    /// Pixels per point.
    fn scale(&self) -> f64 {
        match &self.window {
            Some(window) if self.tv => {
                let size = window.surface_size();
                (f64::from(size.width) / TV.0).min(f64::from(size.height) / TV.1).max(0.5)
            }
            Some(window) => window.scale_factor(),
            None => 1.0,
        }
    }

    fn viewport(&self) -> Option<Viewport> {
        let window = self.window.as_ref()?;
        let scale = self.scale() as f32;
        let size = window.surface_size();
        #[cfg(not(target_os = "android"))]
        let covered = window.safe_area();
        // A picture moved up for the keyboard says less is covered at the top than is.
        #[cfg(target_os = "ios")]
        let covered = self.apple.covered.filter(|_| self.apple.lifted > 0.0).unwrap_or(covered);
        #[cfg(target_os = "android")]
        let covered = {
            let mut covered = self.covered;
            covered.bottom = covered.bottom.max(self.keyboard);
            covered
        };
        let points = |pixels: u32| pixels as f32 / scale;
        let (side, end) = if self.tv { OVERSCAN } else { (0.0, 0.0) };
        #[cfg(target_os = "ios")]
        let keyboard = self.apple.keyboard;
        #[cfg(not(target_os = "ios"))]
        let keyboard = 0.0;
        Some(Viewport {
            size: (points(size.width), points(size.height)),
            scale,
            insets: Insets {
                top: points(covered.top).max(end).max(self.app.title_bar()),
                right: points(covered.right).max(side),
                bottom: points(covered.bottom).max(end).max(keyboard),
                left: points(covered.left).max(side),
            },
            tv: self.tv,
            comfort: self.comfort,
        })
    }

    fn redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// Gives the window's own strip (its title bar and frame) the app's colours. Before an app has named any, the
    /// strip is solid in the system's light or dark: the window is made see-through, so without this a Mac's title bar
    /// would show what is behind the window.
    fn dress(&self) {
        // An iPhone's clock and battery are drawn over the page, so they go with what is in it.
        #[cfg(target_os = "ios")]
        if let (Some(window), Some((dark, _))) = (&self.window, self.dressed) {
            use winit::platform::ios::{StatusBarStyle, WindowExtIOS};
            window.set_preferred_status_bar_style(if dark {
                StatusBarStyle::LightContent
            } else {
                StatusBarStyle::DarkContent
            });
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
        if let Some(window) = &self.window {
            use winit::window::Theme;
            let asked = self.dressed;
            let dark = asked.map_or_else(|| window.theme() != Some(Theme::Light), |(dark, _)| dark);
            let _colours = asked.map_or_else(
                || {
                    let (ground, words, edge) = if dark { (18, 236, 52) } else { (250, 24, 208) };
                    [ground, words, edge].map(|part| witty_scene::Rgba([part, part, part, 255]))
                },
                |(_, colours)| colours,
            );
            if asked.is_some() {
                window.set_theme(Some(if dark { Theme::Dark } else { Theme::Light }));
            }
            #[cfg(target_os = "macos")]
            tint_title_bar(
                window.as_ref(),
                [_colours[0], _colours[1]],
                (!self.options.own_frame).then_some(&self.title),
            );
            #[cfg(windows)]
            {
                use winit::platform::windows::{Color, WindowExtWindows};
                let [ground, words, edge] =
                    _colours.map(|colour| Color::from_rgb(colour.0[0], colour.0[1], colour.0[2]));
                window.set_title_background_color(Some(ground));
                window.set_title_text_color(words);
                window.set_border_color(Some(edge));
            }
        }
    }

    /// Does what the app asked for while it handled something.
    fn after(&mut self, ask: Ask, event_loop: &dyn ActiveEventLoop) {
        if let Some(title) = ask.title {
            self.set_title(title);
        }
        if let Some(dressed) = ask.dark {
            self.dressed = Some(dressed);
            self.dress();
        }
        if let Some(on) = ask.fullscreen {
            self.set_fullscreen(on);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
        if let (Some(what), Some(window)) = (ask.frame, self.window.clone()) {
            match what {
                crate::FrameDo::Drag => {
                    // The system takes the button from here on: its release may never be heard.
                    self.press = None;
                    if let Err(error) = window.drag_window() {
                        log::warn!("The window can't be moved: {error}");
                    }
                }
                crate::FrameDo::Minimize => window.set_minimized(true),
                crate::FrameDo::ToggleMaximize => match double_click() {
                    DoubleClick::Zoom => window.set_maximized(!window.is_maximized()),
                    DoubleClick::Minimise => window.set_minimized(true),
                    DoubleClick::Nothing => {}
                },
                crate::FrameDo::Close => {
                    let mut ask = Ask::default();
                    if self.app.may_close(&mut ask) {
                        self.close(event_loop);
                    } else {
                        self.after(ask, event_loop);
                    }
                }
            }
        }
        if ask.paste {
            self.paste(event_loop);
        }
        if let Some(url) = ask.link
            && let Err(error) = crate::system::open_link(&url)
        {
            log::warn!("The browser wouldn't open {url}: {error}");
        }
        if let Some(words) = ask.copy {
            match crate::system::copy(&words) {
                Ok(()) => self.say("Copied.".into()),
                Err(error) => log::warn!("The clipboard wouldn't take the words: {error}"),
            }
        }
        if ask.quit {
            // The system ends its apps itself: this one goes out of sight.
            #[cfg(target_os = "android")]
            crate::activity::leave(event_loop);
            #[cfg(not(target_os = "android"))]
            self.close(event_loop);
        }
        if let Some(on) = ask.shown
            && let Some(window) = &self.window
        {
            window.set_visible(on);
        }
        if let Some(on) = ask.small {
            self.set_small(on, event_loop);
        }
        if ask.front
            && let Some(window) = &self.window
        {
            window.set_visible(true);
            window.set_minimized(false);
            window.focus_window();
        }
        if let Some(words) = ask.announce {
            self.say(words);
        }
        if let Some(id) = ask.focus {
            self.focused = Some(id);
            self.layout = true;
        }
        if ask.layout {
            self.layout = true;
        }
        if self.layout || ask.redraw {
            self.redraw();
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        for rumble in ask.rumble {
            self.pads.rumble(rumble);
        }
        #[cfg(target_os = "macos")]
        if let Some(sense) = ask.sense {
            self.apple_pads.sense(sense);
            self.senses_motion = sense.motion;
        }
        #[cfg(target_os = "android")]
        for rumble in ask.rumble {
            use winit::platform::android::ActiveEventLoopExtAndroid;
            self.key_pads.each(|device, held| {
                if let Some(device) = device.filter(|_| held.id == rumble.pad) {
                    let (app, id) = (event_loop.android_app(), device.into_raw());
                    crate::android_pads::shake(app, id, rumble.strong, rumble.weak, rumble.ms);
                }
            });
        }
        #[cfg(target_os = "android")]
        if let Some(sense) = ask.sense {
            use winit::platform::android::ActiveEventLoopExtAndroid;
            if let Some(share) = sense.light {
                self.key_pads.each(|device, _| {
                    if let Some(device) = device {
                        crate::android_pads::light(event_loop.android_app(), device.into_raw(), share);
                    }
                });
            }
            if self.senses_motion && !sense.motion {
                crate::android_pads::rest(event_loop.android_app());
            }
            self.senses_motion = sense.motion;
        }
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        {
            for rumble in ask.rumble {
                self.apple_pads.rumble(rumble);
            }
            if let Some(sense) = ask.sense {
                self.apple_pads.sense(sense);
            }
        }
        if ask.haptic {
            crate::system::haptic_tap();
        }
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        if ask.keyboard {
            self.wants_keyboard = true;
            self.apple.summoned = self.field().or_else(|| self.app.types_into(self.focused, ""));
            self.type_here();
        }
        #[cfg(not(any(target_os = "ios", target_os = "tvos", target_os = "visionos")))]
        if ask.keyboard
            && let Some(window) = &self.window
        {
            self.wants_keyboard = true;
            #[cfg(target_os = "android")]
            {
                let _ = window;
                self.typist.again();
                self.keyboard_for = Some(self.focused);
                self.type_here();
            }
            #[cfg(not(target_os = "android"))]
            #[expect(deprecated, reason = "the replacement needs a cursor, which fields don't have yet")]
            window.set_ime_allowed(true);
        }
        for key in ask.press {
            let Some(key) = crate::keys::pressed(key) else { continue };
            self.key(&Key::Named(key), None, false, event_loop);
            self.let_go(event_loop);
        }
    }

    fn set_title(&mut self, title: String) {
        if let Some(window) = &self.window {
            window.set_title(&title);
        }
        self.title = title;
        // A Mac's title is written with the colours.
        #[cfg(target_os = "macos")]
        self.dress();
    }

    #[cfg_attr(
        any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos"),
        expect(unused_variables)
    )]
    fn set_fullscreen(&mut self, on: bool) {
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
        if let Some(window) = &self.window {
            if on && window.fullscreen().is_none() {
                self.windowed = Some(geometry(window.as_ref()));
            }
            window.set_fullscreen(on.then_some(winit::monitor::Fullscreen::Borderless(None)));
        }
    }

    /// A small window in the bottom right corner that stays over the others, or the window as it was.
    #[cfg_attr(
        any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos"),
        expect(unused_variables)
    )]
    fn set_small(&mut self, on: bool, event_loop: &dyn ActiveEventLoop) {
        #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
        {
            use winit::dpi::{LogicalPosition, LogicalSize};
            use winit::window::WindowLevel;
            let Some(window) = self.window.clone() else { return };
            if on == self.small.is_some() {
                return;
            }
            if on {
                let full = window.fullscreen().is_some();
                let place = self.windowed.filter(|_| full).unwrap_or_else(|| geometry(window.as_ref()));
                self.small = Some(Geometry { fullscreen: full, ..place });
                window.set_fullscreen(None);
                window.set_decorations(false);
                window.set_window_level(WindowLevel::AlwaysOnTop);
                let _ = window.request_surface_size(LogicalSize::new(SMALL.0, SMALL.1).into());
                if let Some(screen) = screens(event_loop).first() {
                    let x = f64::from(screen.x) + f64::from(screen.w) - SMALL.0 - 24.0;
                    let y = f64::from(screen.y) + f64::from(screen.h) - SMALL.1 - 72.0;
                    window.set_outer_position(LogicalPosition::new(x, y).into());
                }
            } else if let Some(place) = self.small.take() {
                window.set_window_level(WindowLevel::Normal);
                window.set_decorations(cfg!(target_os = "macos") || !self.options.own_frame);
                let (width, height) = place.size;
                let _ = window.request_surface_size(LogicalSize::new(width, height).into());
                if let Some((x, y)) = place.position {
                    window.set_outer_position(LogicalPosition::new(x, y).into());
                }
                self.windowed = Some(place);
                if place.fullscreen {
                    self.set_fullscreen(true);
                }
            }
            self.layout = true;
        }
    }

    /// Hides the pointer and the system's bars while there is only a picture, and puts them back.
    fn bare(&mut self) {
        let bare = self.app.bare();
        if bare != self.bare {
            self.bare = bare;
            if let Some(window) = &self.window {
                window.set_cursor_visible(!bare);
                #[cfg(target_os = "ios")]
                {
                    use winit::platform::ios::WindowExtIOS;
                    window.set_prefers_status_bar_hidden(bare);
                    window.set_prefers_home_indicator_hidden(bare);
                }
            }
        }
    }

    /// Keeps where the window is, to give the app when it closes.
    fn remember(&mut self) {
        if self.small.is_some() {
            return;
        }
        if let Some(window) = self.window.as_ref().filter(|window| window.fullscreen().is_none()) {
            self.windowed = Some(geometry(window.as_ref()));
        }
    }

    /// Tells the app the window is going, once, and ends the loop.
    fn close(&mut self, event_loop: &dyn ActiveEventLoop) {
        let first = !std::mem::replace(&mut self.closed, true);
        if let (true, true, Some(window)) =
            (first, cfg!(not(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))), &self.window)
        {
            let fullscreen = window.fullscreen().is_some();
            let place = if fullscreen { self.windowed } else { self.small };
            let place = place.unwrap_or_else(|| geometry(window.as_ref()));
            self.app.closing(&Geometry { fullscreen, ..place });
        }
        event_loop.exit();
    }

    /// Tells a screen reader something, politely, with the next picture of the screen.
    fn say(&mut self, words: String) {
        if !words.trim().is_empty() {
            self.to_say = Some(words);
            self.redraw();
        }
    }

    /// Asks the system what's wanted again. A change lays everything out again.
    fn comfort(&mut self, event_loop: &dyn ActiveEventLoop) {
        let comfort = Comfort::read(event_loop);
        if comfort != self.comfort {
            log::info!("Asked of the system: {comfort:?}");
            self.comfort = comfort;
            self.layout = true;
            self.redraw();
        }
    }

    fn lay_out(&mut self) {
        self.tv = self.is_tv || self.app.television();
        let Some(viewport) = self.viewport() else { return };
        let scene = self.app.scene(&viewport, self.scene.as_ref(), &mut self.text);
        let mut scene = self.app.dress(scene, &viewport, self.scene.as_ref(), &mut self.text);
        let there = |id: &NodeId| scene.node(*id).is_some_and(|node| node.focus.is_some());
        let same = self.scene.as_ref().is_some_and(|before| before.id == scene.id);
        if let (false, Some(before), Some(focused)) = (same, &self.scene, self.focused) {
            self.places.insert(before.id, focused);
        }
        // Something focused that has scrolled far out of sight isn't in the scene, and keeps focus for when it's back.
        let kept = self.focused.filter(|id| there(id) || (same && scene.outgrown_by(*id, self.scene.as_ref())));
        // What had focus on this screen has gone: to the nearest there is now, unless it starts somewhere else too.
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
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        crate::presses::take_back(self.app.goes_back());
        // Another screen is a change that people who can't see it have to be told of.
        if !same {
            self.to_say = Some(scene.title.clone()).filter(|title| !title.trim().is_empty()).or(self.to_say.take());
        }
        self.layout = false;
        // The app hears where focus is however it got there; what that changes is in the next scene.
        if let Some(id) = moved {
            self.typed_here = false;
            self.layout |= self.app.focused(&scene, id);
            if self.layout {
                self.redraw();
            }
        }
        // The field that is typed in is never under the keyboard, on a screen that can't scroll it out either.
        #[cfg(target_os = "android")]
        if self.keyboard > 0
            && let Some(id) = self.focused.filter(|id| scene.node(*id).is_some_and(is_field))
        {
            scene.clear_of(id, self.keyboard as f32 / viewport.scale);
        }
        self.scene = Some(scene);
        #[cfg(target_os = "ios")]
        self.clear_keyboard();
        self.type_here();
    }

    /// Tells the keyboard on the screen which field is typed in, and what is in it.
    #[cfg(target_os = "android")]
    fn type_here(&mut self) {
        use crate::typing::Field;
        let asked = self.keyboard_for.is_some_and(|from| from == self.focused);
        if !asked {
            self.keyboard_for = None;
        }
        let id = self.field().or_else(|| self.takes("").filter(|_| asked)).filter(|_| self.wants_keyboard);
        let field = id.map(|id| {
            let node = self.scene.as_ref().and_then(|scene| scene.node(id));
            Field::of(id, node.and_then(|node| node.access.as_ref()))
        });
        let typing = field.is_some();
        let Some(what) = self.typist.wants(field, !self.layout) else { return };
        if self.java.as_ref().is_some_and(|app| crate::typing::tell(app, &what)) {
            return;
        }
        if let Some(window) = &self.window {
            #[expect(deprecated, reason = "the replacement needs a cursor, which fields don't have yet")]
            window.set_ime_allowed(typing);
        }
    }

    /// Does what was typed on the keyboard on the screen since the last time, and makes room for it.
    #[cfg(target_os = "android")]
    fn typed_on_screen(&mut self, event_loop: &dyn ActiveEventLoop) {
        use crate::typing::Heard;
        for heard in crate::typing::take() {
            match heard {
                Heard::Typed { session, serial, erased, words } => {
                    let Some(id) = self.typist.typed(session, serial, erased, &words) else { continue };
                    if self.takes("") != Some(id) {
                        continue;
                    }
                    for _ in 0..erased {
                        self.tell(Event::Erase(id), event_loop);
                    }
                    self.typed(&words, event_loop);
                    // The words are the app's to change: they are compared once it has drawn them.
                    self.layout = true;
                    self.redraw();
                }
                Heard::Enter { session } => {
                    let Some(id) = self.typist.entered(session) else { continue };
                    if self.takes("") != Some(id) {
                        continue;
                    }
                    let before = self.focused;
                    self.confirm(event_loop);
                    self.typist.changed();
                    // Done here, unless there is another field to go on with.
                    if self.focused == before {
                        self.wants_keyboard = false;
                        self.type_here();
                    }
                }
            }
        }
        let keyboard = crate::typing::covered();
        if keyboard != self.keyboard {
            // Put away with Back on a TV: the next press on the field brings it again.
            if keyboard == 0 && self.is_tv && self.typist.on() {
                self.wants_keyboard = false;
                self.type_here();
            }
            self.keyboard = keyboard;
            self.layout = true;
            self.redraw();
        }
    }

    /// Turns the system's text input on while a text field has focus.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
    fn type_here(&self) {
        let typing = self.wants_keyboard && self.field().is_some();
        if let Some(window) = &self.window {
            #[expect(deprecated, reason = "the replacement needs a cursor, which fields don't have yet")]
            window.set_ime_allowed(typing);
        }
    }

    /// Puts the system's own field and keyboard where the field with focus is, or puts them away.
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    fn type_here(&self) {
        let field = self.field().or(self.apple.summoned);
        let (true, Some(field), Some(scene)) = (self.wants_keyboard, field, &self.scene) else {
            return crate::uikit_input::stop_typing();
        };
        let node = scene.node(field);
        let hint = self.app.field_hint(scene, field);
        let value = node.and_then(|node| node.access.as_ref()?.value.clone());
        // A code's boxes say in words what they hold, so what is typed here is all there is to go by.
        let text = value.filter(|_| hint != crate::FieldHint::OneTimeCode).map(|value| {
            match crate::hidden_count(&value).filter(|_| hint.secret()) {
                Some(count) => "•".repeat(count),
                None => value,
            }
        });
        let rect = node.map(|node| scene.on_screen(node).0).unwrap_or_default();
        let plain = !matches!(hint, crate::FieldHint::Text) || self.app.plain_typing(field);
        let rect = (rect.x, rect.y, rect.w, rect.h);
        crate::uikit_input::type_in(&crate::uikit_input::Typing { field, hint, text, plain, rect });
    }

    /// Keeps the field that is typed in above the keyboard: by scrolling to it, and where that isn't enough, by moving
    /// the whole picture up.
    #[cfg(target_os = "ios")]
    fn clear_keyboard(&mut self) {
        let keyboard = self.apple.keyboard;
        let field = self.field().filter(|_| keyboard > 0.0 && self.wants_keyboard);
        let tall = self.viewport().map(|viewport| viewport.size.1);
        let mut lift = 0.0;
        if let (Some(field), Some(tall), Some(scene)) = (field, tall, &mut self.scene) {
            self.app.reveal(scene, field);
            if let Some(node) = scene.node(field) {
                let foot = scene.on_screen(node).0.bottom();
                lift = (foot + 12.0 - (tall - keyboard)).clamp(0.0, keyboard);
            }
        }
        if self.apple.lifted == 0.0 {
            self.apple.covered = self.window.as_ref().map(|window| window.safe_area());
        }
        self.apple.lifted = lift;
        crate::uikit_input::lift(lift);
    }

    /// Does what UIKit heard.
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    fn heard(&mut self, heard: crate::uikit_input::Heard, event_loop: &dyn ActiveEventLoop) {
        use crate::uikit_input::Heard;
        match heard {
            Heard::Key { code, key, text, modifiers, down } => {
                self.modifiers = modifiers;
                if self.app.plays() && self.play(Input::Key { code: code.to_owned(), down }, event_loop) {
                    return;
                }
                if down {
                    self.asked = Some(Instant::now());
                    let modifier =
                        matches!(key, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Meta));
                    if modifier {
                        return;
                    }
                    self.used(Hand::Keyboard);
                    self.apple.repeat = match key {
                        Key::Named(named) if repeats(named) => Some((named, Instant::now() + REPEAT.0)),
                        _ => None,
                    };
                    self.key(&key, text.as_deref(), false, event_loop);
                    // Nothing else asks for a new picture after a key the system handed over.
                    self.layout = true;
                    self.redraw();
                } else {
                    if matches!(key, Key::Named(named) if self.apple.repeat.is_some_and(|(held, _)| held == named)) {
                        self.apple.repeat = None;
                    }
                    if key == Key::Named(NamedKey::Enter) {
                        self.let_go(event_loop);
                    }
                }
            }
            Heard::Edit { field, erase, add } => {
                self.wants_keyboard = true;
                self.typed_here = true;
                for _ in 0..erase {
                    self.tell(Event::Erase(field), event_loop);
                }
                let add: String = add.chars().filter(|c| !c.is_control()).collect();
                if !add.is_empty() {
                    self.tell(Event::Type(field, add), event_loop);
                }
                // The app may have taken less than was typed: the next picture puts the system's field right.
                self.layout = true;
                self.redraw();
            }
            Heard::Return(field) => {
                self.typed_here = true;
                if self.field() == Some(field) {
                    self.confirm(event_loop);
                    if self.field() != Some(field) {
                        return;
                    }
                }
                self.wants_keyboard = false;
                self.apple.summoned = None;
                self.type_here();
            }
            Heard::Dismissed => {
                self.wants_keyboard = false;
                self.apple.summoned = None;
                self.type_here();
                crate::uikit_input::take_keys();
                self.redraw();
            }
            #[cfg(target_os = "tvos")]
            Heard::Swipe(swipe) => self.swipe(swipe, event_loop),
            #[cfg(not(target_os = "tvos"))]
            Heard::Hover(at) => match at {
                Some(at) => {
                    let at = self.physical(at);
                    // A button held down is followed by its touch.
                    if self.press.is_none() {
                        self.moved(at, false, event_loop);
                    }
                }
                None => self.hover(None),
            },
            #[cfg(not(target_os = "tvos"))]
            Heard::Scroll { at, by } => {
                self.pointer = self.physical(at);
                let delta = self.physical(by);
                let delta = MouseScrollDelta::PixelDelta(delta);
                self.wheel(delta, event_loop);
            }
            #[cfg(not(target_os = "tvos"))]
            Heard::Context(at) => {
                self.used(Hand::Pointer);
                self.context_at(self.physical(at), event_loop);
            }
            #[cfg(target_os = "ios")]
            Heard::Keyboard(height) => {
                if height != self.apple.keyboard {
                    self.apple.keyboard = height;
                    self.layout = true;
                    self.redraw();
                }
            }
            Heard::Pad { button, down, kind, right_confirms } => {
                self.pad(button, down, kind, right_confirms, event_loop);
            }
        }
    }

    /// Points of the view as winit's pixels.
    #[cfg(any(target_os = "ios", target_os = "visionos"))]
    fn physical(&self, (x, y): (f64, f64)) -> PhysicalPosition<f64> {
        let scale = self.scale();
        PhysicalPosition::new(x * scale, y * scale)
    }

    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    fn pad(
        &mut self,
        button: crate::uikit_input::PadButton,
        down: bool,
        kind: crate::Pad,
        right_confirms: bool,
        event_loop: &dyn ActiveEventLoop,
    ) {
        use crate::Button;
        use crate::uikit_input::PadButton;
        // A game reads its controllers itself.
        if self.app.plays() {
            return;
        }
        let swapped = right_confirms != crate::confirm_swapped();
        let (key, other) = match button {
            PadButton::Up => (Some(NamedKey::ArrowUp), None),
            PadButton::Down => (Some(NamedKey::ArrowDown), None),
            PadButton::Left => (Some(NamedKey::ArrowLeft), None),
            PadButton::Right => (Some(NamedKey::ArrowRight), None),
            PadButton::South => (Some(if swapped { NamedKey::GoBack } else { NamedKey::Enter }), None),
            PadButton::East => (Some(if swapped { NamedKey::Enter } else { NamedKey::GoBack }), None),
            PadButton::West => (None, Some(Button::Options)),
            PadButton::North => (None, Some(Button::Search)),
            PadButton::LeftBumper => (None, Some(Button::LeftBumper)),
            PadButton::RightBumper => (None, Some(Button::RightBumper)),
            PadButton::LeftTrigger => (None, Some(Button::LeftTrigger)),
            PadButton::RightTrigger => (None, Some(Button::RightTrigger)),
            PadButton::Menu => (None, Some(Button::Menu)),
        };
        if down {
            self.used(Hand::Pad(kind));
        }
        // The system's own name for the same button, by where it is and not by what it is made to do here.
        #[cfg(target_os = "ios")]
        {
            let same = match button {
                PadButton::Up => Some(NamedKey::ArrowUp),
                PadButton::Down => Some(NamedKey::ArrowDown),
                PadButton::Left => Some(NamedKey::ArrowLeft),
                PadButton::Right => Some(NamedKey::ArrowRight),
                PadButton::South => Some(NamedKey::Select),
                PadButton::East | PadButton::Menu => Some(NamedKey::GoBack),
                PadButton::West => Some(NamedKey::MediaPlayPause),
                _ => None,
            };
            if let Some(same) = same {
                self.apple.pad_keys.retain(|(each, _)| *each != same);
                self.apple.pad_keys.push((same, (!down).then(Instant::now)));
            }
        }
        match (key, other) {
            (Some(key), _) if down => {
                self.apple.repeat = repeats(key).then(|| (key, Instant::now() + REPEAT.0));
                self.key(&Key::Named(key), None, false, event_loop);
            }
            (Some(key), _) => {
                if self.apple.repeat.is_some_and(|(held, _)| held == key) {
                    self.apple.repeat = None;
                }
                if key == NamedKey::Enter {
                    self.let_go(event_loop);
                }
            }
            (None, Some(other)) if down => self.button(other, event_loop),
            _ => {}
        }
    }

    /// Whether a press the system tells of is a controller's, which was heard from the controller already.
    #[cfg(target_os = "ios")]
    fn of_a_pad(&self, key: NamedKey) -> bool {
        let key = if key == NamedKey::ContextMenu { NamedKey::GoBack } else { key };
        self.apple
            .pad_keys
            .iter()
            .any(|(each, let_go)| *each == key && let_go.is_none_or(|at| at.elapsed() < Duration::from_millis(300)))
    }

    /// A finger on a Siri Remote moves focus a step for so far along, and on a slider or seek bar in finer steps.
    #[cfg(target_os = "tvos")]
    fn swipe(&mut self, swipe: crate::uikit_input::Swipe, event_loop: &dyn ActiveEventLoop) {
        use crate::uikit_input::Swipe;
        // A game reads the remote's surface itself.
        if self.app.plays() {
            return;
        }
        let slider = self
            .focused
            .zip(self.scene.as_ref())
            .and_then(|(id, scene)| scene.node(id)?.access.as_ref())
            .is_some_and(|access| access.role == Role::Slider);
        match swipe {
            Swipe::Began => {
                (self.apple.swipe, self.apple.across, self.apple.fling) = ((0.0, 0.0), None, None);
            }
            Swipe::Moved(x, y) => {
                let (dx, dy) = (x - self.apple.swipe.0, y - self.apple.swipe.1);
                if dx.abs().max(dy.abs()) < 60.0 {
                    return;
                }
                let across = *self.apple.across.get_or_insert(dx.abs() > dy.abs());
                // Turning the corner takes a clear move the other way.
                let turned = if across {
                    dy.abs() > dx.abs() * 2.0 && dy.abs() > 200.0
                } else {
                    dx.abs() > dy.abs() * 2.0 && dx.abs() > 220.0
                };
                let across = if turned { !across } else { across };
                self.apple.across = Some(across);
                let step = match (across, slider) {
                    (true, true) => 90.0,
                    (true, false) => 250.0,
                    (false, _) => 200.0,
                };
                let far = if across { dx } else { dy };
                let key = match (across, far > 0.0) {
                    (true, true) => NamedKey::ArrowRight,
                    (true, false) => NamedKey::ArrowLeft,
                    (false, true) => NamedKey::ArrowDown,
                    (false, false) => NamedKey::ArrowUp,
                };
                let steps = (far.abs() / step) as u32;
                if steps == 0 {
                    return;
                }
                let used = f64::from(steps) * step * far.signum();
                self.apple.swipe = if across { (self.apple.swipe.0 + used, y) } else { (x, self.apple.swipe.1 + used) };
                self.used(Hand::Remote);
                for _ in 0..steps.min(4) {
                    self.key(&Key::Named(key), None, false, event_loop);
                }
            }
            Swipe::Ended(x, y) => {
                let Some(across) = self.apple.across else { return };
                let speed = if across { x } else { y };
                if slider || speed.abs() < 1800.0 {
                    return;
                }
                let key = match (across, speed > 0.0) {
                    (true, true) => NamedKey::ArrowRight,
                    (true, false) => NamedKey::ArrowLeft,
                    (false, true) => NamedKey::ArrowDown,
                    (false, false) => NamedKey::ArrowUp,
                };
                let left = ((speed.abs() / 1500.0) as u32).clamp(1, 7);
                let gap = Duration::from_millis(70);
                self.apple.fling = Some((key, left, Instant::now() + gap, gap));
            }
        }
    }

    /// Counts a key that is held, and what is left of a swipe. Returns when there is next something to count.
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    fn apple_timers(&mut self, event_loop: &dyn ActiveEventLoop) -> Option<Instant> {
        let now = Instant::now();
        if let Some((key, _)) = self.apple.repeat.filter(|(_, at)| *at <= now) {
            self.apple.repeat = Some((key, now + REPEAT.1));
            self.key(&Key::Named(key), None, true, event_loop);
        }
        let next = self.apple.repeat.map(|(_, at)| at);
        #[cfg(target_os = "tvos")]
        {
            if let Some((key, left, _, gap)) = self.apple.fling.filter(|fling| fling.2 <= now) {
                let gap = gap.mul_f32(1.25);
                self.apple.fling = (left > 1).then(|| (key, left - 1, now + gap, gap));
                self.key(&Key::Named(key), None, false, event_loop);
            }
            return next.into_iter().chain(self.apple.fling.map(|fling| fling.2)).min();
        }
        #[cfg(not(target_os = "tvos"))]
        next
    }

    fn focus(&mut self, id: NodeId) {
        let Some(scene) = &mut self.scene else { return };
        self.typed_here &= self.focused == Some(id);
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        if self.focused != Some(id) {
            self.apple.summoned = None;
        }
        self.focused = Some(id);
        if let Some(row) = scene.node(id).and_then(|node| node.focus.as_ref()?.group.clone()) {
            // Screens come and go; only the last ones are worth remembering.
            if self.rows.len() > 512 {
                self.rows.clear();
            }
            self.rows.insert((scene.id, row), id);
        }
        self.layout |= self.app.focused(scene, id);
        self.app.reveal(scene, id);
        self.layout |= scene.outgrown() | self.app.scrolled(scene);
        // Another field may need the screen elsewhere to be seen above the keyboard.
        #[cfg(target_os = "android")]
        {
            self.layout |= self.keyboard > 0;
        }
        self.type_here();
        self.redraw();
    }

    fn act(&mut self, action: Action, event_loop: &dyn ActiveEventLoop) {
        let mut ask = Ask::default();
        self.app.act(action, &mut ask);
        self.after(ask, event_loop);
    }

    fn tell(&mut self, event: Event, event_loop: &dyn ActiveEventLoop) -> bool {
        let mut ask = Ask::default();
        let taken = self.app.event(event, &mut ask);
        self.after(ask, event_loop);
        taken
    }

    /// Where focus goes. The app may know better than the scene's order does.
    fn next(&self, direction: Direction) -> Option<NodeId> {
        let scene = self.scene.as_ref()?;
        let Some(from) = self.focused.filter(|id| scene.node(*id).is_some()) else {
            // Nothing has it: where it starts, or else at the first thing there is.
            return witty_scene::step(scene, None, direction);
        };
        self.app.next(scene, from, direction).or_else(|| {
            let left = |row: &str| self.rows.get(&(scene.id, row.to_owned())).copied();
            witty_scene::step_with(scene, Some(from), direction, &left)
        })
    }

    fn go(&mut self, direction: Direction, event: Option<Event>, event_loop: &dyn ActiveEventLoop) {
        self.ring = true;
        let kept = self
            .focused
            .zip(self.scene.as_ref())
            .is_some_and(|(from, scene)| scene.node(from).is_some() && self.app.keeps(scene, from, direction));
        // Focus was paged out of sight: back towards it first.
        if !kept && self.away(direction) {
            return self.page(if direction == Direction::Up { -NUDGE } else { NUDGE });
        }
        // A box that scrolls by itself, such as a log, does so before focus goes on.
        if !kept
            && let (Some(from), Some(scene)) = (self.focused, &mut self.scene)
            && scene.scroll_box(from, direction)
        {
            self.layout |= scene.outgrown() | self.app.scrolled(scene);
            return self.redraw();
        }
        let next = if kept { None } else { self.next(direction) };
        let stays = next.is_some() && next == self.focused;
        match next.filter(|_| !stays) {
            Some(id) => self.focus(id),
            None => {
                let taken = !stays && event.is_some_and(|event| self.tell(event, event_loop));
                // Nothing that way to go to, but there may be more to see.
                match direction {
                    Direction::Up if !taken && !kept => self.page(-NUDGE),
                    Direction::Down if !taken && !kept => self.page(NUDGE),
                    _ => {}
                }
                self.redraw();
            }
        }
    }

    /// Whether what has focus is out of sight in this direction, after the screen was paged.
    fn away(&self, direction: Direction) -> bool {
        let at = self.focused.zip(self.scene.as_ref()).and_then(|(id, scene)| Some(scene.on_screen(scene.node(id)?)));
        at.is_some_and(|(rect, clip)| match direction {
            Direction::Up => rect.bottom() <= clip.y,
            Direction::Down => rect.y >= clip.bottom(),
            _ => false,
        })
    }

    /// OK went down: at once, or when it is let go where holding it asks what can be done. A key that repeats while it
    /// is held presses once.
    fn ok(&mut self, held: bool, event_loop: &dyn ActiveEventLoop) {
        if held || self.ok.is_some() {
            return;
        }
        match self.focused.filter(|id| self.app.offers(*id)) {
            Some(id) => self.ok = Some((id, Instant::now() + HOLD)),
            None => self.confirm(event_loop),
        }
    }

    /// OK was let go: it was a press, unless it was held long enough to be something else.
    fn let_go(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.ok.take().is_some_and(|(id, _)| self.focused == Some(id)) {
            self.confirm(event_loop);
        }
    }

    /// Notes what was used, for the names of the keys on the screen.
    fn used(&mut self, hand: Hand) {
        if self.hand != hand {
            self.hand = hand;
            if self.app.in_hand(hand) {
                self.layout = true;
                self.redraw();
            }
        }
    }

    fn confirm(&mut self, event_loop: &dyn ActiveEventLoop) {
        let action = self.focused.zip(self.scene.as_ref()).and_then(|(id, scene)| scene.node(id)?.action.clone());
        self.ring = true;
        // With nothing typed yet, on a TV or with a controller, a press on a field is to type in it.
        // An Apple TV has the system's keyboard, which also takes typing from a phone and dictation.
        // Search is the exception there: its results come in beside the app's own keyboard as each letter is chosen.
        let own = |field: NodeId| {
            cfg!(not(target_os = "tvos"))
                || self
                    .scene
                    .as_ref()
                    .is_some_and(|scene| crate::FieldHint::of(scene, field) == crate::FieldHint::Search)
        };
        if let Some(field) = self
            .field()
            .filter(|field| own(*field) && !self.typed_here && (self.tv || matches!(self.hand, Hand::Pad(_))))
            && self.tell(Event::Typing(field), event_loop)
        {
            return;
        }
        // Where the app has no keyboard for it, the first press on a TV opens the system's.
        if self.field().is_some() && !self.wants_keyboard && cfg!(any(target_os = "android", target_os = "tvos")) {
            self.wants_keyboard = true;
            return self.type_here();
        }
        match action {
            Some(action) => self.act(action, event_loop),
            None => drop(self.tell(Event::PlayPause, event_loop)),
        }
    }

    /// The text field that has focus.
    fn field(&self) -> Option<NodeId> {
        let id = self.focused?;
        is_field(self.scene.as_ref()?.node(id)?).then_some(id)
    }

    /// The field that takes these words: the one that has focus, or the one the app names.
    fn takes(&self, words: &str) -> Option<NodeId> {
        self.field().or_else(|| self.app.types_into(self.focused, words))
    }

    fn typed(&mut self, words: &str, event_loop: &dyn ActiveEventLoop) {
        for part in words.split_inclusive(['\n', '\r']) {
            let line = part.trim_end_matches(['\n', '\r']);
            if let (Some(field), false) = (self.takes(line), line.is_empty() || line.chars().any(char::is_control)) {
                self.wants_keyboard = true;
                self.typed_here = true;
                self.tell(Event::Type(field, line.to_owned()), event_loop);
            }
            // On-screen keyboards type their Return key.
            if line.len() < part.len() {
                self.confirm(event_loop);
            }
        }
    }

    /// `held` is a key that is being held down, or that a remote's button held down made.
    fn key(&mut self, key: &Key, typed: Option<&str>, held: bool, event_loop: &dyn ActiveEventLoop) {
        let own = self.options.own_keys;
        let modifiers = Modifiers::of(self.modifiers);
        let command = self.modifiers.control_key() || self.modifiers.meta_key();
        let plain = key_of(key);
        let tell = |shell: &mut Self, key: Option<crate::Key>| {
            if let Some(key) = key {
                let Modifiers { ctrl, shift, alt } = modifiers;
                shell.tell(Event::Key { key, ctrl, shift, alt }, event_loop);
            }
        };
        // Paste goes into the field that has focus.
        if command && self.field().is_some() && matches!(key, Key::Character(c) if c.eq_ignore_ascii_case("v")) {
            return self.paste(event_loop);
        }
        // Shortcuts are the app's, whatever has focus.
        if command {
            if matches!(key, Key::Character(letter) if letter.eq_ignore_ascii_case("v"))
                && self.field().is_some()
                && let Some(words) = crate::system::pasted()
            {
                // A field is one line, so what is pasted is too, and it doesn't press Return.
                let line: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
                return self.typed(line.trim(), event_loop);
            }
            return tell(self, plain);
        }
        // The keyboard on the screen has to hear what a real one did to the field.
        #[cfg(target_os = "android")]
        if matches!(key, Key::Character(_) | Key::Named(NamedKey::Backspace)) {
            self.typist.changed();
        }
        let Key::Named(named) = key else {
            match typed {
                Some(words) if self.takes(words).is_some() => self.typed(words, event_loop),
                Some(" ") if !own => self.confirm(event_loop),
                Some("c" | "C")
                    if !own && !self.modifiers.alt_key() && !self.focused.is_some_and(|id| self.app.long_list(id)) =>
                {
                    self.tell(Event::Customise, event_loop);
                }
                _ if self.field().is_none() => tell(self, plain),
                _ => {}
            }
            return;
        };
        match named {
            NamedKey::ArrowUp => self.go(Direction::Up, Some(Event::Up), event_loop),
            NamedKey::ArrowDown => self.go(Direction::Down, Some(Event::Down), event_loop),
            // Once a press, however long it is held.
            NamedKey::ArrowLeft if !own && left_goes_back(modifiers.alt, self.field().is_some()) => {
                if !held {
                    self.tell(Event::Back, event_loop);
                }
            }
            NamedKey::ArrowLeft => {
                let before = self.focused;
                if held && let Some(from) = before.filter(|id| self.next(Direction::Left).is_none_or(|to| to == *id)) {
                    let mut ask = Ask::default();
                    let taken = self.app.held_left(from, &mut ask);
                    self.after(ask, event_loop);
                    if taken {
                        return;
                    }
                }
                self.go(Direction::Left, Some(Event::Left), event_loop);
            }
            NamedKey::ArrowRight => self.go(Direction::Right, Some(Event::Right), event_loop),
            NamedKey::Tab if self.modifiers.shift_key() => self.go(Direction::Previous, None, event_loop),
            NamedKey::Tab => self.go(Direction::Next, None, event_loop),
            NamedKey::Enter | NamedKey::Select => self.ok(held, event_loop),
            NamedKey::BrowserSearch => drop(self.tell(Event::Button(crate::Button::Search), event_loop)),
            NamedKey::Escape | NamedKey::BrowserBack | NamedKey::GoBack => {
                #[cfg(target_os = "android")]
                if !self.app.goes_back() {
                    return crate::activity::leave(event_loop);
                }
                self.tell(Event::Back, event_loop);
            }
            NamedKey::ContextMenu if held => {
                if !self.context(event_loop) {
                    self.tell(Event::Customise, event_loop);
                }
            }
            NamedKey::ContextMenu => {
                if !self.context(event_loop) {
                    tell(self, plain);
                }
            }
            NamedKey::F10 if self.modifiers.shift_key() => {
                if !self.context(event_loop) {
                    tell(self, plain);
                }
            }
            NamedKey::MediaPlayPause if own => tell(self, plain),
            NamedKey::MediaPlayPause | NamedKey::MediaPlay | NamedKey::MediaPause => {
                self.tell(Event::PlayPause, event_loop);
            }
            NamedKey::Backspace if self.takes("").is_some() => {
                if let Some(field) = self.takes("") {
                    self.tell(Event::Erase(field), event_loop);
                }
            }
            NamedKey::Backspace | NamedKey::Delete if self.field().is_none() => {
                let taken = self.focused.is_some_and(|id| self.tell(Event::Remove(id), event_loop));
                if !taken {
                    tell(self, plain);
                }
            }
            NamedKey::PageUp | NamedKey::PageDown | NamedKey::Home if self.field().is_none() => {
                let Some(key) = plain else { return };
                let Modifiers { ctrl, shift, alt } = modifiers;
                if !self.tell(Event::Key { key, ctrl, shift, alt }, event_loop) {
                    self.page(match named {
                        NamedKey::PageUp => -PAGE,
                        NamedKey::PageDown => PAGE,
                        _ => f32::NEG_INFINITY,
                    });
                }
            }
            _ => tell(self, plain),
        }
    }

    /// Types the words of the clipboard, on one line, as a field takes them.
    fn paste(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.field().is_none() {
            return;
        }
        match crate::system::paste() {
            Ok(words) => {
                let words: String = words.chars().filter(|c| !c.is_control()).collect();
                if !words.is_empty() {
                    #[cfg(target_os = "android")]
                    self.typist.changed();
                    self.typed(&words, event_loop);
                }
            }
            Err(error) => log::info!("Nothing to paste: {error}"),
        }
    }

    /// Whether the window has no frame of the system's and may be sized by its edges now.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
    fn pullable(&self) -> Option<&Arc<dyn Window>> {
        let free = self.options.own_frame && self.small.is_none();
        self.window.as_ref().filter(|window| free && !window.is_maximized() && window.fullscreen().is_none())
    }

    /// A right click at this place.
    fn context_at(&mut self, position: PhysicalPosition<f64>, event_loop: &dyn ActiveEventLoop) {
        let (x, y) = self.points(position);
        let on = self.scene.as_ref().and_then(|scene| scene.hit(x, y)).map(|node| node.id);
        if let Some(id) = on {
            self.app.pointing(x, y);
            self.context_of(id, event_loop);
        }
    }

    /// A wheel, or two fingers on a trackpad.
    fn wheel(&mut self, delta: MouseScrollDelta, event_loop: &dyn ActiveEventLoop) {
        let scale = self.scale();
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x * NOTCH, y * NOTCH),
            MouseScrollDelta::PixelDelta(by) => ((by.x / scale) as f32, (by.y / scale) as f32),
            _ => return,
        };
        let mut ask = Ask::default();
        if Modifiers::of(self.modifiers).ctrl {
            let (x, y) = self.points(self.pointer);
            if self.app.pinched((dy / NOTCH * 0.15).exp(), x, y, &mut ask) {
                return self.after(ask, event_loop);
            }
        }
        if !self.scroll(self.pointer, -dx, -dy) {
            self.app.wheeled(-dx, -dy, &mut ask);
            self.after(ask, event_loop);
        }
    }

    /// Asks the app what can be done with what has focus. `false` when it has nothing to say to that.
    fn context(&mut self, event_loop: &dyn ActiveEventLoop) -> bool {
        self.focused.is_some_and(|id| self.tell(Event::Context(id), event_loop))
    }

    /// Asks the app what can be done with something that was pointed at, which gets focus when it can have it.
    fn context_of(&mut self, id: NodeId, event_loop: &dyn ActiveEventLoop) -> bool {
        if self.scene.as_ref().and_then(|scene| scene.node(id)).is_some_and(|node| node.focus.is_some()) {
            self.ring = false;
            self.focus(id);
        }
        self.tell(Event::Context(id), event_loop)
    }

    /// Scrolls the screen by a part of what it shows of it, or to its top.
    fn page(&mut self, by: f32) {
        let Some(scene) = &mut self.scene else { return };
        let Some(first) = scene.scrollers.first().filter(|first| first.axis == Axis::Vertical) else { return };
        let view = first.viewport;
        let by = if by.is_finite() { view.h * by } else { -first.offset };
        if scene.scroll_at(view.x + view.w / 2.0, view.y + view.h / 2.0, 0.0, by) {
            self.layout |= scene.outgrown() | self.app.scrolled(scene);
            self.redraw();
        }
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    fn controllers(&mut self, event_loop: &dyn ActiveEventLoop) {
        let plays = self.app.plays();
        self.pads.whole(plays);
        if plays {
            #[cfg_attr(not(target_os = "macos"), expect(unused_mut, reason = "only a Mac adds to them"))]
            let mut held = self.pads.held();
            // The same controllers in the same order, as the two readers both find them.
            #[cfg(target_os = "macos")]
            if self.senses_motion {
                for (pad, other) in held.iter_mut().zip(self.apple_pads.read()) {
                    pad.motion = other.motion;
                }
            }
            if self.play(Input::Pads(held), event_loop) {
                self.pads.take();
                return;
            }
        }
        for press in self.pads.take() {
            self.used(Hand::Pad(self.pads.kind()));
            match press {
                crate::pads::Press::Key(key) => {
                    // The same arrow again this soon is one that is held down.
                    let now = Instant::now();
                    let again = self.arrow.replace((key, now)).is_some_and(|(before, at)| {
                        before == key && now.duration_since(at) < Duration::from_millis(450)
                    });
                    let held = again && !matches!(key, NamedKey::Enter | NamedKey::Escape);
                    self.key(&Key::Named(key), None, held, event_loop);
                }
                crate::pads::Press::LetGo => self.let_go(event_loop),
                crate::pads::Press::Button(button) => self.button(button, event_loop),
            }
        }
    }

    /// A button of a controller: the app's, or else what the window does with it.
    // An Apple TV and a Vision Pro tell of a controller's buttons as presses.
    #[cfg_attr(any(target_os = "tvos", target_os = "visionos"), allow(dead_code))]
    fn button(&mut self, button: crate::Button, event_loop: &dyn ActiveEventLoop) {
        use crate::Button;
        // What can be done with what has focus comes before arranging the page it is on.
        if button == Button::Options && self.focused.is_some_and(|id| self.app.offers(id)) && self.context(event_loop) {
            return;
        }
        if !self.tell(Event::Button(button), event_loop) {
            match button {
                Button::LeftTrigger => self.page(-PAGE),
                Button::RightTrigger => self.page(PAGE),
                Button::RightStick => self.page(f32::NEG_INFINITY),
                Button::Options => drop(self.context(event_loop)),
                _ => {}
            }
        }
    }

    /// Tells a game what the hands did.
    fn play(&mut self, input: Input, event_loop: &dyn ActiveEventLoop) -> bool {
        let mut ask = Ask::default();
        let taken = self.app.played(input, &mut ask);
        self.after(ask, event_loop);
        taken
    }

    /// Asks Android about its controllers, when there is a new one, and now and then for their batteries.
    #[cfg(target_os = "android")]
    fn tell_pads(&mut self, event_loop: &dyn ActiveEventLoop) {
        use winit::platform::android::ActiveEventLoopExtAndroid;
        let count = self.key_pads.all().len();
        let known = |(before, at): (usize, Instant)| before == count && at.elapsed() < Duration::from_secs(60);
        if self.pads_told.is_some_and(known) {
            return;
        }
        self.pads_told = Some((count, Instant::now()));
        self.key_pads.each(|device, held| {
            if let Some(device) = device {
                crate::android_pads::describe(event_loop.android_app(), device.into_raw(), held);
            }
        });
    }

    /// A key, for a game. `true` when it took it. One that goes up is always said, so that nothing stays held.
    fn game_key(
        &mut self,
        _device: Option<winit::event::DeviceId>,
        event: &winit::event::KeyEvent,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        if !self.app.plays() {
            return false;
        }
        let down = event.state == ElementState::Pressed;
        let code = match event.physical_key {
            PhysicalKey::Code(code) => format!("{code:?}"),
            PhysicalKey::Unidentified(_) => String::new(),
        };
        #[cfg(target_os = "android")]
        {
            let native = match event.physical_key {
                PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Android(native)) => Some(native),
                _ => None,
            };
            if self.key_pads.key(_device, native, &code, down) {
                self.tell_pads(event_loop);
                let held = self.key_pads.all();
                return self.play(Input::Pads(held), event_loop);
            }
        }
        if code.is_empty() {
            return false;
        }
        // Held down it repeats, which says nothing new, and isn't a press of anything else either.
        event.repeat || self.play(Input::Key { code, down }, event_loop)
    }

    /// A finger or the mouse, for a game. `true` when it took it.
    fn game_finger(
        &mut self,
        id: u64,
        position: PhysicalPosition<f64>,
        phase: Phase,
        event_loop: &dyn ActiveEventLoop,
    ) -> bool {
        let took = self.fingers.contains(&id);
        // One the game didn't take when it went down is the app's until it lifts.
        if !took && (phase != Phase::Down || !self.app.plays()) {
            return false;
        }
        let (x, y) = self.points(position);
        let taken = self.play(Input::Finger { id, x, y, phase }, event_loop);
        match phase {
            Phase::Down if taken && !took => self.fingers.push(id),
            Phase::Up => self.fingers.retain(|each| *each != id),
            _ => {}
        }
        took || taken
    }

    fn points(&self, position: PhysicalPosition<f64>) -> (f32, f32) {
        let scale = self.scale();
        ((position.x / scale) as f32, (position.y / scale) as f32)
    }

    /// Whether something scrolled.
    fn scroll(&mut self, at: PhysicalPosition<f64>, dx: f32, dy: f32) -> bool {
        let (x, y) = self.points(at);
        let Some(scene) = &mut self.scene else { return false };
        let moved = scene.scroll_at(x, y, dx, dy);
        if moved {
            self.layout |= scene.outgrown() | self.app.scrolled(scene);
            self.redraw();
        }
        moved
    }

    /// Notes what the mouse is on, and draws only if that changes how something looks.
    fn hover(&mut self, position: Option<PhysicalPosition<f64>>) {
        let Some(scene) = &self.scene else { return };
        let over = position.map(|at| self.points(at)).and_then(|(x, y)| scene.hit(x, y)).map(|node| node.id);
        if over != self.hovered {
            let shows =
                |id: Option<NodeId>| id.is_some_and(|id| scene.nodes.iter().any(|node| node.when == When::Hovered(id)));
            let changed = shows(over) || shows(self.hovered);
            self.hovered = over;
            let changes = self.app.hovered(scene, over);
            self.layout |= changes;
            if changed || changes {
                self.redraw();
            }
        }
    }

    fn moved(&mut self, position: PhysicalPosition<f64>, touch: bool, event_loop: &dyn ActiveEventLoop) {
        self.pointer = position;
        if let Some(id) = self.press.as_ref().filter(|press| press.grabbed).and_then(|press| press.on) {
            return self.grab(id, position, false, event_loop);
        }
        if !touch {
            self.hover(Some(position));
            let mut ask = Ask::default();
            self.app.stirred(&mut ask);
            self.after(ask, event_loop);
        }
        let scale = self.scale();
        let Some(press) = self.press.as_mut().filter(|press| press.touch) else { return };
        let far = (position.x - press.start.x).hypot(position.y - press.start.y) > SLOP * scale;
        press.scrolling |= far;
        if press.scrolling {
            let (dx, dy) = ((press.last.x - position.x) / scale, (press.last.y - position.y) / scale);
            press.last = position;
            let start = press.start;
            if !self.scroll(start, dx as f32, dy as f32) {
                // The finger went the other way from what it would have scrolled. The app may take the drag (a
                // picture that pans); what it doesn't is kept, for a swipe.
                let mut ask = Ask::default();
                let used = self.app.dragged(-dx as f32, -dy as f32, &mut ask);
                self.after(ask, event_loop);
                if let Some(press) = self.press.as_mut().filter(|_| !used) {
                    press.loose = (press.loose.0 - dx as f32, press.loose.1 - dy as f32);
                }
            }
        }
    }

    /// Two fingers are down, and one of them moved: `first` is the one that was down before.
    fn pinch(&mut self, first: bool, position: PhysicalPosition<f64>, event_loop: &dyn ActiveEventLoop) {
        let Some(second) = self.second else { return };
        let (one, other) = (self.pointer, second);
        let (new_one, new_other) = if first { (position, other) } else { (one, position) };
        let apart = |a: PhysicalPosition<f64>, b: PhysicalPosition<f64>| (a.x - b.x).hypot(a.y - b.y).max(1.0);
        let middle = PhysicalPosition::new((new_one.x + new_other.x) / 2.0, (new_one.y + new_other.y) / 2.0);
        let (x, y) = self.points(middle);
        let (old_x, old_y) = self.points(PhysicalPosition::new((one.x + other.x) / 2.0, (one.y + other.y) / 2.0));
        self.pointer = new_one;
        self.second = Some(new_other);
        let mut ask = Ask::default();
        self.app.pinched((apart(new_one, new_other) / apart(one, other)) as f32, x, y, &mut ask);
        self.app.dragged(x - old_x, y - old_y, &mut ask);
        self.after(ask, event_loop);
    }

    fn released(&mut self, position: PhysicalPosition<f64>, event_loop: &dyn ActiveEventLoop) {
        let Some(press) = self.press.take() else { return };
        if let (true, Some(id)) = (press.grabbed, press.on) {
            return self.grab(id, position, true, event_loop);
        }
        if press.scrolling {
            // A swipe: far enough along the screen, and more along than up or down.
            let (along, across) = press.loose;
            if press.touch && along.abs() > SWIPE && along.abs() > across.abs() * 2.0 {
                if along < 0.0
                    && let Some(on) = press.on
                    && self.tell(Event::Swiped(on), event_loop)
                {
                    return;
                }
                // In from the left edge is one step back, as a phone's own swipe is.
                let from_edge = press.start.x / self.scale() < EDGE;
                if along > 0.0 && from_edge && self.app.goes_back() {
                    self.tell(Event::Back, event_loop);
                    return;
                }
                self.tell(if along < 0.0 { Event::Right } else { Event::Left }, event_loop);
            }
            return;
        }
        let (x, y) = self.points(press.start);
        let (end_x, end_y) = self.points(position);
        let Some(scene) = &self.scene else { return };
        let hit = scene.hit(x, y).filter(|node| scene.hit(end_x, end_y).is_some_and(|end| end.id == node.id));
        let Some((id, action, focusable, field)) =
            hit.map(|node| (node.id, node.action.clone(), node.focus.is_some(), is_field(node)))
        else {
            return;
        };
        self.wants_keyboard = field;
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        {
            self.apple.summoned = None;
            if !field {
                self.type_here();
                crate::uikit_input::take_keys();
            }
        }
        #[cfg(target_os = "android")]
        if field {
            self.typist.again();
        }
        self.ring = false;
        if focusable {
            self.focus(id);
        }
        let mut ask = Ask::default();
        let taken = self.app.pointed(id, end_x, end_y, &mut ask);
        self.after(ask, event_loop);
        if taken {
            return;
        }
        // A field's action is for its Return key.
        if let Some(action) = action.filter(|_| !field) {
            self.act(action, event_loop);
        }
    }

    /// Gives the app the files it was opened with, once it has a window to show them in.
    fn opened_files(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.window.is_none() {
            return;
        }
        let (opened, front) = crate::opening::take();
        if front {
            self.after(Ask { front, ..Ask::default() }, event_loop);
        }
        for files in opened {
            let mut ask = Ask::default();
            let taken = self.app.event(Event::FilesOpened(files.paths.clone()), &mut ask);
            // A window that is only now opening is in front already.
            ask.front |= taken && !files.at_start;
            self.after(ask, event_loop);
            if !taken {
                crate::opening::untaken(files);
            }
        }
    }

    /// The source of a drag said what it holds. That may be after it was dropped.
    fn dragged_files(
        &mut self,
        id: DataTransferId,
        serial: AsyncRequestSerial,
        value: &dyn TypedData,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let Some(drag) = self.drag.take_if(|drag| drag.id == id && drag.asked == serial) else { return };
        let files = crate::drops::files(value);
        if files.is_empty() || !self.tell(Event::FilesOver(files.len()), event_loop) {
            if !drag.dropped {
                crate::drops::refuse(id, event_loop);
            }
        } else if drag.dropped {
            self.tell(Event::FilesDropped(files), event_loop);
        } else {
            self.drag = Some(Drag { files: Some(files), ..drag });
        }
    }

    fn dropped(&mut self, id: DataTransferId, event_loop: &dyn ActiveEventLoop) {
        let Some(mut drag) = self.drag.take_if(|drag| drag.id == id) else { return };
        match drag.files.take() {
            Some(files) => drop(self.tell(Event::FilesDropped(files), event_loop)),
            // What was dropped is still on its way.
            None => self.drag = Some(Drag { dropped: true, ..drag }),
        }
    }

    /// Tells the app where what is held on to is now.
    fn grab(&mut self, id: NodeId, at: PhysicalPosition<f64>, done: bool, event_loop: &dyn ActiveEventLoop) {
        let (x, y) = self.points(at);
        let mut ask = Ask::default();
        self.app.grabbed(id, x, y, done, &mut ask);
        self.after(ask, event_loop);
    }

    fn screen_reader(&mut self, event_loop: &dyn ActiveEventLoop) {
        let requests =
            std::mem::take(&mut *self.requests.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
        for request in requests {
            match request {
                Request::Tree => self.redraw(),
                Request::Do(Asked::Focus | Asked::ScrollIntoView, id) => self.focus(id),
                Request::Do(Asked::Click, id) => {
                    let action = self.scene.as_ref().and_then(|scene| scene.node(id)?.action.clone());
                    if let Some(action) = action {
                        self.focus(id);
                        self.act(action, event_loop);
                    }
                }
                // Stepping a slider is what its keys do: left and right.
                Request::Do(Asked::Increment, id) => {
                    self.focus(id);
                    self.tell(Event::Right, event_loop);
                }
                Request::Do(Asked::Decrement, id) => {
                    self.focus(id);
                    self.tell(Event::Left, event_loop);
                }
                Request::Set(id, to) => {
                    self.focus(id);
                    self.tell(Event::SetValue(id, to), event_loop);
                }
                Request::Do(..) => {}
            }
        }
    }

    fn draw(&mut self) {
        if self.layout || self.scene.is_none() {
            self.lay_out();
        }
        let (Some(window), Some(scene), Some(viewport)) = (&self.window, &self.scene, self.viewport()) else { return };
        for node in &scene.nodes {
            let Paint::Image { url, .. } = &node.paint else { continue };
            let (rect, clip) = scene.on_screen(node);
            // One more card each way, so a picture is there by the time it's scrolled to.
            let near = Rect::new(clip.x - rect.w, clip.y - rect.h, clip.w + rect.w * 2.0, clip.h + rect.h * 2.0);
            if !rect.intersect(&near).is_empty() {
                let pixels = |points: f32| (points * viewport.scale).ceil() as u32;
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
        let Some(drawing) = &mut self.drawing else { return };
        // A field always shows that it's the one being typed in.
        let marks = Marks {
            focused: self.focused.filter(|id| self.ring || scene.node(*id).is_some_and(is_field)),
            hovered: self.hovered,
            pressed: self.press.as_ref().filter(|press| !press.scrolling).and_then(|press| press.on),
        };
        self.views.clear();
        if scene.nodes.iter().any(|node| matches!(node.paint, Paint::View { .. })) {
            self.app.views(drawing.handles().as_ref(), &mut self.views);
        }
        // What stands for something still coming fades in and out, for as long as it is in sight.
        let fades = scene.pulse.filter(|_| {
            let seen = |node: &witty_scene::Node| {
                let (rect, clip) = scene.on_screen(node);
                !rect.intersect(&clip).is_empty()
            };
            scene.nodes.iter().any(|node| node.look.pulses && seen(node))
        });
        self.pulsing = fades.map(|_| match self.pulsing {
            Some((id, since)) if id == scene.id => (id, since),
            _ => (scene.id, Instant::now()),
        });
        self.pulse_due = None;
        let seen = fades
            .zip(self.pulsing)
            .map_or(1.0, |(pulse, (_, since))| pulse.seen(since.elapsed().as_secs_f64() * 1000.0));
        let (pictures, video) = self.app.sources();
        match drawing.draw(window, scene, viewport.scale, marks, &mut self.text, pictures, video, &self.views, seen) {
            Ok(Drawn::Done) => {
                self.pulse_due = fades.filter(|pulse| pulse.ms > 0 || seen < pulse.to).map(|_| Instant::now() + PULSE);
            }
            Ok(Drawn::More) => window.request_redraw(),
            Ok(Drawn::Again) => return window.request_redraw(),
            Ok(Drawn::Later) => {
                self.retry = Some(Instant::now() + RETRY);
                return;
            }
            Ok(Drawn::OutOfSight) => return,
            Err(error) => {
                log::error!("Starting drawing again: {error}");
                self.app.pictures().gpu_lost();
                self.drawing = Drawing::new(window).map_err(|error| log::error!("Can't draw: {error}")).ok();
                return window.request_redraw();
            }
        }
        if self.frames == 0 {
            log::info!("First frame after {} ms", self.started.elapsed().as_millis());
        }
        self.frames += 1;
        match self.asked.take() {
            Some(asked) => log::debug!("Frame {}, {} ms after a key", self.frames, asked.elapsed().as_millis()),
            None => log::debug!("Frame {}", self.frames),
        }
        let focused = self.focused;
        let mut to_say = self.to_say.take();
        if self.titled != scene.title {
            self.titled.clone_from(&scene.title);
            // A computer's screen readers move to the new page themselves; a television's and a phone's say nothing.
            if cfg!(any(vega, target_os = "android", target_os = "ios", target_os = "tvos")) {
                let lead = arrival(scene);
                to_say = Some(match to_say {
                    Some(words) if !lead.is_empty() => format!("{lead}. {words}"),
                    Some(words) => words,
                    None => lead,
                });
            }
        }
        if let Some(words) = to_say.filter(|words| !words.is_empty()) {
            self.voice = said(&self.voice, &words);
        }
        let voice = &self.voice;
        if let Some(access) = &mut self.access {
            access.update(|| {
                let mut update = tree(scene, viewport.scale, focused);
                announcer(&mut update, voice);
                update
            });
        }
    }
}

impl ApplicationHandler for Shell {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            use winit::platform::android::ActiveEventLoopExtAndroid;
            self.java = Some(event_loop.android_app().clone());
        }
        if self.window.is_none() {
            self.comfort(event_loop);
            let attributes = WindowAttributes::default()
                .with_title(self.title.clone())
                .with_transparent(true)
                // A screen reader's adapter has to be there before the window shows.
                .with_visible(false);
            // Phones and TVs give the size.
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
            let attributes = {
                let (size, position) = place(self.options.size, self.options.position, &screens(event_loop));
                let (width, height) = size.unwrap_or((1280.0, 800.0));
                let attributes = attributes.with_surface_size(winit::dpi::LogicalSize::new(width, height));
                match position {
                    Some((x, y)) => attributes.with_position(winit::dpi::LogicalPosition::new(x, y)),
                    None => attributes,
                }
            };
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
            let attributes = if self.options.own_frame { crate::frame::framed(attributes) } else { attributes };
            let window: Arc<dyn Window> = match event_loop.create_window(attributes) {
                Ok(window) => window.into(),
                Err(error) => {
                    log::error!("No window: {error}");
                    return event_loop.exit();
                }
            };
            #[cfg(vega)]
            {
                self.access = Some(Adapter::default());
            }
            #[cfg(not(vega))]
            if let Ok(handle) = window.window_handle() {
                self.access = Adapter::new(event_loop, handle.as_raw(), self.requests.clone());
                #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
                {
                    crate::scenes::attach(handle.as_raw());
                    crate::presses::listen(handle.as_raw(), self.requests.waker.clone());
                    crate::uikit_input::listen(handle.as_raw(), self.requests.waker.clone());
                }
                self.app.attach(handle.as_raw());
            }
            window.set_visible(true);
            self.window = Some(window);
            // Solid from its first moment, in the colours asked for so far or the system's light or dark.
            self.dress();
            if self.options.fullscreen || self.app.television() {
                self.set_fullscreen(true);
            }
        }
        if let Some(window) = &self.window {
            match Drawing::new(window) {
                Ok(drawing) => {
                    log::info!("Drawing with {}", drawing.describe());
                    self.drawing = Some(drawing);
                }
                Err(error) => log::error!("Can't draw: {error}"),
            }
            window.request_redraw();
        }
        self.opened_files(event_loop);
    }

    fn destroy_surfaces(&mut self, _: &dyn ActiveEventLoop) {
        self.drawing = None;
        self.app.pictures().gpu_lost();
    }

    fn suspended(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        {
            self.apple.repeat = None;
        }
        self.tell(Event::Hidden, event_loop);
    }

    fn resumed(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.comfort(event_loop);
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        crate::uikit_input::take_keys();
        self.tell(Event::Shown, event_loop);
    }

    fn proxy_wake_up(&mut self, event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        self.typed_on_screen(event_loop);
        self.screen_reader(event_loop);
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        for heard in crate::uikit_input::take() {
            self.heard(heard, event_loop);
        }
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        for (key, held) in crate::presses::take() {
            #[cfg(target_os = "ios")]
            if self.of_a_pad(key) {
                continue;
            }
            if self.app.plays()
                && let Some(code) = crate::presses::code(key)
                && self.play(Input::Tap { code }, event_loop)
            {
                continue;
            }
            self.used(if self.is_tv { Hand::Remote } else { Hand::Keyboard });
            if key == NamedKey::Select && held {
                self.context(event_loop);
                continue;
            }
            self.key(&Key::Named(key), None, held, event_loop);
            // The system tells of a button once it is let go.
            self.let_go(event_loop);
        }
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        self.controllers(event_loop);
        self.opened_files(event_loop);
        let mut ask = Ask::default();
        self.app.wake(&mut ask);
        self.after(ask, event_loop);
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, _: WindowId, event: WindowEvent) {
        // An Apple TV has no touch screen: a finger on its remote is a swipe, heard by itself.
        #[cfg(target_os = "tvos")]
        if !self.app.plays()
            && matches!(
                event,
                WindowEvent::PointerMoved { source: PointerSource::Touch { .. }, .. }
                    | WindowEvent::PointerButton { button: ButtonSource::Touch { .. }, .. }
            )
        {
            return;
        }
        // What was typed before a key counts before it.
        #[cfg(target_os = "android")]
        if matches!(event, WindowEvent::KeyboardInput { .. }) {
            self.typed_on_screen(event_loop);
        }
        match event {
            WindowEvent::CloseRequested => {
                let mut ask = Ask::default();
                if self.app.may_close(&mut ask) {
                    self.close(event_loop);
                } else {
                    self.after(ask, event_loop);
                }
            }
            WindowEvent::Moved(_) => self.remember(),
            WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.remember();
                // Changing the text size can change the scale, and on most systems asking costs nothing.
                if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                    self.comfort(event_loop);
                }
                self.layout = true;
                self.redraw();
            }
            WindowEvent::Occluded(true) => drop(self.tell(Event::Hidden, event_loop)),
            WindowEvent::Occluded(false) => {
                self.tell(Event::Shown, event_loop);
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                #[cfg(target_os = "android")]
                {
                    let covered = crate::activity::covered(event_loop);
                    self.layout |= covered != self.covered;
                    self.covered = covered;
                }
                self.draw();
            }
            WindowEvent::ThemeChanged(_) => self.comfort(event_loop),
            WindowEvent::Focused(focused) => {
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                self.pads.focus(focused, &self.requests.waker);
                self.ok = None;
                // Coming back from Settings is when what was asked for has changed.
                if focused {
                    self.comfort(event_loop);
                }
                if let Some(access) = &mut self.access {
                    access.window_focus(focused);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { device_id, ref event, .. } if self.game_key(device_id, event, event_loop) => {}
            WindowEvent::KeyboardInput { device_id: _device, event, is_synthetic: false, .. }
                if event.state == ElementState::Pressed =>
            {
                self.asked = Some(Instant::now());
                #[cfg(target_os = "android")]
                if let Some(press) = pad_press(event_loop, _device, &event.logical_key) {
                    self.used(Hand::Pad(crate::Pad::Letters));
                    return match press {
                        crate::keys::PadPress::Key(key) => self.key(&Key::Named(key), None, event.repeat, event_loop),
                        crate::keys::PadPress::Button(_) if event.repeat => {}
                        crate::keys::PadPress::Button(button) => self.button(button, event_loop),
                    };
                }
                if !matches!(event.logical_key, Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt)) {
                    self.used(if self.is_tv { Hand::Remote } else { Hand::Keyboard });
                }
                self.key(&event.logical_key, event.text.as_deref(), event.repeat, event_loop);
            }
            WindowEvent::KeyboardInput { device_id, event, is_synthetic: false, .. } => {
                #[cfg(not(target_os = "android"))]
                let _ = device_id;
                #[cfg(target_os = "android")]
                let ok = matches!(
                    pad_press(event_loop, device_id, &event.logical_key),
                    Some(crate::keys::PadPress::Key(NamedKey::Enter))
                );
                #[cfg(not(target_os = "android"))]
                let ok = false;
                if ok || matches!(event.logical_key, Key::Named(NamedKey::Enter | NamedKey::Select)) {
                    self.let_go(event_loop);
                }
            }
            WindowEvent::Ime(Ime::Commit(words)) => self.typed(&words, event_loop),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
            WindowEvent::PointerButton { state, position, button: ButtonSource::Mouse(MouseButton::Left), .. }
                if state == ElementState::Pressed && self.edge.is_some() && self.pullable().is_some() =>
            {
                self.pointer = position;
                if let (Some(edge), Some(window)) = (self.edge, self.pullable())
                    && let Err(error) = window.drag_resize_window(edge)
                {
                    log::warn!("The window can't be sized: {error}");
                }
            }
            WindowEvent::PointerMoved { position, ref source, .. }
                if self.game_finger(moved_by(source), position, Phase::Moved, event_loop) => {}
            WindowEvent::PointerButton { state, position, ref button, .. }
                if pressed_by(button).is_some_and(|id| {
                    let phase = if state == ElementState::Pressed { Phase::Down } else { Phase::Up };
                    self.game_finger(id, position, phase, event_loop)
                }) =>
            {
                self.pointer = position;
            }
            WindowEvent::PointerButton {
                state, position, primary: false, button: ButtonSource::Touch { .. }, ..
            } => {
                match state {
                    // A third finger changes nothing. Two are no tap, and nothing is held with them.
                    ElementState::Pressed if self.second.is_none() && self.press.is_some() => {
                        self.second = Some(position);
                        self.press = None;
                    }
                    ElementState::Pressed => {}
                    ElementState::Released => self.second = None,
                }
            }
            WindowEvent::PointerMoved { position, primary, source: PointerSource::Touch { .. }, .. }
                if self.second.is_some() =>
            {
                self.pinch(primary, position, event_loop);
            }
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => {
                let (x, y) = self.points(self.pointer);
                let mut ask = Ask::default();
                self.app.pinched((1.0 + delta).max(0.1) as f32, x, y, &mut ask);
                self.after(ask, event_loop);
            }
            WindowEvent::PointerMoved { position, primary: true, source, .. } => {
                #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
                if self.options.own_frame && matches!(source, PointerSource::Mouse) {
                    let scale = self.scale();
                    let edge = self.pullable().and_then(|window| {
                        let size = window.surface_size();
                        let at = (position.x / scale, position.y / scale);
                        crate::frame::edge(at, (f64::from(size.width) / scale, f64::from(size.height) / scale))
                    });
                    if edge != self.edge {
                        self.edge = edge;
                        if let Some(window) = &self.window {
                            window.set_cursor(crate::frame::pointer(edge).into());
                        }
                    }
                }
                if let (PointerSource::Touch { .. }, None) = (&source, &self.press) {
                    return;
                }
                let force = match &source {
                    PointerSource::Touch { force, .. } => force.as_ref(),
                    PointerSource::TabletTool { data, .. } => data.force.as_ref(),
                    _ => None,
                };
                self.app.pressed_by(force.map(|force| force.normalized(None) as f32));
                self.moved(position, matches!(source, PointerSource::Touch { .. }), event_loop);
            }
            WindowEvent::PointerButton { state, position, primary: true, button, .. } => {
                let touch = matches!(button, ButtonSource::Touch { .. });
                // A pen's tip is as the left button.
                let pen = matches!(button, ButtonSource::TabletTool { button: TabletToolButton::Contact, .. });
                let force = match &button {
                    ButtonSource::Touch { force, .. } => force.as_ref(),
                    ButtonSource::TabletTool { data, .. } => data.force.as_ref(),
                    _ => None,
                };
                if state == ElementState::Pressed {
                    self.app.pressed_with(match &button {
                        ButtonSource::Touch { .. } => Pointer::Touch,
                        ButtonSource::TabletTool { .. } => Pointer::Pen,
                        _ => Pointer::Mouse,
                    });
                }
                self.app.pressed_by(force.map(|force| force.normalized(None) as f32));
                if !touch && !pen && !matches!(button, ButtonSource::Mouse(MouseButton::Left)) {
                    if matches!(button, ButtonSource::Mouse(MouseButton::Back)) && state == ElementState::Pressed {
                        self.tell(Event::Back, event_loop);
                    }
                    if matches!(button, ButtonSource::Mouse(MouseButton::Right)) && state == ElementState::Pressed {
                        self.context_at(position, event_loop);
                    }
                    return;
                }
                self.pointer = position;
                if touch {
                    self.second = None;
                }
                self.used(Hand::Pointer);
                match state {
                    ElementState::Pressed => {
                        let (x, y) = self.points(position);
                        let on = self.scene.as_ref().and_then(|scene| scene.hit(x, y)).map(|node| node.id);
                        let grabbed = on.zip(self.scene.as_ref()).is_some_and(|(id, scene)| self.app.grabs(scene, id));
                        self.press = Some(Press {
                            grabbed,
                            start: position,
                            last: position,
                            touch: touch || self.app.pans(),
                            scrolling: false,
                            loose: (0.0, 0.0),
                            on,
                            held_at: (touch && !grabbed && on.is_some()).then(|| Instant::now() + HOLD),
                        });
                        if let Some(id) = on.filter(|_| grabbed) {
                            self.ring = false;
                            self.grab(id, position, false, event_loop);
                        }
                        self.redraw();
                    }
                    ElementState::Released => {
                        self.released(position, event_loop);
                        self.redraw();
                    }
                }
            }
            WindowEvent::PointerLeft { position, kind, .. } => {
                // The system took a finger away: a game mustn't go on holding what was under it.
                if let winit::event::PointerKind::Touch(id) = kind {
                    let at = position.unwrap_or(self.pointer);
                    self.game_finger(finger(id), at, Phase::Up, event_loop);
                }
                self.second = None;
                if self.press.take().is_some() {
                    self.redraw();
                }
                self.hover(None);
            }
            WindowEvent::MouseWheel { delta, .. } => self.wheel(delta, event_loop),
            WindowEvent::DragEntered { id, .. } => self.drag = Drag::entered(id, event_loop),
            WindowEvent::DataTransferReceived { id, serial, value } => {
                self.dragged_files(id, serial, value.as_ref(), event_loop);
            }
            WindowEvent::DragDropped { id, .. } => self.dropped(id, event_loop),
            WindowEvent::DragLeft { id } => {
                // The app is told only of files it was told were there.
                if self.drag.take_if(|drag| drag.id == id).is_some_and(|drag| drag.files.is_some()) {
                    self.tell(Event::FilesLeft, event_loop);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        self.bare();
        // The title bar comes and goes with what is on the screen, which is then laid out again.
        let title_bar = self.app.title_bar();
        if title_bar != self.title_bar {
            self.title_bar = title_bar;
            self.layout = true;
            self.redraw();
        }
        let alarm = self.app.alarm();
        if alarm.is_some_and(|alarm| alarm <= Instant::now() + Duration::from_millis(1)) {
            let mut ask = Ask::default();
            self.app.wake(&mut ask);
            self.after(ask, event_loop);
        }
        // A finger held on something: when the app takes it, lifting the finger doesn't press it as well.
        let (x, y) = self.points(self.press.as_ref().map_or(self.pointer, |press| press.start));
        if let Some(id) = self.press.as_mut().and_then(|press| press.held(Instant::now()))
            && {
                self.app.pointing(x, y);
                self.context_of(id, event_loop)
            }
        {
            self.press = None;
            self.redraw();
        }
        // OK held on something. What nobody takes is a press after all, once it is let go.
        if let Some((id, _)) = self.ok.filter(|(_, at)| *at <= Instant::now()) {
            self.ok = None;
            if self.focused == Some(id) && !self.context(event_loop) {
                self.ok = Some((id, Instant::now() + Duration::from_secs(3600)));
            }
        }
        if self.retry.is_some_and(|retry| retry <= Instant::now()) {
            self.retry = None;
            self.redraw();
        }
        if self.pulse_due.is_some_and(|due| due <= Instant::now()) {
            self.pulse_due = None;
            self.redraw();
        }
        let held = self.press.as_ref().and_then(Press::holds_until).into_iter().chain(self.ok.map(|(_, at)| at)).min();
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        let held = held.into_iter().chain(self.apple_timers(event_loop)).min();
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "ios",
            target_os = "tvos",
            target_os = "android"
        ))]
        if self.app.plays() && self.power_read.is_none_or(|read| read.elapsed() > Duration::from_secs(60)) {
            self.power_read = Some(Instant::now());
            if let Some((full, charging)) = crate::power::read(event_loop) {
                self.play(Input::Power(full, charging), event_loop);
            }
        }
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        self.apple_pads.game(self.app.game_pads());
        // The system's controllers are looked at as often as a screen is drawn, and only while a game is played.
        #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
        let held = if self.app.plays() {
            let pads = self.apple_pads.read();
            if pads != self.pads_seen {
                self.pads_seen.clone_from(&pads);
                self.play(Input::Pads(pads), event_loop);
            }
            let next = Instant::now() + Duration::from_millis(8);
            Some(held.map_or(next, |held| held.min(next)))
        } else {
            self.apple_pads.rest();
            held
        };
        #[cfg(target_os = "android")]
        {
            crate::android_pads::listen(self.app.plays());
            let moved = crate::android_pads::moved();
            let motion = self.senses_motion && self.app.plays();
            if !moved.is_empty() || motion {
                for (device, axes) in moved {
                    self.key_pads.moved(Some(winit::event::DeviceId::from_raw(device)), axes);
                }
                self.tell_pads(event_loop);
                if motion {
                    use winit::platform::android::ActiveEventLoopExtAndroid;
                    self.key_pads.each(|device, held| {
                        if let Some(device) = device {
                            held.motion = crate::android_pads::motion(event_loop.android_app(), device.into_raw());
                        }
                    });
                }
                let held = self.key_pads.all();
                self.play(Input::Pads(held), event_loop);
            }
        }
        // While movement is read, the sensors are asked as often as the module takes it.
        #[cfg(target_os = "android")]
        let held = if self.senses_motion && self.app.plays() {
            let next = Instant::now() + Duration::from_millis(16);
            Some(held.map_or(next, |held| held.min(next)))
        } else {
            held
        };
        // While movement is read, a Mac's controllers are asked as often as the module takes it.
        #[cfg(target_os = "macos")]
        let held = if self.senses_motion && self.app.plays() {
            self.controllers(event_loop);
            let next = Instant::now() + Duration::from_millis(16);
            Some(held.map_or(next, |held| held.min(next)))
        } else {
            self.apple_pads.rest();
            held
        };
        // A game that starts or stops says how controllers are to be read.
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        self.pads.whole(self.app.plays());
        event_loop.set_control_flow(
            match self.app.alarm().into_iter().chain(self.retry).chain(self.pulse_due).chain(held).min() {
                Some(alarm) => ControlFlow::WaitUntil(alarm),
                None => ControlFlow::Wait,
            },
        );
    }
}

fn finger(id: winit::event::FingerId) -> u64 {
    id.into_raw() as u64
}

/// Which finger moved. The mouse is one of them.
fn moved_by(source: &PointerSource) -> u64 {
    match source {
        PointerSource::Touch { finger_id, .. } => finger(*finger_id),
        _ => MOUSE,
    }
}

/// What a controller's button is, with A and B the other way round where that controller's maker or the person wants it.
#[cfg(target_os = "android")]
fn pad_press(
    event_loop: &dyn ActiveEventLoop,
    device: Option<winit::event::DeviceId>,
    key: &Key,
) -> Option<crate::keys::PadPress> {
    use crate::keys::PadPress;
    use winit::platform::android::ActiveEventLoopExtAndroid;
    let press = crate::keys::pad_button(key)?;
    let PadPress::Key(named @ (NamedKey::Enter | NamedKey::GoBack)) = press else { return Some(press) };
    let maker = device.and_then(|device| crate::android_pads::maker(event_loop.android_app(), device.into_raw()));
    if (maker == Some(crate::RIGHT_CONFIRMS)) == crate::confirm_swapped() {
        return Some(press);
    }
    Some(PadPress::Key(if named == NamedKey::Enter { NamedKey::GoBack } else { NamedKey::Enter }))
}

/// Which finger went down or up. `None` for the mouse's other buttons.
fn pressed_by(button: &ButtonSource) -> Option<u64> {
    match button {
        ButtonSource::Touch { finger_id, .. } => Some(finger(*finger_id)),
        ButtonSource::Mouse(MouseButton::Left) => Some(MOUSE),
        ButtonSource::TabletTool { button: TabletToolButton::Contact, .. } => Some(MOUSE),
        _ => None,
    }
}

/// What a double click of the title bar does.
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
enum DoubleClick {
    Zoom,
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only a Mac lets it be chosen"))]
    Minimise,
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only a Mac lets it be chosen"))]
    Nothing,
}

/// A Mac does what its System Settings say; others maximise, or restore.
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
fn double_click() -> DoubleClick {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSString, NSUserDefaults};
        let chosen =
            NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str("AppleActionOnDoubleClick"));
        match chosen.map(|chosen| chosen.to_string()).as_deref() {
            Some("Minimize") => return DoubleClick::Minimise,
            Some("None") => return DoubleClick::Nothing,
            _ => {}
        }
    }
    DoubleClick::Zoom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finger_held_still_asks_once_and_one_that_scrolls_never() {
        let start = Instant::now();
        let on = Some(NodeId::of("made-up"));
        let press = || Press {
            start: PhysicalPosition::default(),
            last: PhysicalPosition::default(),
            touch: true,
            scrolling: false,
            loose: (0.0, 0.0),
            on,
            grabbed: false,
            held_at: Some(start + HOLD),
        };
        let mut still = press();
        assert_eq!((still.holds_until(), still.held(start)), (Some(start + HOLD), None));
        assert_eq!(still.held(start + HOLD), on);
        assert_eq!((still.holds_until(), still.held(start + HOLD * 2)), (None, None));
        let mut moving = press();
        moving.scrolling = true;
        assert_eq!((moving.holds_until(), moving.held(start + HOLD)), (None, None));
    }
}

/// The Mac's title bar takes the page's background: it is made see-through over a window of that colour. The title is
/// written here, in the app's own colour for it: the system's is white or black, and so pale while another window is in
/// front that it can hardly be read on a coloured bar. No title for an app that draws its own bar. Linux has no way to
/// colour a title bar it draws itself.
#[cfg(target_os = "macos")]
fn tint_title_bar(window: &dyn winit::window::Window, [ground, words]: [witty_scene::Rgba; 2], title: Option<&String>) {
    use objc2_app_kit::{
        NSAccessibility, NSAutoresizingMaskOptions, NSColor, NSFont, NSLineBreakMode, NSTextField, NSWindowButton,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use raw_window_handle::RawWindowHandle;
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: winit gives the window's own view, which lives as long as the window, and this is the main thread.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(window) = view.window() else { return };
    let colour = |colour: witty_scene::Rgba| {
        let [r, g, b, _] = colour.0.map(|part| f64::from(part) / 255.0);
        NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0)
    };
    window.setTitlebarAppearsTransparent(true);
    window.setBackgroundColor(Some(&colour(ground)));

    /// Which of the bar's views is the title written here.
    const TITLE: isize = 0x7469_746c;
    let (Some(title), Some(on_main)) = (title, objc2::MainThreadMarker::new()) else { return };
    let Some(last) = window.standardWindowButton(NSWindowButton::ZoomButton) else { return };
    // SAFETY: the button is in the window's bar, which holds it.
    let Some(bar) = (unsafe { last.superview() }) else { return };
    let title = NSString::from_str(title);
    let label = match bar.viewWithTag(TITLE).and_then(|view| view.downcast::<NSTextField>().ok()) {
        Some(label) => {
            label.setStringValue(&title);
            label
        }
        None => {
            let label = NSTextField::labelWithString(&title, on_main);
            label.setTag(TITLE);
            label.setFont(Some(&NSFont::titleBarFontOfSize(0.0)));
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            // A screen reader has the window's own title.
            label.setAccessibilityElement(false);
            label.sizeToFit();
            let (button, whole, high) = (last.frame(), bar.bounds().size, label.frame().size.height);
            let left = button.origin.x + button.size.width + 14.0;
            let foot = button.origin.y + (button.size.height - high) / 2.0;
            label.setFrame(NSRect::new(
                NSPoint::new(left, foot),
                NSSize::new((whole.width - left - 14.0).max(0.0), high),
            ));
            label.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewMinYMargin,
            );
            bar.addSubview(&label);
            window.setTitleVisibility(objc2_app_kit::NSWindowTitleVisibility::Hidden);
            label
        }
    };
    label.setTextColor(Some(&colour(words)));
}
