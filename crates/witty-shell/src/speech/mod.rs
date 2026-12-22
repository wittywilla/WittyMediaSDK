//! Listening to somebody and saying what they said, with the system's own speech service. Android, Apple's systems and
//! Windows have one; elsewhere there is none, so [`system`] gives nothing and no button for it is shown.
//!
//! The system asks for the microphone when [`Speech::start`] is first called, which is when the button is pressed.

use std::sync::Arc;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "android")]
pub use android::heard;

/// What came of listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// The words heard so far; `done` once no more are to come.
    Words { words: String, done: bool },
    /// Listening ended.
    Stopped,
    /// It can't listen, and why, in words to show.
    Failed(String),
}

/// Told what came of listening, on any thread. After `Stopped` or `Failed` it hears no more.
pub type Report = Arc<dyn Fn(Spoken) + Send + Sync>;

/// The system's speech service.
pub trait Speech {
    /// Starts listening. An error is why it can't.
    fn start(&self, report: Report) -> Result<(), String>;
    /// Stops listening; what was heard until now still comes.
    fn stop(&self);
}

/// The speech service here, when there is one.
pub fn system() -> Option<&'static dyn Speech> {
    #[cfg(target_os = "android")]
    {
        android::Recognizer::here()
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        apple::Recognizer::here()
    }
    #[cfg(windows)]
    {
        windows::Recognizer::here()
    }
    #[cfg(not(any(target_os = "android", target_os = "macos", target_os = "ios", windows)))]
    {
        None
    }
}
