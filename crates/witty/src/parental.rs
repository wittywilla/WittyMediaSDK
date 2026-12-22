// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The second line behind a module's parental switches. The host refuses before the module is
//! asked; this refuses again, from the module's own files, for what names itself: a command, a
//! source, a route or socket, and playOpen. What takes a switch over from a view or a page, the
//! host alone knows. A call with no person, such as a job or an event, isn't guarded.

use crate::{Cx, Problem, module::Person};
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};

/// What the module's files say each thing is guarded by.
#[derive(Debug, Default)]
pub(crate) struct Shut {
    module: String,
    commands: HashMap<String, HashSet<String>>,
    sources: HashMap<String, HashSet<String>>,
    /// Method, path template, operationId and switches.
    routes: Vec<(String, String, String, HashSet<String>)>,
    /// The switches of each `open: true` player: playOpen is shut when each of them has one off.
    players: Vec<HashSet<String>>,
}

fn read(dir: &Path, name: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(name)).ok()?).ok()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

fn one(v: &Value, key: &str) -> Option<String> {
    Some(text(v, key).to_owned()).filter(|s| !s.is_empty())
}

/// The screens files: what `ui.documents` names (a `*` only in the file's name), or `screens.json`.
fn documents(dir: &Path, manifest: &Value) -> Vec<String> {
    let patterns: Vec<&str> = list(&manifest["ui"], "documents").filter_map(Value::as_str).collect();
    if patterns.is_empty() {
        return dir.join("screens.json").is_file().then(|| "screens.json".to_owned()).into_iter().collect();
    }
    let mut all = Vec::new();
    for p in patterns {
        let (folder, file) = p.rsplit_once('/').unwrap_or(("", p));
        match file.split_once('*') {
            None => all.push(p.to_owned()),
            Some((before, after)) => {
                for e in std::fs::read_dir(dir.join(folder)).into_iter().flatten().flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.len() >= before.len() + after.len() && n.starts_with(before) && n.ends_with(after) {
                        all.push(if folder.is_empty() { n } else { format!("{folder}/{n}") });
                    }
                }
            }
        }
    }
    all
}

impl Shut {
    /// Reads the package in `dir`. Without a `witty.json` there, nothing is guarded here. A module
    /// with switches whose routes or screens can't be read has all of its commands, sources and
    /// routes guarded by all of them.
    pub(crate) fn load(dir: &Path) -> Self {
        let Some(m) = read(dir, "witty.json") else { return Self::default() };
        let all: HashSet<String> = list(&m["declares"], "parental").filter_map(|n| one(n, "id")).collect();
        let mut s = Self { module: text(&m, "id").to_owned(), ..Self::default() };
        let mut unread = false;
        let mut calls = Vec::new();
        for name in documents(dir, &m) {
            let Some(file) = read(dir, &name) else {
                unread = true;
                continue;
            };
            for c in list(&file, "commands") {
                let name = text(c, "op").strip_prefix(&format!("{}:", s.module)).unwrap_or_default().to_owned();
                if let Some(v) = one(c, "parental") {
                    s.commands.entry(name.clone()).or_default().insert(v);
                }
                calls.push((name, text(c, "call").to_owned()));
            }
            for x in list(&file, "sources") {
                if let (Some(v), Some(name)) = (one(x, "parental"), text(x, "type").strip_prefix(&format!("{}.", s.module))) {
                    s.sources.entry(name.to_owned()).or_default().insert(v);
                }
            }
        }
        if let Some(routes) = one(&m, "routes") {
            match read(dir, &routes) {
                None => unread = true,
                Some(doc) => {
                    for (path, ops) in doc["paths"].as_object().into_iter().flatten() {
                        for (method, op) in ops.as_object().into_iter().flatten().filter(|(_, o)| o["operationId"].is_string()) {
                            let mut switches = HashSet::new();
                            switches.extend(op.get("x-witty-parental").map(|v| v.as_str().unwrap_or("?").to_owned()));
                            s.routes.push((method.to_uppercase(), path.clone(), text(op, "operationId").to_owned(), switches));
                        }
                    }
                }
            }
        }
        for (command, call) in calls {
            if let Some((.., switches)) = s.routes.iter().find(|r| r.2 == call && !r.3.is_empty()) {
                let switches = switches.clone();
                s.commands.entry(command).or_default().extend(switches);
            }
        }
        for p in list(&m["extends"], "players").filter(|p| p["open"] == true) {
            let view = p["view"].as_str().and_then(|v| one(&m["views"][v], "parental"));
            s.players.push(one(p, "parental").into_iter().chain(view).collect());
        }
        if unread && !all.is_empty() {
            s.routes.iter_mut().for_each(|r| r.3.extend(all.iter().cloned()));
            // A name that isn't listed is shut as well: see `off`.
            s.commands = HashMap::from([(String::new(), all.clone())]);
            s.sources = HashMap::from([(String::new(), all.clone())]);
        }
        s
    }

    /// Whether one of these switches is off for who asks. With nobody there, none is asked about.
    fn any(&self, who: Option<&Person>, switches: &HashSet<String>) -> bool {
        who.is_some_and(|p| {
            switches.iter().any(|s| p.limits.iter().any(|q| q.strip_prefix(&self.module).and_then(|q| q.strip_prefix('.')) == Some(s)))
        })
    }

    fn off(&self, who: Option<&Person>, of: &HashMap<String, HashSet<String>>, name: &str) -> bool {
        of.get(name).or_else(|| of.get("")).is_some_and(|s| self.any(who, s))
    }

    pub(crate) fn command(&self, who: Option<&Person>, name: &str) -> bool {
        self.off(who, &self.commands, name)
    }

    pub(crate) fn source(&self, who: Option<&Person>, name: &str) -> bool {
        self.off(who, &self.sources, name)
    }

    pub(crate) fn play(&self, who: Option<&Person>) -> bool {
        !self.players.is_empty() && self.players.iter().all(|p| self.any(who, p))
    }

    pub(crate) fn operation(&self, who: Option<&Person>, id: &str) -> bool {
        self.routes.iter().any(|r| r.2 == id && self.any(who, &r.3))
    }

    /// Whether a request is for a route that is off. Where two templates fit, the one with more of
    /// its path spelled out is meant, as the host has it.
    fn route(&self, who: Option<&Person>, method: &str, path: &str) -> bool {
        let fits = |template: &str| {
            let (mut a, mut b) = (template.split('/'), path.split('/'));
            loop {
                match (a.next(), b.next()) {
                    (None, None) => return true,
                    (Some(t), Some(v)) if t == v || (t.starts_with('{') && !v.is_empty()) => {}
                    _ => return false,
                }
            }
        };
        let method = if method == "HEAD" { "GET" } else { method };
        self.routes
            .iter()
            .filter(|r| r.0 == method && fits(&r.1))
            .min_by_key(|r| r.1.matches('{').count())
            .is_some_and(|r| self.any(who, &r.3))
    }
}

/// What a route or socket that is off answers.
pub(crate) fn turned_off() -> Problem {
    Problem::new(403, "WM2012", "Turned off for this profile", "a parental switch turns this off for the person")
}

/// In front of the module's own routes.
pub(crate) async fn guard(State(shut): State<Arc<Shut>>, r: Request, next: Next) -> Response {
    let cx = r.extensions().get::<Cx>();
    if cx.is_some_and(|cx| shut.route(cx.person(), r.method().as_str(), r.uri().path())) {
        return turned_off().into_response();
    }
    next.run(r).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let put = |name: &str, text: &str| std::fs::write(d.path().join(name), text).unwrap();
        put(
            "witty.json",
            r#"{"id":"tv","declares":{"parental":[{"id":"dvr","label":"Recording"}]},"routes":"api.json",
                "views":{"v":{"parental":"dvr"}},"extends":{"players":[{"open":true,"view":"v"}]}}"#,
        );
        put(
            "api.json",
            r#"{"paths":{"/rec/{id}":{"delete":{"operationId":"drop","x-witty-parental":"dvr"}},"/rec":{"get":{"operationId":"list"}}}}"#,
        );
        put(
            "screens.json",
            r#"{"commands":[{"op":"tv:record","parental":"dvr"},{"op":"tv:drop","call":"drop"},{"op":"tv:plain"}],
                "sources":[{"type":"tv.recordings","parental":"dvr"},{"type":"tv.guide"}]}"#,
        );
        d
    }

    fn who(off: &[&str]) -> Person {
        Person { limits: off.iter().map(|s| (*s).to_owned()).collect(), ..Default::default() }
    }

    #[test]
    fn what_is_off_is_refused_and_nothing_else() {
        let s = Shut::load(package().path());
        let (sam, ada) = (who(&["tv.dvr"]), who(&[]));
        assert!(s.command(Some(&sam), "record") && s.command(Some(&sam), "drop") && !s.command(Some(&sam), "plain"));
        assert!(s.source(Some(&sam), "recordings") && !s.source(Some(&sam), "guide"));
        assert!(s.operation(Some(&sam), "drop") && !s.operation(Some(&sam), "list") && s.play(Some(&sam)));
        assert!(s.route(Some(&sam), "DELETE", "/rec/7") && !s.route(Some(&sam), "GET", "/rec"));
        assert!(!s.command(Some(&ada), "record") && !s.route(Some(&ada), "DELETE", "/rec/7") && !s.play(Some(&ada)));
        // Another module's switch of the same name is another switch.
        assert!(!s.command(Some(&who(&["games.dvr"])), "record"));
    }

    #[test]
    fn a_call_with_no_person_is_not_guarded() {
        let s = Shut::load(package().path());
        assert!(!s.command(None, "record") && !s.operation(None, "drop") && !s.play(None));
    }

    #[test]
    fn screens_that_cant_be_read_shut_everything() {
        let d = package();
        std::fs::write(d.path().join("screens.json"), "{").unwrap();
        let s = Shut::load(d.path());
        let sam = who(&["tv.dvr"]);
        assert!(s.command(Some(&sam), "plain") && s.source(Some(&sam), "guide") && s.operation(Some(&sam), "list"));
        assert!(!s.command(Some(&who(&[])), "plain"));
    }

    #[test]
    fn a_folder_with_no_manifest_guards_nothing() {
        let s = Shut::load(tempfile::tempdir().unwrap().path());
        assert!(!s.command(Some(&who(&["tv.dvr"])), "record"));
    }
}
