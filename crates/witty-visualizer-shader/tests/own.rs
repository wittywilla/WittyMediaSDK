// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An effect someone adds, translated for wgpu.

use witty_visualizer_core::effect_file::{EffectFile, parse_effect};
use witty_visualizer_shader::own_effect_wgsl;

fn effect(source: &str) -> EffectFile {
    let text = format!("/*wittyvisualizer {{\"format\":1,\"id\":\"mine\",\"name\":\"Mine\"}} */\n{source}");
    parse_effect(&text, false).expect("passes the text check")
}

#[test]
fn a_good_effect_becomes_a_whole_wgsl_shader() {
    let wgsl = own_effect_wgsl(&effect("vec4 effect(vec2 uv) { return vec4(palette(uv.x) * spectrum(uv.x), 1.0); }")).expect("translates");
    let module = naga::front::wgsl::parse_str(&wgsl).expect("reads back");
    let names: Vec<&str> = module.entry_points.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["vs_main", "fs_main"]);
}

#[test]
fn a_broken_one_is_refused_with_no_panic() {
    assert!(own_effect_wgsl(&effect("vec4 effect(vec2 uv) { return nothing; }")).is_err());
}

#[test]
fn one_that_passes_the_text_check_can_still_be_too_large_once_translated() {
    // Loops one inside another, each run once: cheap to draw and short to write, but every level
    // is written out further in than the last.
    let nest = format!("{}{}", "for (int i = 0; i < 1; i++) {".repeat(12), "}".repeat(12));
    let deep = format!("vec4 effect(vec2 uv) {{ {} return vec4(0.0); }}", nest.repeat(20));
    assert!(own_effect_wgsl(&effect(&deep)).unwrap_err().contains("too large"));
}
