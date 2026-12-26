// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyMediaServer's server-driven UI.
//!
//! An administrator or a module writes a [`Page`]: sections, each a component of the
//! [`catalogue`], most of them filled from a data source. [`render()`] turns it into a
//! [`Document`] for one profile on one device: a tree of [`Node`]s that says what to draw, in
//! what order focus goes and what each thing does. Every app draws that tree the same way, and
//! [`normalise()`] says, without pixels, what "the same" is.
//!
//! The crate does no input or output and knows no module: data comes through a [`Resolver`], and
//! modules bring their own components, sources and commands as a [`ModuleSet`].

#![cfg_attr(not(feature = "tools"), allow(dead_code, unused_imports))]

#[macro_use]
mod wire;
#[cfg(feature = "tools")]
pub mod canned;
mod cards;
pub mod catalogue;
mod condition;
mod controls;
mod diff;
mod experience;
mod focus;
#[cfg(feature = "scene")]
mod frame;
#[cfg(feature = "scene")]
pub mod guide;
mod keys;
pub mod launch;
mod layout;
mod live;
mod look;
mod looks;
mod model;
mod module;
mod nav;
#[cfg(any(feature = "tools", feature = "scene"))]
mod normalise;
mod play;
mod props;
mod render;
mod route;
mod rules;
#[cfg(feature = "scene")]
pub mod scene;
mod settings;
mod settings_menu;
#[cfg(feature = "scene")]
mod stage;
mod summary;
pub mod themes;
mod topshelf;
mod tvlevels;
mod tvlook;
#[cfg(feature = "tools")]
mod validate;
pub mod words;
mod world;

pub use cards::{format_runtime, remaining};
pub use condition::evaluate;
pub use controls::{enabled, form_values, shown, value_of};
pub use diff::{DiffError, Patch, PatchOp, apply, diff, etag};
pub use experience::{Experience, Placement, Region, RegionPlacements, Shell, merge_placements, shell_for};
pub use focus::focusable;
#[cfg(feature = "scene")]
pub use frame::{
    CornerAt, Frame, FrameCorner, FrameState, LOGO, NameColour, NameHue, NamePart, NameRun, NormalisedEntry, NormalisedFrame,
    NormalisedPart, ServerName,
};
pub use keys::{GuideGo, GuideMove, Held, PAGE_KEYS, key_cap, letter_key};
pub use layout::*;
pub use live::{Again, Rereads};
pub use look::*;
pub use looks::{Elevation, Loading, Motion, elevation, loading, motion};
pub use model::*;
pub use module::*;
pub use nav::*;
#[cfg(any(feature = "tools", feature = "scene"))]
pub use normalise::{Element, Normalised, NormalisedFocus, NormalisedPage, normalise, plain_text};
pub use play::{NOW_PLAYING_SEC, PlayRef, Queued, RENEW_BEFORE_SEC, Stream};
pub use props::{Props, PropsExt};
pub use render::{
    Each, RenderContext, RenderError, Resolver, SectionItems, SourceError, SourceRequest, SourceResult, render, render_section,
};
pub use route::{Found, RouteSpec};
pub use rules::*;
pub use settings::*;
pub use settings_menu::*;
#[cfg(feature = "scene")]
pub use stage::{DockScene, Stage, letter_of, side_dock_width};
pub use summary::*;
pub use topshelf::*;
pub use tvlevels::*;
pub use tvlook::{TV_LOOKS, tv_look};
#[cfg(feature = "tools")]
pub use validate::*;
pub use wire::to_readable;
pub use words::{Words, fill as fill_word, language, word};
pub use world::*;

/// The version of SDUI: of the schemas, the catalogue and every document. It is the only one: a
/// server and an app work together when it is the same on both.
pub const VERSION: u32 = 9;
