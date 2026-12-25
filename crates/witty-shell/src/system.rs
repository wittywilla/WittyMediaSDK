//! What a window's app may ask of the system around it: open an address in the browser, put words on the clipboard, hand
//! them to the share sheet, show a folder in the file manager. Each is there on the systems that have it, and `can_*` says
//! which, so a screen offers only buttons that work.
//!
//! Desktop uses `arboard` and `open`, Android its own services through JNI, iPhone and iPad their pasteboard and share sheet.
//! Apple TV has none of them.

use std::path::Path;

/// Whether there is a browser to open an address in.
pub const fn can_open() -> bool {
    !cfg!(any(target_os = "tvos", vega))
}

/// Whether words can be put on the clipboard.
pub const fn can_copy() -> bool {
    !cfg!(any(target_os = "tvos", vega))
}

/// Whether the system has a keyboard of its own to put on the screen, which may take spoken words too.
pub const fn has_keyboard() -> bool {
    cfg!(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos"))
}

/// Whether the system has a share sheet to hand words to.
pub const fn can_share() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
}

/// Starts a screen of another app that is installed, with words for it. Only Android lets one app do that.
pub fn open_app(package: &str, activity: &str, extras: &[(&str, &str)]) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return platform::open_app(package, activity, extras);
    #[cfg(not(target_os = "android"))]
    {
        let _ = (package, activity, extras);
        Err("This system has no way to start another app like that.".into())
    }
}

/// Whether a folder can be shown in the file manager. A phone's app folder is the app's own, which nothing else opens.
pub const fn can_show_folder() -> bool {
    !cfg!(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos", vega))
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos", vega)))]
mod platform {
    use std::path::Path;
    use std::sync::Mutex;

    /// Kept for as long as the app runs: on X11 the words are served by the program that copied them.
    static BOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

    pub fn paste() -> Result<String, String> {
        let mut board = BOARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if board.is_none() {
            *board = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
        }
        let Some(board) = board.as_mut() else { return Err("no clipboard".into()) };
        board.get_text().map_err(|error| error.to_string())
    }

    pub fn copy(words: &str) -> Result<(), String> {
        let mut board = BOARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if board.is_none() {
            *board = Some(arboard::Clipboard::new().map_err(|error| error.to_string())?);
        }
        let Some(board) = board.as_mut() else { return Err("no clipboard".into()) };
        board.set_text(words).map_err(|error| error.to_string())
    }

    pub fn pasted() -> Option<String> {
        let mut board = BOARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if board.is_none() {
            *board = arboard::Clipboard::new().ok();
        }
        board.as_mut()?.get_text().ok()
    }

    pub fn open_link(url: &str) -> Result<(), String> {
        open::that_detached(url).map_err(|error| error.to_string())
    }

    pub fn share(_: &str, _: &str) -> Result<(), String> {
        Err("This system has no share sheet.".into())
    }

    pub fn show_folder(folder: &Path) -> Result<(), String> {
        open::that_detached(folder).map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "android")]
mod platform {
    use std::path::Path;
    use std::sync::{Mutex, PoisonError};

    use accesskit_android::jni::{self, Env, errors::Result as Jni, jni_sig, jni_str, objects::JObject};
    use winit::platform::android::activity::AndroidApp;

    /// The running activity's app. A new one replaces it when Android makes the activity again in the same process.
    static APP: Mutex<Option<AndroidApp>> = Mutex::new(None);

    pub fn started(app: AndroidApp) {
        *APP.lock().unwrap_or_else(PoisonError::into_inner) = Some(app);
    }

    pub fn with_activity(work: impl FnOnce(&mut Env, &JObject) -> Jni<()>) -> Result<(), String> {
        let app = APP.lock().unwrap_or_else(PoisonError::into_inner).clone().ok_or("The app has no window yet.")?;
        crate::activity::with_java(&app, work).map_err(|error| error.to_string())
    }

    pub fn open_link(url: &str) -> Result<(), String> {
        with_activity(|env, activity| {
            let url = env.new_string(url)?;
            let class = env.find_class(jni_str!(jni = jni, "android/net/Uri"))?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Landroid/net/Uri;");
            let uri = env.call_static_method(class, jni_str!(jni = jni, "parse"), sig, &[(&url).into()])?.l()?;
            let action = env.new_string("android.intent.action.VIEW")?;
            let class = env.find_class(jni_str!(jni = jni, "android/content/Intent"))?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;Landroid/net/Uri;)V");
            let intent = env.new_object(class, sig, &[(&action).into(), (&uri).into()])?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/Intent;)V");
            env.call_method(activity, jni_str!(jni = jni, "startActivity"), sig, &[(&intent).into()]).map(drop)
        })
    }

    pub fn open_app(package: &str, activity_class: &str, extras: &[(&str, &str)]) -> Result<(), String> {
        with_activity(|env, activity| {
            let class = env.find_class(jni_str!(jni = jni, "android/content/Intent"))?;
            let intent = env.new_object(class, jni_sig!(jni = jni, "()V"), &[])?;
            let (package, name) = (env.new_string(package)?, env.new_string(activity_class)?);
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;");
            env.call_method(&intent, jni_str!(jni = jni, "setClassName"), sig, &[(&package).into(), (&name).into()])?;
            for (key, value) in extras {
                let (key, value) = (env.new_string(key)?, env.new_string(value)?);
                let sig = jni_sig!(jni = jni, "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;");
                env.call_method(&intent, jni_str!(jni = jni, "putExtra"), sig, &[(&key).into(), (&value).into()])?;
            }
            // A task of its own: opening this app from the home screen again doesn't close the other one.
            const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;
            let sig = jni_sig!(jni = jni, "(I)Landroid/content/Intent;");
            env.call_method(&intent, jni_str!(jni = jni, "addFlags"), sig, &[FLAG_ACTIVITY_NEW_TASK.into()])?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/Intent;)V");
            env.call_method(activity, jni_str!(jni = jni, "startActivity"), sig, &[(&intent).into()]).map(drop)
        })
    }

    pub fn copy(words: &str) -> Result<(), String> {
        with_activity(|env, activity| {
            let service = env.new_string("clipboard")?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Object;");
            let manager =
                env.call_method(activity, jni_str!(jni = jni, "getSystemService"), sig, &[(&service).into()])?.l()?;
            let (label, words) = (env.new_string("WittyMediaClient")?, env.new_string(words)?);
            let class = env.find_class(jni_str!(jni = jni, "android/content/ClipData"))?;
            let sig =
                jni_sig!(jni = jni, "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;");
            let name = jni_str!(jni = jni, "newPlainText");
            let clip = env.call_static_method(class, name, sig, &[(&label).into(), (&words).into()])?.l()?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/ClipData;)V");
            env.call_method(&manager, jni_str!(jni = jni, "setPrimaryClip"), sig, &[(&clip).into()]).map(drop)
        })
    }

    pub fn pasted() -> Option<String> {
        let mut words = None;
        let read = with_activity(|env, activity| {
            let service = env.new_string("clipboard")?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Object;");
            let manager =
                env.call_method(activity, jni_str!(jni = jni, "getSystemService"), sig, &[(&service).into()])?.l()?;
            let sig = jni_sig!(jni = jni, "()Landroid/content/ClipData;");
            let clip = env.call_method(&manager, jni_str!(jni = jni, "getPrimaryClip"), sig, &[])?.l()?;
            if clip.is_null() {
                return Ok(());
            }
            let sig = jni_sig!(jni = jni, "(I)Landroid/content/ClipData$Item;");
            let item = env.call_method(&clip, jni_str!(jni = jni, "getItemAt"), sig, &[0_i32.into()])?.l()?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/Context;)Ljava/lang/CharSequence;");
            let text = env.call_method(&item, jni_str!(jni = jni, "coerceToText"), sig, &[activity.into()])?.l()?;
            let sig = jni_sig!(jni = jni, "()Ljava/lang/String;");
            let text = env.call_method(&text, jni_str!(jni = jni, "toString"), sig, &[])?.l()?;
            words = Some(env.cast_local::<jni::objects::JString>(text)?.try_to_string(env)?);
            Ok(())
        });
        read.map_err(|error| log::warn!("The clipboard couldn't be read: {error}")).ok()?;
        words
    }

    pub fn share(title: &str, words: &str) -> Result<(), String> {
        with_activity(|env, activity| {
            let action = env.new_string("android.intent.action.SEND")?;
            let class = env.find_class(jni_str!(jni = jni, "android/content/Intent"))?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)V");
            let intent = env.new_object(class, sig, &[(&action).into()])?;
            let kind = env.new_string("text/plain")?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Landroid/content/Intent;");
            env.call_method(&intent, jni_str!(jni = jni, "setType"), sig, &[(&kind).into()])?;
            for (name, value) in [("android.intent.extra.TEXT", words), ("android.intent.extra.SUBJECT", title)] {
                let (name, value) = (env.new_string(name)?, env.new_string(value)?);
                let sig = jni_sig!(jni = jni, "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;");
                env.call_method(&intent, jni_str!(jni = jni, "putExtra"), sig, &[(&name).into(), (&value).into()])?;
            }
            let heading = env.new_string(title)?;
            let class = env.find_class(jni_str!(jni = jni, "android/content/Intent"))?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;");
            let name = jni_str!(jni = jni, "createChooser");
            let chooser = env.call_static_method(class, name, sig, &[(&intent).into(), (&heading).into()])?.l()?;
            let sig = jni_sig!(jni = jni, "(Landroid/content/Intent;)V");
            env.call_method(activity, jni_str!(jni = jni, "startActivity"), sig, &[(&chooser).into()]).map(drop)
        })
    }

    pub fn show_folder(_: &Path) -> Result<(), String> {
        Err("The app's folder is its own: nothing else can open it.".into())
    }
}

#[cfg(target_os = "android")]
pub(crate) use platform::{started, with_activity};

#[cfg(any(target_os = "ios", target_os = "visionos"))]
mod platform {
    use std::path::Path;

    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
    use objc2_ui_kit::{UIActivityViewController, UIApplication, UIPasteboard};

    pub fn copy(words: &str) -> Result<(), String> {
        let board = UIPasteboard::generalPasteboard();
        // SAFETY: any string may go on the clipboard.
        unsafe { board.setString(Some(&NSString::from_str(words))) };
        Ok(())
    }

    pub fn pasted() -> Option<String> {
        // SAFETY: the system's own board, which gives a string or nothing.
        unsafe { UIPasteboard::generalPasteboard().string() }.map(|words| words.to_string())
    }

    pub fn open_link(url: &str) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("A link is opened from the main thread.")?;
        let url = NSURL::URLWithString(&NSString::from_str(url)).ok_or("That isn't an address.")?;
        let app = UIApplication::sharedApplication(mtm);
        // SAFETY: no options, so none of the wrong kind, and nothing is to be told when it is done.
        unsafe { app.openURL_options_completionHandler(&url, &NSDictionary::new(), None) };
        Ok(())
    }

    #[allow(deprecated, reason = "the key window is the one the share sheet comes up over")]
    pub fn share(_: &str, words: &str) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("The share sheet is used from the main thread.")?;
        let string = NSString::from_str(words);
        let items: Retained<NSArray<NSString>> = NSArray::from_slice(&[&*string]);
        // SAFETY: an array of strings is an array of objects.
        let items: Retained<NSArray<AnyObject>> = unsafe { Retained::cast_unchecked(items) };
        // SAFETY: the items are strings, which the sheet takes, and there are no activities of the app's own.
        let sheet =
            unsafe { UIActivityViewController::initWithActivityItems_applicationActivities(mtm.alloc(), &items, None) };
        let window = UIApplication::sharedApplication(mtm).keyWindow().ok_or("There is no window to share from.")?;
        let root = window.rootViewController().ok_or("There is no screen to share from.")?;
        // On an iPad the sheet is a popover, which needs somewhere to come from.
        if let Some(popover) = sheet.popoverPresentationController()
            && let Some(view) = root.view()
        {
            popover.setSourceView(Some(&view));
            popover.setSourceRect(view.bounds());
        }
        root.presentViewController_animated_completion(&sheet, true, None);
        Ok(())
    }

    #[allow(deprecated, reason = "the key window is the one the share sheet comes up over")]
    pub fn share_file(file: &Path) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("The share sheet is used from the main thread.")?;
        let path = file.to_str().ok_or("That file's place can't be told.")?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let items: Retained<NSArray<NSURL>> = NSArray::from_slice(&[&*url]);
        // SAFETY: an array of addresses is an array of objects.
        let items: Retained<NSArray<AnyObject>> = unsafe { Retained::cast_unchecked(items) };
        // SAFETY: the items are file addresses, which the sheet takes, and there are no activities of the app's own.
        let sheet =
            unsafe { UIActivityViewController::initWithActivityItems_applicationActivities(mtm.alloc(), &items, None) };
        let window = UIApplication::sharedApplication(mtm).keyWindow().ok_or("There is no window to share from.")?;
        let root = window.rootViewController().ok_or("There is no screen to share from.")?;
        if let Some(popover) = sheet.popoverPresentationController()
            && let Some(view) = root.view()
        {
            popover.setSourceView(Some(&view));
            popover.setSourceRect(view.bounds());
        }
        root.presentViewController_animated_completion(&sheet, true, None);
        Ok(())
    }

    pub fn show_folder(_: &Path) -> Result<(), String> {
        Err("The app's folder is its own: nothing else can open it.".into())
    }
}

#[cfg(any(target_os = "tvos", vega))]
mod platform {
    use std::path::Path;

    pub fn open_link(_: &str) -> Result<(), String> {
        Err("A television has no browser.".into())
    }

    pub fn copy(_: &str) -> Result<(), String> {
        Err("A television has no clipboard.".into())
    }

    pub fn pasted() -> Option<String> {
        None
    }

    pub fn share(_: &str, _: &str) -> Result<(), String> {
        Err("A television has no share sheet.".into())
    }

    pub fn show_folder(_: &Path) -> Result<(), String> {
        Err("The app's folder is its own: nothing else can open it.".into())
    }
}

/// Opens a web address in the system's browser, a mail address in its mail app, or the key of a two-step sign-in
/// (`otpauth:`) in an authenticator app. Nothing else: never something that starts a program.
pub fn open_link(url: &str) -> Result<(), String> {
    if !opens(url) {
        return Err("Only a web address, a mail address or an authenticator's key is opened.".into());
    }
    platform::open_link(url)
}

fn opens(url: &str) -> bool {
    ["https://", "http://", "mailto:", "otpauth://"].iter().any(|scheme| url.starts_with(scheme))
}

/// What is on the clipboard, on a computer. A phone's keyboard pastes by itself.
pub fn paste() -> Result<String, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos", vega)))]
    return platform::paste();
    #[cfg(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos", vega))]
    Err("The system's keyboard pastes here.".into())
}

/// Puts words on the clipboard.
pub fn copy(words: &str) -> Result<(), String> {
    platform::copy(words)
}

/// The words on the clipboard, when somebody asked to paste them. Never read by itself: some systems tell the person.
pub fn pasted() -> Option<String> {
    platform::pasted().filter(|words| !words.trim().is_empty())
}

/// Hands words to the system's share sheet.
pub fn share(title: &str, words: &str) -> Result<(), String> {
    platform::share(title, words)
}

/// Shows a folder in the file manager.
pub fn show_folder(folder: &Path) -> Result<(), String> {
    platform::show_folder(folder)
}

/// Hands a file of the app's to the system's share sheet.
#[cfg(any(target_os = "ios", target_os = "visionos"))]
pub fn share_file(file: &Path) -> Result<(), String> {
    platform::share_file(file)
}

/// The phone itself shakes, as a game's controller would: for a player who has none. Only an iPhone does.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub(crate) fn haptic_bump(strength: f32) {
    #[cfg(target_os = "ios")]
    {
        use objc2::MainThreadOnly;
        use objc2_ui_kit::{UIImpactFeedbackGenerator, UIImpactFeedbackStyle};
        let Some(main) = objc2::MainThreadMarker::new() else { return };
        if strength <= 0.0 {
            return;
        }
        let style = if strength > 0.5 { UIImpactFeedbackStyle::Heavy } else { UIImpactFeedbackStyle::Medium };
        #[expect(deprecated, reason = "the replacement needs iOS 17.5")]
        UIImpactFeedbackGenerator::initWithStyle(UIImpactFeedbackGenerator::alloc(main), style).impactOccurred();
    }
    #[cfg(not(target_os = "ios"))]
    let _ = strength;
}

/// A short, light tap under the finger. Does nothing where there is nothing to tap with, which is all but an iPhone.
pub(crate) fn haptic_tap() {
    #[cfg(target_os = "ios")]
    {
        use objc2::MainThreadOnly;
        use objc2_ui_kit::{UIImpactFeedbackGenerator, UIImpactFeedbackStyle};
        thread_local! {
            static TAP: std::cell::OnceCell<objc2::rc::Retained<UIImpactFeedbackGenerator>> =
                const { std::cell::OnceCell::new() };
        }
        let Some(main) = objc2::MainThreadMarker::new() else { return };
        TAP.with(|tap| {
            #[expect(deprecated, reason = "the replacement needs iOS 17.5")]
            let tap = tap.get_or_init(|| {
                UIImpactFeedbackGenerator::initWithStyle(
                    UIImpactFeedbackGenerator::alloc(main),
                    UIImpactFeedbackStyle::Light,
                )
            });
            tap.impactOccurred();
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_addresses_are_opened() {
        for good in ["https://example.org", "http://nas:8080/x", "mailto:me@example.org", "otpauth://totp/A?secret=B"] {
            assert!(super::opens(good), "{good}");
        }
        for bad in ["", "file:///etc/passwd", "intent:#Intent;end", "javascript:1", "/usr/bin/true", "otpauth:x"] {
            assert!(!super::opens(bad), "{bad}");
        }
    }
}
