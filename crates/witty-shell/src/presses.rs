//! Remotes and keyboards on iPhone, iPad and Apple TV. winit doesn't report them, so tap recognisers for each button
//! are put on its view.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSNumber, NSObject};
use objc2_ui_kit::{
    UIGestureRecognizerState, UILongPressGestureRecognizer, UIPressType, UITapGestureRecognizer, UIView,
};
use raw_window_handle::RawWindowHandle;
use winit::keyboard::NamedKey;

use crate::Waker;

const BUTTONS: [(UIPressType, NamedKey); 7] = [
    (UIPressType::UpArrow, NamedKey::ArrowUp),
    (UIPressType::DownArrow, NamedKey::ArrowDown),
    (UIPressType::LeftArrow, NamedKey::ArrowLeft),
    (UIPressType::RightArrow, NamedKey::ArrowRight),
    (UIPressType::Select, NamedKey::Select),
    (UIPressType::Menu, NamedKey::GoBack),
    (UIPressType::PlayPause, NamedKey::MediaPlayPause),
];

/// How long the Menu button is held for before that means Customise, not Back.
const HOLD: Duration = Duration::from_millis(700);
/// A Menu button that was held is let go of as a tap too, which mustn't also go back.
const LET_GO: Duration = Duration::from_millis(1500);

thread_local! {
    /// When the Menu button was last held.
    static HELD: Cell<Option<Instant>> = const { Cell::new(None) };
    static PRESSED: RefCell<Vec<NamedKey>> = const { RefCell::new(Vec::new()) };
    /// Recognisers don't keep their target alive.
    static TARGETS: RefCell<Vec<Retained<Target>>> = const { RefCell::new(Vec::new()) };
    static BACK: RefCell<Option<Retained<UITapGestureRecognizer>>> = const { RefCell::new(None) };
}

struct Button {
    key: NamedKey,
    waker: Waker,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Button]
    struct Target;

    impl Target {
        #[unsafe(method(pressed))]
        fn pressed(&self) {
            if self.ivars().key == NamedKey::GoBack && HELD.get().is_some_and(|at| at.elapsed() < LET_GO) {
                return;
            }
            PRESSED.with_borrow_mut(|pressed| pressed.push(self.ivars().key));
            self.ivars().waker.wake();
        }

        #[unsafe(method(held:))]
        fn held(&self, sender: &UILongPressGestureRecognizer) {
            // It's told of every change, and the last is when the button is let go.
            HELD.set(Some(Instant::now()));
            if sender.state() == UIGestureRecognizerState::Began {
                PRESSED.with_borrow_mut(|pressed| pressed.push(NamedKey::ContextMenu));
                self.ivars().waker.wake();
            }
        }
    }
);

pub fn take() -> Vec<NamedKey> {
    PRESSED.take()
}

/// Whether the app takes the Menu button. When it doesn't, the system leaves the app, which Apple requires.
pub fn take_back(takes: bool) {
    BACK.with_borrow(|back| {
        if let Some(back) = back.as_ref().filter(|back| back.isEnabled() != takes) {
            back.setEnabled(takes);
        }
    });
}

pub fn listen(window: RawWindowHandle, waker: Waker) {
    let (RawWindowHandle::UiKit(handle), Some(main)) = (window, MainThreadMarker::new()) else { return };
    // SAFETY: winit's view, which is alive while its window is, on the main thread.
    let view: &UIView = unsafe { handle.ui_view.cast().as_ref() };
    for (button, key) in BUTTONS {
        let target = Target::alloc(main).set_ivars(Button { key, waker: waker.clone() });
        // SAFETY: plain initialisers, and the selector is the method above.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let object: &AnyObject = &target;
        let recogniser = unsafe {
            UITapGestureRecognizer::initWithTarget_action(
                UITapGestureRecognizer::alloc(main),
                Some(object),
                Some(sel!(pressed)),
            )
        };
        recogniser.setAllowedPressTypes(&NSArray::from_retained_slice(&[NSNumber::new_isize(button.0)]));
        // Only presses: touches are winit's.
        recogniser.setAllowedTouchTypes(&NSArray::new());
        view.addGestureRecognizer(&recogniser);
        if key == NamedKey::GoBack {
            BACK.set(Some(recogniser));
        }
        TARGETS.with_borrow_mut(|targets| targets.push(target));
    }
    // Menu held down arranges the page, and a tap of it still goes back.
    let target = Target::alloc(main).set_ivars(Button { key: NamedKey::ContextMenu, waker });
    // SAFETY: plain initialisers, and the selector is the method above.
    let target: Retained<Target> = unsafe { msg_send![super(target), init] };
    let object: &AnyObject = &target;
    let recogniser = unsafe {
        UILongPressGestureRecognizer::initWithTarget_action(
            UILongPressGestureRecognizer::alloc(main),
            Some(object),
            Some(sel!(held:)),
        )
    };
    recogniser.setMinimumPressDuration(HOLD.as_secs_f64());
    recogniser.setAllowedPressTypes(&NSArray::from_retained_slice(&[NSNumber::new_isize(UIPressType::Menu.0)]));
    recogniser.setAllowedTouchTypes(&NSArray::new());
    view.addGestureRecognizer(&recogniser);
    TARGETS.with_borrow_mut(|targets| targets.push(target));
}
