// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Runs a module inside a program with no window, opens one file straight from the disk, and writes the
//! scene of its first page as JSON.
//!
//! ```bash
//! printf 'To the sea\n\nIt was a fine day.\n' > day.letter
//! cargo run -p witty-app --example letters -- day.letter scene.json
//! ```
//!
//! Without files it makes a letter of its own and prints the scene. The module is the folder `module`
//! beside this file. So that the example is one program, this program is also the module's: an app has
//! the module's own programs in its folder, and opens it with `Setup::open`.

use std::{collections::BTreeMap, error::Error, path::PathBuf};
use witty::{
    Cx, Module, Problem,
    host::{ReadItemFileParams, ReadScanFileParams},
    module::{Describe, Described, Identified, Identify, SourceAnswer, SourceRequest},
    web::HeaderMap,
};
use witty_app::{App, Lock, Look, Seen, Setup, hand_over};
use witty_screens::PropsExt;
use witty_screens_text::Text;

/// What the app starts this program with to have the module.
const AS_MODULE: &str = "--as-the-module";
/// The most of a letter that is read, in bytes.
const MOST: usize = 256 * 1024;

type Failed = Box<dyn Error>;

// ---- The module

async fn words(r: witty::web::Response) -> Result<String, Problem> {
    let bytes = axum::body::to_bytes(r.into_body(), MOST).await.map_err(|e| Problem::mismatch(e.to_string()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Every `.letter` is one.
async fn identify(_: Cx, _: Identify) -> Result<Identified, Problem> {
    Ok(Identified { claim: true, kind: Some("letter".into()), ..Identified::default() })
}

/// Its title is its first line.
async fn describe(cx: Cx, d: Describe) -> Result<Described, Problem> {
    let q = ReadScanFileParams { library: d.library, path: d.path, range: format!("bytes=0-{}", MOST - 1) };
    let text = words(cx.host_as_module().read_scan_file(&q, HeaderMap::new()).await?).await?;
    let title = text.lines().next().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    Ok(Described { title, ..Described::default() })
}

/// The lines after it, a page at a time.
async fn lines(cx: Cx, q: SourceRequest) -> Result<SourceAnswer, Problem> {
    let item = q.params.get("item").and_then(|v| v.as_str()).ok_or_else(|| Problem::missing("item"))?;
    let read = ReadItemFileParams { range: Some(format!("bytes=0-{}", MOST - 1)), ..Default::default() };
    let text = words(cx.host().read_item_file(item, 0, &read, HeaderMap::new()).await?).await?;
    let all: Vec<&str> = text.lines().skip(1).map(str::trim).filter(|l| !l.is_empty()).collect();
    let from = q.cursor.and_then(|c| c.parse::<usize>().ok()).unwrap_or(0);
    let to = all.len().min(from + usize::try_from(q.limit.unwrap_or(50)).unwrap_or(50));
    let row = |(i, l): (usize, &&str)| {
        BTreeMap::from([("id".to_owned(), format!("line{i}").into()), ("kind".into(), "view".into()), ("title".into(), (*l).into())])
    };
    Ok(SourceAnswer {
        items: all.iter().enumerate().take(to).skip(from).map(row).collect(),
        next: (to < all.len()).then(|| to.to_string()),
        total: i64::try_from(all.len()).ok(),
        ..SourceAnswer::default()
    })
}

// ---- The app

async fn app(letter: Option<PathBuf>, out: Option<PathBuf>) -> Result<(), Failed> {
    let own = std::env::temp_dir().join("witty-app-letters");
    std::fs::create_dir_all(&own)?;
    let letter = match letter {
        Some(l) => l,
        None => {
            let l = own.join("day.letter");
            std::fs::write(&l, "To the sea\n\nIt was a fine day.\nThe boat came in at noon.\n")?;
            l
        }
    };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/letters/module");
    let checked = witty_manifest::check(&dir, None);
    let manifest = checked.manifest.ok_or("the module's manifest can't be read")?;
    let main = vec![std::env::current_exe()?.to_string_lossy().into_owned(), AS_MODULE.to_owned()];
    let setup = Setup::with(dir, manifest, checked.routes, BTreeMap::from([("main".to_owned(), main)]), BTreeMap::new(), Some(own))?;

    // One app at a time over one folder: the next one gives the first what it was to open.
    let _lock = match Lock::take(&setup.data) {
        Ok(l) => l,
        Err(_) => return Ok(hand_over(&setup.data, &[std::path::absolute(&letter)?.to_string_lossy().into_owned()])?),
    };
    let app = App::start(setup)?;
    let done = first_page(&app, &letter, out).await;
    app.stop().await;
    done
}

async fn first_page(app: &App, letter: &std::path::Path, out: Option<PathBuf>) -> Result<(), Failed> {
    let said = |p: Problem| format!("{}: {}", p.title, p.detail);
    let look = Look { width: 1280.0, height: 800.0, text_scale: 1.0, locale: "en".into(), ..Look::default() };
    let route = app.open(letter).await.map_err(said)?;
    let place = app.visit(&route, &look).await.map_err(said)?;
    let scene = place.draw(&look, &Seen::default(), &mut Text::default(), |d| serde_json::to_string_pretty(&d.page))?;
    let rows = place.document().map_or(0, |d| {
        let list = d.root.children.iter().find(|n| n.component == "List");
        list.map_or(0, |l| l.children.len().max(usize::from(l.props.object("more").is_some())))
    });
    eprintln!("{} is at {route}: \"{}\", with {rows} lines on its page", letter.display(), place.title());
    match out {
        Some(f) => std::fs::write(f, scene)?,
        None => println!("{scene}"),
    }
    Ok(())
}

fn main() -> Result<(), Failed> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == AS_MODULE) {
        let one = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let module = Module::new().identify(identify).describe(describe).source("lines", lines);
        // The host reads why it ended from its output.
        let _ = one.block_on(module.run());
        return Ok(());
    }
    let mut files = args.into_iter().map(PathBuf::from);
    tokio::runtime::Runtime::new()?.block_on(app(files.next(), files.next()))
}
