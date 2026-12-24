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
use objc2_foundation::{NSArray, NSError};
#[cfg(not(target_os = "macos"))]
use objc2_game_controller::GCHapticsLocalityDefault;
use objc2_game_controller::{
    GCColor, GCController, GCControllerButtonInput, GCControllerDirectionPad, GCDevice, GCDeviceBatteryState,
};

#[cfg(not(target_os = "macos"))]
use crate::Rumble;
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

/// Every controller with two sticks. The TV's own remote isn't one.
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
            });
        }
        // An Apple TV's own remote, after the controllers so that it takes no player's place from one. Its surface is a
        // D-pad by where the finger is, its click is A and Play/Pause is X.
        #[cfg(target_os = "tvos")]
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
            buttons[2] = pressed(&pad.buttonX());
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
            });
        }
        held
    }
}
