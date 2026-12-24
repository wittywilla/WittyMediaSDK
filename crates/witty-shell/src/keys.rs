//! Keys the shell hands to an app as they are, for what it has no event of its own.

use winit::keyboard::{Key as Pressed, ModifiersState, NamedKey as Named, NativeKey};

/// A key that isn't a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NamedKey {
    PageUp,
    PageDown,
    Home,
    End,
    Space,
    Backspace,
    Delete,
    Insert,
    Enter,
    Tab,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    MediaPlayPause,
    MediaNextTrack,
    MediaPreviousTrack,
    MediaStop,
    MediaRewind,
    MediaFastForward,
    /// Subtitles on or off, on a remote or a keyboard.
    ClosedCaptionToggle,
    /// The Menu key of a keyboard or a remote, pressed and not held.
    ContextMenu,
    VolumeUp,
    VolumeDown,
    VolumeMute,
    /// What a television's remote has besides.
    ChannelUp,
    ChannelDown,
    /// Back to the channel before.
    LastChannel,
    Guide,
    Info,
    Record,
    Red,
    Green,
    Yellow,
    Blue,
}

/// A key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// What the key types, as the keyboard layout says, without shift's change to a capital: `a`, not `A`. A space is
    /// [`NamedKey::Space`].
    Char(char),
    Named(NamedKey),
}

/// The keys held down with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modifiers {
    /// The platform's command key: Control, and on a Mac Command as well.
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Modifiers {
    pub(crate) fn of(state: ModifiersState) -> Self {
        Self {
            ctrl: state.control_key()
                || (cfg!(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos"))
                    && state.meta_key()),
            shift: state.shift_key(),
            alt: state.alt_key(),
        }
    }
}

/// Whether the left arrow goes back, as in a browser: with Alt held. While something is written on a Mac it goes
/// a word to the left instead, as everywhere there.
pub(crate) fn left_goes_back(alt: bool, writes: bool) -> bool {
    alt && !(writes && cfg!(target_os = "macos"))
}

/// What a key is, to an app. `None` for what has no name here.
pub(crate) fn key_of(key: &Pressed) -> Option<Key> {
    Some(match key {
        Pressed::Character(text) => {
            let mut chars = text.chars();
            let (Some(first), None) = (chars.next(), chars.next()) else { return None };
            if first == ' ' {
                Key::Named(NamedKey::Space)
            } else {
                Key::Char(first.to_lowercase().next().unwrap_or(first))
            }
        }
        Pressed::Named(named) => Key::Named(match named {
            Named::PageUp => NamedKey::PageUp,
            Named::PageDown => NamedKey::PageDown,
            Named::Home => NamedKey::Home,
            Named::End => NamedKey::End,
            Named::Backspace => NamedKey::Backspace,
            Named::Delete => NamedKey::Delete,
            Named::Insert => NamedKey::Insert,
            Named::Enter => NamedKey::Enter,
            Named::Tab => NamedKey::Tab,
            Named::Escape => NamedKey::Escape,
            Named::ArrowUp => NamedKey::ArrowUp,
            Named::ArrowDown => NamedKey::ArrowDown,
            Named::ArrowLeft => NamedKey::ArrowLeft,
            Named::ArrowRight => NamedKey::ArrowRight,
            Named::F1 => NamedKey::F1,
            Named::F2 => NamedKey::F2,
            Named::F3 => NamedKey::F3,
            Named::F4 => NamedKey::F4,
            Named::F5 => NamedKey::F5,
            Named::F6 => NamedKey::F6,
            Named::F7 => NamedKey::F7,
            Named::F8 => NamedKey::F8,
            Named::F9 => NamedKey::F9,
            Named::F10 => NamedKey::F10,
            Named::F11 => NamedKey::F11,
            Named::F12 => NamedKey::F12,
            Named::F13 => NamedKey::F13,
            Named::F14 => NamedKey::F14,
            Named::F15 => NamedKey::F15,
            Named::F16 => NamedKey::F16,
            Named::F17 => NamedKey::F17,
            Named::F18 => NamedKey::F18,
            Named::F19 => NamedKey::F19,
            Named::F20 => NamedKey::F20,
            Named::F21 => NamedKey::F21,
            Named::F22 => NamedKey::F22,
            Named::F23 => NamedKey::F23,
            Named::F24 => NamedKey::F24,
            Named::MediaPlayPause => NamedKey::MediaPlayPause,
            Named::MediaTrackNext => NamedKey::MediaNextTrack,
            Named::MediaTrackPrevious => NamedKey::MediaPreviousTrack,
            Named::MediaStop => NamedKey::MediaStop,
            Named::MediaRewind => NamedKey::MediaRewind,
            Named::MediaFastForward => NamedKey::MediaFastForward,
            Named::ClosedCaptionToggle => NamedKey::ClosedCaptionToggle,
            Named::ContextMenu => NamedKey::ContextMenu,
            Named::AudioVolumeUp => NamedKey::VolumeUp,
            Named::AudioVolumeDown => NamedKey::VolumeDown,
            Named::AudioVolumeMute => NamedKey::VolumeMute,
            Named::ChannelUp => NamedKey::ChannelUp,
            Named::ChannelDown => NamedKey::ChannelDown,
            Named::NavigatePrevious => NamedKey::LastChannel,
            Named::Guide => NamedKey::Guide,
            Named::Info => NamedKey::Info,
            Named::MediaRecord => NamedKey::Record,
            Named::ColorF0Red => NamedKey::Red,
            Named::ColorF1Green => NamedKey::Green,
            Named::ColorF2Yellow => NamedKey::Yellow,
            Named::ColorF3Blue => NamedKey::Blue,
            _ => return None,
        }),
        // Android's numbers for them (`KeyEvent.KEYCODE_…`), which the window has no names for.
        Pressed::Unidentified(NativeKey::Android(code)) => Key::Named(match code {
            130 => NamedKey::Record,
            165 => NamedKey::Info,
            166 => NamedKey::ChannelUp,
            167 => NamedKey::ChannelDown,
            172 => NamedKey::Guide,
            183 => NamedKey::Red,
            184 => NamedKey::Green,
            185 => NamedKey::Yellow,
            186 => NamedKey::Blue,
            229 => NamedKey::LastChannel,
            _ => return None,
        }),
        _ => return None,
    })
}

/// What a button of a game controller is, where the system tells of it as a key it has no name for.
#[cfg(target_os = "android")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadPress {
    Key(Named),
    Button(crate::Button),
}

/// The buttons as Android numbers them (`KeyEvent.KEYCODE_BUTTON_*`). The D-pad and the sticks come as arrows.
#[cfg(target_os = "android")]
pub(crate) fn pad_button(key: &Pressed) -> Option<PadPress> {
    use crate::Button;
    use winit::keyboard::NativeKey;
    let Pressed::Unidentified(NativeKey::Android(code)) = key else { return None };
    Some(match code {
        96 => PadPress::Key(Named::Enter),
        97 => PadPress::Key(Named::GoBack),
        99 => PadPress::Button(Button::Options),
        100 => PadPress::Button(Button::Search),
        102 => PadPress::Button(Button::LeftBumper),
        103 => PadPress::Button(Button::RightBumper),
        104 => PadPress::Button(Button::LeftTrigger),
        105 => PadPress::Button(Button::RightTrigger),
        107 => PadPress::Button(Button::RightStick),
        108 => PadPress::Button(Button::Menu),
        _ => return None,
    })
}

/// The window's name for a key that a remote on another device presses here. `None` for one no remote has.
pub(crate) fn pressed(key: NamedKey) -> Option<Named> {
    Some(match key {
        NamedKey::ArrowUp => Named::ArrowUp,
        NamedKey::ArrowDown => Named::ArrowDown,
        NamedKey::ArrowLeft => Named::ArrowLeft,
        NamedKey::ArrowRight => Named::ArrowRight,
        NamedKey::Enter => Named::Enter,
        NamedKey::Escape => Named::Escape,
        NamedKey::ContextMenu => Named::ContextMenu,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_lower_case_and_space_is_named() {
        assert_eq!(key_of(&Pressed::Character("C".into())), Some(Key::Char('c')));
        assert_eq!(key_of(&Pressed::Character("7".into())), Some(Key::Char('7')));
        assert_eq!(key_of(&Pressed::Character(" ".into())), Some(Key::Named(NamedKey::Space)));
        assert_eq!(key_of(&Pressed::Character("ab".into())), None);
    }

    #[test]
    fn named_keys_map() {
        assert_eq!(key_of(&Pressed::Named(Named::PageUp)), Some(Key::Named(NamedKey::PageUp)));
        assert_eq!(key_of(&Pressed::Named(Named::F24)), Some(Key::Named(NamedKey::F24)));
        assert_eq!(key_of(&Pressed::Named(Named::MediaTrackNext)), Some(Key::Named(NamedKey::MediaNextTrack)));
        assert_eq!(key_of(&Pressed::Named(Named::MediaTrackPrevious)), Some(Key::Named(NamedKey::MediaPreviousTrack)));
        assert_eq!(key_of(&Pressed::Named(Named::MediaStop)), Some(Key::Named(NamedKey::MediaStop)));
        assert_eq!(key_of(&Pressed::Named(Named::Shift)), None);
    }

    #[test]
    fn command_is_control_everywhere_and_command_on_a_mac() {
        assert!(Modifiers::of(ModifiersState::CONTROL).ctrl);
        assert_eq!(Modifiers::of(ModifiersState::META).ctrl, cfg!(target_os = "macos"));
        let both = Modifiers::of(ModifiersState::SHIFT | ModifiersState::ALT);
        assert_eq!(both, Modifiers { ctrl: false, shift: true, alt: true });
    }

    #[test]
    fn alt_and_the_left_arrow_go_back() {
        assert!(left_goes_back(true, false) && !left_goes_back(false, false) && !left_goes_back(false, true));
        assert_eq!(left_goes_back(true, true), !cfg!(target_os = "macos"), "a word to the left, in a field on a Mac");
    }
}
