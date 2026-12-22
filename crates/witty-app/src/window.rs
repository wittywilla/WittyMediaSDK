// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The window: the system's own web view (WebView2 on Windows, WKWebView on macOS, WebKitGTK on Linux)
//! by wry, in a window by tao. The app brings no browser, and the window uses nothing while nothing
//! happens, as its loop waits for an event.

use std::path::Path;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    platform::run_return::EventLoopExtRunReturn,
    window::{Icon, WindowBuilder},
};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

/// What the window is told besides what the system says.
#[derive(Debug, Clone)]
enum Told {
    /// Close, and return.
    Quit,
    /// Come to the front.
    Show,
}

/// A way to reach the window from elsewhere.
#[derive(Debug, Clone)]
pub struct Handle(EventLoopProxy<Told>);

impl Handle {
    /// Closes it, which ends [`run`].
    pub fn quit(&self) {
        let _ = self.0.send_event(Told::Quit); // it may be gone already
    }

    /// Brings it to the front.
    pub fn show(&self) {
        let _ = self.0.send_event(Told::Show);
    }
}

/// What the window shows.
#[derive(Debug, Clone, Copy)]
pub enum Shows<'a> {
    /// The app, at its one-time address.
    App(&'a str),
    /// A page of its own: why the app couldn't start.
    Words(&'a str),
}

/// A window to open.
pub struct Opening<'a> {
    /// What it is called.
    pub title: &'a str,
    /// The app's identifier.
    pub id: &'a str,
    /// Its icon: a PNG.
    pub icon: Option<&'a Path>,
    /// Where the web view keeps its own files.
    pub data: &'a Path,
    /// What it shows.
    pub shows: Shows<'a>,
    /// Which addresses are the app's. Any other opens in the person's browser.
    pub own: Box<dyn Fn(&str) -> bool>,
    /// Files the system asks the app to open while it runs, as macOS does.
    pub open: Box<dyn Fn(Vec<String>)>,
}

/// Whether there is a screen to open a window on.
pub fn possible() -> bool {
    !cfg!(all(unix, not(target_os = "macos")))
        || ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()))
}

fn icon(file: &Path) -> Option<Icon> {
    let mut d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).ok()?));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let mut out = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut out).ok()?;
    out.truncate(i.buffer_size());
    let rgba = match i.color_type {
        png::ColorType::Rgba => out,
        png::ColorType::GrayscaleAlpha => out.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Icon::from_rgba(rgba, i.width, i.height).ok()
}

/// The menu a Mac app has: without it Copy, Paste and Quit have no keys.
#[cfg(target_os = "macos")]
fn menu(title: &str, quit: EventLoopProxy<Told>) -> Result<muda::Menu, muda::Error> {
    use muda::{
        Menu, MenuEvent, MenuItem, PredefinedMenuItem as Item, Submenu,
        accelerator::{Accelerator, Code, Modifiers},
    };
    let end = MenuItem::with_id("quit", format!("Quit {title}"), true, Some(Accelerator::new(Modifiers::META, Code::KeyQ)));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id() == "quit" {
            let _ = quit.send_event(Told::Quit);
        }
    })));
    let own =
        Submenu::with_items(title, true, &[&Item::hide(None), &Item::hide_others(None), &Item::show_all(None), &Item::separator(), &end])?;
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &Item::undo(None),
            &Item::redo(None),
            &Item::separator(),
            &Item::cut(None),
            &Item::copy(None),
            &Item::paste(None),
            &Item::select_all(None),
        ],
    )?;
    let window = Submenu::with_items("Window", true, &[&Item::minimize(None), &Item::fullscreen(None), &Item::close_window(None)])?;
    let all = Menu::with_items(&[&own, &edit, &window])?;
    all.init_for_nsapp();
    Ok(all)
}

/// Where a file the page saves goes: the person's downloads, under a name nothing has yet.
fn download(name: &Path) -> Option<std::path::PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from)?;
    let xdg = std::env::var_os("XDG_DOWNLOAD_DIR").map(std::path::PathBuf::from).filter(|p| p.is_absolute());
    let dir = xdg.unwrap_or_else(|| home.join("Downloads"));
    std::fs::create_dir_all(&dir).ok()?;
    let name = crate::paths::file_name(&name.file_name().map_or_else(|| "download".into(), |n| n.to_string_lossy().into_owned()));
    let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
    let numbered = |n: u32| if n == 1 { name.clone() } else { format!("{stem} ({n}){end}") };
    (1..10_000).map(|n| dir.join(numbered(n))).find(|p| !p.exists())
}

/// Opens the window and returns when it is closed. It has to be called on the program's first thread.
/// `ready` is given a way to reach the window before it shows. An error says why there is no window,
/// and the app can then open in a browser.
pub fn run(o: Opening<'_>, ready: impl FnOnce(Handle)) -> Result<(), String> {
    if !possible() {
        return Err("there is no screen to open a window on".into());
    }
    let mut builder = EventLoopBuilder::<Told>::with_user_event();
    #[cfg(target_os = "linux")]
    tao::platform::unix::EventLoopBuilderExtUnix::with_app_id(&mut builder, o.id);
    let mut events = builder.build();
    let proxy = events.create_proxy();
    #[cfg(target_os = "macos")]
    let _menu = menu(o.title, proxy.clone()).map_err(|e| e.to_string())?;
    let window = WindowBuilder::new()
        .with_title(o.title)
        .with_window_icon(o.icon.and_then(icon))
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(360.0, 320.0))
        .build(&events)
        .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(o.data).map_err(|e| e.to_string())?;
    let mut context = WebContext::new(Some(o.data.to_path_buf()));
    let own = o.own;
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_autoplay(true)
        .with_clipboard(true)
        .with_devtools(cfg!(debug_assertions))
        .with_navigation_handler(move |url| {
            // The window is the app's: another address goes to the person's own browser.
            let stays = own(&url) || ["about:", "blob:", "data:"].iter().any(|p| url.starts_with(p));
            if !stays {
                let _ = crate::door::web(&url);
            }
            stays
        })
        .with_new_window_req_handler(|url, _| {
            let _ = crate::door::web(&url);
            NewWindowResponse::Deny
        })
        .with_download_started_handler(|_, to| match download(to) {
            Some(file) => {
                *to = file;
                true
            }
            None => false,
        });
    let builder = match o.shows {
        Shows::App(url) => builder.with_url(url),
        Shows::Words(html) => builder.with_html(html),
    };
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or("the window has no room for the page")?;
        builder.build_gtk(vbox).map_err(|e| e.to_string())?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window).map_err(|e| e.to_string())?;
    let _ = webview.focus(); // the page takes keys from the start; a click does it too
    ready(Handle(proxy));
    let open = o.open;
    events.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } | Event::UserEvent(Told::Quit) => *flow = ControlFlow::Exit,
            Event::UserEvent(Told::Show) | Event::Reopen { .. } => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::Opened { urls } => {
                open(urls.iter().filter_map(|u| u.to_file_path().ok()).map(|p| p.to_string_lossy().into_owned()).collect());
            }
            _ => {}
        }
    });
    drop(webview);
    Ok(())
}
