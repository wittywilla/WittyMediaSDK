// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Loops that would never end, or take forever, are turned away by the text check itself.

use witty_visualizer_core::effect_file::validate_user_shader;

fn effect(body: &str) -> String {
    format!("vec4 effect(vec2 uv) {{ float s = 0.0; {body} return vec4(s); }}")
}

#[test]
fn a_loops_body_cant_change_its_counter() {
    for body in ["i = 0;", "i -= 1;", "i--;", "--i;", "(i) = 0;", "++(i);", "if (s < 1.0) { i = 0; }"] {
        let why = validate_user_shader(&effect(&format!("for (int i = 0; i < 4; i++) {{ {body} }}"))).expect(body);
        assert!(why.contains("counts a loop"), "{body}: {why}");
    }
    assert_eq!(validate_user_shader(&effect("for (int i = 0; i < 4; i++) { if (i == 2) { s += float(i); } }")), None);
}

#[test]
fn a_counter_that_could_stand_still_is_refused() {
    assert!(validate_user_shader(&effect("for (float i = 100000000.0; i < 100000010.0; i++) { }")).is_some());
}

#[test]
fn empty_loops_still_count() {
    let deep = format!("{}{}", "for (int i = 0; i < 64; i++) {".repeat(4), "}".repeat(4));
    assert!(validate_user_shader(&effect(&deep)).expect("too slow").contains("too long"));
}
