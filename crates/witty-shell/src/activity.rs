//! What has to be asked of Android's own activity.

use accesskit_android::jni::{
    self, Env, JValue, JavaVM, errors::Result as Jni, jni_sig, jni_str, objects::JObject, strings::JNIStr,
};
use winit::dpi::PhysicalInsets;
use winit::event_loop::ActiveEventLoop;
use winit::platform::android::{ActiveEventLoopExtAndroid, activity::AndroidApp};

pub fn with_java<T>(app: &AndroidApp, work: impl FnOnce(&mut Env, &JObject) -> Jni<T>) -> Jni<T> {
    // SAFETY: both come from the running activity, which outlives the window.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) };
    vm.attach_current_thread(|env| {
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr() as *mut _) };
        let done = work(env, &activity);
        if done.is_err() {
            env.exception_clear();
        }
        // It isn't ours to let go of.
        let _ = activity.into_raw();
        done
    })
}

/// The view the whole window is in.
pub fn view<'a>(env: &mut Env<'a>, activity: &JObject) -> Jni<JObject<'a>> {
    let window = env.call_method(
        activity,
        jni_str!(jni = jni, "getWindow"),
        jni_sig!(jni = jni, "()Landroid/view/Window;"),
        &[],
    );
    let name = jni_str!(jni = jni, "getDecorView");
    env.call_method(window?.l()?, name, jni_sig!(jni = jni, "()Landroid/view/View;"), &[])?.l()
}

/// Goes to the home screen, and leaves the app as it is for when someone comes back.
pub fn leave(event_loop: &dyn ActiveEventLoop) {
    let left = with_java(event_loop.android_app(), |env, activity| {
        let whatever_is_on_top = [JValue::Bool(true)];
        let name = jni_str!(jni = jni, "moveTaskToBack");
        env.call_method(activity, name, jni_sig!(jni = jni, "(Z)Z"), &whatever_is_on_top).map(drop)
    });
    if let Err(error) = left {
        log::error!("Couldn't leave the app: {error}");
    }
}

/// How much of each edge the system's bars and the camera's cutout cover, in pixels. winit doesn't say.
pub fn covered(event_loop: &dyn ActiveEventLoop) -> PhysicalInsets<u32> {
    let covered = with_java(event_loop.android_app(), |env, activity| {
        let view = view(env, activity)?;
        let name = jni_str!(jni = jni, "getRootWindowInsets");
        let insets = env.call_method(view, name, jni_sig!(jni = jni, "()Landroid/view/WindowInsets;"), &[])?.l()?;
        if insets.is_null() {
            return Ok(PhysicalInsets::default());
        }
        let mut edges = [0; 4];
        let mut take = |env: &mut Env, from: &JObject, names: [&JNIStr; 4]| -> Jni<()> {
            for (edge, name) in edges.iter_mut().zip(names) {
                *edge = env.call_method(from, name, jni_sig!(jni = jni, "()I"), &[])?.i()?.max(*edge);
            }
            Ok(())
        };
        // Newer Android has another way to ask, but this one works on every version.
        take(
            env,
            &insets,
            [
                jni_str!(jni = jni, "getStableInsetTop"),
                jni_str!(jni = jni, "getStableInsetRight"),
                jni_str!(jni = jni, "getStableInsetBottom"),
                jni_str!(jni = jni, "getStableInsetLeft"),
            ],
        )?;
        if AndroidApp::sdk_version() >= 28 {
            let name = jni_str!(jni = jni, "getDisplayCutout");
            let cutout = env.call_method(&insets, name, jni_sig!(jni = jni, "()Landroid/view/DisplayCutout;"), &[]);
            let cutout = cutout?.l()?;
            if !cutout.is_null() {
                take(
                    env,
                    &cutout,
                    [
                        jni_str!(jni = jni, "getSafeInsetTop"),
                        jni_str!(jni = jni, "getSafeInsetRight"),
                        jni_str!(jni = jni, "getSafeInsetBottom"),
                        jni_str!(jni = jni, "getSafeInsetLeft"),
                    ],
                )?;
            }
        }
        let [top, right, bottom, left] = edges.map(|edge| edge.max(0) as u32);
        Ok(PhysicalInsets::new(top, left, bottom, right))
    });
    covered.unwrap_or_else(|error| {
        log::warn!("Android didn't say what its bars cover: {error}");
        PhysicalInsets::default()
    })
}
