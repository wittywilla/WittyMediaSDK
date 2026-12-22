// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading an OpenAPI 3.1 document into the model the host, the generator and the engine share. It
//! is small on purpose: a server and a module read their routes with it, so it takes only serde_json.

pub mod parental;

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
    /// Its limits.
    pub limits: Limits,
    /// Its `format`, or an empty string. `password` marks a secret, `int32` and `int64` the size
    /// of an integer.
    pub format: String,
    /// Its `type`, or an empty string.
    pub type_name: String,
    /// Whether `additionalProperties: false` closes it, so a property it doesn't list is refused.
    pub closed: bool,
    /// Whether it may be null: its `type` lists `null`, or it is one of a schema and `null`.
    pub nullable: bool,
    /// Every keyword it has, in the document's order, for a generator that allows fewer than
    /// this reader does.
    pub keys: Vec<String>,
}

impl Schema {
    /// A type with nothing else said about it.
    pub fn plain(kind: Kind) -> Self {
        Schema {
            description: String::new(),
            kind,
            limits: Limits::default(),
            format: String::new(),
            type_name: String::new(),
            closed: false,
            nullable: false,
            keys: Vec::new(),
        }
    }
}

/// Limits on a value, as the document says them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    /// `minLength` of a string, or `minItems` of a list.
    pub min_len: Option<u64>,
    /// `maxLength` of a string, or `maxItems` of a list.
    pub max_len: Option<u64>,
    /// `minimum`.
    pub min: Option<i64>,
    /// `maximum`.
    pub max: Option<i64>,
}

/// What a type is, for a generator.
#[derive(Debug, Clone)]
pub enum Kind {
    /// Any JSON.
    Any,
    /// One of `components.schemas`, by name.
    Ref(String),
    /// A schema of the module API, which the Host API shares, by its name.
    Shared(String),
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
    /// Its limits.
    pub limits: Limits,
    /// Its `format`, or an empty string.
    pub format: String,
    /// Every keyword of the parameter itself, in the document's order.
    pub keys: Vec<String>,
    /// Every keyword of its schema, in the document's order.
    pub schema_keys: Vec<String>,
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
    /// The content types of a body that is bytes, not JSON (a file sent as it is). Empty for a JSON body or none.
    pub upload: Vec<String>,
    /// The answer's schema.
    pub answer: Option<String>,
    /// The answer is bytes.
    pub stream: bool,
    /// The body is bytes (`application/octet-stream`), not JSON.
    pub raw_body: bool,
    /// The most bytes a raw body may be (`x-witty-max-body`).
    pub max_body: Option<u64>,
    /// The raw body is a stream with no cap (`x-witty-body: stream`): it is never read whole. The
    /// code that serves it is given it as it arrives, and the client sends it from a stream.
    pub stream_body: bool,
    /// The status of a good answer, or the first of them.
    pub status: u16,
    /// Every status a good answer may have. More than one only for an operation that says
    /// `x-witty-chosen-status`, whose answers all have the same shape and whose host picks one.
    pub statuses: Vec<u16>,
    /// Its `x-` fields, such as a module route's `x-witty-auth`.
    pub ext: BTreeMap<String, Value>,
    /// Every keyword it has, in the document's order.
    pub keys: Vec<String>,
    /// Its `tags`.
    pub tags: Vec<String>,
    /// Whether its `requestBody` says `required: true`.
    pub body_required: bool,
    /// Its `default` response as written, if it has one.
    pub default_response: Option<Value>,
    /// The key of every response, `default` too, in the document's order.
    pub codes: Vec<String>,
}

impl Op {
    /// The parameters in the path.
    pub fn in_path(&self) -> impl Iterator<Item = &Param> {
        self.params.iter().filter(|p| p.place == Place::Path)
    }
    /// Whether the call upgrades to a WebSocket (`x-witty-websocket`): the client side is made by
    /// hand, and the server side is given the upgrade.
    pub fn websocket(&self) -> bool {
        self.ext.get("x-witty-websocket").is_some_and(|v| *v == true)
    }
    /// The parameters that aren't in the path.
    pub fn others(&self) -> impl Iterator<Item = &Param> {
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
    /// `x-witty-capability`: the capability a module needs to subscribe to it, or an empty string.
    pub capability: String,
}

type Result<T> = std::result::Result<T, String>;

const METHODS: [&str; 6] = ["get", "put", "post", "patch", "delete", "head"];

/// Keywords a generator acts on, or may leave to validation against the document itself.
const UNDERSTOOD: [&str; 26] = [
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
    "title",
    "const",
    "readOnly",
    "writeOnly",
    "deprecated",
    "allOf",
    "anyOf",
    "oneOf",
];

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect()
}

/// Where the Host API points at a schema of the module API, so that both have the same one.
const SHARED: &str = "https://schemas.wittymediaserver.com/module/7/module-api.json#/components/schemas/";

/// The name a `$ref` points at, or an empty string when it doesn't point into `components/schemas`.
fn named(reference: &str) -> &str {
    reference.strip_prefix("#/components/schemas/").unwrap_or_default()
}

impl Doc {
    /// Reads a module API document, or a module's own, or says what in it can't be used.
    pub fn load(text: &str) -> Result<Self> {
        let d = Self::load_contract(text)?;
        for op in &d.ops {
            let at = format!("{} {}", op.method, op.path);
            if let Some(p) = op.params.iter().find(|p| !matches!(p.kind, Kind::String | Kind::Integer | Kind::Number | Kind::Boolean)) {
                return Err(format!("{at}: parameter {:?}: a parameter is a string, a number or a boolean", p.name));
            }
            if !op.upload.is_empty() && !op.raw_body {
                return Err(format!("{at}: a body that isn't JSON is only for the media server's own contract"));
            }
            if op.ext.contains_key("x-witty-raw") {
                return Err(format!("{at}: x-witty-raw is only for the media server's own contract"));
            }
        }
        Ok(d)
    }

    /// Reads the media server's own contract, for `witty-gen`'s client_api, which checks
    /// the rest of its rules. It allows two things [`load`](Self::load) doesn't: a parameter that is
    /// a named schema, and a raw answer.
    pub fn load_contract(text_: &str) -> Result<Self> {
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
            d.events.push(Event {
                name: name.clone(),
                data: data.into(),
                summary: text(post, "summary"),
                capability: text(post, "x-witty-capability"),
            });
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
        let s = schema(&p["schema"], &at, names, 0)?;
        params.push(Param {
            name: text(p, "name"),
            place,
            required,
            description: text(p, "description"),
            kind: s.kind,
            limits: s.limits,
            format: s.format,
            keys: keys(p),
            schema_keys: s.keys,
        });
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
    // A body without application/json is bytes sent as they are: it names only the content types it takes.
    let types: Vec<String> = keys(&o["requestBody"]["content"]);
    let upload = if !types.is_empty() && !types.iter().any(|t| t == "application/json") { types } else { Vec::new() };
    if let Some(bad) = upload.iter().find(|t| t.split_once('/').is_none_or(|(a, b)| a.is_empty() || b.is_empty() || t.contains([' ', ';'])))
    {
        return Err(format!("requestBody: {bad:?} isn't a content type"));
    }
    // A module's route takes one kind: opaque bytes.
    let raw_body = upload.len() == 1 && upload[0] == "application/octet-stream";
    let body = match o.get("requestBody") {
        Some(b) if upload.is_empty() => Some(json(&b["content"], "requestBody")?),
        _ => None,
    };
    let max_body = o["x-witty-max-body"].as_u64();
    let stream_body = match o.get("x-witty-body") {
        None => false,
        Some(v) if v == "stream" && raw_body => true,
        Some(_) => return Err("x-witty-body is \"stream\", for a body of bytes (application/octet-stream)".into()),
    };
    if stream_body && o.get("x-witty-max-body").is_some() {
        return Err("a body is x-witty-body stream (no cap) or has x-witty-max-body, not both".into());
    }
    if !upload.is_empty() && max_body.is_none() && !stream_body {
        return Err("a raw body needs x-witty-max-body, or x-witty-body: stream for one with no cap".into());
    }
    let chosen = o["x-witty-chosen-status"] == true;
    let (mut statuses, mut answer, mut stream) = (Vec::<u16>::new(), None, false);
    let mut shapes = Vec::new();
    for (code, a) in o["responses"].as_object().ok_or("needs responses")? {
        // The good answer is a 2xx, or 101 for an operation that upgrades to a WebSocket.
        if !code.starts_with('2') && code != "101" {
            continue; // every error is a problem
        }
        if !statuses.is_empty() && !chosen {
            return Err("has more than one good answer".into());
        }
        statuses.push(code.parse().map_err(|_| format!("responses/{code}: name the status itself"))?);
        let (mut this_answer, mut this_stream) = (None, false);
        match a.get("content") {
            None => {}
            // A route that says its answer is raw may send any content, and none is read as a schema.
            Some(_) if o["x-witty-raw"] == true => this_stream = true,
            Some(c) if c.get("application/json").is_none() => this_stream = true,
            Some(c) => this_answer = Some(json(c, &format!("responses/{code}"))?),
        }
        shapes.push((this_answer.clone(), this_stream));
        (answer, stream) = (this_answer, this_stream);
    }
    if statuses.is_empty() {
        return Err("needs a good answer (2xx)".into());
    }
    if shapes.windows(2).any(|w| w[0] != w[1]) {
        return Err("has more than one good answer, and they aren't of one shape".into());
    }
    if statuses.len() > 1 && answer.is_none() {
        return Err("x-witty-chosen-status is for an operation whose good answers are JSON".into());
    }
    let status = statuses[0];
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
        upload,
        answer,
        stream,
        raw_body,
        max_body,
        stream_body,
        status,
        statuses,
        ext,
        keys: keys(o),
        tags: o["tags"].as_array().into_iter().flatten().map(|t| t.as_str().unwrap_or_default().trim().to_owned()).collect(),
        body_required: o["requestBody"]["required"] == true,
        default_response: o["responses"].get("default").cloned(),
        codes: o["responses"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).collect(),
    })
}

fn schema(v: &Value, at: &str, names: &BTreeSet<&str>, depth: usize) -> Result<Schema> {
    let o = v.as_object().filter(|_| depth < 50).ok_or(format!("{at}: needs a schema"))?;
    if let Some(k) = o.keys().find(|k| !UNDERSTOOD.contains(&k.as_str()) && !k.starts_with("x-")) {
        return Err(format!("{at}: {k:?} isn't supported in an API document"));
    }
    let below = |v: &Value, name: &str| schema(v, &format!("{at}/{name}"), names, depth + 1);
    if let Some(of) = ["allOf", "anyOf", "oneOf"].into_iter().find(|k| o.contains_key(*k)) {
        // One schema with something said about it here, or one that may be null: a type a generator can
        // write. Validation goes by the document itself.
        let null = |v: &&Value| v["type"] == "null";
        let all: Vec<&Value> = v[of].as_array().into_iter().flatten().collect();
        let mut rest = all.iter().filter(|v| of == "allOf" || !null(v));
        let (Some(one), None) = (rest.next(), rest.next()) else {
            return Err(format!("{at}: {of} here holds one schema, or with anyOf and oneOf one and null"));
        };
        if ["type", "properties", "items", "enum", "$ref", "const"].iter().any(|k| o.contains_key(*k)) {
            return Err(format!("{at}: {of} stands alone, with no type beside it"));
        }
        let s = below(one, of)?;
        let description = if text(v, "description").is_empty() { s.description.clone() } else { text(v, "description") };
        return Ok(Schema { nullable: s.nullable || all.iter().any(null), description, keys: keys(v), ..s });
    }
    // A type and null, in either order.
    let listed: Option<Vec<&str>> = v["type"].as_array().map(|l| l.iter().filter_map(Value::as_str).filter(|t| *t != "null").collect());
    let nullable = v["type"].as_array().is_some_and(|l| l.iter().any(|t| t == "null"));
    let said = match &listed {
        Some(l) => match l[..] {
            [one] if nullable => Some(one),
            _ => return Err(format!("{at}: a list of types here is one type and null")),
        },
        None => v["type"].as_str(),
    };
    let kind = if let Some(name) = v["$ref"].as_str().and_then(|r| r.strip_prefix(SHARED)) {
        Kind::Shared(name.to_owned())
    } else if let Some(r) = v["$ref"].as_str() {
        Kind::Ref(names.get(named(r)).ok_or(format!("{at}: there is nothing at {r}"))?.to_string())
    } else if let Some(l) = v["enum"].as_array() {
        Kind::Enum(
            l.iter().map(|x| x.as_str().map(str::to_owned)).collect::<Option<_>>().ok_or(format!("{at}: an enum here holds strings"))?,
        )
    } else if let Some(c) = o.get("const") {
        match c {
            Value::String(s) => Kind::Enum(vec![s.clone()]),
            Value::Bool(_) => Kind::Boolean,
            Value::Number(n) if n.is_f64() => Kind::Number,
            Value::Number(_) => Kind::Integer,
            _ => return Err(format!("{at}: a const here is a string, a number, or true or false")),
        }
    } else {
        match said {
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
                None => Kind::Map(Box::new(Schema::plain(Kind::Any))),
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
    let count = |key: &str| v[key].as_u64();
    let limits = Limits {
        min_len: if matches!(kind, Kind::Array(_)) { count("minItems") } else { count("minLength") },
        max_len: if matches!(kind, Kind::Array(_)) { count("maxItems") } else { count("maxLength") },
        min: v["minimum"].as_i64(),
        max: v["maximum"].as_i64(),
    };
    Ok(Schema {
        description: text(v, "description"),
        kind,
        limits,
        format: text(v, "format"),
        type_name: said.unwrap_or_default().to_owned(),
        closed: v["additionalProperties"] == false,
        nullable,
        keys: keys(v),
    })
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
    fn what_only_the_servers_contract_may_say() {
        let good = doc(&format!(r#""operationId":"a",{ID},{OK}"#));
        for (given, want) in [
            (good.replacen(r#""schema":{"type":"string"}"#, r##""schema":{"$ref":"#/components/schemas/A"}"##, 1), "a parameter is"),
            (good.replacen(r#""operationId""#, r#""x-witty-raw":true,"operationId""#, 1), "x-witty-raw"),
            (
                good.replacen(
                    r#""operationId""#,
                    r#""x-witty-max-body":1000,"requestBody":{"required":true,"content":{"image/png":{}}},"operationId""#,
                    1,
                ),
                "isn't JSON",
            ),
        ] {
            Doc::load_contract(&given).unwrap();
            let e = Doc::load(&given).unwrap_err();
            assert!(e.contains(want), "{given}\ngave {e:?}, want {want:?}");
        }
    }

    #[test]
    fn a_schema_may_be_null_or_one_value() {
        let with =
            |x: &str| doc(&format!(r#""operationId":"a",{ID},{OK}"#)).replacen(r#""x":{"type":"string"}"#, &format!(r#""x":{x}"#), 1);
        let read = |x: &str| match Doc::load(&with(x)).map(|d| d.schemas[0].schema.kind.clone()) {
            Ok(Kind::Object(p)) => Ok(p[0].schema.clone()),
            Ok(k) => panic!("{k:?}"),
            Err(e) => Err(e),
        };
        let s = read(r##"{"description":"d","anyOf":[{"$ref":"#/components/schemas/A"},{"type":"null"}]}"##).unwrap();
        assert!(s.nullable && s.description == "d" && matches!(s.kind, Kind::Ref(r) if r == "A"));
        let s = read(r#"{"type":["integer","null"],"readOnly":true}"#).unwrap();
        assert!(s.nullable && matches!(s.kind, Kind::Integer));
        let s = read(r##"{"allOf":[{"$ref":"#/components/schemas/A"}]}"##).unwrap();
        assert!(!s.nullable && matches!(s.kind, Kind::Ref(_)));
        assert!(matches!(read(r#"{"const":"v"}"#).unwrap().kind, Kind::Enum(v) if v == ["v"]));
        assert!(matches!(read(r#"{"const":2}"#).unwrap().kind, Kind::Integer));
        for wrong in [r#"{"type":["string","integer"]}"#, r#"{"oneOf":[{"type":"string"},{"type":"integer"}]}"#, r#"{"not":{}}"#] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_body_of_bytes_has_a_limit() {
        let put = |extra: &str| {
            doc(&format!(
                r#""operationId":"a",{ID},"requestBody":{{"content":{{"application/octet-stream":{{"schema":{{"type":"string"}}}}}}}},{extra}"responses":{{"204":{{}}}}"#
            ))
        };
        let d = Doc::load(&put(r#""x-witty-max-body":2097152,"#)).unwrap();
        assert!(d.ops[0].raw_body && d.ops[0].body.is_none() && d.ops[0].max_body == Some(2 << 20));
        assert!(Doc::load(&put("")).unwrap_err().contains("x-witty-max-body"));
        let mixed = put(r#""x-witty-max-body":5,"#)
            .replace(r#"{"application/octet-stream""#, r#"{"application/json":{},"application/octet-stream""#);
        assert!(Doc::load(&mixed).is_err(), "bytes and JSON together aren't supported");
        // A stream has no cap, and says so in place of one.
        let d = Doc::load(&put(r#""x-witty-body":"stream","#)).unwrap();
        assert!(d.ops[0].raw_body && d.ops[0].stream_body && d.ops[0].max_body.is_none());
        assert!(Doc::load(&put(r#""x-witty-body":"stream","x-witty-max-body":5,"#)).unwrap_err().contains("not both"));
        assert!(Doc::load(&put(r#""x-witty-body":"buffer","#)).unwrap_err().contains("x-witty-body"));
        let json = put(r#""x-witty-body":"stream","#).replace(
            r#""application/octet-stream":{"schema":{"type":"string"}}"#,
            r##""application/json":{"schema":{"$ref":"#/components/schemas/A"}}"##,
        );
        assert!(Doc::load(&json).unwrap_err().contains("x-witty-body"), "a JSON body is never a stream");
    }

    #[test]
    fn a_body_of_bytes_may_be_streamed_and_an_answer_may_have_a_chosen_status() {
        let put = |extra: &str, responses: &str| {
            doc(&format!(
                r#""operationId":"a",{ID},"requestBody":{{"content":{{"application/octet-stream":{{"schema":{{"type":"string"}}}}}}}},{extra}"responses":{{{responses}}}"#
            ))
        };
        let both = r##""201":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/A"}}}},"202":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/A"}}}}"##;
        let d = Doc::load(&put(r#""x-witty-body":"stream","x-witty-chosen-status":true,"#, both)).unwrap();
        let o = &d.ops[0];
        assert!(o.raw_body && o.stream_body && o.max_body.is_none() && o.body.is_none());
        assert_eq!((o.status, o.statuses.as_slice(), o.answer.as_deref()), (201, &[201, 202][..], Some("A")));
        for (given, want) in [
            (put(r#""x-witty-body":"stream","#, both), "more than one good answer"),
            (put(r#""x-witty-chosen-status":true,"#, both), "x-witty-max-body"),
            (put(r#""x-witty-body":"stream","x-witty-max-body":5,"#, r#""204":{}"#), "not both"),
            (
                put(
                    r#""x-witty-chosen-status":true,"x-witty-max-body":5,"#,
                    r##""201":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/A"}}}},"202":{}"##,
                ),
                "one shape",
            ),
        ] {
            let e = Doc::load(&given).unwrap_err();
            assert!(e.contains(want), "{given}\ngave {e:?}, want {want:?}");
        }
        let one = Doc::load(&put(r#""x-witty-max-body":9,"#, r#""204":{}"#)).unwrap();
        assert!(!one.ops[0].stream_body && one.ops[0].statuses == [204]);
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
            (good.replace(r#""type":"object""#, r#""type":["object","string"]"#), "one type and null"),
        ] {
            let e = Doc::load(&given).unwrap_err();
            assert!(e.contains(want), "{given}\ngave {e:?}, want {want:?}");
        }
    }
}
