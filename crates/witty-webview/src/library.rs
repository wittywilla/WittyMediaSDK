//! The web view of Linux and FreeBSD, which is a library beside the app (`witty-webview-gtk`) that is opened with the
//! first view. Until then nothing of WebKitGTK is in memory, and a computer without it runs the app all the same.

use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use raw_window_handle::RawWindowHandle;

use crate::{Backend, Bounds, Event, Host, Open, Problem, Reply, Theme, Waker};

const FILE: &str = "libwitty_webview_gtk.so";

/// The compiler and version of this build.
pub const BUILD: &str = concat!(env!("CARGO_PKG_VERSION"), ", ", env!("WITTY_RUSTC"));

/// What has to be the same on both sides: the compiler and version, and how large what goes between them is, which
/// differs when a crate they share was built with other features.
pub fn build() -> &'static CStr {
    static SAID: OnceLock<CString> = OnceLock::new();
    SAID.get_or_init(|| {
        let sizes = [
            size_of::<Given>(),
            size_of::<Open>(),
            size_of::<Event>(),
            size_of::<Reply>(),
            size_of::<Problem>(),
            size_of::<Theme>(),
            size_of::<RawWindowHandle>(),
            size_of::<serde_json::Map<String, serde_json::Value>>(),
        ];
        CString::new(format!("{BUILD} {sizes:?}")).unwrap_or_default()
    })
}

/// What the app gives the library.
pub struct Given {
    /// What the app is called.
    pub name: String,
    pub wake: Waker,
    pub logger: &'static dyn log::Log,
    pub level: log::LevelFilter,
}

/// The host of views, whose library is opened with the first of them.
pub struct Library {
    window: Option<RawWindowHandle>,
    name: String,
    wake: Waker,
    host: Option<Box<dyn Host>>,
    files: Vec<PathBuf>,
}

impl Library {
    /// `name` is what the app is called, which a window of a view's own has in its title.
    pub fn new(name: impl Into<String>, wake: Waker) -> Self {
        Self { window: None, name: name.into(), wake, host: None, files: Self::files() }
    }

    /// The library is this file, for a test.
    pub fn at(file: PathBuf, name: impl Into<String>, wake: Waker) -> Self {
        Self { files: vec![file], ..Self::new(name, wake) }
    }

    /// The library is beside the app, or in the folder a package has for it. Nowhere else is looked.
    fn files() -> Vec<PathBuf> {
        let Some(folder) = std::env::current_exe().ok().and_then(|app| Some(app.parent()?.to_owned())) else {
            return Vec::new();
        };
        vec![folder.join(FILE), folder.join("../lib/wittymediaclient").join(FILE)]
    }

    fn load(&self) -> Result<Box<dyn Host>, String> {
        let not_here = "This app can't show web pages: the part of it that does is missing.";
        let file = self.files.iter().find(|file| file.is_file()).ok_or(not_here)?;
        let failed = |error: libloading::Error| {
            log::error!("{} can't be opened: {error}", file.display());
            "The system's web view can't open. It needs WebKitGTK 4.1.".to_owned()
        };
        // SAFETY: the library is the app's own, from its own folder, and runs nothing when it is opened but what the
        // system's libraries do for themselves. `build` is asked for before anything Rust goes between the two.
        unsafe {
            let library = libloading::Library::new(file).map_err(failed)?;
            let theirs = library.get::<extern "C" fn() -> *const c_char>(b"witty_webview_build\0").map_err(failed)?;
            let theirs = CStr::from_ptr(theirs());
            if theirs != build() {
                log::error!("The web view is of another build: {theirs:?}, and the app is {:?}", build());
                return Err(
                    "The part of this app that shows web pages is from another version. Install the app again.".into(),
                );
            }
            let make = library
                .get::<unsafe extern "C" fn(*const c_void) -> *mut c_void>(b"witty_webview_host\0")
                .map_err(failed)?;
            let given = Given {
                name: self.name.clone(),
                wake: self.wake.clone(),
                logger: log::logger(),
                level: log::max_level(),
            };
            let host = make((&raw const given).cast());
            // GTK can't be closed again, so the library stays for as long as the app.
            std::mem::forget(library);
            Ok(*Box::from_raw(host.cast::<Box<dyn Host>>()))
        }
    }

    fn host(&mut self) -> Result<&mut Box<dyn Host>, String> {
        if self.host.is_none() {
            let mut host = self.load()?;
            if let Some(window) = self.window {
                host.attach(window);
            }
            self.host = Some(host);
        }
        self.host.as_mut().ok_or_else(String::new)
    }
}

impl Host for Library {
    fn attach(&mut self, window: RawWindowHandle) {
        self.window = Some(window);
        if let Some(host) = &mut self.host {
            host.attach(window);
        }
    }

    fn available(&self) -> bool {
        match (&self.host, self.window) {
            (Some(host), _) => host.available(),
            (None, Some(window)) => {
                matches!(window, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::Wayland(_))
            }
            (None, None) => false,
        }
    }

    fn open(&mut self, key: &str, open: Open, backend: Arc<dyn Backend>) -> Result<(), String> {
        self.host()?.open(key, open, backend)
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
        self.host()?.open_page(key, server, path, bearer, background, save_to)
    }

    fn place(&mut self, key: &str, at: Option<Bounds>) {
        if let Some(host) = &mut self.host {
            host.place(key, at);
        }
    }

    fn focus(&mut self, key: &str, into: bool) {
        if let Some(host) = &mut self.host {
            host.focus(key, into);
        }
    }

    fn nav(&mut self, key: &str, way: &str) {
        if let Some(host) = &mut self.host {
            host.nav(key, way);
        }
    }

    fn pump(&mut self, now: Instant) -> Vec<(String, Event)> {
        self.host.as_mut().map(|host| host.pump(now)).unwrap_or_default()
    }

    fn due(&self, now: Instant) -> Option<Instant> {
        self.host.as_ref()?.due(now)
    }

    fn ask_back(&mut self, key: &str, now: Instant) {
        if let Some(host) = &mut self.host {
            host.ask_back(key, now);
        }
    }

    fn restyle(&mut self, theme: &Theme) {
        if let Some(host) = &mut self.host {
            host.restyle(theme);
        }
    }

    fn settings_changed(&mut self, key: &str, values: serde_json::Map<String, serde_json::Value>) {
        if let Some(host) = &mut self.host {
            host.settings_changed(key, values);
        }
    }

    fn answer(&mut self, key: &str, id: u64, answer: Result<Reply, Problem>) {
        if let Some(host) = &mut self.host {
            host.answer(key, id, answer);
        }
    }

    fn close(&mut self, key: &str) {
        if let Some(host) = &mut self.host {
            host.close(key);
        }
    }
}
