// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `witty app`: runs the module as an app has it, for whoever makes the module, and shows it in the
//! browser. It isn't the app people get: that one has its own window, and its own repository.

use crate::{Done, say};
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};
use witty_app::{App, Door, Event, Lock, Refused, Setup};
use witty_engine::project;

/// How long it goes on after its last page was closed.
const LINGERS: Duration = Duration::from_secs(60);
/// How long it waits for the browser to open the first.
const WAITS: Duration = Duration::from_secs(600);

fn failed(text: String) -> Done {
    Done { json: json!({"error": text}), text, code: 3 }
}

/// Opens an address in the browser, or says it when there is none.
fn browse(url: &str) {
    if open::that_detached(url).is_err() {
        eprintln!("Open this address in a browser on this computer: {url}");
    }
}

/// Asked to stop: Ctrl+C, or what `kill` and a sign-out send.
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

/// Waits until nobody has it open any more.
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

/// Builds the module and runs it until it is closed. With `quiet` the address is only printed.
pub async fn run(dir: &Path, open: Vec<String>, data: Option<PathBuf>, release: bool, quiet: bool) -> Result<Done, Done> {
    let project = project::open(dir)?;
    let programs = project.programs(release, &mut say)?;
    let (processes, own): (BTreeMap<_, _>, BTreeMap<_, _>) =
        programs.into_iter().partition(|(n, _)| project.manifest.processes.contains_key(n));
    let commands = processes.into_iter().map(|(n, p)| (n, vec![p.to_string_lossy().into_owned()])).collect();
    let whole = |p: &Path| std::path::absolute(p).map_err(|e| failed(format!("{}: {e}", p.display())));
    let data = data.map(|d| whole(&d)).transpose()?;
    let setup = Setup::with(whole(&project.dir)?, project.manifest, project.routes, commands, own, data).map_err(failed)?;
    let at = setup.data.clone();
    // The one that runs may have been started in another folder.
    let open: Vec<String> = open
        .into_iter()
        .map(|w| match std::path::absolute(&w) {
            Ok(f) if f.is_file() => f.to_string_lossy().into_owned(),
            _ => w,
        })
        .collect();
    let mut lock = match Lock::take(&at) {
        Ok(l) => l,
        Err(Refused::Running) => {
            let done = tokio::task::spawn_blocking(move || witty_app::hand_over(&at, &open)).await;
            done.map_err(|e| failed(e.to_string()))?.map_err(failed)?;
            return Ok(Done::ok(json!({"running": true}), "It is running already, and opens there."));
        }
        Err(Refused::Io(e)) => return Err(failed(format!("The app can't keep its things in {}: {e}", at.display()))),
    };
    say(&format!("{} keeps its things in {}", setup.name, at.display()));
    let app = App::start(setup).map_err(failed)?;
    let shown = show(&app, &mut lock, open, quiet).await;
    // Whatever ended it, the module stops and what it keeps is written before the program ends.
    app.stop().await;
    shown?;
    Ok(Done::ok(json!({ "data": at }), "The app is closed."))
}

/// Opens what was asked for in the page, once there is one to open it.
async fn hand(door: &Door, app: &App, open: Vec<String>) {
    let mut pages = door.pages();
    while *pages.borrow_and_update() == 0 && pages.changed().await.is_ok() {}
    app.hand(open);
}

async fn show(app: &App, lock: &mut Lock, open: Vec<String>, quiet: bool) -> Result<(), Done> {
    let mut events = app.events();
    let door = Door::open(app, browse).await.map_err(|e| failed(format!("The app couldn't open its own page: {e}")))?;
    let (again, asked, rt) = (door.clone(), app.clone(), tokio::runtime::Handle::current());
    lock.listen(move |open| {
        browse(&again.address());
        let (door, app) = (again.clone(), asked.clone());
        rt.spawn(async move { hand(&door, &app, open).await });
    })
    .map_err(|e| failed(format!("The app can't write in its folder: {e}")))?;
    let url = door.address();
    if quiet {
        say(&format!("Open this address once in a browser on this computer: {url}"));
    } else {
        browse(&url);
    }
    let first = async {
        hand(&door, app, open).await;
        std::future::pending::<()>().await
    };
    let quit = async {
        while let Some(e) = events.next().await {
            if e == (Event::Quit { asked: true }) {
                return;
            }
        }
    };
    tokio::select! {
        () = asked_to_stop() => {}
        () = quit => {}
        () = nobody_looks(&door) => {}
        () = first => {}
    }
    Ok(())
}
