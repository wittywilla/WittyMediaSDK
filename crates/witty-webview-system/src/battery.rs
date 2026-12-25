//! WebKit on an iPhone or iPad gives a page neither the device's battery nor a controller's, so a page that is a game is
//! given both by the app, as numbers only: `navigator.getBattery`, and `battery` on each gamepad.

use objc2_foundation::MainThreadMarker;
use objc2_game_controller::{GCController, GCDeviceBatteryState};
use objc2_ui_kit::{UIDevice, UIDeviceBatteryState};

/// Before a page's own scripts: what it asks is answered from what [`told`] says.
pub const POLYFILL: &str = r"
(function(){try{
var st={level:1,charging:true,chargingTime:0,dischargingTime:Infinity},pads=[],bm=new EventTarget();
['level','charging','chargingTime','dischargingTime'].forEach(function(k){Object.defineProperty(bm,k,{get:function(){return st[k]}})});
navigator.getBattery=function(){return Promise.resolve(bm)};
window.__wittyBattery=function(d,p){if(d){st.level=d.level;st.charging=d.charging}pads=p||[];
['levelchange','chargingchange'].forEach(function(e){bm.dispatchEvent(new Event(e))});
Array.prototype.forEach.call(document.querySelectorAll('iframe'),function(f){f.contentWindow&&f.contentWindow.postMessage({wittyBattery:[d,p]},'*')})};
addEventListener('message',function(e){var b=e.source===parent&&parent!==window&&e.data&&e.data.wittyBattery;
if(b)window.__wittyBattery(b[0],b[1])});
var get=navigator.getGamepads&&navigator.getGamepads.bind(navigator);
if(get)navigator.getGamepads=function(){var n=0;return Array.prototype.map.call(get(),function(g){
if(!g||g.connected===false)return g;var b=pads[n++];if(!b)return g;
return new Proxy(g,{get:function(t,k){if(k==='battery')return b;var v=t[k];return typeof v==='function'?v.bind(t):v}})})};
}catch(e){}})();
";

/// The batteries as they are now, as the call that tells a page.
pub fn told() -> Option<String> {
    let device = UIDevice::currentDevice(MainThreadMarker::new()?);
    device.setBatteryMonitoringEnabled(true);
    let one = |level: f32, charging: bool| format!("{{\"level\":{:.2},\"charging\":{charging}}}", level.min(1.0));
    let level = device.batteryLevel();
    let charging = matches!(device.batteryState(), UIDeviceBatteryState::Charging | UIDeviceBatteryState::Full);
    // Below zero is not known.
    let own = if level >= 0.0 { one(level, charging) } else { "null".to_owned() };
    // SAFETY: the list and each controller's battery are only read, on the main thread.
    let pads: Vec<String> = unsafe {
        GCController::controllers()
            .iter()
            .map(|controller| match controller.battery() {
                Some(battery) => {
                    let state = battery.batteryState();
                    let charging = matches!(state, GCDeviceBatteryState::Charging | GCDeviceBatteryState::Full);
                    one(battery.batteryLevel().max(0.0), charging)
                }
                None => "null".to_owned(),
            })
            .collect()
    };
    Some(format!("window.__wittyBattery&&window.__wittyBattery({own},[{}])", pads.join(",")))
}
