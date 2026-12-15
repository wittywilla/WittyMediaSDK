// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading a document.

use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// One API.
#[derive(Debug, Clone)]
pub struct Doc {
    /// `info.title`.
    pub title: String,
    /// `info.version`.
    pub version: String,
    /// `components.schemas`, in the document's order.
    pub schemas: Vec<NamedSchema>,
    /// Every operation, in the document's order.
    pub ops: Vec<Op>,
    /// The webhooks: events the host sends.
    pub events: Vec<Event>,
}

/// One of `components.schemas`.
#[derive(Debug, Clone)]
pub struct NamedSchema {
    /// Its name.
    pub name: String,
    /// What it is.
    pub schema: Schema,
}

/// A type.
#[derive(Debug, Clone)]
pub struct Schema {
    /// Its description, or an empty string.
    pub description: String,
    /// What it is.
    pub kind: Kind,
}

/// What a type is, for a generator.
#[derive(Debug, Clone)]
pub enum Kind {
    /// Any JSON.
    Any,
    /// One of `components.schemas`, by name.
    Ref(String),
    /// An object with these properties.
    Object(Vec<Prop>),
    /// An object of any names, with values of one type.
    Map(Box<Schema>),
    /// A list.
    Array(Box<Schema>),
    /// A string.
    String,
    /// One of these strings.
    Enum(Vec<String>),
    /// A date and time (RFC 3339).
    Time,
    /// A whole number.
    Integer,
    /// A number.
    Number,
    /// True or false.
    Boolean,
}

/// A property of an object.
#[derive(Debug, Clone)]
pub struct Prop {
    /// Its name on the wire.
    pub name: String,
    /// Whether it is always there.
    pub required: bool,
    /// Its type.
    pub schema: Schema,
}

/// Where a parameter goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// In the path.
    Path,
    /// After the `?`.
    Query,
    /// In a header.
    Header,
}

/// A parameter of an operation.
#[derive(Debug, Clone)]
pub struct Param {
    /// Its name on the wire.
    pub name: String,
    /// Where it goes.
    pub place: Place,
    /// Whether a call must have it.
    pub required: bool,
    /// Its description, or an empty string.
    pub description: String,
    /// What it holds.
    pub kind: Kind,
}

/// One operation.
#[derive(Debug, Clone)]
pub struct Op {
    /// `operationId`.
    pub id: String,
    /// `GET`, `POST`…
    pub method: String,
    /// With its parameters in braces.
    pub path: String,
    /// What it does.
    pub summary: String,
    /// `x-witty-capability`, or an empty string.
    pub capability: String,
    /// `x-witty-since`, or an empty string.
    pub since: String,
    /// Path parameters in the path's order, then the others.
    pub params: Vec<Param>,
    /// The body's schema.
    pub body: Option<String>,
    /// The answer's schema.
    pub answer: Option<String>,
    /// The answer is bytes.
    pub stream: bool,
    /// The status of a good answer.
    pub status: u16,
    /// Its `x-` fields, such as a module route's `x-witty-auth`.
    pub ext: BTreeMap<String, Value>,
}

impl Op {
    pub(crate) fn in_path(&self) -> impl Iterator<Item = &Param> {
        self.params.iter().filter(|p| p.place == Place::Path)
    }
    pub(crate) fn others(&self) -> impl Iterator<Item = &Param> {
        self.params.iter().filter(|p| p.place != Place::Path)
    }
}

/// An event.
#[derive(Debug, Clone)]
pub struct Event {
    /// `library.scan.finished`.
    pub name: String,
    /// The schema of its data.
    pub data: String,
    /// When it is sent.
    pub summary: String,
}

type Result<T> = std::result::Result<T, String>;

const METHODS: [&str; 6] = ["get", "put", "post", "patch", "delete", "head"];

/// Keywords a generator acts on, or may leave to validation against the document itself.
const UNDERSTOOD: [&str; 18] = [
    "type",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "enum",
    "$ref",
    "description",
    "format",
    "minimum",
    "maximum",
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "pattern",
    "default",
    "examples",
];

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn named(reference: &str) -> &str {
    reference.trim_start_matches("#/components/schemas/")
}

impl Doc {
    /// Reads a document, or says what in it can't be used.
    pub fn load(text_: &str) -> Result<Self> {
        let root: Value = serde_json::from_str(text_).map_err(|e| format!("not valid JSON: {e}"))?;
        if !text(&root, "openapi").starts_with("3.1.") {
            return Err("not an OpenAPI 3.1 document: \"openapi\" must be 3.1.x".into());
        }
        let mut d = Doc {
            title: text(&root["info"], "title"),
            version: text(&root["info"], "version"),
            schemas: vec![],
            ops: vec![],
            events: vec![],
        };
        if d.title.is_empty() || d.version.is_empty() {
            return Err("info needs a title and a version".into());
        }
        let none = Map::new();
        let all = root["components"]["schemas"].as_object().unwrap_or(&none);
        let names: BTreeSet<&str> = all.keys().map(String::as_str).collect();
        for (name, v) in all {
            if !name.starts_with(|c: char| c.is_ascii_uppercase()) || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(format!("components/schemas/{name}: a name starts with a capital and has only letters and digits"));
            }
            d.schemas.push(NamedSchema { name: name.clone(), schema: schema(v, &format!("components/schemas/{name}"), &names, 0)? });
        }
        let mut seen = BTreeMap::new();
        for (path, item) in root["paths"].as_object().unwrap_or(&none) {
            let item = item
                .as_object()
                .filter(|_| path.starts_with('/'))
                .ok_or(format!("paths{path}: must be an object, at a path that starts with /"))?;
            for (method, o) in item {
                if !METHODS.contains(&method.as_str()) {
                    return Err(format!("paths{path}: {method:?} isn't supported here"));
                }
                let op = operation(o, method, path, &names).map_err(|e| format!("{} {path}: {e}", method.to_uppercase()))?;
                if let Some(other) = seen.insert(op.id.clone(), format!("{} {path}", op.method)) {
                    return Err(format!("{} {path}: the operationId {:?} is already that of {other}", op.method, op.id));
                }
                d.ops.push(op);
            }
        }
        for (name, hook) in root["webhooks"].as_object().unwrap_or(&none) {
            let post = &hook["post"];
            let parts = post["requestBody"]["content"]["application/json"]["schema"]["allOf"].as_array();
            let data = parts.into_iter().flatten().find_map(|s| s["properties"]["data"]["$ref"].as_str()).map(named);
            let data =
                data.filter(|n| names.contains(n)).ok_or(format!("webhooks/{name}: its body must be allOf Event and a data schema"))?;
            d.events.push(Event { name: name.clone(), data: data.into(), summary: text(post, "summary") });
        }
        Ok(d)
    }
}

fn operation(o: &Value, method: &str, path: &str, names: &BTreeSet<&str>) -> Result<Op> {
    let id = text(o, "operationId");
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    if id.len() > 64 || !id.starts_with(|c: char| c.is_ascii_alphabetic()) || !id.chars().all(fine) {
        return Err("needs an operationId of letters, digits, dots and underscores".into());
    }
    let mut params = Vec::new();
    for (i, p) in o["parameters"].as_array().into_iter().flatten().enumerate() {
        let at = format!("parameters/{i}");
        let required = p["required"] == true;
        let place = match p["in"].as_str() {
            Some("path") if !required => return Err(format!("{at}: a path parameter is always required")),
            Some("path") => Place::Path,
            Some("query") => Place::Query,
            Some("header") => Place::Header,
            _ => return Err(format!("{at}: in must be path, query or header")),
        };
        let kind = schema(&p["schema"], &at, names, 0)?.kind;
        if !matches!(kind, Kind::String | Kind::Integer | Kind::Number | Kind::Boolean) {
            return Err(format!("{at}: a parameter is a string, a number or a boolean"));
        }
        params.push(Param { name: text(p, "name"), place, required, description: text(p, "description"), kind });
    }
    let in_path: Vec<&str> = path.split('{').skip(1).filter_map(|s| s.split('}').next()).collect();
    if let Some(n) = in_path.iter().find(|n| !params.iter().any(|p| p.place == Place::Path && p.name == **n)) {
        return Err(format!("the path has {{{n}}}, with no parameter for it"));
    }
    if let Some(p) = params.iter().find(|p| p.place == Place::Path && !in_path.contains(&p.name.as_str())) {
        return Err(format!("the parameter {:?} isn't in the path", p.name));
    }
    params.sort_by_key(|p| in_path.iter().position(|n| p.place == Place::Path && *n == p.name).unwrap_or(usize::MAX));

    let json = |content: &Value, at: &str| -> Result<String> {
        if let Some(other) = content.as_object().into_iter().flatten().map(|(k, _)| k).find(|k| *k != "application/json") {
            return Err(format!("{at}: {other} isn't supported, only application/json"));
        }
        let r = named(content["application/json"]["schema"]["$ref"].as_str().unwrap_or_default());
        names.get(r).map(|n| (*n).to_owned()).ok_or(format!("{at}: its schema must be a $ref to one of components/schemas"))
    };
    let body = o.get("requestBody").map(|b| json(&b["content"], "requestBody")).transpose()?;
    let (mut status, mut answer, mut stream) = (0, None, false);
    for (code, a) in o["responses"].as_object().ok_or("needs responses")? {
        if !code.starts_with('2') {
            continue; // every error is a problem
        }
        if status != 0 {
            return Err("has more than one good answer".into());
        }
        status = code.parse().map_err(|_| format!("responses/{code}: name the status itself"))?;
        match a.get("content") {
            None => {}
            Some(c) if c.get("application/json").is_none() => stream = true,
            Some(c) => answer = Some(json(c, &format!("responses/{code}"))?),
        }
    }
    if status == 0 {
        return Err("needs a good answer (2xx)".into());
    }
    let ext = o.as_object().into_iter().flatten().filter(|(k, _)| k.starts_with("x-")).map(|(k, v)| (k.clone(), v.clone())).collect();
    Ok(Op {
        id,
        method: method.to_uppercase(),
        path: path.into(),
        summary: text(o, "summary"),
        capability: text(o, "x-witty-capability"),
        since: text(o, "x-witty-since"),
        params,
        body,
        answer,
        stream,
        status,
        ext,
    })
}

fn schema(v: &Value, at: &str, names: &BTreeSet<&str>, depth: usize) -> Result<Schema> {
    let o = v.as_object().filter(|_| depth < 50).ok_or(format!("{at}: needs a schema"))?;
    if let Some(k) = o.keys().find(|k| !UNDERSTOOD.contains(&k.as_str()) && !k.starts_with("x-")) {
        return Err(format!("{at}: {k:?} isn't supported in an API document"));
    }
    let below = |v: &Value, name: &str| schema(v, &format!("{at}/{name}"), names, depth + 1);
    let kind = if let Some(r) = v["$ref"].as_str() {
        Kind::Ref(names.get(named(r)).ok_or(format!("{at}: there is nothing at {r}"))?.to_string())
    } else if let Some(l) = v["enum"].as_array() {
        Kind::Enum(
            l.iter().map(|x| x.as_str().map(str::to_owned)).collect::<Option<_>>().ok_or(format!("{at}: an enum here holds strings"))?,
        )
    } else {
        match v["type"].as_str() {
            None if !o.contains_key("type") => Kind::Any,
            Some("string") if v["format"] == "date-time" => Kind::Time,
            Some("string") => Kind::String,
            Some("integer") => Kind::Integer,
            Some("number") => Kind::Number,
            Some("boolean") => Kind::Boolean,
            Some("array") => Kind::Array(Box::new(below(&v["items"], "items")?)),
            Some("object") => match v["properties"].as_object() {
                None if v["additionalProperties"].is_object() => {
                    Kind::Map(Box::new(below(&v["additionalProperties"], "additionalProperties")?))
                }
                None => Kind::Map(Box::new(Schema { description: String::new(), kind: Kind::Any })),
                Some(props) => {
                    let required: Vec<&str> = v["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    if let Some(r) = required.iter().find(|r| !props.contains_key(**r)) {
                        return Err(format!("{at}: required names {r:?}, which isn't a property"));
                    }
                    let one = |(name, v): (&String, &Value)| {
                        let schema = below(v, &format!("properties/{name}"))?;
                        Ok(Prop { name: name.clone(), required: required.contains(&name.as_str()), schema })
                    };
                    Kind::Object(props.iter().map(one).collect::<Result<_>>()?)
                }
            },
            _ => return Err(format!("{at}: the type {} isn't supported", v["type"])),
        }
    };
    Ok(Schema { description: text(v, "description"), kind })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = r#""parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]"#;
    const OK: &str = r##""responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/A"}}}}}"##;

    fn doc(op: &str) -> String {
        format!(
            r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1.0.0"}},"paths":{{"/a/{{id}}":{{"get":{{{op}}}}}}},"components":{{"schemas":{{"A":{{"type":"object","properties":{{"x":{{"type":"string"}}}}}}}}}}}}"#
        )
    }

    #[test]
    fn refuses_what_it_would_lose() {
        let good = doc(&format!(r#""operationId":"a",{ID},{OK}"#));
        Doc::load(&good).unwrap();
        for (given, want) in [
            ("[]".to_owned(), "not an OpenAPI 3.1 document"),
            (r#"{"openapi":"3.0.0"}"#.to_owned(), "not an OpenAPI 3.1 document"),
            (doc(&format!("{ID},{OK}")), "operationId"),
            (doc(&format!(r#""operationId":"a",{OK}"#)), "no parameter for it"),
            (doc(&format!(r#""operationId":"a",{ID}"#)), "responses"),
            (doc(&format!(r#""operationId":"a",{ID},"responses":{{}}"#)), "good answer"),
            (
                doc(&format!(r#""operationId":"a",{ID},"responses":{{"200":{{"content":{{"text/csv":{{}},"application/json":{{}}}}}}}}"#)),
                "text/csv",
            ),
            (good.replace(r#"{"type":"string"}}}"#, r#"{"oneOf":[]}}}"#), "oneOf"),
            (good.replace("schemas/A\"", "schemas/B\""), "$ref"),
            (good.replace(r#""type":"object""#, r#""type":["object","null"]"#), "isn't supported"),
        ] {
            let e = Doc::load(&given).unwrap_err();
            assert!(e.contains(want), "{given}\ngave {e:?}, want {want:?}");
        }
    }
}
