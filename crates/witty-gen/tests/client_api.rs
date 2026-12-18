// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The media server's contract becomes the code it committed, byte for byte, and a mistake in a
//! contract, or something the generator doesn't know, stops it and is named.

#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use witty_doc::Doc;
use witty_gen::client_api;

fn committed(name: &str) -> String {
    let path = format!("{}/tests/client_api/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[test]
fn the_servers_contract_becomes_its_committed_code() {
    let doc = Doc::load_contract(&committed("contract.json")).unwrap();
    for (name, made) in [
        ("types.rs.txt", client_api::types(&doc)),
        ("calls.rs.txt", client_api::calls(&doc)),
        ("server.rs.txt", client_api::server(&doc)),
        ("client.ts.txt", client_api::typescript(&doc)),
    ] {
        let made = made.unwrap();
        // WITTY_GEN=write writes it, as for the rest of the generated code.
        if std::env::var("WITTY_GEN").as_deref() == Ok("write") {
            std::fs::write(format!("{}/tests/client_api/{name}", env!("CARGO_MANIFEST_DIR")), &made).unwrap();
            continue;
        }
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

/// A contract of these operations, over a few schemas, for the TypeScript tests.
fn ts_contract(paths: Value) -> Value {
    json!({
        "openapi": "3.1.0",
        "info": { "title": "T", "version": "1" },
        "paths": paths,
        "components": { "schemas": {
            "Thing": {
                "type": "object", "description": "Ends */ early?\nA second line.", "required": ["name"],
                "properties": {
                    "name": { "type": "string", "minLength": 1, "maxLength": 60 },
                    "x-y": { "type": "integer", "format": "int32", "minimum": 0, "maximum": 9 },
                    "tags": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "note": { "type": "string" }
                }
            },
            "Plain": { "type": "object", "properties": { "a": { "type": "boolean" }, "b": { "type": "object" } } },
            "Kind": { "type": "string", "enum": ["one", "it's"] }
        } }
    })
}

fn ts_op(id: &str, method: &str, extra: Value, responses: Value) -> Value {
    let mut op = json!({ "operationId": id, "tags": ["t"], "x-witty-auth": "user", "summary": format!("Does {id}."),
        "responses": responses });
    for (k, v) in extra.as_object().unwrap() {
        op[k] = v.clone();
    }
    json!({ method: op })
}

fn answers(code: &str, schema: Option<&str>) -> Value {
    let problem = json!({ "$ref": "#/components/responses/Problem" });
    let good = match schema {
        Some(name) => {
            json!({ "description": "ok", "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{name}") } } } })
        }
        None => json!({ "description": "ok" }),
    };
    json!({ code: good, "default": problem })
}

fn path_param(name: &str) -> Value {
    json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } })
}

fn query_param(name: &str, required: bool) -> Value {
    json!({ "name": name, "in": "query", "required": required, "schema": { "type": "integer", "format": "int32" } })
}

fn typescript(contract: &Value) -> Result<String, String> {
    client_api::typescript(&Doc::load_contract(&contract.to_string())?)
}

#[test]
fn typescript_queries_are_optional_only_when_nothing_in_them_is_required() {
    let paths = json!({
        "/a": ts_op("listA", "get", json!({ "parameters": [query_param("limit", false)] }), answers("200", Some("Plain"))),
        "/b/{bId}": ts_op("listB", "get", json!({ "parameters": [path_param("bId"), query_param("limit", true)] }), answers("200", Some("Plain"))),
        "/c": ts_op("listC", "get", json!({}), answers("200", Some("Plain"))),
    });
    let ts = typescript(&ts_contract(paths)).unwrap();
    assert!(ts.contains("export interface ListAQuery {\n  limit?: number\n}"), "{ts}");
    assert!(ts.contains("export interface ListBQuery {\n  limit: number\n}"), "{ts}");
    assert!(!ts.contains("ListCQuery"), "{ts}");
    assert!(
        ts.contains(
            "export const listA = (http: Http, query?: ListAQuery, options?: Options): Promise<Plain> => http.json('GET', `/a${search(query)}`, undefined, options)"
        ),
        "{ts}"
    );
    assert!(ts.contains("export const listB = (http: Http, bId: string, query: ListBQuery, options?: Options)"), "{ts}");
    assert!(ts.contains("`/b/${segment(bId)}${search(query)}`"), "{ts}");
    assert_eq!(ts.matches("const search = ").count(), 1, "{ts}");
    // Nothing asks, so the helper isn't there.
    let paths = json!({ "/c": ts_op("listC", "get", json!({}), answers("200", Some("Plain"))) });
    assert!(!typescript(&ts_contract(paths)).unwrap().contains("search"));
}

#[test]
fn typescript_names_are_made_safe() {
    let body = json!({ "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Plain" } } } });
    let paths = json!({
        "/d/{item_id}/{item-id}/{body}/{http}/{default}": ts_op(
            "delete",
            "delete",
            json!({ "requestBody": body, "parameters": [
                path_param("item_id"), path_param("item-id"), path_param("body"), path_param("http"), path_param("default")
            ] }),
            answers("204", None),
        ),
        "/s": ts_op("search", "get", json!({}), answers("200", Some("Plain"))),
    });
    let ts = typescript(&ts_contract(paths)).unwrap();
    assert!(
        ts.contains(
            "export const delete_ = (http: Http, itemId: string, itemId_: string, body_: string, http_: string, default_: string, body: Plain, options?: Options): Promise<void> => http.none('DELETE', `/d/${segment(itemId)}/${segment(itemId_)}/${segment(body_)}/${segment(http_)}/${segment(default_)}`, body, options)"
        ),
        "{ts}"
    );
    assert!(ts.contains("export const search_ = (http: Http, options?: Options)"), "{ts}");
    // Two operations may not end up with one name.
    let paths = json!({
        "/p/{pId}": ts_op("getP", "get", json!({ "x-witty-raw": true, "parameters": [path_param("pId")] }), answers("200", None)),
        "/q": ts_op("getPPath", "get", json!({}), answers("200", Some("Plain"))),
    });
    assert!(typescript(&ts_contract(paths)).unwrap_err().contains("getPPath"));
}

#[test]
fn typescript_comments_cannot_end_early() {
    let ts = typescript(&ts_contract(json!({}))).unwrap();
    assert!(ts.contains("/**\n * Ends *\\/ early?\n * A second line.\n */\nexport interface Thing"), "{ts}");
    assert!(!ts.contains("Ends */"), "{ts}");
    assert!(ts.contains("export type Kind = 'one' | 'it\\'s' | (string & {})"), "{ts}");
    assert!(ts.contains("  'x-y'?: number\n  tags?: string[]\n  note?: string\n"), "{ts}");
    assert!(ts.contains("export interface Plain {\n  a?: boolean\n  b?: Record<string, unknown>\n}"), "{ts}");
}

#[test]
fn typescript_limits_are_only_the_ones_set() {
    let ts = typescript(&ts_contract(json!({}))).unwrap();
    let want = "export const LIMITS = {\n  Thing: {\n    name: { minLength: 1, maxLength: 60 },\n    'x-y': { minimum: 0, maximum: 9 },\n    tags: { minItems: 1 },\n  },\n} as const\n";
    assert!(ts.contains(want), "{ts}");
    assert!(!ts.contains("Plain: {"), "{ts}");
}

#[test]
fn typescript_raw_operations_return_the_response() {
    let body = json!({ "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Plain" } } } });
    let paths = json!({
        "/pic/{picId}": ts_op("getPic", "get", json!({ "x-witty-raw": true, "x-witty-status": "planned", "parameters": [path_param("picId")] }), answers("200", None)),
        "/cookie": ts_op("setCookie", "post", json!({ "x-witty-raw": true }), answers("204", None)),
        "/cookie/{cId}": ts_op("putCookie", "put", json!({ "x-witty-raw": true, "requestBody": body, "parameters": [path_param("cId")] }), answers("204", None)),
    });
    let ts = typescript(&ts_contract(paths)).unwrap();
    assert!(ts.contains("export const getPicPath = (picId: string): string => `/pic/${segment(picId)}`"), "{ts}");
    assert!(ts.contains("Promise<Response> => http.raw('GET', getPicPath(picId), undefined, options)"), "{ts}");
    assert!(ts.contains(" * Not built yet.\n */\nexport const getPicPath"), "{ts}");
    assert!(
        ts.contains(
            "export const setCookie = (http: Http, options?: Options): Promise<Response> => http.raw('POST', '/cookie', undefined, options)"
        ),
        "{ts}"
    );
    assert!(!ts.contains("setCookiePath") && !ts.contains("putCookiePath"), "{ts}");
    assert!(ts.contains("(http: Http, cId: string, body: Plain, options?: Options): Promise<Response> => http.raw('PUT', `/cookie/${segment(cId)}`, body, options)"), "{ts}");
}

#[test]
fn a_raw_answer_may_be_204_and_other_answers_may_not_be_both() {
    let body = json!({ "required": true, "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Plain" } } } });
    let paths = json!({
        "/cookie": ts_op("setCookie", "post", json!({ "x-witty-raw": true }), answers("204", None)),
        "/cookie/{cId}": ts_op("putCookie", "put", json!({ "x-witty-raw": true, "requestBody": body, "parameters": [path_param("cId")] }), answers("204", None)),
    });
    let doc = Doc::load_contract(&ts_contract(paths).to_string()).unwrap();
    // The server trait gives the same raw response as for any raw operation, and the client the address or the bytes.
    let server = client_api::server(&doc).unwrap();
    assert!(server.contains("fn set_cookie(&self, ctx: Self::Ctx) -> impl Future<Output = Outcome<Response>> + Send"), "{server}");
    assert!(server.contains("Ok(rt::raw(reply))"), "{server}");
    let calls = client_api::calls(&doc).unwrap();
    assert!(calls.contains("pub fn set_cookie_path(&self) -> Result<String, Error>"), "{calls}");
    assert!(calls.contains("pub async fn put_cookie(&self, c_id: &str, body: &Plain) -> Result<bytes::Bytes, Error>"), "{calls}");
    assert!(client_api::types(&doc).is_ok());
    // Without the flag, 204 still has no content and content still isn't 204.
    for (code, schema) in [("204", Some("Plain")), ("200", None)] {
        let paths = json!({ "/x": ts_op("getX", "get", json!({}), answers(code, schema)) });
        let error = typescript(&ts_contract(paths)).unwrap_err();
        assert!(error.contains("204 has no content"), "{error}");
    }
}

#[test]
fn typescript_types_have_one_name_each() {
    // A schema named like an operation's query would be merged with it into one wrong type.
    let paths =
        json!({ "/a": ts_op("listA", "get", json!({ "parameters": [query_param("limit", false)] }), answers("200", Some("Plain"))) });
    let mut contract = ts_contract(paths);
    contract["components"]["schemas"]["ListAQuery"] = json!({ "type": "object", "properties": { "a": { "type": "boolean" } } });
    let error = typescript(&contract).unwrap_err();
    assert!(error.contains("ListAQuery") && error.contains("two types"), "{error}");
    // A schema can't take a name the file uses itself: it would change every raw answer, or every JSON field.
    for own in ["Response", "Record", "Promise", "Http", "Options"] {
        let mut contract = ts_contract(json!({}));
        contract["components"]["schemas"][own] = json!({ "type": "object", "properties": { "a": { "type": "boolean" } } });
        let error = typescript(&contract).unwrap_err();
        assert!(error.contains(own) && error.contains("uses this name itself"), "{error}");
    }
}

#[test]
fn typescript_ids_stay_in_their_place() {
    let paths = json!({ "/items/{itemId}/progress": ts_op("getProgress", "get", json!({ "parameters": [path_param("itemId")] }), answers("200", Some("Plain"))) });
    let ts = typescript(&ts_contract(paths)).unwrap();
    assert!(ts.contains("if (value === '' || value === '.' || value === '..') throw"), "{ts}");
    assert!(ts.contains("`/items/${segment(itemId)}/progress`"), "{ts}");
    assert!(!ts.contains("encodeURIComponent(itemId)"), "{ts}");
    // Without path parameters, the helper isn't there.
    assert!(!typescript(&ts_contract(json!({}))).unwrap().contains("segment"));
}
