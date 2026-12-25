//! The system's web view, as a child of the app's window: WKWebView on macOS and iOS, WebView2 on Windows and WebKitGTK
//! on Linux and FreeBSD, through `wry`.
//!
//! The web view is a native view on top of the window the app draws in. The app tells it where to be on each scene
//! ([`WebHost::place`]), and the view itself sits where the app's own content would be, with the keys going to it while
//! it has focus. Linux has to run GTK's loop beside the app's, so the host asks to be woken often while a view is open;
//! with none open nothing runs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "ios"))]
use std::time::Duration;
use std::time::Instant;

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::{Request, Response};
use wry::{NewWindowResponse, PermissionKind, PermissionResponse, WebView, WebViewBuilder};

#[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
use crate::pads::{Heard, Pads};
use witty_webview::runtime::{Backend, Event, Files, Open, Runtime, Served, Surface, Waker};
use witty_webview::serve::{Origins, SHELL_SCHEME, VIEW_SCHEME};
use witty_webview::session::Control;
use witty_webview::{Bounds, Problem, Reply};

/// How often the host asks to be woken while a view is open on a system whose web view needs the app to run its loop.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
const GTK_EVERY: Duration = Duration::from_millis(16);

/// The window the views are children of, as `wry` wants to be given one.
struct Parent(RawWindowHandle);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the app gives the handle of its window in `attach`, and closes every view before the window goes (the
        // shell calls `attach` again with the new one, or the app ends), so the handle is valid for as long as a view
        // that was made from it is alive.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

/// Puts text in the page of a view that is still being made.
#[derive(Clone, Default)]
struct Late(Rc<RefCell<Option<Rc<WebView>>>>);

impl Surface for Late {
    fn run(&mut self, script: &str) {
        if let Some(web) = &*self.0.borrow()
            && let Err(error) = web.evaluate_script(script)
        {
            log::warn!("A view's page couldn't be told something: {error}");
        }
    }
}

/// A job for the thread that answers the web view's requests for files, which may wait for the server.
type Job = Box<dyn FnOnce() + Send>;

impl Drop for Shown {
    fn drop(&mut self) {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(window) = self.window.take() {
            use gtk::prelude::*;
            // SAFETY: the window is ours alone, and nothing uses it after this.
            unsafe { window.destroy() };
        }
    }
}

/// A web view that was built, the window of its own it is in where it has one, and word that the person closed that.
type Built = (Rc<WebView>, Option<Toplevel>, Option<Receiver<()>>);

/// Builds the web view as a child of the app's window. A Wayland window can't hold a child window of another toolkit
/// (a client doesn't place its own surfaces there), so the view gets a window of its own, made as large as the screen
/// allows and shown while the app would show the view: the page it belongs to stays behind it. Closing that window is
/// going back. X11, Windows and Apple systems hold the view in place, in the app's window.
fn build_web(builder: WebViewBuilder, parent: &Parent, title: &str, wake: &Waker) -> Result<Built, String> {
    let failed = |error: wry::Error| format!("The system's web view can't open: {error}");
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if matches!(parent.0, RawWindowHandle::Wayland(_)) {
        use gtk::prelude::{ContainerExt, GtkWindowExt, WidgetExt};
        use wry::WebViewBuilderExtUnix;
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title(title);
        window.set_default_size(1280, 720);
        window.maximize();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        window.add(&content);
        let web = builder.build_gtk(&content).map_err(failed)?;
        let (told, closed) = channel();
        let wake = wake.clone();
        window.connect_delete_event(move |window, _| {
            window.hide();
            if told.send(()).is_ok() {
                wake();
            }
            gtk::glib::Propagation::Stop
        });
        return Ok((Rc::new(web), Some(window), Some(closed)));
    }
    let _ = (title, wake);
    Ok((Rc::new(builder.build_as_child(parent).map_err(failed)?), None, None))
}

/// What a web view shows.
enum Kind {
    /// A module's view, in a frame of its own, over the bridge.
    View(Box<Runtime>),
    /// A page of the server itself, which says only that the person went back.
    /// Heard from it: the person went back, focus went past an edge, or a film started or stopped.
    Page(Receiver<Event>),
}

/// A window of its own that holds a web view, where the app's window can't (a Wayland one: see [`build_web`]).
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
type Toplevel = gtk::Window;
#[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
type Toplevel = std::convert::Infallible;

/// One view on the screen.
struct Shown {
    kind: Kind,
    web: Rc<WebView>,
    /// The window the web view is in, when it is not in the app's.
    window: Option<Toplevel>,
    /// The person closed that window.
    closed: Option<Receiver<()>>,
    at: Option<Bounds>,
    visible: bool,
    /// What it is told of the controllers, when it may have them.
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pads: Option<Rc<RefCell<Heard>>>,
    /// Held so the thread ends with the view.
    _jobs: Sender<Job>,
}

/// The views that are open, by the name the app gave each.
pub struct WebHost {
    /// What the app is called.
    name: String,
    parent: Option<Parent>,
    wake: Waker,
    shown: HashMap<String, Shown>,
    /// What happened to views that is told on the next [`WebHost::pump`].
    early: Vec<(String, Event)>,
    origins: Origins,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    gtk: bool,
    /// The controllers, read once a page or view that may have them is open.
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pads: Option<Pads>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pads_tried: bool,
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    pads_due: Option<Instant>,
    #[cfg(target_os = "ios")]
    batteries_due: Option<Instant>,
}

impl WebHost {
    /// `name` is what the app is called: a view that has a window of its own shows it in the title.
    pub fn new(name: impl Into<String>, wake: Waker) -> Self {
        Self {
            name: name.into(),
            parent: None,
            wake,
            shown: HashMap::new(),
            early: Vec::new(),
            origins: Origins::here(),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            gtk: false,
            #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
            pads: None,
            #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
            pads_tried: false,
            #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
            pads_due: None,
            #[cfg(target_os = "ios")]
            batteries_due: None,
        }
    }

    /// The app's window is there, and views can be put in it. Views made for an older one are closed.
    pub fn attach(&mut self, window: RawWindowHandle) {
        if self.parent.as_ref().is_some_and(|parent| parent.0 != window) {
            self.shown.clear();
        }
        self.parent = Some(Parent(window));
    }

    /// Whether this system can show a module's view in the window it has.
    pub fn available(&self) -> bool {
        self.parent.is_some() && Self::possible(self.parent.as_ref().map(|parent| &parent.0))
    }

    /// Linux holds a child web view in an X11 window, and gives a Wayland window's views a window of their own.
    fn possible(window: Option<&RawWindowHandle>) -> bool {
        match window {
            None => false,
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            Some(handle) => {
                matches!(handle, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_) | RawWindowHandle::Wayland(_))
            }
            #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
            Some(_) => true,
        }
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.shown.contains_key(key)
    }

    /// Opens a view under a name. The web view is hidden until [`WebHost::place`] says where it goes.
    pub fn open(&mut self, key: &str, open: Open, backend: Arc<dyn Backend>) -> Result<(), String> {
        let Some(parent) = &self.parent else { return Err("There is no window to show a view in yet.".into()) };
        if !Self::possible(Some(&parent.0)) {
            return Err("This window can't hold a web view.".into());
        }
        self.close(key);
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let pads = open.gamepad.then(|| self.hear_pads());
        let Some(parent) = &self.parent else { return Err("There is no window to show a view in yet.".into()) };
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if !self.gtk {
            gtk::init().map_err(|error| format!("The system's web view can't start: {error}"))?;
            self.gtk = true;
        }
        let late = Late::default();
        let background = open.theme.surface_rgba();
        let title = format!("{} - {}", open.view, self.name);
        let runtime = Runtime::new(open, backend, Box::new(late.clone()), self.wake.clone())?;
        let files = Arc::new(runtime.files(self.origins.clone()));
        let (jobs, work) = channel::<Job>();
        std::thread::Builder::new()
            .name("witty-view-files".into())
            .spawn(move || {
                while let Ok(job) = work.recv() {
                    job();
                }
            })
            .map_err(|error| error.to_string())?;
        let listen = runtime.listener();
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let asks = pads.clone();
        let (shell, view) = (self.origins.shell.clone(), self.origins.view.clone());
        let builder = WebViewBuilder::new()
            .with_asynchronous_custom_protocol(SHELL_SCHEME.into(), serve(files.clone(), true, jobs.clone()))
            .with_asynchronous_custom_protocol(VIEW_SCHEME.into(), serve(files.clone(), false, jobs.clone()))
            .with_ipc_handler(move |request| {
                #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                if asks.as_ref().is_some_and(|pads| pads.borrow_mut().hear(request.body())) {
                    return;
                }
                listen(request.into_body());
            })
            .with_url(files.start())
            .with_visible(false)
            .with_devtools(false)
            .with_clipboard(true)
            .with_accept_first_mouse(true)
            .with_background_color(background)
            // Nothing leaves the page that holds the view, or the view's own files.
            .with_navigation_handler(move |url| {
                url.starts_with(&shell) || url.starts_with(&view) || url == "about:blank"
            })
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_download_started_handler(|_, _| false);
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let builder = match &pads {
            Some(pads) => builder.with_initialization_script_for_main_only(pads.borrow().script(), false),
            None => builder,
        };
        // A game's view is a frame inside the page that holds it: both hear of the batteries.
        #[cfg(target_os = "ios")]
        let builder = builder.with_initialization_script_for_main_only(crate::battery::POLYFILL, false);
        let (web, window, closed) = build_web(builder, parent, &title, &self.wake)?;
        *late.0.borrow_mut() = Some(web.clone());
        self.shown.insert(
            key.to_owned(),
            Shown {
                kind: Kind::View(Box::new(runtime)),
                web,
                window,
                closed,
                at: None,
                visible: false,
                #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                pads,
                _jobs: jobs,
            },
        );
        Ok(())
    }

    /// Puts a view where the app says, in points from the window's top left corner, or hides it with `None`.
    pub fn place(&mut self, key: &str, at: Option<Bounds>) {
        let Some(shown) = self.shown.get_mut(key) else { return };
        match at {
            Some(bounds) => {
                if shown.at != Some(bounds) {
                    let rect = wry::Rect {
                        position: LogicalPosition::new(f64::from(bounds.x), f64::from(bounds.y)).into(),
                        size: LogicalSize::new(f64::from(bounds.width.max(1.0)), f64::from(bounds.height.max(1.0)))
                            .into(),
                    };
                    // A view with a window of its own has all of it, wherever the page would put it.
                    if shown.window.is_none()
                        && let Err(error) = shown.web.set_bounds(rect)
                    {
                        log::warn!("A view couldn't be placed: {error}");
                    }
                    shown.at = Some(bounds);
                }
                if !shown.visible {
                    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                    if let Some(window) = &shown.window {
                        use gtk::prelude::{GtkWindowExt, WidgetExt};
                        window.show_all();
                        window.present();
                    }
                    let _ = shown.web.set_visible(true);
                    shown.visible = true;
                    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                    if let Some(pads) = &shown.pads {
                        pads.borrow_mut().show(true);
                    }
                    if let Kind::View(runtime) = &mut shown.kind {
                        runtime.visibility(true);
                    }
                }
            }
            None => {
                if shown.visible {
                    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                    if let Some(window) = &shown.window {
                        use gtk::prelude::WidgetExt;
                        window.hide();
                    }
                    let _ = shown.web.set_visible(false);
                    shown.visible = false;
                    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                    if let Some(pads) = &shown.pads {
                        // Let go before the page runs it: the page may answer at once.
                        let script = pads.borrow_mut().show(false);
                        if let Some(script) = script {
                            let _ = shown.web.evaluate_script(&script);
                        }
                        if let Some(read) = &mut self.pads {
                            read.still();
                        }
                    }
                    if let Kind::View(runtime) = &mut shown.kind {
                        runtime.visibility(false);
                    }
                }
            }
        }
    }

    /// Moves keyboard focus into the view (so its keys, and a remote's, reach it), or back to the app.
    pub fn focus(&mut self, key: &str, into: bool) {
        if let Some(shown) = self.shown.get(key) {
            let _ = if into || shown.window.is_some() { shown.web.focus() } else { shown.web.focus_parent() };
        }
    }

    /// An arrow or OK that reached the app while the view has its focus.
    pub fn nav(&mut self, key: &str, way: &str) {
        if let Some(shown) = self.shown.get(key)
            && let Err(error) = shown.web.evaluate_script(&witty_webview::nav_script(way))
        {
            log::warn!("A view couldn't be moved about: {error}");
        }
    }

    /// Reads what the views said and what the server answered; what is left is the app's to do.
    pub fn pump(&mut self, now: Instant) -> Vec<(String, Event)> {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if self.gtk {
            while gtk::events_pending() {
                gtk::main_iteration_do(false);
            }
        }
        let mut all = std::mem::take(&mut self.early);
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        self.tell_pads(now);
        #[cfg(target_os = "ios")]
        self.tell_batteries(now);
        for (key, shown) in &mut self.shown {
            // The person closed the view's own window: that is going back.
            if shown.closed.as_ref().is_some_and(|closed| closed.try_recv().is_ok()) {
                all.push((key.clone(), Event::BackKey));
            }
            match &mut shown.kind {
                Kind::View(runtime) => all.extend(runtime.pump(now).into_iter().map(|event| (key.clone(), event))),
                Kind::Page(heard) => {
                    while let Ok(said) = heard.try_recv() {
                        all.push((key.clone(), said));
                    }
                }
            }
        }
        all
    }

    /// Tells the pages and views, some of which are games, how full the batteries are, once a minute.
    #[cfg(target_os = "ios")]
    fn tell_batteries(&mut self, now: Instant) {
        if self.shown.is_empty() {
            self.batteries_due = None;
            return;
        }
        if self.batteries_due.is_some_and(|due| due > now) {
            return;
        }
        // Soon again at first: the page may not have been there to hear.
        let wait = if self.batteries_due.is_none() { 3 } else { 60 };
        self.batteries_due = Some(now + Duration::from_secs(wait));
        let Some(script) = crate::battery::told() else { return };
        for shown in self.shown.values() {
            if let Err(error) = shown.web.evaluate_script(&script) {
                log::warn!("A page couldn't be given the batteries: {error}");
            }
        }
    }

    /// What a page or view that may have the controllers is told them with. They are read from now on.
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    fn hear_pads(&mut self) -> Rc<RefCell<Heard>> {
        if !self.pads_tried {
            self.pads_tried = true;
            self.pads = Pads::new();
        }
        Rc::new(RefCell::new(Heard::new(witty_webview::runtime::unguessable())))
    }

    /// Whether something on the screen may have the controllers.
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    fn pads_wanted(&self) -> bool {
        self.shown.values().any(|shown| shown.pads.as_ref().is_some_and(|pads| pads.borrow().shown()))
    }

    /// Gives the pages and views on the screen what the controllers did, when it is time to look, and shakes the
    /// controllers as they asked.
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    fn tell_pads(&mut self, now: Instant) {
        if !self.pads_wanted() {
            self.pads_due = None;
            return;
        }
        if self.pads_due.is_some_and(|due| due > now) {
            return;
        }
        let Some(read) = &mut self.pads else { return };
        let script = read.look();
        self.pads_due = Some(now + read.interval());
        for shown in self.shown.values() {
            let Some(pads) = shown.pads.as_ref().filter(|pads| pads.borrow().shown()) else { continue };
            let changed = pads.borrow_mut().tell(&script);
            if let Some(script) = changed
                && let Err(error) = shown.web.evaluate_script(&script)
            {
                log::warn!("A page couldn't be given the controllers: {error}");
            }
            for rumble in pads.borrow_mut().asked() {
                read.shake(rumble);
            }
        }
    }

    /// When [`WebHost::pump`] has to be called again with nothing else happening.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let waiting = self
            .shown
            .values()
            .filter_map(|shown| match &shown.kind {
                Kind::View(runtime) => runtime.due(),
                Kind::Page(_) => None,
            })
            .min();
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let waiting = waiting
            .into_iter()
            .chain(self.pads.as_ref().filter(|_| self.pads_wanted()).map(|_| self.pads_due.unwrap_or(now)))
            .min();
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if self.gtk && !self.shown.is_empty() {
            return Some(waiting.map_or(now + GTK_EVERY, |due| due.min(now + GTK_EVERY)));
        }
        #[cfg(target_os = "ios")]
        let waiting = waiting.into_iter().chain(self.batteries_due).min();
        let _ = now;
        waiting
    }

    /// Asks a view whether it handled the person going back.
    pub fn ask_back(&mut self, key: &str, now: Instant) {
        match self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            // What the view answers comes out of `pump` as `Event::Back`.
            Some(Kind::View(runtime)) => drop(runtime.ask_back(now)),
            // A page of the server has no way to handle it.
            Some(Kind::Page(_)) => self.early.push((key.to_owned(), Event::Back(false))),
            None => {}
        }
    }

    pub fn control(&mut self, key: &str, what: Control, now: Instant) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            let _ = runtime.control(what, now);
        }
    }

    pub fn restyle(&mut self, theme: &witty_webview::Theme) {
        for shown in self.shown.values_mut() {
            if let Kind::View(runtime) = &mut shown.kind {
                let _ = runtime.restyle(theme.clone());
            }
        }
    }

    /// The person's settings of a view's module changed.
    pub fn settings_changed(&mut self, key: &str, values: serde_json::Map<String, serde_json::Value>) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            runtime.settings_changed(values);
        }
    }

    /// The app's answer to an `Event::Ask`.
    pub fn answer(&mut self, key: &str, id: u64, answer: Result<Reply, Problem>) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            let _ = runtime.answer(id, answer);
        }
    }

    /// Closes a view: its web view goes, and focus returns to the app.
    pub fn close(&mut self, key: &str) {
        if let Some(shown) = self.shown.remove(key) {
            #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
            if let Some(read) = self.pads.as_mut().filter(|_| shown.pads.is_some()) {
                read.still();
            }
            let _ = shown.web.focus_parent();
        }
    }

    pub fn close_all(&mut self) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        if let Some(read) = &mut self.pads {
            read.still();
        }
        self.shown.clear();
        self.early.clear();
    }

    /// Hides every view, as when the screen has no place for them.
    pub fn hide_all(&mut self) {
        let keys: Vec<String> = self.shown.keys().cloned().collect();
        for key in keys {
            self.place(&key, None);
        }
    }

    /// Gives a view another name, replacing one that has it. A view that goes on in a corner is the page's, moved.
    pub fn rename(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        self.close(to);
        if let Some(shown) = self.shown.remove(from) {
            self.shown.insert(to.to_owned(), shown);
        }
    }

    /// A page of the server itself, shown as it is (a game's page, a page only a browser draws). The sign-in goes with
    /// the first request, as a header, and not into the page: the page gets what the server gives it back (a session
    /// cookie, say), as it would in a browser the person signed in to. The page can't leave the server.
    pub fn open_page(
        &mut self,
        key: &str,
        server: &str,
        path: &str,
        bearer: &str,
        background: (u8, u8, u8, u8),
        save_to: Option<std::path::PathBuf>,
    ) -> Result<(), String> {
        let Some(parent) = &self.parent else { return Err("There is no window to show a page in yet.".into()) };
        if !Self::possible(Some(&parent.0)) {
            return Err("This window can't hold a web view.".into());
        }
        self.close(key);
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let pads = self.hear_pads();
        let Some(parent) = &self.parent else { return Err("There is no window to show a page in yet.".into()) };
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if !self.gtk {
            gtk::init().map_err(|error| format!("The system's web view can't start: {error}"))?;
            self.gtk = true;
        }
        let nonce = witty_webview::runtime::unguessable();
        let (told, heard) = channel();
        let wake = self.wake.clone();
        let origin = server.trim_end_matches('/').to_owned();
        let mut headers = wry::http::HeaderMap::new();
        let value = wry::http::HeaderValue::from_str(&format!("Bearer {bearer}"))
            .map_err(|_| "The sign-in can't be sent.".to_owned())?;
        headers.insert(wry::http::header::AUTHORIZATION, value);
        let url = format!("{origin}/{}", path.trim_start_matches('/'));
        let inside = origin.clone();
        let from = origin.clone();
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let asks = pads.clone();
        // Besides back and the edges: when a film of the page starts and stops, so that the app's bar and music can make
        // way.
        let keys = witty_webview::page::page_script(&nonce) + &witty_webview::page::media_script(&nonce);
        let builder = WebViewBuilder::new()
            .with_url_and_headers(url, headers)
            .with_initialization_script(script(keys))
            .with_ipc_handler(move |request| {
                #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                if asks.borrow_mut().hear(request.body()) {
                    return;
                }
                let Some(said) = witty_webview::page::said_by_page(&nonce, request.body()) else { return };
                if told.send(said).is_ok() {
                    wake();
                }
            })
            .with_visible(false)
            .with_devtools(false)
            .with_clipboard(true)
            .with_accept_first_mouse(true)
            .with_background_color(background)
            .with_navigation_handler(move |url| {
                url == "about:blank"
                    || url
                        .strip_prefix(&inside)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
            })
            // A link of the page that asks for a window of its own, to the web or to mail, goes to the system's program.
            .with_new_window_req_handler(|url, _| {
                open_outside(&url);
                NewWindowResponse::Deny
            })
            // The page is the server's own and can't leave it, so it may hold the mouse for a game. Camera,
            // microphone, location and the rest are refused.
            .with_permission_handler(|kind| match kind {
                PermissionKind::PointerLock => PermissionResponse::Allow,
                _ => PermissionResponse::Deny,
            })
            // A file the page offers for saving, from the server and no one else, goes to the downloads folder.
            .with_download_started_handler(move |url, path| {
                let Some(folder) = save_to.as_deref().filter(|_| url.starts_with(&from)) else { return false };
                match saved_as(folder, path) {
                    Some(to) => {
                        *path = to;
                        true
                    }
                    None => false,
                }
            });
        #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
        let builder = builder.with_initialization_script_for_main_only(pads.borrow().script(), false);
        let (web, window, closed) = build_web(builder, parent, &self.name, &self.wake)?;
        let (jobs, _) = channel::<Job>();
        self.shown.insert(
            key.to_owned(),
            Shown {
                kind: Kind::Page(heard),
                web,
                window,
                closed,
                at: None,
                visible: false,
                #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
                pads: Some(pads),
                _jobs: jobs,
            },
        );
        self.early.push((key.to_owned(), Event::Ready));
        Ok(())
    }
}

/// What goes in a page of the server before the page's own scripts: the keys that mean going back, and on an iPhone or
/// iPad the batteries.
fn script(keys: String) -> String {
    #[cfg(target_os = "ios")]
    return format!("{keys};{}", crate::battery::POLYFILL);
    #[cfg(not(target_os = "ios"))]
    keys
}

/// Where a file a page offers is put: in the folder, under the name the page gave it, and never over a file that is
/// there. `None` when it has no name to be kept under.
fn saved_as(folder: &std::path::Path, offered: &std::path::Path) -> Option<std::path::PathBuf> {
    let name = offered.file_name()?.to_str()?;
    if name.is_empty() || name.starts_with('.') {
        return None;
    }
    std::fs::create_dir_all(folder).ok()?;
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (name, String::new()),
    };
    (0..1000)
        .map(|number| if number == 0 { name.to_owned() } else { format!("{stem} ({number}){extension}") })
        .map(|file| folder.join(file))
        .find(|path| !path.exists())
}

/// Answers what the web view asks of `witty-host` (the page) or `witty-view` (the view's files) on the thread that waits
/// for the server.
fn serve(
    files: Arc<Files>,
    page: bool,
    jobs: Sender<Job>,
) -> impl Fn(wry::WebViewId<'_>, Request<Vec<u8>>, wry::RequestAsyncResponder) + Send + Sync + 'static {
    move |_, request, responder| {
        let (files, path) = (files.clone(), request.uri().path().to_owned());
        let job: Job = Box::new(move || {
            let served = if page { files.shell(&path) } else { files.file(&path) };
            responder.respond(response(served));
        });
        // A view that is closing has nothing waiting for the answer.
        drop(jobs.send(job));
    }
}

fn response(served: Served) -> Response<Vec<u8>> {
    let mut builder = Response::builder().status(served.status);
    for (name, value) in &served.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    builder.body(served.body).unwrap_or_else(|_| Response::new(Vec::new()))
}

fn open_outside(url: &str) {
    if !["https://", "http://", "mailto:"].iter().any(|kind| url.starts_with(kind)) {
        return;
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux", target_os = "freebsd"))]
    if let Err(error) = open::that_detached(url) {
        log::warn!("The link couldn't be opened: {error}");
    }
}
