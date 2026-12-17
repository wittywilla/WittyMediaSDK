// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The published contract of the module system: the manifest's JSON Schema, the Host API and
//! Module API as OpenAPI 3.1, the view bridge and the capability catalogue.
//!
//! They are the source of truth. The Rust SDK is generated from them (crate `witty-gen`), hosts implement them, and every tool checks against them. A published version
//! never changes in a way that breaks what used it: within API 7 a schema only gains optional
//! parts.

use jsonschema::{Registry, ValidationError, Validator, error::ValidationErrorKind as Kind};
use serde_json::Value;
use std::sync::LazyLock;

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

/// The most text, in bytes, that `save` may carry.
pub const MAX_SAVE_TEXT: usize = 8 * 1024 * 1024;

/// The most JSON, written out, that the `params` of the `hello` result may be.
pub const MAX_VIEW_PARAMS: usize = 16 * 1024;

/// The most ink (an annotation's `data`), in bytes, that a reader may keep in one annotation.
pub const MAX_ANNOTATION_DATA: usize = 256 * 1024;

/// How many annotations a person may have in one book.
pub const MAX_ANNOTATIONS: usize = 10_000;

/// The most JSON, written out, of the reader settings a person keeps.
pub const MAX_READER_SETTINGS: usize = 16 * 1024;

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

fn too_big(pointer: &str, what: &str, max: usize) -> Mismatch {
    Mismatch {
        pointer: pointer.into(),
        keyword: "x-witty-max-bytes".into(),
        message: format!("{what} is more than {} KB of JSON", max / 1024),
    }
}

/// Checks a message of the view bridge: its shape, and the sizes a schema can't say (the result
/// of `close` is at most [`MAX_CLOSE_RESULT`] bytes).
pub fn check_bridge(message: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| ours(VIEW_BRIDGE));
    let mut found = mismatches(&V, message);
    if message["method"] == "close"
        && let Some(r) = message["params"].get("result")
        && r.to_string().len() > MAX_CLOSE_RESULT
    {
        found.push(too_big("/params/result", "the result", MAX_CLOSE_RESULT));
    }
    if message["method"] == "save"
        && let Some(s) = message["params"]["text"].as_str()
        && s.len() > MAX_SAVE_TEXT
    {
        found.push(Mismatch {
            pointer: "/params/text".into(),
            keyword: "x-witty-max-bytes".into(),
            message: format!("the text is more than {} MB", MAX_SAVE_TEXT >> 20),
        });
    }
    let reader_data = |at: &str, v: Option<&Value>| {
        v.and_then(Value::as_str).filter(|d| d.len() > MAX_ANNOTATION_DATA).map(|_| too_big(at, "the ink", MAX_ANNOTATION_DATA))
    };
    match message["method"].as_str() {
        Some("reader.annotations.add") => {
            found.extend(reader_data("/params/annotation/data", message["params"]["annotation"].get("data")));
        }
        Some("reader.annotations.update") => {
            found.extend(reader_data("/params/patch/data", message["params"]["patch"].get("data")));
        }
        Some("reader.settings.save") if message["params"]["values"].to_string().len() > MAX_READER_SETTINGS => {
            found.push(too_big("/params/values", "the settings", MAX_READER_SETTINGS));
        }
        _ => {}
    }
    found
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
        "reader.annotations.list" => "readerAnnotationsResult",
        "reader.annotations.add" => "readerAnnotationResult",
        "reader.define" => "readerDefineResult",
        "reader.settings.get" => "readerSettingsResult",
        "reader.annotations.update" | "reader.annotations.remove" | "reader.progress" | "reader.settings.save" | "reader.report" => {
            return if result.as_object().is_some_and(serde_json::Map::is_empty) {
                vec![]
            } else {
                vec![Mismatch { pointer: String::new(), keyword: "type".into(), message: format!("{method} answers {{}}") }]
            };
        }
        _ => return vec![Mismatch { pointer: String::new(), keyword: "method".into(), message: format!("{method} isn't a reader call") }],
    };
    let mut found = ref_to(name, result);
    if method == "reader.settings.get" && result["values"].to_string().len() > MAX_READER_SETTINGS {
        found.push(too_big("/values", "the settings", MAX_READER_SETTINGS));
    }
    found
}

/// Every call of the view bridge that is only for a reader view.
pub const READER_METHODS: [&str; 14] = [
    "reader.info",
    "reader.page",
    "reader.file",
    "reader.chapter",
    "reader.search",
    "reader.annotations.list",
    "reader.annotations.add",
    "reader.annotations.update",
    "reader.annotations.remove",
    "reader.progress",
    "reader.define",
    "reader.settings.get",
    "reader.settings.save",
    "reader.report",
];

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

/// Checks the answer to `hello`: its shape, and that `params` is at most [`MAX_VIEW_PARAMS`] bytes.
pub fn check_hello_result(result: &Value) -> Vec<Mismatch> {
    static V: LazyLock<Validator> = LazyLock::new(|| {
        let mut doc = parse(VIEW_BRIDGE);
        let o = doc.as_object_mut().expect("it is an object");
        o.remove("oneOf");
        o.insert("$ref".into(), Value::String("#/$defs/helloResult".into()));
        ours(&doc.to_string())
    });
    let mut found = mismatches(&V, result);
    if result.get("params").is_some_and(|p| p.to_string().len() > MAX_VIEW_PARAMS) {
        found.push(too_big("/params", "params", MAX_VIEW_PARAMS));
    }
    found
}

fn parse(doc: &str) -> Value {
    serde_json::from_str(doc).expect("a schema of the SDK is JSON")
}

/// Compiles one of the documents above, which the tests do for each.
fn ours(doc: &str) -> Validator {
    let registry = Registry::new()
        .add(format!("{BASE}capabilities.json"), parse(CAPABILITIES))
        .and_then(|r| r.prepare())
        .expect("the capability catalogue is a schema");
    jsonschema::options().with_registry(&registry).should_validate_formats(true).build(&parse(doc)).expect("a schema of the SDK compiles")
}

/// Compiles a JSON Schema of a module's own, which can't refer to other documents.
pub fn compile(schema: &Value) -> Result<Validator, String> {
    jsonschema::options().should_validate_formats(true).build(schema).map_err(|e| e.to_string())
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
            o.remove(&k);
        }
    }
    if let Some(o) = server.get_mut("required").and_then(Value::as_array_mut) {
        o.retain(|k| !k.as_str().is_some_and(|k| mine.iter().any(|m| m == k)));
    }
    if let Some(o) = person.as_object_mut() {
        o.remove("required");
    }
    (server, person)
}

/// Checks a document, with every problem in plain words, in the document's order of pointers.
pub fn mismatches(v: &Validator, doc: &Value) -> Vec<Mismatch> {
    let mut out = Vec::new();
    for e in v.iter_errors(doc) {
        explain(&e, "", &mut out);
    }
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

fn explain(e: &ValidationError<'_>, base: &str, out: &mut Vec<Mismatch>) {
    let at = format!("{base}{}", e.instance_path());
    let keyword = e.kind().keyword().to_owned();
    let mut push = |pointer: String, message: String| out.push(Mismatch { pointer, keyword: keyword.clone(), message });
    match e.kind() {
        Kind::AdditionalProperties { unexpected } | Kind::UnevaluatedProperties { unexpected } => {
            for p in unexpected {
                push(format!("{at}/{}", p.replace('~', "~0").replace('/', "~1")), format!("the property {p:?} isn't allowed here"));
            }
        }
        Kind::Required { property } => push(at, format!("the property {property} is missing")),
        Kind::Enum { options } => {
            let all: Vec<String> = options.as_array().into_iter().flatten().map(|o| o.to_string()).collect();
            push(at, format!("{} isn't one of {}", short(e.instance()), all.join(", ")));
        }
        Kind::Pattern { pattern } => push(at, format!("{} doesn't match {pattern}", short(e.instance()))),
        Kind::FalseSchema => push(at, "nothing is allowed here".into()),
        Kind::Not { .. } => push(at, "it has a shape that isn't allowed here".into()),
        Kind::PropertyNames { error } => push(at, format!("a name isn't allowed: {error}")),
        Kind::AnyOf { context } | Kind::OneOfNotValid { context } => {
            // The branch that came nearest says more than "none of them", when one clearly did.
            let same = |e: &ValidationError<'_>| matches!(e.kind(), Kind::Type { .. }) && e.instance_path().as_str() == "";
            let mut near: Vec<_> = context.iter().filter(|b| !b.iter().any(same)).collect();
            near.sort_by_key(|b| b.len());
            match near.as_slice() {
                [one] => one.iter().for_each(|e| explain(e, base, out)),
                [first, second, ..] if first.len() < second.len() => first.iter().for_each(|e| explain(e, base, out)),
                _ => push(at, "it doesn't match any of the shapes allowed here".into()),
            }
        }
        Kind::OneOfMultipleValid { .. } => push(at, "it matches more than one of the shapes allowed here".into()),
        _ => push(at, e.to_string()),
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 { s.chars().take(77).chain("...".chars()).collect() } else { s }
}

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
        let version = json!({"version":"1.0.0","api":"7","server":">=0.10.0-alpha","status":"stable","capabilities":["network"],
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
        assert_eq!(check_catalog(&more), []);
        for (path, value, at) in [
            ("/format", json!(6), "/format"),
            ("/modules/0/id", json!("Hello"), "/modules/0/id"),
            ("/modules/0/publisher", json!("someone"), "/modules/0/publisher"),
            ("/modules/0/versions", json!([]), "/modules/0/versions"),
            ("/modules/0/versions/0/version", json!("1.0"), "/modules/0/versions/0/version"),
            ("/modules/0/versions/0/published", json!("yesterday"), "/modules/0/versions/0/published"),
            ("/modules/0/versions/0/changelog", json!("x".repeat(20001)), "/modules/0/versions/0/changelog"),
            ("/modules/0/versions/0/packages/0/sha256", json!("abc"), "/modules/0/versions/0/packages/0/sha256"),
            ("/modules/0/versions/0/packages/0/size", json!(0), "/modules/0/versions/0/packages/0/size"),
            ("/modules/0/versions/0/packages/0/url", json!("downloads/a.wmod"), "/modules/0/versions/0/packages/0/url"),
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
            assert_eq!(got, [at], "{}", short(&bad));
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
            json!({"jsonrpc":"2.0","method":"theme.changed","params":{}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"item-1"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"item-1","kind":"thumb","width":4096}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"item-1","kind":"motion"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close"}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"live"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"clip"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"clip","path":{"id":4},"query":{"t":3,"hd":true,"q":"x"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"room","path":{"id":4},"query":{"since":"x","n":3,"all":true}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"stats-cpu.csv","type":"text/csv; charset=utf-8","text":"a,b\n1,2\n"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"x.json","type":"application/json","text":"x".repeat(MAX_SAVE_TEXT)}}),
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
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","kind":"poster"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","kind":"video"}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","width":4097}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","width":0}}),
            json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"a","url":"https://example.com/x.png"}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"folders":["/a"]}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media"}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"../x"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"media","params":{"operationId":"a","url":"https://example.com/a.mp4"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket"}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"../x"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"a","url":"ws://example.com"}}),
            json!({"jsonrpc":"2.0","id":6,"method":"socket","params":{"operationId":"a","path":{"id":[1]}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save"}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"../a.csv","type":"text/csv","text":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a/b.csv","type":"text/csv","text":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/html<script>","text":""}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv","text":"","path":"/etc"}}),
            json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"a.csv","type":"text/csv","text":"x".repeat(MAX_SAVE_TEXT + 1)}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":"x".repeat(MAX_CLOSE_RESULT - 1)}}),
            json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":"y".repeat(70000)}}),
        ] {
            assert_ne!(check_bridge(&m), [], "{m}");
        }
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
        let ann = json!({"kind":"highlight","chapter":2,"pos":0.4,"quote":"a made-up line","prefix":"before ","suffix":" after","color":"#ffd54f","note":"mine"});
        for (method, params) in [
            ("reader.info", Value::Null),
            ("reader.info", json!({})),
            ("reader.page", json!({"n":0})),
            ("reader.page", json!({"n":100000})),
            ("reader.file", Value::Null),
            ("reader.chapter", json!({"path":"OEBPS/one.xhtml"})),
            ("reader.search", json!({"q":"lantern"})),
            ("reader.annotations.list", Value::Null),
            ("reader.annotations.add", json!({"annotation":{"kind":"bookmark"}})),
            ("reader.annotations.add", json!({"annotation":ann})),
            ("reader.annotations.add", json!({"annotation":{"kind":"ink","data":"x".repeat(MAX_ANNOTATION_DATA)}})),
            ("reader.annotations.update", json!({"id":3,"patch":{}})),
            ("reader.annotations.update", json!({"id":3,"patch":{"note":"changed","color":"red"}})),
            ("reader.annotations.remove", json!({"id":3})),
            ("reader.progress", json!({"position":2.5,"total":12})),
            ("reader.define", json!({"word":"lantern"})),
            ("reader.settings.get", Value::Null),
            ("reader.settings.save", json!({"values":{}})),
            ("reader.settings.save", json!({"values":{"font":"serif","size":18,"theme":{"bg":"#fff"}}})),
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
            ("reader.info", json!({"item":"item-2"})),
            ("reader.file", json!({"item":"item-2"})),
            ("reader.annotations.list", json!({"item":"item-2"})),
            ("reader.settings.get", json!({"module":"other"})),
            ("reader.page", Value::Null),
            ("reader.page", json!({})),
            ("reader.page", json!({"n":-1})),
            ("reader.page", json!({"n":1.5})),
            ("reader.page", json!({"n":"3"})),
            ("reader.page", json!({"n":0,"item":"item-2"})),
            ("reader.chapter", json!({"path":""})),
            ("reader.chapter", json!({"path":"x".repeat(1001)})),
            ("reader.chapter", json!({"path":"a.xhtml","url":"https://example.com"})),
            ("reader.search", json!({})),
            ("reader.search", json!({"q":""})),
            ("reader.search", json!({"q":"x".repeat(201)})),
            ("reader.annotations.add", json!({})),
            ("reader.annotations.add", json!({"annotation":{}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"note"}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"ink","data":"x".repeat(MAX_ANNOTATION_DATA + 1)}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"highlight","id":4}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"highlight","created":4}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"highlight","note":"x".repeat(20001)}})),
            ("reader.annotations.add", json!({"annotation":{"kind":"highlight","chapter":-1}})),
            ("reader.annotations.update", json!({"id":3})),
            ("reader.annotations.update", json!({"patch":{}})),
            ("reader.annotations.update", json!({"id":0,"patch":{}})),
            ("reader.annotations.update", json!({"id":3,"patch":{"id":4}})),
            ("reader.annotations.update", json!({"id":3,"patch":{"kind":"ink"}})),
            ("reader.annotations.update", json!({"id":3,"patch":{"data":"x".repeat(MAX_ANNOTATION_DATA + 1)}})),
            ("reader.annotations.remove", json!({})),
            ("reader.annotations.remove", json!({"id":"3"})),
            ("reader.progress", json!({"position":2})),
            ("reader.progress", json!({"position":-1,"total":3})),
            ("reader.progress", json!({"position":"2","total":3})),
            ("reader.define", json!({"word":""})),
            ("reader.define", json!({"word":"x".repeat(101)})),
            ("reader.settings.save", json!({})),
            ("reader.settings.save", json!({"values":[1]})),
            ("reader.settings.save", json!({"values":{"x":"y".repeat(MAX_READER_SETTINGS)}})),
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
        let fine = json!({"item":"item-11","format":"epub","start":2.25,"key":"item-11","book":{"title":"A made-up novel","author":"Nobody","year":null}});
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
        let url = json!({"url":"http://127.0.0.1:8080/api/reader/item-9/page/0?ticket=t"});
        let ann = json!({"id":1,"kind":"highlight","chapter":0,"pos":0.5,"quote":"q","prefix":"p","suffix":"s","color":"c","note":"n","created":1});
        for (method, answer) in [
            ("reader.info", json!({"pages":5})),
            ("reader.info", json!({"spine":["a.xhtml"],"toc":[{"title":"One","href":"a.xhtml"}],"words":[10]})),
            ("reader.page", url.clone()),
            ("reader.chapter", url.clone()),
            ("reader.file", json!({"url":"http://127.0.0.1:8080/api/reader/item-10/file?ticket=t","size":412})),
            ("reader.search", json!({"hits":[{"chapter":1,"snippet":"s","quote":"q","prefix":"p"}]})),
            ("reader.annotations.list", json!({"annotations":[ann.clone()]})),
            ("reader.annotations.add", json!({"annotation":ann})),
            ("reader.annotations.update", json!({})),
            ("reader.annotations.remove", json!({})),
            ("reader.progress", json!({})),
            ("reader.define", json!({"definitions":[]})),
            (
                "reader.define",
                json!({"definitions":[{"word":"w","phonetic":"/w/","meanings":[{"partOfSpeech":"noun","definitions":[{"definition":"d","example":"e"}]}]}]}),
            ),
            ("reader.settings.get", json!({"values":{}})),
            ("reader.settings.save", json!({})),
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
            ("reader.annotations.list", json!({"annotations":[{"id":1}]})),
            ("reader.annotations.add", json!({"annotation":{"id":1,"kind":"x"}})),
            ("reader.annotations.update", json!({"ok":true})),
            ("reader.define", json!({"definitions":[{"meanings":[{"partOfSpeech":"noun"}]}]})),
            ("reader.settings.get", json!({"values":[]})),
            ("reader.settings.get", json!({"values":{"x":"y".repeat(MAX_READER_SETTINGS)}})),
            ("reader.thing", json!({})),
        ] {
            assert_ne!(check_reader_result(method, &answer), [], "{method} {answer:.100}");
        }
    }

    #[test]
    fn the_hello_answer_carries_what_opened_the_view() {
        let hello = |params: Value| {
            let mut v = json!({"api":"7.0","module":"m","view":"v","person":{"name":"Sam","admin":true},"theme":{"mode":"dark","tokens":{}},"locale":"en"});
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
        assert_eq!(check_gives_folders(&json!({"folders":["/media/a","C:\\Films"]})), []);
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
        needs(&["getItem", "listItems"], "library.read");
        needs(
            &["createLibrary", "renameLibrary", "deleteLibrary", "putLibraryItems", "deleteItem", "putItemImage", "deleteItemImage"],
            "library.write",
        );
        needs(&["itemsAllowed"], "library.read");
        needs(&["endTranscode"], "transcode");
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
                    assert!(names.contains(&c), "{method} {path}: {c}");
                }
            }
        }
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
    }
}
