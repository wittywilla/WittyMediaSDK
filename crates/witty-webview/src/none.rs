//! Apple TV has no web view, and Android's needs an activity of its own: a view can't be shown here, and the app says so
//! (see docs/RUST-REBUILD.md, "Module views").

use std::sync::Arc;
use std::time::Instant;

use raw_window_handle::RawWindowHandle;

use crate::runtime::{Backend, Event, Open, Waker};
use crate::session::Control;
use crate::{Bounds, Problem, Reply, Theme};

/// The views that are open: none can be.
pub struct WebHost;

impl WebHost {
    pub fn new(_: Waker) -> Self {
        Self
    }

    pub fn attach(&mut self, _: RawWindowHandle) {}

    pub fn available(&self) -> bool {
        false
    }

    pub fn is_open(&self, _: &str) -> bool {
        false
    }

    pub fn open(&mut self, _: &str, _: Open, _: Arc<dyn Backend>) -> Result<(), String> {
        Err("This device can't show a module's own view.".into())
    }

    pub fn place(&mut self, _: &str, _: Option<Bounds>) {}

    pub fn nav(&mut self, _: &str, _: &str) {}

    pub fn focus(&mut self, _: &str, _: bool) {}

    pub fn pump(&mut self, _: Instant) -> Vec<(String, Event)> {
        Vec::new()
    }

    pub fn due(&self, _: Instant) -> Option<Instant> {
        None
    }

    pub fn ask_back(&mut self, _: &str, _: Instant) {}

    pub fn control(&mut self, _: &str, _: Control, _: Instant) {}

    pub fn restyle(&mut self, _: &Theme) {}

    pub fn settings_changed(&mut self, _: &str, _: serde_json::Map<String, serde_json::Value>) {}

    pub fn answer(&mut self, _: &str, _: u64, _: Result<Reply, Problem>) {}

    pub fn close(&mut self, _: &str) {}

    pub fn close_all(&mut self) {}

    pub fn hide_all(&mut self) {}

    pub fn rename(&mut self, _: &str, _: &str) {}

    pub fn open_page(
        &mut self,
        _: &str,
        _: &str,
        _: &str,
        _: &str,
        _: (u8, u8, u8, u8),
        _: Option<std::path::PathBuf>,
    ) -> Result<(), String> {
        Err("This device can't show a web page.".into())
    }
}
