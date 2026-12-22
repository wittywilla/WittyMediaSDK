//! The system's own web view, which shows what `witty-webview` serves: WKWebView on macOS, iPhone and iPad, WebView2 on
//! Windows, and WebKitGTK on Linux and FreeBSD, where the app opens it as a library (`witty-webview-gtk`).

#![cfg(not(any(target_os = "tvos", target_os = "android")))]

#[cfg(target_os = "ios")]
mod battery;
mod native;
#[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
mod pads;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use witty_webview::{Backend, Bounds, Event, Host, Open, Problem, RawWindowHandle, Reply, Theme};

pub use native::WebHost;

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
