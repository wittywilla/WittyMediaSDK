// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is generated from the Rust types and the catalogue: the JSON Schemas, the TypeScript
//! types of the web app, and the reference pages. Nothing here is written by hand twice.

use schemars::{JsonSchema, generate::SchemaSettings};
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, fmt::Write, io, path::Path, sync::LazyLock};
use witty_screens::{
    Document, MUSIC_CHOICES, ModuleUi, PLAYER_CHOICES, Page, Settings, VERSION,
    catalogue::{Catalogue, ComponentSpec, PropSpec, catalogue},
    to_readable,
};

/// Where the schemas are published.
pub const SCHEMAS: &str = "https://schemas.wittymediaserver.com/sdui/9/";

/// Everything that is generated, as its path in the repository and its text.
pub fn files() -> Vec<(String, String)> {
    let at = format!("schemas/sdui/{VERSION}");
    let mut out: Vec<(String, String)> = schemas().iter().map(|(name, s)| (format!("{at}/{name}.json"), to_readable(s))).collect();
    out.push((format!("{at}/text.json"), to_readable(&crate::text::texts())));
    out.push(("bindings/typescript/screens.ts".into(), typescript()));
    out.push(("crates/witty-screens-assets/src/cases.rs".into(), cases_list()));
    out.extend(crate::reference::pages().into_iter().map(|(name, text)| (format!("docs/screens/reference/{name}"), text)));
    out
}

/// The files that aren't as they are generated, or with `write`, brings them up to date.
pub fn sync(root: &Path, write: bool) -> io::Result<Vec<String>> {
    let mut stale = Vec::new();
    for (path, text) in files() {
        let at = root.join(&path);
        // Windows may check text out with its own line ends.
        if std::fs::read_to_string(&at).is_ok_and(|now| now.replace("\r\n", "\n") == text) {
            continue;
        }
        if write {
            std::fs::create_dir_all(at.parent().unwrap_or(root))?;
            std::fs::write(&at, text)?;
        }
        stale.push(path);
    }
    Ok(stale)
}

/// The published schemas: document, page, module-ui, settings, summary and catalogue.
pub fn schemas() -> &'static [(&'static str, Value)] {
    static ALL: LazyLock<Vec<(&str, Value)>> = LazyLock::new(|| {
        vec![
            ("document", schema::<Document>("document", "A page as a server sends it to an app")),
            ("page", schema::<Page>("page", "A page as people write it")),
            ("module-ui", schema::<ModuleUi>("module-ui", "A module's screens file")),
            ("settings", settings()),
            ("summary", summary()),
            ("catalogue", schema::<Catalogue>("catalogue", "Everything there is to make pages with")),
            ("answer", schema::<witty_screens::Answer>("answer", "What a command answers an app")),
            ("theme", theme()),
        ]
    });
    &ALL
}

/// A theme file: the `theme.json` of a theme's package, in the shape the built-in themes are
/// written in. The patterns and ranges are the ones its check holds it to.
fn theme() -> Value {
    let mut v =
        schema::<witty_screens::themes::ThemeFile>("theme", "A theme: its seed colours, what it sets itself and what else it changes");
    let seed = json!({"type": "string", "pattern": "^#[0-9a-fA-F]{6}$"});
    for name in witty_screens::themes::Seeds::NAMES {
        let at = &mut v["$defs"]["Seeds"]["properties"][name];
        let about = at.get("description").cloned();
        *at = seed.clone();
        if let Some(d) = about {
            at["description"] = d;
        }
    }
    v["properties"]["id"]["pattern"] = "^[a-z0-9][a-z0-9._-]{0,63}$".into();
    v["properties"]["name"]["maxLength"] = 80.into();
    v["properties"]["name"]["minLength"] = 1.into();
    v["properties"]["description"]["maxLength"] = 400.into();
    v["properties"]["author"]["maxLength"] = 80.into();
    v["properties"]["version"]["maxLength"] = 32.into();
    v["properties"]["radius"]["minimum"] = 0.into();
    v["properties"]["radius"]["maximum"] = 48.into();
    v["properties"]["overrides"]["maxProperties"] = witty_screens::themes::MAX_OVERRIDES.into();
    v["properties"]["overrides"]["propertyNames"] = json!({"enum": witty_screens::themes::colour_tokens()});
    v["properties"]["shape"]["propertyNames"] = json!({"enum": witty_screens::themes::Shape::PARTS});
    v
}

/// What a store shows about a module's screens, with the limits a summary keeps.
fn summary() -> Value {
    use witty_screens::{SUMMARY_LABEL, SUMMARY_NAVIGATION, SUMMARY_PAGES, SUMMARY_PRESETS, SUMMARY_TITLE};
    let mut v = schema::<witty_screens::Summary>("summary", "What a store shows about a module's screens");
    for (list, most, long) in [
        ("navigation", SUMMARY_NAVIGATION, SUMMARY_LABEL),
        ("presets", SUMMARY_PRESETS, SUMMARY_LABEL),
        ("libraryKinds", SUMMARY_NAVIGATION, SUMMARY_LABEL),
        ("mediaKinds", SUMMARY_NAVIGATION, SUMMARY_LABEL),
    ] {
        v["properties"][list]["maxItems"] = most.into();
        v["properties"][list]["items"]["maxLength"] = long.into();
    }
    v["properties"]["pages"]["maxItems"] = SUMMARY_PAGES.into();
    v["$defs"]["SummaryPage"]["properties"]["title"]["maxLength"] = SUMMARY_TITLE.into();
    v
}

/// A profile's player and music settings. The choices of each text field and the numbers' range are
/// closed here, from the same tables the checks use.
fn settings() -> Value {
    let mut v = schema::<Settings>("settings", "A profile's player and music settings, as every app keeps them");
    for (def, table) in [("PlayerLook", PLAYER_CHOICES), ("MusicLook", MUSIC_CHOICES)] {
        for (field, all) in table {
            v["$defs"][def]["properties"][*field]["enum"] = names(all.iter().copied());
        }
    }
    v["$defs"]["PlayerLook"]["properties"]["hideAfter"]["enum"] =
        json!(witty_screens::HIDE_AFTER.iter().map(|s| whole(*s)).collect::<Vec<_>>());
    v["$defs"]["PlayerLook"]["properties"]["subtitleSize"]["minimum"] = witty_screens::SUBTITLE_SIZE.0.into();
    v["$defs"]["PlayerLook"]["properties"]["subtitleSize"]["maximum"] = witty_screens::SUBTITLE_SIZE.1.into();
    v
}

fn whole(n: f64) -> Value {
    if n.fract() == 0.0 { (n as i64).into() } else { n.into() }
}

/// One of [`schemas`] by name.
pub fn schema_of(name: &str) -> Option<&'static Value> {
    schemas().iter().find(|(n, _)| *n == name).map(|(_, s)| s)
}

fn schema<T: JsonSchema>(name: &str, title: &str) -> Value {
    let mut g = SchemaSettings::draft2020_12().into_generator();
    // A component's settings may take an action (TrackList's tickAll) where the Rust type holds
    // only JSON; the definition is there for them, and swept away where nothing refers to it.
    g.subschema_for::<witty_screens::Action>();
    let root = g.into_root_schema_for::<T>();
    let mut v = serde_json::to_value(root).expect("a schema is JSON");
    let top = v.as_object_mut().expect("a schema is an object");
    top.insert("$id".into(), format!("{SCHEMAS}{name}.json").into());
    top.insert("title".into(), title.into());
    tidy(&mut v);
    let version = if name == "document" { "/properties/version" } else { "/properties/sdui" };
    if let Some(p) = v.pointer_mut(version) {
        p["const"] = VERSION.into();
    }
    let defs = v.as_object_mut().and_then(|v| v.entry("$defs").or_insert_with(|| json!({})).as_object_mut());
    refine(defs.expect("$defs is an object"));
    sweep(&mut v);
    v
}

/// Takes out what only says how Rust holds a number, and says "or left out" the one way.
fn tidy(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("format").filter(|f| f == "date-time").map(|f| m.insert("format".into(), f));
            if m.get("default")
                .is_some_and(|d| matches!(d, Value::Null) || d == "" || d == 0 || d == false || d == &json!([]) || d == &json!({}))
            {
                m.remove("default");
            }
            if let Some(Value::String(d)) = m.get_mut("description") {
                // Links of the Rust documentation mean nothing here.
                *d = d.replace("[`crate::VERSION`]", &VERSION.to_string()).replace("[`", "`").replace("`]", "`").replace('\n', " ");
            }
            m.values_mut().for_each(tidy);
        }
        Value::Array(l) => l.iter_mut().for_each(tidy),
        _ => {}
    }
}

/// Takes out definitions nothing refers to.
fn sweep(v: &mut Value) {
    loop {
        let text = v.to_string();
        let Some(defs) = v["$defs"].as_object_mut() else { return };
        let before = defs.len();
        defs.retain(|k, _| text.contains(&format!("\"#/$defs/{k}\"")));
        if defs.len() == before {
            return;
        }
    }
}

/// Closes what the Rust types leave open, with the catalogue: which components there are and what
/// each takes, which sources, actions and commands.
fn refine(defs: &mut Map<String, Value>) {
    let c = catalogue();
    let drawn: Vec<&ComponentSpec> = c.components.iter().filter(|c| c.module.is_empty()).collect();
    if let Some(n) = defs.get_mut("Node") {
        n["properties"]["type"]["enum"] = names(drawn.iter().map(|c| c.kind.as_str()));
        n["allOf"] = drawn.iter().map(|c| when("type", &c.kind, "props", &format!("{}Props", c.kind))).collect();
        for c in &drawn {
            let mut all = object(c.props.iter().chain(&c.rendered), &c.description, false);
            if c.kind == "NativeView" {
                all["additionalProperties"] = true.into();
            }
            defs.insert(format!("{}Props", c.kind), all);
        }
    }
    if let Some(s) = defs.get_mut("Section") {
        // A module's own component has the module's name before it, and properties of its own.
        s["properties"]["component"]["anyOf"] =
            json!([{"enum": names(drawn.iter().filter(|c| c.authored).map(|c| c.kind.as_str()))}, {"pattern": "^[a-z][a-z0-9-]*[.:/]"}]);
        s["allOf"] =
            drawn.iter().filter(|c| c.authored).map(|c| when("component", &c.kind, "props", &format!("{}Settings", c.kind))).collect();
        s["properties"]["source"] = json!({"$ref": "#/$defs/Source"});
        for c in drawn.iter().filter(|c| c.authored) {
            let mut settings = object(c.props.iter(), &c.description, false);
            if c.kind == "NativeView" {
                // A module's web view takes properties of its own.
                settings["additionalProperties"] = true.into();
            }
            defs.insert(format!("{}Settings", c.kind), settings);
        }
        let kinds: Vec<Value> = c.sources.iter().filter(|s| s.module.is_empty()).map(|s| when_source(&s.kind)).collect();
        for s in c.sources.iter().filter(|s| s.module.is_empty()) {
            let mut o = object(s.params.iter(), &s.description, true);
            o["properties"]["type"] = json!({"const": s.kind});
            o["properties"]["map"] = json!({"description": "Which of an item's fields a card shows as its title and subtitle.", "type": "object",
                "propertyNames": {"enum": c.lists.map_props}, "additionalProperties": {"enum": c.lists.map_fields}});
            defs.insert(source_name(&s.kind), o);
        }
        defs.insert(
            "Source".into(),
            json!({"description": "Where a section's items come from: its type, and that type's parameters.", "type": "object",
                "required": ["type"], "properties": {"type": {"type": "string"}}, "allOf": kinds}),
        );
    }
    if let Some(a) = defs.get_mut("Action") {
        a["properties"]["type"]["enum"] = names(c.actions.iter().map(|a| a.kind.as_str()));
        a["allOf"] = json!([when("type", "play", "params", "Play")]);
    }
    // A document draws the shapes; a page's settings may also take one (a FilterBar's own sorts).
    // What nothing refers to is swept out after.
    let drawn = defs.contains_key("Node");
    for s in &c.shapes {
        let def = object(s.fields.iter(), &s.description, true);
        if drawn {
            defs.insert(s.name.clone(), def);
        } else {
            defs.entry(s.name.clone()).or_insert(def);
        }
    }
    if let Some(q) = defs.get_mut("Play").map(|p| &mut p["properties"]["queue"]) {
        q["type"] = "array".into();
        q["items"] = json!({"oneOf": [{"type": "string"}, {"$ref": "#/$defs/Stream"}]});
    }
}

fn names<'a>(l: impl Iterator<Item = &'a str>) -> Value {
    l.map(Value::from).collect()
}

fn when(key: &str, is: &str, part: &str, def: &str) -> Value {
    json!({"if": {"properties": {key: {"const": is}}, "required": [key]}, "then": {"properties": {part: {"$ref": format!("#/$defs/{def}")}}}})
}

fn when_source(kind: &str) -> Value {
    json!({"if": {"properties": {"type": {"const": kind}}}, "then": {"$ref": format!("#/$defs/{}", source_name(kind))}})
}

fn source_name(kind: &str) -> String {
    let mut words = String::new();
    for w in kind.split(['.', '-']) {
        words.push_str(&w[..1].to_uppercase());
        words.push_str(&w[1..]);
    }
    words + "Source"
}

/// The schema of an object with these properties and no others.
fn object<'a>(props: impl Iterator<Item = &'a PropSpec>, about: &str, must: bool) -> Value {
    let (mut all, mut required) = (Map::new(), Vec::new());
    for p in props {
        if must && p.required {
            required.push(Value::from(p.name.as_str()));
        }
        all.insert(p.name.clone(), property(p));
    }
    let mut o = json!({"description": about, "type": "object", "properties": all, "additionalProperties": false});
    if !required.is_empty() {
        o["required"] = required.into();
    }
    o
}

/// The schema of one property.
fn property(p: &PropSpec) -> Value {
    let shape = |p: &PropSpec| if p.shape.is_empty() { json!({"type": "object"}) } else { json!({"$ref": format!("#/$defs/{}", p.shape)}) };
    let options = || p.options.iter().map(|o| Value::from(o.value.as_str())).collect::<Value>();
    let mut s = match p.kind.as_str() {
        "int" => json!({"type": "integer"}),
        "number" | "time" => json!({"type": "number"}),
        "bool" => json!({"type": "boolean"}),
        // A view is one of the catalogue's or a module's own, <module>.<name>; a command likewise,
        // <module>:<op>.
        "enum" if p.name == "view" => json!({"type": "string", "anyOf": [{"enum": options()}, {"pattern": "^[a-z][a-z0-9-]*\\."}]}),
        "enum" if witty_screens::catalogue::takes_command(p) => {
            let ops: Vec<String> = witty_screens::catalogue::command_choices().into_iter().map(|o| o.value).collect();
            json!({"type": "string", "anyOf": [{"enum": ops}, {"pattern": "^[a-z][a-z0-9-]*:"}]})
        }
        "enum" if !p.options.is_empty() => json!({"type": "string", "enum": options()}),
        "enumList" if !p.options.is_empty() => json!({"type": "array", "items": {"type": "string", "enum": options()}}),
        "enumList" | "stringList" => json!({"type": "array", "items": {"type": "string"}}),
        "object" => shape(p),
        "list" => json!({"type": "array", "items": shape(p)}),
        "action" => json!({"$ref": "#/$defs/Action"}),
        "any" => json!({}),
        // IDs are written as a number or as text.
        "library" | "ref" => json!({"type": ["string", "integer"]}),
        "icon" => json!({"type": "string", "enum": catalogue().icons.icons.iter().map(|i| &i.name).collect::<Vec<_>>()}),
        _ => json!({"type": "string"}),
    };
    let help = if p.help.is_empty() { &p.label } else { &p.help };
    s["description"] = help.as_str().into();
    if let Some(d) = &p.default {
        s["default"] = d.clone();
    }
    for (key, bound) in [("minimum", p.min), ("maximum", p.max)] {
        if let Some(b) = bound {
            s[key] = b.into();
        }
    }
    if p.max_length > 0 {
        s["maxLength"] = p.max_length.into();
    }
    s
}

/// The TypeScript types of the web app: one for each definition of the document's schema.
pub fn typescript() -> String {
    let doc = schema_of("document").expect("there is a document schema");
    let mut out = format!(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n// Generated by `witty screens gen` from the document's schema. Don't edit.\n\n\
         /** The version of SDUI. A server and an app work together when it is the same on both. */\nexport const SDUI_VERSION = {VERSION};\n"
    );
    let components: Vec<&str> = catalogue().components.iter().filter(|c| c.module.is_empty()).map(|c| c.kind.as_str()).collect();
    interface(&mut out, "Document", doc);
    for (name, def) in doc["$defs"].as_object().into_iter().flatten() {
        if name == "Node" {
            node(&mut out, def, &components);
        } else if def["type"] == "object" && def.get("properties").is_some() {
            interface(&mut out, name, def);
        } else {
            let _ = write!(out, "\n{}export type {name} = {};\n", comment(def, ""), kind(def));
        }
    }
    let mut done: BTreeSet<String> = doc["$defs"].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect();
    // What else a server sends an app: settings, patches to a page, a section's next items, the menu.
    for (name, v) in [
        ("Settings", schema_of("settings").expect("there is a settings schema").clone()),
        ("Patch", schema::<witty_screens::Patch>("patch", "One change to a page an app has")),
        ("SectionItems", schema::<witty_screens::SectionItems>("section-items", "A page of one section's items")),
        ("Menu", schema::<witty_screens::Menu>("menu", "The main menu as an app is sent it")),
        ("Answer", schema_of("answer").expect("there is an answer schema").clone()),
        ("Personal", schema::<witty_screens::Personal>("personal", "What one profile changed about one page or the menu")),
        ("NormalisedFrame", schema::<witty_screens::NormalisedFrame>("frame-layout", "A frame as another renderer must lay it out")),
    ] {
        definition(&mut out, name, &v);
        for (name, def) in v["$defs"].as_object().into_iter().flatten() {
            if done.insert(name.clone()) {
                definition(&mut out, name, def);
            }
        }
    }
    let _ = write!(out, "\n/** Each component's properties. */\nexport interface ComponentProps {{\n");
    for c in &components {
        let _ = writeln!(out, "  {c}: {c}Props;");
    }
    out.push_str("}\n\n/** The name of a component. */\nexport type ComponentType = keyof ComponentProps;\n");
    out
}

/// A node is one of as many types as there are components, so `switch (node.type)` knows its props.
fn node(out: &mut String, def: &Value, components: &[&str]) {
    let mut base = def.clone();
    if let Some(p) = base["properties"].as_object_mut() {
        p.shift_remove("type");
        p.shift_remove("props");
    }
    base["required"] = def["required"].as_array().into_iter().flatten().filter(|r| *r != "type" && *r != "props").cloned().collect();
    interface(out, "NodeBase", &base);
    let optional = if def["required"].as_array().is_some_and(|r| r.contains(&"props".into())) { "" } else { "?" };
    let _ = write!(
        out,
        "\n/** A node of one component. */\nexport interface NodeOf<T extends ComponentType> extends NodeBase {{\n  type: T;\n  props{optional}: ComponentProps[T];\n}}\n\
         \n/** A node of any component: `switch (node.type)` tells which properties it has. */\nexport type Node =\n"
    );
    for (i, c) in components.iter().enumerate() {
        let _ = writeln!(out, "  | NodeOf<'{c}'>{}", if i + 1 == components.len() { ";" } else { "" });
    }
}

fn definition(out: &mut String, name: &str, def: &Value) {
    if def["type"] == "object" && def.get("properties").is_some() {
        interface(out, name, def);
    } else {
        let _ = write!(out, "\n{}export type {name} = {};\n", comment(def, ""), kind(def));
    }
}

fn interface(out: &mut String, name: &str, def: &Value) {
    let required: BTreeSet<&str> = def["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let _ = write!(out, "\n{}export interface {name} {{\n", comment(def, ""));
    for (key, p) in def["properties"].as_object().into_iter().flatten() {
        let plain = key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let key_text = if plain { key.clone() } else { format!("'{key}'") };
        let optional = if required.contains(key.as_str()) { "" } else { "?" };
        let _ = writeln!(out, "{}  {key_text}{optional}: {};", comment(p, "  "), kind(p));
    }
    out.push_str("}\n");
}

fn comment(v: &Value, indent: &str) -> String {
    let text = v["description"].as_str().unwrap_or("").replace('\n', " ").replace("*/", "* /");
    if text.is_empty() { String::new() } else { format!("{indent}/** {text} */\n") }
}

fn kind(v: &Value) -> String {
    if let Some(r) = v["$ref"].as_str() {
        return r.rsplit('/').next().unwrap_or("unknown").to_owned();
    }
    if let Some(c) = v.get("const") {
        return c.to_string().replace('"', "'");
    }
    if let Some(e) = v["enum"].as_array() {
        return e.iter().map(|e| e.to_string().replace('"', "'")).collect::<Vec<_>>().join(" | ");
    }
    if let Some(any) = v["anyOf"].as_array().filter(|a| a.iter().any(|a| a.get("pattern").is_some())) {
        // `string & {}` keeps an editor offering the names that are known.
        return any
            .iter()
            .map(|a| if a.get("pattern").is_some() { "(string & {})".into() } else { kind(a) })
            .collect::<Vec<_>>()
            .join(" | ");
    }
    if let Some(any) = v["anyOf"].as_array().or(v["oneOf"].as_array()) {
        // `null` is how Rust says a field may be left out.
        return any.iter().filter(|a| a["type"] != "null").map(kind).collect::<Vec<_>>().join(" | ");
    }
    let one = |t: &str| match t {
        "string" => "string".to_owned(),
        "integer" | "number" => "number".to_owned(),
        "boolean" => "boolean".to_owned(),
        "array" => {
            let item = kind(&v["items"]);
            if item.contains(' ') { format!("({item})[]") } else { format!("{item}[]") }
        }
        "object" => match v.get("additionalProperties") {
            Some(a @ Value::Object(_)) => format!("Record<string, {}>", kind(a)),
            _ => "Record<string, unknown>".to_owned(),
        },
        _ => "unknown".to_owned(),
    };
    match &v["type"] {
        Value::String(t) => one(t),
        Value::Array(l) => {
            let all: BTreeSet<String> = l.iter().filter_map(Value::as_str).filter(|t| *t != "null").map(one).collect();
            all.into_iter().collect::<Vec<_>>().join(" | ")
        }
        _ => "unknown".to_owned(),
    }
}

/// witty-screens-assets' list of the golden cases, so an app gets them with no build script.
fn cases_list() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../schemas/sdui/{VERSION}/cases"));
    let mut ids: Vec<String> = std::fs::read_dir(&dir)
        .map(|d| d.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".json").map(str::to_owned)).collect())
        .unwrap_or_default();
    ids.sort();
    let mut out = String::from(
        "// SPDX-License-Identifier: AGPL-3.0-or-later\n// Copyright (C) 2026 WittyWilla and contributors\n\n\
         // Written by `witty screens gen`: don't edit it.\n\n\
         /// Every golden case, as its ID and its text, in order of ID.\n\
         pub const CASES: &[(&str, &str)] = &[\n",
    );
    for id in ids {
        let _ = writeln!(out, "    ({id:?}, include_str!(\"../../../schemas/sdui/{VERSION}/cases/{id}.json\")),");
    }
    out.push_str("];\n");
    out
}
