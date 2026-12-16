// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making a new module.

use crate::{WM6004, WM6008};
use std::path::{Path, PathBuf};
use witty_diag::Diagnostic;

/// A module to start from.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    /// What it is called.
    pub name: &'static str,
    /// What it shows.
    pub about: &'static str,
    files: &'static [(&'static str, &'static str)],
}

macro_rules! files {
    ($t:literal: $($f:literal)*) => { &[$(($f, include_str!(concat!("../../../templates/", $t, "/", $f)))),*] };
}

/// Every template.
pub const TEMPLATES: &[Template] = &[
    Template {
        name: "service",
        about: "a Rust process with routes, a job, an event and stored data",
        files: files!("service": "witty.json" "api.json" "Cargo.toml.txt" "src/main.rs" "README.md" "screens.json" "gitignore" "icon.svg" "settings.json"),
    },
    Template {
        name: "view",
        about: "the service, and a page of its own in HTML and JavaScript",
        files: files!("view": "witty.json" "web/index.html" "web/app.js" "web/style.css"),
    },
    Template {
        name: "screens",
        about: "pages made of the server's own parts, with no program to run",
        files: files!("screens": "witty.json" "screens.json" "README.md" "icon.svg"),
    },
];

/// The view bridge, which a view's page loads.
pub const BRIDGE: &str = include_str!("../../../sdk/ts/bridge.js");

/// What a new module is to be.
#[derive(Debug, Clone)]
pub struct New {
    /// Where. Its last part is the module's id.
    pub dir: PathBuf,
    /// The name of a template.
    pub template: String,
    /// The name people see. Made from the id when it is empty.
    pub name: String,
    /// The publisher's id.
    pub publisher: String,
    /// A copy of the SDK on this computer to build with, in place of the released one.
    pub sdk: Option<PathBuf>,
}

/// Makes a module's id from a folder's name, if one can be made.
pub fn id_of(dir: &Path) -> Option<String> {
    let name = dir.file_name()?.to_string_lossy().to_lowercase();
    let id: String = name.chars().filter(char::is_ascii_alphanumeric).skip_while(char::is_ascii_digit).take(64).collect();
    (id.len() > 1).then_some(id)
}

/// Makes a new module, and gives the files it wrote.
pub fn new(n: &New) -> Result<Vec<String>, Diagnostic> {
    let io = |e: std::io::Error, p: &Path| Diagnostic::new(&WM6008, format!("{}: {e}", p.display()));
    let t = TEMPLATES.iter().find(|t| t.name == n.template);
    let t = t.ok_or_else(|| Diagnostic::new(&WM6008, format!("there is no template {:?}: use service, view or screens", n.template)))?;
    let id = id_of(&n.dir).ok_or_else(|| {
        Diagnostic::new(&WM6008, format!("no module id can be made from {}", n.dir.display()))
            .fix("Give the folder a name with at least two letters.")
    })?;
    if std::fs::read_dir(&n.dir).is_ok_and(|mut d| d.next().is_some()) {
        return Err(Diagnostic::new(&WM6004, format!("{} has files in it", n.dir.display())));
    }
    let name = match n.name.trim() {
        "" => id[..1].to_uppercase() + &id[1..],
        name => name.to_owned(),
    };
    let sdk = match &n.sdk {
        Some(p) => {
            let p = p.join("crates/witty").canonicalize().map_err(|e| io(e, p))?;
            format!("{{ path = {:?} }}", p.to_string_lossy())
        }
        None => format!("{{ git = \"https://github.com/wittywilla/WittyModule\", tag = \"v{}\" }}", env!("CARGO_PKG_VERSION")),
    };
    // In JSON and TOML strings, so a quote in a name can't end one.
    let quoted = serde_json::to_string(&name).expect("a string is JSON");
    let quoted = &quoted[1..quoted.len() - 1];
    let mut all: Vec<(&str, &str)> = t.files.to_vec();
    // A view comes with the service it asks.
    if t.name == "view" {
        all.extend(TEMPLATES[0].files.iter().filter(|(f, _)| !t.files.iter().any(|(g, _)| f == g)));
        all.push(("web/witty.js", BRIDGE));
    }
    let mut wrote = Vec::new();
    for (file, text) in all {
        // Under their own names, Git and Cargo would act on the templates themselves.
        let file = match file {
            "gitignore" => ".gitignore",
            "Cargo.toml.txt" => "Cargo.toml",
            f => f,
        };
        let text = text.replace("{{id}}", &id).replace("{{sdk}}", &sdk).replace("{{publisher}}", &n.publisher);
        let text = text.replace("{{name}}", if file.ends_with(".json") { quoted } else { &name });
        let path = n.dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(&n.dir)).and_then(|()| std::fs::write(&path, text)).map_err(|e| io(e, &path))?;
        wrote.push(file.to_owned());
    }
    wrote.sort();
    Ok(wrote)
}
