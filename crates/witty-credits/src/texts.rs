// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The standard texts of the licences crates use most, from the SPDX licence list, for a crate
//! that ships no licence file of its own.

/// Every licence this crate has a text for: its SPDX id, and the text.
const TEXTS: &[(&str, &str)] = &[
    ("MIT", include_str!("../texts/MIT.txt")),
    ("Apache-2.0", include_str!("../texts/Apache-2.0.txt")),
    ("BSD-2-Clause", include_str!("../texts/BSD-2-Clause.txt")),
    ("BSD-3-Clause", include_str!("../texts/BSD-3-Clause.txt")),
    ("ISC", include_str!("../texts/ISC.txt")),
    ("Zlib", include_str!("../texts/Zlib.txt")),
    ("Unicode-3.0", include_str!("../texts/Unicode-3.0.txt")),
    ("Unicode-DFS-2016", include_str!("../texts/Unicode-DFS-2016.txt")),
    ("MPL-2.0", include_str!("../texts/MPL-2.0.txt")),
    ("0BSD", include_str!("../texts/0BSD.txt")),
    ("BSL-1.0", include_str!("../texts/BSL-1.0.txt")),
    ("Unlicense", include_str!("../texts/Unlicense.txt")),
    ("CC0-1.0", include_str!("../texts/CC0-1.0.txt")),
    ("LGPL-2.1", include_str!("../texts/LGPL-2.1.txt")),
];

/// The standard text of a licence, by its SPDX id, when this crate has it. Case doesn't count,
/// and `+`, `-only` and `-or-later` name the same text: `LGPL-2.1-or-later` is `LGPL-2.1`'s.
pub fn spdx_text(id: &str) -> Option<&'static str> {
    let id = id.trim_end_matches('+');
    let id = id.strip_suffix("-only").or_else(|| id.strip_suffix("-or-later")).unwrap_or(id);
    TEXTS.iter().find(|(k, _)| k.eq_ignore_ascii_case(id)).map(|(_, t)| *t)
}
