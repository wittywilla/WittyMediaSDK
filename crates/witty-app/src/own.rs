// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The app's own pages: the first run, its folders, the module's settings and what only a server does.
//! They are SDUI pages like the module's, drawn by the same renderer, so they look alike.

use crate::{
    config::Folder,
    core::{Core, ME, kind_name, number},
};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, path::Path, sync::Arc};
use witty_api::{Problem, host as api};
use witty_manifest::Run;
use witty_screens::{Action, Answer, Control, EnumOption, Item, Page, Props, PropsExt, Section};

/// The module the pages belong to, which is no module anyone can make: an ID of a module is the
/// name of its repository, and this one's is the SDK's.
pub const MODULE: &str = "wittyapp";

/// The sources of its rows.
pub const SOURCES: [&str; 9] = [
    "wittyapp.kinds",
    "wittyapp.setup",
    "wittyapp.folders",
    "wittyapp.folder",
    "wittyapp.add",
    "wittyapp.parts",
    "wittyapp.settings",
    "wittyapp.browse",
    "wittyapp.about",
];

/// Its commands.
pub const COMMANDS: [&str; 9] = ["start", "add", "remove", "look", "choose", "save", "run", "menu", "quit"];

/// Its places in the app beside `/page/{id}`.
pub const ROUTES: [(&str, &str); 1] = [("/view/{name}", "wittyapp-view")];

/// The page of the first run.
pub const WELCOME: &str = "wittyapp-welcome";
/// The settings.
pub const SETTINGS: &str = "wittyapp-settings";
/// What is said in place of something only a server has.
pub const MISSING: &str = "wittyapp-missing";

fn props(v: Value) -> Props {
    match v {
        Value::Object(m) => m,
        _ => Props::new(),
    }
}

fn section(id: &str, component: &str, p: Value) -> Section {
    Section { id: id.into(), component: component.into(), props: props(p), ..Section::default() }
}

fn list(id: &str, title: &str, source: Value) -> Section {
    Section { source: props(source), ..section(id, "List", if title.is_empty() { json!({}) } else { json!({"title": title}) }) }
}

fn text(id: &str, words: &str) -> Section {
    section(id, "Text", json!({"text": words, "format": "plain"}))
}

/// An address inside the app, with what goes in its query.
pub fn address(path: &str, query: &[(&str, &str)]) -> String {
    let q: Vec<String> = query.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", witty_api::rt::escape(v))).collect();
    if q.is_empty() { path.to_owned() } else { format!("{path}{}{}", if path.contains('?') { '&' } else { '?' }, q.join("&")) }
}

fn layer(to: String) -> Action {
    Action { present: "layer".into(), ..Action::navigate(to) }
}

/// What picking one of the manifest's entries does: its page, its view, or a call the app makes.
/// `on` is what it is for (`item`, `library`, or nothing) and `id` which one.
pub fn runs(run: &Run, entry: &str, on: &str, id: &str, confirm: &str) -> Action {
    let to = match (&run.page, &run.view) {
        (Some(p), _) => Some(address(&format!("/page/{p}"), &[(on, id)])),
        (_, Some(v)) => Some(address(&format!("/view/{v}"), &[(on, id)])),
        _ => None,
    };
    let mut a = to.map_or_else(|| Action::command("wittyapp:run", id).with("entry", entry).with("on", on), Action::navigate);
    a.confirm = confirm.into();
    a
}

/// One page of the module's settings: its groups, and the settings of each.
#[derive(Debug, Clone, Default)]
struct Part {
    id: String,
    title: String,
    notes: Vec<(String, String)>,
    groups: Vec<(String, Vec<String>)>,
}

/// The module's settings schema.
fn schema(core: &Core) -> Map<String, Value> {
    let m = &core.setup.manifest;
    if m.settings.is_empty() {
        return Map::new();
    }
    let text = std::fs::read(core.setup.dir.join(&m.settings)).unwrap_or_default();
    serde_json::from_slice::<Value>(&text).ok().and_then(|v| v["properties"].as_object().cloned()).unwrap_or_default()
}

fn parts(core: &Core) -> Vec<Part> {
    let pages = &core.setup.manifest.settings_pages;
    let mut out: Vec<Part> = pages
        .iter()
        .map(|p| Part {
            id: p.id.clone(),
            title: p.title.clone(),
            notes: p.notes.iter().map(|n| (n.label.clone(), n.text.clone())).collect(),
            groups: vec![],
        })
        .collect();
    if out.is_empty() {
        out.push(Part { id: "general".into(), title: core.name.clone(), ..Part::default() });
    }
    for (name, p) in &schema(core) {
        let page = p["x-witty-page"].as_str().unwrap_or_default();
        let at = out.iter().position(|x| x.id == page).unwrap_or(0);
        let group = p["x-witty-group"].as_str().unwrap_or_default();
        let groups = &mut out[at].groups;
        match groups.iter_mut().find(|(g, _)| g == group) {
            Some((_, names)) => names.push(name.clone()),
            None => groups.push((group.to_owned(), vec![name.clone()])),
        }
    }
    let hidden = |id: &str| pages.iter().any(|p| p.id == id && p.hidden);
    out.retain(|p| !p.groups.is_empty() && !hidden(&p.id));
    out
}

/// One of the app's pages.
pub fn page(core: &Core, id: &str, params: &BTreeMap<String, String>) -> Option<Page> {
    let given = |k: &str| params.get(k).map_or("", String::as_str);
    let m = &core.setup.manifest;
    let scans = !core.kinds().is_empty();
    let (title, sections) = match id {
        WELCOME => {
            let mut s = vec![text(
                "lead",
                &format!(
                    "Choose the folders {} reads. It reads them where they are, and never moves or changes a file on its own.",
                    core.name
                ),
            )];
            if !m.summary.is_empty() {
                s.insert(0, text("summary", &m.summary));
            }
            s.push(list("kinds", "Your folders", json!({"type": "wittyapp.kinds"})));
            if !m.extends.setup.is_empty() {
                s.push(list("setup", "Set up", json!({"type": "wittyapp.setup"})));
            }
            let label = if core.config().folders.is_empty() { "Skip for now".to_owned() } else { format!("Go to {}", core.name) };
            s.push(section("start", "Button", json!({"label": label, "op": "wittyapp:start", "variant": "primary"})));
            (format!("Welcome to {}", core.name), s)
        }
        SETTINGS => {
            let mut s = Vec::new();
            if scans {
                s.push(list("folders", "Folders", json!({"type": "wittyapp.folders"})));
            }
            if !parts(core).is_empty() {
                s.push(list("parts", "Settings", json!({"type": "wittyapp.parts"})));
            }
            if !m.extends.setup.is_empty() {
                s.push(list("setup", "Set up", json!({"type": "wittyapp.setup"})));
            }
            s.push(list("app", "This app", json!({"type": "wittyapp.about", "part": "app"})));
            ("Settings".to_owned(), s)
        }
        "wittyapp-part" => {
            let part = parts(core).into_iter().find(|p| p.id == given("part"))?;
            let mut s: Vec<Section> = Vec::new();
            for (i, (label, words)) in part.notes.iter().enumerate() {
                s.push(section(&format!("note{i}"), "Notice", json!({"tone": "info", "title": label, "text": words})));
            }
            let groups = part.groups.iter().enumerate();
            let children = groups
                .map(|(i, (title, _))| list(&format!("group{i}"), title, json!({"type": "wittyapp.settings", "part": part.id, "group": i})))
                .collect();
            let form = section("form", "Form", json!({"submitLabel": "Save", "op": "wittyapp:save", "params": {"part": part.id}}));
            s.push(Section { children, ..form });
            (part.title, s)
        }
        "wittyapp-add" => {
            let form = section("form", "Form", json!({"submitLabel": "Add folder", "cancelLabel": "Cancel", "op": "wittyapp:add"}));
            let rows = list("rows", "", json!({"type": "wittyapp.add", "kind": given("kind")}));
            ("Add a folder".to_owned(), vec![Section { children: vec![rows], ..form }])
        }
        "wittyapp-folder" => {
            let f = core
                .config()
                .folders
                .into_iter()
                .find(|f| number(&witty_host::folder_library_id(&f.path)).to_string() == given("library"))?;
            (f.name, vec![list("rows", "", json!({"type": "wittyapp.folder", "library": given("library")}))])
        }
        "wittyapp-browse" => {
            let mut s = Vec::new();
            if given("path").is_empty() {
                s.push(text("lead", "Open a place, and then the folder you want."));
            } else {
                s.push(text("lead", given("path")));
                let chosen = json!({"label": "Choose this folder", "op": "wittyapp:choose", "variant": "primary", "params": {"path": given("path"), "name": given("name")}});
                s.push(section("choose", "Button", chosen));
            }
            s.push(list("rows", "", json!({"type": "wittyapp.browse"})));
            ("Choose a folder".to_owned(), s)
        }
        "wittyapp-about" => {
            let said = format!(
                "{} runs here on its own, without WittyMediaServer. These parts of it need a server, and aren't in the app.",
                core.name
            );
            let s = vec![
                list("facts", "", json!({"type": "wittyapp.about", "part": "facts"})),
                section("title", "Text", json!({"text": "What needs a server", "format": "plain", "role": "heading"})),
                text("lead", &said),
                list("needs", "", json!({"type": "wittyapp.about", "part": "needs"})),
            ];
            (format!("About {}", core.name), s)
        }
        MISSING => {
            let why = if given("why").is_empty() { "This page is one of a server's." } else { given("why") };
            let notice = json!({"tone": "info", "title": "Not in this app", "text": why, "buttonLabel": "What needs a server", "to": "/page/wittyapp-about"});
            ("Not in this app".to_owned(), vec![section("notice", "Notice", notice)])
        }
        _ => return None,
    };
    Some(Page { id: id.into(), kind: "custom".into(), title, icon: "settings".into(), sections, ..Page::default() })
}

fn row(id: &str, title: &str, subtitle: &str) -> Item {
    Item { id: id.into(), kind: "view".into(), title: title.into(), subtitle: subtitle.into(), ..Item::default() }
}

/// The rows of one of the app's sources.
pub async fn rows(core: &Arc<Core>, kind: &str, source: &Props, params: &BTreeMap<String, String>) -> Result<Vec<Item>, String> {
    let given = |k: &str| params.get(k).map_or("", String::as_str);
    let m = &core.setup.manifest;
    Ok(match kind {
        "wittyapp.kinds" => {
            let folders = core.config().folders;
            let one = |k: &String| {
                let mine: Vec<&str> = folders.iter().filter(|f| f.kind == *k).map(|f| f.name.as_str()).collect();
                let has = if mine.is_empty() { "No folder yet".to_owned() } else { mine.join(", ") };
                Item {
                    icon: witty_screens::library_icon(k).into(),
                    trailing: "Add a folder".into(),
                    action: Some(layer(address("/page/wittyapp-add", &[("kind", k)]))),
                    ..row(k, &kind_name(m, k), &has)
                }
            };
            core.kinds().iter().map(one).collect()
        }
        "wittyapp.setup" => {
            let one = |s: &witty_manifest::Contribution| Item {
                icon: "settings".into(),
                action: Some(runs(&s.run, &s.id, "", "", "")),
                ..row(&s.id, &s.label, &s.later)
            };
            m.extends.setup.iter().map(one).collect()
        }
        "wittyapp.folders" => {
            let mut out = Vec::new();
            for f in core.config().folders {
                let id = witty_host::folder_library_id(&f.path);
                let n = number(&id).to_string();
                let trailing = match (core.scan(&id), f.path.is_dir()) {
                    (Some(p), _) => format!("Reading, {} files", p.done),
                    (None, false) => "Not found".into(),
                    (None, true) => core.library(&n).await.map(|l| format!("{} items", l.item_count)).unwrap_or_default(),
                };
                out.push(Item {
                    icon: witty_screens::library_icon(&f.kind).into(),
                    trailing,
                    action: Some(Action::navigate(address("/page/wittyapp-folder", &[("library", &n)]))),
                    ..row(&n, &f.name, &f.path.display().to_string())
                });
            }
            out.push(Item { icon: "plus".into(), action: Some(layer("/page/wittyapp-add".into())), ..row("add", "Add a folder", "") });
            out
        }
        "wittyapp.folder" => {
            let n = source.id("library");
            let found = core.config().folders.into_iter().find(|f| number(&witty_host::folder_library_id(&f.path)).to_string() == n);
            let f: Folder = found.ok_or("That folder isn't in the app any more.")?;
            let there = f.path.is_dir();
            let mut out = vec![Item { icon: "folder".into(), ..row("path", &f.path.display().to_string(), &kind_name(m, &f.kind)) }];
            if there {
                let how = core.scan(&witty_host::folder_library_id(&f.path)).map(|p| format!("Reading now: {} files", p.done));
                let how = how.unwrap_or_else(|| "The app sees changes on its own. This looks at everything again.".into());
                out.push(Item {
                    icon: "history".into(),
                    action: Some(Action::command("library.rescan", n.clone())),
                    ..row("scan", "Read it again", &how)
                });
            } else {
                out.push(Item {
                    icon: "warning".into(),
                    ..row("gone", "It can't be found", "Plug in its drive, and start the app again.")
                });
            }
            let mut remove = Action::command("wittyapp:remove", n);
            remove.confirm = format!("Remove {} from the app? The files in it stay where they are.", f.name);
            out.push(Item {
                icon: "close".into(),
                action: Some(remove),
                ..row("remove", "Remove it from the app", "The files in it stay.")
            });
            out
        }
        "wittyapp.add" => {
            let kinds = core.kinds();
            let first =
                Some(source.text("kind")).filter(|k| kinds.iter().any(|x| x == k)).unwrap_or(kinds.first().map_or("", String::as_str));
            let mut out = Vec::new();
            if kinds.len() > 1 {
                let options = Core::options(kinds.iter().map(|k| (k.clone(), kind_name(m, k))));
                let c = Control { kind: "select".into(), name: "kind".into(), value: Some(first.into()), options, ..Control::default() };
                out.push(Item { control: Some(c), ..row("kind", "What is in it", "") });
            }
            let browse = layer(address("/page/wittyapp-browse", &[("name", "path")]));
            let path = Control {
                kind: "path".into(),
                name: "path".into(),
                pick: "folder".into(),
                required: true,
                browse: Some(browse),
                placeholder: "Choose a folder".into(),
                ..Control::default()
            };
            out.push(Item { control: Some(path), ..row("path", "Folder", "") });
            let name = Control {
                kind: "field".into(),
                name: "name".into(),
                input: "text".into(),
                max_length: 60,
                placeholder: "The folder's own name".into(),
                ..Control::default()
            };
            out.push(Item { control: Some(name), ..row("name", "What to call it", "") });
            out
        }
        "wittyapp.parts" => parts(core)
            .iter()
            .map(|p| Item {
                icon: "settings".into(),
                action: Some(Action::navigate(address("/page/wittyapp-part", &[("part", &p.id)]))),
                ..row(&p.id, &p.title, "")
            })
            .collect(),
        "wittyapp.settings" => settings_rows(core, source).await,
        "wittyapp.browse" => browse(core, given("path"), given("name")).await?,
        "wittyapp.about" => about(core, source.text("part")),
        _ => Vec::new(),
    })
}

/// The folders of a place of this computer, or the places there are.
async fn browse(core: &Core, path: &str, name: &str) -> Result<Vec<Item>, String> {
    let to = |p: &str| Action {
        present: "replace".into(),
        ..Action::navigate(address("/page/wittyapp-browse", &[("path", p), ("name", name)]))
    };
    let folder = |id: &str, title: &str, sub: &str, icon: &str| Item { icon: icon.into(), action: Some(to(id)), ..row(id, title, sub) };
    if path.is_empty() {
        let p = core.client().list_places().await.map_err(|p| p.detail)?;
        let named = p.folders.iter().map(|f| folder(&f.path, &f.name, &f.path, "folder"));
        return Ok(named
            .chain(p.drives.iter().map(|d| folder(&d.path, if d.label.is_empty() { &d.path } else { &d.label }, &d.path, "disc")))
            .collect());
    }
    let f = core.client().list_folder(&api::ListFolderParams { path: path.into(), ..Default::default() }).await.map_err(|p| p.detail)?;
    let mut out = Vec::new();
    match Path::new(&f.path).parent() {
        Some(up) => out.push(folder(&up.display().to_string(), "Up", &up.display().to_string(), "folder")),
        None => out.push(folder("", "Other places", "", "folder")),
    }
    out.extend(f.entries.iter().filter(|e| e.dir && !e.hidden).map(|e| folder(&e.path, &e.name, "", "folder")));
    if f.more {
        out.push(row("more", "There are more folders here than fit", "Type the folder's path instead."));
    }
    Ok(out)
}

fn about(core: &Core, part: &str) -> Vec<Item> {
    let m = &core.setup.manifest;
    match part {
        "app" => {
            let options =
                vec![("system".to_owned(), "As the system".to_owned()), ("light".into(), "Light".into()), ("dark".into(), "Dark".into())];
            let look = core.config().look;
            let c = Control {
                kind: "select".into(),
                name: "look".into(),
                value: Some(if look.is_empty() { "system" } else { look.as_str() }.into()),
                options: Core::options(options),
                save: Some(Action::command("wittyapp:look", "")),
                ..Control::default()
            };
            let mut out = vec![
                Item { control: Some(c), icon: "sparkles".into(), ..row("look", "Colours", "") },
                Item {
                    icon: "info".into(),
                    action: Some(Action::navigate("/page/wittyapp-about")),
                    ..row("about", &format!("About {}", core.name), "Its version, and what needs a server")
                },
            ];
            if let Some(o) = crate::Offer::of(&core.setup) {
                let there = o.there();
                let (title, why) = if there {
                    ("Take it out of your menu", "The app stays where it is")
                } else {
                    ("Add it to your menu", "And to the programs offered for its files")
                };
                out.push(Item {
                    icon: if there { "close" } else { "plus" }.into(),
                    action: Some(Action::command("wittyapp:menu", if there { "remove" } else { "add" })),
                    ..row("menu", title, why)
                });
            }
            out.push(Item {
                icon: "close".into(),
                action: Some(Action::command("wittyapp:quit", "")),
                ..row("quit", &format!("Quit {}", core.name), "It stops, and so does what it runs")
            });
            out
        }
        "facts" => {
            let mut out = vec![
                row("version", "Version", ""),
                row("publisher", "Made by", ""),
                row("licence", "Licence", ""),
                row("data", "The app's own files", &core.setup.data.display().to_string()),
            ];
            for (r, t) in out.iter_mut().zip([&m.version, &m.publisher, &m.license]) {
                r.trailing.clone_from(t);
            }
            if m.homepage.starts_with("https://") {
                out.push(Item {
                    icon: "globe".into(),
                    action: Some(Action { kind: "external".into(), url: m.homepage.clone(), ..Action::default() }),
                    ..row("home", "Its page on the web", &m.homepage)
                });
            }
            out
        }
        _ => needs(core).into_iter().enumerate().map(|(i, (title, why))| row(&format!("need{i}"), &title, &why)).collect(),
    }
}

/// What the module needs a server for, which the app doesn't have: worked out from its manifest.
pub fn needs(core: &Core) -> Vec<(String, String)> {
    let m = &core.setup.manifest;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |title: &str, why: &str| out.push((title.into(), why.into()));
    let has = |c: &str| m.permission(c).is_some();
    if has("transcode") {
        add("Converting media", "A file plays as it is, when this computer's web view can play it. A server converts the others.");
    }
    if has("stats.read") {
        add("A server's statistics", "They are about what everyone on a server watches.");
    }
    if has("users.read") {
        add("Other people", "The app is yours alone. Profiles, limits for children and sharing are a server's.");
    }
    if has("sessions") {
        add("What is playing elsewhere", "The app knows only what plays in it.");
    }
    if has("notify") {
        add("Notifications on your phone", "The app shows them itself while it is open, and sends them nowhere.");
    }
    if has("audit") {
        add("A record of what administrators do", "There is only you.");
    }
    for u in &m.uses {
        let how = if u.optional {
            "Another module of a server provides it. The app does without."
        } else {
            "Another module of a server provides it, and parts of the app don't work without."
        };
        add(&u.name, how);
    }
    for name in m.requires.keys() {
        add(&format!("The module {name}"), "It works with this one on a server.");
    }
    add("Your other devices", "Playing on a television, casting and reaching your files from elsewhere need a server.");
    out
}

/// The rows of one group of the module's settings.
async fn settings_rows(core: &Core, source: &Props) -> Vec<Item> {
    let part = parts(core).into_iter().find(|p| p.id == source.text("part"));
    let Some((_, names)) = part.and_then(|p| p.groups.into_iter().nth(usize::try_from(source.int("group", 0)).unwrap_or_default())) else {
        return Vec::new();
    };
    let (all, mine, theirs) = (core.host.settings(), core.host.person_settings(ME), core.host.person_setting_names());
    let secrets = core.config().secrets;
    let schema = schema(core);
    let mut out = Vec::new();
    for name in names {
        let p = &schema[name.as_str()];
        let value = if theirs.contains(&name) { mine.get(&name) } else { all.get(&name) };
        let value = value.cloned().or_else(|| p.get("default").cloned()).unwrap_or(Value::Null);
        let mut c = control(&name, p, &value);
        c.has_value = c.kind == "secret" && secrets.contains(&name);
        if p["format"] == "library" {
            let any = [(String::new(), "None".to_owned())];
            c.options = Core::options(any.into_iter().chain(core.libraries().await.into_iter().map(|l| (l.id, l.name))));
        }
        out.push(Item {
            control: Some(c),
            ..row(&name, p["title"].as_str().unwrap_or(&name), p["description"].as_str().unwrap_or_default())
        });
    }
    out
}

fn is_secret(p: &Value) -> bool {
    p["x-witty-secret"] == true || p["writeOnly"] == true
}

/// The choices of a setting: its enum with its labels, or its oneOf of constants.
fn choices(p: &Value) -> Vec<EnumOption> {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    if let Some(all) = p["enum"].as_array() {
        let labels = &p["x-witty-enum-labels"];
        let label = |i: usize, v: &Value| {
            labels.get(i).or_else(|| labels.get(text(v))).and_then(Value::as_str).map_or_else(|| text(v), str::to_owned)
        };
        return Core::options(all.iter().enumerate().map(|(i, v)| (text(v), label(i, v))));
    }
    let all = p["oneOf"].as_array().into_iter().flatten().filter(|o| o.get("const").is_some());
    Core::options(all.map(|o| (text(&o["const"]), o["title"].as_str().map_or_else(|| text(&o["const"]), str::to_owned))))
}

/// The control of a setting. A list is a text with one on each line, and a table one with `name = value`
/// on each.
fn control(name: &str, p: &Value, value: &Value) -> Control {
    let mut c = Control { name: name.into(), value: Some(value.clone()), ..Control::default() };
    let options = choices(p);
    let whole = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    match p["type"].as_str().unwrap_or_default() {
        _ if is_secret(p) => (c.kind, c.input, c.value) = ("secret".into(), "password".into(), None),
        _ if !options.is_empty() => (c.kind, c.options, c.value) = ("select".into(), options, Some(whole(value).into())),
        "boolean" => c.kind = "switch".into(),
        k @ ("integer" | "number") => {
            (c.kind, c.input) = ("field".into(), "number".into());
            (c.min, c.max) = (p["minimum"].as_f64(), p["maximum"].as_f64());
            c.step = p["multipleOf"].as_f64().unwrap_or(if k == "integer" { 1.0 } else { 0.0 });
            c.unit = p["x-witty-unit"].as_str().unwrap_or_default().into();
        }
        "array" => {
            let lines: Vec<String> = value.as_array().into_iter().flatten().map(whole).collect();
            (c.kind, c.input, c.multiline, c.value) = ("field".into(), "text".into(), true, Some(lines.join("\n").into()));
            c.placeholder = "One on each line".into();
        }
        "object" => {
            let lines: Vec<String> = value.as_object().into_iter().flatten().map(|(k, v)| format!("{k} = {}", whole(v))).collect();
            (c.kind, c.input, c.multiline, c.value) = ("field".into(), "text".into(), true, Some(lines.join("\n").into()));
            c.placeholder = "name = value, one on each line".into();
        }
        _ if p["format"] == "library" => c.kind = "select".into(),
        _ if p["format"] == "folder" => {
            (c.kind, c.pick) = ("path".into(), "folder".into());
            c.browse = Some(layer(address("/page/wittyapp-browse", &[("name", name), ("path", value.as_str().unwrap_or_default())])));
        }
        _ => {
            (c.kind, c.input) = ("field".into(), if p["format"] == "uri" { "url" } else { "text" }.into());
            c.max_length = p["maxLength"].as_i64().unwrap_or_default();
            c.min_length = p["minLength"].as_i64().unwrap_or_default();
            c.multiline = c.max_length > 400;
            c.pattern = p["pattern"].as_str().unwrap_or_default().into();
        }
    }
    c
}

/// What someone typed, as the setting keeps it. `Err` says why it can't be.
fn typed(p: &Value, v: &Value) -> Result<Value, String> {
    let text = v.as_str().unwrap_or_default().trim();
    let plain = |s: &str, of: &Value| match of["type"].as_str() {
        Some("boolean") => s.parse::<bool>().map(Value::from).map_err(|_| format!("{s:?} is neither true nor false")),
        Some("integer") => s.parse::<i64>().map(Value::from).map_err(|_| format!("{s:?} isn't a whole number")),
        Some("number") => s.replace(',', ".").parse::<f64>().map(Value::from).map_err(|_| format!("{s:?} isn't a number")),
        _ => Ok(Value::from(s)),
    };
    // One of a list of choices goes back as what it was, which may be a number.
    let all = p["enum"].as_array().cloned().unwrap_or_default();
    let consts = p["oneOf"].as_array().into_iter().flatten().filter_map(|o| o.get("const").cloned());
    if let Some(known) = all.into_iter().chain(consts).find(|k| k == v || k.to_string() == text) {
        return Ok(known);
    }
    match p["type"].as_str() {
        Some("integer" | "number") if v.is_string() => plain(text, p),
        // A page's number may have come as 5.0.
        Some("integer") => {
            v.as_f64().filter(|n| n.fract() == 0.0).map(|n| Value::from(n as i64)).ok_or_else(|| "Give a whole number.".to_owned())
        }
        Some("array") => text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| plain(l, &p["items"]))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::from),
        Some("object") => {
            let mut out = Map::new();
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let (k, s) = l.split_once('=').ok_or_else(|| format!("{l:?} has no = in it"))?;
                let own = &p["properties"][k.trim()];
                out.insert(k.trim().into(), plain(s.trim(), if own.is_null() { &p["additionalProperties"] } else { own })?);
            }
            Ok(Value::Object(out))
        }
        _ => Ok(v.clone()),
    }
}

/// Keeps what a settings page was given: what is the person's as theirs, the rest as the
/// administrator's, and a secret as a secret.
fn save(core: &Core, part: &str, values: &Props) -> Result<Answer, Problem> {
    let schema = schema(core);
    let allowed: Vec<String> =
        parts(core).into_iter().filter(|p| p.id == part).flat_map(|p| p.groups).flat_map(|(_, names)| names).collect();
    let theirs = core.host.person_setting_names();
    let (mut mine, mut all, mut secrets, mut errors) = (BTreeMap::new(), BTreeMap::new(), Vec::new(), BTreeMap::new());
    for (name, v) in values.iter().filter(|(k, _)| allowed.contains(k)) {
        let p = &schema[name.as_str()];
        if is_secret(p) {
            if let Some(s) = v.as_str().filter(|s| !s.is_empty()) {
                secrets.push((name.clone(), s.to_owned()));
            }
            continue;
        }
        match typed(p, v) {
            Ok(v) if theirs.contains(name) => drop(mine.insert(name.clone(), v)),
            Ok(v) => drop(all.insert(name.clone(), v)),
            Err(why) => drop(errors.insert(name.clone(), why)),
        }
    }
    if !errors.is_empty() {
        return Ok(Answer::errors(errors));
    }
    // A refusal names the setting it is about, and the page shows it there.
    let refused = |p: Problem| {
        let at = allowed.iter().find(|n| p.detail.contains(&format!("/{n}")) || p.detail.starts_with(n.as_str())).cloned();
        match at {
            Some(name) if p.status == 400 => Ok(Answer::errors([(name, p.detail)])),
            _ => Err(p),
        }
    };
    if !all.is_empty()
        && let Err(p) = core.host.set_settings(all)
    {
        return refused(p);
    }
    if !mine.is_empty()
        && let Err(p) = core.host.set_person_settings(ME, mine)
    {
        return refused(p);
    }
    for (name, value) in &secrets {
        core.host.set_secret(name, value)?;
    }
    if !secrets.is_empty() {
        core.change(|c| c.secrets.extend(secrets.into_iter().map(|(n, _)| n))).map_err(kept)?;
    }
    core.say(json!({"type": "settings"}));
    Ok(Answer::refresh().with_message("Saved", "success"))
}

fn kept(why: String) -> Problem {
    Problem::new(500, "WM3004", "It couldn't be kept", why)
}

/// Runs one of the app's own commands.
pub async fn command(core: &Arc<Core>, name: &str, item: &str, params: &Props) -> Result<Answer, Problem> {
    let none = Props::new();
    let values = params.object("values").unwrap_or(&none);
    match name {
        "start" => {
            core.change(|c| c.welcomed = true).map_err(kept)?;
            Ok(Answer::go(Action { present: "replace".into(), ..Action::navigate("/") }))
        }
        "add" => {
            let kind =
                Some(values.text("kind")).filter(|k| !k.is_empty()).unwrap_or(core.kinds().first().map_or("", String::as_str)).to_owned();
            if !core.kinds().contains(&kind) {
                return Ok(Answer::errors([("kind", "Choose what is in the folder.")]));
            }
            match core.config().check(values.text("name"), &kind, values.text("path")) {
                Ok(f) => {
                    let said = format!("{} is being read. You can go on while it is.", f.name);
                    core.add_folder(f).map_err(kept)?;
                    Ok(Answer::refresh().with_close().with_message(said, "success"))
                }
                Err(why) => Ok(Answer::errors([("path", why)])),
            }
        }
        "remove" => {
            let f = core.config().folders.into_iter().find(|f| number(&witty_host::folder_library_id(&f.path)).to_string() == item);
            let Some(f) = f else { return Ok(Answer::refresh()) };
            core.remove_folder(&f.path).map_err(kept)?;
            Ok(Answer::go(Action { present: "replace".into(), ..Action::navigate("/settings") })
                .with_message(format!("{} is out of the app. Its files are where they were.", f.name), "success"))
        }
        "look" => {
            let look = Some(params.text("value")).filter(|l| matches!(*l, "light" | "dark")).unwrap_or_default().to_owned();
            core.change(|c| c.look.clone_from(&look)).map_err(kept)?;
            core.say(json!({"type": "look", "look": look}));
            Ok(Answer::default())
        }
        "menu" => {
            let Some(o) = crate::Offer::of(&core.setup) else { return Ok(Answer::refresh()) };
            let (done, said) = if item == "add" { (o.add(), "It is in your menu") } else { (o.remove(), "It is out of your menu") };
            done.map_err(|e| kept(format!("your menu couldn't be changed: {e}")))?;
            Ok(Answer::refresh().with_message(said, "success"))
        }
        "quit" => {
            core.say(json!({"type": "quit", "asked": true}));
            Ok(Answer::default())
        }
        "choose" => Ok(Answer::close().with_set(params.text("name"), params.text("path"))),
        "save" => save(core, params.text("part"), values),
        "run" => run(core, params.text("entry"), params.text("on"), item).await,
        _ => Err(Problem::new(404, "WM4001", "It isn't there", format!("the app has no command {name}"))),
    }
}

/// Calls the operation of one of the manifest's entries, for an item or a library.
async fn run(core: &Core, entry: &str, on: &str, id: &str) -> Result<Answer, Problem> {
    let e = &core.setup.manifest.extends;
    let found = e.actions.iter().chain(&e.menus).chain(&e.setup).find(|a| a.id == entry);
    let call = found
        .and_then(|a| a.run.call.clone())
        .ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("the module has no entry {entry}")))?;
    let mut params = BTreeMap::new();
    if !on.is_empty() {
        params.insert(on.to_owned(), Value::from(id));
        core.real(&mut params).await;
    }
    let op = core
        .host
        .routes()
        .and_then(|r| r.named(&call))
        .ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", call.clone()))?;
    let request = crate::act::Request { method: op.method.clone(), path: op.path.clone(), body: Value::Null };
    crate::act::ask(core, request, &params.into_iter().collect()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_goes_out_as_a_control_and_comes_back_as_what_it_was() {
        let list = json!({"type": "array", "items": {"type": "string"}});
        assert_eq!(control("a", &list, &json!(["x", "y"])).value, Some("x\ny".into()));
        assert_eq!(typed(&list, &json!(" x \n\ny")), Ok(json!(["x", "y"])));
        let table = json!({"type": "object", "additionalProperties": {"type": "boolean"}});
        assert_eq!(typed(&table, &json!("a = true\nb=false")), Ok(json!({"a": true, "b": false})));
        assert!(typed(&table, &json!("a")).is_err() && typed(&table, &json!("a=perhaps")).is_err());
        let count = json!({"type": "integer"});
        assert_eq!((typed(&count, &json!(5.0)), typed(&count, &json!("7"))), (Ok(json!(5)), Ok(json!(7))));
        assert!(typed(&count, &json!(5.5)).is_err());
        let pick = json!({"type": "integer", "enum": [1, 2]});
        assert_eq!(typed(&pick, &json!("2")), Ok(json!(2)), "a choice keeps its type");
    }

    #[test]
    fn a_secret_never_goes_to_the_page() {
        for p in [json!({"type": "string", "x-witty-secret": true}), json!({"type": "string", "writeOnly": true})] {
            let c = control("key", &p, &json!("hunter2"));
            assert_eq!((c.kind.as_str(), c.value), ("secret", None));
        }
    }

    #[test]
    fn an_entry_opens_its_page_or_view_with_what_it_is_for() {
        let page = Run { page: Some("m-play".into()), ..Run::default() };
        assert_eq!(runs(&page, "p", "item", "a b", "").to, "/page/m-play?item=a%20b");
        let call = Run { call: Some("go".into()), ..Run::default() };
        let a = runs(&call, "go", "library", "7", "Sure?");
        assert_eq!((a.op.as_str(), a.item.as_str(), a.confirm.as_str()), ("wittyapp:run", "7", "Sure?"));
    }
}
