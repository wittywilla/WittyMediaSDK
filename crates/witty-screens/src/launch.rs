// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The `launch` action: open an app that is installed on the person's device. A module can only
//! name the apps its `witty.json` lists in `launches`, which an administrator is shown, and only
//! with plain values. Android and Android TV carry it out; everywhere else it is left out.

use crate::{Action, Node, Props};
use serde_json::{Map, Value};

/// The most extras an app is started with.
const EXTRAS: usize = 16;
/// The most bytes of a text extra.
const VALUE: usize = 1024;
/// The most characters of a package, an activity and an extra's name.
const NAME: usize = 255;

/// Whether a platform of [`crate::RenderContext::platform`] can start another app.
pub(crate) fn platform(platform: &str) -> bool {
    matches!(platform, "android" | "androidtv")
}

fn name(part: &str) -> bool {
    let mut c = part.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic()) && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether this is the name of an Android package, such as `com.example.player`.
pub fn package(p: &str) -> bool {
    p.len() <= NAME && p.contains('.') && p.split('.').all(name)
}

/// An activity: a class's name, or one that begins with a dot for one of the package's own.
fn activity(a: &str) -> bool {
    a.len() <= NAME && a.strip_prefix('.').unwrap_or(a).split('.').all(|p| !p.is_empty() && name(&p.replace('$', "_")))
}

/// A text, a number, or yes or no. A text is never the address of a file or of another app's
/// content, which would hand the app something of the device's.
fn plain(v: &Value) -> bool {
    match v {
        Value::Bool(_) | Value::Number(_) => true,
        Value::String(s) => {
            let start = s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control()).to_ascii_lowercase();
            s.len() <= VALUE && !start.starts_with("file:") && !start.starts_with("content:")
        }
        _ => false,
    }
}

fn android(v: &Value) -> Option<&str> {
    let o = v.as_object()?;
    let known = o.keys().all(|k| matches!(k.as_str(), "package" | "activity" | "extras"));
    let p = o.get("package")?.as_str().filter(|p| package(p))?;
    let a = o.get("activity").is_none_or(|a| a.as_str().is_some_and(activity));
    let e = o.get("extras").is_none_or(|e| {
        e.as_object().is_some_and(|e| e.len() <= EXTRAS && e.iter().all(|(k, v)| !k.is_empty() && k.len() <= NAME && plain(v)))
    });
    (known && a && e).then_some(p)
}

/// The package a `launch` action opens. `None`: it isn't one an app carries out.
pub fn opens(a: &Action) -> Option<&str> {
    let page = a.url.is_empty() || (a.url.starts_with("https://") && a.url.chars().all(|c| c.is_ascii_graphic()));
    let bare = a.item.is_empty() && a.op.is_empty() && a.to.is_empty();
    let only = a.params.keys().all(|k| k == "android");
    if a.kind != "launch" || !page || !bare || !only {
        return None;
    }
    android(a.params.get("android")?)
}

fn is_launch(o: &Map<String, Value>) -> bool {
    o.get("type").and_then(Value::as_str) == Some("launch")
}

fn refused(v: &Value, allowed: &[&str]) -> bool {
    let Some(o) = v.as_object().filter(|o| is_launch(o)) else { return false };
    !serde_json::from_value::<Action>(Value::Object(o.clone())).is_ok_and(|a| opens(&a).is_some_and(|p| allowed.contains(&p)))
}

/// Takes out of anything a module sent, such as a source's rows, every `launch` action that isn't
/// sound or names a package that isn't in `allowed` (the module's `launches`). What a list holds
/// goes with its action. A host does this before anything of a module's reaches an app.
pub fn clean(v: &mut Value, allowed: &[&str]) {
    match v {
        Value::Object(o) => {
            o.retain(|_, v| !refused(v, allowed));
            o.values_mut().for_each(|v| clean(v, allowed));
        }
        Value::Array(l) => {
            l.retain(|e| !refused(e, allowed) && !["action", "save"].iter().any(|k| e.get(k).is_some_and(|a| refused(a, allowed))));
            l.iter_mut().for_each(|e| clean(e, allowed));
        }
        _ => {}
    }
}

fn prune_props(props: &mut Props) {
    props.retain(|_, v| !v.as_object().is_some_and(is_launch));
    for v in props.values_mut() {
        prune_value(v);
    }
}

fn prune_value(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.retain(|_, v| !v.as_object().is_some_and(is_launch));
            o.values_mut().for_each(prune_value);
        }
        Value::Array(l) => {
            l.retain(|e| !e.as_object().is_some_and(is_launch) && !e.get("action").and_then(Value::as_object).is_some_and(is_launch));
            l.iter_mut().for_each(prune_value);
        }
        _ => {}
    }
}

/// Leaves `launch` out of a drawn page, for an app that can't start another one. A button or a row
/// that only did that goes with it.
pub(crate) fn prune(n: &mut Node) {
    n.children
        .retain(|c| !(matches!(c.component.as_str(), "Button" | "ListItem") && c.action.as_deref().is_some_and(|a| a.kind == "launch")));
    if n.action.as_deref().is_some_and(|a| a.kind == "launch") {
        n.action = None;
    }
    prune_props(&mut n.props);
    n.children.iter_mut().for_each(prune);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn launch(android: Value) -> Action {
        serde_json::from_value(json!({"type": "launch", "params": {"android": android}})).unwrap()
    }

    #[test]
    fn only_a_package_with_plain_values() {
        let a =
            launch(json!({"package": "com.example.player", "activity": ".Main", "extras": {"host": "10.0.0.2", "port": 1, "tv": true}}));
        assert_eq!(opens(&a), Some("com.example.player"));
        for bad in [
            json!({"package": "player"}),
            json!({"package": "com.example/x"}),
            json!({"package": "com.example.p", "data": "x"}),
            json!({"package": "com.example.p", "extras": {"a": "File:///sdcard/x"}}),
            json!({"package": "com.example.p", "extras": {"a": " content://x"}}),
            json!({"package": "com.example.p", "extras": {"a": ["x"]}}),
            json!({"package": "com.example.p", "extras": {"a": "x".repeat(VALUE + 1)}}),
            json!({"package": "com.example.p", "extras": (0..=EXTRAS).map(|i| (i.to_string(), json!(1))).collect::<Map<_, _>>()}),
        ] {
            assert_eq!(opens(&launch(bad.clone())), None, "{bad}");
        }
        let mut a = launch(json!({"package": "com.example.p"}));
        a.url = "http://example.org/".into();
        assert_eq!(opens(&a), None);
    }

    #[test]
    fn a_package_the_module_doesnt_list_goes_with_what_held_it() {
        let mut v = json!({"rows": [
            {"title": "a", "action": {"type": "launch", "params": {"android": {"package": "com.example.one"}}}},
            {"title": "b", "action": {"type": "launch", "params": {"android": {"package": "com.example.two"}}}},
        ]});
        clean(&mut v, &["com.example.one"]);
        assert_eq!(v["rows"].as_array().unwrap().len(), 1);
        assert_eq!(v["rows"][0]["title"], "a");
    }
}
