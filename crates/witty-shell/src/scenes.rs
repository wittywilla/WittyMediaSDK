//! iOS and tvOS 27 only open apps that take their window from a "scene". winit doesn't yet, so this puts its window in
//! the scene the system makes. Info.plist names [`Delegate`], which is how the system finds it.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{ClassType, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::NSSet;
use objc2_ui_kit::{
    UICoordinateSpace, UIOpenURLContext, UIResponder, UIScene, UISceneConnectionOptions, UISceneDelegate, UISceneSession, UIView, UIWindow,
    UIWindowScene, UIWindowSceneDelegate,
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
            // Nil, against what its binding says, when the app was opened with no link: asking for it as such aborts.
            // SAFETY: the method takes nothing and returns this set or nil.
            let links: Option<Retained<NSSet<UIOpenURLContext>>> = unsafe { msg_send![options, URLContexts] };
            if let Some(links) = links {
                opened(&links);
            }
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

    // Stage Manager, Split View, turning the device and unfolding it change the scene's size, and the window follows.
    unsafe impl UIWindowSceneDelegate for Delegate {
        #[unsafe(method(windowScene:didUpdateCoordinateSpace:interfaceOrientation:traitCollection:))]
        fn resized(&self, _: &UIWindowScene, _: &AnyObject, _: isize, _: &AnyObject) {
            join_size();
        }

        /// What iOS 26 says instead.
        #[unsafe(method(windowScene:didUpdateEffectiveGeometry:))]
        fn moved(&self, _: &UIWindowScene, _: &AnyObject) {
            join_size();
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
            fill(window, scene);
            window.makeKeyAndVisible();
        });
    });
}

fn fill(window: &UIWindow, scene: &UIWindowScene) {
    #[expect(deprecated, reason = "the replacement needs iOS 26")]
    let bounds = scene.coordinateSpace().bounds();
    if window.frame() != bounds {
        window.setFrame(bounds);
    }
}

fn join_size() {
    WINDOW.with_borrow(|window| {
        SCENE.with_borrow(|scene| {
            if let (Some(window), Some(scene)) = (window, scene) {
                fill(window, scene);
            }
        });
    });
}
