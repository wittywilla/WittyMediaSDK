// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the commands of a page do: the module's own, the few of a server's an app has, and the app's.

use crate::{
    core::{Core, ME},
    own,
};
use axum::body::{Body, to_bytes};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, sync::Arc};
use witty_api::{Problem, host as api, module};
use witty_screens::{Action, Answer, Props, PropsExt, catalogue::CommandSpec, command_module};

/// A request to one of the module's routes, before its placeholders are filled in.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: Value,
}

fn plain(v: &Value) -> String {
    v.as_str().map_or_else(|| if v.is_null() { String::new() } else { v.to_string() }, str::to_owned)
}

/// Fills in the `{name}` of a text, and notes which were used.
fn fill(text: &str, params: &Map<String, Value>, used: &mut Vec<String>, how: impl Fn(&str) -> String) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('{') {
        out += before;
        match after.split_once('}').filter(|(name, _)| params.contains_key(*name)) {
            Some((name, more)) => {
                used.push(name.to_owned());
                out += &how(&plain(&params[name]));
                rest = more;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

/// A body with its placeholders filled in. One that is a whole text becomes the value as it is.
fn filled(v: &Value, params: &Map<String, Value>, used: &mut Vec<String>) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')).filter(|n| params.contains_key(*n)) {
            Some(name) => {
                used.push(name.to_owned());
                params[name].clone()
            }
            None => fill(s, params, used, str::to_owned).into(),
        },
        Value::Array(a) => a.iter().map(|v| filled(v, params, used)).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), filled(v, params, used))).collect::<Map<_, _>>().into(),
        v => v.clone(),
    }
}

/// Calls one of the module's routes with these values, and gives its JSON. What isn't in its path goes in
/// the body, or for a GET or a DELETE in the query.
pub async fn answer(core: &Core, r: Request, params: &Map<String, Value>) -> Result<Value, Problem> {
    let mut used = Vec::new();
    let own = format!("/api/v2/modules/{}", core.setup.manifest.id);
    let path = r.path.strip_prefix(&own).unwrap_or(&r.path);
    let mut path = fill(path, params, &mut used, witty_api::rt::escape);
    let mut body = filled(&r.body, params, &mut used);
    let rest: Vec<(&String, &Value)> = params.iter().filter(|(k, _)| !used.contains(k)).collect();
    let bare = matches!(r.method.as_str(), "GET" | "DELETE" | "HEAD");
    if bare {
        for (k, v) in rest {
            path +=
                &format!("{}{}={}", if path.contains('?') { '&' } else { '?' }, witty_api::rt::escape(k), witty_api::rt::escape(&plain(v)));
        }
    } else if body.is_null() {
        body = rest.into_iter().map(|(k, v)| (k.clone(), v.clone())).collect::<Map<_, _>>().into();
    }
    let request = axum::http::Request::builder().method(r.method.as_str()).uri(path).header("content-type", "application/json");
    let request = request.body(if bare || body.is_null() { Body::empty() } else { Body::from(body.to_string()) });
    let a = core.host.request(Some(&core.me), request.map_err(|e| Problem::mismatch(e.to_string()))?).await?;
    let status = a.status().as_u16();
    let bytes = to_bytes(a.into_body(), witty_api::rt::MAX_BODY).await.map_err(|e| Problem::unreachable(e.to_string()))?;
    let said: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status >= 400 {
        return Err(serde_json::from_value(said)
            .unwrap_or_else(|_| Problem::new(status, "WM3002", "It didn't work", format!("the module answered {status}"))));
    }
    Ok(said)
}

/// Calls one of the module's routes. An SDUI Answer is done as it says; after anything else the page is
/// asked for again.
pub async fn ask(core: &Core, r: Request, params: &Map<String, Value>) -> Result<Answer, Problem> {
    let said = answer(core, r, params).await?;
    // Only what is an Answer is taken for one: a route may answer anything.
    let fields = ["errors", "set", "replace", "refresh", "go", "close", "message", "tone"];
    let is_answer = said.as_object().is_some_and(|o| !o.is_empty() && o.keys().all(|k| fields.contains(&k.as_str())));
    Ok(is_answer.then(|| serde_json::from_value(said).ok()).flatten().unwrap_or_else(Answer::refresh))
}

/// What is answered to a command only a server carries out.
fn only_a_server(core: &Core, what: &str) -> Problem {
    let what = if what.is_empty() { "That" } else { what };
    Problem::new(
        501,
        "WM3001",
        "Only a server does that",
        format!("{what} needs a server, and {} runs on its own here. Add it to WittyMediaServer to do this.", core.name),
    )
}

/// Runs a page's command.
pub async fn command(core: &Arc<Core>, a: &Action, screen: &str, section: &str) -> Result<Answer, Problem> {
    match a.op.as_str() {
        "watched.set" | "watched.clear" => {
            let h = api::HistoryPut { person: ME.into(), position: Some(0.0), done: Some(a.op == "watched.set") };
            core.client().put_history(&a.item, &h).await?;
            Ok(Answer::refresh())
        }
        "library.scan" | "library.rescan" => {
            core.rescan(Some(&a.item));
            Ok(Answer::message("Reading the folder again", "info"))
        }
        "refresh" => Ok(Answer::refresh()),
        op => match command_module(op) {
            "" => Err(only_a_server(core, core.ui.command(op).map_or("", |c| c.label.as_str()))),
            own::MODULE => own::command(core, op.split_once(':').map_or("", |(_, n)| n), &a.item, &a.params).await,
            m if m == core.setup.manifest.id => {
                let spec = core
                    .ui
                    .command(op)
                    .cloned()
                    .ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("the module has no command {op}")))?;
                modules(core, &spec, a, screen, section).await
            }
            m => Err(only_a_server(core, &format!("The module {m}"))),
        },
    }
}

async fn modules(core: &Core, spec: &CommandSpec, a: &Action, screen: &str, section: &str) -> Result<Answer, Problem> {
    let mut params: BTreeMap<String, Value> = a.params.clone().into_iter().collect();
    core.real(&mut params).await;
    // The person's password is for the host, never for a route.
    if !spec.ui_command() {
        params.remove("confirm");
    }
    // A library is on a page by its number, and the module knows it by the host's id.
    let mut item = a.item.clone();
    if item.parse::<i64>().is_ok()
        && core.item(&item).await.is_err()
        && let Some(l) = core.library(&item).await
    {
        item = l.id;
    }
    if spec.ui_command() {
        let name = spec.op.split_once(':').map_or("", |(_, n)| n);
        let some = |s: &str| Some(s.to_owned()).filter(|s| !s.is_empty());
        let r = module::CommandRequest { screen: screen.into(), section: some(section), item: some(&item), params };
        return core.host.command(Some(&core.me), name, &r).await;
    }
    // A form's values are what the route is given, as if each were a param of its own.
    let mut all: Map<String, Value> = params.into_iter().collect();
    if let Some(Value::Object(values)) = all.remove("values") {
        all.extend(values);
    }
    if !item.is_empty() {
        all.insert("item".into(), item.into());
    }
    // The commands' resolve gives a method and a path; one that names an operation is found by it.
    let (method, path) = if spec.path.is_empty() {
        let op = core.host.routes().and_then(|r| r.named(&spec.call));
        let op = op.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", spec.call.clone()))?;
        (op.method.clone(), op.path.clone())
    } else {
        (if spec.method.is_empty() { "POST".into() } else { spec.method.clone() }, spec.path.clone())
    };
    let body = if spec.body.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&spec.body).map_err(|e| Problem::mismatch(format!("the body of {} isn't JSON: {e}", spec.op)))?
    };
    // What no route asks for is left out: `item` when only the page needed it.
    if body.is_null() && !path.contains("{item}") && spec.params.iter().all(|p| p.name != "item") && spec.call.is_empty() {
        all.remove("item");
    }
    ask(core, Request { method, path, body }, &all).await
}

/// Checks a form's values before they are sent: what must be there, how long it is, its pattern, its
/// least and most, and what has to be typed twice. By control name, in words.
pub fn check(rows: &[&witty_screens::Node], values: &Props) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in rows.iter().filter_map(|n| n.props.object("control")) {
        let name = c.text("name");
        let Some(v) = values.get(name).filter(|_| !name.is_empty()) else { continue };
        let text = plain(v);
        let long = i64::try_from(text.chars().count()).unwrap_or(i64::MAX);
        let empty = text.is_empty() || v.as_array().is_some_and(Vec::is_empty) || (c.text("type") == "switch" && v == false);
        let mut say = |why: String| {
            out.entry(name.to_owned()).or_insert(why);
        };
        if empty {
            if c.flag("required", false) && !c.flag("hasValue", false) {
                say("This is needed.".into());
            }
            continue;
        }
        if c.int("minLength", 0) > long {
            say(format!("At least {} characters.", c.int("minLength", 0)));
        }
        if c.int("maxLength", 0) > 0 && c.int("maxLength", 0) < long {
            say(format!("At most {} characters.", c.int("maxLength", 0)));
        }
        if let Some(n) = v.as_f64().or_else(|| (c.text("input") == "number").then(|| text.parse().ok()).flatten()) {
            if let Some(min) = c.num("min").filter(|m| n < *m) {
                say(format!("At least {min}."));
            }
            if let Some(max) = c.num("max").filter(|m| n > *m) {
                say(format!("At most {max}."));
            }
        } else if c.text("input") == "number" {
            say("Give a number.".into());
        }
        let pattern = c.text("pattern");
        if !pattern.is_empty() && regex::Regex::new(&format!("^(?:{pattern})$")).is_ok_and(|r| !r.is_match(&text)) {
            say(c.text_or("patternHint", "This isn't in the form that is asked for.").to_owned());
        }
        let twin = c.text("matches");
        if !twin.is_empty() && values.get(twin) != Some(v) {
            say("The two aren't the same.".into());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn a_path_is_filled_in_and_can_be_left_by_no_value() {
        let mut used = Vec::new();
        let p = map(json!({"item": "../x?y", "n": 3}));
        assert_eq!(fill("/a/{item}/{n}/{z}", &p, &mut used, witty_api::rt::escape), "/a/..%2Fx%3Fy/3/{z}");
        assert_eq!(used, ["item", "n"]);
        assert_eq!(filled(&json!({"n": "{n}", "t": "at {n}"}), &p, &mut used), json!({"n": 3, "t": "at 3"}));
    }

    #[test]
    fn a_form_says_what_is_wrong_with_it() {
        let row = |c: Value| witty_screens::Node { props: map(json!({"control": c})), ..Default::default() };
        let rows = [
            row(json!({"type": "field", "name": "a", "required": true})),
            row(json!({"type": "field", "name": "b", "input": "number", "min": 1, "max": 5})),
            row(json!({"type": "field", "name": "c", "pattern": "[a-z]+", "patternHint": "Small letters"})),
            row(json!({"type": "secret", "name": "d", "matches": "c"})),
        ];
        let rows: Vec<_> = rows.iter().collect();
        let wrong = check(&rows, &map(json!({"a": "", "b": "9", "c": "A1", "d": "x"})));
        assert_eq!(wrong.keys().collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        assert_eq!(wrong["c"], "Small letters");
        assert!(check(&rows, &map(json!({"a": "x", "b": "3", "c": "x", "d": "x"}))).is_empty());
    }
}
