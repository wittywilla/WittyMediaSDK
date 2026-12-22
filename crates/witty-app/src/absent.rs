// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an app can't do without a server isn't on its pages: a button, a row, a choice or a menu entry
//! that would lead nowhere is taken out before the page is given to the app.

use crate::{core::Core, own, visit::split};
use serde_json::{Map, Value, json};
use witty_screens::{Action, Menu, Node, PropsExt, SectionItems, command_module};

/// The kinds an action has. A prop that is an object of one of them is an action.
const ACTIONS: [&str; 13] =
    ["navigate", "play", "native", "external", "back", "copy", "download", "overview", "pause", "command", "upload", "submit", "launch"];

/// The commands of a server an app has too. The others are about a server's own things.
const COMMANDS: [&str; 8] =
    ["selectTab", "section.retry", "control.open", "watched.set", "watched.clear", "library.scan", "library.rescan", "refresh"];

/// The nodes that are nothing without what they do.
const DOES: [&str; 2] = ["Button", "ListItem"];

impl Core {
    /// Whether an address leads somewhere in the app. Nothing is asked of the module for it.
    pub fn reaches(&self, route: &str) -> bool {
        let (path, given) = split(route);
        let mut parts = path.trim_matches('/').split('/');
        let (first, second) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        match first {
            "" | "settings" => return true,
            "play" | "watch" | "read" | "game" => return !second.is_empty(),
            "view" => {
                let name = second.strip_prefix(&format!("{}.", self.setup.manifest.id)).unwrap_or(second);
                return self.setup.manifest.views.contains_key(name);
            }
            "run" => return self.runs(second),
            _ => {}
        }
        let Some(found) = self.ui.route(route) else { return false };
        if !found.native.is_empty() {
            return false;
        }
        let id = found.page.as_str();
        if id.split('-').next() == Some(own::MODULE) {
            return id != own::MISSING;
        }
        self.ui.page(id).is_some() || self.has_stock(id, |k| given.contains_key(k) || found.params.contains_key(k))
    }

    /// Whether the manifest has an entry of this name that calls the module.
    fn runs(&self, entry: &str) -> bool {
        let e = &self.setup.manifest.extends;
        e.actions.iter().chain(&e.menus).chain(&e.setup).any(|a| a.id == entry && a.run.call.is_some())
    }

    /// Whether the app can do what an action says.
    pub fn can(&self, a: &Action) -> bool {
        match a.kind.as_str() {
            "navigate" => self.reaches(&a.to),
            "native" => a.to == "settings" || (a.to == "moduleSettings" && (a.item.is_empty() || a.item == self.setup.manifest.id)),
            // One the app has no address or no player for is refused, like a server's own.
            "play" if !a.url.is_empty() => a.as_stream().is_some_and(|s| self.serves(&s.url)),
            "play" if a.item.is_empty() => a.params.text("module") == self.setup.manifest.id && self.opens_keys(),
            // Only an app the module's witty.json lists, with values that are safe to hand it.
            "launch" => witty_screens::launch::opens(a).is_some_and(|p| self.setup.manifest.launches.iter().any(|l| l.android == p)),
            "command" | "upload" => match command_module(&a.op) {
                "" => match a.op.as_str() {
                    "control.open" => matches!(a.params.text("control"), "jump" | "sort" | "filter"),
                    op => COMMANDS.contains(&op),
                },
                own::MODULE => true,
                m => m == self.setup.manifest.id && self.ui.command(&a.op).is_some(),
            },
            _ => true,
        }
    }

    fn cannot(&self, v: &Value) -> bool {
        let is = v.get("type").and_then(Value::as_str).is_some_and(|t| ACTIONS.contains(&t));
        is && serde_json::from_value::<Action>(v.clone()).is_ok_and(|a| !self.can(&a))
    }

    /// Takes out of a node's props what the app can't do. A list's entry goes with its action.
    fn props(&self, o: &mut Map<String, Value>) {
        o.retain(|_, v| !self.cannot(v));
        for v in o.values_mut() {
            self.value(v);
        }
    }

    fn value(&self, v: &mut Value) {
        match v {
            Value::Object(o) => self.props(o),
            Value::Array(l) => {
                l.retain(|e| !self.cannot(e) && !["action", "save"].iter().any(|k| e.get(k).is_some_and(|a| self.cannot(a))));
                l.iter_mut().for_each(|e| self.value(e));
            }
            _ => {}
        }
    }

    /// Takes out of a page what the app can't do.
    pub fn prune(&self, n: &mut Node) {
        let many = n.children.len();
        n.children.retain(|c| {
            let dead = c.action.as_deref().is_some_and(|a| !self.can(a));
            // A control that could never be kept isn't one.
            let kept = c.props.object("control").and_then(|c| c.get("save")).is_none_or(|s| !self.cannot(s));
            kept && !(dead && DOES.contains(&c.component.as_str()))
        });
        n.children.iter_mut().for_each(|c| self.prune(c));
        // What held only that goes too, unless there is more to come.
        n.children.retain(|c| !c.props.flag(EMPTIED, false));
        if n.action.as_deref().is_some_and(|a| !self.can(a)) {
            n.action = None;
        }
        self.props(&mut n.props);
        if many > 0 && n.children.is_empty() && n.props.object("more").is_none() {
            n.props.insert(EMPTIED.into(), true.into());
        } else {
            n.props.remove(EMPTIED);
        }
    }

    /// Takes out of a section that goes into a page what the app can't do. One with nothing left is empty.
    pub fn prune_section(&self, got: &mut SectionItems) {
        let mut n = Node {
            children: std::mem::take(&mut got.items),
            props: std::mem::take(&mut got.props),
            action: got.action.take(),
            ..Node::default()
        };
        if !got.next.is_empty() {
            n.props.insert("more".into(), json!({"url": got.next}));
        }
        self.prune(&mut n);
        if n.props.remove(EMPTIED).is_some() && got.replace {
            got.state = "empty".into();
        }
        n.props.remove("more");
        (got.items, got.props, got.action) = (n.children, n.props, n.action);
    }

    /// Takes out of the menu what leads nowhere.
    pub fn prune_menu(&self, m: &mut Menu) {
        m.items.retain(|e| e.kind != "native" && self.reaches(&e.route));
        for e in &mut m.items {
            if let Some(d) = &mut e.drawer {
                d.views.retain(|v| self.reaches(&v.route));
            }
            e.drawer.take_if(|d| d.views.is_empty());
        }
    }
}

/// Marks a node that lost everything in it, until the one around it has been looked at.
const EMPTIED: &str = "wittyappEmptied";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, Setup};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn app() -> (tempfile::TempDir, App) {
        let t = tempfile::tempdir().unwrap();
        let (dir, data) = (t.path().join("module"), t.path().join("data"));
        std::fs::create_dir_all(&dir).unwrap();
        let ui = json!({"sdui": 9, "module": "sample",
            "pages": [{"id": "sample", "kind": "custom", "title": "Sample", "sections": [{"id": "t", "component": "Text", "props": {"text": "Hello"}}]}],
            "commands": [{"op": "sample:keep", "label": "Keep it", "description": "Keeps it."}]});
        std::fs::write(dir.join("screens.json"), ui.to_string()).unwrap();
        let m = json!({"$schema": "https://witty.example/manifest.json", "id": "sample", "name": "Sample", "version": "1.0.0", "publisher": "Someone",
            "license": "MIT", "ui": {"documents": ["screens.json"]}});
        let setup = Setup::with(dir, serde_json::from_value(m).unwrap(), None, BTreeMap::new(), BTreeMap::new(), Some(data)).unwrap();
        (t, App::start(setup).unwrap())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_only_a_server_does_is_left_out() {
        let (_t, app) = app();
        let button = |id: &str, action: Value| json!({"type": "Button", "id": id, "props": {"label": id}, "action": action});
        let mut root: Node = serde_json::from_value(json!({"type": "Stack", "id": "root", "children": [
            button("page", json!({"type": "navigate", "to": "/page/sample"})),
            button("own", json!({"type": "command", "op": "sample:keep"})),
            button("settings", json!({"type": "native", "to": "settings"})),
            button("people", json!({"type": "native", "to": "users"})),
            button("other", json!({"type": "command", "op": "another:do"})),
            button("undeclared", json!({"type": "command", "op": "sample:nothing"})),
            button("queue", json!({"type": "command", "op": "queue.add"})),
            button("pause", json!({"type": "pause", "to": "list"})),
            button("elsewhere", json!({"type": "play", "url": "/api/v2/modules/another/1"})),
            button("no-player", json!({"type": "play", "params": {"module": "sample", "key": "station/7"}})),
            button("their-settings", json!({"type": "native", "to": "moduleSettings", "item": "another"})),
            button("nowhere", json!({"type": "navigate", "to": "/page/another"})),
            {"type": "List", "id": "list", "children": [
                {"type": "ListItem", "id": "cast", "props": {"title": "Cast"}, "action": {"type": "native", "to": "cast"}},
            ]},
            {"type": "DetailHeader", "id": "header", "props": {"title": "A", "actions": [
                {"id": "keep", "label": "Keep", "action": {"type": "command", "op": "sample:keep"}},
                {"id": "later", "label": "Later", "action": {"type": "command", "op": "watchLater.add"}},
            ]}},
        ]}))
        .unwrap();
        app.0.prune(&mut root);
        let left: Vec<&str> = root.children.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(left, ["page", "own", "settings", "pause", "header"], "and a list with nothing left in it goes too");
        assert_eq!(root.children[4].props["actions"].as_array().unwrap().len(), 1);
    }
}
