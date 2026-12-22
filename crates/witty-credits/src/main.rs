//! `witty-credits`: makes and checks the credits of the app.
//!
//! * `generate` runs `cargo about` for every target and writes `crates/witty-client/credits/crates.json`.
//!   `generate --check` writes nothing and fails when the file isn't what the build's dependencies make now.
//! * `check-native` fails when a crate of any target's build links a native library that `native.toml` doesn't answer for,
//!   or when `native.toml` is itself incomplete.
//!
//! The order of the work, and what each licence list is, is in docs/RUST-REBUILD.md, "Credits".

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use serde_json::Value;
use witty_credits::{Credit, Kind, Source, TARGETS, native};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let done = match args.first().map(String::as_str) {
        Some("generate") => generate(&root, args.iter().any(|arg| arg == "--check")),
        Some("check-native") => check_native(&root),
        _ => Err("usage: witty-credits generate [--check] | check-native".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("witty-credits: {why}");
            ExitCode::FAILURE
        }
    }
}

fn credits_folder(root: &Path) -> PathBuf {
    root.join("crates/witty-client/credits")
}

/// What is shipped for a target: the app, and where the web view is a library beside it, that.
fn manifests(root: &Path, target: &str) -> Vec<PathBuf> {
    let mut shipped = vec![root.join("crates/witty-client/Cargo.toml")];
    if target.contains("linux-gnu") || target.contains("freebsd") {
        shipped.push(root.join("crates/witty-webview-gtk/Cargo.toml"));
    }
    shipped
}

fn run(command: &mut Command) -> Result<Vec<u8>, String> {
    let output = command.output().map_err(|why| format!("{command:?}: {why}"))?;
    if !output.status.success() {
        return Err(format!("{command:?} failed:\n{}", String::from_utf8_lossy(&output.stderr)));
    }
    Ok(output.stdout)
}

/// What `cargo about` finds for one target of one thing that is shipped, as credits that are in only that target.
fn about(root: &Path, manifest: &Path, target: &str, source: &mut Source) -> Result<(), String> {
    let config = std::fs::read_to_string(root.join("about.toml")).map_err(|why| format!("about.toml: {why}"))?;
    let folder = std::env::temp_dir().join(format!("witty-credits-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
    let path = folder.join(format!("about-{target}.toml"));
    std::fs::write(&path, format!("targets = [\"{target}\"]\n{config}")).map_err(|why| why.to_string())?;
    // Into a file, as cargo-about refuses to write to a redirected output under PowerShell.
    let made = folder.join(format!("about-{target}.json"));
    run(Command::new("cargo")
        .current_dir(root)
        .args(["about", "generate", "--format", "json", "--fail", "--locked", "--config"])
        .arg(&path)
        .arg("--output-file")
        .arg(&made)
        .arg("--manifest-path")
        .arg(manifest))?;
    let out = std::fs::read(&made).map_err(|why| format!("{}: {why}", made.display()))?;
    let _ = std::fs::remove_dir_all(&folder);
    let found: Value = serde_json::from_slice(&out).map_err(|why| format!("cargo about said something else: {why}"))?;
    let licenses = found["licenses"].as_array().ok_or("cargo about gave no licenses")?;
    for license in licenses {
        let id = license["id"].as_str().unwrap_or_default();
        let text = license["text"].as_str().unwrap_or_default();
        let text_id = source.add_text(id, text);
        for used in license["used_by"].as_array().into_iter().flatten() {
            let krate = &used["crate"];
            let name = krate["name"].as_str().ok_or("a crate with no name")?.to_owned();
            let version = krate["version"].as_str().ok_or("a crate with no version")?.to_owned();
            let expression = krate["license"].as_str().map_or_else(|| id.to_owned(), str::to_owned);
            let address = ["repository", "homepage"]
                .iter()
                .find_map(|key| krate[*key].as_str().filter(|address| !address.is_empty()))
                .map_or_else(|| format!("https://crates.io/crates/{name}"), str::to_owned);
            // A crate under two licences has both of their texts.
            match source.credits.iter_mut().find(|credit| {
                credit.name == name
                    && credit.version == version
                    && credit.kind == Kind::Crate
                    && credit.targets == [target]
            }) {
                Some(credit) => {
                    if !credit.texts.contains(&text_id) {
                        credit.texts.push(text_id.clone());
                    }
                }
                None => source.credits.push(Credit {
                    name,
                    version,
                    licence: expression,
                    texts: vec![text_id.clone()],
                    source: address,
                    note: String::new(),
                    kind: Kind::Crate,
                    targets: vec![target.to_owned()],
                }),
            }
        }
    }
    Ok(())
}

fn generate(root: &Path, check: bool) -> Result<(), String> {
    let mut source = Source::default();
    for target in TARGETS {
        eprintln!("cargo about, {target}");
        for manifest in manifests(root, target) {
            about(root, &manifest, target, &mut source)?;
        }
    }
    source.sort();
    // A text no crate points at any more is let go of.
    let used: BTreeSet<&String> = source.credits.iter().flat_map(|credit| &credit.texts).collect();
    source.texts.retain(|id, _| used.contains(id));
    for credit in &mut source.credits {
        credit.texts.sort();
    }
    let problems = source.problems();
    if !problems.is_empty() {
        return Err(format!("the credits are not complete:\n{}", problems.join("\n")));
    }
    let mut made = serde_json::to_string_pretty(&source).map_err(|why| why.to_string())?;
    made.push('\n');
    let file = credits_folder(root).join("crates.json");
    if check {
        let now = std::fs::read_to_string(&file).map_err(|why| format!("{}: {why}", file.display()))?;
        if now != made {
            return Err("crates/witty-client/credits/crates.json is not what the dependencies make now: run `cargo run -p witty-credits -- generate` and commit it".into());
        }
        eprintln!("crates.json is up to date: {} crates", source.credits.len());
        return Ok(());
    }
    std::fs::write(&file, made).map_err(|why| format!("{}: {why}", file.display()))?;
    eprintln!("wrote {} crates and {} texts", source.credits.len(), source.texts.len());
    Ok(())
}

/// The crates a target's build links native libraries through: those that declare `links` in their manifest, and that
/// are built into the app (not tools that only run while it's built).
fn linking(root: &Path, manifest: &Path, target: &str) -> Result<BTreeSet<String>, String> {
    let out = run(Command::new("cargo")
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked", "--filter-platform", target, "--manifest-path"])
        .arg(manifest))?;
    let meta: Value = serde_json::from_slice(&out).map_err(|why| why.to_string())?;
    let nodes = meta["resolve"]["nodes"].as_array().ok_or("cargo metadata gave no resolve")?;
    let root_id = meta["resolve"]["root"].as_str().ok_or("cargo metadata named no root")?;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut todo = vec![root_id];
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = nodes.iter().find(|node| node["id"] == id) else { continue };
        for dep in node["deps"].as_array().into_iter().flatten() {
            // Only what is built into the app: normal dependencies.
            let normal =
                dep["dep_kinds"].as_array().is_some_and(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()));
            if let (true, Some(next)) = (normal, dep["pkg"].as_str()) {
                todo.push(next);
            }
        }
    }
    let mut found = BTreeSet::new();
    for package in meta["packages"].as_array().into_iter().flatten() {
        let id = package["id"].as_str().unwrap_or_default();
        if seen.contains(id) && package["links"].is_string() {
            found.insert(package["name"].as_str().unwrap_or_default().to_owned());
        }
    }
    Ok(found)
}

fn check_native(root: &Path) -> Result<(), String> {
    let folder = credits_folder(root);
    let text = std::fs::read_to_string(folder.join("native.toml")).map_err(|why| format!("native.toml: {why}"))?;
    let file = native::File::parse(&text).map_err(|why| format!("native.toml: {why}"))?;
    let mut problems = file.problems();
    // Every text file is there and says something.
    let mut source = Source::default();
    if let Err(why) = file.add_to(&mut source, &folder) {
        problems.push(why);
    }
    problems.extend(source.problems());
    let mut every = BTreeSet::new();
    for target in TARGETS {
        for manifest in manifests(root, target) {
            every.extend(linking(root, &manifest, target)?);
        }
    }
    problems.extend(file.against(&every));
    if problems.is_empty() {
        eprintln!("native.toml answers for all of: {every:?}");
        return Ok(());
    }
    Err(problems.join("\n"))
}
