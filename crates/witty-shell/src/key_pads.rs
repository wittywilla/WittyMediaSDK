//! Game controllers on Android, whose buttons come as keys and whose sticks come by themselves. The D-pad of a controller
//! is that controller's, and a remote's stays the keys it is.

use std::collections::HashMap;
use std::hash::Hash;

use crate::Held;

/// Android's numbers for a controller's buttons, and where each is in the web's order.
const BUTTONS: [(u32, usize); 13] = [
    (96, 0),
    (97, 1),
    (99, 2),
    (100, 3),
    (102, 4),
    (103, 5),
    (104, 6),
    (105, 7),
    (109, 8),
    (108, 9),
    (106, 10),
    (107, 11),
    (110, 16),
];

/// The controllers whose buttons have been seen.
pub(crate) struct KeyPads<D>(HashMap<D, Held>);

impl<D> Default for KeyPads<D> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<D: Eq + Hash> KeyPads<D> {
    /// A key went down or up. `true` when it is a controller's.
    pub fn key(&mut self, device: D, native: Option<u32>, code: &str, down: bool) -> bool {
        let next = self.0.len();
        let button = native.and_then(|native| BUTTONS.iter().find(|(key, _)| *key == native)).map(|(_, at)| *at);
        let (at, held) = match button {
            Some(at) => {
                let new = || Held { id: next, name: "Controller".into(), ..Held::default() };
                (at, self.0.entry(device).or_insert_with(new))
            }
            None => {
                let at = match code {
                    "ArrowUp" => 12,
                    "ArrowDown" => 13,
                    "ArrowLeft" => 14,
                    "ArrowRight" => 15,
                    _ => return false,
                };
                let Some(held) = self.0.get_mut(&device) else { return false };
                (at, held)
            }
        };
        held.buttons[at] = f32::from(u8::from(down));
        true
    }

    /// Sticks and triggers moved: the left stick, the right one, the triggers by each of their two names, and the D-pad.
    pub fn moved(&mut self, device: D, axes: [f32; 10]) {
        let next = self.0.len();
        let new = || Held { id: next, name: "Controller".into(), ..Held::default() };
        let held = self.0.entry(device).or_insert_with(new);
        held.axes.copy_from_slice(&axes[..4]);
        for (at, trigger) in [(6, axes[4].max(axes[6])), (7, axes[5].max(axes[7]))] {
            // Those of some controllers are only buttons, and their axes stay at rest.
            if trigger > 0.0 || held.buttons[at] < 1.0 {
                held.buttons[at] = trigger;
            }
        }
        for (at, axis, way) in [(12, 9, -1.0), (13, 9, 1.0), (14, 8, -1.0), (15, 8, 1.0)] {
            held.buttons[at] = f32::from(u8::from(axes[axis] * way > 0.5));
        }
    }

    /// Changes what is known of each controller: its name, its battery.
    #[cfg(target_os = "android")]
    pub fn each(&mut self, mut tell: impl FnMut(&D, &mut Held)) {
        self.0.iter_mut().for_each(|(device, held)| tell(device, held));
    }

    pub fn all(&self) -> Vec<Held> {
        let mut all: Vec<Held> = self.0.values().cloned().collect();
        all.sort_by_key(|held| held.id);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remotes_arrows_stay_keys_and_a_controllers_are_its_own() {
        let mut pads = KeyPads::default();
        assert!(!pads.key(1, None, "ArrowUp", true));
        assert!(pads.key(2, Some(96), "", true));
        assert!(pads.key(2, None, "ArrowUp", true));
        assert!(!pads.key(1, None, "ArrowUp", true));
        let all = pads.all();
        assert_eq!((all.len(), all[0].buttons[0], all[0].buttons[12]), (1, 1.0, 1.0));
    }
    #[test]
    fn sticks_triggers_and_a_dpad_of_axes_are_read() {
        let mut pads = KeyPads::default();
        pads.moved(7, [0.5, -1.0, 0.0, 0.25, 0.0, 0.75, 0.0, 0.0, -1.0, 0.0]);
        let held = &pads.all()[0];
        assert_eq!(held.axes, [0.5, -1.0, 0.0, 0.25]);
        assert_eq!((held.buttons[7], held.buttons[14], held.buttons[15]), (0.75, 1.0, 0.0));
        // A trigger that is only a button stays held while a stick moves.
        assert!(pads.key(7, Some(104), "", true));
        pads.moved(7, [0.0; 10]);
        assert_eq!(pads.all()[0].buttons[6], 1.0);
    }
}
