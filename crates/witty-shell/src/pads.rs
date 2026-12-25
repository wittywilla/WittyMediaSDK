//! Game controllers on a computer, and on a television whose own program reads them. The D-pad, the left stick and the two buttons that choose and go back are the keys a
//! remote has; the other buttons are the app's ([`crate::Event::Button`]).
//!
//! A thread of its own sleeps until a controller does something. Controllers are only read while the window has focus.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

use winit::keyboard::NamedKey;

use crate::{Button, Held, RIGHT_CONFIRMS, Rumble, Waker};

/// How far a stick is moved before it is a direction.
const FAR: f32 = 0.6;
/// A direction held down comes again after this long, and then this often.
const FIRST: Duration = Duration::from_millis(420);
const AGAIN: Duration = Duration::from_millis(110);
/// On Windows reading controllers takes a timer for as long as they are open, so the thread looks this often whether the
/// window has lost focus, and closes them. Elsewhere it sleeps until something happens.
#[cfg(not(vega))]
const LOOK: Option<Duration> = if cfg!(windows) { Some(Duration::from_secs(1)) } else { None };
/// The maker whose controllers have shapes on them.
const SHAPES: u16 = 0x054c;

/// Something a controller did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    Key(NamedKey),
    Button(Button),
    /// The button that chooses was let go.
    LetGo,
}

/// A controller's buttons, by their places in [`Held`].
mod button {
    pub const SOUTH: usize = 0;
    pub const EAST: usize = 1;
    pub const WEST: usize = 2;
    pub const NORTH: usize = 3;
    pub const LEFT_BUMPER: usize = 4;
    pub const RIGHT_BUMPER: usize = 5;
    pub const LEFT_TRIGGER: usize = 6;
    pub const RIGHT_TRIGGER: usize = 7;
    pub const START: usize = 9;
    pub const RIGHT_STICK: usize = 11;
    pub const UP: usize = 12;
    pub const DOWN: usize = 13;
    pub const LEFT: usize = 14;
    pub const RIGHT: usize = 15;
}

/// What a controller's buttons are, but for the ones that depend on who made it.
const BUTTONS: [(usize, Press); 12] = [
    (button::UP, Press::Key(NamedKey::ArrowUp)),
    (button::DOWN, Press::Key(NamedKey::ArrowDown)),
    (button::LEFT, Press::Key(NamedKey::ArrowLeft)),
    (button::RIGHT, Press::Key(NamedKey::ArrowRight)),
    (button::WEST, Press::Button(Button::Options)),
    (button::NORTH, Press::Button(Button::Search)),
    (button::LEFT_BUMPER, Press::Button(Button::LeftBumper)),
    (button::RIGHT_BUMPER, Press::Button(Button::RightBumper)),
    (button::LEFT_TRIGGER, Press::Button(Button::LeftTrigger)),
    (button::RIGHT_TRIGGER, Press::Button(Button::RightTrigger)),
    (button::START, Press::Button(Button::Menu)),
    (button::RIGHT_STICK, Press::Button(Button::RightStick)),
];

/// What is held on one controller, as presses.
fn held(is_pressed: impl Fn(usize) -> bool, (x, y): (f32, f32), right_confirms: bool, down: &mut Vec<Press>) {
    let mut add = |press| {
        if !down.contains(&press) {
            down.push(press);
        }
    };
    let (choose, back) = if right_confirms { (button::EAST, button::SOUTH) } else { (button::SOUTH, button::EAST) };
    if is_pressed(choose) {
        add(Press::Key(NamedKey::Enter));
    }
    if is_pressed(back) {
        add(Press::Key(NamedKey::Escape));
    }
    for (_, press) in BUTTONS.iter().filter(|(pad, _)| is_pressed(*pad)) {
        add(*press);
    }
    // Up is above zero.
    if x.abs() > FAR && x.abs() >= y.abs() {
        add(Press::Key(if x > 0.0 { NamedKey::ArrowRight } else { NamedKey::ArrowLeft }));
    } else if y.abs() > FAR {
        add(Press::Key(if y > 0.0 { NamedKey::ArrowUp } else { NamedKey::ArrowDown }));
    }
}

/// Whether holding it down does it again: moving does, choosing doesn't.
fn repeats(press: Press) -> bool {
    match press {
        Press::Key(key) => !matches!(key, NamedKey::Enter | NamedKey::Escape),
        Press::Button(button) => matches!(button, Button::LeftTrigger | Button::RightTrigger),
        Press::LetGo => false,
    }
}

/// What is held down, and when it comes again.
#[derive(Default)]
struct Holding(Vec<(Press, Option<Instant>)>);

impl Holding {
    /// What to do now that these are held.
    fn now(&mut self, down: &[Press], now: Instant) -> Vec<Press> {
        self.0.retain(|(press, _)| down.contains(press));
        let mut done = Vec::new();
        for press in down {
            match self.0.iter_mut().find(|(held, _)| held == press) {
                None => {
                    self.0.push((*press, repeats(*press).then(|| now + FIRST)));
                    done.push(*press);
                }
                Some((_, Some(due))) if *due <= now => {
                    *due = now + AGAIN;
                    done.push(*press);
                }
                Some(_) => {}
            }
        }
        done
    }

    fn choosing(&self) -> bool {
        self.0.iter().any(|(press, _)| *press == Press::Key(NamedKey::Enter))
    }

    fn due(&self) -> Option<Instant> {
        self.0.iter().filter_map(|(_, due)| *due).min()
    }
}

/// While a game is played the thread looks this often whether a controller is to shake.
const SHAKE: Duration = Duration::from_millis(15);

#[derive(Default)]
struct Shared {
    focused: AtomicBool,
    pressed: Mutex<Vec<Press>>,
    /// A game is played: whole controllers are wanted, not presses.
    whole: AtomicBool,
    held: Mutex<Vec<Held>>,
    rumble: Mutex<Vec<Rumble>>,
    /// Who made the controller that was used last.
    maker: AtomicU16,
}

/// The controllers, for one window.
#[derive(Default)]
pub(crate) struct Pads {
    shared: Arc<Shared>,
    thread: Option<Thread>,
}

impl Pads {
    /// The window got or lost focus. The first time it gets it, the controllers are looked for.
    pub fn focus(&mut self, focused: bool, waker: &Waker) {
        self.shared.focused.store(focused, Ordering::Release);
        if !focused {
            return self.shared.pressed.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
        if let Some(thread) = &self.thread {
            return thread.unpark();
        }
        let (shared, waker) = (self.shared.clone(), waker.clone());
        match std::thread::Builder::new().name("controllers".into()).spawn(move || listen(&shared, &waker)) {
            Ok(handle) => self.thread = Some(handle.thread().clone()),
            Err(error) => log::warn!("No game controllers: {error}"),
        }
    }

    /// Whether whole controllers are wanted ([`Pads::held`]), for a game.
    pub fn whole(&self, on: bool) {
        if self.shared.whole.swap(on, Ordering::AcqRel) != on {
            self.shared.pressed.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
    }

    /// The controllers as they were held when one last did something.
    pub fn held(&self) -> Vec<Held> {
        self.shared.held.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn rumble(&self, rumble: Rumble) {
        self.shared.rumble.lock().unwrap_or_else(PoisonError::into_inner).push(rumble);
    }

    /// What is printed on the controller that was used last.
    pub fn kind(&self) -> crate::Pad {
        match self.shared.maker.load(Ordering::Relaxed) {
            RIGHT_CONFIRMS => crate::Pad::Crossed,
            SHAPES => crate::Pad::Shapes,
            _ => crate::Pad::Letters,
        }
    }

    /// What was pressed since this was last asked.
    pub fn take(&self) -> Vec<Press> {
        std::mem::take(&mut *self.shared.pressed.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Reads the controllers until the window loses focus. `next` waits for one to do something, as long as it is told to at
/// most, starts what is to shake, and gives them as they are held then; `pressed` says which buttons of one are down.
fn read(
    shared: &Shared,
    waker: &Waker,
    mut next: impl FnMut(Option<Duration>, Vec<Rumble>) -> Vec<Held>,
    pressed: impl Fn(&Held, usize) -> bool,
) {
    let mut holding = Holding::default();
    loop {
        let playing = shared.whole.load(Ordering::Acquire);
        let wait = holding.due().map(|due| due.saturating_duration_since(Instant::now()));
        // A wait of nothing would be one for ever.
        let wait = wait.map(|wait| wait.max(Duration::from_millis(1)));
        let wait = if playing { Some(wait.map_or(SHAKE, |wait| wait.min(SHAKE))) } else { wait };
        let asked = std::mem::take(&mut *shared.rumble.lock().unwrap_or_else(PoisonError::into_inner));
        let pads = next(wait, asked);
        if !shared.focused.load(Ordering::Acquire) {
            return;
        }
        let mut down = Vec::new();
        for pad in &pads {
            let maker = pad.model.map(|(maker, _)| maker);
            let before = down.len();
            held(
                |button| pressed(pad, button),
                // Up is above zero for a stick, and below it in `Held`.
                (pad.axes[0], -pad.axes[1]),
                (maker == Some(RIGHT_CONFIRMS)) != crate::confirm_swapped(),
                &mut down,
            );
            if down.len() > before {
                shared.maker.store(maker.unwrap_or_default(), Ordering::Relaxed);
            }
        }
        let changed = {
            let mut held = shared.held.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = *held != pads;
            *held = pads;
            changed
        };
        if playing && changed {
            waker.wake();
        }
        let chose = holding.choosing();
        let mut pressed = holding.now(&down, Instant::now());
        if chose && !holding.choosing() {
            pressed.push(Press::LetGo);
        }
        if !pressed.is_empty() {
            shared.pressed.lock().unwrap_or_else(PoisonError::into_inner).extend(pressed);
            waker.wake();
        }
    }
}

#[cfg(not(vega))]
use computer::listen;
#[cfg(vega)]
pub use told::hold;
#[cfg(vega)]
use told::listen;

/// The controllers of a system whose own program reads them ([`crate::host`]).
#[cfg(vega)]
mod told {
    use std::sync::Condvar;

    use super::*;

    /// How they are held, and whether that was looked at.
    static NOW: Mutex<(Vec<Held>, bool)> = Mutex::new((Vec::new(), true));
    static CHANGED: Condvar = Condvar::new();

    /// Every controller there is, as it is held now. Said each time one does something.
    pub fn hold(pads: Vec<Held>) {
        *NOW.lock().unwrap_or_else(PoisonError::into_inner) = (pads, false);
        CHANGED.notify_all();
    }

    pub fn listen(shared: &Shared, waker: &Waker) {
        loop {
            while !shared.focused.load(Ordering::Acquire) {
                std::thread::park();
            }
            read(
                shared,
                waker,
                // Vega has no call that shakes a controller.
                |wait, _| {
                    let now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
                    let mut now = match wait {
                        None => CHANGED.wait_while(now, |(_, seen)| *seen).unwrap_or_else(PoisonError::into_inner),
                        Some(wait) => {
                            let waited = CHANGED.wait_timeout_while(now, wait, |(_, seen)| *seen);
                            waited.unwrap_or_else(PoisonError::into_inner).0
                        }
                    };
                    now.1 = true;
                    now.0.clone()
                },
                |pad, button| pad.buttons[button] > 0.5,
            );
        }
    }
}

#[cfg(not(vega))]
mod computer {
    use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
    use gilrs::{Axis, Button as Pad, Gilrs, PowerInfo};

    use super::*;

    /// The buttons in the web's order ([`Held`]). The triggers and the D-pad are among them.
    const WHOLE: [Pad; 17] = [
        Pad::South,
        Pad::East,
        Pad::West,
        Pad::North,
        Pad::LeftTrigger,
        Pad::RightTrigger,
        Pad::LeftTrigger2,
        Pad::RightTrigger2,
        Pad::Select,
        Pad::Start,
        Pad::LeftThumb,
        Pad::RightThumb,
        Pad::DPadUp,
        Pad::DPadDown,
        Pad::DPadLeft,
        Pad::DPadRight,
        Pad::Mode,
    ];

    fn whole(pads: &Gilrs) -> Vec<Held> {
        let mut all = Vec::new();
        for (id, pad) in pads.gamepads() {
            let value = |button| pad.button_data(button).map_or(0.0, |data| data.value());
            all.push(Held {
                id: id.into(),
                name: pad.name().to_owned(),
                model: pad.vendor_id().zip(pad.product_id()),
                buttons: WHOLE.map(value),
                axes: [
                    pad.value(Axis::LeftStickX),
                    -pad.value(Axis::LeftStickY),
                    pad.value(Axis::RightStickX),
                    -pad.value(Axis::RightStickY),
                ],
                battery: match pad.power_info() {
                    PowerInfo::Discharging(full) => Some((full, false)),
                    PowerInfo::Charging(full) => Some((full, true)),
                    PowerInfo::Charged => Some((100, true)),
                    PowerInfo::Unknown | PowerInfo::Wired => None,
                },
                rumbles: pad.is_ff_supported(),
                motion: None,
                touchpad: None,
            });
        }
        all
    }

    /// Starts what is to shake. An effect stops when it is dropped, so the last one of each controller is kept.
    fn shake(pads: &mut Gilrs, asked: Vec<Rumble>, playing: &mut Vec<(usize, Effect)>) {
        for rumble in asked {
            playing.retain(|(pad, _)| *pad != rumble.pad);
            let Some(id) = pads.gamepads().find(|(id, _)| usize::from(*id) == rumble.pad).map(|(id, _)| id) else {
                continue;
            };
            if rumble.strong <= 0.0 && rumble.weak <= 0.0 {
                continue;
            }
            let power = |share: f32| (share.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
            let scheduling = Replay { play_for: Ticks::from_ms(rumble.ms.clamp(20, 5_000)), ..Replay::default() };
            let of = |kind| BaseEffect { kind, scheduling, ..BaseEffect::default() };
            let made = EffectBuilder::new()
                .add_effect(of(BaseEffectType::Strong { magnitude: power(rumble.strong) }))
                .add_effect(of(BaseEffectType::Weak { magnitude: power(rumble.weak) }))
                .repeat(gilrs::ff::Repeat::For(Ticks::from_ms(rumble.ms.clamp(20, 5_000))))
                .gamepads(&[id])
                .finish(pads);
            match made.and_then(|effect| effect.play().map(|()| effect)) {
                Ok(effect) => playing.push((rumble.pad, effect)),
                Err(error) => log::debug!("A controller doesn't shake: {error}"),
            }
        }
    }

    pub fn listen(shared: &Shared, waker: &Waker) {
        loop {
            while !shared.focused.load(Ordering::Acquire) {
                std::thread::park();
            }
            let pads = match Gilrs::new() {
                Ok(pads) => std::cell::RefCell::new(pads),
                Err(error) => return log::warn!("No game controllers: {error}"),
            };
            let mut shaking = Vec::new();
            read(
                shared,
                waker,
                |wait, asked| {
                    let mut pads = pads.borrow_mut();
                    pads.next_event_blocking(wait.or(LOOK));
                    while pads.next_event().is_some() {}
                    shake(&mut pads, asked, &mut shaking);
                    whole(&pads)
                },
                |held, button| {
                    let pads = pads.borrow();
                    pads.gamepads().any(|(id, pad)| usize::from(id) == held.id && pad.is_pressed(WHOLE[button]))
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(pads: &[usize], stick: (f32, f32), right_confirms: bool) -> Vec<Press> {
        let mut down = Vec::new();
        held(|pad| pads.contains(&pad), stick, right_confirms, &mut down);
        down
    }

    #[test]
    fn a_controller_presses_what_a_remote_does() {
        assert_eq!(down(&[button::SOUTH], (0.0, 0.0), false), [Press::Key(NamedKey::Enter)]);
        assert_eq!(down(&[button::SOUTH], (0.0, 0.0), true), [Press::Key(NamedKey::Escape)]);
        assert_eq!(down(&[button::EAST], (0.0, 0.0), true), [Press::Key(NamedKey::Enter)]);
        assert_eq!(down(&[button::LEFT_BUMPER], (0.0, 0.0), false), [Press::Button(Button::LeftBumper)]);
    }

    #[test]
    fn the_stick_goes_the_way_it_is_moved_most_and_not_at_rest() {
        assert_eq!(down(&[], (0.5, -0.5), false), []);
        assert_eq!(down(&[], (0.7, 0.9), false), [Press::Key(NamedKey::ArrowUp)]);
        assert_eq!(down(&[], (-0.9, 0.7), false), [Press::Key(NamedKey::ArrowLeft)]);
        // The D-pad and the stick the same way are one press.
        assert_eq!(down(&[button::LEFT], (-0.9, 0.0), false), [Press::Key(NamedKey::ArrowLeft)]);
    }

    #[test]
    fn a_direction_held_comes_again_and_a_choice_does_not() {
        let (left, enter) = (Press::Key(NamedKey::ArrowLeft), Press::Key(NamedKey::Enter));
        let mut holding = Holding::default();
        let start = Instant::now();
        assert_eq!(holding.now(&[left, enter], start), [left, enter]);
        assert_eq!(holding.now(&[left, enter], start + Duration::from_millis(300)), []);
        assert_eq!(holding.now(&[left, enter], start + FIRST), [left]);
        assert_eq!(holding.now(&[left, enter], start + FIRST + AGAIN), [left]);
        // Let go of: nothing is due, so the thread sleeps.
        assert_eq!(holding.now(&[], start + FIRST + AGAIN), []);
        assert_eq!(holding.due(), None);
        assert_eq!(holding.now(&[enter], start + Duration::from_secs(2)), [enter]);
        assert_eq!(holding.due(), None);
    }
}
