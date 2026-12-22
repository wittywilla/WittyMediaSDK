//! What Android says of its game controllers besides their buttons: how their sticks stand, their names, their batteries,
//! and how they shake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use accesskit_android::jni::{
    self, Env, JValue, errors::Result as Jni, jni_sig, jni_str,
    objects::{JObject, JString},
};
use winit::platform::android::activity::AndroidApp;
use winit_android::sticks::{Axes, HEARD};

use crate::Held;
use crate::activity::with_java;

/// How the sticks were moved since this was last asked. The event loop's own thread fills it.
static MOVED: Mutex<Vec<(i64, Axes)>> = Mutex::new(Vec::new());
/// A game is played: what is moved is the game's, and the system makes no arrow keys of it.
static WANTED: AtomicBool = AtomicBool::new(false);

fn heard(device: i64, axes: Axes) -> bool {
    let wanted = WANTED.load(Ordering::Relaxed);
    if wanted {
        MOVED.lock().unwrap_or_else(PoisonError::into_inner).push((device, axes));
    }
    wanted
}

pub(crate) fn listen(wanted: bool) {
    HEARD.get_or_init(|| heard);
    WANTED.store(wanted, Ordering::Relaxed);
}

pub(crate) fn moved() -> Vec<(i64, Axes)> {
    std::mem::take(&mut *MOVED.lock().unwrap_or_else(PoisonError::into_inner))
}

fn device<'a>(env: &mut Env<'a>, id: i64) -> Jni<Option<JObject<'a>>> {
    let class = env.find_class(jni_str!(jni = jni, "android/view/InputDevice"))?;
    let sig = jni_sig!(jni = jni, "(I)Landroid/view/InputDevice;");
    let found = env.call_static_method(class, jni_str!(jni = jni, "getDevice"), sig, &[JValue::Int(id as i32)])?.l()?;
    Ok((!found.is_null()).then_some(found))
}

fn vibrator<'a>(env: &mut Env<'a>, device: &JObject) -> Jni<Option<JObject<'a>>> {
    let sig = jni_sig!(jni = jni, "()Landroid/os/Vibrator;");
    let vibrator = env.call_method(device, jni_str!(jni = jni, "getVibrator"), sig, &[])?.l()?;
    if vibrator.is_null() {
        return Ok(None);
    }
    let has = env.call_method(&vibrator, jni_str!(jni = jni, "hasVibrator"), jni_sig!(jni = jni, "()Z"), &[])?.z()?;
    Ok(has.then_some(vibrator))
}

/// How full its battery is, from Android 12 on.
fn battery(env: &mut Env, device: &JObject) -> Jni<Option<(u8, bool)>> {
    let sig = jni_sig!(jni = jni, "()Landroid/hardware/BatteryState;");
    let state = env.call_method(device, jni_str!(jni = jni, "getBatteryState"), sig, &[])?.l()?;
    let there = env.call_method(&state, jni_str!(jni = jni, "isPresent"), jni_sig!(jni = jni, "()Z"), &[])?.z()?;
    let full = env.call_method(&state, jni_str!(jni = jni, "getCapacity"), jni_sig!(jni = jni, "()F"), &[])?.f()?;
    let status = env.call_method(&state, jni_str!(jni = jni, "getStatus"), jni_sig!(jni = jni, "()I"), &[])?.i()?;
    // 2 is charging, by Android's own number.
    Ok((there && full.is_finite()).then(|| ((full * 100.0).round().clamp(0.0, 100.0) as u8, status == 2)))
}

/// Fills in what the system knows of a controller.
pub(crate) fn describe(app: &AndroidApp, id: i64, held: &mut Held) {
    let told = with_java(app, |env, _| {
        let Some(device) = device(env, id)? else { return Ok(()) };
        let sig = jni_sig!(jni = jni, "()Ljava/lang/String;");
        let name = env.call_method(&device, jni_str!(jni = jni, "getName"), sig, &[])?.l()?;
        if !name.is_null() {
            held.name = env.cast_local::<JString>(name)?.try_to_string(env)?;
        }
        let vendor =
            env.call_method(&device, jni_str!(jni = jni, "getVendorId"), jni_sig!(jni = jni, "()I"), &[])?.i()?;
        let product =
            env.call_method(&device, jni_str!(jni = jni, "getProductId"), jni_sig!(jni = jni, "()I"), &[])?.i()?;
        held.model = (vendor != 0).then_some((vendor as u16, product as u16));
        held.rumbles = vibrator(env, &device)?.is_some();
        held.battery = battery(env, &device).unwrap_or_else(|_| {
            // An older Android has no such call.
            env.exception_clear();
            None
        });
        Ok(())
    });
    if let Err(error) = told {
        log::info!("Android said nothing of a controller: {error}");
    }
}

/// Shakes a controller: Android has one strength for both motors.
pub(crate) fn shake(app: &AndroidApp, id: i64, strength: f32, ms: u32) {
    let shaken = with_java(app, |env, _| {
        let Some(device) = device(env, id)? else { return Ok(()) };
        let Some(vibrator) = vibrator(env, &device)? else { return Ok(()) };
        let strength = (strength.clamp(0.0, 1.0) * 255.0) as i32;
        if strength == 0 || ms == 0 {
            env.call_method(&vibrator, jni_str!(jni = jni, "cancel"), jni_sig!(jni = jni, "()V"), &[])?;
            return Ok(());
        }
        let class = env.find_class(jni_str!(jni = jni, "android/os/VibrationEffect"))?;
        let sig = jni_sig!(jni = jni, "(JI)Landroid/os/VibrationEffect;");
        let how = [JValue::Long(i64::from(ms)), JValue::Int(strength)];
        let effect = env.call_static_method(class, jni_str!(jni = jni, "createOneShot"), sig, &how)?.l()?;
        let sig = jni_sig!(jni = jni, "(Landroid/os/VibrationEffect;)V");
        env.call_method(&vibrator, jni_str!(jni = jni, "vibrate"), sig, &[(&effect).into()]).map(drop)
    });
    if let Err(error) = shaken {
        log::info!("A controller doesn't shake: {error}");
    }
}
