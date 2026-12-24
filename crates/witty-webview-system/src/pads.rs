//! Game controllers for a page of the server and for a module's view that asks for them: the system's web view may have no controllers of its own
//! (WebKitGTK on a desktop, a view in a window that isn't the active one), so the app reads them (`gilrs`) and gives
//! the page what the browser's Gamepad API would, in the standard layout, through `navigator.getGamepads()`, the
//! `gamepadconnected` and `gamepaddisconnected` events and `vibrationActuator`. Controllers shake on Windows and Linux;
//! `gilrs` moves none on macOS, where `vibrationActuator` is null.
//!
//! A frame in the page has them when its `allow` gives it `gamepad`, or when it is of the page's own origin and `allow`
//! says nothing (`pads.js`).
//!
//! Nothing here runs unless such a page is on the screen: the host asks to be woken for it only then, every 16 ms while a controller
//! is connected (a game that reads it every frame needs that) and once a second while none is, to hear one connect.

use std::time::Duration;

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{Axis, Button, GamepadId, Gilrs};
use serde_json::{Value, json};

/// How often to look while a controller is connected.
pub const PLAYING: Duration = Duration::from_millis(16);
/// How often to look for one to connect.
pub const WAITING: Duration = Duration::from_secs(1);

/// The standard layout's buttons, in the order of the Gamepad API's `buttons`.
const BUTTONS: [Button; 17] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::LeftTrigger2,
    Button::RightTrigger2,
    Button::Select,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Mode,
];

/// What a page or a view is told, and what it asks for: one for each that is open. The page's script and this know each
/// other by `key`, which nobody can guess.
pub struct Heard {
    key: String,
    /// Whether the view is on the screen. One that isn't has no controllers and moves none.
    shown: bool,
    /// What the page was last told, so that nothing is sent when nothing changed.
    told: Option<String>,
    /// The last effect asked for on each controller, until the next look: however often a page asks, no more is held.
    asked: [Option<Rumble>; 4],
}

/// How a controller is to shake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rumble {
    /// Its place in the page's list.
    pad: usize,
    /// How hard the two motors run, 0 to 1. Both at 0 is still.
    strong: f32,
    weak: f32,
    ms: u32,
}

/// The longest effect, as browsers have it.
const LONGEST: u32 = 5_000;

impl Rumble {
    /// What a page asks for, held to what a controller is let do. `None` when it makes no sense.
    fn read(said: &Value) -> Option<Self> {
        let pad = usize::try_from(said["pad"].as_u64()?).ok().filter(|pad| *pad < 4)?;
        let power = |name: &str| said[name].as_f64().map(|share| share.clamp(0.0, 1.0) as f32);
        let ms = said["ms"].as_f64()?.clamp(0.0, f64::from(LONGEST)) as u32;
        Some(Self { pad, strong: power("strong")?, weak: power("weak")?, ms })
    }
}

impl Heard {
    pub fn new(key: String) -> Self {
        Self { key, shown: false, told: None, asked: [None; 4] }
    }

    /// Put in every document of the web view before it runs: what a page is given the controllers with, and what it and
    /// the frames in it that may have them read them from.
    pub fn script(&self) -> String {
        include_str!("pads.js").replace("{KEY}", &self.key)
    }

    /// Reads a message of the page. False when it is about something else.
    pub fn hear(&mut self, message: &str) -> bool {
        let Some(said) = message.strip_prefix(&self.key) else { return false };
        let Ok(said) = serde_json::from_str::<Value>(said) else { return true };
        if said["ready"] == true {
            self.told = None;
        } else if let Some(rumble) = Rumble::read(&said).filter(|_| self.shown) {
            self.asked[rumble.pad] = Some(rumble);
        }
        true
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    /// The view is on the screen now, or off it. Gives what to run in the page as it goes: it has no controllers then.
    pub fn show(&mut self, shown: bool) -> Option<String> {
        self.shown = shown;
        self.asked = [None; 4];
        if shown { None } else { self.tell(&told("[]")) }
    }

    /// What to run in the page, unless it was told the same before.
    pub fn tell(&mut self, script: &str) -> Option<String> {
        if self.told.as_deref() == Some(script) {
            return None;
        }
        self.told = Some(script.to_owned());
        self.told.clone()
    }

    pub fn asked(&mut self) -> impl Iterator<Item = Rumble> {
        std::mem::take(&mut self.asked).into_iter().flatten()
    }
}

/// The script that gives a page the controllers.
fn told(list: &str) -> String {
    format!("window.__wittyPads&&window.__wittyPads({list})")
}

pub struct Pads {
    gilrs: Gilrs,
    /// The controllers as pages count them.
    seen: Vec<GamepadId>,
    /// What shakes. An effect stops when it is dropped.
    playing: Vec<(GamepadId, Effect)>,
}

/// A number the page reads to two places, so that a stick's noise isn't a message.
fn rounded(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

impl Pads {
    /// `None` where the system has no way to read controllers.
    pub fn new() -> Option<Self> {
        match Gilrs::new() {
            Ok(gilrs) => Some(Self { gilrs, seen: Vec::new(), playing: Vec::new() }),
            Err(error) => {
                log::warn!("Controllers can't be read: {error}");
                None
            }
        }
    }

    /// How long until the next look.
    pub fn interval(&self) -> Duration {
        if self.seen.is_empty() { WAITING } else { PLAYING }
    }

    /// Reads the controllers, and gives what to run in a page for them.
    pub fn look(&mut self) -> String {
        while self.gilrs.next_event().is_some() {}
        let mut list = Vec::new();
        self.seen.clear();
        for (index, (id, pad)) in self.gilrs.gamepads().filter(|(_, pad)| pad.is_connected()).take(4).enumerate() {
            let axis = |axis: Axis, flip: bool| rounded(if flip { -pad.value(axis) } else { pad.value(axis) });
            let buttons: Vec<f64> = BUTTONS
                .iter()
                .map(|button| rounded(pad.button_data(*button).map_or(0.0, |data| data.value())))
                .collect();
            self.seen.push(id);
            list.push(json!({
                "id": pad.name(),
                "index": index,
                // The Gamepad API has down as positive, and gilrs up.
                "axes": [axis(Axis::LeftStickX, false), axis(Axis::LeftStickY, true),
                         axis(Axis::RightStickX, false), axis(Axis::RightStickY, true)],
                "buttons": buttons,
                "rumbles": pad.is_ff_supported(),
            }));
        }
        told(&Value::Array(list).to_string())
    }

    /// Shakes a controller, in place of what it did.
    pub fn shake(&mut self, rumble: Rumble) {
        let Some(id) = self.seen.get(rumble.pad).copied() else { return };
        self.playing.retain(|(pad, _)| *pad != id);
        if rumble.ms == 0 || (rumble.strong <= 0.0 && rumble.weak <= 0.0) {
            return;
        }
        // A motor hardly starts in less than 20 ms.
        let long = Ticks::from_ms(rumble.ms.max(20));
        let power = |share: f32| (share * f32::from(u16::MAX)) as u16;
        let scheduling = Replay { play_for: long, ..Replay::default() };
        let of = |kind| BaseEffect { kind, scheduling, ..BaseEffect::default() };
        let made = EffectBuilder::new()
            .add_effect(of(BaseEffectType::Strong { magnitude: power(rumble.strong) }))
            .add_effect(of(BaseEffectType::Weak { magnitude: power(rumble.weak) }))
            .repeat(Repeat::For(long))
            .gamepads(&[id])
            .finish(&mut self.gilrs);
        match made.and_then(|effect| effect.play().map(|()| effect)) {
            Ok(effect) => self.playing.push((id, effect)),
            Err(error) => log::debug!("A controller doesn't shake: {error}"),
        }
    }

    /// Stops every controller that shakes.
    pub fn still(&mut self) {
        self.playing.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_shakes_a_controller_within_limits_and_only_while_it_is_shown() {
        let mut heard = Heard::new("k3y".into());
        let ask = |pad: i32, strong: f64, ms: f64| {
            format!("k3y{}", json!({"pad": pad, "strong": strong, "weak": 0.5, "ms": ms}))
        };
        assert!(heard.hear(&ask(0, 1.0, 100.0)));
        assert_eq!(heard.asked().count(), 0, "it isn't on the screen");
        heard.show(true);
        for message in
            [ask(0, 9.0, 1e9), ask(4, 1.0, 100.0), ask(-1, 1.0, 100.0), "k3y{".into(), "k3y{\"pad\":1}".into()]
        {
            assert!(heard.hear(&message));
        }
        assert_eq!(heard.asked().collect::<Vec<_>>(), [Rumble { pad: 0, strong: 1.0, weak: 0.5, ms: LONGEST }]);
        for _ in 0..1000 {
            heard.hear(&ask(1, 1.0, 100.0));
        }
        assert_eq!(heard.asked().count(), 1, "however often it asks");
        assert!(!heard.hear(r#"other{"pad":0,"strong":1,"weak":1,"ms":9}"#), "it has no key");
        heard.hear(&ask(0, 1.0, 100.0));
        assert!(
            heard.show(false).is_some_and(|script| script.ends_with("([])")),
            "nor has it controllers when it goes"
        );
        assert_eq!(heard.asked().count(), 0);
    }

    /// Runs `pads.js` in made-up windows. Only where there is a Node: it takes no window and no web view.
    #[test]
    fn only_a_frame_that_was_allowed_gets_the_controllers() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/frames.mjs");
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/pads.js");
        match std::process::Command::new("node").args([file, script]).output() {
            Ok(ran) => assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr)),
            Err(error) => eprintln!("not run, as there is no Node: {error}"),
        }
    }
}
