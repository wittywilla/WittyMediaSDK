// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyMediaServer's two module APIs, generated from their OpenAPI documents: [`host`] is what a
//! module calls on its host, and [`module`] what a host calls on a module. Each has its types, a
//! client, and the trait and router that answer it. Both travel as HTTP over a local [`socket`].
//!
//! A module uses the crate `witty`, which is built on this. A host implements
//! [`host::HostApi`], so one that drifts from the contract doesn't compile.

#[rustfmt::skip]
pub mod host;
mod grants;
#[rustfmt::skip]
pub mod module;
pub mod rt;
mod settings;
pub mod socket;
mod uploads;
pub mod wire;

pub use rt::{Caller, Operation, Problem, Timestamp};
pub use uploads::{NAME_HEADER as UPLOAD_NAME_HEADER, Upload};
