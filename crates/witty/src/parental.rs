// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The second line behind a module's parental switches. The host refuses before the module is
//! asked; this refuses the same again, from the module's own files, by the same reading of them
//! ([`witty_doc::parental`]): commands, sources, routes, sockets and playOpen. A call with no
//! person, such as a job or an event, isn't guarded.

use crate::{Cx, Problem, module::Person};
use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{path::Path, sync::Arc};
use witty_doc::parental::{Guards, Limits, Part, ROUTE_FIELD, Screens};

/// What the module's files say is guarded.
#[derive(Debug, Default)]
pub(crate) struct Shut {
    module: String,
    guards: Guards,
    /// Method, path template and operationId of each route.
    routes: Vec<(String, String, String)>,
    /// A file that should say what is guarded couldn't be read: everything is.
    unread: bool,
}

fn limits(p: &Person) -> Limits {
    Limits { switches: p.limits.clone(), kinds_off: p.kinds_off.iter().map(|k| format!("{k:?}").to_lowercase()).collect() }
}

fn read(dir: &Path, name: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(name)).ok()?).ok()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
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
    /// routes shut for whoever has one of them off.
    pub(crate) fn load(dir: &Path) -> Self {
        let Some(m) = read(dir, "witty.json") else { return Self::default() };
        let mut unread = false;
        let mut screens: Vec<Screens> = Vec::new();
        for name in documents(dir, &m) {
            match read(dir, &name) {
                Some(file) => screens.push((name, file)),
                None => unread = true,
            }
        }
        let doc = m["routes"].as_str().filter(|r| !r.is_empty()).map(|r| read(dir, r));
        unread |= matches!(doc, Some(None));
        let doc = doc.flatten().unwrap_or_default();
        let mut ops = Vec::new();
        let mut routes = Vec::new();
        for (path, methods) in doc["paths"].as_object().into_iter().flatten() {
            for (method, op) in methods.as_object().into_iter().flatten() {
                let Some(id) = op["operationId"].as_str() else { continue };
                ops.push((id, op.get(ROUTE_FIELD)));
                routes.push((method.to_uppercase(), path.clone(), id.to_owned()));
            }
        }
        let guards = Guards::new(&m, ops, &screens);
        Self { module: m["id"].as_str().unwrap_or_default().to_owned(), guards, routes, unread }
    }

    /// Whether something is off for who asks. With nobody there, nothing is asked about.
    fn off(&self, who: Option<&Person>, hidden: impl FnOnce(&Guards, Option<&Limits>) -> bool) -> bool {
        who.is_some_and(|p| {
            let limits = limits(p);
            let limits = Some(&limits);
            (self.unread && self.guards.any_switch_off(limits)) || hidden(&self.guards, limits)
        })
    }

    pub(crate) fn command(&self, who: Option<&Person>, name: &str) -> bool {
        self.off(who, |g, l| g.hidden(Part::Command, &format!("{}:{name}", self.module), l))
    }

    pub(crate) fn source(&self, who: Option<&Person>, name: &str) -> bool {
        self.off(who, |g, l| g.hidden(Part::Source, &format!("{}.{name}", self.module), l))
    }

    pub(crate) fn play(&self, who: Option<&Person>) -> bool {
        who.is_some_and(|p| self.guards.play_hidden(Some(&limits(p))))
    }

    pub(crate) fn operation(&self, who: Option<&Person>, id: &str) -> bool {
        self.off(who, |g, l| g.operation_hidden(id, l))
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
            .is_some_and(|r| self.operation(who, &r.2))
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
                "views":{"v":{"parental":"dvr"}},
                "extends":{"players":[{"open":true,"view":"v"}],"readers":[{"formats":["epub"],"view":"v","book":true}]}}"#,
        );
        put(
            "api.json",
            r#"{"paths":{"/rec/{id}":{"delete":{"operationId":"drop","x-witty-parental":"dvr"}},"/rec":{"get":{"operationId":"list"}},"/reader/{item}/info":{"get":{"operationId":"readerInfo"}}}}"#,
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
        // A book reader's routes go with its view, as the host's reader calls do.
        assert!(s.operation(Some(&sam), "readerInfo") && !s.operation(Some(&ada), "readerInfo"));
        // Another module's switch of the same name is another switch.
        assert!(!s.command(Some(&who(&["games.dvr"])), "record"));
    }

    #[test]
    fn what_is_for_kinds_that_are_off_is_refused_too() {
        let d = package();
        std::fs::write(
            d.path().join("witty.json"),
            r#"{"id":"tv","routes":"api.json","extends":{"players":[{"mediaKinds":["game"],"kinds":["games"],"open":true}],
                "actions":[{"id":"go","on":"item","kinds":["game"],"run":{"call":"list"}}]}}"#,
        )
        .unwrap();
        let s = Shut::load(d.path());
        let robin = Person { kinds_off: vec![crate::module::PersonKindsOff::Game], ..Default::default() };
        assert!(s.play(Some(&robin)) && s.operation(Some(&robin), "list") && s.route(Some(&robin), "GET", "/rec"));
        assert!(!s.play(Some(&who(&[]))) && !s.operation(Some(&who(&[])), "list"));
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
