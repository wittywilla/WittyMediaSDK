//! iOS and tvOS 27 only open apps that take their window from a "scene". winit doesn't yet, so this puts its window in
//! the scene the system makes. Info.plist names [`Delegate`], which is how the system finds it.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, MainThreadOnly, Message, define_class};
use objc2_foundation::NSSet;
use objc2_ui_kit::{
    UICoordinateSpace, UIOpenURLContext, UIResponder, UIScene, UISceneConnectionOptions, UISceneDelegate, UISceneSession, UIView,
    UIWindow, UIWindowScene,
};
use raw_window_handle::RawWindowHandle;

thread_local! {
    // Either can be there first.
    static SCENE: RefCell<Option<Retained<UIWindowScene>>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: UIResponder may be subclassed, and this has no Drop.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WittySceneDelegate"]
    pub struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UISceneDelegate for Delegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn connect(&self, scene: &UIScene, _: &UISceneSession, options: &UISceneConnectionOptions) {
            let scene = scene.downcast_ref::<UIWindowScene>().map(|scene| scene.retain());
            SCENE.set(scene);
            join();
            opened(&options.URLContexts());
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn open(&self, _: &UIScene, links: &NSSet<UIOpenURLContext>) {
            opened(links);
        }

        #[unsafe(method(sceneDidDisconnect:))]
        fn disconnect(&self, _: &UIScene) {
            SCENE.set(None);
        }
    }
);

/// Gives the app the links and files it was opened with.
fn opened(links: &NSSet<UIOpenURLContext>) {
    let links = links.iter().filter_map(|link| {
        let link = link.URL();
        if link.isFileURL() {
            // A file of another app's can be read from here on, for as long as this app runs. One that was copied to
            // this app needs no leave, and gets none.
            // SAFETY: a plain call on an address the system gave.
            let _ = unsafe { link.startAccessingSecurityScopedResource() };
        }
        link.absoluteString().map(|link| link.to_string())
    });
    let links: Vec<_> = links.collect();
    if !links.is_empty() {
        crate::opened(links);
    }
}

/// Has to be called before the app starts: the system looks the class up by its name.
pub fn register() {
    let _ = Delegate::class();
}

pub fn attach(window: RawWindowHandle) {
    let RawWindowHandle::UiKit(handle) = window else { return };
    // SAFETY: winit's view, which is alive while its window is, on the main thread.
    let view: &UIView = unsafe { handle.ui_view.cast().as_ref() };
    WINDOW.set(view.window());
    join();
}

fn join() {
    WINDOW.with_borrow(|window| {
        SCENE.with_borrow(|scene| {
            let (Some(window), Some(scene)) = (window, scene) else { return };
            window.setWindowScene(Some(scene));
            #[expect(deprecated, reason = "the replacement needs iOS 26")]
            window.setFrame(scene.coordinateSpace().bounds());
            window.makeKeyAndVisible();
        });
    });
}
