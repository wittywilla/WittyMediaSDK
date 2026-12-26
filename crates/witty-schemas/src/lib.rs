// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The published contract of the module system: the manifest's JSON Schema, the Host API and
//! Module API as OpenAPI 3.1, the view bridge and the capability catalogue.
//!
//! They are the source of truth. The Rust SDK is generated from them (crate `witty-gen`), hosts implement them, and every tool checks against them. A published version
//! never changes in a way that breaks what used it: within API 7 a schema only gains optional
//! parts.

mod validator;

use serde_json::Value;
use std::sync::LazyLock;
pub use validator::Validator;

/// The module API these documents are: its major version and newest minor.
pub const API: &str = "7.0";

/// Where they are published. A document's address is this, its name and `.json`.
pub const BASE: &str = "https://schemas.wittymediaserver.com/module/7/";

/// `witty.json`, as JSON Schema 2020-12.
pub const MANIFEST: &str = include_str!("../../../schemas/7/manifest.json");
/// Every capability, with its risk and what it opens.
pub const CAPABILITIES: &str = include_str!("../../../schemas/7/capabilities.json");
/// What a module calls on its host, as OpenAPI 3.1.
pub const HOST_API: &str = include_str!("../../../schemas/7/host-api.json");
/// What a host calls on a module, as OpenAPI 3.1.
pub const MODULE_API: &str = include_str!("../../../schemas/7/module-api.json");
/// The messages between a custom view and the app around it, as JSON Schema 2020-12.
pub const VIEW_BRIDGE: &str = include_str!("../../../schemas/7/view-bridge.json");

/// A shared feature's contract: its calls with their JSON shapes, and its events.
pub const FEATURE: &str = include_str!("../../../schemas/7/feature.json");

/// A tiny contract the SDK's own tests use, and a module can copy the form of.
pub const EXAMPLE_FEATURE: &str = include_str!("../../../schemas/7/features/example.echo.json");

/// A module's signed list of withdrawn versions.
pub const WITHDRAWALS: &str = include_str!("../../../schemas/7/withdrawals.json");

/// What a store offers: the list a server reads.
pub const CATALOG: &str = include_str!("../../../schemas/7/catalog.json");

/// The list of native files a module may run: its `native.json`.
pub const NATIVE: &str = include_str!("../../../schemas/7/native.json");

/// Every document, by its short name.
pub const ALL: [(&str, &str); 9] = [
    ("manifest", MANIFEST),
    ("capabilities", CAPABILITIES),
    ("host-api", HOST_API),
    ("module-api", MODULE_API),
    ("view-bridge", VIEW_BRIDGE),
    ("withdrawals", WITHDRAWALS),
    ("catalog", CATALOG),
    ("feature", FEATURE),
    ("native", NATIVE),
];

/// One way a document doesn't match a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// Where in the document, as an RFC 6901 pointer.
    pub pointer: String,
    /// Which keyword of the schema says so.
    pub keyword: String,
    /// What is wrong, in one plain sentence.
    pub message: String,
}

/// A capability of the catalogue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capability {
    /// Its name, such as `library.read`.
    pub name: String,
    /// How it is asked for at consent.
    pub risk: Risk,
    /// What it opens, in plain words.
    pub summary: String,
    /// The API minor it came in.
    pub since: String,
    /// It is never granted with the rest: an administrator turns it on by itself, and a module
    /// asks for it as optional.
    pub opt_in: bool,
    /// What consent says besides the summary, such as a warning.
    pub consent: String,
}

/// How much a capability could do in the wrong hands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    /// Little.
    Low,
    /// It sees or changes what people have.
    Medium,
    /// It reaches outside the host; consent asks twice.
    High,
}

/// Every capability, in the catalogue's order.
pub fn capabilities() -> &'static [Capability] {
    static ALL: LazyLock<Vec<Capability>> = LazyLock::new(|| {
        let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let list = parse(CAPABILITIES)["x-witty-capabilities"].as_array().cloned().unwrap_or_default();
        list.iter()
            .map(|c| Capability {
                name: text(c, "name"),
                risk: match c["risk"].as_str() {
                    Some("low") => Risk::Low,
                    Some("medium") => Risk::Medium,
                    _ => Risk::High,
                },
                summary: text(c, "summary"),
                since: text(c, "since"),
                opt_in: c["optIn"] == true,
                consent: text(c, "consent"),
            })
            .collect()
    });
    &ALL
}

/// Checks a manifest against its schema.
pub fn check_manifest(doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(MANIFEST));
    mismatches(&V, doc)
}

/// Checks a list of withdrawn versions.
pub fn check_withdrawals(doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(WITHDRAWALS));
    mismatches(&V, doc)
}

/// Checks a shared feature's contract: its form, that each call's request and answer schemas are
/// schemas, that call and event names are each used once, and that every example fits.
pub fn check_feature(doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(FEATURE));
    let mut found = mismatches(&V, doc);
    if !found.is_empty() {
        return found;
    }
    let bad = |pointer: String, keyword: &str, message: String| Mismatch { pointer, keyword: keyword.into(), message };
    let mut seen = std::collections::HashSet::new();
    for (i, c) in doc["calls"].as_array().into_iter().flatten().enumerate() {
        if !seen.insert(c["name"].as_str().unwrap_or_default()) {
            found.push(bad(format!("/calls/{i}/name"), "uniqueItems", format!("{} is a call already", c["name"])));
        }
        let (req, res) = (compile(&c["request"]), compile(&c["response"]));
        for (what, v) in [("request", &req), ("response", &res)] {
            if let Err(e) = v {
                found.push(bad(format!("/calls/{i}/{what}"), "$schema", format!("isn't a JSON Schema: {e}")));
            }
        }
        let (Ok(req), Ok(res)) = (req, res) else { continue };
        for (j, e) in c["examples"].as_array().into_iter().flatten().enumerate() {
            for m in mismatches(&req, &e["request"]) {
                found.push(bad(format!("/calls/{i}/examples/{j}/request{}", m.pointer), &m.keyword, m.message));
            }
            if e.get("problem").is_some() {
                continue;
            }
            for m in mismatches(&res, &e["response"]) {
                found.push(bad(format!("/calls/{i}/examples/{j}/response{}", m.pointer), &m.keyword, m.message));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    for (i, e) in doc["events"].as_array().into_iter().flatten().enumerate() {
        if !seen.insert(e["type"].as_str().unwrap_or_default()) {
            found.push(bad(format!("/events/{i}/type"), "uniqueItems", format!("{} is an event already", e["type"])));
        }
        if let Err(m) = compile(&e["data"]) {
            found.push(bad(format!("/events/{i}/data"), "$schema", format!("isn't a JSON Schema: {m}")));
        }
    }
    found
}

/// A call of a feature's contract: its request schema and its answer schema.
pub fn feature_call<'a>(contract: &'a Value, call: &str) -> Option<(&'a Value, &'a Value)> {
    let c = contract["calls"].as_array()?.iter().find(|c| c["name"] == call)?;
    Some((&c["request"], &c["response"]))
}

/// The JSON Schema of the data of an event a feature's contract lists, by its type.
pub fn feature_event<'a>(contract: &'a Value, r#type: &str) -> Option<&'a Value> {
    contract["events"].as_array()?.iter().find(|e| e["type"] == r#type).map(|e| &e["data"])
}

/// Checks a catalogue.
pub fn check_catalog(doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(CATALOG));
    mismatches(&V, doc)
}

/// Checks a module's `native.json`.
pub fn check_native(doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(NATIVE));
    mismatches(&V, doc)
}

/// The most JSON, written out, that `close` may carry as its result.
pub const MAX_CLOSE_RESULT: usize = 64 * 1024;

/// The most that `save` may carry: bytes, or text of this many bytes written out.
pub const MAX_SAVE: usize = 64 * 1024 * 1024;

/// The most a module keeps with `storage` for one person, as JSON written out: its keys and values
/// together, shared by every view of the module.
pub const MAX_STORAGE: usize = 1024 * 1024;

/// The most one value of `storage` may be, as JSON written out.
pub const MAX_STORAGE_VALUE: usize = 64 * 1024;

/// The most JSON, written out, that the `params` of a `navigate` or `cast` may be.
pub const MAX_NAVIGATE_PARAMS: usize = 4 * 1024;

/// The content types a route answers with when `call` gives the view its bytes as an
/// `ArrayBuffer` and not JSON: `image/*` and the rest of these, as the bridge's `callResult` says.
pub const BINARY_TYPES: [&str; 4] = ["image/*", "audio/*", "video/*", "application/octet-stream"];

/// Whether a route's `Content-Type` is one that `call` answers as bytes (an `ArrayBuffer`),
/// ignoring parameters such as `; charset=` and case. Anything else, and no type, is JSON.
pub fn is_binary_type(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    BINARY_TYPES.iter().any(|t| {
        t.strip_suffix("/*").map_or(kind == *t, |family| kind.strip_prefix(family).is_some_and(|r| r.starts_with('/') && r.len() > 1))
    })
}

/// Whether a module's storage for one person still fits after setting `key` to `value` (the key
/// kept, or a new one), or why not. `kept` is what is already there. The value, written out, is at
/// most [`MAX_STORAGE_VALUE`] bytes, and every key and value together at most [`MAX_STORAGE`].
pub fn storage_fits(kept: &std::collections::BTreeMap<String, Value>, key: &str, value: &Value) -> Result<(), String> {
    let one = serde_json::to_vec(value).map_or(usize::MAX, |b| b.len());
    if one > MAX_STORAGE_VALUE {
        return Err(format!("a value is at most {} KB, and this one is {one} bytes", MAX_STORAGE_VALUE / 1024));
    }
    let mut all = kept.clone();
    all.insert(key.to_owned(), value.clone());
    let size = serde_json::to_vec(&all).map_or(usize::MAX, |b| b.len());
    if size > MAX_STORAGE {
        Err(format!("a module keeps at most {} KB for each person, and this would make it {} bytes", MAX_STORAGE / 1024, size))
    } else {
        Ok(())
    }
}

/// The most JSON, written out, that the `params` of the `hello` result may be.
pub const MAX_VIEW_PARAMS: usize = 16 * 1024;

/// The longest message of `reader.report`, in characters.
pub const MAX_REPORT_MESSAGE: usize = 200;

/// The most hits `reader.search` answers.
pub const MAX_SEARCH_HITS: usize = 200;

/// What a view that gives `"folders"` closes with: `{"folders": ["/a whole path", ...]}`.
pub fn check_gives_folders(result: &Value) -> Vec<Mismatch> {
    let bad = |pointer: &str, message: &str| Mismatch { pointer: pointer.into(), keyword: "gives".into(), message: message.into() };
    let Some(list) = result.get("folders").and_then(Value::as_array) else {
        return vec![bad("/folders", "a view that gives folders closes with {\"folders\": [paths]}")];
    };
    let mut out: Vec<_> = list
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.as_str().is_some_and(|p| !p.is_empty() && p.len() <= 4096))
        .map(|(i, _)| bad(&format!("/folders/{i}"), "each folder is a path, a text of 1 to 4096 characters"))
        .collect();
    if result.as_object().is_some_and(|o| o.len() > 1) {
        out.push(bad("", "only folders is given"));
    }
    out
}

/// Checks a message of the view bridge: its shape, and the sizes a schema says with
/// `x-witty-max-bytes` (the result of `close` is at most [`MAX_CLOSE_RESULT`] bytes).
pub fn check_bridge(message: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(VIEW_BRIDGE));
    mismatches(&V, message)
}

/// Checks the answer to `pickImage`: `{ref}`, `{none: true}` or null.
pub fn check_pick_image_result(result: &Value) -> Vec<Mismatch> {
    ref_to("pickImageResult", result)
}

/// Checks what `hello` carries as `params` when a reader view is opened for an item: the item,
/// its format, the saved place and the book's facts.
pub fn check_reader_params(params: &Value) -> Vec<Mismatch> {
    ref_to("readerParams", params)
}

/// Checks the answer to a reader call (`reader.info`, `reader.file` and the rest of
/// [`READER_METHODS`] that answer something). The ones that answer `{}` have nothing to check.
pub fn check_reader_result(method: &str, result: &Value) -> Vec<Mismatch> {
    let name = match method {
        "reader.info" => "readerInfoResult",
        "reader.page" | "reader.chapter" => "imageResult",
        "reader.file" => "readerFileResult",
        "reader.search" => "readerSearchResult",
        "reader.words" => "readerWordsResult",
        "reader.progress" | "reader.report" => {
            return if result.as_object().is_some_and(serde_json::Map::is_empty) {
                vec![]
            } else {
                vec![Mismatch { pointer: String::new(), keyword: "type".into(), message: format!("{method} answers {{}}") }]
            };
        }
        _ => return vec![Mismatch { pointer: String::new(), keyword: "method".into(), message: format!("{method} isn't a reader call") }],
    };
    ref_to(name, result)
}

/// Every call of the view bridge that is only for a reader view.
pub const READER_METHODS: [&str; 8] =
    ["reader.info", "reader.page", "reader.file", "reader.chapter", "reader.search", "reader.words", "reader.progress", "reader.report"];

/// Checks a document against one of the bridge's definitions.
fn ref_to(def: &str, doc: &Value) -> Vec<Mismatch> {
    static V: LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<Validator>>>> = LazyLock::new(Default::default);
    let v = V
        .lock()
        .expect("never held over a panic")
        .entry(def.to_owned())
        .or_insert_with(|| {
            let mut schema = parse(VIEW_BRIDGE);
            let o = schema.as_object_mut().expect("it is an object");
            o.remove("oneOf");
            o.insert("$ref".into(), Value::String(format!("#/$defs/{def}")));
            std::sync::Arc::new(ours(&schema.to_string()))
        })
        .clone();
    mismatches(&v, doc)
}

/// Checks the answer to `hello`: its shape, and that `params` is at most [`MAX_VIEW_PARAMS`] bytes
/// written out.
pub fn check_hello_result(result: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| {
        let mut doc = parse(VIEW_BRIDGE);
        let o = doc.as_object_mut().expect("it is an object");
        o.remove("oneOf");
        o.insert("$ref".into(), Value::String("#/$defs/helloResult".into()));
        ours(&doc.to_string())
    });
    mismatches(&V, result)
}

fn parse(doc: &str) -> Value {
    serde_json::from_str(doc).expect("a schema of the SDK is JSON")
}

/// Compiles one of the documents above, which the tests do for each.
fn ours(doc: &str) -> Validator {
    Validator::new(&parse(doc), &[&parse(CAPABILITIES)]).expect("a schema of the SDK compiles")
}

/// Compiles a JSON Schema of a module's own, which can't refer to other documents. A keyword the
/// checker doesn't know, such as `dependentSchemas`, is an error that names it.
pub fn compile(schema: &Value) -> Result<Validator, String> {
    Validator::new(schema, &[])
}

/// The keyword of a settings property that says whose it is. Without it the server's.
pub const SCOPE: &str = "x-witty-scope";

/// What [`SCOPE`] says for a property each person sets for themselves.
pub const SCOPE_PERSON: &str = "person";

/// The names of the properties of a module's settings schema that each person sets for
/// themselves (`"x-witty-scope": "person"`), in the schema's order of names.
pub fn person_settings(schema: &Value) -> Vec<String> {
    let all = schema["properties"].as_object().into_iter().flatten();
    all.filter(|(_, p)| p[SCOPE] == SCOPE_PERSON).map(|(k, _)| k.clone()).collect()
}

/// Splits a module's settings schema in two: what an admin sets for the server, and what each
/// person sets for themselves. Each is a schema of its own, with only its properties; a
/// person's has no `required`, since a person who sets nothing has the defaults.
pub fn split_settings(schema: &Value) -> (Value, Value) {
    let mine = person_settings(schema);
    let (mut server, mut person) = (schema.clone(), schema.clone());
    let names = |v: &Value| v["properties"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    for k in names(schema) {
        let from = if mine.contains(&k) { &mut server } else { &mut person };
        if let Some(o) = from.get_mut("properties").and_then(Value::as_object_mut) {
            o.shift_remove(&k);
        }
    }
    if let Some(o) = server.get_mut("required").and_then(Value::as_array_mut) {
        o.retain(|k| !k.as_str().is_some_and(|k| mine.iter().any(|m| m == k)));
    }
    if let Some(o) = person.as_object_mut() {
        o.shift_remove("required");
    }
    (server, person)
}

/// Checks a document, with every problem in plain words, in the document's order of pointers.
pub fn mismatches(v: &Validator, doc: &Value) -> Vec<Mismatch> {
    let mut out = v.errors(doc);
    // When one part of an object is wrong, the schema hasn't accepted its other properties either.
    // Saying so for each would only hide the real problem.
    let real: Vec<String> = out.iter().filter(|m| m.keyword != "unevaluatedProperties").map(|m| format!("{}/", m.pointer)).collect();
    out.retain(|m| {
        let parent = &m.pointer[..m.pointer.rfind('/').map_or(0, |i| i + 1)];
        m.keyword != "unevaluatedProperties" || !real.iter().any(|r| r.starts_with(parent))
    });
    out.sort_by(|a, b| (&a.pointer, &a.keyword, &a.message).cmp(&(&b.pointer, &b.keyword, &b.message)));
    out.dedup();
    out
}

#[cfg(test)]
mod differential;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(more: Value) -> Value {
        let mut m = json!({"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT",
            "status":"stable","api":"7","server":">=0.10.0-alpha"});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        m
    }

    #[test]
    fn manifests_that_are_fine() {
        for more in [
            json!({}),
            json!({"permissions":[{"capability":"network","why":"Reads the weather.","hosts":["api.example.com","*.example.org"]}]}),
            json!({"permissions":[{"capability":"programs","why":"Converts files.","programs":["tool:ffmpeg"]}]}),
            json!({"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"say"}}],"jobs":[{"id":"tidy","label":"Tidy","process":"main","every":"24h"}]}}),
            json!({"events":{"subscribe":["library.scan.finished",{"type":"user.deleted","wake":true}]}}),
            json!({"data":{"format":2,"migrations":"main"}}),
            json!({"uses":[{"name":"disc.analysis","range":"^1.0.0"}]}),
            json!({"build":{"main":{"kind":"rust","main":"hello"}}}),
            // The ways a module is delivered: a program that stays or starts when asked, a helper, a
            // view an app loads and screens files.
            json!({"processes":{"main":{"run":"always","limits":{"memory":"8MB","cpu":0.1}},
                "once":{"run":"on-demand","limits":{"memory":"8MB","cpu":0.1}},"nat":{"helper":true,"limits":{"memory":"8MB","cpu":0.1}}}}),
            json!({"views":{"home":{"root":"web","fallback":false}},"ui":{"documents":["screens.json"]}}),
        ] {
            assert_eq!(check_manifest(&manifest(more.clone())), [], "{more}");
        }
    }

    #[test]
    fn manifests_that_are_refused_where_it_is_wrong() {
        for (more, at) in [
            (json!({"delivery":"helper"}), "/delivery"),
            (json!({"id":"Hello"}), "/id"),
            (json!({"version":"1.0"}), "/version"),
            (json!({"api":"6"}), "/api"),
            (json!({"server":">=0.9.0"}), "/server"),
            (json!({"status":"incomplete"}), ""),
            (json!({"permissions":[{"capability":"mind.read","why":"Because we can."}]}), "/permissions/0/capability"),
            (json!({"permissions":[{"capability":"network","why":"Reads the weather."}]}), "/permissions/0"),
            (json!({"permissions":[{"capability":"notify","why":"Sends greetings.","hosts":["a.example.com"]}]}), "/permissions/0"),
            (json!({"permissions":[{"capability":"notify","why":"x"}]}), "/permissions/0/why"),
            (json!({"routes":"../secrets.json"}), "/routes"),
            (json!({"routes":"/etc/passwd"}), "/routes"),
            (
                json!({"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"say"},"colour":"red"}]}}),
                "/extends/menus/0/colour",
            ),
            (json!({"extends":{"menus":[{"id":"hi","label":"Hi","menu":"main","run":{"call":"say"}}]}}), "/extends/menus/0/menu"),
            (
                json!({"extends":{"menus":[{"id":"hi","label":"Hi","menu":"admin","run":{"call":"say","page":"x"}}]}}),
                "/extends/menus/0/run",
            ),
            (json!({"data":{"format":2}}), "/data"),
        ] {
            let l = check_manifest(&manifest(more.clone()));
            assert!(l.iter().any(|m| m.pointer == at), "{more}: want a problem at {at:?}, got {l:#?}");
            assert!(l.len() <= 3, "{more}: too much at once: {l:#?}");
        }
    }

    #[test]
    fn every_json_schema_compiles() {
        // The two APIs are OpenAPI documents, which have no $id.
        for (name, text) in ALL.into_iter().filter(|(n, _)| !n.ends_with("-api")) {
            let doc = parse(text);
            assert_eq!(doc["$id"], format!("{BASE}{}.json", name), "{name}");
            ours(text);
        }
    }

    #[test]
    fn withdrawals() {
        let fine = json!({"format":1,"module":"hello","withdrawn":[
            {"version":"1.0.0","severity":"broken","reason":"It loses data.","at":"2026-12-01T10:00:00Z"}]});
        assert_eq!(check_withdrawals(&fine), []);
        assert_eq!(check_withdrawals(&json!({"format":1,"module":"hello","withdrawn":[]})), []);
        for (doc, at) in [
            (json!({"format":2,"module":"hello","withdrawn":[]}), "/format"),
            (json!({"format":1,"module":"Hello","withdrawn":[]}), "/module"),
            (json!({"format":1,"module":"hello"}), ""),
            (
                json!({"format":1,"module":"hello","withdrawn":[{"version":"1.0","severity":"broken","reason":"x","at":"2026-12-01T10:00:00Z"}]}),
                "/withdrawn/0/version",
            ),
            (
                json!({"format":1,"module":"hello","withdrawn":[{"version":"1.0.0","severity":"bad","reason":"x","at":"2026-12-01T10:00:00Z"}]}),
                "/withdrawn/0/severity",
            ),
            (
                json!({"format":1,"module":"hello","withdrawn":[{"version":"1.0.0","severity":"broken","reason":"a\nb","at":"2026-12-01T10:00:00Z"}]}),
                "/withdrawn/0/reason",
            ),
            (
                json!({"format":1,"module":"hello","withdrawn":[{"version":"1.0.0","severity":"broken","reason":"x","at":"yesterday"}]}),
                "/withdrawn/0/at",
            ),
            (json!({"format":1,"module":"hello","withdrawn":[],"more":1}), "/more"),
        ] {
            let l = check_withdrawals(&doc);
            assert!(l.iter().any(|m| m.pointer == at), "{doc}: want a problem at {at:?}, got {l:#?}");
        }
    }

    #[test]
    fn catalogs() {
        let package = json!({"platform":"linux-x64","url":"https://example.com/a.wmod","size":10,"sha256":"a".repeat(64)});
        let version = json!({"version":"1.0.0","channel":"stable","api":"7","server":">=0.10.0-alpha","status":"stable","capabilities":["network"],
            "published":"2026-12-01T10:00:00Z","packages":[package]});
        let module = json!({"id":"hello","name":"Hello","summary":"Says hi.","publisher":format!("ed25519:{}=", "A".repeat(43)),
            "repo":"someone/hello","categories":["tools"],"versions":[version]});
        let fine = json!({"format":7,"modules":[module]});
        assert_eq!(check_catalog(&fine), []);
        assert_eq!(check_catalog(&json!({"format":7,"modules":[]})), []);
        // What a newer tool adds is no mistake.
        let mut more = fine.clone();
        more["extra"] = json!(1);
        more["modules"][0]["more"] = json!(true);
        more["modules"][0]["versions"][0]["packages"][0]["mirror"] = json!("x");
        let picture = json!({"url":"images/a.png","sha256":"a".repeat(64),"size":9,"type":"image/png","width":4,"height":3});
        more["modules"][0]["icon"] = picture.clone();
        more["modules"][0]["screenshots"] = json!([picture]);
        let v = &mut more["modules"][0]["versions"][0];
        v["version"] = json!("2026.12.22-testing.1");
        v["channel"] = json!("testing");
        v["line"] = json!("0.5");
        v["data"] = json!({"format":2,"migratesFrom":1});
        assert_eq!(check_catalog(&more), []);
        for (path, value, at) in [
            ("/format", json!(6), "/format"),
            ("/modules/0/id", json!("Hello"), "/modules/0/id"),
            ("/modules/0/publisher", json!("someone"), "/modules/0/publisher"),
            ("/modules/0/versions", json!([]), "/modules/0/versions"),
            ("/modules/0/versions/0/version", json!("1.0"), "/modules/0/versions/0/version"),
            ("/modules/0/versions/0/version", json!("1.0.0-rc.1"), "/modules/0/versions/0/version"),
            ("/modules/0/versions/0/version", json!("2026.12.22-testing.0"), "/modules/0/versions/0/version"),
            ("/modules/0/versions/0/version", json!("2026.13.1-testing.1"), "/modules/0/versions/0/version"),
            ("/modules/0/versions/0/channel", json!("weekly"), "/modules/0/versions/0/channel"),
            ("/modules/0/versions/0/line", json!("0.5.0"), "/modules/0/versions/0/line"),
            ("/modules/0/versions/0/data", json!({"format":1}), "/modules/0/versions/0/data"),
            (
                "/modules/0/icon",
                json!({"url":"a.gif","sha256":"a".repeat(64),"size":1,"type":"image/gif","width":1,"height":1}),
                "/modules/0/icon/type",
            ),
            ("/modules/0/versions/0/published", json!("yesterday"), "/modules/0/versions/0/published"),
            ("/modules/0/versions/0/changelog", json!("x".repeat(20001)), "/modules/0/versions/0/changelog"),
            ("/modules/0/versions/0/packages/0/sha256", json!("abc"), "/modules/0/versions/0/packages/0/sha256"),
            ("/modules/0/versions/0/packages/0/size", json!(0), "/modules/0/versions/0/packages/0/size"),
            ("/modules/0/versions/0/packages/0/url", json!("../a.wmod"), "/modules/0/versions/0/packages/0/url"),
            ("/modules/0/versions/0/packages/0/url", json!("/a.wmod"), "/modules/0/versions/0/packages/0/url"),
            ("/modules/0/versions/0/packages/0/url", json!("packages/../../a.wmod"), "/modules/0/versions/0/packages/0/url"),
            ("/modules/0/versions/0/packages/0/url", json!("https://"), "/modules/0/versions/0/packages/0/url"),
        ] {
            let mut doc = fine.clone();
            let (parent, key) = path.rsplit_once('/').unwrap();
            doc.pointer_mut(parent).unwrap().as_object_mut().unwrap().insert(key.to_owned(), value);
            let l = check_catalog(&doc);
            assert!(l.iter().any(|m| m.pointer == at), "{path}: want a problem at {at:?}, got {l:#?}");
        }
        let mut changelog = fine;
        changelog["modules"][0]["versions"][0]["changelog"] = json!("x".repeat(20000));
        assert_eq!(check_catalog(&changelog), []);
    }

    #[test]
    fn native_lists_and_ports() {
        let hash = "0123456789abcdef".repeat(4);
        let e = |more: Value| {
            let mut e = json!({"name":"core.so","sha256":hash,"os":"linux","arch":"x86_64","kind":"library","size":1024});
            e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            e
        };
        for ok in [
            json!([]),
            json!([e(json!({}))]),
            json!([e(json!({"kind":"program","size":0,"os":"windows","arch":"aarch64"}))]),
            json!([e(json!({"size":4294967296_u64}))]),
        ] {
            assert_eq!(check_native(&ok), [], "{ok}");
        }
        for (bad, at) in [
            (json!({}), ""),
            (json!([e(json!({"name":""}))]), "/0/name"),
            (json!([e(json!({"name":"../x"}))]), "/0/name"),
            (json!([e(json!({"name":".hidden"}))]), "/0/name"),
            (json!([e(json!({"sha256":"0123"}))]), "/0/sha256"),
            (json!([e(json!({"sha256":hash.to_uppercase()}))]), "/0/sha256"),
            (json!([e(json!({"os":"macOS"}))]), "/0/os"),
            (json!([e(json!({"arch":"arm64"}))]), "/0/arch"),
            (json!([e(json!({"kind":"script"}))]), "/0/kind"),
            (json!([e(json!({"size":4294967297_u64}))]), "/0/size"),
            (json!([e(json!({"size":1.5}))]), "/0/size"),
            (json!([e(json!({"extra":1}))]), "/0/extra"),
            (json!((0..4097).map(|i| e(json!({"name": format!("f{i}")}))).collect::<Vec<_>>()), ""),
        ] {
            let got: Vec<String> = check_native(&bad).into_iter().map(|m| m.pointer).collect();
            assert_eq!(got, [at], "{}", crate::validator::short(&bad));
        }
        // Ports are on a network permission, and on no other.
        let port = |from: u64, to: u64| json!({"protocol":"udp","from":from,"to":to,"why":"The stream needs them."});
        let perm = |c: &str, ports: Value| manifest(json!({"permissions":[{"capability":c,"why":"Because it needs to.","ports":ports}]}));
        assert_eq!(check_manifest(&perm("network.listen.lan", json!([port(5000, 5010)]))), []);
        assert!(!check_manifest(&perm("native.run", json!([port(5000, 5010)]))).is_empty(), "not for native.run");
        assert_eq!(check_manifest(&perm("notify", json!([port(5000, 5010)]))).len(), 1, "only for the home network");
        assert_eq!(check_manifest(&perm("network.listen.lan", json!([]))).len(), 1, "at least one");
        assert_eq!(check_manifest(&perm("network.listen.lan", json!([port(1023, 5010)]))).len(), 1);
        assert_eq!(check_manifest(&perm("network.listen.lan", json!([port(5000, 65536)]))).len(), 1);
        assert_eq!(
            check_manifest(&perm("network.listen.lan", json!((0..5).map(|i| port(5000 + i * 10, 5005 + i * 10)).collect::<Vec<_>>())))
                .len(),
            1
        );
        assert_eq!(check_manifest(&manifest(json!({"native":"native.json"}))), []);
        assert!(!check_manifest(&manifest(json!({"native":"../native.json"}))).is_empty(), "inside the package");
    }

    #[test]
    fn bridge_messages() {
        for m in [
            json!({"jsonrpc":"2.0","id":1,"method":"hello"}),
            json!({"jsonrpc":"2.0","id":2,"method":"call","params":{"operation":"say","path":{"id":4},"body":[1]}}),
            json!({"jsonrpc":"2.0","id":2,"result":null}),
            json!({"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"no"}}),
            json!({"jsonrpc":"2.0","method":"visibility","params":{}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"1"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"1","kind":"thumbnail","width":4096}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"1","kind":"motion"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"images","params":{"items":["1","2"],"kind":"thumbnail","width":300}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close"}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"live"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"clip"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"stream":"/api/v2/module-transcodes/a1/index.m3u8"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"clip","path":{"id":4},"query":{"t":3,"hd":true,"q":"x"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"room","path":{"id":4},"query":{"since":"x","n":3,"all":true}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{"text":"hello"}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{"text":"x".repeat(1 << 20)}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"https://example.com/a?b=1"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"mailto:someone@example.com"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"stats-cpu.csv","type":"text/csv; charset=utf-8","data":"a,b\n1,2\n"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"x.json","type":"application/json","data":"x".repeat(MAX_SAVE - 2)}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":{"folders":["/media/films"]}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":null}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":"x".repeat(MAX_CLOSE_RESULT - 2)}}),
        ] {
            assert_eq!(check_bridge(&m), [], "{m}");
        }
        for m in [
            json!({"jsonrpc":"2.0","id":1,"method":"token"}),
            json!({"jsonrpc":"2.0","id":2,"method":"call"}),
            json!({"jsonrpc":"2.0","id":2,"method":"call","params":{"operation":"../x"}}),
            json!({"jsonrpc":"2.0","id":2,"method":"navigate","params":{"url":"https://example.com"}}),
            json!({"jsonrpc":"2.0","id":2,"result":1,"error":{"code":1,"message":"both"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image"}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{}}),
            json!({"jsonrpc":"2.0","id":3,"method":"images","params":{"items":[]}}),
            json!({"jsonrpc":"2.0","id":3,"method":"images","params":{"items":["1","1"]}}),
            json!({"jsonrpc":"2.0","id":3,"method":"images","params":{"items":["1"],"kind":"motion"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","kind":"primary"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","kind":"video"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","width":4097}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","width":0}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","url":"https://example.com/x.png"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"folders":["/a"]}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media"}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"stream":"/api/v2/users"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"a","stream":"/api/v2/module-transcodes/a1/index.m3u8"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"../x"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"a","url":"https://example.com/a.mp4"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket"}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"../x"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"a","url":"ws://example.com"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"a","path":{"id":[1]}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy"}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{"text":1}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{"text":"x".repeat((1 << 20) + 1)}}),
            json!({"jsonrpc":"2.0","id":8,"method":"copy","params":{"text":"a","html":"b"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open"}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"javascript:alert(1)"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"ftp://example.com/a"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"/relative"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"https://example.com/a b"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":format!("https://example.com/{}", "a".repeat(2048))}}),
            json!({"jsonrpc":"2.0","id":9,"method":"open","params":{"url":"https://example.com","target":"_self"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save"}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"../a.csv","type":"text/csv","data":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a/b.csv","type":"text/csv","data":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/html<script>","data":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv","data":"","path":"/etc"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv","data":"x".repeat(MAX_SAVE - 1)}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":"x".repeat(MAX_CLOSE_RESULT - 1)}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":"y".repeat(70000)}}),
        ] {
            assert_ne!(check_bridge(&m), [], "{m}");
        }
    }

    const TOKENS: &str = r##"{"surface":"#111","surfaceRaised":"#222","text":"#eee","textMuted":"#999","accent":"#38f","onAccent":"#fff","border":"#333","field":"#181818","danger":"#e55","focus":"#8cf","radius":8,"font":"system-ui, sans-serif"}"##;

    #[test]
    fn the_calls_of_a_view_are_checked() {
        let call = |method: &str, params: Value| json!({"jsonrpc":"2.0","id":9,"method":method,"params":params});
        let big = "x".repeat(MAX_NAVIGATE_PARAMS);
        for m in [
            call("save", json!({"name":"a.bin","type":"application/octet-stream","data":{"byteLength":MAX_SAVE}})),
            call("save", json!({"name":"a.bin","type":"application/octet-stream","data":{"byteLength":0}})),
            call("navigate", json!({"view":"detail"})),
            call("navigate", json!({"view":"detail","params":{"id":"4","n":2,"on":true}})),
            call("navigate", json!({"page":"home","params":{}})),
            call("play", json!({"item":"1"})),
            call("play", json!({"item":"1","at":12.5,"mini":true})),
            call("play", json!({"stream":"https://example.com/live.m3u8","mini":false})),
            call("cast", json!({})),
            json!({"jsonrpc":"2.0","id":9,"method":"cast"}),
            call("cast", json!({"item":"1"})),
            call("cast", json!({"key":"station/7"})),
            call("share", json!({"item":"1"})),
            call("share", json!({"items":["1","2"],"title":"Album"})),
            json!({"jsonrpc":"2.0","method":"params","params":{"params":{"id":"5"}}}),
            call("cast", json!({"view":"player","params":{"a":1}})),
            call("image", json!({"item":"1","kind":"logo"})),
            call("pickImage", json!({"kind":"logo"})),
            call("pickImage", json!({"kind":"logo","query":"x".repeat(100)})),
            call("storage.get", json!({"key":"k"})),
            call("storage.get", json!({"key":"k".repeat(128)})),
            call("storage.set", json!({"key":"k","value":{"a":[1,2,null]}})),
            call("storage.set", json!({"key":"k","value":null})),
            call("storage.remove", json!({"key":"k"})),
            call("storage.keys", json!({})),
            json!({"jsonrpc":"2.0","id":9,"method":"storage.keys"}),
            call("settings.get", json!({})),
            call("settings.save", json!({"values":{"a":1}})),
            json!({"jsonrpc":"2.0","method":"theme.changed","params":{"mode":"light","tokens":serde_json::from_str::<Value>(TOKENS).unwrap()}}),
            json!({"jsonrpc":"2.0","method":"settings","params":{"values":{"a":1}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"back"}),
            json!({"jsonrpc":"2.0","id":3,"method":"back","params":{}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"play"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"seek","value":30.5}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"volume","value":0}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"volume","value":1}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"next"}}),
            json!({"jsonrpc":"2.0","id":4,"result":true}),
            json!({"jsonrpc":"2.0","id":4,"result":"refused"}),
            json!({"jsonrpc":"2.0","method":"controls","params":{"actions":[]}}),
            json!({"jsonrpc":"2.0","method":"controls","params":{"actions":["play","pause","seek","skip","stop","next","previous","volume"]}}),
        ] {
            assert_eq!(check_bridge(&m), [], "{m}");
        }
        for m in [
            call("save", json!({"name":"a.bin","type":"application/octet-stream","data":{"byteLength":MAX_SAVE + 1}})),
            call("save", json!({"name":"a.bin","type":"application/octet-stream","data":[1,2]})),
            call("save", json!({"name":"a.bin","type":"application/octet-stream","data":7})),
            call("navigate", json!({})),
            call("cast", json!({"item":"1","key":"b"})),
            call("share", json!({})),
            call("share", json!({"item":"1","items":["1"]})),
            call("share", json!({"items":[]})),
            json!({"jsonrpc":"2.0","method":"params","params":{"id":"5"}}),
            call("navigate", json!({"view":"a","page":"b"})),
            call("navigate", json!({"item":"1"})),
            call("navigate", json!({"view":"../a"})),
            call("navigate", json!({"view":"a","params":{"x":[1]}})),
            call("navigate", json!({"view":"a","params":{"x":null}})),
            call("navigate", json!({"view":"a","params":{"x":big}})),
            call("play", json!({})),
            call("play", json!({"item":"a","stream":"https://example.com/a"})),
            call("play", json!({"stream":"file:///etc/passwd"})),
            call("play", json!({"item":"a","at":-1})),
            call("play", json!({"item":"a","position":3})),
            call("play", json!({"item":"a","mini":"yes"})),
            call("cast", json!({"item":"a","view":"b"})),
            call("cast", json!({"device":"tv"})),
            call("image", json!({"item":"a","kind":"icon"})),
            call("storage.get", json!({})),
            call("storage.get", json!({"key":""})),
            call("storage.get", json!({"key":"k".repeat(129)})),
            call("storage.set", json!({"key":"k"})),
            call("storage.set", json!({"key":"k","value":"x".repeat(MAX_STORAGE_VALUE)})),
            call("storage.keys", json!({"key":"k"})),
            call("settings.save", json!({})),
            call("settings.get", json!({"a":1})),
            json!({"jsonrpc":"2.0","method":"theme.changed","params":{}}),
            json!({"jsonrpc":"2.0","method":"settings","params":{}}),
            json!({"jsonrpc":"2.0","method":"back"}),
            json!({"jsonrpc":"2.0","method":"controls"}),
            json!({"jsonrpc":"2.0","method":"controls","params":{}}),
            json!({"jsonrpc":"2.0","method":"controls","params":{"actions":["play","play"]}}),
            json!({"jsonrpc":"2.0","method":"controls","params":{"actions":["rewind"]}}),
            json!({"jsonrpc":"2.0","id":3,"method":"controls","params":{"actions":["play"]}}),
            json!({"jsonrpc":"2.0","id":3,"method":"back","params":{"x":1}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control"}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"rewind"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"seek"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"seek","value":-1}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"volume","value":1.5}}),
            json!({"jsonrpc":"2.0","id":4,"method":"control","params":{"action":"play","value":1}}),
        ] {
            assert_ne!(check_bridge(&m), [], "{m:.200}");
        }
        // What no longer is: back is a request now, not a notification.
        assert_ne!(check_bridge(&json!({"jsonrpc":"2.0","method":"back"})), []);
    }

    #[test]
    fn a_view_picks_an_image_with_the_hosts_chooser() {
        let call = |params: Value| json!({"jsonrpc":"2.0","id":9,"method":"pickImage","params":params});
        for bad in [
            json!({}),
            json!({"kind":"poster"}),
            json!({"kind":"logo","query":"x".repeat(101)}),
            json!({"kind":"logo","query":3}),
            json!({"kind":"logo","more":1}),
        ] {
            assert_ne!(check_bridge(&call(bad.clone())), [], "{bad:.60}");
        }
        assert_ne!(check_bridge(&json!({"jsonrpc":"2.0","id":9,"method":"pickImage"})), [], "params are required");
        for fine in [Value::Null, json!({"ref":"logo-1"}), json!({"none":true})] {
            assert_eq!(check_pick_image_result(&fine), [], "{fine}");
        }
        for bad in [json!({}), json!({"none":false}), json!({"ref":""}), json!({"ref":"a","none":true}), json!("a"), json!({"url":"x"})] {
            assert_ne!(check_pick_image_result(&bad), [], "{bad}");
        }
    }

    #[test]
    fn the_hello_answer_says_what_the_view_runs_on() {
        let hello = |device: Value| {
            let mut v = json!({"api":"7.0","module":"m","view":"v","person":{"id":"1","name":"A","admin":true},"theme":{"mode":"light","tokens":serde_json::from_str::<Value>(TOKENS).unwrap()},"locale":"en"});
            if !device.is_null() {
                v["device"] = device;
            }
            v
        };
        for d in ["tv", "phone", "tablet", "desktop", "web"] {
            assert_eq!(check_hello_result(&hello(json!(d))), [], "{d}");
        }
        for bad in [Value::Null, json!("watch"), json!("")] {
            assert_ne!(check_hello_result(&hello(bad.clone())), [], "{bad}");
        }
    }

    #[test]
    fn the_theme_has_exactly_the_tokens_every_host_gives() {
        let hello = |tokens: Value| json!({"api":"7.0","module":"m","view":"v","person":{"id":"1","name":"A","admin":true},"device":"desktop","theme":{"mode":"light","tokens":tokens},"locale":"en"});
        let fine: Value = serde_json::from_str(TOKENS).unwrap();
        assert_eq!(check_hello_result(&hello(fine.clone())), []);
        for k in fine.as_object().unwrap().keys() {
            let mut less = fine.clone();
            less.as_object_mut().unwrap().remove(k);
            assert_ne!(check_hello_result(&hello(less)), [], "{k} is required");
        }
        let mut more = fine.clone();
        more["shadow"] = json!("none");
        assert_ne!(check_hello_result(&hello(more)), [], "no more tokens");
        let mut text = fine.clone();
        text["radius"] = json!("8px");
        assert_ne!(check_hello_result(&hello(text)), [], "radius is a number");
        let mut num = fine;
        num["accent"] = json!(3);
        assert_ne!(check_hello_result(&hello(num)), [], "colours are strings");
        assert_ne!(check_hello_result(&hello(json!({}))), []);
        let mut who = hello(serde_json::from_str(TOKENS).unwrap());
        who["person"] = json!({"name":"A","admin":true});
        assert_ne!(check_hello_result(&who), [], "the person has an id");
    }

    #[test]
    fn binary_answers_and_a_views_storage() {
        for t in
            ["image/png", "image/svg+xml", "audio/mpeg", "video/mp4; codecs=avc1", "application/octet-stream", "IMAGE/JPEG", " audio/ogg "]
        {
            assert!(is_binary_type(t), "{t}");
        }
        for t in [
            "application/json",
            "text/plain",
            "text/html; charset=utf-8",
            "application/pdf",
            "image",
            "image/",
            "",
            "imagex/png",
            "application/octet-stream2",
        ] {
            assert!(!is_binary_type(t), "{t}");
        }
        // The list is the schema's own.
        let schema = parse(VIEW_BRIDGE);
        let said: Vec<&str> =
            schema["$defs"]["callResult"]["x-witty-binary-types"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(said, BINARY_TYPES);

        let mut kept = std::collections::BTreeMap::new();
        assert!(storage_fits(&kept, "a", &json!("x".repeat(MAX_STORAGE_VALUE - 2))).is_ok());
        assert!(storage_fits(&kept, "a", &json!("x".repeat(MAX_STORAGE_VALUE))).is_err(), "one value is at most 64 KB");
        for i in 0..15 {
            kept.insert(format!("k{i}"), json!("x".repeat(MAX_STORAGE_VALUE - 100)));
        }
        assert!(storage_fits(&kept, "b", &json!("y".repeat(MAX_STORAGE_VALUE - 100))).is_ok());
        kept.insert("b".to_owned(), json!("y".repeat(MAX_STORAGE_VALUE - 100)));
        assert!(storage_fits(&kept, "c", &json!("z".repeat(2000))).is_err(), "all keys count, to 1 MiB");
        assert!(storage_fits(&kept, "b", &json!("y".repeat(200))).is_ok(), "a key that is set again is replaced");
    }

    #[test]
    fn a_reader_view_has_calls_for_its_book() {
        let say = |method: &str, params: Value| {
            let mut m = json!({"jsonrpc":"2.0","id":7,"method":method});
            if !params.is_null() {
                m["params"] = params;
            }
            m
        };
        for (method, params) in [
            ("reader.info", Value::Null),
            ("reader.info", json!({})),
            ("reader.page", json!({"n":0})),
            ("reader.page", json!({"n":100000})),
            ("reader.file", Value::Null),
            ("reader.chapter", json!({"path":"OEBPS/one.xhtml"})),
            ("reader.search", json!({"q":"lantern"})),
            ("reader.words", json!({"n":3})),
            ("reader.progress", json!({"position":2.5,"total":12})),
            ("reader.report", json!({"level":"warn","message":"a chapter could not be loaded"})),
            (
                "reader.report",
                json!({"level":"error","message":"x".repeat(MAX_REPORT_MESSAGE),"detail":{"stack":"Failed to fetch","page":"3"}}),
            ),
        ] {
            let m = say(method, params);
            assert_eq!(check_bridge(&m), [], "{m}");
        }
        for (method, params) in [
            ("reader.thing", Value::Null),
            ("reader.info", json!({"item":"2"})),
            ("reader.file", json!({"item":"2"})),
            ("reader.page", Value::Null),
            ("reader.page", json!({})),
            ("reader.page", json!({"n":-1})),
            ("reader.page", json!({"n":1.5})),
            ("reader.page", json!({"n":"3"})),
            ("reader.page", json!({"n":0,"item":"2"})),
            ("reader.chapter", json!({"path":""})),
            ("reader.chapter", json!({"path":"x".repeat(1001)})),
            ("reader.chapter", json!({"path":"a.xhtml","url":"https://example.com"})),
            ("reader.words", json!({})),
            ("reader.words", json!({"n":-1})),
            ("reader.search", json!({})),
            ("reader.search", json!({"q":""})),
            ("reader.search", json!({"q":"x".repeat(201)})),
            ("reader.progress", json!({"position":2})),
            ("reader.progress", json!({"position":-1,"total":3})),
            ("reader.progress", json!({"position":"2","total":3})),
            ("reader.report", json!({"level":"error"})),
            ("reader.report", json!({"level":"fatal","message":"no"})),
            ("reader.report", json!({"level":"error","message":""})),
            ("reader.report", json!({"level":"error","message":"x".repeat(MAX_REPORT_MESSAGE + 1)})),
            ("reader.report", json!({"level":"error","message":"a","detail":{"text":"a book's words"}})),
            ("reader.report", json!({"level":"error","message":"a","detail":{"stack":"x".repeat(2001)}})),
        ] {
            let m = say(method, params);
            assert_ne!(check_bridge(&m), [], "{m:.200}");
        }
        let methods: Vec<String> = parse(VIEW_BRIDGE)["$defs"]["request"]["properties"]["method"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str().filter(|m| m.starts_with("reader.")).map(str::to_owned))
            .collect();
        assert_eq!(methods, READER_METHODS, "the schema and READER_METHODS name the same calls");
    }

    #[test]
    fn a_reader_view_is_opened_with_its_book() {
        let fine =
            json!({"item":"11","format":"epub","start":2.25,"key":"11","book":{"title":"A made-up novel","author":"Nobody","year":null}});
        assert_eq!(check_reader_params(&fine), []);
        let mut comic = fine.clone();
        comic["format"] = json!("cbz");
        comic["reading"] = json!("rtl");
        comic["book"] = json!({"title":"x","more":"a host may add facts"});
        assert_eq!(check_reader_params(&comic), []);
        let mut other = fine.clone();
        other["format"] = json!("djvu");
        assert_eq!(check_reader_params(&other), [], "a format a reader claims");
        for (at, value) in [
            ("/item", json!("")),
            ("/format", json!("EPUB")),
            ("/format", json!("")),
            ("/reading", json!("up")),
            ("/start", json!(-1)),
            ("/start", json!("0")),
            ("/key", json!("")),
            ("/book", json!({})),
            ("/book", json!({"title":1})),
            ("/book/year", json!("1999")),
        ] {
            let mut bad = fine.clone();
            let (parent, key) = at.rsplit_once('/').unwrap();
            bad.pointer_mut(if parent.is_empty() { "" } else { parent })
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert(key.to_owned(), value.clone());
            assert_ne!(check_reader_params(&bad), [], "{at} {value}");
        }
        for gone in ["item", "format", "start", "key", "book"] {
            let mut bad = fine.clone();
            bad.as_object_mut().unwrap().remove(gone);
            assert_ne!(check_reader_params(&bad), [], "without {gone}");
        }
        // It fits in what hello may carry.
        assert!(fine.to_string().len() < MAX_VIEW_PARAMS);
    }

    #[test]
    fn what_a_reader_call_answers_has_a_shape() {
        let url = json!({"url":"http://127.0.0.1:8080/api/reader/9/page/0?ticket=t"});
        for (method, answer) in [
            ("reader.info", json!({"pages":5})),
            ("reader.info", json!({"spine":["a.xhtml"],"toc":[{"title":"One","href":"a.xhtml"}],"words":[10]})),
            ("reader.page", url.clone()),
            ("reader.chapter", url.clone()),
            ("reader.file", json!({"url":"http://127.0.0.1:8080/api/reader/10/file?ticket=t","size":412})),
            ("reader.search", json!({"hits":[{"chapter":1,"snippet":"s","quote":"q","prefix":"p"}]})),
            ("reader.words", json!({"words":[{"text":"Once","box":[72,72,30.5,12]},{"text":"upon","box":[105,72,28,12],"after":"line"}]})),
            ("reader.words", json!({"words":[]})),
            ("reader.progress", json!({})),
            ("reader.report", json!({})),
        ] {
            assert_eq!(check_reader_result(method, &answer), [], "{method} {answer}");
        }
        for (method, answer) in [
            ("reader.page", json!({})),
            ("reader.page", json!({"url":"javascript:alert(1)"})),
            ("reader.file", json!({"url":"http://h/x"})),
            ("reader.file", json!({"url":"http://h/x","size":-1})),
            (
                "reader.search",
                json!({"hits":(0..201).map(|_| json!({"chapter":0,"snippet":"","quote":"","prefix":""})).collect::<Vec<_>>()}),
            ),
            ("reader.words", json!({"words":[{"text":"Once","box":[72,72]}]})),
            ("reader.thing", json!({})),
        ] {
            assert_ne!(check_reader_result(method, &answer), [], "{method} {answer:.100}");
        }
    }

    #[test]
    fn the_hello_answer_carries_what_opened_the_view() {
        let hello = |params: Value| {
            let mut v = json!({"api":"7.0","module":"m","view":"v","person":{"id":"2","name":"Sam","profile":"Sam","admin":true},"device":"tv","theme":{"mode":"dark","tokens":{"surface":"#111","surfaceRaised":"#222","text":"#eee","textMuted":"#999","accent":"#38f","onAccent":"#fff","border":"#333","field":"#181818","danger":"#e55","focus":"#8cf","radius":8,"font":"system-ui, sans-serif"}},"locale":"en"});
            if !params.is_null() {
                v["params"] = params;
            }
            v
        };
        for fine in [Value::Null, json!({}), json!({"library":"12"}), json!({"text":"x".repeat(MAX_VIEW_PARAMS - 12)})] {
            assert_eq!(check_hello_result(&hello(fine.clone())), [], "{fine}");
        }
        for bad in [json!([1]), json!("12"), json!({"text":"x".repeat(MAX_VIEW_PARAMS)})] {
            assert_ne!(check_hello_result(&hello(bad.clone())), [], "{bad:.60}");
        }
        assert_ne!(check_hello_result(&json!({"api":"7.0"})), []);
    }

    #[test]
    fn a_view_that_gives_folders_closes_with_paths() {
        assert_eq!(check_gives_folders(&json!({"folders":[]})), []);
        assert_eq!(check_gives_folders(&json!({"folders":["/media/a","C:\\Movies"]})), []);
        for bad in [
            json!(null),
            json!({}),
            json!({"folders":"/a"}),
            json!({"folders":[1]}),
            json!({"folders":[""]}),
            json!({"folders":["/a"],"other":1}),
        ] {
            assert_ne!(check_gives_folders(&bad), [], "{bad}");
        }
    }

    /// Every contract kept in schemas/7/features is in the form of feature.json, and its
    /// examples fit its own request and response schemas.
    #[test]
    fn every_shipped_feature_contract_is_well_formed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/7/features");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let doc = parse(&std::fs::read_to_string(&path).unwrap());
            assert_eq!(check_feature(&doc), [], "{}", path.display());
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            assert_eq!(doc["name"], json!(stem), "the file is named after its feature: {}", path.display());
            seen += 1;
        }
        assert!(seen >= 3, "found {seen} contracts in {}", dir.display());
    }

    #[test]
    fn a_feature_contract_is_checked() {
        let good = parse(EXAMPLE_FEATURE);
        assert_eq!(check_feature(&good), []);
        assert!(feature_call(&good, "echo").is_some() && feature_call(&good, "nope").is_none());
        let with = |f: &dyn Fn(&mut Value)| {
            let mut d = good.clone();
            f(&mut d);
            check_feature(&d)
        };
        // An event's type is kebab-case, as a module emits it; an example may expect a problem.
        assert_eq!(with(&|d| d["events"] = json!([{"type": "channels-changed", "data": true}])), []);
        assert_eq!(
            with(&|d| d["calls"][0]["examples"] = json!([{"request": {"text": "x"}, "problem": {"status": 404, "code": "WM4001"}}])),
            []
        );
        // An example may run as one of witty test's three people, and no other.
        for who in ["admin", "adult", "kid"] {
            assert_eq!(with(&|d| d["calls"][0]["examples"][0]["as"] = json!(who)), [], "{who}");
        }
        assert!(with(&|d| d["calls"][0]["examples"][0]["as"] = json!("owner")).iter().any(|m| m.pointer == "/calls/0/examples/0/as"));
        for (what, at) in [
            (with(&|d| drop(d.as_object_mut().unwrap().remove("calls"))), ""),
            (with(&|d| d["name"] = json!("Echo")), "/name"),
            (with(&|d| d["version"] = json!("1")), "/version"),
            (with(&|d| d["calls"][0]["examples"] = json!([])), "/calls/0/examples"),
            (with(&|d| d["calls"][0]["name"] = json!("Echo it")), "/calls/0/name"),
            (with(&|d| d["calls"][0]["request"] = json!({"type": "nonsense"})), "/calls/0/request"),
            (with(&|d| d["calls"][0]["examples"][0]["request"] = json!({"text": 1})), "/calls/0/examples/0/request/text"),
            (with(&|d| d["calls"][0]["examples"][0]["response"] = json!({"text": "hi"})), "/calls/0/examples/0/response"),
            (with(&|d| d["calls"] = json!([good["calls"][0], good["calls"][0]])), "/calls/1/name"),
            (with(&|d| d["extra"] = json!(1)), "/extra"),
            (with(&|d| d["events"] = json!([{"type": "channelsChanged", "data": true}])), "/events/0/type"),
            (with(&|d| d["calls"][0]["examples"][0]["problem"] = json!({"status": 404})), "/calls/0/examples/0"),
            (
                with(&|d| d["calls"][0]["examples"] = json!([{"request": {"text": "x"}, "problem": {"status": 200}}])),
                "/calls/0/examples/0/problem/status",
            ),
        ] {
            assert!(what.iter().any(|m| m.pointer == at), "want a problem at {at:?}, got {what:#?}");
        }
    }

    #[test]
    fn every_call_names_a_known_capability() {
        let caps = capabilities();
        let names: Vec<&str> = caps.iter().map(|c| c.name.as_str()).collect();
        let allowed: Vec<String> = serde_json::from_value(parse(CAPABILITIES)["$defs"]["name"]["enum"].clone()).unwrap();
        assert_eq!(names, allowed, "the enum and the catalogue list the same capabilities");
        assert!(caps.iter().all(|c| !c.summary.is_empty() && !c.since.is_empty()));
        let ops: Vec<Value> = parse(HOST_API)["paths"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|o| o.as_object().unwrap().values().cloned().collect::<Vec<_>>())
            .collect();
        let needs = |ids: &[&str], capability: &str| {
            assert!(names.contains(&capability), "{capability} is a capability");
            for id in ids {
                let op = ops.iter().find(|o| o["operationId"] == *id).unwrap_or_else(|| panic!("{id} is a call"));
                assert_eq!(op["x-witty-capability"], capability, "{id} needs {capability}");
            }
        };
        needs(&["listPlaces", "listFolder"], "files.browse");
        needs(&["getItem", "listItems", "listFacets"], "library.read");
        needs(
            &["createLibrary", "renameLibrary", "deleteLibrary", "putLibraryItems", "deleteItem", "putItemPicture", "deleteItemPicture"],
            "library.write",
        );
        needs(&["putLibraryFile", "deleteLibraryFile"], "library.files.write");
        needs(&["itemsAllowed"], "library.read");
        needs(&["writeBeside", "readBeside", "deleteBeside"], "files.writeBeside");
        needs(&["getItemLocation"], "media.read.direct");
        needs(&["getEncoders"], "transcode");
        needs(&["getContainerEngine"], "containers");
        needs(&["putItemReaction"], "reactions.write");
        let hook = &parse(HOST_API)["webhooks"]["item.reaction.changed"]["post"];
        assert_eq!(hook["x-witty-capability"], "reactions.read", "hearing a reaction needs reactions.read");
        assert_eq!(hook["x-witty-event"], "item.reaction.changed");
        needs(&["endTranscode", "getTranscode"], "transcode");
        let hook = &parse(HOST_API)["webhooks"]["user.limits.changed"]["post"];
        assert_eq!(hook["x-witty-capability"], "users.read", "hearing whose limits changed needs users.read");
        needs(&["listUsers", "getUserLimits"], "users.read");
        needs(&["startSession", "changeSession", "endSession"], "sessions");
        needs(&["addAudit", "listAudit"], "audit");
        let ticket = ops.iter().find(|o| o["operationId"] == "createTicket").expect("createTicket is a call");
        assert!(ticket.get("x-witty-capability").is_none(), "tickets need no capability");
        assert!(names.contains(&"history.read"), "history.read is a capability");
        needs(&["getStatsCatalog", "getStatsNow", "getStatsHistory", "getStatsDrives", "getStatsReport"], "stats.read");
        for (path, ops) in parse(HOST_API)["paths"].as_object().unwrap() {
            for (method, op) in ops.as_object().unwrap() {
                assert!(op["operationId"].is_string() && op["x-witty-since"].is_string(), "{method} {path}");
                if let Some(c) = op["x-witty-capability"].as_str() {
                    for c in c.split('|') {
                        assert!(names.contains(&c), "{method} {path}: {c}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_person_has_a_string_id_an_age_ceiling_and_kinds_off() {
        let api = parse(MODULE_API);
        let person = &api["components"]["schemas"]["Person"];
        assert_eq!(
            (person["properties"]["id"]["type"].as_str(), person["properties"]["id"]["maxLength"].as_i64()),
            (Some("string"), Some(128))
        );
        assert_eq!(person["properties"]["maxAge"]["type"], "integer");
        let all = &api["components"]["schemas"];
        assert_eq!(all["PersonKindsOff"]["enum"], json!(["game", "video", "music", "read"]));
        assert_eq!(all["PersonChannelsOff"]["enum"], json!(["library", "tuner"]));
        // A person's limits alone are the same fields, and nothing else about the person.
        let limits = &all["PersonLimits"];
        let mut names: Vec<_> = limits["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["channelsOff", "kindsOff", "limited", "limits", "maxAge"]);
        for name in names {
            assert_eq!(limits["properties"][name], person["properties"][name], "{name}");
            let needs = |s: &Value| s["required"].as_array().unwrap().contains(&json!(name));
            assert_eq!(needs(limits), needs(person), "{name}");
        }
        let required: Vec<&str> = person["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(required.contains(&"kindsOff") && !required.contains(&"maxAge"), "{required:?}");
        // No person id of the Host API is a number any more.
        let host = parse(HOST_API);
        for (name, schema) in host["components"]["schemas"].as_object().unwrap() {
            for key in ["person", "user", "userId"] {
                // (Settings.person is what the person set: an object.)
                if let Some(p) = schema["properties"].get(key).filter(|p| p["type"] != "object") {
                    assert_eq!(p["type"], "string", "{name}.{key}");
                }
            }
        }
        let set = &host["components"]["schemas"]["Settings"];
        assert!(set["properties"]["set"].is_object() && set["properties"]["personSet"].is_object());
        assert!(set["required"].as_array().unwrap().contains(&json!("set")));
    }

    #[test]
    fn settings_split_by_who_sets_them() {
        let schema = json!({"type":"object","required":["a","b"],"additionalProperties":false,"properties":{
            "a":{"type":"string"},
            "b":{"type":"integer","default":3,"x-witty-scope":"person"},
            "c":{"type":"boolean","x-witty-scope":"server"}}});
        assert_eq!(person_settings(&schema), ["b"]);
        let (server, person) = split_settings(&schema);
        assert_eq!(server["required"], json!(["a"]));
        assert_eq!(server["properties"].as_object().unwrap().keys().collect::<Vec<_>>(), ["a", "c"]);
        assert_eq!(person["properties"].as_object().unwrap().keys().collect::<Vec<_>>(), ["b"]);
        assert!(person.get("required").is_none());
        let v = compile(&person).unwrap();
        assert_eq!(mismatches(&v, &json!({"b": 4})), []);
        assert_ne!(mismatches(&v, &json!({"a": "x"})), [], "a server property isn't allowed");
        assert_ne!(mismatches(&v, &json!({"b": "x"})), []);
        assert_eq!(split_settings(&json!({})).0, json!({}));
        // Each half keeps the order that the schema has them in, which is the order they are shown in.
        let mixed = json!({"properties":{"z":{"x-witty-scope":"person"},"s":{},"y":{"x-witty-scope":"person"},"t":{},
            "a":{"x-witty-scope":"person"},"b":{"x-witty-scope":"person"},"c":{}}});
        let names = |v: &Value| v["properties"].as_object().unwrap().keys().cloned().collect::<String>();
        let (server, person) = split_settings(&mixed);
        assert_eq!((names(&server), names(&person)), ("stc".into(), "zyab".into()));
    }

    #[test]
    fn a_name_may_need_others() {
        let v = compile(&json!({"dependentRequired":{"a":["b"]}})).unwrap();
        for (given, good) in [(json!({}), true), (json!({"b":1}), true), (json!({"a":1,"b":1}), true), (json!({"a":1}), false)] {
            assert_eq!(mismatches(&v, &given).is_empty(), good, "{given}");
        }
    }

    #[test]
    fn a_keyword_outside_the_subset_is_refused_by_name() {
        for (schema, word) in [
            (json!({"dependentSchemas":{"a":true}}), "dependentSchemas"),
            (json!({"properties":{"a":{"minContains":2}}}), "minContains"),
            (json!({"$ref":"#/$defs/x","$defs":{"x":{"$dynamicRef":"#a"}}}), "$dynamicRef"),
            (json!({"typo":1}), "typo"),
        ] {
            let e = compile(&schema).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
        assert!(compile(&json!({"description":"x","x-other":1,"$comment":"y"})).is_ok());
        assert!(compile(&json!({"$ref":"https://example.com/other.json"})).is_err());
    }

    #[test]
    fn a_value_may_be_limited_in_bytes_and_evaluated_properties_are_counted() {
        let v = compile(&json!({"type":"string","x-witty-max-bytes":6})).unwrap();
        assert_eq!(mismatches(&v, &json!("abcd")), []);
        let m = mismatches(&v, &json!("abcde"));
        assert_eq!((m[0].keyword.as_str(), m[0].message.as_str()), ("x-witty-max-bytes", "it is more than 6 bytes of JSON"));
        let v = compile(&json!({"properties":{"a":true},"allOf":[{"properties":{"b":true}}],"unevaluatedProperties":false})).unwrap();
        assert_eq!(mismatches(&v, &json!({"a":1,"b":2})), []);
        assert_eq!(mismatches(&v, &json!({"a":1,"c":2}))[0].pointer, "/c");
    }
}
