// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Controls as every app works them out alike: whether a row's conditions hold, and what a Form
//! sends. A condition names another control in the same List (or the same Form, for a Form's own
//! rows): the rows it is one of.

use crate::{Node, Props, PropsExt};
use serde_json::{Map, Value};

fn control(n: &Node) -> Option<&Props> {
    n.props.object("control")
}

/// A value counts as set when it isn't empty, false or 0.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::Array(l) => !l.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::Null => false,
    }
}

/// The value the control `name` has among `rows`: for checks that share it, the list of what is
/// chosen; for radios, the one chosen; else its own value.
pub fn value_of(rows: &[Node], name: &str) -> Value {
    value_in(rows.iter().filter_map(control), name)
}

fn value_in<'c>(controls: impl Iterator<Item = &'c Props>, name: &str) -> Value {
    let named: Vec<&Props> = controls.filter(|c| c.text("name") == name).collect();
    match named.first().map(|c| c.text("type")) {
        Some("check") => Value::Array(named.iter().filter(|c| c.flag("value", false)).map(|c| Value::from(c.text("option"))).collect()),
        Some("radio") => named.iter().find(|c| c.flag("value", false)).map_or(Value::Null, |c| c.text("option").into()),
        Some(_) => named[0].get("value").cloned().unwrap_or(Value::Null),
        None => Value::Null,
    }
}

/// Whether a condition holds among `rows`. None always holds.
fn holds(cond: Option<&Props>, rows: &[Node]) -> bool {
    cond.is_none_or(|c| meets(&value_of(rows, c.text("name")), c.get("equals"), c.flag("not", false)))
}

/// Whether a value is the one asked for; without one, whether it is set.
fn meets(v: &Value, equals: Option<&Value>, not: bool) -> bool {
    let yes = match equals {
        // A list holds a value when the value is one of it: a check's choice.
        Some(want) => match v {
            Value::Array(l) if !want.is_array() => l.contains(want),
            _ => v == want,
        },
        None => truthy(v),
    };
    yes != not
}

/// Works out again which nodes of a page their `showIf` hides, from every control on it. Says
/// whether any came or went.
pub(crate) fn judge(root: &mut Node) -> bool {
    fn controls<'n>(n: &'n Node, out: &mut Vec<&'n Props>) {
        out.extend(control(n));
        n.children.iter().for_each(|c| controls(c, out));
    }
    fn decide(n: &Node, all: &[&Props], out: &mut Vec<bool>) {
        if let Some(c) = &n.show_if {
            out.push(!meets(&value_in(all.iter().copied(), &c.name), c.equals.as_ref(), c.not));
        }
        n.children.iter().for_each(|c| decide(c, all, out));
    }
    fn carry_out(n: &mut Node, hide: &mut impl Iterator<Item = bool>, changed: &mut bool) {
        if n.show_if.is_some() {
            let now = hide.next().unwrap_or(false);
            *changed |= n.hidden != now;
            n.hidden = now;
        }
        n.children.iter_mut().for_each(|c| carry_out(c, hide, changed));
    }
    let (mut all, mut hide, mut changed) = (Vec::new(), Vec::new(), false);
    controls(root, &mut all);
    decide(root, &all, &mut hide);
    if !hide.is_empty() {
        carry_out(root, &mut hide.into_iter(), &mut changed);
    }
    changed
}

/// Gives every control of this name its value. Says whether there is one.
pub(crate) fn set_among(n: &mut Node, name: &str, value: &Value) -> bool {
    let mut set = false;
    if let Some(Value::Object(c)) = n.props.get_mut("control").filter(|c| c["name"] == name) {
        let own = match c.text("type") {
            "check" => value.as_array().is_some_and(|l| l.iter().any(|v| v == c.text("option"))).into(),
            "radio" => (value == c.text("option")).into(),
            _ => value.clone(),
        };
        c.insert("value".into(), own);
        set = true;
    }
    for c in &mut n.children {
        set |= set_among(c, name, value);
    }
    set
}

/// Whether a row shows: its control's `showIf` holds among the rows it is one of. A row with no
/// control shows unless the page's controls hide it.
pub fn shown(n: &Node, rows: &[Node]) -> bool {
    !n.hidden && control(n).is_none_or(|c| holds(c.object("showIf"), rows))
}

/// Whether a row's control can be changed now: it isn't disabled and its `enabledIf` holds.
pub fn enabled(n: &Node, rows: &[Node]) -> bool {
    control(n).is_some_and(|c| !c.flag("disabled", false) && holds(c.object("enabledIf"), rows))
}

/// What a Form sends when it is saved: every named control of a row that shows, by name. Checks
/// that share a name send the list of what is chosen, radios the one chosen. A stored secret
/// sends nothing unless a new one was typed.
pub fn form_values(form: &Node) -> Props {
    fn walk(rows: &[Node], out: &mut Map<String, Value>) {
        for n in rows {
            if !shown(n, rows) {
                continue;
            }
            if let Some(c) = control(n).filter(|c| !c.text("name").is_empty()) {
                let name = c.text("name");
                let secret = c.text("type") == "secret";
                match c.text("type") {
                    "check" | "radio" => {
                        out.entry(name.to_owned()).or_insert_with(|| value_of(rows, name));
                    }
                    _ if secret && c.get("value").is_none_or(|v| !truthy(v)) => {}
                    _ => {
                        out.insert(name.into(), c.get("value").cloned().unwrap_or(Value::Null));
                    }
                }
            }
            walk(&n.children, out);
        }
    }
    let mut out = Map::new();
    walk(&form.children, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(control: Value) -> Node {
        Node { component: "ListItem".into(), props: json!({"control": control}).as_object().unwrap().clone(), ..Node::default() }
    }

    #[test]
    fn conditions_follow_the_values_of_the_rows_around_them() {
        let mut rows = vec![
            row(json!({"type": "switch", "name": "remote", "value": false})),
            row(json!({"type": "field", "name": "port", "value": 8096, "showIf": {"name": "remote"}})),
            row(json!({"type": "check", "name": "parts", "option": "media", "value": true})),
            row(json!({"type": "check", "name": "parts", "option": "users", "value": false})),
            row(json!({"type": "field", "name": "key", "enabledIf": {"name": "parts", "equals": "users"}})),
            row(json!({"type": "field", "name": "note", "showIf": {"name": "parts", "equals": "media", "not": true}})),
        ];
        assert!(!shown(&rows[1], &rows), "the port waits for remote access");
        assert!(!enabled(&rows[4], &rows), "the key waits for users to be ticked");
        assert!(!shown(&rows[5], &rows));
        rows[0].props.insert("control".into(), json!({"type": "switch", "name": "remote", "value": true}));
        rows[3].props.insert("control".into(), json!({"type": "check", "name": "parts", "option": "users", "value": true}));
        assert!(shown(&rows[1], &rows));
        assert!(enabled(&rows[4], &rows));
        assert_eq!(value_of(&rows, "parts"), json!(["media", "users"]));
    }

    #[test]
    fn a_form_sends_what_shows_and_never_an_untouched_secret() {
        let form = Node {
            component: "Form".into(),
            children: vec![
                row(json!({"type": "switch", "name": "remote", "value": false})),
                row(json!({"type": "field", "name": "port", "value": 8096, "showIf": {"name": "remote"}})),
                row(json!({"type": "secret", "name": "password", "input": "password", "hasValue": true})),
                row(json!({"type": "secret", "name": "pin", "input": "pin", "value": "1234"})),
                row(json!({"type": "radio", "name": "when", "option": "daily", "value": false})),
                row(json!({"type": "radio", "name": "when", "option": "weekly", "value": true})),
            ],
            ..Node::default()
        };
        let sent = form_values(&form);
        assert_eq!(Value::Object(sent), json!({"remote": false, "pin": "1234", "when": "weekly"}));
    }

    #[test]
    fn only_a_pattern_both_languages_read_alike_reaches_an_app() {
        use crate::cards::portable;
        assert!(portable("[0-9]{4,6}") && portable("") && portable(r"[a-z]+(\.[a-z]+)*"));
        assert!(!portable("(?=.*[0-9]).{8,}"), "no lookahead");
        assert!(!portable(r"(a)\1"), "no backreference");
        assert!(!portable("(unclosed"), "it compiles");
    }

    #[test]
    fn a_download_is_of_the_same_server() {
        use crate::Action;
        use crate::cards::sound;
        let download = |url: &str| Action { kind: "download".into(), url: url.into(), ..Action::default() };
        assert!(sound(&download("/api/v2/logs/today")));
        assert!(!sound(&download("https://example.com/x")) && !sound(&download("//example.com/x")));
        let upload = |name: &str| Action { kind: "upload".into(), op: "backup.restore".into(), ..Action::default() }.with("name", name);
        assert!(sound(&upload("restore")) && !sound(&upload("")), "an upload has the name the server knows it by");
    }

    #[test]
    fn a_play_is_of_a_title_or_a_stream_of_this_server() {
        use crate::Action;
        use crate::cards::sound;
        let stream =
            |url: &str| Action { kind: "play".into(), url: url.into(), ..Action::default() }.with("title", "Scene 3").with("muted", true);
        assert!(sound(&stream("/api/v2/modules/madeupdisc/streams/abc/index.m3u8")));
        for bad in [
            "https://elsewhere.example/x.m3u8",
            "/api/v2/../admin",
            "/api/v2/./x",
            "/api/v2/%2e%2e/admin",
            "/api/v2/a%2Fb",
            "//elsewhere/x",
            "/media/x.m3u8",
            "/api/v2/a b",
        ] {
            assert!(!sound(&stream(bad)), "{bad}");
        }
        assert!(sound(&Action::play("7")));
        assert!(
            !sound(&Action { kind: "play".into(), item: "7".into(), url: "/api/v2/x.m3u8".into(), ..Action::default() }),
            "a title or a stream, not both"
        );
        assert!(!sound(&Action { kind: "play".into(), ..Action::default() }), "something to play");
    }

    #[test]
    fn answers_are_built_in_one_line() {
        use crate::Answer;
        let a = Answer::refresh().with_message("Saved", "success");
        assert_eq!((a.refresh, a.message.as_str(), a.tone.as_str()), (Some(serde_json::json!(true)), "Saved", "success"));
        let a = Answer::errors([("port", "Use a number from 1 to 65535")]).with_set("port", 8080);
        assert_eq!(a.errors["port"], "Use a number from 1 to 65535");
        assert_eq!(a.set["port"], serde_json::json!(8080));
        assert_eq!(Answer::refresh_sections(["recent", "all"]).refresh, Some(serde_json::json!(["recent", "all"])));
        assert!(Answer::close().close && Answer::go(crate::Action::navigate("/settings")).go.is_some());
        let json = serde_json::to_value(Answer::message("Done", "")).unwrap();
        assert_eq!(json, serde_json::json!({"message": "Done"}), "only what is set is sent");
    }
}
