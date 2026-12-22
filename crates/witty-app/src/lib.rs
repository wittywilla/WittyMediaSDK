// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Runs one module inside an app, with no server and no window of its own.
//!
//! An [`App`] starts the module and stands in for the server: one person, their files, storage, settings,
//! pictures, progress, notifications and time, all in one folder of this computer. The app that uses it
//! has the window. It opens a [`Place`] for each page, draws the scenes the renderer every app shares lays
//! out, and says what was selected; for one of the module's views it shows the address a [`Door`] gives.
//! A file opens straight from the disk with [`App::open`], with no library and nothing uploaded.
//!
//! ```no_run
//! use std::path::Path;
//! use witty_app::{App, Look, Seen, Setup};
//! use witty_screens::scene::RoughMeasure;
//!
//! # async fn show() -> Result<(), Box<dyn std::error::Error>> {
//! let app = App::start(Setup::open(Path::new("module"), None)?)?;
//! let look = Look { width: 1280.0, height: 800.0, text_scale: 1.0, ..Look::default() };
//! let place = app.visit(&app.open(Path::new("letter.txt")).await?, &look).await?;
//! // An app measures with the fonts it draws with.
//! place.draw(&look, &Seen::default(), &mut RoughMeasure, |d| println!("{:?}", d.page));
//! app.stop().await;
//! # Ok(())
//! # }
//! ```
//!
//! What only a server can do isn't on a page: a button, a row or a menu entry for it is left out.

mod absent;
mod act;
mod config;
mod core;
mod data;
mod door;
mod draw;
mod event;
mod library;
pub mod lock;
mod own;
pub mod paths;
mod place;
mod play;
mod visit;

pub use crate::{
    config::Folder,
    core::{App, Setup},
    data::{FORMAT, FileIs, Kept, KeptItem, Of, Reached, Taken, VERSION, file_is},
    door::Door,
    draw::{Drawn, Look, Moved, Picked, Seen},
    event::{Event, Events, Note},
    lock::{Lock, Refused, hand_over},
    place::{Done, Download, Place, Ticked},
    play::Play,
    visit::Shows,
};
