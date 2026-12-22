// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app of WittyScreens builds in, as constants, with no dependencies and no build script:
//! the letters every app draws and measures with, and the golden cases its tests render.
//!
//! Inter is under the SIL Open Font License (`fonts/OFL.txt`), and so are the Noto fonts the guide's
//! typefaces are cut from (`fonts/OFL-Noto.txt`, `fonts/make-guide-fonts.py`).

mod cases;

pub use cases::CASES;

/// Inter 4.001's variable font with its optical size held at 14, family "Inter", weights 100 to 900.
pub const INTER: &[u8] = include_bytes!("../fonts/Inter.ttf");

/// The same font for browsers.
pub const INTER_WOFF2: &[u8] = include_bytes!("../fonts/Inter.woff2");

/// Inter's licence.
pub const INTER_LICENCE: &str = include_str!("../fonts/OFL.txt");

/// Narrow letters, for a guide: Noto Sans Condensed, family "Witty Narrow", in Latin, Greek and Cyrillic.
pub const NARROW: &[u8] = include_bytes!("../fonts/Narrow.ttf");
/// The same, bold.
pub const NARROW_BOLD: &[u8] = include_bytes!("../fonts/Narrow-Bold.ttf");
/// Letters all as wide: Noto Sans Mono, family "Witty Mono", weights 400 to 700.
pub const MONO: &[u8] = include_bytes!("../fonts/Mono.ttf");
/// Letters as a newspaper sets them: Noto Serif, family "Witty Serif", weights 400 to 700.
pub const SERIF: &[u8] = include_bytes!("../fonts/Serif.ttf");

/// The guide's typefaces for browsers: family, weights, bytes.
pub const GUIDE_WOFF2: [(&str, &str, &[u8]); 4] = [
    ("Witty Narrow", "400", include_bytes!("../fonts/Narrow.woff2")),
    ("Witty Narrow", "700", include_bytes!("../fonts/Narrow-Bold.woff2")),
    ("Witty Mono", "400 700", include_bytes!("../fonts/Mono.woff2")),
    ("Witty Serif", "400 700", include_bytes!("../fonts/Serif.woff2")),
];

/// The licence of the guide's typefaces.
pub const NOTO_LICENCE: &str = include_str!("../fonts/OFL-Noto.txt");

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
