// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The validator of this crate against `jsonschema`, a full one that is only a dev-dependency:
//! over every schema of `schemas/7`, the examples and fixtures the repository has, and
//! many deliberately wrong variants of each, they must agree on whether a document fits.

use super::*;
use serde_json::json;

/// What `jsonschema` made of the SDK's documents before this crate had a validator of its own.
fn reference(schema: &Value) -> jsonschema::Validator {
    let registry = jsonschema::Registry::new()
        .add(format!("{BASE}capabilities.json"), parse(CAPABILITIES))
        .and_then(|r| r.prepare())
        .expect("the capability catalogue is a schema");
    jsonschema::options().with_registry(&registry).should_validate_formats(true).build(schema).expect("a schema of the SDK compiles")
}

/// A schema, both ways.
struct Pair {
    name: String,
    ours: Validator,
    theirs: jsonschema::Validator,
}

impl Pair {
    fn new(name: &str, schema: &Value) -> Self {
        let ours = Validator::new(schema, &[&parse(CAPABILITIES)]).unwrap_or_else(|e| panic!("{name}: {e}"));
        Self { name: name.into(), ours, theirs: reference(schema) }
    }

    /// Both say the same, and says which.
    fn agree(&self, doc: &Value) -> bool {
        let (a, b) = (self.ours.is_valid(doc), self.theirs.is_valid(doc));
        assert_eq!(a, b, "{}: ours says {a}, jsonschema {b}, of {doc:.400}", self.name);
        assert_eq!(a, mismatches(&self.ours, doc).is_empty(), "{}: is_valid and mismatches differ on {doc:.400}", self.name);
        a
    }
}

/// What to put in place of each part of a document, to make it wrong in a way a schema may mind.
fn replacements() -> Vec<Value> {
    vec![
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(1),
        json!(-1),
        json!(1.5),
        json!(4097),
        json!(10_000_000_000_i64),
        json!(""),
        json!("x"),
        json!("X"),
        json!("a b"),
        json!("x".repeat(70)),
        json!("x".repeat(300)),
        json!("2026-12-01T10:00:00Z"),
        json!("2026-13-01T10:00:00Z"),
        json!("2026-12-01"),
        json!("https://example.com/a"),
        json!("example.com"),
        json!("1.0.0"),
        json!(">=0.10.0"),
        json!([]),
        json!([1]),
        json!(["x", "x"]),
        json!({}),
        json!({"a": 1}),
    ]
}

/// Every wrong variant of a document: each part replaced, left out, added to, or repeated.
fn variants(doc: &Value) -> Vec<Value> {
    fn walk(doc: &Value, at: &mut Vec<String>, out: &mut Vec<Value>, root: &Value) {
        let pointer = |at: &[String]| at.iter().map(|t| format!("/{}", t.replace('~', "~0").replace('/', "~1"))).collect::<String>();
        let put = |at: &[String], v: Option<Value>| {
            let mut d = root.clone();
            let Some((last, parent)) = at.split_last() else { return v.unwrap_or(Value::Null) };
            let p = d.pointer_mut(&pointer(parent)).expect("it is there");
            match (p, v) {
                (Value::Object(o), Some(v)) => drop(o.insert(last.clone(), v)),
                (Value::Object(o), None) => drop(o.shift_remove(last)),
                (Value::Array(a), Some(v)) => a[last.parse::<usize>().expect("an index")] = v,
                (Value::Array(a), None) => drop(a.remove(last.parse::<usize>().expect("an index"))),
                _ => {}
            }
            d
        };
        for r in replacements() {
            out.push(put(at, Some(r)));
        }
        if !at.is_empty() {
            out.push(put(at, None));
        }
        match doc {
            Value::Object(o) => {
                let mut more = root.clone();
                *more.pointer_mut(&pointer(at)).expect("it is there") = {
                    let mut c = o.clone();
                    c.insert("zz-unknown".into(), json!(1));
                    Value::Object(c)
                };
                out.push(more);
                for (k, v) in o {
                    at.push(k.clone());
                    walk(v, at, out, root);
                    at.pop();
                }
            }
            Value::Array(a) => {
                let mut again = root.clone();
                if let Some(first) = a.first() {
                    let mut c = a.clone();
                    c.push(first.clone());
                    *again.pointer_mut(&pointer(at)).expect("it is there") = Value::Array(c);
                    out.push(again);
                }
                for (i, v) in a.iter().enumerate() {
                    at.push(i.to_string());
                    walk(v, at, out, root);
                    at.pop();
                }
            }
            Value::String(s) => {
                for w in
                    [s.to_uppercase(), format!("{s} "), format!(" {s}"), s.chars().rev().collect(), s.replace('-', "_"), s.replace('.', "")]
                {
                    out.push(put(at, Some(Value::String(w))));
                }
            }
            Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    for w in [f - 1.0, f + 1.0, f * 2.0, -f, f + 0.5] {
                        out.push(put(at, Some(json!(w))));
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(doc, &mut Vec::new(), &mut out, doc);
    out
}

/// Checks a document and all its variants; says how many of each side it had.
fn compare(pair: &Pair, doc: &Value, fits: bool) -> (usize, usize) {
    assert_eq!(pair.agree(doc), fits, "{}: {doc:.300} should fit: {fits}", pair.name);
    let (mut yes, mut no) = (usize::from(fits), usize::from(!fits));
    for v in variants(doc) {
        if pair.agree(&v) {
            yes += 1;
        } else {
            no += 1;
        }
    }
    (yes, no)
}

fn manifest(more: Value) -> Value {
    let mut m = json!({"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT",
        "status":"stable","api":"7","server":">=0.10.0-alpha"});
    m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    m
}

#[test]
fn the_manifest_schema_is_read_the_same() {
    let pair = Pair::new("manifest", &parse(MANIFEST));
    let mut docs = vec![
        manifest(json!({})),
        manifest(json!({"permissions":[{"capability":"network","why":"Reads the weather.","hosts":["api.example.com","*.example.org"]}]})),
        manifest(json!({"permissions":[{"capability":"programs","why":"Converts files.","programs":["tool:ffmpeg"]}]})),
        manifest(json!({"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"say"}}],
            "jobs":[{"id":"tidy","label":"Tidy","process":"main","every":"24h"}]}})),
        manifest(json!({"events":{"subscribe":["library.scan.finished",{"type":"user.deleted","wake":true}]}})),
        manifest(json!({"data":{"format":2,"migrations":"main"}})),
        manifest(json!({"uses":[{"name":"disc.analysis","range":"^1.0.0"}]})),
        manifest(json!({"build":{"main":{"kind":"rust","main":"hello"}}})),
    ];
    for t in ["templates/service/witty.json", "templates/view/witty.json"] {
        let text = std::fs::read_to_string(format!("{}/../../{t}", env!("CARGO_MANIFEST_DIR"))).expect("a template");
        docs.push(
            serde_json::from_str(&text.replace("{{id}}", "hello").replace("{{name}}", "Hello").replace("{{publisher}}", "someone"))
                .expect("JSON"),
        );
    }
    let (mut yes, mut no) = (0, 0);
    for d in &docs {
        let (y, n) = compare(&pair, d, pair.theirs.is_valid(d));
        yes += y;
        no += n;
    }
    assert!(yes > 100 && no > 1000, "{yes} {no}");
}

#[test]
fn the_other_json_schemas_are_read_the_same() {
    let package = json!({"platform":"linux-x64","url":"https://example.com/a.wmod","size":10,"sha256":"a".repeat(64)});
    let version = json!({"version":"1.0.0","api":"7","server":">=0.10.0-alpha","status":"stable","capabilities":["network"],
        "published":"2026-12-01T10:00:00Z","packages":[package],"changelog":"Better."});
    let module = json!({"id":"hello","name":"Hello","summary":"Says hi.","publisher":format!("ed25519:{}=", "A".repeat(43)),
        "repo":"someone/hello","categories":["tools"],"versions":[version]});
    let withdrawn = json!({"version":"1.0.0","severity":"broken","reason":"It loses data.","at":"2026-12-01T10:00:00Z"});
    for (name, schema, docs) in [
        ("catalog", CATALOG, vec![json!({"format":7,"modules":[module]}), json!({"format":7,"modules":[]})]),
        (
            "withdrawals",
            WITHDRAWALS,
            vec![json!({"format":1,"module":"hello","withdrawn":[withdrawn]}), json!({"format":1,"module":"hello","withdrawn":[]})],
        ),
        ("feature", FEATURE, vec![parse(EXAMPLE_FEATURE)]),
        ("capabilities", CAPABILITIES, vec![parse(CAPABILITIES)]),
    ] {
        let pair = Pair::new(name, &parse(schema));
        for d in &docs {
            compare(&pair, d, true);
        }
    }
}

#[test]
fn the_view_bridge_is_read_the_same() {
    let pair = Pair::new("view-bridge", &parse(VIEW_BRIDGE));
    let ann = json!({"kind":"highlight","chapter":2,"pos":0.4,"quote":"a made-up line","prefix":"before ","suffix":" after","color":"#ffd54f","note":"mine"});
    let say = |method: &str, params: Value| json!({"jsonrpc":"2.0","id":7,"method":method,"params":params});
    let docs = [
        json!({"jsonrpc":"2.0","id":1,"method":"hello"}),
        json!({"jsonrpc":"2.0","id":2,"method":"call","params":{"operation":"say","path":{"id":4},"body":[1]}}),
        json!({"jsonrpc":"2.0","id":2,"result":null}),
        json!({"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"no"}}),
        json!({"jsonrpc":"2.0","method":"visibility","params":{}}),
        json!({"jsonrpc":"2.0","id":3,"method":"image","params":{"item":"1","kind":"thumbnail","width":4096}}),
        json!({"jsonrpc":"2.0","id":4,"method":"close","params":{"result":{"folders":["/media/films"]}}}),
        json!({"jsonrpc":"2.0","id":5,"method":"save","params":{"name":"stats-cpu.csv","type":"text/csv; charset=utf-8","data":"a,b\n1,2\n"}}),
        say("pickImage", json!({"kind":"logo","query":"sample"})),
        say("pickImage", json!({"kind":"logo"})),
        say("reader.page", json!({"n":0})),
        say("reader.chapter", json!({"path":"OEBPS/one.xhtml"})),
        say("reader.search", json!({"q":"lantern"})),
        say("reader.annotations.add", json!({"annotation":ann})),
        say("reader.annotations.update", json!({"id":3,"patch":{"note":"changed","color":"red"}})),
        say("reader.annotations.remove", json!({"id":3})),
        say("reader.progress", json!({"position":2.5,"total":12})),
        say("reader.define", json!({"word":"lantern"})),
        say("reader.settings.save", json!({"values":{"font":"serif","size":18,"theme":{"bg":"#fff"}}})),
        say("reader.report", json!({"level":"error","message":"a","detail":{"stack":"Failed to fetch","page":"3"}})),
    ];
    for d in &docs {
        compare(&pair, d, true);
    }
    // Each definition of the bridge, as the answers and parameters that name them.
    let defs = parse(VIEW_BRIDGE)["$defs"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    let seeds = [
        ("readerParams", json!({"item":"11","format":"epub","start":2.25,"key":"11","book":{"title":"A made-up novel","year":null}})),
        (
            "helloResult",
            json!({"api":"7.0","module":"m","view":"v","person":{"id":"2","name":"Sam","profile":"Sam","admin":true},"device":"tv","theme":{"mode":"dark","tokens":{"surface":"#111","surfaceRaised":"#222","text":"#eee","textMuted":"#999","accent":"#38f","onAccent":"#fff","border":"#333","field":"#181818","danger":"#e55","focus":"#8cf","radius":8,"font":"system-ui, sans-serif"}},"locale":"en","params":{"library":"12"}}),
        ),
        ("readerFileResult", json!({"url":"http://127.0.0.1:8080/api/reader/10/file?ticket=t","size":412})),
        ("imageResult", json!({"url":"http://127.0.0.1:8080/api/reader/9/page/0?ticket=t"})),
        ("readerSearchResult", json!({"hits":[{"chapter":1,"snippet":"s","quote":"q","prefix":"p"}]})),
        ("readerSettingsResult", json!({"values":{"a":1}})),
        ("pickImageResult", json!({"ref":"logo-1"})),
        ("pickImageResult", json!({"none":true})),
        ("pickImageResult", Value::Null),
    ];
    for (def, seed) in seeds {
        assert!(defs.contains(&def.to_owned()), "{def}");
        let mut schema = parse(VIEW_BRIDGE);
        let o = schema.as_object_mut().unwrap();
        o.remove("oneOf");
        o.insert("$ref".into(), Value::String(format!("#/$defs/{def}")));
        compare(&Pair::new(def, &schema), &seed, true);
    }
}

#[test]
fn a_feature_contract_and_its_schemas_are_read_the_same() {
    let feature = parse(EXAMPLE_FEATURE);
    for (i, call) in feature["calls"].as_array().unwrap().iter().enumerate() {
        for what in ["request", "response"] {
            let schema = &call[what];
            let pair = Pair { name: format!("call {i} {what}"), ours: compile(schema).unwrap(), theirs: reference(schema) };
            for e in call["examples"].as_array().unwrap() {
                compare(&pair, &e[what], true);
            }
        }
    }
}

#[test]
fn a_modules_own_schema_is_read_the_same() {
    let schemas = [
        std::fs::read_to_string(format!("{}/../../templates/service/settings.json", env!("CARGO_MANIFEST_DIR"))).expect("a template"),
        json!({"type":"object","required":["a"],"properties":{
            "a":{"type":["string","null"],"minLength":2,"maxLength":5,"pattern":"^[a-z]+$"},
            "n":{"type":"number","minimum":0,"exclusiveMaximum":10,"multipleOf":0.5},
            "i":{"type":"integer","exclusiveMinimum":-5,"maximum":5},
            "l":{"type":"array","items":{"type":"string","format":"hostname"},"minItems":1,"maxItems":3,"uniqueItems":true},
            "t":{"type":"array","prefixItems":[{"type":"integer"},{"type":"string"}],"items":false},
            "c":{"type":"array","contains":{"const":7}},
            "e":{"enum":[1,"two",null,[3],{"four":4}]},
            "m":{"type":"object","propertyNames":{"pattern":"^[a-z]+$"},"additionalProperties":{"type":"integer"},"minProperties":1,"maxProperties":3},
            "p":{"type":"object","patternProperties":{"^x-":{"type":"boolean"}},"additionalProperties":false},
            "d":{"type":"string","format":"date-time"},
            "dd":{"type":"string","format":"date"},
            "em":{"type":"string","format":"email"},
            "ip":{"type":"string","format":"ipv4"},
            "ip6":{"type":"string","format":"ipv6"},
            "u":{"type":"string","format":"uuid"},
            "r":{"type":"string","format":"regex"},
            "ur":{"type":"string","format":"uri-reference"},
            "o":{"oneOf":[{"type":"string"},{"type":"integer"}]},
            "y":{"anyOf":[{"type":"string","maxLength":2},{"type":"string","pattern":"^z"}]},
            "w":{"allOf":[{"type":"integer"},{"minimum":3}],"not":{"const":4}},
            "k":{"if":{"properties":{"kind":{"const":"a"}},"required":["kind"]},"then":{"required":["x"]},"else":{"required":["y"]}}}})
        .to_string(),
    ]
    .map(|s| serde_json::from_str::<Value>(&s).expect("JSON"));
    let seeds = [
        json!({"greeting":"Hi","shout":true}),
        json!({"a":"abc","n":2.5,"i":3,"l":["a.example","b"],"t":[1,"x"],"c":[1,7],"e":"two","m":{"a":1},"p":{"x-a":true},
            "d":"2026-12-01T10:00:00.5+01:00","dd":"2024-02-29","em":"a.b@example.com","ip":"10.0.0.1","ip6":"::1",
            "u":"123e4567-e89b-12d3-a456-426614174000","ur":"../a?b#c","o":3,"y":"zed","w":5}),
        json!({"a":null,"k":{"kind":"a","x":1}}),
        json!({"a":"abc","kind":"b","y":1}),
    ];
    for schema in &schemas {
        let pair = Pair { name: schema.to_string().chars().take(40).collect(), ours: compile(schema).unwrap(), theirs: reference(schema) };
        for d in &seeds {
            compare(&pair, d, pair.theirs.is_valid(d));
        }
    }
}
