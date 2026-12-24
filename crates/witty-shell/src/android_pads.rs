//! What Android says of its game controllers besides their buttons: how their sticks stand, their names, their batteries,
//! and how they shake.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use accesskit_android::jni::{
    self, Env, JValue,
    errors::Result as Jni,
    jni_sig, jni_str,
    objects::{JClass, JFloatArray, JObject, JString},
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

/// Who made a controller.
pub(crate) fn maker(app: &AndroidApp, id: i64) -> Option<u16> {
    let told = with_java(app, |env, _| {
        let Some(device) = device(env, id)? else { return Ok(None) };
        let maker =
            env.call_method(&device, jni_str!(jni = jni, "getVendorId"), jni_sig!(jni = jni, "()I"), &[])?.i()?;
        Ok(u16::try_from(maker).ok())
    });
    told.ok().flatten()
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

const CLASS: &str = "com.wittywilla.wittymediaclient.next.Controllers";

/// The app's own class for what takes more than a call or two.
fn controllers<T>(app: &AndroidApp, then: impl FnOnce(&mut Env, &JClass) -> Jni<T>) -> Jni<T> {
    with_java(app, |env, activity| {
        // This thread has only the system's loader; the activity has the app's.
        let sig = jni_sig!(jni = jni, "()Ljava/lang/ClassLoader;");
        let loader = env.call_method(activity, jni_str!(jni = jni, "getClassLoader"), sig, &[])?.l()?;
        let name = env.new_string(CLASS)?;
        let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Class;");
        let found = env.call_method(&loader, jni_str!(jni = jni, "loadClass"), sig, &[(&name).into()])?.l()?;
        let class = env.cast_local::<JClass>(found)?;
        then(env, &class)
    })
}

/// Shakes a controller's two motors.
pub(crate) fn shake(app: &AndroidApp, id: i64, strong: f32, weak: f32, ms: u32) {
    let shaken = controllers(app, |env, class| {
        let how =
            [JValue::Int(id as i32), JValue::Float(strong), JValue::Float(weak), JValue::Int(ms.min(60_000) as i32)];
        env.call_static_method(class, jni_str!(jni = jni, "rumble"), jni_sig!(jni = jni, "(IFFI)V"), &how).map(drop)
    });
    if let Err(error) = shaken {
        log::info!("A controller doesn't shake: {error}");
    }
}

/// Sets a controller's light.
pub(crate) fn light(app: &AndroidApp, id: i64, share: f32) {
    let lit = controllers(app, |env, class| {
        let how = [JValue::Int(id as i32), JValue::Float(share)];
        env.call_static_method(class, jni_str!(jni = jni, "light"), jni_sig!(jni = jni, "(IF)V"), &how).map(drop)
    });
    if let Err(error) = lit {
        log::info!("A controller's light can't be set: {error}");
    }
}

/// How a controller is moved: acceleration in g and turning in degrees a second.
pub(crate) fn motion(app: &AndroidApp, id: i64) -> Option<([f32; 3], [f32; 3])> {
    controllers(app, |env, class| {
        let sig = jni_sig!(jni = jni, "(I)[F");
        let told = env.call_static_method(class, jni_str!(jni = jni, "motion"), sig, &[JValue::Int(id as i32)])?.l()?;
        if told.is_null() {
            return Ok(None);
        }
        let mut now = [0.0; 6];
        env.cast_local::<JFloatArray>(told)?.get_region(env, 0, &mut now)?;
        Ok(Some(([now[0], now[1], now[2]], [now[3], now[4], now[5]])))
    })
    .unwrap_or_default()
}

/// Stops the sensors of every controller.
pub(crate) fn rest(app: &AndroidApp) {
    let rested = controllers(app, |env, class| {
        env.call_static_method(class, jni_str!(jni = jni, "rest"), jni_sig!(jni = jni, "()V"), &[]).map(drop)
    });
    if let Err(error) = rested {
        log::info!("Controllers' sensors weren't stopped: {error}");
    }
}
