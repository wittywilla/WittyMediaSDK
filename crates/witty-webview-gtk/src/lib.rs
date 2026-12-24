//! The web view on Linux and FreeBSD, as a library of its own.
//!
//! WebKitGTK brings about 140 libraries and 30 MB with it, and not every computer has it. The app doesn't link it: it
//! opens this library beside itself when the first view is shown ([`witty_webview::Library`]), so a person who opens
//! none pays nothing, and the app starts where there is no WebKitGTK.
//!
//! Both sides are Rust, whose types have no fixed layout, so they must come from one build: `cargo build -p witty-client
//! -p witty-webview-gtk`. The app asks for [`witty_webview_build`] first and refuses a library from another.

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use std::ffi::{c_char, c_void};

use witty_webview::Host;
use witty_webview::library::{BUILD, Given, build};
use witty_webview_system::WebHost;

/// Which build this is, for the app to compare with its own.
#[unsafe(no_mangle)]
pub extern "C" fn witty_webview_build() -> *const c_char {
    build().as_ptr()
}

/// Makes the host: a `Box<Box<dyn Host>>` the app owns. `given` is a [`Given`], which stays the app's.
///
/// # Safety
///
/// `given` points at a [`Given`] of the same build, for as long as the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn witty_webview_host(given: *const c_void) -> *mut c_void {
    // SAFETY: the caller's promise.
    let given = unsafe { &*given.cast::<Given>() };
    // This library has a `log` of its own, which says nothing until it is given the app's.
    if log::set_logger(given.logger).is_ok() {
        log::set_max_level(given.level);
    }
    log::debug!("The web view is {BUILD}");
    let host: Box<dyn Host> = Box::new(WebHost::new(given.name.clone(), given.wake.clone()));
    Box::into_raw(Box::new(host)).cast()
}
