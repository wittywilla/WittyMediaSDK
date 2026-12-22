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

/// What calls the reusable workflows of WittySDK, which every module has, and where it goes.
pub const WORKFLOWS: [(&str, &str); 3] = [
    (".github/workflows/ci.yml", include_str!("../../../templates/workflows/ci.yml")),
    (".github/workflows/release.yml", include_str!("../../../templates/workflows/release.yml")),
    (".github/workflows/withdraw.yml", include_str!("../../../templates/workflows/withdraw.yml")),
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
    for (file, text) in WORKFLOWS {
        let path = n.dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(&n.dir)).and_then(|()| std::fs::write(&path, text)).map_err(|e| io(e, &path))?;
        wrote.push(file.to_owned());
    }
    wrote.sort();
    Ok(wrote)
}

/// Writes the CI and release workflows into a module that is there already, and its `.gitignore`
/// if it has none. Nothing else is touched. A workflow that is there and differs is left alone,
/// and refused, unless `force` says to replace it; nothing is written when any is refused. Gives
/// the files written: not those that were already as they should be.
pub fn workflows(dir: &Path, force: bool) -> Result<Vec<String>, Diagnostic> {
    let io = |e: std::io::Error, p: &Path| Diagnostic::new(&WM6008, format!("{}: {e}", p.display()));
    let gitignore = TEMPLATES[0].files.iter().find(|(f, _)| *f == "gitignore").map_or("", |(_, t)| t);
    let mut todo = Vec::new();
    let mut differs = Vec::new();
    for (file, text) in WORKFLOWS.into_iter().chain([(".gitignore", gitignore)]) {
        let path = dir.join(file);
        match std::fs::read_to_string(&path) {
            Ok(have) if have == text => {}
            // A module's own .gitignore is its own.
            Ok(_) if file == ".gitignore" => {}
            Ok(_) if !force => differs.push(file),
            Ok(_) => todo.push((file, text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => todo.push((file, text)),
            Err(e) => return Err(io(e, &path)),
        }
    }
    if !differs.is_empty() {
        return Err(Diagnostic::new(
            &WM6004,
            format!(
                "{} differ{} from the standard, and aren't written over",
                differs.join(", "),
                if differs.len() == 1 { "s" } else { "" }
            ),
        )
        .fix("Look at the difference, then run witty workflows --force to replace them."));
    }
    let mut wrote = Vec::new();
    for (file, text) in todo {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(dir)).and_then(|()| std::fs::write(&path, text)).map_err(|e| io(e, &path))?;
        wrote.push(file.to_owned());
    }
    Ok(wrote)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(dir: &Path) -> PathBuf {
        let m = dir.join("hello");
        new(&New { dir: m.clone(), template: "service".into(), name: String::new(), publisher: "me".into(), sdk: None }).unwrap();
        m
    }

    #[test]
    fn a_new_module_has_workflows_and_a_gitignore() {
        let d = tempfile::tempdir().unwrap();
        let m = made(d.path());
        for (file, text) in WORKFLOWS {
            assert_eq!(std::fs::read_to_string(m.join(file)).unwrap(), text);
        }
        let ignore = std::fs::read_to_string(m.join(".gitignore")).unwrap();
        assert!(["/target", "/.witty", "/dist", "*.key"].iter().all(|l| ignore.lines().any(|i| i == *l)), "{ignore}");
        // They call the reusable workflows, and are not the workflows.
        let ci = std::fs::read_to_string(m.join(".github/workflows/ci.yml")).unwrap();
        assert!(ci.contains("wittywilla/WittyModule/.github/workflows/module-ci.yml@"));
        let release = std::fs::read_to_string(m.join(".github/workflows/release.yml")).unwrap();
        assert!(release.contains("/module-release.yml@") && release.contains("permissions: {}"));
        let withdraw = std::fs::read_to_string(m.join(".github/workflows/withdraw.yml")).unwrap();
        assert!(withdraw.contains("/module-withdraw.yml@") && withdraw.contains("permissions: {}"));
    }

    #[test]
    fn workflows_fill_in_what_is_missing_and_touch_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("old");
        std::fs::create_dir_all(m.join(".github/workflows")).unwrap();
        std::fs::write(m.join("witty.json"), "{}").unwrap();
        std::fs::write(m.join(".gitignore"), "mine\n").unwrap();
        std::fs::write(m.join(".github/workflows/other.yml"), "other\n").unwrap();
        let mut wrote = workflows(&m, false).unwrap();
        wrote.sort();
        assert_eq!(wrote, [".github/workflows/ci.yml", ".github/workflows/release.yml", ".github/workflows/withdraw.yml"]);
        assert_eq!(std::fs::read_to_string(m.join(".gitignore")).unwrap(), "mine\n");
        assert_eq!(std::fs::read_to_string(m.join(".github/workflows/other.yml")).unwrap(), "other\n");
        assert_eq!(std::fs::read_to_string(m.join("witty.json")).unwrap(), "{}");
        // Again, there is nothing to do.
        assert!(workflows(&m, false).unwrap().is_empty());
    }

    #[test]
    fn a_workflow_that_differs_is_not_written_over_without_force() {
        let d = tempfile::tempdir().unwrap();
        let m = made(d.path());
        let (ci, release) = (m.join(".github/workflows/ci.yml"), m.join(".github/workflows/release.yml"));
        std::fs::write(&ci, "mine\n").unwrap();
        std::fs::write(&release, "also mine\n").unwrap();
        std::fs::remove_file(m.join(".gitignore")).unwrap();
        let e = workflows(&m, false).unwrap_err();
        assert_eq!(e.code, "WM6004");
        // Not even the file that was free to write.
        assert_eq!((std::fs::read_to_string(&ci).unwrap(), m.join(".gitignore").exists()), ("mine\n".to_owned(), false));
        let mut wrote = workflows(&m, true).unwrap();
        wrote.sort();
        // The withdraw workflow is as it should be, so it isn't written.
        assert_eq!(wrote, [".github/workflows/ci.yml", ".github/workflows/release.yml", ".gitignore"]);
        assert_eq!(std::fs::read_to_string(&ci).unwrap(), WORKFLOWS[0].1);
    }
}
