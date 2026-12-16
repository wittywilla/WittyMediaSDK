// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `witty screens`: the commands, as the `witty` program takes them.

use crate::{
    codes, conform,
    draw::{FRAMES, Options, State, draw, frame, mock},
    editor, generate, lint, open, reference, svg,
};
use clap::{Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
};
use witty_diag::{Diagnostic, Report, Severity};
use witty_screens::{
    Stage,
    canned::Case,
    scene::{Theme, View, Window},
    to_readable,
};

/// A device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[allow(missing_docs)]
pub enum Device {
    Phone,
    Tablet,
    Tv,
    Desktop,
}

/// What the sample data is like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[allow(missing_docs)]
pub enum Sample {
    Full,
    Empty,
    Error,
    Long,
}

/// The commands of `witty screens`.
#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Say whether a server would take a module's screens
    Check {
        /// The file: a module's screens, a page or a document. The first of the module's `ui.documents` when left out
        #[arg()]
        file: Option<PathBuf>,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
    },
    /// Draw every page on every device, and say what isn't good: accessibility, focus, weight
    Lint {
        /// The file. The first of the module's `ui.documents` when left out
        #[arg()]
        file: Option<PathBuf>,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
    },
    /// Edit pages in the browser, with live previews on a phone, tablet, television and desktop
    Edit {
        /// The file. The first of the module's `ui.documents` when left out
        #[arg()]
        file: Option<PathBuf>,
        /// The port, or 0 for any free one
        #[arg(short, long, default_value_t = 0)]
        port: u16,
    },
    /// Write a picture (SVG) of a page, or with --json its scene
    Draw {
        /// The file, or a conformance case. The first of the module's `ui.documents` when left out
        #[arg()]
        file: Option<PathBuf>,
        /// Which page; the first when left out
        #[arg(long, default_value = "")]
        page: String,
        /// On which device
        #[arg(long, value_enum, default_value = "desktop")]
        device: Device,
        /// With which sample data
        #[arg(long, value_enum, default_value = "full")]
        state: Sample,
        /// Where to write it; standard output when left out
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Write a picture (SVG) of a golden frame: a look's frame with a page inside, or with --json its scene
    Frame {
        /// The frame case, such as schemas/sdui/9/frames/classic-desktop.json
        #[arg()]
        file: PathBuf,
        /// Where to write it; standard output when left out
        #[arg(short, long)]
        out: Option<PathBuf>,
    },
    /// Run the conformance cases, and say what the dearest page costs
    Test {
        /// The folder with the cases
        #[arg(long, default_value = "schemas/sdui/9")]
        cases: PathBuf,
        /// Check another renderer: the folder with the layout it wrote for each case
        #[arg(long)]
        layouts: Option<PathBuf>,
        /// Write what comes out as what is right
        #[arg(long, conflicts_with = "layouts")]
        bless: bool,
    },
    /// Make the schemas, TypeScript types and reference pages from the Rust types and the catalogue
    Gen {
        /// Change nothing; fail when one is out of date
        #[arg(long)]
        check: bool,
    },
    /// Show the reference of a component, card style, data source, action or problem code
    Docs {
        /// Its name, such as Shelf or SD2001; everything there is when left out
        name: Option<String>,
    },
}

/// Runs a command in a folder. It ends with 0 when all is well, 1 when something is wrong with
/// the files, and 2 for a mistake in the command.
pub async fn run(command: Command, dir: &Path, as_json: bool) -> ExitCode {
    let report = |tool: &str, found: Vec<Diagnostic>, strict: bool| {
        let r = Report::new(tool, found, strict);
        if as_json {
            println!("{}", json!(r));
        } else {
            println!("{r}");
        }
        ExitCode::from(u8::from(!r.ok))
    };
    let name = |file: &Option<PathBuf>| file.as_ref().map_or_else(|| screens_file(dir), |f| f.to_string_lossy().replace('\\', "/"));
    let mistake = |why: String| {
        eprintln!("{why}");
        ExitCode::from(2)
    };
    match command {
        Command::Check { file, strict } => report("screens check", crate::check(dir, &name(&file)), strict),
        Command::Lint { file, strict } => report("screens lint", lint(dir, &name(&file)), strict),
        Command::Edit { file, port } => match editor::serve(dir, &name(&file), port).await {
            Ok(server) => {
                if as_json {
                    println!("{}", json!({"url": server.url}));
                } else {
                    println!("Edit the screens at {}\nPress Ctrl+C to stop.", server.url);
                }
                let _ = tokio::signal::ctrl_c().await;
                ExitCode::SUCCESS
            }
            Err(e) => mistake(format!("The editor can't start: {e}")),
        },
        Command::Draw { file, page, device, state, out } => match picture(dir, &name(&file), &page, device, state, as_json) {
            Err(found) => report("screens draw", found, false),
            Ok(text) => match out.map(|o| (std::fs::write(dir.join(&o), &text), o)) {
                None => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                Some((Ok(()), _)) => ExitCode::SUCCESS,
                Some((Err(e), o)) => mistake(format!("{} can't be written: {e}", o.display())),
            },
        },
        Command::Frame { file, out } => {
            let at = dir.join(&file);
            let case = std::fs::read_to_string(&at)
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::from_str::<witty_screens::canned::FrameCase>(&t).map_err(|e| e.to_string()));
            let case = match case {
                Ok(c) => c,
                Err(e) => return mistake(format!("{} isn't a frame case: {e}", file.display())),
            };
            // The frames are in <folder>/frames, and the pages they show in <folder>/cases.
            let root = at.parent().and_then(Path::parent).unwrap_or(dir);
            let text = if as_json {
                let mut m = witty_screens::scene::RoughMeasure;
                case.document(root).map(|doc| {
                    let (menu, shell, window) = (case.menu(), case.shell(), case.window());
                    let f = witty_screens::Frame::new(&menu, &shell, &window, &Theme::sample(), &case.server, &mut m);
                    to_readable(&serde_json::to_value(f.scene(&case.state, doc.as_ref(), &mut m)).unwrap_or(Value::Null))
                })
            } else {
                crate::frames::picture(root, &case)
            };
            match text {
                Err(e) => mistake(format!("It can't be drawn: {e}")),
                Ok(text) => match out {
                    None => {
                        println!("{text}");
                        ExitCode::SUCCESS
                    }
                    Some(o) => match std::fs::write(dir.join(&o), &text) {
                        Ok(()) => ExitCode::SUCCESS,
                        Err(e) => mistake(format!("{} can't be written: {e}", o.display())),
                    },
                },
            }
        }
        Command::Test { cases, layouts, bless } => {
            let dir = dir.join(cases);
            let ran = match &layouts {
                Some(l) => conform::compare(&dir, l),
                None => conform::run(&dir, bless),
            };
            match ran {
                Ok(all) => {
                    if as_json {
                        println!("{}", json!({"cases": all}));
                        return ExitCode::from(u8::from(all.iter().any(|o| !o.problems.is_empty())));
                    }
                    let passed = all.iter().filter(|o| o.problems.is_empty()).count();
                    println!("{passed} of {} cases pass", all.len());
                    if layouts.is_none() {
                        costs(&all);
                    }
                    report("screens test", all.into_iter().flat_map(|o| o.problems).collect(), false)
                }
                Err(e) => mistake(format!("The cases in {} can't be read: {e}", dir.display())),
            }
        }
        Command::Gen { check } => match generate::sync(dir, !check) {
            Ok(stale) => {
                stale.iter().for_each(|f| println!("{} {f}", if check { "out of date:" } else { "wrote" }));
                ExitCode::from(u8::from(check && !stale.is_empty()))
            }
            Err(e) => mistake(format!("The files can't be written: {e}")),
        },
        Command::Docs { name } => match reference::about(name.as_deref()) {
            Some(text) => {
                println!("{text}");
                ExitCode::SUCCESS
            }
            None => mistake(format!("There is nothing called {:?}. Run `witty screens docs` for every name.", name.unwrap_or_default())),
        },
    }
}

/// What the dearest case costs. A debug build's times say nothing.
fn costs(all: &[conform::Outcome]) {
    type Part = (&'static str, &'static str, fn(&conform::Cost) -> u128);
    let parts: [Part; 4] = [
        ("largest document", "bytes", |c| c.bytes as u128),
        ("slowest to render", "µs", |c| c.render),
        ("slowest to read", "µs", |c| c.read),
        ("slowest to lay out", "µs", |c| c.scene),
    ];
    for (what, unit, cost) in parts {
        if let Some(o) = all.iter().max_by_key(|o| cost(&o.cost)) {
            println!("  {what}: {} {unit} ({})", cost(&o.cost), o.id);
        }
    }
    if cfg!(debug_assertions) {
        println!("  (a debug build: the times are many times those of a release)");
    }
}

fn picture(dir: &Path, file: &str, page: &str, device: Device, state: Sample, scene_json: bool) -> Result<String, Vec<Diagnostic>> {
    let on = frame(match device {
        Device::Phone => "phone",
        Device::Tablet => "tablet",
        Device::Tv => "tv",
        Device::Desktop => "desktop",
    })
    .unwrap_or(FRAMES[3]);
    let failed = |why: String| vec![Diagnostic::new(&codes::RENDER, why).at(file, "")];
    let case = std::fs::read_to_string(dir.join(file)).ok().and_then(|t| serde_json::from_str::<Case>(&t).ok());
    let (doc, window) = if let Some(case) = case {
        let form = case.input.request.form_factor.clone();
        let doc = case.input.run().map_err(|e| failed(format!("It can't be drawn: {e}.")))?.document;
        let on = frame(if form == "web" { "desktop" } else { &form }).unwrap_or(on);
        (doc.ok_or_else(|| failed("The case has no page: what it is about isn't there.".into()))?, on.window())
    } else {
        let (f, found) = open(dir, file);
        let f = f.filter(|_| found.iter().all(|d| d.severity != Severity::Error)).ok_or(found)?;
        let m = mock(dir, file).map_err(failed)?;
        let o = Options {
            state: match state {
                Sample::Full => State::Full,
                Sample::Empty => State::Empty,
                Sample::Error => State::Error,
                Sample::Long => State::Long,
            },
            ..Options::default()
        };
        let p = f.page(page).ok_or_else(|| failed(format!("There is no page {page:?} in it.")))?;
        (draw(&f, &p, on, &o, m.as_ref()).map_err(|e| failed(format!("It can't be drawn: {e}.")))?, on.window())
    };
    // The whole page is in the picture, so the window is as high as the page.
    // The apps' own letters, so lines break where they do in the apps.
    let mut text = crate::Measure::default();
    let stage = Stage::new(&doc, &window, &Theme::sample(), &mut text);
    let height = stage.height.max(window.height);
    let mut scene = stage.scene(&View::default(), &mut text);
    let mut at = window.height;
    while at < height {
        // Each further window adds what the ones before it didn't reach.
        let more = stage.scene(&View { page: at, ..View::default() }, &mut text);
        let before = scene.scrollers.len();
        let seen: std::collections::HashSet<&str> = scene.pieces.iter().map(|p| p.node).collect();
        scene.pieces.extend(more.pieces.into_iter().filter(|p| !seen.contains(p.node)).map(|mut p| {
            p.scroller = p.scroller.map(|s| s + before);
            p
        }));
        scene.scrollers.extend(more.scrollers);
        at += window.height;
    }
    if scene_json {
        return Ok(to_readable(&serde_json::to_value(&scene).unwrap_or(Value::Null)));
    }
    scene.pieces.retain(|p| p.when == witty_screens::scene::When::Always);
    let Window { width, .. } = window;
    Ok(svg::svg("page", &scene, &View::default(), width, height, false, &mut text))
}

/// The module's screens file: the first of `ui.documents` in its witty.json, else screens.json.
pub fn screens_file(dir: &Path) -> String {
    let manifest = std::fs::read_to_string(dir.join("witty.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    manifest.as_ref().and_then(|m| m["ui"]["documents"][0].as_str()).unwrap_or(witty_screens::MODULE_FILE).to_owned()
}
