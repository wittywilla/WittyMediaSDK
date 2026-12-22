// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A JSON Schema (2020-12) validator for the part of it the SDK's schemas and a module's own use.
//!
//! It is small on purpose: a full validator costs megabytes in a binary that only ever checks a
//! handful of known documents. What it does not know is refused when a schema is compiled, never
//! quietly ignored, so a schema can't look stricter than it is.
//!
//! Known: `$schema`, `$id`, `$defs`, `$ref` (to the same document, or to a document given to
//! [`Validator::new`] by its `$id`), `type`, `properties`, `required`, `dependentRequired`, `additionalProperties`,
//! `patternProperties`, `propertyNames`, `minProperties`, `maxProperties`, `unevaluatedProperties`,
//! `items`, `prefixItems`, `minItems`, `maxItems`, `uniqueItems`, `contains`, `enum`, `const`,
//! `minimum`, `maximum`, `exclusiveMinimum`, `exclusiveMaximum`, `multipleOf`, `minLength`,
//! `maxLength`, `pattern`, `allOf`, `anyOf`, `oneOf`, `not`, `if`/`then`/`else`, `format` (uri,
//! uri-reference, date-time, date, email, hostname, ipv4, ipv6, uuid, regex; another format is
//! only a note), and `x-witty-max-bytes`, which limits the JSON of a value, written out.
//! Annotations (`description`, `title`, `default`, `examples`, `deprecated`, `readOnly`,
//! `writeOnly`, `$comment`, `contentMediaType`, `contentEncoding`, and any `x-` word) are ignored.

use crate::Mismatch;
use regex::Regex;
use serde_json::{Number, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// The keyword that limits the JSON of a value, written out, in bytes.
pub const MAX_BYTES: &str = "x-witty-max-bytes";

/// Words of a schema that say nothing about validity.
const NOTES: [&str; 14] = [
    "$schema",
    "$id",
    "$comment",
    "description",
    "title",
    "default",
    "examples",
    "example",
    "deprecated",
    "readOnly",
    "writeOnly",
    "contentMediaType",
    "contentEncoding",
    "$defs",
];

const NULL: u8 = 1;
const BOOLEAN: u8 = 2;
const OBJECT: u8 = 4;
const ARRAY: u8 = 8;
const STRING: u8 = 16;
const NUMBER: u8 = 32;
const INTEGER: u8 = 64;

/// A list of names.
fn names(v: &Value) -> Option<Vec<String>> {
    v.as_array()?.iter().map(|n| n.as_str().map(str::to_owned)).collect()
}

/// A compiled JSON Schema.
#[derive(Debug)]
pub struct Validator {
    nodes: Vec<Node>,
    root: usize,
    /// Whether any schema asks which properties were looked at.
    track: bool,
}

#[derive(Debug)]
enum Node {
    Pending,
    Always,
    Never,
    Rules(Box<Rules>),
}

#[derive(Debug, Default)]
struct Rules {
    reference: Option<usize>,
    types: u8,
    props: HashMap<String, usize>,
    required: Vec<String>,
    /// Names, each with those that must be there when it is.
    with: Vec<(String, Vec<String>)>,
    additional: Option<usize>,
    patterns: Vec<(Regex, usize)>,
    names: Option<usize>,
    min_props: Option<u64>,
    max_props: Option<u64>,
    unevaluated: Option<usize>,
    items: Option<usize>,
    prefix: Vec<usize>,
    min_items: Option<u64>,
    max_items: Option<u64>,
    unique: bool,
    contains: Option<usize>,
    choices: Option<Vec<Value>>,
    constant: Option<Value>,
    min: Option<Number>,
    max: Option<Number>,
    above: Option<Number>,
    below: Option<Number>,
    multiple: Option<Number>,
    min_len: Option<u64>,
    max_len: Option<u64>,
    pattern: Option<(Regex, String)>,
    format: Option<(Format, String)>,
    all: Vec<usize>,
    any: Vec<usize>,
    one: Vec<usize>,
    not: Option<usize>,
    cond: Option<usize>,
    then: Option<usize>,
    otherwise: Option<usize>,
    max_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
enum Format {
    Uri,
    UriReference,
    DateTime,
    Date,
    Email,
    Hostname,
    Ipv4,
    Ipv6,
    Uuid,
    Regex,
}

/// The names a document is known by, and the document.
struct Doc<'a> {
    id: Option<&'a str>,
    root: &'a Value,
}

struct Compiler<'a> {
    docs: Vec<Doc<'a>>,
    nodes: Vec<Node>,
    memo: HashMap<(usize, String), usize>,
    track: bool,
}

impl Validator {
    /// Compiles a schema. `known` are the other documents it may refer to, each by its `$id`.
    /// A schema that uses a keyword this doesn't know is an error that names it.
    pub fn new(schema: &Value, known: &[&Value]) -> Result<Self, String> {
        let mut docs = vec![Doc { id: schema.get("$id").and_then(Value::as_str), root: schema }];
        docs.extend(known.iter().map(|k| Doc { id: k.get("$id").and_then(Value::as_str), root: k }));
        let mut c = Compiler { docs, nodes: Vec::new(), memo: HashMap::new(), track: false };
        let root = c.compile(0, schema, "", Some((0, String::new())))?;
        Ok(Self { nodes: c.nodes, root, track: c.track })
    }

    /// Every way a document doesn't fit, unsorted.
    pub fn errors(&self, doc: &Value) -> Vec<Mismatch> {
        let mut out = Vec::new();
        self.eval(self.root, doc, &mut String::new(), &mut out, &mut HashSet::new());
        out
    }

    /// Whether a document fits.
    pub fn is_valid(&self, doc: &Value) -> bool {
        self.valid(self.root, doc)
    }

    fn valid(&self, i: usize, v: &Value) -> bool {
        let mut out = Vec::new();
        self.eval(i, v, &mut String::new(), &mut out, &mut HashSet::new());
        out.is_empty()
    }

    fn eval(&self, i: usize, v: &Value, at: &mut String, out: &mut Vec<Mismatch>, seen: &mut HashSet<String>) {
        let r = match &self.nodes[i] {
            Node::Always | Node::Pending => return,
            Node::Never => return out.push(bad(at, "falseSchema", "nothing is allowed here")),
            Node::Rules(r) => r,
        };
        if let Some(t) = r.reference {
            self.eval(t, v, at, out, seen);
        }
        if r.types != 0 && !has_type(v, r.types) {
            out.push(bad(at, "type", format!("{} is not of {}", short(v), type_names(r.types))));
        }
        match v {
            Value::Object(o) => self.object(r, o, v, at, out, seen),
            Value::Array(a) => self.array(r, a, v, at, out),
            Value::String(s) => text(r, s, v, at, out),
            Value::Number(n) => number(r, n, v, at, out),
            _ => {}
        }
        if let Some(max) = r.max_bytes
            && json_len(v) > max
        {
            out.push(bad(at, MAX_BYTES, format!("it is more than {} of JSON", size(max))));
        }
        if let Some(e) = &r.choices
            && !e.iter().any(|x| same(x, v))
        {
            let all: Vec<String> = e.iter().map(Value::to_string).collect();
            out.push(bad(at, "enum", format!("{} isn't one of {}", short(v), all.join(", "))));
        }
        if let Some(c) = &r.constant
            && !same(c, v)
        {
            out.push(bad(at, "const", format!("{c} was expected")));
        }
        self.combine(r, v, at, out, seen);
        if let (Some(u), Value::Object(o)) = (r.unevaluated, v) {
            let left: Vec<&String> = o.keys().filter(|k| !seen.contains(*k)).collect();
            for k in left {
                self.child(u, k, &o[k], at, out, "unevaluatedProperties", seen);
            }
        }
    }

    /// A property that nothing has looked at, held to `index`; an `Always` or a schema that holds.
    #[allow(clippy::too_many_arguments)]
    fn child(
        &self,
        index: usize,
        key: &str,
        v: &Value,
        at: &mut String,
        out: &mut Vec<Mismatch>,
        keyword: &str,
        seen: &mut HashSet<String>,
    ) {
        let n = at.len();
        push_key(at, key);
        if matches!(self.nodes[index], Node::Never) {
            out.push(bad(at, keyword, format!("the property {key:?} isn't allowed here")));
        } else {
            self.eval(index, v, at, out, &mut HashSet::new());
        }
        at.truncate(n);
        if self.track {
            seen.insert(key.to_owned());
        }
    }

    fn object(
        &self,
        r: &Rules,
        o: &serde_json::Map<String, Value>,
        v: &Value,
        at: &mut String,
        out: &mut Vec<Mismatch>,
        seen: &mut HashSet<String>,
    ) {
        for k in &r.required {
            if !o.contains_key(k) {
                out.push(bad(at, "required", format!("the property {} is missing", Value::from(k.as_str()))));
            }
        }
        for (k, with) in r.with.iter().filter(|(k, _)| o.contains_key(k)) {
            for n in with.iter().filter(|n| !o.contains_key(*n)) {
                let (n, k) = (Value::from(n.as_str()), Value::from(k.as_str()));
                out.push(bad(at, "dependentRequired", format!("the property {n} is missing, which {k} needs")));
            }
        }
        if let Some(n) = r.min_props
            && (o.len() as u64) < n
        {
            out.push(bad(at, "minProperties", format!("{} does not have enough properties", short(v))));
        }
        if let Some(n) = r.max_props
            && o.len() as u64 > n
        {
            out.push(bad(at, "maxProperties", format!("{} has too many properties", short(v))));
        }
        for (k, x) in o {
            let mut known = false;
            if let Some(&p) = r.props.get(k) {
                known = true;
                self.sub(p, k, x, at, out, seen);
            }
            for (re, p) in &r.patterns {
                if re.is_match(k) {
                    known = true;
                    self.sub(*p, k, x, at, out, seen);
                }
            }
            if !known && let Some(p) = r.additional {
                self.child(p, k, x, at, out, "additionalProperties", seen);
            }
            if let Some(p) = r.names {
                let mut inner = Vec::new();
                self.eval(p, &Value::from(k.as_str()), &mut String::new(), &mut inner, &mut HashSet::new());
                if let Some(first) = inner.first() {
                    out.push(bad(at, "propertyNames", format!("a name isn't allowed: {}", first.message)));
                }
            }
        }
    }

    fn sub(&self, i: usize, key: &str, v: &Value, at: &mut String, out: &mut Vec<Mismatch>, seen: &mut HashSet<String>) {
        let n = at.len();
        push_key(at, key);
        self.eval(i, v, at, out, &mut HashSet::new());
        at.truncate(n);
        if self.track {
            seen.insert(key.to_owned());
        }
    }

    fn array(&self, r: &Rules, a: &[Value], v: &Value, at: &mut String, out: &mut Vec<Mismatch>) {
        if let Some(n) = r.min_items
            && (a.len() as u64) < n
        {
            out.push(bad(at, "minItems", format!("{} has fewer than {n} items", short(v))));
        }
        if let Some(n) = r.max_items
            && a.len() as u64 > n
        {
            out.push(bad(at, "maxItems", format!("{} has more than {n} items", short(v))));
        }
        if r.unique && a.iter().enumerate().any(|(i, x)| a[..i].iter().any(|y| same(x, y))) {
            out.push(bad(at, "uniqueItems", format!("{} has non-unique elements", short(v))));
        }
        for (i, x) in a.iter().enumerate() {
            let Some(&p) = r.prefix.get(i).or(r.items.as_ref()) else { continue };
            let n = at.len();
            at.push('/');
            at.push_str(&i.to_string());
            self.eval(p, x, at, out, &mut HashSet::new());
            at.truncate(n);
        }
        if let Some(c) = r.contains
            && !a.iter().any(|x| self.valid(c, x))
        {
            out.push(bad(at, "contains", format!("None of {} are valid under the given schema", short(v))));
        }
    }

    fn combine(&self, r: &Rules, v: &Value, at: &mut String, out: &mut Vec<Mismatch>, seen: &mut HashSet<String>) {
        for &b in &r.all {
            self.eval(b, v, at, out, seen);
        }
        if !r.any.is_empty() {
            let (valid, branches) = self.branches(&r.any, v, at, seen, false);
            if valid == 0 {
                explain(branches, "anyOf", at, out);
            }
        }
        if !r.one.is_empty() {
            let (valid, branches) = self.branches(&r.one, v, at, seen, true);
            match valid {
                0 => explain(branches, "oneOf", at, out),
                1 => {}
                _ => out.push(bad(at, "oneOf", "it matches more than one of the shapes allowed here")),
            }
        }
        if let Some(n) = r.not {
            let mut inner = Vec::new();
            self.eval(n, v, at, &mut inner, &mut HashSet::new());
            if inner.is_empty() {
                out.push(bad(at, "not", "it has a shape that isn't allowed here"));
            }
        }
        if let Some(c) = r.cond {
            let mut inner = Vec::new();
            let mut s = HashSet::new();
            self.eval(c, v, at, &mut inner, &mut s);
            if inner.is_empty() {
                seen.extend(s);
                if let Some(t) = r.then {
                    self.eval(t, v, at, out, seen);
                }
            } else if let Some(e) = r.otherwise {
                self.eval(e, v, at, out, seen);
            }
        }
    }

    /// How many of the branches hold, and the errors of those that don't. The properties a
    /// branch that holds looked at count as looked at.
    fn branches(&self, list: &[usize], v: &Value, at: &mut String, seen: &mut HashSet<String>, all: bool) -> (usize, Vec<Vec<Mismatch>>) {
        let (mut valid, mut wrong) = (0, Vec::new());
        for &b in list {
            let (mut errs, mut s) = (Vec::new(), HashSet::new());
            self.eval(b, v, at, &mut errs, &mut s);
            if errs.is_empty() {
                valid += 1;
                seen.extend(s);
                if !all && !self.track {
                    break;
                }
            } else {
                wrong.push(errs);
            }
        }
        (valid, wrong)
    }
}

fn text(r: &Rules, s: &str, v: &Value, at: &str, out: &mut Vec<Mismatch>) {
    if r.min_len.is_some() || r.max_len.is_some() {
        let n = s.chars().count() as u64;
        if r.min_len.is_some_and(|m| n < m) {
            out.push(bad(at, "minLength", format!("{} is shorter than {} characters", short(v), r.min_len.unwrap_or(0))));
        }
        if r.max_len.is_some_and(|m| n > m) {
            out.push(bad(at, "maxLength", format!("{} is longer than {} characters", short(v), r.max_len.unwrap_or(0))));
        }
    }
    if let Some((re, source)) = &r.pattern
        && !re.is_match(s)
    {
        out.push(bad(at, "pattern", format!("{} doesn't match {source}", short(v))));
    }
    if let Some((f, name)) = &r.format
        && !f.holds(s)
    {
        out.push(bad(at, "format", format!("{} is not a {name:?}", short(v))));
    }
}

fn number(r: &Rules, n: &Number, v: &Value, at: &str, out: &mut Vec<Mismatch>) {
    type Holds = fn(Ordering) -> bool;
    let limits: [(&Option<Number>, Holds, &str, &str); 4] = [
        (&r.min, Ordering::is_ge, "minimum", "is less than the minimum of"),
        (&r.max, Ordering::is_le, "maximum", "is greater than the maximum of"),
        (&r.above, Ordering::is_gt, "exclusiveMinimum", "is less than or equal to the minimum of"),
        (&r.below, Ordering::is_lt, "exclusiveMaximum", "is greater than or equal to the maximum of"),
    ];
    for (limit, holds, keyword, what) in limits {
        if let Some(m) = limit
            && !holds(compare(n, m))
        {
            out.push(bad(at, keyword, format!("{v} {what} {m}")));
        }
    }
    if let Some(m) = &r.multiple
        && !multiple(n, m)
    {
        out.push(bad(at, "multipleOf", format!("{v} is not a multiple of {m}")));
    }
}

/// Says why none of the branches of `anyOf` or `oneOf` held. The branch that came nearest says
/// more than "none of them", when one clearly did.
fn explain(branches: Vec<Vec<Mismatch>>, keyword: &str, at: &str, out: &mut Vec<Mismatch>) {
    let wrong_kind = |b: &Vec<Mismatch>| b.iter().any(|m| m.keyword == "type" && m.pointer == at);
    let mut near: Vec<Vec<Mismatch>> = branches.into_iter().filter(|b| !wrong_kind(b)).collect();
    near.sort_by_key(Vec::len);
    match near.len() {
        1 => out.extend(near.remove(0)),
        n if n >= 2 && near[0].len() < near[1].len() => out.extend(near.remove(0)),
        _ => out.push(bad(at, keyword, "it doesn't match any of the shapes allowed here")),
    }
}

fn bad(at: &str, keyword: &str, message: impl Into<String>) -> Mismatch {
    Mismatch { pointer: at.to_owned(), keyword: keyword.to_owned(), message: message.into() }
}

fn push_key(at: &mut String, key: &str) {
    at.push('/');
    for c in key.chars() {
        match c {
            '~' => at.push_str("~0"),
            '/' => at.push_str("~1"),
            c => at.push(c),
        }
    }
}

pub(crate) fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 { s.chars().take(77).chain("...".chars()).collect() } else { s }
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 && b % (1 << 20) == 0 => format!("{} MB", b >> 20),
        b if b >= 1 << 10 && b % (1 << 10) == 0 => format!("{} KB", b >> 10),
        b => format!("{b} bytes"),
    }
}

/// How long a value is, as JSON written out.
fn json_len(v: &Value) -> u64 {
    struct Count(u64);
    impl std::io::Write for Count {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 += b.len() as u64;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    serde_json::to_writer(&mut c, v).expect("a value is JSON");
    c.0
}

fn has_type(v: &Value, types: u8) -> bool {
    let is = match v {
        Value::Null => NULL,
        Value::Bool(_) => BOOLEAN,
        Value::Object(_) => OBJECT,
        Value::Array(_) => ARRAY,
        Value::String(_) => STRING,
        Value::Number(n) => {
            let whole = n.is_i64() || n.is_u64() || n.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0);
            NUMBER | if whole { INTEGER } else { 0 }
        }
    };
    types & is != 0
}

fn type_names(types: u8) -> String {
    let names: Vec<String> = [
        (NULL, "null"),
        (BOOLEAN, "boolean"),
        (OBJECT, "object"),
        (ARRAY, "array"),
        (STRING, "string"),
        (NUMBER, "number"),
        (INTEGER, "integer"),
    ]
    .iter()
    .filter(|(b, _)| types & b != 0)
    .map(|(_, n)| format!("{n:?}"))
    .collect();
    format!("{} {}", if names.len() == 1 { "type" } else { "types" }, names.join(", "))
}

fn compare(a: &Number, b: &Number) -> Ordering {
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return x.cmp(&y);
    }
    if let (Some(x), Some(y)) = (a.as_u64(), b.as_u64()) {
        return x.cmp(&y);
    }
    a.as_f64().partial_cmp(&b.as_f64()).unwrap_or(Ordering::Equal)
}

fn multiple(a: &Number, m: &Number) -> bool {
    if let (Some(x), Some(y)) = (a.as_i64(), m.as_i64()) {
        return y != 0 && x.checked_rem(y) == Some(0);
    }
    let (Some(x), Some(y)) = (a.as_f64(), m.as_f64()) else { return false };
    let q = x / y;
    q.is_finite() && (q - q.round()).abs() <= 1e-9 * q.abs().max(1.0)
}

/// JSON equality, in which 1 and 1.0 are the same number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => compare(x, y) == Ordering::Equal,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, x)| y.get(k).is_some_and(|y| same(x, y))),
        _ => a == b,
    }
}

impl Compiler<'_> {
    /// Compiles a schema found at a pointer of document `doc`. `key` is set for what a `$ref` can
    /// reach, so each is compiled once and a schema that refers to itself ends.
    fn compile(&mut self, doc: usize, schema: &Value, at: &str, key: Option<(usize, String)>) -> Result<usize, String> {
        let i = self.nodes.len();
        self.nodes.push(Node::Pending);
        if let Some(k) = key {
            self.memo.insert(k, i);
        }
        let node = match schema {
            Value::Bool(true) => Node::Always,
            Value::Bool(false) => Node::Never,
            Value::Object(_) => Node::Rules(Box::new(self.rules(doc, schema, at)?)),
            _ => return Err(format!("{} isn't a schema: a schema is an object or true or false", place(at))),
        };
        self.nodes[i] = node;
        Ok(i)
    }

    fn child(&mut self, doc: usize, schema: &Value, at: &str, word: &str) -> Result<usize, String> {
        let mut p = at.to_owned();
        let mut w = String::new();
        push_key(&mut w, word);
        p.push_str(&w);
        if let Some(&i) = self.memo.get(&(doc, p.clone())) {
            return Ok(i);
        }
        self.compile(doc, schema, &p, Some((doc, p.clone())))
    }

    fn rules(&mut self, doc: usize, schema: &Value, at: &str) -> Result<Rules, String> {
        let mut r = Rules::default();
        let Some(o) = schema.as_object() else { return Err(format!("{} isn't a schema", place(at))) };
        let count = |v: &Value, k: &str| v.as_u64().ok_or_else(|| format!("{}: {k} is a whole number of 0 or more", place(at)));
        let number = |v: &Value, k: &str| match v {
            Value::Number(n) => Ok(n.clone()),
            _ => Err(format!("{}: {k} is a number", place(at))),
        };
        let list = |v: &Value, k: &str| match v.as_array() {
            Some(a) if !a.is_empty() => Ok(a.clone()),
            _ => Err(format!("{}: {k} is a list of at least one schema", place(at))),
        };
        for (k, v) in o {
            let k = k.as_str();
            let at_k = format!("{at}/{}", k.replace('~', "~0").replace('/', "~1"));
            match k {
                "$ref" => {
                    let target = v.as_str().ok_or_else(|| format!("{}: $ref is a text", place(at)))?;
                    r.reference = Some(self.reference(doc, target, at)?);
                }
                "type" => {
                    let names: Vec<&str> = match v {
                        Value::String(s) => vec![s],
                        Value::Array(a) => a.iter().map(|t| t.as_str().unwrap_or_default()).collect(),
                        _ => vec![],
                    };
                    for n in &names {
                        r.types |= match *n {
                            "null" => NULL,
                            "boolean" => BOOLEAN,
                            "object" => OBJECT,
                            "array" => ARRAY,
                            "string" => STRING,
                            "number" => NUMBER,
                            "integer" => INTEGER,
                            other => return Err(format!("{}: {other:?} isn't a type of JSON", place(at))),
                        };
                    }
                    if names.is_empty() {
                        return Err(format!("{}: type is a name or a list of names", place(at)));
                    }
                }
                "properties" | "patternProperties" => {
                    let m = v.as_object().ok_or_else(|| format!("{}: {k} is an object of schemas", place(at)))?;
                    for (name, s) in m {
                        let i = self.child(doc, s, &at_k, name)?;
                        if k == "properties" {
                            r.props.insert(name.clone(), i);
                        } else {
                            let re =
                                Regex::new(name).map_err(|e| format!("{}: the pattern {name:?} isn't one this reads: {e}", place(at)))?;
                            r.patterns.push((re, i));
                        }
                    }
                }
                "required" => {
                    r.required = names(v).ok_or_else(|| format!("{}: required is a list of names", place(at)))?;
                }
                "dependentRequired" => {
                    let wrong = || format!("{}: dependentRequired gives each name a list of names", place(at));
                    for (k, v) in v.as_object().ok_or_else(wrong)? {
                        r.with.push((k.clone(), names(v).ok_or_else(wrong)?));
                    }
                }
                "additionalProperties" => r.additional = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "unevaluatedProperties" => {
                    self.track = true;
                    r.unevaluated = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?);
                }
                "propertyNames" => r.names = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "items" => r.items = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "contains" => r.contains = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "not" => r.not = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "if" => r.cond = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "then" => r.then = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "else" => r.otherwise = Some(self.compile(doc, v, &at_k, Some((doc, at_k.clone())))?),
                "prefixItems" | "allOf" | "anyOf" | "oneOf" => {
                    let mut ids = Vec::new();
                    for (n, s) in list(v, k)?.iter().enumerate() {
                        ids.push(self.child(doc, s, &at_k, &n.to_string())?);
                    }
                    match k {
                        "prefixItems" => r.prefix = ids,
                        "allOf" => r.all = ids,
                        "anyOf" => r.any = ids,
                        _ => r.one = ids,
                    }
                }
                "minProperties" => r.min_props = Some(count(v, k)?),
                "maxProperties" => r.max_props = Some(count(v, k)?),
                "minItems" => r.min_items = Some(count(v, k)?),
                "maxItems" => r.max_items = Some(count(v, k)?),
                "minLength" => r.min_len = Some(count(v, k)?),
                "maxLength" => r.max_len = Some(count(v, k)?),
                MAX_BYTES => r.max_bytes = Some(count(v, k)?),
                "uniqueItems" => r.unique = v.as_bool().ok_or_else(|| format!("{}: uniqueItems is true or false", place(at)))?,
                "enum" => r.choices = Some(v.as_array().ok_or_else(|| format!("{}: enum is a list", place(at)))?.clone()),
                "const" => r.constant = Some(v.clone()),
                "minimum" => r.min = Some(number(v, k)?),
                "maximum" => r.max = Some(number(v, k)?),
                "exclusiveMinimum" => r.above = Some(number(v, k)?),
                "exclusiveMaximum" => r.below = Some(number(v, k)?),
                "multipleOf" => {
                    let n = number(v, k)?;
                    if n.as_f64().is_none_or(|f| f <= 0.0) {
                        return Err(format!("{}: multipleOf is more than 0", place(at)));
                    }
                    r.multiple = Some(n);
                }
                "pattern" => {
                    let p = v.as_str().ok_or_else(|| format!("{}: pattern is a text", place(at)))?;
                    let re = Regex::new(p).map_err(|e| format!("{}: the pattern {p:?} isn't one this reads: {e}", place(at)))?;
                    r.pattern = Some((re, p.to_owned()));
                }
                "format" => {
                    let name = v.as_str().ok_or_else(|| format!("{}: format is a text", place(at)))?;
                    r.format = Format::named(name).map(|f| (f, name.to_owned()));
                }
                k if NOTES.contains(&k) || k.starts_with("x-") => {}
                other => return Err(format!("{}: the keyword {other:?} isn't supported by the checker of WittyMediaServer", place(at))),
            }
        }
        if let Some(defs) = o.get("$defs") {
            let defs = defs.as_object().ok_or_else(|| format!("{}: $defs is an object of schemas", place(at)))?;
            let at_defs = format!("{at}/$defs");
            for (name, s) in defs {
                self.child(doc, s, &at_defs, name)?;
            }
        }
        Ok(r)
    }

    /// The schema a `$ref` names: `#/pointer` of this document, or of one it was given.
    fn reference(&mut self, doc: usize, target: &str, at: &str) -> Result<usize, String> {
        let (base, fragment) = target.split_once('#').unwrap_or((target, ""));
        let d = if base.is_empty() || self.docs[doc].id == Some(base) {
            doc
        } else {
            self.docs
                .iter()
                .position(|d| d.id == Some(base))
                .ok_or_else(|| format!("{}: $ref {target:?} is a document this doesn't have", place(at)))?
        };
        if !fragment.is_empty() && !fragment.starts_with('/') {
            return Err(format!(
                "{}: $ref {target:?} names an anchor, which isn't supported; a pointer such as #/$defs/name is",
                place(at)
            ));
        }
        let mut here = self.docs[d].root;
        let mut pointer = String::new();
        for raw in fragment.split('/').skip(1) {
            let token = unescape(raw);
            here = match here {
                Value::Object(o) => o.get(&token),
                Value::Array(a) => token.parse::<usize>().ok().and_then(|n| a.get(n)),
                _ => None,
            }
            .ok_or_else(|| format!("{}: $ref {target:?} points at nothing", place(at)))?;
            push_key(&mut pointer, &token);
        }
        if let Some(&i) = self.memo.get(&(d, pointer.clone())) {
            return Ok(i);
        }
        self.compile(d, here, &pointer.clone(), Some((d, pointer)))
    }
}

fn place(at: &str) -> String {
    if at.is_empty() { "the schema".to_owned() } else { format!("the schema at {at}") }
}

/// A fragment's token: percent-decoded, then `~1` and `~0` undone.
fn unescape(raw: &str) -> String {
    let b = raw.as_bytes();
    let mut bytes = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (b[i], b.get(i + 1).and_then(|c| hex(*c)), b.get(i + 2).and_then(|c| hex(*c))) {
            (b'%', Some(h), Some(l)) => {
                bytes.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&bytes).replace("~1", "/").replace("~0", "~")
}

impl Format {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "uri" => Self::Uri,
            "uri-reference" => Self::UriReference,
            "date-time" => Self::DateTime,
            "date" => Self::Date,
            "email" => Self::Email,
            "hostname" => Self::Hostname,
            "ipv4" => Self::Ipv4,
            "ipv6" => Self::Ipv6,
            "uuid" => Self::Uuid,
            "regex" => Self::Regex,
            _ => return None,
        })
    }

    fn holds(self, s: &str) -> bool {
        match self {
            Self::Uri => uri(s, true),
            Self::UriReference => uri(s, false),
            Self::DateTime => date_time(s),
            Self::Date => date(s),
            Self::Email => email(s),
            Self::Hostname => hostname(s),
            Self::Ipv4 => s.parse::<std::net::Ipv4Addr>().is_ok(),
            Self::Ipv6 => s.parse::<std::net::Ipv6Addr>().is_ok(),
            Self::Uuid => uuid(s),
            Self::Regex => Regex::new(s).is_ok(),
        }
    }
}

/// RFC 3986: with `absolute`, a URI (it has a scheme); without, a URI or a relative reference.
fn uri(s: &str, absolute: bool) -> bool {
    let sub_delims_and_more = |c: char| c.is_ascii_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=".contains(c);
    for (i, c) in s.char_indices() {
        if c == '%' {
            let hex = s.as_bytes().get(i + 1..i + 3).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
            if !hex {
                return false;
            }
        } else if !sub_delims_and_more(c) {
            return false;
        }
    }
    if s.matches('#').count() > 1 {
        return false;
    }
    let scheme_end = s.find(|c| [':', '/', '?', '#'].contains(&c)).filter(|&i| s.as_bytes()[i] == b':');
    let scheme = scheme_end.map(|i| &s[..i]).filter(|n| {
        n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    match scheme {
        Some(n) => authority_fine(&s[n.len() + 1..]),
        None if absolute => false,
        // A first segment of a relative path may not hold a colon.
        None => scheme_end.is_none() && authority_fine(s),
    }
}

/// The part after `//` up to the path: `user@host:port`, with a port of digits.
fn authority_fine(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix("//") else { return true };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let host = auth.rsplit_once('@').map_or(auth, |(_, h)| h);
    let (name, port) = match host.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((ip, after)) if ip.parse::<std::net::Ipv6Addr>().is_ok() => ("", after.strip_prefix(':')),
            _ => return false,
        },
        None => host.rsplit_once(':').map_or((host, None), |(h, p)| (h, Some(p))),
    };
    !name.contains(['[', ']', '@']) && port.is_none_or(|p| p.bytes().all(|b| b.is_ascii_digit()))
}

fn digits(s: &str, n: usize) -> Option<u32> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok()).flatten()
}

fn date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let [y, m, d] = parts[..] else { return false };
    let (Some(y), Some(m), Some(d)) = (digits(y, 4), digits(m, 2), digits(d, 2)) else { return false };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days).contains(&d)
}

fn date_time(s: &str) -> bool {
    let Some((d, t)) = s.split_once(['T', 't']) else { return false };
    if !date(d) {
        return false;
    }
    let (clock, offset) = match t.find(['Z', 'z', '+', '-']) {
        Some(i) => t.split_at(i),
        None => return false,
    };
    let (hms, fraction) = clock.split_once('.').map_or((clock, None), |(a, b)| (a, Some(b)));
    if fraction.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    let p: Vec<&str> = hms.split(':').collect();
    let [h, m, sec] = p[..] else { return false };
    let (Some(h), Some(m), Some(sec)) = (digits(h, 2), digits(m, 2), digits(sec, 2)) else { return false };
    if h > 23 || m > 59 || sec > 60 {
        return false;
    }
    if matches!(offset, "Z" | "z") {
        return true;
    }
    let Some((oh, om)) = offset[1..].split_once(':') else { return false };
    matches!((digits(oh, 2), digits(om, 2)), (Some(oh), Some(om)) if oh <= 23 && om <= 59)
}

fn hostname(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !l.starts_with('-')
                && !l.ends_with('-')
        })
}

fn email(s: &str) -> bool {
    let Some((local, domain)) = s.rsplit_once('@') else { return false };
    let plain = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c);
    let local_fine = (1..=64).contains(&local.len())
        && local.chars().all(plain)
        && !local.starts_with('.')
        && !local.ends_with('.')
        && !local.contains("..");
    let domain_fine = match domain.strip_prefix('[').and_then(|d| d.strip_suffix(']')) {
        Some(ip) => {
            ip.parse::<std::net::Ipv4Addr>().is_ok() || ip.strip_prefix("IPv6:").is_some_and(|v| v.parse::<std::net::Ipv6Addr>().is_ok())
        }
        None => hostname(domain),
    };
    local_fine && domain_fine
}

fn uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5 && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}
