// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every golden case renders to the document and the layout it says. After a change that means to
//! change them, `WITTY_BLESS=1 cargo test -p witty-screens --test cases` writes them again: read the
//! difference before you commit it.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use witty_screens::canned::{Case, SectionAnswer};
use witty_screens::catalogue::{catalogue, stock_page, stock_page_ids};
use witty_screens::{ModuleSet, VERSION, to_readable, validate_density, validate_module, validate_page, validate_personal};

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/sdui/9/cases");
    let mut all: Vec<_> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    all.sort();
    all
}

/// The first few places two values differ. Numbers are the same when they are equal, however they
/// are written.
fn differences(at: &str, want: &Value, got: &Value, out: &mut Vec<String>) {
    match (want, got) {
        (Value::Object(a), Value::Object(b)) => {
            for k in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                differences(&format!("{at}/{k}"), a.get(k).unwrap_or(&Value::Null), b.get(k).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().for_each(|(i, (x, y))| differences(&format!("{at}/{i}"), x, y, out));
        }
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => {}
        _ if want != got => out.push(format!("{at}: want {}, got {}", short(want), short(got))),
        _ => {}
    }
}

fn short(v: &Value) -> String {
    v.to_string().chars().take(160).collect()
}

/// Every address in the app that a page, its samples or what is drawn of them leads to.
fn addresses(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                match v {
                    Value::String(s) if matches!(k.as_str(), "route" | "to" | "live") && s.starts_with('/') => out.push(s.clone()),
                    _ => addresses(v, out),
                }
            }
        }
        Value::Array(l) => l.iter().for_each(|v| addresses(v, out)),
        _ => {}
    }
}

/// A link on a built-in page or in a sample opens something: a route of the catalogue's or of the case's
/// modules. What is under `/m/` and `/views/` belongs to a module, which may not be in the case.
#[test]
fn every_link_leads_somewhere() {
    let mut wrong = Vec::new();
    let mut look = |what: &str, v: &Value, modules: &ModuleSet| {
        let mut all = Vec::new();
        addresses(v, &mut all);
        // One a page fills in (`$item`, `{id}`) is looked at where it is drawn.
        all.retain(|a| !a.contains(['$', '{']) && !a.starts_with("/m/") && !a.starts_with("/views/") && modules.route(a).is_none());
        wrong.extend(all.into_iter().map(|a| format!("{what}: {a}")));
    };
    let none = ModuleSet::default();
    for id in stock_page_ids() {
        look(id, &serde_json::to_value(stock_page(id).unwrap()).unwrap(), &none);
    }
    look("the menu", &serde_json::to_value(&*catalogue().stock_navigation).unwrap(), &none);
    for path in cases() {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let modules = case.input.modules();
        look(&case.id, &serde_json::to_value(&case.input).unwrap(), &modules);
        look(&case.id, &serde_json::to_value(case.input.run().unwrap()).unwrap(), &modules);
    }
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "nothing is at:\n{}", wrong.join("\n"));
}

#[test]
fn every_case_renders_as_it_says() {
    let bless = std::env::var_os("WITTY_BLESS").is_some();
    let mut wrong = Vec::new();
    for path in cases() {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let mut case: Case = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((case.sdui, &case.id), (VERSION, &name));
        let mut got = case.input.run().unwrap_or_else(|e| panic!("{name}: {e}"));
        for m in &case.expected.more {
            let answer = case.input.run_section(&m.section, m.cursor, &m.season).unwrap_or_else(|e| panic!("{name}, {}: {e}", m.section));
            got.more.push(SectionAnswer { answer, ..m.clone() });
        }
        if bless {
            case.expected = got;
            std::fs::write(&path, to_readable(&serde_json::to_value(&case).unwrap())).unwrap();
            continue;
        }
        let want: Value = serde_json::from_str(&text).unwrap();
        let mut diffs = Vec::new();
        differences("", &want["expected"], &serde_json::to_value(&got).unwrap(), &mut diffs);
        if !diffs.is_empty() {
            wrong.push(format!("{name}: {} differences\n    {}", diffs.len(), diffs[..diffs.len().min(6)].join("\n    ")));
        }
    }
    assert!(wrong.is_empty(), "{} cases differ\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn every_case_is_made_of_valid_pages() {
    for path in cases() {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut issues: Vec<_> = case
            .input
            .module_ui
            .iter()
            .flat_map(|m| {
                let views: Vec<_> =
                    case.input.module_views.get(&m.module).into_iter().flatten().map(|(n, t)| (n.clone(), t.clone())).collect();
                validate_module(m, "", &views, case.input.module_library_kinds.get(&m.module).map_or(&[], Vec::as_slice))
            })
            .collect();
        issues.extend(validate_page(&case.input.page, &case.input.modules()));
        issues.extend(validate_density(&case.input.request.density));
        issues.extend(case.input.request.personal.iter().flat_map(validate_personal));
        assert!(!witty_screens::has_errors(&issues), "{}: {:#?}", case.id, issues);
    }
}

#[test]
fn cards_that_come_later_are_in_their_sections_focus_group() {
    let mut seen = 0;
    for path in cases() {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for m in &case.expected.more {
            let answer = case.input.run_section(&m.section, m.cursor, &m.season).unwrap();
            for item in answer.items.iter().filter(|i| i.focus.is_some()) {
                let f = item.focus.as_ref().unwrap();
                assert_eq!((f.group.as_str(), f.order), (m.section.as_str(), 0), "{}", item.id);
                seen += 1;
            }
        }
    }
    assert!(seen > 0);
}

/// A secret never reaches a page: a password or a pin is a control of its own type, its value is
/// never in the document, a field asking for one is dropped, and only a secret may be revealed.
#[test]
fn a_secret_is_masked_and_never_sent() {
    let path = cases().into_iter().find(|p| p.file_stem().is_some_and(|s| s == "forms-secret-phone")).expect("the secret case");
    let case: Case = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let got = case.input.run().unwrap();
    let doc = serde_json::to_value(got.document.as_ref().unwrap()).unwrap();
    let text = doc.to_string();
    assert!(!text.contains("made-up-secret"), "no secret's value is in the page");
    let mut controls = BTreeMap::new();
    fn walk(n: &Value, out: &mut BTreeMap<String, Value>) {
        if let Some(c) = n.pointer("/props/control") {
            out.insert(n["props"]["title"].as_str().unwrap_or_default().to_owned(), c.clone());
        }
        n["children"].as_array().into_iter().flatten().for_each(|c| walk(c, out));
    }
    walk(&doc["root"], &mut controls);
    assert_eq!(controls["Password"]["type"], "secret");
    assert_eq!(
        (&controls["Password"]["hasValue"], &controls["Password"]["input"], &controls["Password"]["reveal"]),
        (&true.into(), &"password".into(), &true.into())
    );
    assert_eq!(controls["New password"].get("hasValue"), None, "nothing stored is not set");
    assert_eq!(controls["Kids PIN"]["input"], "pin");
    assert!(!controls.contains_key("Old style password"), "a field asking for a password is dropped");
    assert_eq!(controls["Display name"].get("reveal"), None, "only a secret may be revealed");
    let layout = serde_json::to_string(&got.layout).unwrap();
    assert!(!layout.contains("made-up-secret"), "nor is it in the layout");
}
