// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The program of a packed app: it runs the module that is packed with it. `witty pack --app` makes
//! one, with the module's name and icon, around the same [`witty_app::program`].

// An app of Windows opens no console behind its window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    witty_app::program()
}
