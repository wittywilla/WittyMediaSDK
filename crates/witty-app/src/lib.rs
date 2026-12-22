// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Runs one module as an app of its own, over the person's own folders and without a server.
//!
//! [`WittyHost`](witty_host::WittyHost) runs the module, [`witty_viewhost`] serves its views, and the
//! renderer every app shares lays its screens out, so they look as they do everywhere else. [`run`]
//! does all of it: one app at a time, a window of the system's web view (or the person's browser when
//! there is none), and a clean stop.
//!
//! ```no_run
//! let setup = witty_app::Setup::open(std::path::Path::new("module"), None)?;
//! witty_app::run(witty_app::Start { setup, open: vec![], browser: false })?;
//! # Ok::<(), String>(())
//! ```

mod act;
mod args;
mod config;
mod core;
mod door;
mod draw;
pub mod extras;
mod library;
pub mod lock;
mod offer;
mod own;
pub mod paths;
mod visit;
#[cfg(any(windows, target_os = "macos", feature = "window"))]
pub mod window;

use crate::lock::{Ask, Lock, Refused};
pub use crate::{
    args::{Not, Said, read as read_args},
    core::{App, Progress, Setup},
    door::Door,
    extras::Extras,
    offer::Offer,
};
use std::{path::Path, process::ExitCode, sync::OnceLock, time::Duration};
use tokio::runtime::Runtime;

/// An app to start.
#[derive(Debug)]
pub struct Start {
    /// The module.
    pub setup: Setup,
    /// What to open: places in the app, or files of this computer.
    pub open: Vec<String>,
    /// In the person's browser, not a window.
    pub browser: bool,
}

/// How long the app goes on in a browser after its last page was closed.
const LINGERS: Duration = Duration::from_secs(60);
/// How long it waits for the browser to open its first.
const WAITS: Duration = Duration::from_secs(600);

/// Asked to stop by the system: Ctrl+C, or what `kill` and a sign-out send.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let (Ok(mut term), Ok(mut hang)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup())) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
                _ = hang.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// The person chose Quit in the app.
async fn asked_to_quit(app: &App) {
    let mut news = app.0.news().1;
    loop {
        match news.recv().await {
            Ok(n) if n["type"] == "quit" && n["asked"] == true => return,
            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        }
    }
}

/// Waits until nobody has the app open in a browser any more.
async fn nobody_looks(door: &Door) {
    let mut pages = door.pages();
    let mut seen = false;
    loop {
        let open = *pages.borrow_and_update() > 0;
        seen |= open;
        if open {
            if pages.changed().await.is_err() {
                return;
            }
        } else if tokio::time::timeout(if seen { LINGERS } else { WAITS }, pages.changed()).await.is_err() {
            return;
        }
    }
}

/// Runs an app until it is closed. Call it on the program's first thread, as a window needs it, and
/// outside any runtime. When the app runs already over the same data, that one is given what this one
/// was asked to open, and this one is done.
pub fn run(s: Start) -> Result<(), String> {
    let data = s.setup.data.clone();
    let open: Vec<String> = s.open.iter().map(|w| whole_path(w)).collect();
    let lock = match Lock::take(&data) {
        Ok(l) => l,
        Err(Refused::Running) => return lock::hand_over(&data, &Ask { open }),
        Err(Refused::Io(e)) => return Err(format!("The app can't keep its things in {}: {e}", data.display())),
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("witty-app")
        .build()
        .map_err(|e| format!("The app couldn't start: {e}"))?;
    let app = {
        let _in = rt.enter();
        App::start(s.setup)?
    };
    let done = shown(&rt, &app, &lock, open, s.browser);
    // Whatever ended it, the module stops and what it keeps is written before the program ends.
    rt.block_on(app.stop());
    drop(lock);
    rt.shutdown_timeout(Duration::from_secs(5));
    done
}

/// A file as another start of the app finds it, whatever folder that one runs in.
fn whole_path(what: &str) -> String {
    let there = Path::new(what);
    if there.is_file() {
        config::whole(there).map_or_else(|_| what.to_owned(), |p| p.to_string_lossy().into_owned())
    } else {
        what.to_owned()
    }
}

fn shown(rt: &Runtime, app: &App, lock: &Lock, open: Vec<String>, browser: bool) -> Result<(), String> {
    /// How the app is brought to the front: its window, or once more in the browser.
    type Front = Box<dyn Fn() + Send + Sync>;
    let front: std::sync::Arc<OnceLock<Front>> = std::sync::Arc::default();
    let show = {
        let front = front.clone();
        move || {
            if let Some(f) = front.get() {
                f();
            }
        }
    };
    let door = rt.block_on(Door::open(app, show)).map_err(|e| format!("The app couldn't open its own page: {e}"))?;
    lock.tell(&door.told()).map_err(|e| format!("The app can't write in its folder: {e}"))?;
    {
        let _in = rt.enter();
        app.open(&open);
    }
    #[cfg(any(windows, target_os = "macos", feature = "window"))]
    if !browser {
        match in_window(rt, app, &door, &front) {
            Ok(()) => return Ok(()),
            // No web view on this computer, or no screen of its own: a browser does as well.
            Err(why) => eprintln!("{} opens in your browser, as there is no window: {why}", app.name()),
        }
    }
    let _ = browser;
    let again = door.clone();
    let _ = front.set(Box::new(move || drop(open::that_detached(again.address()))));
    let url = door.address();
    if open::that_detached(&url).is_err() {
        // Someone with no browser on this screen can still open it, once.
        println!("Open this address in a browser on this computer: {url}");
    }
    rt.block_on(async {
        tokio::select! {
            () = asked_to_stop() => {}
            () = asked_to_quit(app) => {}
            () = nobody_looks(&door) => {}
        }
    });
    Ok(())
}

#[cfg(any(windows, target_os = "macos", feature = "window"))]
fn in_window(rt: &Runtime, app: &App, door: &Door, front: &OnceLock<Box<dyn Fn() + Send + Sync>>) -> Result<(), String> {
    let setup = &app.0.setup;
    let icon = setup.extras.picture(&setup.dir, &setup.manifest.icon);
    let (own, address) = (door.clone(), door.address());
    let (opener, inside) = (app.clone(), rt.handle().clone());
    let opening = window::Opening {
        title: app.name(),
        id: &setup.extras.id(&setup.manifest.id),
        icon: icon.as_deref(),
        data: &setup.data.join("webview"),
        shows: window::Shows::App(&address),
        own: Box::new(move |url| own.is_own(url)),
        open: Box::new(move |files| {
            let _in = inside.enter();
            opener.open(&files);
        }),
    };
    window::run(opening, |handle| {
        let (h, app) = (handle.clone(), app.clone());
        rt.spawn(async move {
            tokio::select! {
                () = asked_to_stop() => {}
                () = asked_to_quit(&app) => {}
            }
            h.quit();
        });
        let _ = front.set(Box::new(move || handle.show()));
    })
}

/// Says why an app couldn't start to someone who may have no terminal: in a window when there can be
/// one, and always on the error output. `name` is what the app is called.
pub fn sorry(name: &str, why: &str) {
    eprintln!("{why}");
    #[cfg(any(windows, target_os = "macos", feature = "window"))]
    {
        let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let html = format!(
            "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"color-scheme\" content=\"light dark\"><title>{0}</title>\
             <body style=\"font:16px/1.5 system-ui,sans-serif;margin:48px;max-width:60ch;overflow-wrap:anywhere\"><h1 style=\"font-size:22px\">{0} couldn’t start</h1><p style=\"white-space:pre-wrap\">{1}</p>",
            safe(name),
            safe(why)
        );
        let _ = window::run(
            window::Opening {
                title: name,
                id: "app.witty.sorry",
                icon: None,
                data: &std::env::temp_dir().join("witty-app-sorry"),
                shows: window::Shows::Words(&html),
                own: Box::new(|_| false),
                open: Box::new(|_| ()),
            },
            |_| (),
        );
    }
    #[cfg(not(any(windows, target_os = "macos", feature = "window")))]
    let _ = name;
}

/// On Linux the program people start needs nothing of the system. The one with the window links the
/// system's web view, so it is in `window/`, and takes over when it can run here.
#[cfg(all(target_os = "linux", not(feature = "window")))]
fn windowed(args: &[std::ffi::OsString], exe: &Path) {
    use std::{
        os::unix::process::CommandExt,
        process::{Command, Stdio},
    };
    let screen = ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name()) else { return };
    let other = dir.join("window").join(name);
    if !screen || !other.is_file() {
        return;
    }
    // It doesn't get as far as its version when a library it links isn't there.
    let runs = Command::new(&other).arg("--version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if runs.is_ok_and(|s| s.success()) {
        let why = Command::new(&other).args(args.iter().skip(1)).exec(); // only comes back when it failed
        eprintln!("{}: {why}", other.display());
    }
}

/// The whole program of a packed app: the module beside it, run as its arguments say.
pub fn program() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    let exe = std::env::current_exe().and_then(|e| config::whole(&e)).unwrap_or_default();
    let called = exe.file_stem().map_or_else(|| "The app".to_owned(), |n| n.to_string_lossy().into_owned());
    let said = match read_args(&args, &exe) {
        Ok(s) => s,
        Err(Not::Clap(e)) => {
            let _ = e.print();
            return ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(2));
        }
        Err(Not::Module(why)) => {
            sorry(&called, &why);
            return ExitCode::FAILURE;
        }
    };
    #[cfg(all(target_os = "linux", not(feature = "window")))]
    if !said.browser && said.menu.is_none() {
        windowed(&args, &exe);
    }
    let done = Setup::open(&said.module, said.data).and_then(|setup| match said.menu {
        Some(add) => menu(&setup, add),
        None => run(Start { setup, open: said.open, browser: said.browser }),
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            sorry(&called, &why);
            ExitCode::FAILURE
        }
    }
}

/// `--install` and `--uninstall`.
fn menu(setup: &Setup, add: bool) -> Result<(), String> {
    let name = setup.name();
    let Some(o) = Offer::of(setup) else {
        println!("Nothing to do: this system finds {name} by itself.");
        return Ok(());
    };
    let done = if add { o.add() } else { o.remove() };
    done.map_err(|e| format!("Your menu couldn't be changed: {e}"))?;
    println!("{name} is {} your menu.", if add { "in" } else { "out of" });
    Ok(())
}
