// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Rust of the media server's own contract: its types with their checks, the typed client for
//! apps, the server's traits and router, and the same contract as one TypeScript file.
//!
//! The contract is read by [`Doc::load_contract`]. On top of that it is held to rules
//! the module API's documents don't follow: one tag and `x-witty-auth` on each operation, the
//! shared problem answer as the `default` response, one value in each query parameter, and only
//! the keywords this generator turns into code. Whatever breaks them is refused by name.

mod emit;
mod model;
mod typescript;

use model::Api;
use witty_doc::Doc;

/// The types: a struct or enum for every schema, and a struct for every operation's query.
pub fn types(d: &Doc) -> Result<String, String> {
    emit::types(&Api::from_doc(d)?)
}

/// The typed client, over a transport it's given.
pub fn calls(d: &Doc) -> Result<String, String> {
    emit::client(&Api::from_doc(d)?)
}

/// The server: the table of operations, a trait for each tag, and the router.
pub fn server(d: &Doc) -> Result<String, String> {
    emit::server(&Api::from_doc(d)?)
}

/// The same contract for TypeScript: one file with the types, their limits and a function for every operation.
pub fn typescript(d: &Doc) -> Result<String, String> {
    typescript::emit(&Api::from_doc(d)?)
}
