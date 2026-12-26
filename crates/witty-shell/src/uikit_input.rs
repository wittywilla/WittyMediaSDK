//! What UIKit hears that winit doesn't pass on: a hardware keyboard's keys going down and up, the system's text field and
//! keyboard, a Siri Remote's swipes, a trackpad's or mouse's hover, scrolling and right click, and game controllers in
//! menus. All of it goes into one queue that the window reads when it is woken.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSNumber, NSObject, NSPoint, NSRect, NSSet, NSSize, NSString};
use objc2_foundation::{NSNotification, NSNotificationCenter};
use objc2_ui_kit::{
    UIColor, UIControlEvents, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState,
    UIKeyModifierFlags, UIKeyboardType, UIPanGestureRecognizer, UIPress, UIPressesEvent, UIResponder, UIReturnKeyType,
    UITextAutocapitalizationType, UITextAutocorrectionType, UITextContentType, UITextContentTypeEmailAddress,
    UITextContentTypeNewPassword, UITextContentTypeOneTimeCode, UITextContentTypePassword, UITextContentTypeURL,
    UITextContentTypeUsername, UITextField, UITextFieldDelegate, UITextInput, UITextInputTraits,
    UITextSpellCheckingType, UIView,
};
use raw_window_handle::RawWindowHandle;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use witty_scene::NodeId;

use crate::{FieldHint, Waker};

/// One thing heard.
pub(crate) enum Heard {
    /// A key of a hardware keyboard.
    Key {
        code: &'static str,
        key: Key,
        text: Option<String>,
        modifiers: ModifiersState,
        down: bool,
    },
    /// A finger on a Siri Remote's surface.
    #[cfg(target_os = "tvos")]
    Swipe(Swipe),
    /// Where a trackpad's or mouse's pointer is over the window, in points, or that it left.
    #[cfg(not(target_os = "tvos"))]
    Hover(Option<(f64, f64)>),
    /// A wheel or two fingers on a trackpad, in points, at this place.
    #[cfg(not(target_os = "tvos"))]
    Scroll {
        at: (f64, f64),
        by: (f64, f64),
    },
    /// The other button of a mouse or trackpad.
    #[cfg(not(target_os = "tvos"))]
    Context((f64, f64)),
    /// What the system's field was changed by: so many characters gone from its end, and these added.
    Edit {
        field: NodeId,
        erase: usize,
        add: String,
    },
    Return(NodeId),
    /// The person put the system's keyboard away.
    Dismissed,
    /// How much of the window the keyboard covers from below, in points.
    #[cfg(target_os = "ios")]
    Keyboard(f32),
    /// A controller's button or direction, in a menu.
    Pad {
        button: PadButton,
        down: bool,
        kind: crate::Pad,
        right_confirms: bool,
    },
}

#[cfg(target_os = "tvos")]
pub(crate) enum Swipe {
    Began,
    /// How far since it began, in points.
    Moved(f64, f64),
    /// How fast it left, in points a second.
    Ended(f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadButton {
    Up,
    Down,
    Left,
    Right,
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Menu,
}

thread_local! {
    static QUEUE: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
    static WAKER: RefCell<Option<Waker>> = const { RefCell::new(None) };
    /// The window's view, the view that takes keys while nothing is typed in, and the field that is typed in.
    static HOST: RefCell<Option<Retained<UIView>>> = const { RefCell::new(None) };
    static KEYS: RefCell<Option<Retained<Keys>>> = const { RefCell::new(None) };
    static FIELD: RefCell<Option<Retained<Field>>> = const { RefCell::new(None) };
    static LISTENER: RefCell<Option<Retained<Listener>>> = const { RefCell::new(None) };
    /// The scene's field the system's field stands for, and what the app has been told it holds.
    static TARGET: Cell<Option<NodeId>> = const { Cell::new(None) };
    static SAID: RefCell<Vec<char>> = const { RefCell::new(Vec::new()) };
    /// The field is being put away by the window, not by the person.
    static CLOSING: Cell<bool> = const { Cell::new(false) };
    static DISMISSED: Cell<bool> = const { Cell::new(false) };
}

fn hear(heard: Heard) {
    QUEUE.with_borrow_mut(|queue| queue.push(heard));
    WAKER.with_borrow(|waker| {
        if let Some(waker) = waker {
            waker.wake();
        }
    });
}

pub(crate) fn take() -> Vec<Heard> {
    let heard = QUEUE.take();
    if heard.iter().any(|heard| matches!(heard, Heard::Dismissed)) {
        DISMISSED.set(false);
    }
    heard
}

/// The key of a hardware keyboard by its USB usage: the web's name for where it is, and what it is when it types
/// nothing.
fn usage(code: isize) -> (&'static str, Option<NamedKey>) {
    const LETTERS: [&str; 26] = [
        "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN",
        "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
    ];
    const DIGITS: [&str; 10] =
        ["Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0"];
    const NUMPAD: [&str; 10] =
        ["Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "Numpad8", "Numpad9", "Numpad0"];
    const FS: [(&str, NamedKey); 12] = [
        ("F1", NamedKey::F1),
        ("F2", NamedKey::F2),
        ("F3", NamedKey::F3),
        ("F4", NamedKey::F4),
        ("F5", NamedKey::F5),
        ("F6", NamedKey::F6),
        ("F7", NamedKey::F7),
        ("F8", NamedKey::F8),
        ("F9", NamedKey::F9),
        ("F10", NamedKey::F10),
        ("F11", NamedKey::F11),
        ("F12", NamedKey::F12),
    ];
    let named = |code, key| (code, Some(key));
    match code {
        0x04..=0x1d => (LETTERS[(code - 0x04) as usize], None),
        0x1e..=0x27 => (DIGITS[(code - 0x1e) as usize], None),
        0x28 => named("Enter", NamedKey::Enter),
        0x29 => named("Escape", NamedKey::Escape),
        0x2a => named("Backspace", NamedKey::Backspace),
        0x2b => named("Tab", NamedKey::Tab),
        0x2c => ("Space", None),
        0x2d => ("Minus", None),
        0x2e => ("Equal", None),
        0x2f => ("BracketLeft", None),
        0x30 => ("BracketRight", None),
        0x31 => ("Backslash", None),
        0x33 => ("Semicolon", None),
        0x34 => ("Quote", None),
        0x35 => ("Backquote", None),
        0x36 => ("Comma", None),
        0x37 => ("Period", None),
        0x38 => ("Slash", None),
        0x3a..=0x45 => {
            let (code, key) = FS[(code - 0x3a) as usize];
            named(code, key)
        }
        0x49 => named("Insert", NamedKey::Insert),
        0x4a => named("Home", NamedKey::Home),
        0x4b => named("PageUp", NamedKey::PageUp),
        0x4c => named("Delete", NamedKey::Delete),
        0x4d => named("End", NamedKey::End),
        0x4e => named("PageDown", NamedKey::PageDown),
        0x4f => named("ArrowRight", NamedKey::ArrowRight),
        0x50 => named("ArrowLeft", NamedKey::ArrowLeft),
        0x51 => named("ArrowDown", NamedKey::ArrowDown),
        0x52 => named("ArrowUp", NamedKey::ArrowUp),
        0x53 => named("NumLock", NamedKey::NumLock),
        0x54 => ("NumpadDivide", None),
        0x55 => ("NumpadMultiply", None),
        0x56 => ("NumpadSubtract", None),
        0x57 => ("NumpadAdd", None),
        0x58 => named("NumpadEnter", NamedKey::Enter),
        0x59..=0x62 => (NUMPAD[(code - 0x59) as usize], None),
        0x63 => ("NumpadDecimal", None),
        0x65 => named("ContextMenu", NamedKey::ContextMenu),
        0x67 => ("NumpadEqual", None),
        0xe0 => named("ControlLeft", NamedKey::Control),
        0xe1 => named("ShiftLeft", NamedKey::Shift),
        0xe2 => named("AltLeft", NamedKey::Alt),
        0xe3 => named("MetaLeft", NamedKey::Meta),
        0xe4 => named("ControlRight", NamedKey::Control),
        0xe5 => named("ShiftRight", NamedKey::Shift),
        0xe6 => named("AltRight", NamedKey::Alt),
        0xe7 => named("MetaRight", NamedKey::Meta),
        _ => ("", None),
    }
}

/// Hears the keyboard's keys among these presses, and says whether there were any it takes. `only` keeps those it says
/// yes to; the rest are left where they are.
fn keys_of(presses: &NSSet<UIPress>, down: bool, only: impl Fn(&str) -> bool) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let mut took = false;
    for press in presses {
        // A remote's buttons have no key: those are the recognisers'.
        let Some(key) = press.key(main) else { continue };
        let (code, named) = usage(key.keyCode().0 as isize);
        if code.is_empty() || !only(code) {
            continue;
        }
        let flags = key.modifierFlags();
        let mut modifiers = ModifiersState::empty();
        for (flag, state) in [
            (UIKeyModifierFlags::Shift, ModifiersState::SHIFT),
            (UIKeyModifierFlags::Control, ModifiersState::CONTROL),
            (UIKeyModifierFlags::Alternate, ModifiersState::ALT),
            (UIKeyModifierFlags::Command, ModifiersState::META),
        ] {
            modifiers.set(state, flags.contains(flag));
        }
        let command = modifiers.control_key() || modifiers.meta_key();
        let (logical, text) = match named {
            Some(named) => (Key::Named(named), None),
            None => {
                let text = key.characters().to_string();
                // With Command or Control it is the letter on the key that counts, not what it would have typed.
                let plain = key.charactersIgnoringModifiers().to_string();
                let shown = if command || modifiers.alt_key() || text.is_empty() { plain } else { text.clone() };
                (Key::Character(shown.as_str().into()), Some(text).filter(|text| !command && !text.is_empty()))
            }
        };
        hear(Heard::Key { code, key: logical, text, modifiers, down });
        took = true;
    }
    took
}

define_class!(
    // SAFETY: UIView may be subclassed, and this has no Drop.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WittyKeysView"]
    struct Keys;

    impl Keys {
        #[unsafe(method(canBecomeFirstResponder))]
        fn can_become(&self) -> bool {
            true
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !keys_of(presses, true, |_| true) {
                // SAFETY: the method being overridden, with what it was given.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !keys_of(presses, false, |_| true) {
                // SAFETY: as above.
                let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !keys_of(presses, false, |_| true) {
                // SAFETY: as above.
                let _: () = unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] };
            }
        }
    }
);

/// The keys a field of one line has no use for, which move about the screen instead.
fn leaves_field(code: &str) -> bool {
    matches!(code, "Escape" | "Tab" | "ArrowUp" | "ArrowDown")
}

define_class!(
    // SAFETY: UITextField may be subclassed, and this has no Drop.
    #[unsafe(super(UITextField, objc2_ui_kit::UIControl, UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WittyTextField"]
    struct Field;

    impl Field {
        /// Touches are the window's: this is only there to be typed in.
        #[unsafe(method(pointInside:withEvent:))]
        fn inside(&self, _: NSPoint, _: Option<&AnyObject>) -> bool {
            false
        }

        #[unsafe(method(changed))]
        fn changed(&self) {
            sync(self);
        }

        #[unsafe(method(deleteBackward))]
        fn delete_backward(&self) {
            // With nothing here there may still be something in the app's field.
            if self.text().is_none_or(|text| text.length() == 0) {
                if let Some(field) = TARGET.get() {
                    hear(Heard::Edit { field, erase: 1, add: String::new() });
                }
            }
            // SAFETY: the method being overridden.
            let _: () = unsafe { msg_send![super(self), deleteBackward] };
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !keys_of(presses, true, leaves_field) {
                // SAFETY: the method being overridden, with what it was given.
                let _: () = unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] };
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !keys_of(presses, false, leaves_field) {
                // SAFETY: as above.
                let _: () = unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] };
            }
        }
    }

    unsafe impl NSObjectProtocol for Field {}

    unsafe impl UITextFieldDelegate for Field {
        #[unsafe(method(textFieldShouldReturn:))]
        fn should_return(&self, _: &UITextField) -> bool {
            sync(self);
            if let Some(field) = TARGET.get() {
                hear(Heard::Return(field));
            }
            false
        }

        #[unsafe(method(textFieldDidEndEditing:))]
        fn did_end(&self, _: &UITextField) {
            if !CLOSING.get() {
                sync(self);
                DISMISSED.set(true);
                hear(Heard::Dismissed);
            }
        }
    }
);

/// Tells what changed since the last time. While a word is being composed (as Chinese and Japanese are) it isn't the
/// field's yet.
fn sync(field: &Field) {
    if field.markedTextRange().is_some() {
        return;
    }
    let Some(target) = TARGET.get() else { return };
    let now: Vec<char> = field.text().map(|text| text.to_string()).unwrap_or_default().chars().collect();
    let (erase, add) = SAID.with_borrow(|said| {
        let same = said.iter().zip(&now).take_while(|(a, b)| a == b).count();
        (said.len() - same, now[same..].iter().collect::<String>())
    });
    if erase > 0 || !add.is_empty() {
        SAID.set(now);
        hear(Heard::Edit { field: target, erase, add });
    }
}

/// What the system's field is to be.
pub(crate) struct Typing {
    pub field: NodeId,
    pub hint: FieldHint,
    /// What the app's field holds, where that is known.
    pub text: Option<String>,
    /// No capitals and no correcting.
    pub plain: bool,
    /// Where the app draws it, in points of the window.
    pub rect: (f32, f32, f32, f32),
}

/// Puts the system's keyboard up for a field, or brings it up to date.
pub(crate) fn type_in(typing: &Typing) {
    // The person is putting it away: the window hasn't heard yet.
    if DISMISSED.get() {
        return;
    }
    let (Some(main), Some(host)) = (MainThreadMarker::new(), HOST.with_borrow(Clone::clone)) else { return };
    let field = FIELD.with_borrow(Clone::clone).unwrap_or_else(|| {
        let field: Retained<Field> = unsafe { msg_send![Field::alloc(main), init] };
        field.setDelegate(Some(ProtocolObject::from_ref(&*field)));
        // SAFETY: the selector is the method above, and the field is its own target.
        unsafe {
            field.addTarget_action_forControlEvents(Some(&field), sel!(changed), UIControlEvents::EditingChanged);
        }
        // There to be typed in and filled by the system, but the app draws the words.
        field.setTextColor(Some(&UIColor::clearColor()));
        // SAFETY: a colour of the system's, set on the main thread.
        unsafe { field.setTintColor(Some(&UIColor::clearColor())) };
        field.setBackgroundColor(Some(&UIColor::clearColor()));
        #[cfg(target_os = "tvos")]
        field.setAlpha(0.02);
        host.addSubview(&field);
        FIELD.set(Some(field.clone()));
        field
    });
    let (x, y, w, h) = typing.rect;
    field.setFrame(NSRect::new(
        NSPoint::new(x.into(), y.into()),
        NSSize::new(f64::from(w).max(1.0), f64::from(h).max(1.0)),
    ));
    let again = TARGET.get() == Some(typing.field) && field.isFirstResponder();
    let secret = typing.hint.secret();
    let traits_changed = field.isSecureTextEntry() != secret;
    if !again || traits_changed {
        configure(&field, typing);
    }
    TARGET.set(Some(typing.field));
    if let Some(text) = &typing.text {
        let has = field.text().map(|text| text.to_string()).unwrap_or_default();
        // A secret is only known by how long it is; what was typed here is kept while that agrees.
        let hidden = secret && !text.is_empty() && text.chars().all(|c| c == '•');
        let same = if hidden { has.chars().count() == text.chars().count() } else { has == *text };
        // Not while what was typed is still on its way to the app, or half composed.
        let waits = again && (field.markedTextRange().is_some() || QUEUE.with_borrow(|queue| !queue.is_empty()));
        if !same && !waits {
            field.setText(Some(&NSString::from_str(text)));
        }
        if !waits {
            SAID.set(field.text().map(|text| text.to_string()).unwrap_or_default().chars().collect());
        }
    } else if !again {
        field.setText(None);
        SAID.set(Vec::new());
    }
    if !field.isFirstResponder() {
        field.becomeFirstResponder();
    } else if !again || traits_changed {
        field.reloadInputViews();
    }
}

fn configure(field: &Field, typing: &Typing) {
    let hint = typing.hint;
    // SAFETY: names the system defines.
    let kind: Option<&UITextContentType> = unsafe {
        match hint {
            FieldHint::Username => Some(UITextContentTypeUsername),
            FieldHint::Password => Some(UITextContentTypePassword),
            FieldHint::NewPassword => Some(UITextContentTypeNewPassword),
            FieldHint::OneTimeCode => Some(UITextContentTypeOneTimeCode),
            FieldHint::Email => Some(UITextContentTypeEmailAddress),
            FieldHint::Url => Some(UITextContentTypeURL),
            _ => None,
        }
    };
    field.setSecureTextEntry(hint.secret());
    field.setTextContentType(kind);
    field.setKeyboardType(match hint {
        FieldHint::Pin => UIKeyboardType::NumberPad,
        FieldHint::Email => UIKeyboardType::EmailAddress,
        FieldHint::Url => UIKeyboardType::URL,
        FieldHint::OneTimeCode => UIKeyboardType::ASCIICapable,
        _ => UIKeyboardType::Default,
    });
    let (capitals, correct, spelling) = if typing.plain {
        (UITextAutocapitalizationType::None, UITextAutocorrectionType::No, UITextSpellCheckingType::No)
    } else {
        (UITextAutocapitalizationType::Sentences, UITextAutocorrectionType::Default, UITextSpellCheckingType::Default)
    };
    field.setAutocapitalizationType(capitals);
    field.setAutocorrectionType(correct);
    field.setSpellCheckingType(spelling);
    field.setReturnKeyType(if hint == FieldHint::Search { UIReturnKeyType::Search } else { UIReturnKeyType::Done });
}

/// Puts the system's keyboard away, and takes the keys again.
pub(crate) fn stop_typing() {
    if TARGET.take().is_none() {
        return;
    }
    if let Some(field) = FIELD.with_borrow(Clone::clone) {
        CLOSING.set(true);
        field.resignFirstResponder();
        field.setText(None);
        CLOSING.set(false);
    }
    SAID.set(Vec::new());
    take_keys();
}

/// A hardware keyboard's presses go to whoever is first: this makes that the window's, while nothing is typed in.
pub(crate) fn take_keys() {
    if TARGET.get().is_some() && FIELD.with_borrow(|field| field.as_ref().is_some_and(|field| field.isFirstResponder()))
    {
        return;
    }
    if let Some(keys) = KEYS.with_borrow(Clone::clone) {
        keys.becomeFirstResponder();
    }
}

/// Moves the window's picture up by this much, in points, so that the keyboard doesn't cover what is typed in.
#[cfg(target_os = "ios")]
pub(crate) fn lift(by: f32) {
    if let Some(host) = HOST.with_borrow(Clone::clone) {
        let mut frame = host.frame();
        if (frame.origin.y + f64::from(by)).abs() > 0.5 {
            frame.origin.y = -f64::from(by);
            host.setFrame(frame);
        }
    }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and this has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WittyInputListener"]
    struct Listener;

    impl Listener {
        #[cfg(target_os = "tvos")]
        #[unsafe(method(swiped:))]
        fn swiped(&self, pan: &UIPanGestureRecognizer) {
            let view = pan.view();
            let state = pan.state();
            hear(Heard::Swipe(if state == UIGestureRecognizerState::Began {
                Swipe::Began
            } else if state == UIGestureRecognizerState::Changed {
                let by = pan.translationInView(view.as_deref());
                Swipe::Moved(by.x, by.y)
            } else if state == UIGestureRecognizerState::Ended {
                let speed = pan.velocityInView(view.as_deref());
                Swipe::Ended(speed.x, speed.y)
            } else {
                Swipe::Ended(0.0, 0.0)
            }));
        }

        #[cfg(not(target_os = "tvos"))]
        #[unsafe(method(hovered:))]
        fn hovered(&self, hover: &UIGestureRecognizer) {
            let state = hover.state();
            let on = state == UIGestureRecognizerState::Began || state == UIGestureRecognizerState::Changed;
            let at = hover.locationInView(hover.view().as_deref());
            hear(Heard::Hover(on.then_some((at.x, at.y))));
        }

        #[cfg(not(target_os = "tvos"))]
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, pan: &UIPanGestureRecognizer) {
            if pan.state() != UIGestureRecognizerState::Began && pan.state() != UIGestureRecognizerState::Changed {
                return;
            }
            let view = pan.view();
            let (by, at) = (pan.translationInView(view.as_deref()), pan.locationInView(view.as_deref()));
            pan.setTranslation_inView(NSPoint::new(0.0, 0.0), view.as_deref());
            hear(Heard::Scroll { at: (at.x, at.y), by: (by.x, by.y) });
        }

        #[cfg(not(target_os = "tvos"))]
        #[unsafe(method(clicked:))]
        fn clicked(&self, tap: &UIGestureRecognizer) {
            let at = tap.locationInView(tap.view().as_deref());
            hear(Heard::Context((at.x, at.y)));
        }

        #[cfg(target_os = "ios")]
        #[unsafe(method(keyboard:))]
        fn keyboard(&self, told: &NSNotification) {
            if let Some(height) = covered(told) {
                hear(Heard::Keyboard(height));
            }
        }

        #[unsafe(method(connected:))]
        fn connected(&self, _: &NSNotification) {
            pads::watch();
        }
    }

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl UIGestureRecognizerDelegate for Listener {
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn together(&self, _: &UIGestureRecognizer, _: &UIGestureRecognizer) -> Bool {
            Bool::YES
        }
    }
);

/// How much of the window's view a keyboard covers, from what the system says of where it is going.
#[cfg(target_os = "ios")]
fn covered(told: &NSNotification) -> Option<f32> {
    let host = HOST.with_borrow(Clone::clone)?;
    let info = told.userInfo()?;
    // SAFETY: the name is the system's.
    let key: &NSString = unsafe { objc2_ui_kit::UIKeyboardFrameEndUserInfoKey };
    let value = info.objectForKey(key)?;
    // SAFETY: the system puts a rectangle in a value under this key.
    let on_screen: NSRect = unsafe { msg_send![&*value, CGRectValue] };
    let screen = host.window()?.screen();
    // SAFETY: a plain conversion, from the screen's places to the view's.
    let here: NSRect =
        unsafe { msg_send![&*host, convertRect: on_screen, fromCoordinateSpace: &*screen.coordinateSpace()] };
    let lifted = -host.frame().origin.y;
    let tall = host.bounds().size.height;
    // One that floats, or has been pulled away from the foot, covers nothing that matters.
    let docked = here.origin.y + here.size.height >= tall - 1.0;
    Some(if docked { (tall - here.origin.y + lifted).clamp(0.0, tall) as f32 } else { 0.0 })
}

/// Starts hearing all of it, on the window's view.
pub(crate) fn listen(window: RawWindowHandle, waker: Waker) {
    let (RawWindowHandle::UiKit(handle), Some(main)) = (window, MainThreadMarker::new()) else { return };
    // SAFETY: winit's view, which is alive while its window is, on the main thread.
    let view: &UIView = unsafe { handle.ui_view.cast().as_ref() };
    // SAFETY: as above; it is kept, so it stays.
    HOST.set(unsafe { Retained::retain(std::ptr::from_ref(view).cast_mut()) });
    WAKER.set(Some(waker));
    let keys: Retained<Keys> = unsafe { msg_send![Keys::alloc(main), init] };
    view.addSubview(&keys);
    KEYS.set(Some(keys));
    take_keys();

    let listener: Retained<Listener> = unsafe { msg_send![Listener::alloc(main), init] };
    let target: &AnyObject = &listener;
    let add = |recogniser: &UIGestureRecognizer, touches: &[isize]| {
        let touches: Vec<_> = touches.iter().map(|kind| NSNumber::new_isize(*kind)).collect();
        recogniser.setAllowedTouchTypes(&NSArray::from_retained_slice(&touches));
        recogniser.setDelegate(Some(ProtocolObject::from_ref(&*listener)));
        view.addGestureRecognizer(recogniser);
    };
    // `UITouchType`: indirect is 1, a trackpad's or mouse's pointer 3.
    #[cfg(target_os = "tvos")]
    {
        // SAFETY: a plain initialiser, and the selector is the method above.
        let pan = unsafe {
            UIPanGestureRecognizer::initWithTarget_action(
                UIPanGestureRecognizer::alloc(main),
                Some(target),
                Some(sel!(swiped:)),
            )
        };
        add(&pan, &[1]);
    }
    #[cfg(not(target_os = "tvos"))]
    {
        use objc2_ui_kit::{UIEventButtonMask, UIHoverGestureRecognizer, UIScrollTypeMask, UITapGestureRecognizer};
        // SAFETY: plain initialisers, and the selectors are the methods above.
        let (hover, scroll, click) = unsafe {
            (
                UIHoverGestureRecognizer::initWithTarget_action(
                    UIHoverGestureRecognizer::alloc(main),
                    Some(target),
                    Some(sel!(hovered:)),
                ),
                UIPanGestureRecognizer::initWithTarget_action(
                    UIPanGestureRecognizer::alloc(main),
                    Some(target),
                    Some(sel!(scrolled:)),
                ),
                UITapGestureRecognizer::initWithTarget_action(
                    UITapGestureRecognizer::alloc(main),
                    Some(target),
                    Some(sel!(clicked:)),
                ),
            )
        };
        add(&hover, &[3]);
        // Wheels and trackpads scroll without touching; fingers are winit's.
        scroll.setAllowedScrollTypesMask(UIScrollTypeMask::All);
        add(&scroll, &[]);
        click.setButtonMaskRequired(UIEventButtonMask::Secondary);
        add(&click, &[3]);
    }
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: the selectors are the methods above, and the listener is kept for as long as the app runs.
    unsafe {
        #[cfg(target_os = "ios")]
        center.addObserver_selector_name_object(
            target,
            sel!(keyboard:),
            Some(objc2_ui_kit::UIKeyboardWillChangeFrameNotification),
            None,
        );
        center.addObserver_selector_name_object(
            target,
            sel!(connected:),
            Some(objc2_game_controller::GCControllerDidConnectNotification),
            None,
        );
    }
    pads::watch();
    LISTENER.set(Some(listener));
}

/// Game controllers in menus. The system says when one changes, so nothing is polled. Apple TV and Vision Pro turn a
/// controller's directions, A, B, X and Menu into presses themselves, so only its other buttons are heard there.
mod pads {
    use std::cell::Cell;
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2_game_controller::{GCController, GCControllerElement, GCDevice, GCExtendedGamepad};

    use super::{Heard, PadButton, hear};

    const ALL: [PadButton; 13] = [
        PadButton::Up,
        PadButton::Down,
        PadButton::Left,
        PadButton::Right,
        PadButton::South,
        PadButton::East,
        PadButton::West,
        PadButton::North,
        PadButton::LeftBumper,
        PadButton::RightBumper,
        PadButton::LeftTrigger,
        PadButton::RightTrigger,
        PadButton::Menu,
    ];

    /// Y, the bumpers and the triggers: what the system makes no press of, as bits of [`ALL`].
    const OTHERS: u16 = 0b1_1111 << 7;

    /// What is held, one bit for each of [`ALL`]. A stick has to come most of the way back before it counts as let go.
    fn held(pad: &GCExtendedGamepad, before: u16) -> u16 {
        // SAFETY: plain readings of the framework's own objects, on the main thread.
        unsafe {
            let (dpad, stick) = (pad.dpad(), pad.leftThumbstick());
            let (x, y) = (stick.xAxis().value(), stick.yAxis().value());
            let far = |at: usize, value: f32| value > if before & (1 << at) != 0 { 0.4 } else { 0.6 };
            let now = [
                dpad.up().isPressed() || (far(0, y) && y.abs() >= x.abs()),
                dpad.down().isPressed() || (far(1, -y) && y.abs() >= x.abs()),
                dpad.left().isPressed() || (far(2, -x) && x.abs() > y.abs()),
                dpad.right().isPressed() || (far(3, x) && x.abs() > y.abs()),
                pad.buttonA().isPressed(),
                pad.buttonB().isPressed(),
                pad.buttonX().isPressed(),
                pad.buttonY().isPressed(),
                pad.leftShoulder().isPressed(),
                pad.rightShoulder().isPressed(),
                pad.leftTrigger().isPressed(),
                pad.rightTrigger().isPressed(),
                pad.buttonMenu().isPressed(),
            ];
            let held = now.iter().enumerate().fold(0, |all, (at, on)| all | (u16::from(*on) << at));
            if cfg!(target_os = "ios") { held } else { held & OTHERS }
        }
    }

    /// Asks every controller to say when it changes. Saying so again to one that was asked does no harm.
    pub(super) fn watch() {
        // SAFETY: as above.
        for controller in unsafe { GCController::controllers() }.iter() {
            // SAFETY: as above.
            let Some(pad) = (unsafe { controller.extendedGamepad() }) else { continue };
            // SAFETY: as above.
            let category = unsafe { controller.productCategory() }.to_string();
            let kind = if category.contains("Dual") {
                crate::Pad::Shapes
            } else if category.contains("Switch") {
                crate::Pad::Crossed
            } else {
                crate::Pad::Letters
            };
            let right_confirms = kind == crate::Pad::Crossed;
            let before = Cell::new(held(&pad, 0));
            let changed = RcBlock::new(move |pad: NonNull<GCExtendedGamepad>, _: NonNull<GCControllerElement>| {
                // SAFETY: the system gives the pad that changed, on the main thread.
                let pad = unsafe { pad.as_ref() };
                let now = held(pad, before.get());
                let was = before.replace(now);
                for (at, button) in ALL.into_iter().enumerate() {
                    if (now ^ was) & (1 << at) != 0 {
                        hear(Heard::Pad { button, down: now & (1 << at) != 0, kind, right_confirms });
                    }
                }
            });
            // SAFETY: the system copies the block and keeps it for as long as the controller.
            unsafe { pad.setValueChangedHandler(RcBlock::as_ptr(&changed)) };
        }
    }
}
