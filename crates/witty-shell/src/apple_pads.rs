//! Game controllers on an iPhone, an iPad and an Apple TV, by the system's Game Controller framework. Read as they are,
//! while a game is played: the menus go by the presses the system makes of them. What shakes in them is the system's Core
//! Haptics.

#[cfg(not(target_os = "macos"))]
use std::collections::HashMap;
#[cfg(not(target_os = "macos"))]
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::rc::Retained;
#[cfg(not(target_os = "macos"))]
use objc2::runtime::ProtocolObject;
#[cfg(not(target_os = "macos"))]
use objc2_core_haptics::{
    CHHapticEngine, CHHapticEvent, CHHapticEventParameter, CHHapticEventParameterIDHapticIntensity,
    CHHapticEventParameterIDHapticSharpness, CHHapticEventTypeHapticContinuous, CHHapticPattern, CHHapticPatternPlayer,
};
#[cfg(not(target_os = "macos"))]
use objc2_foundation::{NSArray, NSError, NSString};
use objc2_game_controller::{
    GCColor, GCController, GCControllerButtonInput, GCControllerDirectionPad, GCDevice, GCDeviceBatteryState,
    GCInputDualShockTouchpadButton, GCInputDualShockTouchpadOne,
};
#[cfg(not(target_os = "macos"))]
use objc2_game_controller::{
    GCControllerPlayerIndex, GCHapticsLocalityDefault, GCInputButtonB, GCInputButtonY, GCInputLeftShoulder,
    GCInputRightShoulder, GCSystemGestureState,
};

#[cfg(not(target_os = "macos"))]
use crate::{GamePads, Rumble};
use crate::{Held, Sense};

#[cfg(not(target_os = "macos"))]
type Player = Retained<ProtocolObject<dyn CHHapticPatternPlayer>>;

#[cfg(not(target_os = "macos"))]
/// What shakes in one controller.
struct Shaking {
    engine: Retained<CHHapticEngine>,
    player: Option<Player>,
    /// What it shakes with now, and until when.
    now: (f32, f32),
    until: Instant,
}

#[derive(Default)]
pub(crate) struct ApplePads {
    #[cfg(not(target_os = "macos"))]
    shaking: HashMap<usize, Shaking>,
    sense: Sense,
    /// What the game on screen wants, and the controllers that were given it.
    #[cfg(not(target_os = "macos"))]
    game: Option<(GamePads, Vec<usize>)>,
}

/// Each player's colour on a PlayStation controller's light bar, as a console has it: blue, red, green, pink.
#[cfg(not(target_os = "macos"))]
const COLOURS: [[f32; 3]; 4] = [[0.0, 0.25, 1.0], [1.0, 0.0, 0.1], [0.0, 0.9, 0.2], [1.0, 0.2, 0.7]];

/// Whether the system acts on a controller's buttons itself, as it does with Home and Share.
#[cfg(not(target_os = "macos"))]
fn system_gestures(controller: &GCController, on: bool) {
    let state = if on { GCSystemGestureState::Enabled } else { GCSystemGestureState::Disabled };
    // SAFETY: the controller's own elements, set on the main thread.
    unsafe {
        for element in controller.physicalInputProfile().allElements().iter() {
            element.setPreferredSystemGestureState(state);
        }
    }
}

/// The same for as long as the controller is connected: the system keeps one object for it.
fn id_of(controller: &GCController) -> usize {
    std::ptr::from_ref(controller) as usize
}

#[cfg(not(target_os = "macos"))]
fn steady(strong: f32, weak: f32, seconds: f64) -> Result<Retained<CHHapticPattern>, Retained<NSError>> {
    // The heavy motor is dull and the light one sharp.
    let events: Vec<_> = [(strong, 0.1), (weak, 0.8)]
        .into_iter()
        .filter(|(strength, _)| *strength > 0.0)
        .map(|(strength, sharp)| {
            // SAFETY: plain objects of the framework, made from numbers in the range it takes.
            unsafe {
                let set = |id, value| {
                    CHHapticEventParameter::initWithParameterID_value(CHHapticEventParameter::alloc(), id, value)
                };
                let how = NSArray::from_retained_slice(&[
                    set(CHHapticEventParameterIDHapticIntensity, strength.clamp(0.0, 1.0)),
                    set(CHHapticEventParameterIDHapticSharpness, sharp),
                ]);
                CHHapticEvent::initWithEventType_parameters_relativeTime_duration(
                    CHHapticEvent::alloc(),
                    CHHapticEventTypeHapticContinuous,
                    &how,
                    0.0,
                    seconds,
                )
            }
        })
        .collect();
    // SAFETY: as above.
    unsafe {
        CHHapticPattern::initWithEvents_parameters_error(
            CHHapticPattern::alloc(),
            &NSArray::from_retained_slice(&events),
            &NSArray::new(),
        )
    }
}

#[cfg(not(target_os = "macos"))]
impl Shaking {
    fn start(controller: &GCController) -> Option<Self> {
        // SAFETY: the controller's own engine, used on the main thread only.
        let engine = unsafe { controller.haptics()?.createEngineWithLocality(GCHapticsLocalityDefault)? };
        // SAFETY: as above.
        unsafe {
            engine.setPlaysHapticsOnly(true);
            engine.startAndReturnError().ok()?;
        }
        Some(Self { engine, player: None, now: (0.0, 0.0), until: Instant::now() })
    }

    fn still(&mut self) {
        if let Some(player) = self.player.take() {
            // SAFETY: a player of this engine's.
            _ = unsafe { player.stopAtTime_error(0.0) };
        }
        self.now = (0.0, 0.0);
    }

    fn shake(&mut self, rumble: Rumble) -> Result<(), Retained<NSError>> {
        let (now, long) = (Instant::now(), Duration::from_millis(u64::from(rumble.ms)));
        // A game says the same again and again while it goes on.
        let more = now + long + Duration::from_millis(50) <= self.until;
        if self.now == (rumble.strong, rumble.weak) && more {
            return Ok(());
        }
        self.still();
        if rumble.strong <= 0.0 && rumble.weak <= 0.0 {
            return Ok(());
        }
        let pattern = steady(rumble.strong, rumble.weak, long.as_secs_f64())?;
        // SAFETY: a pattern that was just made, on this controller's engine.
        let player = unsafe {
            // It may have stopped by itself; one that runs is only told so.
            self.engine.startAndReturnError()?;
            let player = self.engine.createPlayerWithPattern_error(&pattern)?;
            player.startAtTime_error(0.0)?;
            player
        };
        (self.player, self.now, self.until) = (Some(player), (rumble.strong, rumble.weak), now + long);
        Ok(())
    }
}

fn pressed(button: &GCControllerButtonInput) -> f32 {
    // SAFETY: plain readings of the framework's own objects, on the main thread.
    unsafe { button.value() }
}

fn maybe(button: Option<Retained<GCControllerButtonInput>>) -> f32 {
    button.map_or(0.0, |button| pressed(&button))
}

/// Up is above zero there, and below it here.
fn stick(pad: &GCControllerDirectionPad) -> [f32; 2] {
    // SAFETY: as above.
    unsafe { [pad.xAxis().value(), -pad.yAxis().value()] }
}

/// How it is moved: what it feels in g, one upwards at rest, and how fast it turns in degrees a second.
fn moved(controller: &GCController, wanted: bool) -> Option<([f32; 3], [f32; 3])> {
    // SAFETY: plain readings of the framework's own objects, on the main thread.
    unsafe {
        let motion = controller.motion()?;
        if motion.sensorsRequireManualActivation() && motion.sensorsActive() != wanted {
            motion.setSensorsActive(wanted);
        }
        if !wanted {
            return None;
        }
        let (felt, turning) = (motion.acceleration(), motion.rotationRate());
        // The system counts what pulls, and games what holds against it.
        Some((
            [-felt.x as f32, -felt.y as f32, -felt.z as f32],
            [turning.x, turning.y, turning.z].map(|rate| rate.to_degrees() as f32),
        ))
    }
}

impl ApplePads {
    #[cfg(not(target_os = "macos"))]
    /// Asks a controller to shake, when it can.
    pub(crate) fn rumble(&mut self, rumble: Rumble) {
        if rumble.pad == 0 {
            crate::system::haptic_bump(rumble.strong.max(rumble.weak));
            return;
        }
        // SAFETY: as above.
        let all = unsafe { GCController::controllers() };
        let Some(controller) = all.iter().find(|controller| id_of(controller) == rumble.pad) else {
            self.shaking.remove(&rumble.pad);
            return;
        };
        if !self.shaking.contains_key(&rumble.pad)
            && let Some(shaking) = Shaking::start(&controller)
        {
            self.shaking.insert(rumble.pad, shaking);
        }
        if let Some(shaking) = self.shaking.get_mut(&rumble.pad)
            && let Err(error) = shaking.shake(rumble)
        {
            log::info!("A controller doesn't shake: {error}");
            self.shaking.remove(&rumble.pad);
        }
    }

    #[cfg(not(target_os = "macos"))]
    /// Readies the controllers for the game on screen, those that connect later too, and gives the system its buttons
    /// back when there is none.
    pub(crate) fn game(&mut self, wanted: Option<GamePads>) {
        if wanted.is_none() && self.game.is_none() {
            return;
        }
        // SAFETY: as above.
        let all = unsafe { GCController::controllers() };
        let ids: Vec<usize> = all.iter().map(|controller| id_of(&controller)).collect();
        let same = |had: &(GamePads, Vec<usize>)| Some(had.0) == wanted && had.1 == ids;
        if self.game.as_ref().is_some_and(same) {
            return;
        }
        let seek = wanted.is_some_and(|wanted| wanted.seek);
        if seek != self.game.as_ref().is_some_and(|had| had.0.seek) {
            // SAFETY: the framework's own search, started and stopped on the main thread, with nothing to call back.
            unsafe {
                if seek {
                    GCController::startWirelessControllerDiscoveryWithCompletionHandler(None);
                } else {
                    GCController::stopWirelessControllerDiscovery();
                }
            }
        }
        for controller in all.iter() {
            system_gestures(&controller, wanted.is_none());
            let id = id_of(&controller);
            let port = wanted.and_then(|wanted| wanted.players.iter().position(|player| *player == id));
            // The system has lights for four.
            let index = match port {
                Some(0) => GCControllerPlayerIndex::Index1,
                Some(1) => GCControllerPlayerIndex::Index2,
                Some(2) => GCControllerPlayerIndex::Index3,
                Some(3) => GCControllerPlayerIndex::Index4,
                _ => GCControllerPlayerIndex::IndexUnset,
            };
            // SAFETY: as above.
            unsafe {
                controller.setPlayerIndex(index);
                // A game that works the lights itself keeps them.
                if let (Some(port), None, Some(lamp)) = (port, self.sense.light, controller.light()) {
                    let [red, green, blue] = COLOURS[port % COLOURS.len()];
                    lamp.setColor(&GCColor::initWithRed_green_blue(GCColor::alloc(), red, green, blue));
                }
            }
        }
        if wanted.is_none() {
            self.sense.light = None;
        }
        self.game = wanted.map(|wanted| (wanted, ids));
    }

    pub(crate) fn sense(&mut self, sense: Sense) {
        self.sense = sense;
        let Some(light) = sense.light.map(|light| light.clamp(0.0, 1.0)) else { return };
        // SAFETY: as above.
        unsafe {
            for controller in GCController::controllers().iter() {
                if let Some(lamp) = controller.light() {
                    lamp.setColor(&GCColor::initWithRed_green_blue(GCColor::alloc(), light, light, light));
                }
            }
        }
    }

    /// No game is played: nothing shakes, and the sensors rest.
    pub(crate) fn rest(&mut self) {
        #[cfg(not(target_os = "macos"))]
        for (_, mut shaking) in self.shaking.drain() {
            shaking.still();
        }
        if !self.sense.motion {
            return;
        }
        self.sense.motion = false;
        // SAFETY: as above.
        for controller in unsafe { GCController::controllers() }.iter() {
            _ = moved(&controller, false);
        }
    }

    /// Every controller, as it is held now.
    pub(crate) fn read(&mut self) -> Vec<Held> {
        read(self.sense.motion)
    }
}

/// A DualSense's or a DualShock 4's touchpad: where the finger is, and whether it is clicked in.
fn touchpad(controller: &GCController) -> Option<([f32; 2], bool)> {
    // SAFETY: the framework's own constants and plain readings of its objects, on the main thread.
    unsafe {
        let profile = controller.physicalInputProfile();
        let surface = profile.dpads().objectForKey(GCInputDualShockTouchpadOne?)?;
        let click = profile.buttons().objectForKey(GCInputDualShockTouchpadButton?)?;
        Some((stick(&surface), click.isPressed()))
    }
}

/// A button by the name the framework has for it, when this controller has one.
#[cfg(not(target_os = "macos"))]
fn named(controller: &GCController, name: Option<&NSString>) -> Option<f32> {
    // SAFETY: plain readings of the framework's own objects, on the main thread.
    unsafe { controller.physicalInputProfile().buttons().objectForKey(name?).map(|button| pressed(&button)) }
}

/// Every controller: those with two sticks first, then the small ones.
fn read(motion: bool) -> Vec<Held> {
    // SAFETY: as above.
    unsafe {
        let mut held = Vec::new();
        for controller in GCController::controllers().iter() {
            let Some(pad) = controller.extendedGamepad() else { continue };
            let dpad = pad.dpad();
            let (left, right) = (stick(&pad.leftThumbstick()), stick(&pad.rightThumbstick()));
            let battery = controller.battery().map(|battery| {
                let full = (battery.batteryLevel() * 100.0).round().clamp(0.0, 100.0) as u8;
                (full, battery.batteryState() == GCDeviceBatteryState::Charging)
            });
            held.push(Held {
                id: id_of(&controller),
                name: controller.vendorName().map(|name| name.to_string()).unwrap_or_default(),
                model: None,
                buttons: [
                    pressed(&pad.buttonA()),
                    pressed(&pad.buttonB()),
                    pressed(&pad.buttonX()),
                    pressed(&pad.buttonY()),
                    pressed(&pad.leftShoulder()),
                    pressed(&pad.rightShoulder()),
                    pressed(&pad.leftTrigger()),
                    pressed(&pad.rightTrigger()),
                    maybe(pad.buttonOptions()),
                    pressed(&pad.buttonMenu()),
                    maybe(pad.leftThumbstickButton()),
                    maybe(pad.rightThumbstickButton()),
                    pressed(&dpad.up()),
                    pressed(&dpad.down()),
                    pressed(&dpad.left()),
                    pressed(&dpad.right()),
                    maybe(pad.buttonHome()),
                ],
                axes: [left[0], left[1], right[0], right[1]],
                battery,
                rumbles: controller.haptics().is_some(),
                motion: moved(&controller, motion),
                touchpad: touchpad(&controller),
            });
        }
        // An Apple TV's own remote and a single Joy-Con, after the other controllers so that a remote takes no player's
        // place from one. A remote's surface is a D-pad by where the finger is, its click is A and Play/Pause is B. What
        // else a small controller has goes by its name.
        #[cfg(not(target_os = "macos"))]
        for controller in GCController::controllers().iter() {
            if controller.extendedGamepad().is_some() {
                continue;
            }
            let Some(pad) = controller.microGamepad() else { continue };
            pad.setReportsAbsoluteDpadValues(true);
            let dpad = pad.dpad();
            let at = stick(&dpad);
            let mut buttons = [0.0; 17];
            buttons[0] = pressed(&pad.buttonA());
            match named(&controller, GCInputButtonB) {
                Some(b) => (buttons[1], buttons[2]) = (b, pressed(&pad.buttonX())),
                None => buttons[1] = pressed(&pad.buttonX()),
            }
            for (place, name) in [(3, GCInputButtonY), (4, GCInputLeftShoulder), (5, GCInputRightShoulder)] {
                buttons[place] = named(&controller, name).unwrap_or_default();
            }
            buttons[9] = pressed(&pad.buttonMenu());
            for (place, value) in [(12, -at[1]), (13, at[1]), (14, -at[0]), (15, at[0])] {
                buttons[place] = if value > 0.5 { 1.0 } else { 0.0 };
            }
            held.push(Held {
                id: id_of(&controller),
                name: controller.vendorName().map(|name| name.to_string()).unwrap_or_default(),
                model: None,
                buttons,
                axes: [at[0], at[1], 0.0, 0.0],
                battery: None,
                rumbles: false,
                motion: None,
                touchpad: None,
            });
        }
        held
    }
}
