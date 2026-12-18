// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app of WittyScreens builds in, as constants, with no dependencies and no build script:
//! the letters every app draws and measures with, and the golden cases its tests render.
//!
//! Inter is under the SIL Open Font License (`fonts/OFL.txt`).

mod cases;

pub use cases::CASES;

/// Inter 4.001's variable font with its optical size held at 14, family "Inter", weights 100 to 900.
pub const INTER: &[u8] = include_bytes!("../fonts/Inter.ttf");

/// The same font for browsers.
pub const INTER_WOFF2: &[u8] = include_bytes!("../fonts/Inter.woff2");

/// Inter's licence.
pub const INTER_LICENCE: &str = include_str!("../fonts/OFL.txt");

/// A golden case by its ID, such as `home-phone`.
pub fn case(id: &str) -> Option<&'static str> {
    CASES.iter().find(|(name, _)| *name == id).map(|(_, text)| *text)
}

#[cfg(test)]
mod tests {
    /// The list says every case there is: `witty screens gen` writes it.
    #[test]
    fn every_case_is_listed() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9/cases");
        let mut on_disk: Vec<String> = std::fs::read_dir(dir)
            .expect("the cases")
            .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".json").map(str::to_owned))
            .collect();
        on_disk.sort();
        let listed: Vec<&str> = super::CASES.iter().map(|(id, _)| *id).collect();
        assert_eq!(listed, on_disk);
        assert!(super::case("home-phone").is_some_and(|c| c.starts_with('{')));
    }
}
