// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Loops that would never end, or take forever, are turned away by the text check itself.

use witty_visualizer_core::effect_file::{validate_module_shader, validate_user_shader};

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

#[test]
fn the_work_of_all_loops_and_calls_together_is_held_to_the_budget() {
    // Each loop is short, and together they are not.
    let many = "for (int i = 0; i < 64; i++) { s += fbm(uv); } ".repeat(2);
    assert!(validate_user_shader(&effect(&many)).expect("too slow").contains("too long"));
    assert_eq!(validate_module_shader(&effect(&many)), None);
    let called = "float f(vec2 p) { float s = 0.0; for (int i = 0; i < 40; i++) { s += noise(p); } return s; }\n";
    let twice = format!("{called}{}", effect("for (int j = 0; j < 40; j++) { s += f(uv); }"));
    assert!(validate_user_shader(&twice).is_some());
}

#[test]
fn the_modules_budget_is_higher_and_still_a_budget() {
    let long = effect("for (int i = 0; i < 160; i++) { s += uv.x; }");
    assert!(validate_user_shader(&long).expect("refused").contains("at most 64"));
    assert_eq!(validate_module_shader(&long), None);
    assert!(validate_module_shader(&effect(&"for (int i = 0; i < 256; i++) { s += fbm(uv); } ".repeat(2))).is_some());
    assert_eq!(validate_user_shader(&effect("float a = iBeats[2]; s += a;")), None);
    assert!(validate_user_shader(&effect("float a[2]; s += a[0];")).is_some());
}

#[test]
fn many_small_loops_one_after_another_add_up() {
    let many = "for (int i = 0; i < 64; i++) { s += sin(s); } ".repeat(150);
    assert!(validate_user_shader(&effect(&many)).is_some());
}

#[test]
fn loops_in_functions_called_from_loops_add_up() {
    let f = "float f(float x) { float s = x; for (int i = 0; i < 64; i++) { s += sin(s); } return s; }\n";
    let g = "float g(float x) { float s = x; for (int i = 0; i < 16; i++) { s += f(s); } return s; }\n";
    let body = effect("for (int i = 0; i < 16; i++) { s += g(s); }");
    assert!(validate_user_shader(&format!("{f}{g}{body}")).expect("refused").contains("too long"));
}

#[test]
fn what_is_nested_too_deeply_is_refused() {
    let loops = format!("{}{}", "for (int i = 0; i < 1; i++) {".repeat(40), "}".repeat(40));
    assert!(validate_user_shader(&effect(&loops)).expect("refused").contains("nested too deeply"));
    let sum = format!("s = {}1.0{};", "(".repeat(200), ")".repeat(200));
    assert!(validate_module_shader(&effect(&sum)).expect("refused").contains("nested too deeply"));
}
