// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Embeds the host kit (`kit/view/` of the repository) in the program, so that a view host serves it
//! from `/api/kit/` wherever it runs: scripts only, by their names.

use std::{env, fmt::Write, fs, path::Path};

fn main() {
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("../../kit/view");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<String> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| [".js", ".mjs", ".css", ".wasm", ".json"].iter().any(|x| n.ends_with(x)) && !n.starts_with('.'))
        .collect();
    files.sort();
    let mut out = String::from("pub static KIT: &[(&str, &[u8])] = &[\n");
    for n in files {
        println!("cargo:rerun-if-changed={}", dir.join(&n).display());
        let _ = writeln!(out, "    ({n:?}, include_bytes!({:?})),", dir.join(&n).display().to_string());
    }
    out.push_str("];\n");
    let _ = fs::write(Path::new(&env::var("OUT_DIR").unwrap_or_default()).join("kit.rs"), out);
}
