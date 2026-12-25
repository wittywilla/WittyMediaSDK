//! What someone's hands do, as it is, for a game: keys going down and up, every finger, and whole controllers. Only an app
//! that says so gets it ([`crate::App::plays`]); everything else goes by the few events of a remote.

/// One thing the hands did.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A key, by where it is on a keyboard, in the web's names: `KeyA`, `ArrowUp`, `ShiftLeft`.
    Key { code: String, down: bool },
    /// A remote's button that only says it was pressed, in the same names. How long it was held isn't known.
    Tap { code: &'static str },
    /// A finger, or the mouse's left button ([`MOUSE`]), in points of the window.
    Finger { id: u64, x: f32, y: f32, phase: Phase },
    /// Every controller there is, as it is held now.
    Pads(Vec<Held>),
    /// How full this device's own battery is, in percent, and whether it charges. Said once a minute, where it has one.
    Power(u8, bool),
}

/// The mouse, among fingers.
pub const MOUSE: u64 = u64::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Moved,
    Up,
}

/// A controller, in the web's standard order: the four buttons (bottom, right, left, top), the bumpers, the triggers,
/// select, start, the sticks pressed in, the D-pad (up, down, left, right) and home.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// The same for as long as it is connected.
    pub id: usize,
    pub name: String,
    /// Who made it, and which it is, by the numbers of USB.
    pub model: Option<(u16, u16)>,
    /// 0 is let go, 1 pressed all the way.
    pub buttons: [f32; 17],
    /// The left stick and then the right one, x and y, -1 to 1. Down is above zero.
    pub axes: [f32; 4],
    /// How full its battery is, in percent, and whether it charges.
    pub battery: Option<(u8, bool)>,
    pub rumbles: bool,
    /// Where the system says so and [`Sense::motion`] was asked for: what it feels in g, one upwards at rest, and how fast
    /// it turns in degrees a second. X is to the right, Y up and Z towards the player.
    pub motion: Option<([f32; 3], [f32; 3])>,
    /// A PlayStation controller's touchpad, where the system reads it (iPhone, iPad, Apple TV): x and y, -1 to 1,
    /// down above zero, and whether it is clicked in.
    pub touchpad: Option<([f32; 2], bool)>,
}

impl Held {
    /// Whether anything of it is held.
    pub fn busy(&self) -> bool {
        self.buttons.iter().any(|button| *button > 0.5) || self.axes.iter().any(|axis| axis.abs() > 0.5)
    }
}

/// What a game wants of controllers besides their buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sense {
    /// How they are moved. It costs their batteries, so only while a game reads it.
    pub motion: bool,
    /// Their light, from 0, which is off, to 1. `None` leaves it alone.
    pub light: Option<f32>,
}

/// What a game on screen wants of the system's controllers, on an iPhone, an iPad, an Apple TV and a Vision Pro
/// ([`crate::App::game_pads`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GamePads {
    /// The [`Held::id`] of each player's controller, the first player first; 0 where there is none.
    pub players: [usize; 8],
    /// Look for wireless controllers that are in pairing mode.
    pub seek: bool,
}

/// Shakes a controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rumble {
    /// The controller's [`Held::id`]. On an iPhone, 0 is the phone itself.
    pub pad: usize,
    /// The heavy motor and the light one, 0 to 1. Both 0 stops it.
    pub strong: f32,
    pub weak: f32,
    pub ms: u32,
}
