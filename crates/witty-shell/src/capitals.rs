//! Whether an iPhone's or iPad's keyboard starts a sentence with a capital. winit has no way to say, so its view is given
//! the method the system asks (`autocapitalizationType`, of `UITextInputTraits`), which it leaves at the usual.

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

static PLAIN: AtomicBool = AtomicBool::new(false);

/// `UITextAutocapitalizationType`: none is 0, sentences are 2.
extern "C-unwind" fn capitals(_: &AnyObject, _: Sel) -> isize {
    if PLAIN.load(Ordering::Relaxed) { 0 } else { 2 }
}

/// Called before the keyboard comes, with whether the field takes words just as they are typed.
pub fn set(window: &dyn winit::window::Window, plain: bool) {
    PLAIN.store(plain, Ordering::Relaxed);
    let Ok(handle) = window.window_handle() else { return };
    let RawWindowHandle::UiKit(handle) = handle.as_raw() else { return };
    // SAFETY: winit gives the window's own view, which lives as long as the window.
    let view: &AnyObject = unsafe { handle.ui_view.cast().as_ref() };
    let class: *const AnyClass = view.class();
    // SAFETY: the method has the shape the protocol declares, a whole number with no arguments. Adding one that is
    // there already does nothing.
    unsafe {
        let method: Imp = std::mem::transmute(capitals as extern "C-unwind" fn(&AnyObject, Sel) -> isize);
        let _: Bool = class_addMethod(class.cast_mut(), sel!(autocapitalizationType), method, c"q@:".as_ptr());
        // A keyboard that is up already asks again.
        let _: () = msg_send![view, reloadInputViews];
    }
}
