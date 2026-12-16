// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The media server's contract becomes the code it committed, byte for byte, and a mistake in a
//! contract, or something the generator doesn't know, stops it and is named.

#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use witty_gen::{Doc, client_api};

fn committed(name: &str) -> String {
    let path = format!("{}/tests/client_api/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[test]
fn the_servers_contract_becomes_its_committed_code() {
    let doc = Doc::load_contract(&committed("contract.json")).unwrap();
    for (name, made) in
        [("types.rs.txt", client_api::types(&doc)), ("calls.rs.txt", client_api::calls(&doc)), ("server.rs.txt", client_api::server(&doc))]
    {
        let made = made.unwrap();
        let want = committed(name);
        if made != want {
            let line = made.lines().zip(want.lines()).position(|(a, b)| a != b).unwrap_or(made.lines().count().min(want.lines().count()));
            panic!("{name} differs from line {}:\n made: {:?}\n want: {:?}", line + 1, made.lines().nth(line), want.lines().nth(line));
        }
    }
}

fn contract() -> Value {
    let problem = json!({ "$ref": "#/components/responses/Problem" });
    let thing = json!({ "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Thing" } } } });
    json!({
        "openapi": "3.1.0",
        "info": { "title": "T", "version": "1" },
        "paths": { "/things/{thingId}": { "put": {
            "operationId": "putThing", "tags": ["things"], "x-witty-auth": "user",
            "parameters": [{ "name": "thingId", "in": "path", "required": true, "schema": { "type": "string" } }],
            "requestBody": { "required": true, "content": thing["content"] },
            "responses": { "200": thing, "default": problem }
        } } },
        "components": { "schemas": { "Thing": {
            "type": "object", "required": ["type"],
            "properties": { "type": { "type": "string", "maxLength": 5 }, "size": { "type": "integer", "format": "int32" } }
        } } }
    })
}

fn made(contract: &Value) -> Result<(String, String, String), String> {
    let doc = Doc::load_contract(&contract.to_string())?;
    Ok((client_api::types(&doc)?, client_api::calls(&doc)?, client_api::server(&doc)?))
}

#[test]
fn a_contract_becomes_code() {
    let (types, calls, server) = made(&contract()).unwrap();
    assert!(types.contains("pub r#type: String"), "{types}");
    assert!(types.contains("pub size: Option<i32>"), "{types}");
    assert!(server.contains("fn put_thing("));
    assert!(calls.contains("pub async fn put_thing(&self, thing_id: &str, body: &Thing)"));
}

#[test]
fn what_it_does_not_know_is_named() {
    let op = "/paths/~1things~1{thingId}/put";
    let schema = "/components/schemas/Thing";
    // Some of what the server's own generator refused is now refused earlier, by the reader every
    // document goes through: those say the name instead of the rule.
    let cases = [
        (schema, "oneOf", json!([]), "oneOf"),
        (&format!("{schema}/properties/type"), "pattern", json!("^a"), "`pattern`"),
        (&format!("{schema}/properties/size"), "format", json!("int8"), "int32 or int64"),
        (&format!("{schema}/properties/size"), "$ref", json!("#/components/schemas/Missing"), "Missing"),
        (&format!("{schema}/properties/size"), "$ref", json!("#/components/schemas/Thing"), "`type`"),
        (schema, "required", json!(["colour"]), "colour"),
        (op, "x-witty-auth", json!("everyone"), "x-witty-auth"),
        (op, "deprecated", json!(true), "`deprecated`"),
        (op, "parameters", json!([]), "thingId"),
        (&format!("{op}/responses"), "201", json!({}), "more than one good answer"),
        (&format!("{op}/responses"), "404", json!({}), "exactly one response"),
        (&format!("{op}/responses"), "default", json!({}), "default response"),
        (&format!("{op}/requestBody/content/application~1json/schema"), "$ref", json!("#/components/schemas/No"), "$ref"),
    ];
    for (at, key, value, named) in cases {
        let mut contract = contract();
        contract.pointer_mut(at).unwrap()[key] = value;
        let error = made(&contract).expect_err(named);
        assert!(error.contains(named), "{at}/{key}: {error}");
    }
}

#[test]
fn the_contracts_own_rules_are_kept() {
    let op = "/paths/~1things~1{thingId}/put";
    let schema = "/components/schemas/Thing";
    let cases = [
        (op, "tags", json!(["a", "b"]), "exactly one tag"),
        (op, "x-witty-status", json!("later"), "x-witty-status"),
        (op, "x-witty-raw", json!("true"), "x-witty-raw"),
        (op, "x-witty-max-body", json!("8 MB"), "x-witty-max-body"),
        (op, "x-witty-max-body", json!(-1), "x-witty-max-body"),
        (
            op,
            "requestBody",
            json!({ "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Thing" } } } }),
            "always required",
        ),
        (&format!("{op}/responses"), "200", json!({}), "204"),
        (schema, "additionalProperties", json!(true), "can only be false"),
        (&format!("{schema}/properties/size"), "format", json!("password"), "int32 or int64"),
        (&format!("{schema}/properties/type"), "format", json!("uuid"), "format `uuid`"),
    ];
    for (at, key, value, named) in cases {
        let mut contract = contract();
        contract.pointer_mut(at).unwrap()[key] = value;
        let error = made(&contract).expect_err(named);
        assert!(error.contains(named), "{at}/{key}: {error}");
    }
    let mut contract = contract();
    contract.pointer_mut("/paths/~1things~1{thingId}/put/parameters").unwrap().as_array_mut().unwrap().push(json!(
        { "name": "tags", "in": "query", "schema": { "type": "array", "items": { "type": "string" } } }
    ));
    let error = made(&contract).unwrap_err();
    assert!(error.contains("tags") && error.contains("one value"), "{error}");
}
