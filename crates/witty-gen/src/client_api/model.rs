// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The contract as the emitter wants it, made from a [`Doc`], with every rule of the contract
//! checked on the way. Nothing here reads JSON: [`Doc`] did that.

use serde_json::{Value, json};

use witty_doc::{Doc, Kind, Limits, NamedSchema, Op, Param, Place, Prop};

/// A contract, checked.
#[derive(Debug)]
pub(super) struct Api {
    /// `info.version`.
    pub version: String,
    /// Every named schema, in the document's order.
    pub schemas: Vec<Schema>,
    /// Every operation, in the document's order.
    pub operations: Vec<Operation>,
}

/// A named schema.
#[derive(Debug)]
pub(super) enum Schema {
    /// An object, which becomes a struct.
    Object(Object),
    /// A list of words, which becomes an enum.
    Enum(Enum),
}

/// An object with named properties.
#[derive(Debug)]
pub(super) struct Object {
    pub name: String,
    pub description: String,
    pub fields: Vec<Field>,
    /// Whether a property that isn't listed is refused.
    pub closed: bool,
}

/// A property, or a parameter.
#[derive(Debug)]
pub(super) struct Field {
    /// Its name on the wire.
    pub name: String,
    pub description: String,
    pub kind: Type,
    pub required: bool,
    pub limits: Limits,
}

/// A string that is one of a list.
#[derive(Debug)]
pub(super) struct Enum {
    pub name: String,
    pub description: String,
    pub values: Vec<String>,
}

/// What a value is.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Type {
    String,
    /// Text that must never be shown or logged (`format: password`).
    Secret,
    Bool,
    I32,
    I64,
    F64,
    /// Any JSON object.
    Json,
    /// A list, with the limits on each entry.
    Array(Box<Type>, Box<Limits>),
    /// A named schema.
    Ref(String),
}

/// Who may call an operation (`x-witty-auth`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Auth {
    Public,
    User,
    Adult,
    Admin,
}

/// One method on one path.
#[derive(Debug)]
pub(super) struct Operation {
    pub id: String,
    pub method: String,
    pub path: String,
    /// Its one tag, which decides the server trait it's in.
    pub tag: String,
    pub summary: String,
    pub auth: Auth,
    /// Agreed but not built (`x-witty-status: planned`).
    pub planned: bool,
    /// Its answer isn't JSON from a schema: a stream, a file or a document (`x-witty-raw`).
    pub raw: bool,
    /// The largest body it takes, in bytes (`x-witty-max-body`).
    pub max_body: Option<u64>,
    /// Names of the parameters in the path.
    pub path_params: Vec<String>,
    pub query: Vec<Field>,
    pub body: Option<String>,
    /// The content types of a body sent as bytes, as they are (no JSON). It always has `max_body`.
    pub upload: Vec<String>,
    pub status: u16,
    pub answer: Option<String>,
}

const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

const OPERATION_KEYS: [&str; 11] = [
    "operationId",
    "tags",
    "summary",
    "description",
    "parameters",
    "requestBody",
    "responses",
    "x-witty-auth",
    "x-witty-status",
    "x-witty-raw",
    "x-witty-max-body",
];

fn at(at: &str, message: impl std::fmt::Display) -> String {
    format!("{at}: {message}")
}

impl Api {
    /// Checks a document against the contract's rules, or says which one it breaks.
    pub fn from_doc(d: &Doc) -> Result<Api, String> {
        let schemas = d.schemas.iter().map(named).collect::<Result<_, _>>()?;
        let operations = d.ops.iter().map(operation).collect::<Result<_, _>>()?;
        Ok(Api { version: d.version.trim().to_owned(), schemas, operations })
    }

    /// The tags, in the order they're first used.
    pub fn tags(&self) -> Vec<&str> {
        let mut tags: Vec<&str> = Vec::new();
        for op in &self.operations {
            if !tags.contains(&op.tag.as_str()) {
                tags.push(&op.tag);
            }
        }
        tags
    }
}

/// What a keyword list may hold, or the first one it holds that it may not.
fn known(keys: &[String], allowed: &[&str], place: &str) -> Result<(), String> {
    match keys.iter().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => Err(at(place, format!("the generator doesn't support `{key}` here"))),
        None => Ok(()),
    }
}

fn named(n: &NamedSchema) -> Result<Schema, String> {
    let (name, s) = (n.name.as_str(), &n.schema);
    let description = s.description.trim().to_owned();
    match &s.kind {
        Kind::Enum(values) if s.type_name == "string" => {
            known(&s.keys, &["type", "description", "enum"], name)?;
            let values: Vec<String> = values.iter().map(|v| v.trim().to_owned()).collect();
            if values.is_empty() || values.iter().any(|v| v.is_empty() || v == "unknown") {
                return Err(at(name, "an enum lists words, and `unknown` is kept for values from newer servers"));
            }
            Ok(Schema::Enum(Enum { name: name.into(), description, values }))
        }
        Kind::Object(props) => {
            known(&s.keys, &["type", "description", "required", "properties", "additionalProperties"], name)?;
            if s.keys.iter().any(|k| k == "additionalProperties") && !s.closed {
                return Err(at(name, "additionalProperties can only be false"));
            }
            let fields = props.iter().map(|p| field(name, p)).collect::<Result<_, _>>()?;
            Ok(Schema::Object(Object { name: name.into(), description, fields, closed: s.closed }))
        }
        _ => Err(at(name, "a named schema is an object or a list of words")),
    }
}

fn field(owner: &str, p: &Prop) -> Result<Field, String> {
    let (kind, limits) = inline(&p.schema.kind, &p.schema.limits, &p.schema.format, &p.schema.keys, &format!("{owner}.{}", p.name))?;
    Ok(Field { name: p.name.clone(), description: p.schema.description.trim().to_owned(), kind, required: p.required, limits })
}

/// A value's type and limits, from the keywords it uses, which may be only those it can turn into code.
fn inline(kind: &Kind, limits: &Limits, format: &str, keys: &[String], place: &str) -> Result<(Type, Limits), String> {
    let none = Limits::default();
    let kind = match kind {
        Kind::Ref(name) => {
            known(keys, &["$ref", "description"], place)?;
            return Ok((Type::Ref(name.clone()), none));
        }
        Kind::Shared(name) => return Err(at(place, format!("{name} is a schema of another document"))),
        Kind::String | Kind::Time => {
            known(keys, &["type", "description", "format", "minLength", "maxLength"], place)?;
            match format {
                "" | "date-time" => (Type::String, Limits { min: None, max: None, ..*limits }),
                "password" => (Type::Secret, Limits { min: None, max: None, ..*limits }),
                other => return Err(at(place, format!("format `{other}` isn't supported"))),
            }
        }
        Kind::Boolean => {
            known(keys, &["type", "description"], place)?;
            (Type::Bool, none)
        }
        Kind::Integer => {
            known(keys, &["type", "description", "format", "minimum", "maximum"], place)?;
            let own = Limits { min_len: None, max_len: None, ..*limits };
            match format {
                "int32" => (Type::I32, own),
                "int64" => (Type::I64, own),
                _ => return Err(at(place, "an integer says whether it is int32 or int64")),
            }
        }
        Kind::Number => {
            known(keys, &["type", "description"], place)?;
            (Type::F64, none)
        }
        Kind::Array(items) => {
            known(keys, &["type", "description", "items", "minItems", "maxItems"], place)?;
            let (inner, each) = inline(&items.kind, &items.limits, &items.format, &items.keys, &format!("{place}[]"))?;
            (Type::Array(Box::new(inner), Box::new(each)), Limits { min: None, max: None, ..*limits })
        }
        Kind::Object(_) | Kind::Map(_) => {
            known(keys, &["type", "description"], place)?;
            (Type::Json, none)
        }
        Kind::Enum(_) => {
            known(keys, &["type", "description"], place)?;
            return Err(at(place, "an enum is a named schema here"));
        }
        Kind::Any => return Err(at(place, "needs a type, and the type isn't supported here")),
    };
    Ok(kind)
}

/// What an operation answers when it goes wrong: every one must say it the same way.
fn problem_response() -> Value {
    json!({ "$ref": "#/components/responses/Problem" })
}

fn query(p: &Param, place: &str) -> Result<Field, String> {
    let (kind, limits) = inline(&p.kind, &p.limits, &p.format, &p.schema_keys, place)?;
    if matches!(kind, Type::Array(..) | Type::Json) {
        return Err(at(place, "a query parameter is one value"));
    }
    Ok(Field { name: p.name.trim().to_owned(), description: p.description.trim().to_owned(), kind, required: p.required, limits })
}

fn operation(op: &Op) -> Result<Operation, String> {
    let place = op.id.as_str();
    known(&op.keys, &OPERATION_KEYS, place)?;
    if !METHODS.contains(&op.method.as_str()) {
        return Err(at(place, format!("the generator doesn't support `{}` here", op.method.to_lowercase())));
    }
    let ext = |key: &str| op.ext.get(key);
    let words = |key: &str| ext(key).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    let auth = match words("x-witty-auth").as_str() {
        "public" => Auth::Public,
        "user" => Auth::User,
        "adult" => Auth::Adult,
        "admin" => Auth::Admin,
        _ => return Err(at(place, "x-witty-auth must say public, user, adult or admin")),
    };
    let planned = match ext("x-witty-status") {
        None => false,
        Some(_) if words("x-witty-status") == "planned" => true,
        Some(_) => return Err(at(place, "x-witty-status can only be planned")),
    };
    let tag = match op.tags.as_slice() {
        [tag] => tag.clone(),
        _ => return Err(at(place, "has exactly one tag")),
    };

    let (mut path_params, mut query_params) = (Vec::new(), Vec::new());
    for p in &op.params {
        known(&p.keys, &["name", "in", "required", "schema", "description"], place)?;
        let here = format!("{place}?{}", p.name.trim());
        match p.place {
            Place::Path => {
                let (kind, _) = inline(&p.kind, &p.limits, &p.format, &p.schema_keys, &here)?;
                if !p.required || kind != Type::String {
                    return Err(at(&here, "a path parameter is a required string"));
                }
                path_params.push(p.name.trim().to_owned());
            }
            Place::Query => query_params.push(query(p, &here)?),
            Place::Header => return Err(at(&here, "is in the path or the query")),
        }
    }
    let in_path: Vec<&str> = op.path.split('/').filter_map(|s| s.strip_prefix('{')?.strip_suffix('}')).collect();
    if in_path != path_params {
        return Err(at(place, "its path and its path parameters don't match, or are in another order"));
    }

    if (op.body.is_some() || !op.upload.is_empty()) && !op.body_required {
        return Err(at(place, "a requestBody is always required"));
    }
    if op.default_response.as_ref() != Some(&problem_response()) {
        return Err(at(place, "its default response must be #/components/responses/Problem"));
    }
    let mut worked = op.codes.iter().filter(|code| *code != "default");
    match (worked.next(), worked.next()) {
        (Some(code), None) if code.starts_with('2') => {}
        _ => return Err(at(place, "has exactly one response besides default, and it is a 2xx")),
    }
    let raw = match ext("x-witty-raw") {
        None => false,
        Some(Value::Bool(raw)) => *raw,
        Some(_) => return Err(at(place, "x-witty-raw is true or false")),
    };
    let max_body = match ext("x-witty-max-body") {
        None => None,
        // A limit that can't be read must never become no limit.
        Some(v) => Some(v.as_u64().filter(|n| *n > 0).ok_or_else(|| at(place, "x-witty-max-body is a whole number of bytes"))?),
    };
    if op.stream && !raw {
        return Err(at(place, "its content must be application/json, or x-witty-raw must be true"));
    }
    if !op.upload.is_empty() && max_body.is_none() {
        return Err(at(place, "a body that isn't JSON needs x-witty-max-body"));
    }
    let answer = if raw { None } else { op.answer.clone() };
    // A raw answer may be 204 too: it sets a header, such as a cookie, and has no content.
    if !raw && (op.status == 204) != answer.is_none() {
        return Err(at(place, "204 has no content, and every other status has some"));
    }

    Ok(Operation {
        id: op.id.clone(),
        method: op.method.clone(),
        path: op.path.clone(),
        tag,
        summary: op.summary.trim().to_owned(),
        auth,
        planned,
        raw,
        max_body,
        path_params,
        query: query_params,
        body: op.body.clone(),
        upload: op.upload.clone(),
        status: op.status,
        answer,
    })
}
