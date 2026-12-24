//! The messages of the view bridge (WittyModule's `schemas/7/view-bridge.json`), read and checked.
//!
//! "Every message is checked against this schema on both sides, and anything that doesn't match is dropped." A request
//! that has an id but doesn't fit is answered with an error instead of being dropped, so the view that asked isn't
//! left waiting; one with no usable id is dropped.

use serde_json::{Map, Value, json};

/// The bridge's version, as the handshake says it: `{"witty": 7}`.
pub const BRIDGE: u64 = 7;
/// What `hello` answers as `api`.
pub const API: &str = "7.0";

/// What `close` may hand back, written out as JSON.
pub const MAX_RESULT: usize = 64 * 1024;
/// What `navigate`, `cast` and the params a view is opened with may hold, written out.
pub const MAX_PARAMS: usize = 4 * 1024;
/// What a view is opened with: at most this much, written out.
pub const MAX_OPEN_PARAMS: usize = 16 * 1024;
/// What one view keeps with `storage`, in all.
pub const MAX_STORAGE: usize = 64 * 1024;
/// The person's settings, and the reader's: at most this much, written out.
pub const MAX_SETTINGS: usize = 64 * 1024;
pub const MAX_READER_SETTINGS: usize = 16 * 1024;
/// A file a view makes: at most 64 MB.
pub const MAX_SAVE: usize = 64 * 1024 * 1024;
/// A request in all, before it is read: the largest thing in it is a file or a body, which goes as bytes beside it.
pub const MAX_MESSAGE: usize = 128 * 1024 * 1024;

/// The calls of the bridge.
pub const METHODS: &[&str] = &[
    "hello",
    "call",
    "navigate",
    "play",
    "cast",
    "notify",
    "theme",
    "resize",
    "image",
    "images",
    "pickImage",
    "close",
    "save",
    "socket",
    "media",
    "storage.get",
    "storage.set",
    "storage.remove",
    "storage.keys",
    "settings.get",
    "settings.save",
    "reader.info",
    "reader.page",
    "reader.file",
    "reader.chapter",
    "reader.search",
    "reader.words",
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

/// JSON-RPC's own codes, and the one a host's problem goes in.
pub mod code {
    pub const INVALID: i64 = -32600;
    pub const NO_METHOD: i64 = -32601;
    pub const BAD_PARAMS: i64 = -32602;
    pub const PROBLEM: i64 = -32000;
}

/// What went wrong, in the contract's words: a problem document with a code of the WM series.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub status: u16,
    pub code: String,
    pub title: String,
    pub detail: Option<String>,
    pub fix: Option<String>,
}

impl Problem {
    pub fn new(status: u16, code: &str, title: &str) -> Self {
        Self { status, code: code.into(), title: title.into(), detail: None, fix: None }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = Some(fix.into());
        self
    }

    /// WM3002: the request doesn't match the contract.
    pub fn mismatch(detail: impl Into<String>) -> Self {
        Self::new(400, "WM3002", "The request doesn't match the contract.")
            .detail(detail)
            .fix("Compare the call with the bridge's schema.")
    }

    /// WM4015: not a reader view.
    pub fn not_a_reader() -> Self {
        Self::new(403, "WM4015", "Not a reader view.").fix("Open the book with the app's own Open.")
    }

    /// WM4021: the view's storage is full.
    pub fn storage_full() -> Self {
        Self::new(413, "WM4021", "The view's storage is full.").fix("Remove what the view no longer needs.")
    }

    /// The server could not be reached, or said nothing the bridge can use.
    pub fn unreachable(detail: impl Into<String>) -> Self {
        Self::new(502, "WM5001", "The server couldn't be asked.").detail(detail)
    }

    /// The problem as the bridge's failure carries it.
    pub fn to_json(&self) -> Value {
        let mut at = Map::new();
        at.insert("status".into(), self.status.into());
        at.insert("code".into(), self.code.clone().into());
        at.insert("title".into(), self.title.clone().into());
        if let Some(detail) = &self.detail {
            at.insert("detail".into(), detail.clone().into());
        }
        if let Some(fix) = &self.fix {
            at.insert("fix".into(), fix.clone().into());
        }
        Value::Object(at)
    }

    /// Reads one a server sent, as far as it is one.
    pub fn from_json(value: &Value) -> Option<Self> {
        let at = value.as_object()?;
        Some(Self {
            status: u16::try_from(at.get("status")?.as_u64()?).ok()?,
            code: at.get("code")?.as_str()?.to_owned(),
            title: at.get("title").and_then(Value::as_str).unwrap_or_default().to_owned(),
            detail: at.get("detail").and_then(Value::as_str).map(str::to_owned),
            fix: at.get("fix").and_then(Value::as_str).map(str::to_owned),
        })
    }
}

/// A request from the view, that fits the schema.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    pub method: &'static str,
    pub params: Map<String, Value>,
}

/// What a message from the view is.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    Request(Request),
    /// The view's answer to something the host asked (`back`, `control`): true or false.
    Answer {
        id: u64,
        handled: bool,
    },
    /// A request that has an id but doesn't fit: say so.
    Refused {
        id: u64,
        code: i64,
        problem: Problem,
    },
    /// Not for anyone: dropped.
    Nothing,
}

/// Reads one message from the view.
pub fn hear(text: &str) -> Heard {
    if text.len() > MAX_MESSAGE {
        return Heard::Nothing;
    }
    let Ok(Value::Object(mut message)) = serde_json::from_str::<Value>(text) else { return Heard::Nothing };
    if message.get("jsonrpc") != Some(&json!("2.0")) {
        return Heard::Nothing;
    }
    let Some(id) = message.get("id").and_then(Value::as_u64).filter(|id| *id >= 1) else { return Heard::Nothing };
    if !message.contains_key("method") {
        // An answer to a host request: `result` is true or false.
        return match message.get("result") {
            Some(Value::Bool(handled)) if message.len() == 3 => Heard::Answer { id, handled: *handled },
            _ => Heard::Nothing,
        };
    }
    let refuse = |code: i64, detail: &str| Heard::Refused { id, code, problem: Problem::mismatch(detail) };
    if message.keys().any(|key| !matches!(key.as_str(), "jsonrpc" | "id" | "method" | "params")) {
        return refuse(code::INVALID, "A request has jsonrpc, id, method and params only.");
    }
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return refuse(code::INVALID, "method is a string.");
    };
    let Some(method) = METHODS.iter().copied().find(|known| *known == method) else {
        return refuse(code::NO_METHOD, "The bridge has no such method.");
    };
    let params = match message.remove("params") {
        None => Map::new(),
        Some(Value::Object(params)) => params,
        Some(_) => return refuse(code::BAD_PARAMS, "params is an object."),
    };
    match check(method, &params) {
        Ok(()) => Heard::Request(Request { id, method, params }),
        Err(why) => refuse(code::BAD_PARAMS, &why),
    }
}

type Check = Result<(), String>;

fn no_params(params: &Map<String, Value>) -> Check {
    if params.is_empty() { Ok(()) } else { Err("This call takes no params.".into()) }
}

/// Whether every key is one of `allowed`.
fn only(params: &Map<String, Value>, allowed: &[&str]) -> Check {
    match params.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(format!("{key} isn't a param of this call.")),
        None => Ok(()),
    }
}

fn text<'a>(params: &'a Map<String, Value>, key: &str, min: usize, max: usize) -> Result<&'a str, String> {
    let value = params.get(key).and_then(Value::as_str).ok_or_else(|| format!("{key} is text."))?;
    let chars = value.chars().count();
    if chars < min || chars > max { Err(format!("{key} is {min} to {max} characters.")) } else { Ok(value) }
}

fn optional_text(params: &Map<String, Value>, key: &str, max: usize) -> Check {
    match params.get(key) {
        None => Ok(()),
        Some(_) => text(params, key, 0, max).map(drop),
    }
}

fn number(value: &Value, what: &str, min: f64, max: f64) -> Check {
    match value.as_f64() {
        Some(n) if (min..=max).contains(&n) => Ok(()),
        _ => Err(format!("{what} is a number from {min} to {max}.")),
    }
}

fn integer(value: &Value, what: &str, min: i64, max: i64) -> Check {
    match value.as_i64() {
        Some(n) if (min..=max).contains(&n) => Ok(()),
        _ => Err(format!("{what} is a whole number from {min} to {max}.")),
    }
}

/// How long a value is written out.
pub fn written(value: &Value) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |s| s.len())
}

fn name(value: &str, first: impl Fn(char) -> bool, rest: impl Fn(char) -> bool, max: usize) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(first) && value.chars().count() <= max && chars.all(rest)
}

/// An operation name, as the routes document writes it.
fn operation(value: &str) -> bool {
    name(value, |c| c.is_ascii_alphabetic(), |c| c.is_ascii_alphanumeric() || c == '_' || c == '.', 64)
}

/// A view's name, as the manifest writes it.
fn view_name(value: &str) -> bool {
    name(value, |c| c.is_ascii_alphabetic(), |c| c.is_ascii_alphanumeric() || c == '_' || c == '-', 64)
}

fn path_and_query(params: &Map<String, Value>) -> Check {
    if let Some(path) = params.get("path") {
        let ok = path.as_object().is_some_and(|at| at.values().all(|v| v.is_string() || v.is_i64() || v.is_u64()));
        if !ok {
            return Err("path is an object of text and whole numbers.".into());
        }
    }
    if let Some(query) = params.get("query") {
        let ok =
            query.as_object().is_some_and(|at| at.values().all(|v| v.is_string() || v.is_number() || v.is_boolean()));
        if !ok {
            return Err("query is an object of text, numbers and true or false.".into());
        }
    }
    Ok(())
}

/// What a view or page is opened with: text, numbers and true or false, at most 4 KB.
pub fn view_params(value: &Value) -> Check {
    let Some(at) = value.as_object() else { return Err("params is an object.".into()) };
    if !at.values().all(|v| v.is_string() || v.is_number() || v.is_boolean()) {
        return Err("params has text, numbers and true or false only.".into());
    }
    if written(value) > MAX_PARAMS { Err("params is more than 4 KB.".into()) } else { Ok(()) }
}

fn check(method: &str, params: &Map<String, Value>) -> Check {
    match method {
        "hello"
        | "theme"
        | "storage.keys"
        | "settings.get"
        | "reader.info"
        | "reader.file"
        | "reader.annotations.list"
        | "reader.settings.get" => no_params(params),
        "call" => {
            only(params, &["operation", "path", "query", "body"])?;
            if !operation(text(params, "operation", 1, 64)?) {
                return Err("operation is a name of the module's routes document.".into());
            }
            // The body is JSON as it is, or `{"$bytes": ...}` for what the relay took from an ArrayBuffer or a Blob.
            path_and_query(params)
        }
        "navigate" => {
            only(params, &["view", "page", "params"])?;
            match (params.get("view"), params.get("page")) {
                (Some(_), None) => {
                    if !view_name(text(params, "view", 1, 64)?) {
                        return Err("view is a name of this module's views.".into());
                    }
                }
                (None, Some(_)) => drop(text(params, "page", 1, 200)?),
                _ => return Err("navigate takes exactly one of view and page.".into()),
            }
            params.get("params").map_or(Ok(()), view_params)
        }
        "play" => {
            only(params, &["item", "stream", "at", "mini"])?;
            match (params.get("item"), params.get("stream")) {
                (Some(_), None) => drop(text(params, "item", 1, 200)?),
                (None, Some(_)) => {
                    let stream = text(params, "stream", 1, 2048)?;
                    if !(stream.starts_with("http://") || stream.starts_with("https://")) {
                        return Err("stream is an http or https address.".into());
                    }
                }
                _ => return Err("play takes exactly one of item and stream.".into()),
            }
            if let Some(at) = params.get("at") {
                number(at, "at", 0.0, f64::MAX)?;
            }
            match params.get("mini") {
                None | Some(Value::Bool(_)) => Ok(()),
                Some(_) => Err("mini is true or false.".into()),
            }
        }
        "cast" => {
            only(params, &["item", "view", "params"])?;
            if params.contains_key("item") && params.contains_key("view") {
                return Err("cast takes an item or a view, not both.".into());
            }
            if params.contains_key("item") {
                text(params, "item", 1, 200)?;
            }
            if params.contains_key("view") && !view_name(text(params, "view", 1, 64)?) {
                return Err("view is a name of this module's views.".into());
            }
            params.get("params").map_or(Ok(()), view_params)
        }
        "notify" => {
            only(params, &["text", "tone"])?;
            text(params, "text", 0, 200)?;
            match params.get("tone").map(Value::as_str) {
                None | Some(Some("info" | "success" | "warning" | "error")) => Ok(()),
                _ => Err("tone is info, success, warning or error.".into()),
            }
        }
        "resize" => {
            only(params, &["height"])?;
            integer(params.get("height").ok_or("height is needed.")?, "height", 0, 20_000)
        }
        "image" => {
            only(params, &["item", "kind", "width"])?;
            text(params, "item", 1, 200)?;
            match params.get("kind").map(Value::as_str) {
                None | Some(Some("poster" | "backdrop" | "logo" | "thumbnail" | "motion")) => {}
                _ => return Err("kind is poster, backdrop, logo, thumbnail or motion.".into()),
            }
            params.get("width").map_or(Ok(()), |width| integer(width, "width", 1, 4096))
        }
        "images" => {
            only(params, &["items", "kind", "width"])?;
            let Some(Value::Array(items)) = params.get("items") else { return Err("items is a list of items.".into()) };
            if items.is_empty() || items.len() > 200 {
                return Err("items holds 1 to 200 items.".into());
            }
            let mut seen = std::collections::HashSet::new();
            for item in items {
                match item.as_str() {
                    Some(item) if (1..=200).contains(&item.chars().count()) && seen.insert(item) => {}
                    _ => return Err("items are different texts of 1 to 200 characters.".into()),
                }
            }
            match params.get("kind").map(Value::as_str) {
                None | Some(Some("poster" | "backdrop" | "logo" | "thumbnail")) => {}
                _ => return Err("kind is poster, backdrop, logo or thumbnail.".into()),
            }
            params.get("width").map_or(Ok(()), |width| integer(width, "width", 1, 4096))
        }
        "pickImage" => {
            only(params, &["kind", "query"])?;
            if params.get("kind").and_then(Value::as_str) != Some("logo") {
                return Err("kind is logo.".into());
            }
            optional_text(params, "query", 100)
        }
        "close" => {
            only(params, &["result"])?;
            match params.get("result") {
                Some(result) if written(result) > MAX_RESULT => Err("result is more than 64 KB.".into()),
                _ => Ok(()),
            }
        }
        "save" => {
            only(params, &["name", "type", "data"])?;
            let file = text(params, "name", 1, 120)?;
            if !file_name(file) {
                return Err("name is a file name with no folder.".into());
            }
            let kind = text(params, "type", 1, 100)?;
            if !media_type(kind) {
                return Err("type is a media type such as text/csv; charset=utf-8.".into());
            }
            match params.get("data") {
                Some(Value::String(data)) if data.len() <= MAX_SAVE => Ok(()),
                // Bytes, as the schema's `binary` has them: `{byteLength}`, and `base64` beside it, which is how the
                // page's relay carries what a MessagePort held.
                Some(Value::Object(bytes))
                    if bytes.keys().all(|key| matches!(key.as_str(), "byteLength" | "base64")) =>
                {
                    integer(bytes.get("byteLength").ok_or("data is text or bytes.")?, "byteLength", 0, MAX_SAVE as i64)
                }
                _ => Err("data is text or bytes, at most 64 MB.".into()),
            }
        }
        "media" if params.contains_key("stream") => {
            only(params, &["stream"])?;
            let stream = text(params, "stream", 1, 2048)?;
            if started_stream(stream).is_none() {
                Err("stream is the address a module's stream was given.".into())
            } else {
                Ok(())
            }
        }
        "socket" | "media" => {
            only(params, &["operationId", "path", "query"])?;
            if !operation(text(params, "operationId", 1, 64)?) {
                return Err("operationId is a name of the module's routes document.".into());
            }
            path_and_query(params)
        }
        "storage.get" | "storage.remove" => {
            only(params, &["key"])?;
            text(params, "key", 1, 128).map(drop)
        }
        "storage.set" => {
            only(params, &["key", "value"])?;
            text(params, "key", 1, 128)?;
            match params.get("value") {
                Some(value) if written(value) <= MAX_STORAGE => Ok(()),
                Some(_) => Err("value is more than 64 KB.".into()),
                None => Err("value is needed.".into()),
            }
        }
        "settings.save" => values(params, MAX_SETTINGS),
        "reader.page" | "reader.words" => {
            only(params, &["n"])?;
            integer(params.get("n").ok_or("n is needed.")?, "n", 0, 100_000)
        }
        "reader.chapter" => {
            only(params, &["path"])?;
            text(params, "path", 1, 1000).map(drop)
        }
        "reader.search" => {
            only(params, &["q"])?;
            text(params, "q", 1, 200).map(drop)
        }
        "reader.annotations.add" => {
            only(params, &["annotation"])?;
            let annotation = params.get("annotation").and_then(Value::as_object).ok_or("annotation is an object.")?;
            if !matches!(annotation.get("kind").and_then(Value::as_str), Some("bookmark" | "highlight" | "ink")) {
                return Err("kind is bookmark, highlight or ink.".into());
            }
            annotation_fields(annotation, &["kind"])
        }
        "reader.annotations.update" => {
            only(params, &["id", "patch"])?;
            integer(params.get("id").ok_or("id is needed.")?, "id", 1, i64::MAX)?;
            let patch = params.get("patch").and_then(Value::as_object).ok_or("patch is an object.")?;
            annotation_fields(patch, &[])
        }
        "reader.annotations.remove" => {
            only(params, &["id"])?;
            integer(params.get("id").ok_or("id is needed.")?, "id", 1, i64::MAX)
        }
        "reader.progress" => {
            only(params, &["position", "total"])?;
            number(params.get("position").ok_or("position is needed.")?, "position", 0.0, f64::MAX)?;
            number(params.get("total").ok_or("total is needed.")?, "total", 0.0, f64::MAX)
        }
        "reader.define" => {
            only(params, &["word"])?;
            text(params, "word", 1, 100).map(drop)
        }
        "reader.settings.save" => values(params, MAX_READER_SETTINGS),
        "reader.report" => {
            only(params, &["level", "message", "detail"])?;
            if !matches!(params.get("level").and_then(Value::as_str), Some("error" | "warn" | "info")) {
                return Err("level is error, warn or info.".into());
            }
            text(params, "message", 1, 200)?;
            match params.get("detail") {
                None => Ok(()),
                Some(Value::Object(detail)) => {
                    only(detail, &["stack", "page"])?;
                    optional_text(detail, "stack", 2000)?;
                    optional_text(detail, "page", 64)
                }
                Some(_) => Err("detail is an object.".into()),
            }
        }
        _ => Err("The bridge has no such method.".into()),
    }
}

fn values(params: &Map<String, Value>, most: usize) -> Check {
    only(params, &["values"])?;
    match params.get("values") {
        Some(values @ Value::Object(_)) if written(values) <= most => Ok(()),
        Some(Value::Object(_)) => Err(format!("values is more than {} KB.", most / 1024)),
        _ => Err("values is an object.".into()),
    }
}

fn annotation_fields(at: &Map<String, Value>, extra: &[&str]) -> Check {
    for (key, value) in at {
        match key.as_str() {
            key if extra.contains(&key) => {}
            "chapter" => integer(value, "chapter", 0, 1_000_000)?,
            "pos" => number(value, "pos", f64::MIN, f64::MAX)?,
            key @ ("quote" | "prefix" | "suffix" | "color" | "note") => {
                let most = match key {
                    "quote" => 4000,
                    "prefix" | "suffix" => 500,
                    "color" => 32,
                    _ => 20_000,
                };
                if !value.as_str().is_some_and(|s| s.chars().count() <= most) {
                    return Err(format!("{key} is text of at most {most} characters."));
                }
            }
            "data" => {
                if !value.as_str().is_some_and(|s| s.len() <= 256 * 1024) {
                    return Err("data is text of at most 256 KB.".into());
                }
            }
            other => return Err(format!("{other} isn't a field of an annotation.")),
        }
    }
    Ok(())
}

/// A file name with no folder: none of `/ \ : * ? " < > |` or a control character, and not `.` or `..`.
pub fn file_name(name: &str) -> bool {
    let count = name.chars().count();
    (1..=120).contains(&count)
        && name != "."
        && name != ".."
        && !name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// The id of the stream an address names, when it is one a module's stream is given: `/api/v2/module-transcodes/<id>/index.m3u8`,
/// whole or relative to the server. Whether the module started it, and for whom, is the server's to say. An address
/// of another server is for the caller to refuse.
pub fn started_stream(address: &str) -> Option<&str> {
    let path = match address.split_once("://") {
        Some(("http" | "https", rest)) => &rest[rest.find('/')?..],
        Some(_) => return None,
        None => address,
    };
    let rest = path.strip_prefix("/api/v2/module-transcodes/").or_else(|| path.strip_prefix("/api/v2/playbacks/"))?;
    let id = rest.strip_suffix("/index.m3u8")?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).then_some(id)
}

/// A media type: `type/subtype`, with `; charset=utf-8` after it if at all.
pub fn media_type(kind: &str) -> bool {
    let essence = match kind.split_once("; ") {
        Some((essence, "charset=utf-8")) => essence,
        Some(_) => return false,
        None => kind,
    };
    let Some((a, b)) = essence.split_once('/') else { return false };
    !a.is_empty()
        && !b.is_empty()
        && a.chars().all(|c| c.is_ascii_lowercase())
        && b.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
}

/// A success, to send to the view.
pub fn success(id: u64, result: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

/// A failure, to send to the view.
pub fn failure(id: u64, code: i64, message: &str, problem: Option<&Problem>) -> String {
    let mut error = json!({"code": code, "message": message});
    if let Some(problem) = problem {
        error["data"] = problem.to_json();
    }
    json!({"jsonrpc": "2.0", "id": id, "error": error}).to_string()
}

/// A failure that is a problem of the host's or the module's, in the words the problem has.
pub fn problem_failure(id: u64, problem: &Problem) -> String {
    let message = problem.detail.as_deref().filter(|d| !d.is_empty()).unwrap_or(&problem.title);
    failure(id, code::PROBLEM, message, Some(problem))
}

/// A notification to the view.
pub fn notification(method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

/// A request to the view, which answers true or false.
pub fn host_request(id: u64, method: &str, params: &Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(method: &str, params: Value) -> Heard {
        hear(&json!({"jsonrpc": "2.0", "id": 3, "method": method, "params": params}).to_string())
    }

    fn fits(method: &str, params: Value) -> bool {
        matches!(ask(method, params), Heard::Request(_))
    }

    #[test]
    fn a_request_that_fits_is_read() {
        let Heard::Request(request) = hear(r#"{"jsonrpc":"2.0","id":1,"method":"hello"}"#) else {
            panic!("hello fits")
        };
        assert_eq!((request.id, request.method), (1, "hello"));
        assert!(fits("call", json!({"operation": "list_albums", "query": {"library": 3, "sort": "new", "all": true}})));
    }

    #[test]
    fn what_doesnt_fit_is_answered_when_it_has_an_id_and_dropped_when_it_has_none() {
        assert_eq!(hear("not json"), Heard::Nothing);
        assert_eq!(hear(r#"{"jsonrpc":"1.0","id":1,"method":"hello"}"#), Heard::Nothing);
        assert_eq!(hear(r#"{"jsonrpc":"2.0","method":"hello"}"#), Heard::Nothing);
        assert_eq!(hear(r#"{"jsonrpc":"2.0","id":0,"method":"hello"}"#), Heard::Nothing);
        assert!(matches!(ask("nothing", json!({})), Heard::Refused { code: code::NO_METHOD, .. }));
        assert!(matches!(ask("hello", json!({"x": 1})), Heard::Refused { code: code::BAD_PARAMS, .. }));
        assert!(matches!(
            hear(r#"{"jsonrpc":"2.0","id":4,"method":"hello","extra":1}"#),
            Heard::Refused { id: 4, code: code::INVALID, .. }
        ));
    }

    #[test]
    fn an_answer_to_back_is_true_or_false() {
        assert_eq!(hear(r#"{"jsonrpc":"2.0","id":9,"result":true}"#), Heard::Answer { id: 9, handled: true });
        assert_eq!(hear(r#"{"jsonrpc":"2.0","id":9,"result":false}"#), Heard::Answer { id: 9, handled: false });
        assert_eq!(hear(r#"{"jsonrpc":"2.0","id":9,"result":"yes"}"#), Heard::Nothing);
    }

    #[test]
    fn navigate_takes_exactly_one_of_view_and_page() {
        assert!(fits("navigate", json!({"view": "detail", "params": {"id": 4}})));
        assert!(fits("navigate", json!({"page": "library"})));
        assert!(!fits("navigate", json!({})));
        assert!(!fits("navigate", json!({"view": "a", "page": "b"})));
        assert!(!fits("navigate", json!({"view": "9bad"})));
        assert!(!fits("navigate", json!({"view": "a", "params": {"nested": {"a": 1}}})));
        let big = "x".repeat(MAX_PARAMS);
        assert!(!fits("navigate", json!({"view": "a", "params": {"k": big}})));
    }

    #[test]
    fn play_takes_an_item_or_a_stream() {
        assert!(fits("play", json!({"item": "104", "at": 12.5, "mini": true})));
        assert!(fits("play", json!({"stream": "https://example.test/live.m3u8"})));
        assert!(!fits("play", json!({"item": "1", "stream": "https://example.test/x"})));
        assert!(!fits("play", json!({"stream": "ftp://example.test/x"})));
        assert!(!fits("play", json!({"item": "1", "at": -1})));
    }

    #[test]
    fn cast_notify_resize_and_image() {
        assert!(fits("cast", json!({})));
        assert!(fits("cast", json!({"view": "map", "params": {"zoom": 4}})));
        assert!(!fits("cast", json!({"item": "1", "view": "map"})));
        assert!(fits("notify", json!({"text": "Saved", "tone": "success"})));
        assert!(!fits("notify", json!({"text": "Saved", "tone": "loud"})));
        assert!(!fits("notify", json!({"text": "x".repeat(201)})));
        assert!(fits("resize", json!({"height": 480})));
        assert!(!fits("resize", json!({"height": 20001})));
        assert!(fits("image", json!({"item": "7", "kind": "motion"})));
        assert!(!fits("image", json!({"item": "7", "width": 4097})));
        assert!(!fits("image", json!({"item": "7", "kind": "poster2"})));
        assert!(fits("images", json!({"items": ["1", "2"], "kind": "thumbnail", "width": 200})));
        assert!(!fits("images", json!({"items": []})));
        assert!(!fits("images", json!({"items": ["1", "1"]})));
        assert!(!fits("images", json!({"items": ["1"], "kind": "motion"})));
        let many: Vec<String> = (0..201).map(|n| n.to_string()).collect();
        assert!(!fits("images", json!({"items": many})));
        assert!(fits("pickImage", json!({"kind": "logo", "query": "made up"})));
        assert!(!fits("pickImage", json!({"kind": "poster"})));
    }

    #[test]
    fn close_keeps_its_result_to_64_kb() {
        assert!(fits("close", json!({})));
        assert!(fits("close", json!({"result": {"folders": ["/a/b"]}})));
        assert!(!fits("close", json!({"result": "x".repeat(MAX_RESULT)})));
    }

    #[test]
    fn save_names_a_file_with_no_folder() {
        let ok = json!({"name": "report.csv", "type": "text/csv; charset=utf-8", "data": "a,b"});
        assert!(fits("save", ok));
        assert!(fits("save", json!({"name": "a.png", "type": "image/png", "data": {"byteLength": 12}})));
        for name in ["", ".", "..", "a/b", "a\\b", "a:b", "a*", "a?", "a\"", "a<", "a>", "a|", "a\u{7}"] {
            assert!(!fits("save", json!({"name": name, "type": "text/plain", "data": "x"})), "{name:?}");
        }
        assert!(!fits("save", json!({"name": "a", "type": "Text/Plain", "data": "x"})));
        assert!(!fits("save", json!({"name": "a", "type": "text/plain; charset=latin1", "data": "x"})));
        assert!(!fits("save", json!({"name": "a", "type": "text/plain", "data": {"byteLength": MAX_SAVE + 1}})));
    }

    #[test]
    fn storage_keys_and_values() {
        assert!(fits("storage.get", json!({"key": "last-filter"})));
        assert!(!fits("storage.get", json!({"key": ""})));
        assert!(!fits("storage.get", json!({"key": "k".repeat(129)})));
        assert!(fits("storage.set", json!({"key": "a", "value": null})));
        assert!(!fits("storage.set", json!({"key": "a"})));
        assert!(!fits("storage.set", json!({"key": "a", "value": "x".repeat(MAX_STORAGE)})));
        assert!(fits("storage.keys", json!({})));
    }

    #[test]
    fn the_readers_calls() {
        assert!(fits("reader.info", json!({})));
        assert!(fits("reader.page", json!({"n": 0})));
        assert!(!fits("reader.page", json!({"n": -1})));
        assert!(!fits("reader.page", json!({"n": 100_001})));
        assert!(fits("reader.chapter", json!({"path": "text/one.xhtml"})));
        assert!(fits(
            "media",
            json!({"stream": "https://server.example:8443/api/v2/module-transcodes/a-1/index.m3u8"})
        ));
        for other in
            ["/api/v2/module-transcodes/../users/index.m3u8", "/api/v2/users", "file:///api/v2/playbacks/a/index.m3u8"]
        {
            assert!(!fits("media", json!({"stream": other})), "{other}");
        }
        assert!(!fits("media", json!({"stream": "/api/v2/playbacks/a/index.m3u8", "operationId": "clip"})));
        assert!(fits("reader.search", json!({"q": "lantern"})));
        assert!(!fits("reader.search", json!({"q": ""})));
        assert!(fits(
            "reader.annotations.add",
            json!({"annotation": {"kind": "highlight", "chapter": 2, "quote": "a"}})
        ));
        assert!(!fits("reader.annotations.add", json!({"annotation": {"kind": "star"}})));
        assert!(!fits("reader.annotations.add", json!({"annotation": {"kind": "ink", "id": 4}})));
        assert!(fits("reader.annotations.update", json!({"id": 3, "patch": {"note": "n"}})));
        assert!(!fits("reader.annotations.update", json!({"id": 3, "patch": {"kind": "ink"}})));
        assert!(fits("reader.annotations.remove", json!({"id": 3})));
        assert!(fits("reader.progress", json!({"position": 2.35, "total": 9})));
        assert!(fits("reader.define", json!({"word": "lantern"})));
        assert!(fits("reader.settings.save", json!({"values": {"font": 18}})));
        assert!(!fits("reader.settings.save", json!({"values": {"font": "x".repeat(MAX_READER_SETTINGS)}})));
        assert!(fits(
            "reader.report",
            json!({"level": "warn", "message": "a chapter could not be loaded", "detail": {"page": "3"}})
        ));
        assert!(!fits("reader.report", json!({"level": "debug", "message": "x"})));
    }

    #[test]
    fn a_problem_goes_through_json_and_back() {
        let problem =
            Problem::new(404, "WM4008", "No clip.").detail("The item has no motion clip.").fix("Show the still.");
        assert_eq!(Problem::from_json(&problem.to_json()), Some(problem.clone()));
        let sent: Value = serde_json::from_str(&problem_failure(5, &problem)).unwrap();
        assert_eq!(sent["error"]["data"]["code"], "WM4008");
        assert_eq!(sent["error"]["message"], "The item has no motion clip.");
    }
}
