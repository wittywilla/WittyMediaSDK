//! Game controllers for a page of the server that is a game: the system's web view may have no controllers of its own
//! (WebKitGTK on a desktop, a view in a window that isn't the active one), so the app reads them (`gilrs`) and gives
//! the page what the browser's Gamepad API would, in the standard layout, through `navigator.getGamepads()` and the
//! `gamepadconnected` and `gamepaddisconnected` events.
//!
//! Nothing here runs unless a page is open: the host asks to be woken for it only then, every 16 ms while a controller
//! is connected (a game that reads it every frame needs that) and once a second while none is, to hear one connect.

use std::time::Duration;

use gilrs::{Axis, Button, Gilrs};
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

/// Put in the page before it runs: what the page calls to be given the controllers, and what it reads them from.
pub const POLYFILL: &str = "(function(){var pads=[null,null,null,null];\
function send(type,pad){var e=new Event(type);e.gamepad=pad;window.dispatchEvent(e)}\
function make(p){return {id:p.id,index:p.index,connected:true,mapping:'standard',timestamp:performance.now(),axes:p.axes,\
buttons:p.buttons.map(function(v){return {pressed:v>0.5,touched:v>0,value:v}}),hapticActuators:[],vibrationActuator:null}}\
Object.defineProperty(navigator,'getGamepads',{value:function(){return pads.slice()},configurable:true});\
window.__wittyPads=function(list){for(var i=0;i<4;i++){var p=list[i],had=pads[i];\
if(p){pads[i]=make(p);if(!had)send('gamepadconnected',pads[i])}else if(had){pads[i]=null;send('gamepaddisconnected',had)}}}})();";

pub struct Pads {
    gilrs: Gilrs,
    /// What the page was last told, so that nothing is sent when nothing changed.
    last: String,
    connected: bool,
}

/// A number the page reads to two places, so that a stick's noise isn't a message.
fn rounded(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

impl Pads {
    /// `None` where the system has no way to read controllers.
    pub fn new() -> Option<Self> {
        match Gilrs::new() {
            Ok(gilrs) => Some(Self { gilrs, last: String::new(), connected: false }),
            Err(error) => {
                log::warn!("Controllers can't be read: {error}");
                None
            }
        }
    }

    /// How long until the next look.
    pub fn interval(&self) -> Duration {
        if self.connected { PLAYING } else { WAITING }
    }

    /// Reads the controllers, and says what to run in the page when they changed.
    pub fn poll(&mut self) -> Option<String> {
        while self.gilrs.next_event().is_some() {}
        let mut list = Vec::new();
        for (index, (_, pad)) in self.gilrs.gamepads().filter(|(_, pad)| pad.is_connected()).take(4).enumerate() {
            let axis = |axis: Axis, flip: bool| rounded(if flip { -pad.value(axis) } else { pad.value(axis) });
            let buttons: Vec<f64> = BUTTONS
                .iter()
                .map(|button| rounded(pad.button_data(*button).map_or(0.0, |data| data.value())))
                .collect();
            list.push(json!({
                "id": pad.name(),
                "index": index,
                // The Gamepad API has down as positive, and gilrs up.
                "axes": [axis(Axis::LeftStickX, false), axis(Axis::LeftStickY, true),
                         axis(Axis::RightStickX, false), axis(Axis::RightStickY, true)],
                "buttons": buttons,
            }));
        }
        self.connected = !list.is_empty();
        let script = format!("window.__wittyPads({})", Value::Array(list));
        if script == self.last {
            return None;
        }
        self.last.clone_from(&script);
        Some(script)
    }
}
