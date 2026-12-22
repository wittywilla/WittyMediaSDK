//! macOS gives an app the links and files it is opened with through its delegate. winit leaves that to us.

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};
use objc2_foundation::{NSArray, NSURL};

define_class!(
    // SAFETY: NSObject may be subclassed, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WittyAppDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(application:openURLs:))]
        fn open(&self, _: &NSApplication, links: &NSArray<NSURL>) {
            // A file may come as a number of its own, which only the system reads.
            let links = links.iter().filter_map(|link| link.filePathURL().unwrap_or(link).absoluteString());
            crate::opened(links.map(|link| link.to_string()).collect());
        }

        // The Dock's icon was clicked with the window hidden in the menu bar.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &NSApplication, visible: bool) -> bool {
            if !visible {
                crate::opened(vec![String::new()]);
            }
            true
        }
    }
);

/// Listens for links. Called once the event loop is made, and before it runs.
pub(crate) fn listen() {
    let Some(main) = MainThreadMarker::new() else { return };
    // SAFETY: NSObject's own init, on what was just made.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(Delegate::alloc(main).set_ivars(())), init] };
    NSApplication::sharedApplication(main).setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The app doesn't keep it, and it lives as long as the app.
    std::mem::forget(delegate);
}
