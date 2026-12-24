// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads `witty.json`, the one manifest of a module, and checks a whole module against it: the
//! schema first, then everything the manifest names (files, operations, processes, views and
//! capabilities).

mod check;
pub mod release;
mod types;

pub use check::{
    CODES, CheckOptions, Checked, MOST_TEMPLATE_NAMES, UiCheck, address_template, beside_name, beside_pattern, check, check_packed, check_with, copyleft,
    files, is_library, is_refused, lacks_vc_runtime, needs_vc_runtime, packed, parse, pe_imports, picture_origin, picture_origins,
    plain_name, refuse, unpacked, vc_runtime,
};
pub use types::*;

pub mod parental;

/// The manifest's name, at the root of a module and of its package.
pub const FILE: &str = "witty.json";

/// What a profile's limits turn off a kind of item with: see [`parental::kind_group`].
pub fn media_group(kind: &str) -> Option<&'static str> {
    parental::kind_group(kind)
}

/// How well an entry's `kinds` fit an item, for choosing between the players (or readers) that take
/// it: a higher one wins, and among equals the administrator's order decides. One that names the
/// library's kind beats one that names the item's, which beats one for any kind. `None`: it is for
/// other kinds, and doesn't compete.
pub fn kinds_rank(kinds: &[String], media_kind: &str, library_kind: &str) -> Option<u8> {
    if kinds.iter().any(|k| k == library_kind) {
        Some(2)
    } else if kinds.iter().any(|k| k == media_kind) {
        Some(1)
    } else {
        kinds.is_empty().then_some(0)
    }
}

#[cfg(test)]
mod kinds {
    #[test]
    fn the_librarys_kind_beats_the_items_which_beats_any() {
        let k = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let rank = |l: &[&str]| super::kinds_rank(&k(l), "game", "rig");
        assert_eq!((rank(&["rig"]), rank(&["game"]), rank(&[]), rank(&["games"])), (Some(2), Some(1), Some(0), None));
    }
}
