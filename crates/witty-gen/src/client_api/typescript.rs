// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The contract as one TypeScript file: no runtime dependencies, and only syntax a runtime can
//! erase. The transport is the hand-written `./http`.

use std::fmt::Write as _;

use super::emit::{HEADER, query_name};
use super::model::{Api, Field, Operation, Schema, Type};
use witty_doc::Limits;

/// Words a function or an argument can't be called, and names this file uses itself.
const KEPT: &str = "arguments await break case catch class const continue debugger default delete do else enum eval \
                    export extends false finally for function if implements import in instanceof interface let new \
                    null package private protected public return static super switch this throw true try typeof \
                    undefined var void while with yield search segment http";

/// Makes a query into `?a=1&b=2`, or nothing. Only in the file when something asks.
const SEARCH: &str = "const search = (query: object | undefined): string => {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value !== undefined) params.append(key, String(value))
  }
  const text = params.toString()
  return text === '' ? '' : `?${text}`
}

";

/// Type names the file uses itself, so a schema can't take one: it would change what every use of it means.
const OWN_TYPES: &[&str] = &["Http", "Options", "Promise", "Record", "Response"];

/// Makes a path parameter one piece of the path. `.` and `..` would leave their place in it, and nothing names nothing.
const SEGMENT: &str = "const segment = (value: string): string => {
  if (value === '' || value === '.' || value === '..') throw new Error(`Not an id: '${value}'`)
  return encodeURIComponent(value)
}

";

/// Every type the file declares, once, and none of its own.
fn check_names(api: &Api) -> Result<(), String> {
    let mut seen: Vec<String> = Vec::new();
    let schemas = api.schemas.iter().map(|s| match s {
        Schema::Object(o) => o.name.clone(),
        Schema::Enum(e) => e.name.clone(),
    });
    let queries = api.operations.iter().filter(|op| !op.query.is_empty()).map(query_name);
    for name in schemas.chain(queries) {
        if OWN_TYPES.contains(&name.as_str()) {
            return Err(format!("{name}: the TypeScript client uses this name itself, so a schema can't have it"));
        }
        if seen.contains(&name) {
            return Err(format!("{name}: two types would have this name in TypeScript (a schema, or an operation's query)"));
        }
        seen.push(name);
    }
    Ok(())
}

/// The file for a checked contract.
pub(super) fn emit(api: &Api) -> Result<String, String> {
    check_names(api)?;
    let mut out = String::from(HEADER);
    out.push_str("import type { Http, Options } from './http'\n\n");
    let _ = writeln!(out, "export const CONTRACT_VERSION = {}\n", quoted(&api.version));

    for schema in &api.schemas {
        match schema {
            Schema::Object(o) => interface(&mut out, &o.name, &o.description, &o.fields),
            Schema::Enum(e) => {
                comment(&mut out, "", &[&e.description]);
                // A newer server may send words this one doesn't know.
                let words: Vec<String> = e.values.iter().map(|v| quoted(v)).collect();
                let _ = writeln!(out, "export type {} = {} | (string & {{}})\n", e.name, words.join(" | "));
            }
        }
    }
    limits(&mut out, api);
    for op in api.operations.iter().filter(|op| !op.query.is_empty()) {
        interface(&mut out, &query_name(op), &format!("What `{}` can be asked.", op.id), &op.query);
    }
    if api.operations.iter().any(|op| !op.query.is_empty()) {
        out.push_str(SEARCH);
    }
    if api.operations.iter().any(|op| !op.path_params.is_empty()) {
        out.push_str(SEGMENT);
    }
    let mut taken: Vec<String> = Vec::new();
    for op in &api.operations {
        operation(&mut out, op, &mut taken)?;
    }
    Ok(out.trim_end().to_owned() + "\n")
}

fn interface(out: &mut String, name: &str, description: &str, fields: &[Field]) {
    comment(out, "", &[description]);
    if fields.is_empty() {
        let _ = writeln!(out, "export interface {name} {{}}\n");
        return;
    }
    let _ = writeln!(out, "export interface {name} {{");
    for f in fields {
        comment(out, "  ", &[&f.description]);
        let mark = if f.required { "" } else { "?" };
        let _ = writeln!(out, "  {}{mark}: {}", key(&f.name), ts_type(&f.kind));
    }
    out.push_str("}\n\n");
}

/// The limits a form needs, for each schema that has some on its own properties.
fn limits(out: &mut String, api: &Api) {
    let mut body = String::new();
    for schema in &api.schemas {
        let Schema::Object(o) = schema else { continue };
        let mut lines = String::new();
        for f in &o.fields {
            let set = limit_words(&f.kind, &f.limits);
            if !set.is_empty() {
                let _ = writeln!(lines, "    {}: {{ {} }},", key(&f.name), set.join(", "));
            }
        }
        if !lines.is_empty() {
            let _ = writeln!(body, "  {}: {{\n{lines}  }},", key(&o.name));
        }
    }
    if body.is_empty() {
        out.push_str("export const LIMITS = {} as const\n\n");
    } else {
        let _ = write!(out, "export const LIMITS = {{\n{body}}} as const\n\n");
    }
}

/// The limits that are set, in the words OpenAPI uses for that kind of value.
fn limit_words(kind: &Type, l: &Limits) -> Vec<String> {
    let mut set = Vec::new();
    match kind {
        Type::String | Type::Secret => {
            set.extend(l.min_len.map(|n| format!("minLength: {n}")));
            set.extend(l.max_len.map(|n| format!("maxLength: {n}")));
        }
        Type::Array(..) => {
            set.extend(l.min_len.map(|n| format!("minItems: {n}")));
            set.extend(l.max_len.map(|n| format!("maxItems: {n}")));
        }
        Type::I32 | Type::I64 => {
            set.extend(l.min.map(|n| format!("minimum: {n}")));
            set.extend(l.max.map(|n| format!("maximum: {n}")));
        }
        _ => {}
    }
    set
}

/// One standalone function, so a bundler can drop the ones an app doesn't use. A raw GET also gets
/// a function that only makes its address.
fn operation(out: &mut String, op: &Operation, taken: &mut Vec<String>) -> Result<(), String> {
    let name = function_name(&op.id);

    // The fixed names come first, so a path parameter that wants one of them is the one renamed.
    let mut used: Vec<String> = vec!["http".into(), "options".into()];
    if op.body.is_some() || !op.upload.is_empty() {
        used.push("body".into());
    }
    if !op.upload.is_empty() {
        used.push("contentType".into());
    }
    if !op.query.is_empty() {
        used.push("query".into());
    }
    let mut params: Vec<(&str, String)> = Vec::new();
    for wire in &op.path_params {
        let mut arg = camel(wire);
        while KEPT.split_whitespace().any(|w| w == arg) || used.contains(&arg) {
            arg.push('_');
        }
        used.push(arg.clone());
        params.push((wire, arg));
    }

    let mut address_args: Vec<String> = params.iter().map(|(_, arg)| format!("{arg}: string")).collect();
    let mut address_names: Vec<&str> = params.iter().map(|(_, arg)| arg.as_str()).collect();
    let mut inputs = address_args.clone();
    if let Some(body) = &op.body {
        inputs.push(format!("body: {body}"));
    }
    if !op.upload.is_empty() {
        let types: Vec<String> = op.upload.iter().map(|t| quoted(t)).collect();
        inputs.push("body: Blob | ArrayBuffer | Uint8Array".to_owned());
        inputs.push(format!("contentType: {}", types.join(" | ")));
    }
    if !op.query.is_empty() {
        let mark = if op.query.iter().all(|f| !f.required) { "?" } else { "" };
        let query = format!("query{mark}: {}", query_name(op));
        address_args.push(query.clone());
        address_names.push("query");
        inputs.push(query);
    }
    inputs.insert(0, "http: Http".to_owned());
    inputs.push("options?: Options".to_owned());
    let address = address(&op.path, &params, !op.query.is_empty());

    let mut notes = vec![op.summary.as_str()];
    if op.planned {
        notes.push("Not built yet.");
    }
    let mut path = address.clone();
    if op.raw && op.method == "GET" && op.body.is_none() && op.upload.is_empty() {
        let path_name = format!("{}Path", name.trim_end_matches('_'));
        claim(taken, &path_name)?;
        let mut about =
            vec![op.summary.as_str(), "This only makes the address, without the base, for the app to open with its own reader."];
        if op.planned {
            about.push("Not built yet.");
        }
        comment(out, "", &about);
        let _ = writeln!(out, "export const {path_name} = ({}): string => {address}\n", address_args.join(", "));
        path = format!("{path_name}({})", address_names.join(", "));
    }

    claim(taken, &name)?;
    let (method, result) = match (op.raw, &op.answer) {
        (true, _) => ("raw", "Response"),
        (false, Some(answer)) => ("json", answer.as_str()),
        (false, None) => ("none", "void"),
    };
    let body = if op.body.is_some() { "body" } else { "undefined" };
    comment(out, "", &notes);
    if !op.upload.is_empty() {
        let end = match (op.raw, &op.answer) {
            (true, _) => String::new(),
            (false, Some(answer)) => format!(".then(async (r) => (await r.json()) as {answer})"),
            (false, None) => ".then(() => undefined)".to_owned(),
        };
        let _ = writeln!(
            out,
            "export const {name} = ({}): Promise<{result}> => http.upload({}, {path}, body, contentType, options){end}\n",
            inputs.join(", "),
            quoted(&op.method)
        );
        return Ok(());
    }
    let _ = writeln!(
        out,
        "export const {name} = ({}): Promise<{result}> => http.{method}({}, {path}, {body}, options)\n",
        inputs.join(", "),
        quoted(&op.method)
    );
    Ok(())
}

/// A name that no other function in the file has.
fn claim(taken: &mut Vec<String>, name: &str) -> Result<(), String> {
    if taken.iter().any(|t| t == name) {
        return Err(format!("{name}: two operations make a function with this name"));
    }
    taken.push(name.to_owned());
    Ok(())
}

/// The path as an expression: a plain string, or a template that encodes each parameter and adds the query.
fn address(path: &str, params: &[(&str, String)], query: bool) -> String {
    if params.is_empty() && !query {
        return quoted(path);
    }
    let mut out = String::from("`");
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        let (before, after) = rest.split_at(open);
        out.push_str(&template_text(before));
        let close = after.find('}').unwrap_or(after.len() - 1);
        let wire = &after[1..close];
        let arg = params.iter().find(|(w, _)| *w == wire).map_or(wire, |(_, arg)| arg.as_str());
        let _ = write!(out, "${{segment({arg})}}");
        rest = &after[close + 1..];
    }
    out.push_str(&template_text(rest));
    if query {
        out.push_str("${search(query)}");
    }
    out.push('`');
    out
}

fn template_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('`', "\\`").replace("${", "\\${")
}

fn ts_type(kind: &Type) -> String {
    match kind {
        Type::String | Type::Secret => "string".into(),
        Type::Bool => "boolean".into(),
        Type::I32 | Type::I64 | Type::F64 => "number".into(),
        Type::Json => "Record<string, unknown>".into(),
        Type::Array(inner, _) => {
            let inner = ts_type(inner);
            if inner.contains(" | ") || inner.contains("=>") { format!("({inner})[]") } else { format!("{inner}[]") }
        }
        Type::Ref(name) => name.clone(),
    }
}

/// A `/** */` comment of these paragraphs, or nothing when they are all empty. `*/` can't end it early.
fn comment(out: &mut String, indent: &str, paragraphs: &[&str]) {
    let paragraphs: Vec<String> = paragraphs.iter().map(|p| p.trim().replace("*/", "*\\/")).filter(|p| !p.is_empty()).collect();
    match paragraphs.as_slice() {
        [] => {}
        [one] if !one.contains('\n') => {
            let _ = writeln!(out, "{indent}/** {one} */");
        }
        _ => {
            let _ = writeln!(out, "{indent}/**");
            for (n, paragraph) in paragraphs.iter().enumerate() {
                if n > 0 {
                    let _ = writeln!(out, "{indent} *");
                }
                for line in paragraph.lines() {
                    let _ = writeln!(out, "{indent} * {}", line.trim());
                }
            }
            let _ = writeln!(out, "{indent} */");
        }
    }
}

/// A property name, quoted when it isn't an identifier.
fn key(name: &str) -> String {
    let mut chars = name.chars();
    let start = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$');
    if start && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') { name.to_owned() } else { quoted(name) }
}

/// A single-quoted string.
fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// A name in camel case, which is an identifier.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '$' {
            if up {
                out.extend(c.to_uppercase());
            } else if out.is_empty() {
                out.extend(c.to_lowercase());
            } else {
                out.push(c);
            }
            up = false;
        } else {
            up = !out.is_empty();
        }
    }
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert(0, '_');
    }
    out
}

/// The function for an operation: its id, and a word TypeScript keeps for itself gets a `_` after it.
fn function_name(id: &str) -> String {
    let mut name = camel(id);
    if KEPT.split_whitespace().any(|w| w == name) {
        name.push('_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_typescript() {
        assert_eq!(camel("createFirstAccount"), "createFirstAccount");
        assert_eq!(camel("account_id"), "accountId");
        assert_eq!(camel("Get-Thing"), "getThing");
        assert_eq!(camel("9lives"), "_9lives");
        assert_eq!(function_name("delete"), "delete_");
        assert_eq!(key("a-b"), "'a-b'");
        assert_eq!(quoted("it's"), "'it\\'s'");
    }
}
