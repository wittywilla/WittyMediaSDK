//! Hosts a module's own view in the system's web view.
//!
//! A module's web view (a book reader, a photo timeline, a game) is a static web app that runs in a sandboxed frame with
//! no token and no way out of its own files. It asks the app around it through the view bridge, WittyModule's
//! `schemas/7/view-bridge.json`, and the app makes the call as the person looking. This crate is the app's side:
//!
//! - [`wire`] reads and checks every message against the schema;
//! - [`session`] answers what the host answers itself (who is looking, the look, what the view keeps on this device),
//!   and hands on what is the server's or the app's;
//! - [`serve`] and [`runtime`] serve the view's files under its content rules and run the calls on threads of their own;
//! - [`page`] is the page that holds the frame and relays the bridge's `MessagePort`;
//! - a [`Host`] puts it all in a web view that is a child of the app's window: `witty-webview-system`'s on a computer,
//!   iPhone and iPad, and the one here on Android.

pub mod page;
pub mod runtime;
pub mod serve;
pub mod session;
pub mod wire;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub mod library;
#[cfg(any(target_os = "tvos", target_os = "visionos"))]
mod none;

#[cfg(target_os = "android")]
pub use android::WebHost;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub use library::Library;
#[cfg(any(target_os = "tvos", target_os = "visionos"))]
pub use none::WebHost;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

pub use raw_window_handle::RawWindowHandle;
pub use runtime::{Backend, Display, Event, Open, Waker};
pub use session::{
    Control, Device, Effect, Params, Person, Reply, ServerName, ServerPart, Theme, Tokens, Wants, is_binary_type,
};
pub use wire::Problem;

/// What the app asks of whatever shows views. The one of the system does; a test stands in for it, so that
/// opening, placing and closing views can be checked where there is no window.
pub trait Host {
    fn attach(&mut self, window: RawWindowHandle);
    fn available(&self) -> bool;
    fn open(&mut self, key: &str, open: Open, backend: Arc<dyn Backend>) -> Result<(), String>;
    fn open_page(
        &mut self,
        key: &str,
        server: &str,
        path: &str,
        bearer: &str,
        background: (u8, u8, u8, u8),
        save_to: Option<PathBuf>,
    ) -> Result<(), String>;
    fn place(&mut self, key: &str, at: Option<Bounds>);
    fn focus(&mut self, key: &str, into: bool);
    /// An arrow or OK (`up`, `down`, `left`, `right`, `ok`) that reached the app while a view has its focus: a
    /// controller's, say.
    fn nav(&mut self, _key: &str, _way: &str) {}
    fn pump(&mut self, now: Instant) -> Vec<(String, Event)>;
    fn due(&self, now: Instant) -> Option<Instant>;
    fn ask_back(&mut self, key: &str, now: Instant);
    fn restyle(&mut self, theme: &Theme);
    /// The person's settings of the view's module are these now.
    fn settings_changed(&mut self, key: &str, values: serde_json::Map<String, serde_json::Value>);
    fn answer(&mut self, key: &str, id: u64, answer: Result<Reply, Problem>);
    fn close(&mut self, key: &str);
}

#[cfg(any(target_os = "android", target_os = "tvos", target_os = "visionos"))]
impl Host for WebHost {
    fn attach(&mut self, window: RawWindowHandle) {
        WebHost::attach(self, window);
    }

    fn available(&self) -> bool {
        WebHost::available(self)
    }

    fn open(&mut self, key: &str, open: Open, backend: Arc<dyn Backend>) -> Result<(), String> {
        WebHost::open(self, key, open, backend)
    }

    fn open_page(
        &mut self,
        key: &str,
        server: &str,
        path: &str,
        bearer: &str,
        background: (u8, u8, u8, u8),
        save_to: Option<PathBuf>,
    ) -> Result<(), String> {
        WebHost::open_page(self, key, server, path, bearer, background, save_to)
    }

    fn place(&mut self, key: &str, at: Option<Bounds>) {
        WebHost::place(self, key, at);
    }

    fn focus(&mut self, key: &str, into: bool) {
        WebHost::focus(self, key, into);
    }

    fn nav(&mut self, key: &str, way: &str) {
        WebHost::nav(self, key, way);
    }

    fn pump(&mut self, now: Instant) -> Vec<(String, Event)> {
        WebHost::pump(self, now)
    }

    fn due(&self, now: Instant) -> Option<Instant> {
        WebHost::due(self, now)
    }

    fn ask_back(&mut self, key: &str, now: Instant) {
        WebHost::ask_back(self, key, now);
    }

    fn restyle(&mut self, theme: &Theme) {
        WebHost::restyle(self, theme);
    }

    fn settings_changed(&mut self, key: &str, values: serde_json::Map<String, serde_json::Value>) {
        WebHost::settings_changed(self, key, values);
    }

    fn answer(&mut self, key: &str, id: u64, answer: Result<Reply, Problem>) {
        WebHost::answer(self, key, id, answer);
    }

    fn close(&mut self, key: &str) {
        WebHost::close(self, key);
    }
}

/// The script that moves focus about a view, or presses what has it. `way` is one of the app's own words.
pub fn nav_script(way: &str) -> String {
    format!("window.__wittyNav&&window.__wittyNav('{way}')")
}

/// Where a view goes in the window: points from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Whether this system has a web view a module's view can be shown in. Apple TV has none.
pub const SUPPORTED: bool = cfg!(not(any(target_os = "tvos", target_os = "visionos")));

impl Theme {
    /// The page's background as the web view's own, behind a page that hasn't drawn yet.
    pub fn surface_rgba(&self) -> (u8, u8, u8, u8) {
        let hex = self.tokens.surface.strip_prefix('#').unwrap_or_default();
        let byte = |at: usize| hex.get(at..at + 2).and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (byte(0), byte(2), byte(4)) {
            (Some(r), Some(g), Some(b)) => (r, g, b, byte(6).unwrap_or(255)),
            _ => (0, 0, 0, 255),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_background_of_a_page_is_the_surface() {
        let mut theme = Theme {
            dark: true,
            tokens: runtime::fake::tokens(),
            heading_end: 0.0,
            control_radius: None,
            heading_font: None,
            values: Default::default(),
        };
        theme.tokens.surface = "#102030".into();
        assert_eq!(theme.surface_rgba(), (0x10, 0x20, 0x30, 255));
        theme.tokens.surface = "rgb(1 2 3)".into();
        assert_eq!(theme.surface_rgba(), (0, 0, 0, 255));
    }
}
