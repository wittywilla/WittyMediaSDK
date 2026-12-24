// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading an SDUI file and checking it: against its schema, then the catalogue's rules.

use crate::{codes, generate::schema_of};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use witty_diag::{Code, Diagnostic, position};
use witty_schemas::Validator;
use witty_schemas::{compile, mismatches};
use witty_screens::{
    Document, ModuleSet, ModuleUi, Page, Severity, VERSION, catalogue::stock_page, limits, validate_module, validate_page,
};

/// What an SDUI file holds.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// A module's screens file.
    Module(Box<ModuleUi>),
    /// One page, as people write it.
    Page(Box<Page>),
    /// A page as a server sends it.
    Document(Box<Document>),
}

/// An SDUI file that could be read.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// Its path, as problems name it.
    pub path: String,
    /// Its text.
    pub text: String,
    /// What it holds.
    pub content: Content,
    /// What its module's manifest declares.
    pub declared: Declared,
}

/// What a module's manifest declares that its screens may name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declared {
    /// Its web views, as (name, title).
    pub views: Vec<(String, String)>,
    /// The kinds of library it adds.
    pub library_kinds: Vec<String>,
    /// The settings of its settings.json, and whether each is a text that each person sets.
    pub settings: BTreeMap<String, bool>,
    /// The module's folder, for the pictures its worlds name.
    pub dir: Option<PathBuf>,
}

/// What the witty.json in a module's folder declares. Nothing when there is no manifest, or it can't be
/// read: the manifest's own check says what is wrong with it.
pub fn declared(dir: &Path) -> Declared {
    let manifest =
        std::fs::read_to_string(dir.join("witty.json")).ok().and_then(|t| serde_json::from_str::<witty_manifest::Manifest>(&t).ok());
    let Some(m) = manifest else { return Declared::default() };
    let mut library_kinds: Vec<String> = m.extends.scan.iter().flat_map(|s| s.library_kinds.iter().cloned()).collect();
    library_kinds.extend(m.declares.library_kinds.iter().map(|k| k.id.clone()));
    library_kinds.sort();
    library_kinds.dedup();
    let schema = if m.settings.is_empty() { String::new() } else { std::fs::read_to_string(dir.join(&m.settings)).unwrap_or_default() };
    let schema: Value = serde_json::from_str(&schema).unwrap_or_default();
    let own = |s: &Value| s["x-witty-scope"] == "person" && (s["type"] == "string" || s["enum"].is_array());
    let settings = schema["properties"].as_object().into_iter().flatten().map(|(k, s)| (k.clone(), own(s))).collect();
    Declared { views: m.views.into_iter().map(|(name, v)| (name, v.title)).collect(), library_kinds, settings, dir: Some(dir.to_owned()) }
}

/// What the module's other files say against its worlds: the settings that hold a person's choice, and the
/// pictures behind the pages.
fn world_files(ui: &ModuleUi, declared: &Declared) -> Vec<(String, String, &'static str)> {
    let mut out = Vec::new();
    let Some(dir) = &declared.dir else { return out };
    let rows: Vec<&str> = ui.settings.iter().flat_map(|s| &s.groups).flat_map(|g| &g.rows).map(|r| r.key.as_str()).collect();
    for (i, w) in ui.worlds.iter().enumerate() {
        let named =
            [("themeSetting", &w.theme_setting), ("accentSetting", &w.accent_setting), ("backgroundSetting", &w.background_setting)];
        for (field, key) in named.into_iter().filter(|(_, k)| !k.is_empty()) {
            let at = format!("/worlds/{i}/{field}");
            match declared.settings.get(key) {
                Some(true) => {}
                Some(false) => out.push((
                    at,
                    format!("{key:?} isn't a text that each person sets, so nobody could choose for themselves"),
                    "Give it \"type\": \"string\" and \"x-witty-scope\": \"person\" in settings.json.",
                )),
                None if rows.contains(&key.as_str()) => {}
                None => out.push((
                    at,
                    format!("the module has no setting {key:?}"),
                    "Add it to settings.json with \"x-witty-scope\": \"person\", or leave this out.",
                )),
            }
        }
        for (j, t) in w.themes.iter().enumerate().filter(|(_, t)| !t.background.picture.is_empty()) {
            let file = Path::new(&t.background.picture);
            // Only a file inside the folder is looked for: the catalogue's rules refuse any other.
            let inside = file.components().all(|c| matches!(c, std::path::Component::Normal(_)));
            if inside && !dir.join(file).is_file() {
                out.push((
                    format!("/worlds/{i}/themes/{j}/background/picture"),
                    format!("there is no file {:?} in the module", t.background.picture),
                    "Put the picture there, or name another.",
                ));
            }
        }
    }
    out
}

/// Reads and checks a file in a folder. There is no file when it can't be read or isn't SDUI.
pub fn open(dir: &Path, path: &str) -> (Option<File>, Vec<Diagnostic>) {
    match std::fs::read_to_string(dir.join(path)) {
        Ok(text) => read(path, &text, declared(dir)),
        Err(e) => {
            let why = if e.kind() == std::io::ErrorKind::NotFound { "there is no such file".to_owned() } else { e.to_string() };
            (None, vec![Diagnostic::new(&codes::READ, format!("{path}: {why}.")).at(path, "")])
        }
    }
}

/// [`open`] for a file whose text is known, and what its module declares (see [`declared`]).
pub fn read(path: &str, text: &str, declared: Declared) -> (Option<File>, Vec<Diagnostic>) {
    let one = |d: Diagnostic| (None, vec![d]);
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            let mut d = Diagnostic::new(&codes::JSON, format!("This isn't JSON: {}", sentence(&e.to_string()))).at(path, "");
            (d.line, d.col) = (e.line() as u32, e.column().max(1) as u32);
            return one(d);
        }
    };
    let (schema, kind) = match &v {
        Value::Object(m) if m.contains_key("root") => (&DOCUMENT, "document"),
        Value::Object(m) if m.contains_key("module") => (&MODULE, "module"),
        Value::Object(m) if m.contains_key("sections") => (&PAGE, "page"),
        _ => return one(Diagnostic::new(&codes::KIND, "This isn't a module's SDUI file, a page or a rendered document.").at(path, "")),
    };
    if kind == "module" && text.len() > limits::MODULE_BYTES {
        let why =
            format!("This file is {} KB. A module's screens file is at most {} KB.", text.len().div_ceil(1024), limits::MODULE_BYTES >> 10);
        return one(Diagnostic::new(&codes::SIZE, why).at(path, ""));
    }
    let key = if kind == "document" { "version" } else { "sdui" };
    let sdui = v.get(key).and_then(Value::as_u64);
    if kind != "page" && sdui.is_some_and(|n| n != u64::from(VERSION)) {
        let d = Diagnostic::new(&codes::VERSION, format!("This is for version {} of SDUI; this is version {VERSION}.", sdui.unwrap_or(0)));
        return one(d.at(path, format!("/{key}")).locate(text));
    }
    let content = match kind {
        "document" => typed(&v).map(Content::Document),
        "module" => typed(&v).map(Content::Module),
        _ => typed(&v).map(Content::Page),
    };
    let issues = match &content {
        Some(Content::Module(m)) => validate_module(m, &m.module, &declared.views, &declared.library_kinds),
        Some(Content::Page(p)) => validate_page(p, &ModuleSet::default()),
        _ => Vec::new(),
    };
    let mut found: Vec<Diagnostic> = issues
        .iter()
        .map(|i| {
            let code = if i.severity == Severity::Error { &codes::CATALOGUE } else { &codes::ADVICE };
            let d = Diagnostic::new(code, sentence(&i.message)).at(path, i.path.as_str());
            let d = if i.severity == Severity::Error { d } else { d.warning() };
            if i.fix.is_empty() { d } else { d.fix(i.fix.as_str()) }
        })
        .collect();
    if let Some(Content::Module(m)) = &content {
        let wrong = world_files(m, &declared).into_iter();
        found.extend(wrong.map(|(at, why, fix)| Diagnostic::new(&codes::CATALOGUE, sentence(&why)).at(path, at).fix(fix)));
    }
    for m in mismatches(schema, &v) {
        // The catalogue's words for the same place are better than the schema's.
        if issues.iter().any(|i| i.path == m.pointer || m.keyword == "required" && parent(&i.path) == m.pointer) {
            continue;
        }
        found.push(Diagnostic::new(code_of(&m.keyword), sentence(&m.message)).at(path, m.pointer));
    }
    if content.is_none() && found.is_empty() {
        // Each type and its schema are one thing, so this is for what a schema can't say.
        let why = match kind {
            "document" => serde_json::from_value::<Document>(v).err(),
            "module" => serde_json::from_value::<ModuleUi>(v).err(),
            _ => serde_json::from_value::<Page>(v).err(),
        };
        found.push(Diagnostic::new(&codes::SHAPE, sentence(&why.map(|e| e.to_string()).unwrap_or_default())).at(path, ""));
    }
    let found = found.into_iter().map(|d| locate(d, text)).collect();
    (content.map(|content| File { path: path.into(), text: text.into(), content, declared }), found)
}

static DOCUMENT: LazyLock<Validator> = LazyLock::new(|| validator("document"));
static MODULE: LazyLock<Validator> = LazyLock::new(|| validator("module-ui"));
static PAGE: LazyLock<Validator> = LazyLock::new(|| validator("page"));

fn validator(name: &str) -> Validator {
    compile(schema_of(name).expect("it is one of the schemas")).expect("the generated schemas compile")
}

fn typed<T: DeserializeOwned>(v: &Value) -> Option<Box<T>> {
    T::deserialize(v).ok().map(Box::new)
}

fn parent(p: &str) -> &str {
    p.rfind('/').map_or("", |i| &p[..i])
}

fn code_of(keyword: &str) -> &'static Code {
    match keyword {
        "additionalProperties" | "unevaluatedProperties" => &codes::UNKNOWN,
        "type" => &codes::TYPE,
        "enum" | "const" | "minimum" | "maximum" | "maxLength" | "minLength" | "pattern" | "uniqueItems" | "anyOf" => &codes::VALUE,
        "required" => &codes::MISSING,
        _ => &codes::SHAPE,
    }
}

/// Finds a problem's line. What is missing has no place of its own, so its parent's is used.
pub(crate) fn locate(mut d: Diagnostic, text: &str) -> Diagnostic {
    let mut at = d.pointer.as_str();
    while d.line == 0 {
        if let Some((line, col)) = position(text, at) {
            (d.line, d.col) = (line, col);
        } else if at.is_empty() {
            break;
        }
        at = parent(at);
    }
    d
}

/// A capital at the start and a full stop at the end.
pub(crate) fn sentence(s: &str) -> String {
    let s = s.trim();
    let mut c = s.chars();
    let first = c.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let end = if s.is_empty() || s.ends_with(['.', '?', '!']) { "" } else { "." };
    format!("{first}{}{end}", c.as_str())
}

impl File {
    /// The modules the file's pages are drawn with: its own.
    pub fn modules(&self) -> ModuleSet {
        match &self.content {
            Content::Module(m) => ModuleSet::new(vec![(**m).clone()])
                .with_views(&m.module, self.declared.views.iter().map(|(n, t)| (n, t)))
                .with_library_kinds(&m.module, &self.declared.library_kinds),
            _ => ModuleSet::default(),
        }
    }

    /// The pages the file adds or changes: its own first, then each built-in page it puts
    /// something on.
    pub fn pages(&self) -> Vec<Page> {
        match &self.content {
            Content::Page(p) => vec![(**p).clone()],
            Content::Module(m) => {
                let (set, mut out) = (self.modules(), m.pages.clone());
                for i in &m.inserts {
                    if !out.iter().any(|p| p.id == i.page)
                        && let Some(p) = stock_page(&i.page)
                    {
                        out.push(set.with_inserts(p.clone()));
                    }
                }
                out
            }
            Content::Document(_) => Vec::new(),
        }
    }

    /// One of [`File::pages`]; the first for "".
    pub fn page(&self, id: &str) -> Option<Page> {
        self.pages().into_iter().find(|p| id.is_empty() || p.id == id)
    }
}
