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
pub const WORKFLOWS: [(&str, &str); 4] = [
    (".github/workflows/ci.yml", include_str!("../../../templates/workflows/ci.yml")),
    (".github/workflows/release.yml", include_str!("../../../templates/workflows/release.yml")),
    (".github/workflows/withdraw.yml", include_str!("../../../templates/workflows/withdraw.yml")),
    (".github/workflows/build.yml", include_str!("../../../templates/workflows/build.yml")),
];

/// Dependabot's settings, which a module keeps as it likes.
const DEPENDABOT: (&str, &str) = (".github/dependabot.yml", include_str!("../../../templates/workflows/dependabot.yml"));

/// The section of a module's README that says how it is released.
const README: &str = include_str!("../../../templates/workflows/readme.md");

/// What the workflows call until `--tool` names a version.
const TOOL: &str = "@testing";

/// Where the SDK is, as `owner/name`: from the workspace's Cargo.toml, the one place that says it.
pub fn sdk_repo() -> &'static str {
    env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://github.com/")
}

/// A template's text, with the SDK's address in place of `{{sdkRepo}}`.
fn here(text: &str) -> String {
    text.replace("{{sdkRepo}}", sdk_repo())
}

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
        None => format!("{{ git = \"{}\", tag = \"v{}\" }}", env!("CARGO_PKG_REPOSITORY"), env!("CARGO_PKG_VERSION")),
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
        let text = here(text).replace("{{id}}", &id).replace("{{sdk}}", &sdk).replace("{{publisher}}", &n.publisher);
        let text = text.replace("{{name}}", if file.ends_with(".json") { quoted } else { &name });
        let path = n.dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(&n.dir)).and_then(|()| std::fs::write(&path, text)).map_err(|e| io(e, &path))?;
        wrote.push(file.to_owned());
    }
    for (file, text) in WORKFLOWS.into_iter().chain([DEPENDABOT]) {
        let path = n.dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap_or(&n.dir))
            .and_then(|()| std::fs::write(&path, here(text)))
            .map_err(|e| io(e, &path))?;
        wrote.push(file.to_owned());
    }
    let readme = n.dir.join("README.md");
    let had = std::fs::read_to_string(&readme).ok();
    if had.is_none() {
        wrote.push("README.md".into());
    }
    let text = with_section(had.unwrap_or_else(|| format!("# {name}\n")));
    std::fs::write(&readme, text).map_err(|e| io(e, &readme))?;
    wrote.sort();
    Ok(wrote)
}

/// A README with the section about releases, where it has none: before its Legal section, or at
/// the end.
fn with_section(readme: String) -> String {
    if readme.contains("<!-- witty -->") {
        return readme;
    }
    let legal = if readme.starts_with("## Legal") { Some(0) } else { readme.find("\n## Legal").map(|i| i + 1) };
    match legal {
        Some(i) => format!("{}{}\n{}", &readme[..i], here(README), &readme[i..]),
        None => format!("{}\n\n{}", readme.trim_end(), here(README)),
    }
}

/// The module's own checks before any package of it is made: a reusable workflow it writes itself. Where the file is,
/// a release and a build wait for it to pass.
pub const GATE: &str = ".github/workflows/gate.yml";

/// A workflow whose jobs wait for the module's own gate.
fn gated(text: &str) -> String {
    let calls = "  gate:\n    permissions:\n      contents: read\n    uses: ./.github/workflows/gate.yml\n\n";
    let Some((head, jobs)) = text.split_once("\njobs:\n") else { return text.to_owned() };
    let mut out = format!("{head}\njobs:\n  # This module's own checks: nothing is made unless they pass.\n{calls}");
    for line in jobs.split_inclusive('\n') {
        out.push_str(line);
        if line.starts_with("  ") && !line[2..].starts_with([' ', '#']) && line.trim_end().ends_with(':') {
            out.push_str("    needs: gate\n");
        }
    }
    out
}

/// The names of a workflow's jobs, as far as its lines tell: what is written another way than a job a line counts as one.
fn jobs(text: &str) -> Vec<String> {
    let mut lines = text.lines().skip_while(|l| !l.starts_with("jobs:") && !l.starts_with("\"jobs\"") && !l.starts_with("'jobs'"));
    let Some(first) = lines.next() else { return Vec::new() };
    let rest = first.split_once(':').map_or("", |(_, rest)| rest).trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return vec![rest.to_owned()];
    }
    let deep = |l: &str| l.len() - l.trim_start().len();
    let mut inside = lines.filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).take_while(|l| deep(l) > 0).peekable();
    let step = inside.peek().map_or(0, |l| deep(l));
    inside
        .filter(|l| deep(l) <= step)
        .map(|l| l.trim().split(':').next().unwrap_or_default().trim_matches(['"', '\'']).to_owned())
        .collect()
}

/// Writes the CI and release workflows into a module that is there already, with a section of its
/// README about releases, and Dependabot's settings and a `.gitignore` if it has none. A view's
/// copy of the view bridge is brought up to date. Nothing else is touched. A workflow that is there
/// and differs is left alone, and refused, unless `force` says to replace it; nothing is written
/// when any is refused. A job the standard doesn't have is never written over, `force` or not: a module's own checks go
/// into [`GATE`], which is left as it is and which the others wait for. `tool` is the version of WittyMediaSDK the workflows call, such as
/// `v0.10.0`. Gives the files written: not those that were already as they should be.
pub fn workflows(dir: &Path, force: bool, tool: Option<&str>) -> Result<Vec<String>, Diagnostic> {
    let io = |e: std::io::Error, p: &Path| Diagnostic::new(&WM6008, format!("{}: {e}", p.display()));
    let call = match tool {
        Some(t) if t.strip_prefix('v').is_some_and(|v| semver::Version::parse(v).is_ok()) => format!("@{t}"),
        Some(t) => return Err(Diagnostic::new(&WM6008, format!("{t:?} isn't a version of WittyMediaSDK, such as v0.10.0"))),
        None => TOOL.to_owned(),
    };
    let gitignore = TEMPLATES[0].files.iter().find(|(f, _)| *f == "gitignore").map_or("", |(_, t)| t);
    let mut todo: Vec<(String, String)> = Vec::new();
    let mut differs = Vec::new();
    let mut theirs = Vec::new();
    let gate = dir.join(GATE).try_exists().map_err(|e| io(e, &dir.join(GATE)))?;
    for (file, text) in WORKFLOWS.into_iter().chain([(".gitignore", gitignore), DEPENDABOT]) {
        let own = [".gitignore", DEPENDABOT.0].contains(&file);
        let text = if own { text.to_owned() } else { here(text).replace(TOOL, &call) };
        let waits = [".github/workflows/release.yml", ".github/workflows/build.yml"].contains(&file);
        let text = if gate && waits { gated(&text) } else { text };
        let path = dir.join(file);
        match std::fs::read_to_string(&path) {
            Ok(have) if have == text => {}
            // A module's own .gitignore and Dependabot settings are its own.
            Ok(_) if own => {}
            Ok(_) if !force => differs.push(file),
            Ok(have) => {
                let known = jobs(&text);
                theirs.extend(jobs(&have).into_iter().filter(|j| !known.contains(j)).map(|j| format!("{j:?} in {file}")));
                todo.push((file.into(), text));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => todo.push((file.into(), text)),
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
    if !theirs.is_empty() {
        let message = format!("a job of the module's own would be lost, so nothing was written: {}", theirs.join(", "));
        let fix =
            format!("Move it to {GATE}, with on: workflow_call, and releases and builds wait for it. Or remove it, then run this again.");
        return Err(Diagnostic::new(&WM6004, message).fix(&fix));
    }
    let readme = std::fs::read_to_string(dir.join("README.md")).unwrap_or_else(|_| "# Module\n".into());
    let with = with_section(readme.clone());
    if with != readme || !dir.join("README.md").is_file() {
        todo.push(("README.md".into(), with));
    }
    // The bridge is a copy the SDK makes, so a newer one replaces it.
    let manifest = std::fs::read_to_string(dir.join(witty_manifest::FILE)).ok().and_then(|t| witty_manifest::parse(&t).ok());
    for view in manifest.iter().flat_map(|m| m.views.values()) {
        let file = format!("{}/witty.js", view.root.trim_end_matches('/'));
        if std::fs::read_to_string(dir.join(&file)).is_ok_and(|have| have != BRIDGE) {
            todo.push((file, BRIDGE.into()));
        }
    }
    let mut wrote = Vec::new();
    for (file, text) in todo {
        let path = dir.join(&file);
        std::fs::create_dir_all(path.parent().unwrap_or(dir)).and_then(|()| std::fs::write(&path, text)).map_err(|e| io(e, &path))?;
        wrote.push(file);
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
            assert_eq!(std::fs::read_to_string(m.join(file)).unwrap(), here(text));
        }
        let ignore = std::fs::read_to_string(m.join(".gitignore")).unwrap();
        assert!(["/target", "/.witty", "/dist", "*.key"].iter().all(|l| ignore.lines().any(|i| i == *l)), "{ignore}");
        // They call the reusable workflows, and are not the workflows.
        let ci = std::fs::read_to_string(m.join(".github/workflows/ci.yml")).unwrap();
        assert!(ci.contains(&format!("{}/.github/workflows/module-ci.yml@", sdk_repo())));
        let release = std::fs::read_to_string(m.join(".github/workflows/release.yml")).unwrap();
        assert!(release.contains("/module-release.yml@") && release.contains("permissions: {}"));
        let withdraw = std::fs::read_to_string(m.join(".github/workflows/withdraw.yml")).unwrap();
        assert!(withdraw.contains("/module-withdraw.yml@") && withdraw.contains("permissions: {}"));
        let build = std::fs::read_to_string(m.join(".github/workflows/build.yml")).unwrap();
        assert!(build.contains("/module-build.yml@") && build.contains("permissions: {}"));
    }

    #[test]
    fn workflows_fill_in_what_is_missing_and_touch_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("old");
        std::fs::create_dir_all(m.join(".github/workflows")).unwrap();
        std::fs::write(m.join("witty.json"), "{}").unwrap();
        std::fs::write(m.join(".gitignore"), "mine\n").unwrap();
        std::fs::write(m.join(".github/workflows/other.yml"), "other\n").unwrap();
        let mut wrote = workflows(&m, false, None).unwrap();
        wrote.sort();
        assert_eq!(
            wrote,
            [
                ".github/dependabot.yml",
                ".github/workflows/build.yml",
                ".github/workflows/ci.yml",
                ".github/workflows/release.yml",
                ".github/workflows/withdraw.yml",
                "README.md"
            ]
        );
        assert_eq!(std::fs::read_to_string(m.join(".gitignore")).unwrap(), "mine\n");
        assert_eq!(std::fs::read_to_string(m.join(".github/workflows/other.yml")).unwrap(), "other\n");
        assert_eq!(std::fs::read_to_string(m.join("witty.json")).unwrap(), "{}");
        // Again, there is nothing to do.
        assert!(workflows(&m, false, None).unwrap().is_empty());
    }

    #[test]
    fn a_workflow_that_differs_is_not_written_over_without_force() {
        let d = tempfile::tempdir().unwrap();
        let m = made(d.path());
        let (ci, release) = (m.join(".github/workflows/ci.yml"), m.join(".github/workflows/release.yml"));
        std::fs::write(&ci, "mine\n").unwrap();
        std::fs::write(&release, "also mine\n").unwrap();
        std::fs::remove_file(m.join(".gitignore")).unwrap();
        let e = workflows(&m, false, None).unwrap_err();
        assert_eq!(e.code, "WM6004");
        // Not even the file that was free to write.
        assert_eq!((std::fs::read_to_string(&ci).unwrap(), m.join(".gitignore").exists()), ("mine\n".to_owned(), false));
        let mut wrote = workflows(&m, true, None).unwrap();
        wrote.sort();
        // The withdraw workflow is as it should be, so it isn't written.
        assert_eq!(wrote, [".github/workflows/ci.yml", ".github/workflows/release.yml", ".gitignore"]);
        assert_eq!(std::fs::read_to_string(&ci).unwrap(), here(WORKFLOWS[0].1));
    }

    /// A check a module makes before its packages stays, whatever is written over: in its own file, which releases and
    /// builds wait for, and never lost with a file it was put into.
    #[test]
    fn a_modules_own_checks_survive_force() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("old");
        std::fs::create_dir_all(m.join(".github/workflows")).unwrap();
        std::fs::write(m.join("witty.json"), "{}").unwrap();
        workflows(&m, false, None).unwrap();
        let at = |name: &str| m.join(".github/workflows").join(name);
        let standard = std::fs::read_to_string(at("release.yml")).unwrap();
        // A job put into the file itself is named and kept, however it is written.
        for (own, name) in [
            (standard.replace("jobs:\n", "jobs:\n  own-gate:\n    runs-on: x\n"), "own-gate"),
            (standard.replace("jobs:\n", "jobs: # all\n\n  \"own-gate\":\n    runs-on: x\n"), "own-gate"),
            ("on: push\njobs:\n    first:\n        runs-on: x\n".to_owned(), "first"),
            ("on: push\njobs: {odd: {runs-on: x}}\n".to_owned(), "odd"),
        ] {
            std::fs::write(at("release.yml"), &own).unwrap();
            std::fs::write(at("ci.yml"), "mine\n").unwrap();
            let e = workflows(&m, true, None).unwrap_err();
            assert!(e.code == "WM6004" && e.message.contains(name) && e.message.contains("release.yml"), "{e:?}");
            assert_eq!(std::fs::read_to_string(at("release.yml")).unwrap(), own);
            assert_eq!(std::fs::read_to_string(at("ci.yml")).unwrap(), "mine\n", "nothing is written at all");
        }
        // In the file for it, it is left alone, and nothing is made before it has passed.
        std::fs::write(at("gate.yml"), "on: workflow_call\njobs: {}\n").unwrap();
        std::fs::write(at("release.yml"), standard.replace("jobs:\n", "jobs:\n  gate:\n    runs-on: x\n")).unwrap();
        workflows(&m, true, None).unwrap();
        assert_eq!(std::fs::read_to_string(at("gate.yml")).unwrap(), "on: workflow_call\njobs: {}\n");
        for (file, job) in [("release.yml", "release"), ("build.yml", "build")] {
            let text = std::fs::read_to_string(at(file)).unwrap();
            assert_eq!(jobs(&text), ["gate", job]);
            assert!(text.contains("    uses: ./.github/workflows/gate.yml\n"), "{text}");
            assert!(text.contains(&format!("\n  {job}:\n    needs: gate\n")), "{text}");
        }
        assert!(!std::fs::read_to_string(at("ci.yml")).unwrap().contains("gate"));
        assert!(workflows(&m, false, None).unwrap().is_empty(), "and it is safe to run again");
    }

    #[test]
    fn workflows_call_the_version_asked_for_and_keep_the_readme_and_the_view_bridge() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("shelf");
        new(&New { dir: m.clone(), template: "view".into(), name: String::new(), publisher: "me".into(), sdk: None }).unwrap();
        assert!(workflows(&m, false, None).unwrap().is_empty(), "a new module has it all");
        std::fs::write(m.join("README.md"), "# Shelf\n\nMine.\n\n## Legal\n\nTerms.\n").unwrap();
        std::fs::write(m.join("web/witty.js"), "// old\n").unwrap();
        let wrote = workflows(&m, true, Some("v0.11.2")).unwrap();
        assert!(["README.md", "web/witty.js", ".github/workflows/ci.yml"].iter().all(|f| wrote.iter().any(|w| w == f)), "{wrote:?}");
        assert!(std::fs::read_to_string(m.join(".github/workflows/ci.yml")).unwrap().contains("module-ci.yml@v0.11.2"));
        assert_eq!(std::fs::read_to_string(m.join("web/witty.js")).unwrap(), BRIDGE);
        let readme = std::fs::read_to_string(m.join("README.md")).unwrap();
        assert!(
            readme.starts_with("# Shelf\n\nMine.\n\n<!-- witty -->") && readme.ends_with("<!-- /witty -->\n\n## Legal\n\nTerms.\n"),
            "{readme}"
        );
        assert!(workflows(&m, false, Some("v0.11.2")).unwrap().is_empty(), "and it is safe to run again");
        assert_eq!(workflows(&m, false, Some("main; rm")).unwrap_err().code, "WM6008");
    }

    /// The reusable workflows every module calls: what they use from elsewhere is pinned to a
    /// commit, and each says what its jobs may do.
    #[test]
    fn the_shared_workflows_pin_what_they_use_and_say_their_permissions() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
        for name in ["module-build.yml", "module-ci.yml", "module-release.yml", "module-withdraw.yml"] {
            let text = std::fs::read_to_string(dir.join(name)).unwrap();
            assert!(text.lines().any(|l| l.starts_with("permissions:")), "{name}");
            for line in text.lines().map(str::trim) {
                let Some(used) = line.trim_start_matches("- ").strip_prefix("uses: ") else { continue };
                let (action, pin) = used.split_once('@').unwrap_or((used, ""));
                let pin = pin.split_whitespace().next().unwrap_or_default();
                let ours = action.starts_with("./") || action.starts_with("{{sdkRepo}}") || action.starts_with(sdk_repo());
                assert!(ours || (pin.len() == 40 && pin.bytes().all(|b| b.is_ascii_hexdigit())), "{name}: {used}");
            }
        }
    }

    /// Testing and nightly builds start by hand only, and there is nothing in them to publish with.
    #[test]
    fn a_testing_or_nightly_build_publishes_nothing() {
        let shared = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/module-build.yml");
        let shared = std::fs::read_to_string(shared).unwrap();
        let own = WORKFLOWS.iter().find(|(f, _)| f.ends_with("/build.yml")).unwrap().1;
        for text in [shared.as_str(), own] {
            for not in
                ["schedule:", "push:", "secrets", "environment:", ": write", "gh release", "action-gh-release", "git tag", "witty sign"]
            {
                assert!(!text.contains(not), "{not}");
            }
        }
        assert!(shared.contains("\n  workflow_call:") && own.contains("\n  workflow_dispatch:"));
    }
}
