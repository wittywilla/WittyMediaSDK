// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The generated files are up to date, and the schemas say what the golden cases are.

use serde_json::Value;
use std::path::PathBuf;
use witty_screens_kit::{CODES, generate, read};

fn root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

#[test]
fn generated_files_are_up_to_date() {
    let write = std::env::var("WITTY_GEN").is_ok_and(|v| v == "write");
    let stale = generate::sync(&root(), write).unwrap();
    assert!(write || stale.is_empty(), "run `witty screens gen` for {stale:?}");
}

/// The golden cases, and the digests of what is drawn of them in `scenes.json` and `frames.json`, which are
/// measured with the apps' own letters.
#[cfg(feature = "text")]
#[test]
fn golden_scenes_and_frames_are_up_to_date() {
    let ran = witty_screens_kit::conform::run(&root().join("schemas/sdui/9"), false).unwrap();
    let stale: Vec<_> = ran.iter().filter(|o| !o.problems.is_empty()).map(|o| &o.id).collect();
    assert!(stale.is_empty(), "look at the difference and run `witty screens test --bless` for {stale:?}");
}

#[test]
fn the_codes_are_in_order_and_say_something() {
    witty_diag::check_codes(CODES).unwrap();
}

#[test]
fn every_golden_case_fits_the_schemas() {
    let mut wrong = std::collections::BTreeMap::<String, usize>::new();
    for path in std::fs::read_dir(root().join("schemas/sdui/9/cases")).unwrap().map(|e| e.unwrap().path()) {
        let case: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let modules = case["input"]["moduleUI"].as_array().cloned().unwrap_or_default();
        let parts = [case["input"]["page"].clone(), case["expected"]["document"].clone()].into_iter().chain(modules);
        for part in parts.filter(|p| !p.is_null()) {
            // Problems with a module's components are its own page's: the page is checked without it.
            for d in
                read("x", &part.to_string(), Default::default()).1.into_iter().filter(|d| !matches!(d.code.as_str(), "SD1100" | "SD1101"))
            {
                let at: String = d.pointer.chars().filter(|c| !c.is_ascii_digit()).collect();
                let at = at.rsplit('/').take(3).collect::<Vec<_>>().join("<");
                *wrong.entry(format!("{} {} [{at}]", d.code, d.message)).or_default() += 1;
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn translators_get_every_text() {
    let all = witty_screens_kit::text::texts();
    let all: Vec<&str> = all["texts"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    // From the renderer, from the layout, from a built-in page and from the catalogue.
    for text in ["Cast and crew", "{h} hr {m} min", "Try again", "No libraries yet.", "Continue watching", "Good evening"] {
        assert!(all.contains(&text), "{text:?} is missing");
    }
    assert!(!all.contains(&"Shelf") && !all.contains(&"NativeView"), "a component's name is code");
}

#[test]
fn the_settings_schema_takes_what_the_types_write_and_refuses_the_rest() {
    let schema = generate::schema_of("settings").expect("there is a settings schema");
    let ok = jsonschema::validator_for(schema).unwrap();
    let written = serde_json::to_value(witty_screens::Settings::default()).unwrap();
    assert!(ok.is_valid(&written), "{:?}", ok.iter_errors(&written).map(|e| e.to_string()).collect::<Vec<_>>());
    assert!(ok.is_valid(&serde_json::json!({})));
    assert!(!ok.is_valid(&serde_json::json!({"player": {"picture": "stretch"}})));
    assert!(!ok.is_valid(&serde_json::json!({"player": {"hideAfter": 4}})));
    assert!(!ok.is_valid(&serde_json::json!({"music": {"loud": true}})));
}

/// The catalogue's shapes that stand for a type of the model say every field the type has, and
/// nothing else: a field the shape leaves out is refused by every schema made from it.
#[test]
fn shapes_say_what_the_model_holds() {
    let fields = |schema: schemars::Schema| -> Vec<String> {
        let v = serde_json::to_value(schema).unwrap();
        let mut names: Vec<String> = v["properties"].as_object().unwrap().keys().cloned().collect();
        names.sort();
        names
    };
    let model = [
        ("Control", fields(schemars::schema_for!(witty_screens::Control))),
        ("Stream", fields(schemars::schema_for!(witty_screens::Stream))),
        ("PlayRef", fields(schemars::schema_for!(witty_screens::PlayRef))),
        ("ControlCondition", fields(schemars::schema_for!(witty_screens::ControlCondition))),
    ];
    for (name, want) in model {
        let shape = witty_screens::catalogue::catalogue().shapes.iter().find(|s| s.name == name).expect("the shape is there");
        let mut have: Vec<String> = shape.fields.iter().map(|f| f.name.clone()).collect();
        have.sort();
        assert_eq!(have, want, "the {name} shape and the model's {name}");
    }
}
