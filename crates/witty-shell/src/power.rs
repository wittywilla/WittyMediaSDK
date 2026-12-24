//! How full this device's own battery is, for a game that covers the system's own sign of it.

use winit::event_loop::ActiveEventLoop;

/// In percent, and whether it charges. `None` where there is no battery, or the system says nothing.
#[cfg(any(windows, target_os = "macos", all(target_os = "linux", not(vega))))]
pub(crate) fn read(_event_loop: &dyn ActiveEventLoop) -> Option<(u8, bool)> {
    use starship_battery::units::ratio::percent;
    use starship_battery::{Manager, State};

    let battery = Manager::new().ok()?.batteries().ok()?.find_map(Result::ok)?;
    let full = battery.state_of_charge().get::<percent>().round().clamp(0.0, 100.0) as u8;
    Some((full, matches!(battery.state(), State::Charging | State::Full)))
}

#[cfg(target_os = "ios")]
pub(crate) fn read(_event_loop: &dyn ActiveEventLoop) -> Option<(u8, bool)> {
    use objc2_foundation::MainThreadMarker;
    use objc2_ui_kit::{UIDevice, UIDeviceBatteryState};

    let device = UIDevice::currentDevice(MainThreadMarker::new()?);
    device.setBatteryMonitoringEnabled(true);
    // Below zero is not known.
    let level = device.batteryLevel();
    let charging = matches!(device.batteryState(), UIDeviceBatteryState::Charging | UIDeviceBatteryState::Full);
    (level >= 0.0).then(|| ((level * 100.0).round().min(100.0) as u8, charging))
}

/// A television is on the mains.
#[cfg(target_os = "tvos")]
pub(crate) fn read(_event_loop: &dyn ActiveEventLoop) -> Option<(u8, bool)> {
    None
}

#[cfg(target_os = "android")]
pub(crate) fn read(event_loop: &dyn ActiveEventLoop) -> Option<(u8, bool)> {
    use accesskit_android::jni::{self, JValue, jni_sig, jni_str};
    use winit::platform::android::ActiveEventLoopExtAndroid;

    let told = crate::activity::with_java(event_loop.android_app(), |env, activity| {
        let name = env.new_string("batterymanager")?;
        let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Object;");
        let asked = [(&name).into()];
        let manager = env.call_method(activity, jni_str!(jni = jni, "getSystemService"), sig, &asked)?.l()?;
        if manager.is_null() {
            return Ok(None);
        }
        // 4 is how full it is, in percent; 6 is its state, of which 2 is charging and 5 full.
        let mut number = |which| {
            let sig = jni_sig!(jni = jni, "(I)I");
            env.call_method(&manager, jni_str!(jni = jni, "getIntProperty"), sig, &[JValue::Int(which)])?.i()
        };
        let (full, state) = (number(4)?, number(6)?);
        Ok(u8::try_from(full).ok().filter(|full| (1..=100).contains(full)).map(|full| (full, matches!(state, 2 | 5))))
    });
    told.ok().flatten()
}

/// A television has no battery.
#[cfg(vega)]
pub(crate) fn read(_: &dyn ActiveEventLoop) -> Option<(u8, bool)> {
    None
}
