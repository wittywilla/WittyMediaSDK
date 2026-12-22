// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The `witty` command. Each command calls `witty-engine` and shows what comes back.
//!
//! It ends with 0 when all is well, 1 when a check or test found something wrong, 2 for a mistake
//! in the command itself, 3 when this computer lacks something, and 130 when it is interrupted.

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::IsTerminal, path::PathBuf, process::ExitCode};
use witty_diag::{Diagnostic, Report};
use witty_engine::{
    app,
    build::{self, PLATFORMS, Platform},
    bump, catalog,
    conformance::{self, Outcome},
    doctor, needs_bump, new, pack, project, withdraw,
};
use witty_host::Kind;
use witty_hostkit::withdrawals;
use witty_manifest::release::Release;
use witty_studio::{News, Studio};

#[derive(Parser)]
#[command(name = "witty", version, about = "Make, run, test and package WittyMediaServer modules (WittySDK)")]
struct Cli {
    /// The module's folder.
    #[arg(short = 'C', long, global = true, default_value = ".")]
    dir: PathBuf,
    /// Print the result as one JSON document. Everything else goes to standard error.
    #[arg(long, global = true)]
    json: bool,
    /// Never ask or open anything. It is on when CI is set.
    #[arg(long, global = true, env = "CI", value_parser = clap::builder::FalseyValueParser::new())]
    ci: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Make a new module in a new folder
    New {
        /// The folder. Its name becomes the module's id.
        folder: PathBuf,
        /// What to start from: service, view or screens
        #[arg(short, long, default_value = "service")]
        template: String,
        /// The name people see
        #[arg(short, long, default_value = "")]
        name: String,
        /// Your id as a publisher
        #[arg(short, long, default_value = "my-name")]
        publisher: String,
        /// Build with a copy of the SDK on this computer
        #[arg(long, env = "WITTY_SDK")]
        sdk: Option<PathBuf>,
    },
    /// Write the CI and release workflows and .gitignore into an existing module, and nothing else
    Workflows {
        /// Replace a workflow that differs from the standard one
        #[arg(long)]
        force: bool,
        /// The version of WittyModule the workflows call, such as v0.10.0
        #[arg(long)]
        tool: Option<String>,
    },
    /// Find mistakes without running the module
    Check {
        /// Module folders to check, each in turn. The one of -C, without any.
        folders: Vec<PathBuf>,
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
        /// Also fail when witty.json's server range doesn't include this server version, such as 0.10.3-alpha
        #[arg(long)]
        server: Option<String>,
        /// That server's release line, such as 0.10, when its version is a date
        #[arg(long, requires = "server")]
        line: Option<String>,
    },
    /// Raise the version in witty.json and every file that says it
    Bump {
        /// patch, minor, major, or a version such as 0.5.0 that is newer than this one
        #[arg(default_value = "patch")]
        to: String,
        /// Add an entry with this text to the changelog, under the new version
        #[arg(long)]
        note: Option<String>,
        /// The changelog. CHANGELOG.md in the module's folder, without it.
        #[arg(long, requires = "note")]
        changelog: Option<PathBuf>,
        /// The folder of a module or server that requires this one: its range starts at the new version. Repeat for more.
        #[arg(long)]
        consumer: Vec<PathBuf>,
    },
    /// Print what the changelog says under a version, as the notes of its release
    Changelog {
        /// The version, such as 0.3.0
        version: String,
        /// The changelog. CHANGELOG.md in the module's folder, without it.
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Fail when the module changed since its version was tagged and the version wasn't raised
    NeedsBump,
    /// Run the module on this computer, and again after every change
    Dev {
        /// The port of its page, or 0 for any free one
        #[arg(short, long, default_value_t = 0)]
        port: u16,
        /// Open the page in the browser
        #[arg(long)]
        open: bool,
    },
    /// Open WittyStudio, the page for making modules
    Studio {
        /// The port, or 0 for any free one
        #[arg(short, long, default_value_t = 0)]
        port: u16,
    },
    /// Run the module as an app of its own, over your own folders
    App {
        /// Files to open, or places in the app such as /settings
        open: Vec<String>,
        /// Open it in your browser, not in a window
        #[arg(long)]
        browser: bool,
        /// Where the app keeps its things, in place of the folder an installed one has
        #[arg(long)]
        data: Option<PathBuf>,
        /// Build the module's programs as for a release
        #[arg(long)]
        release: bool,
    },
    /// Try everything a host counts on, and measure what the module uses
    Test {
        /// Write the results as JUnit XML too
        #[arg(long)]
        junit: Option<PathBuf>,
    },
    /// Make, check, draw and test screens (WittyScreens)
    #[command(subcommand)]
    Screens(witty_screens_kit::cli::Command),
    /// Build the module's programs
    Build(Platforms),
    /// Make the package people install, in dist/
    Pack {
        #[command(flatten)]
        platforms: Platforms,
        /// Make the module's app for each platform in place of the package, with everything in it. It isn't signed.
        #[arg(long)]
        app: bool,
        /// The folder of programs the app brings for tool: permissions. tools/ in the module's folder, without it.
        #[arg(long, requires = "app")]
        tools: Option<PathBuf>,
        /// Make the app with a copy of the SDK on this computer
        #[arg(long, env = "WITTY_SDK")]
        sdk: Option<PathBuf>,
        /// Sign each package with this key
        #[arg(long, env = "WITTY_KEY")]
        key: Option<PathBuf>,
        /// Put the packages in this folder, in place of the module's dist/
        #[arg(long)]
        out: Option<PathBuf>,
        /// Make a testing or nightly build: the package's version is a date, and witty.json stays as it is
        #[arg(long, requires = "build", value_parser = ["testing", "nightly"])]
        channel: Option<String>,
        /// The day of that build, such as 2026-12-22. Today in UTC, without it.
        #[arg(long, requires = "channel", value_parser = pack::day)]
        date: Option<(u16, u8, u8)>,
        /// Which build of that day it is, from 1
        #[arg(long, requires = "channel", value_parser = clap::value_parser!(u32).range(1..))]
        build: Option<u32>,
    },
    /// Convert a signing key
    Key {
        #[command(subcommand)]
        command: KeyCommand,
    },
    /// Make a key to sign packages with
    Keygen {
        /// Where to write the private key. It must not be there yet.
        file: PathBuf,
    },
    /// Sign packages
    Sign {
        /// The packages
        #[arg(required = true)]
        packages: Vec<PathBuf>,
        /// The private key. WITTY_KEY without it, else .witty/release.key in your home folder.
        #[arg(long, env = "WITTY_KEY")]
        key: Option<PathBuf>,
    },
    /// Check that a package is whole and signed
    Verify {
        /// The package
        package: PathBuf,
        /// The public key it must be signed with
        #[arg(long)]
        key: Option<String>,
    },
    /// Withdraw a version of the module, so hosts stop offering it, and sign the list
    Withdraw {
        /// The version to withdraw
        version: String,
        /// broken: never installed on its own. security: refused, and stopped where it is in use.
        #[arg(long, value_enum)]
        severity: Severity,
        /// Why, in one line of at most 500 characters. People read it.
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        list: ListArgs,
    },
    /// Take a withdrawn version back, and sign the list again
    Restore {
        /// The version
        version: String,
        #[command(flatten)]
        list: ListArgs,
    },
    /// Make, sign and check the catalogue a store offers
    Catalog {
        #[command(subcommand)]
        command: CatalogCommand,
    },
    /// See whether this computer has what making modules needs
    Doctor,
    /// Say what an error code means, and what to do
    Explain {
        /// The code, such as WM1003. Every code, without one.
        code: Option<String>,
    },
    /// Print one of the published schemas
    Schema {
        /// Such as manifest, host-api, module-api or module-ui. Their names, without one.
        name: Option<String>,
    },
}

#[derive(clap::Args)]
struct Platforms {
    /// Platforms such as linux-x64, with commas. This computer's, without any.
    #[arg(long, value_delimiter = ',')]
    platform: Vec<Platform>,
    /// Every platform
    #[arg(long, conflicts_with = "platform")]
    all: bool,
}

impl Platforms {
    fn list(&self) -> Vec<Platform> {
        match (self.all, self.platform.is_empty()) {
            (true, _) => PLATFORMS.into(),
            (_, true) => vec![Platform::here()],
            _ => self.platform.clone(),
        }
    }
}

#[derive(Subcommand)]
enum KeyCommand {
    /// Write a PEM key of the old tools as the same key in today's form, so its public key stays
    Convert {
        /// The PEM key
        pem: PathBuf,
        /// Where to write the key. It must not be there yet.
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum CatalogCommand {
    /// List packages in the catalogue, or replace the entries they have there
    Add {
        /// Packages made by witty pack, and signed with their publisher's key
        #[arg(required = true)]
        packages: Vec<PathBuf>,
        /// The catalogue. It is made when it isn't there yet.
        #[arg(long)]
        catalog: PathBuf,
        /// Where the packages are downloaded from, a web address or a folder.
        /// https://github.com/<repo>/releases/download/v<version>, without it. Its icon and
        /// screenshots are put beside the catalogue, in images/.
        #[arg(long)]
        base: Option<String>,
        /// The changelog the entry's text comes from: the section of each package's version
        #[arg(long)]
        changelog: Option<PathBuf>,
        /// The address of the module's signed list of withdrawn versions
        #[arg(long)]
        withdrawn: Option<String>,
    },
    /// Sign the catalogue with the store's key, in the catalogue's file and .sig
    Sign {
        /// The catalogue
        #[arg(long)]
        catalog: PathBuf,
        /// The store's private key, as witty keygen made it
        #[arg(long, env = "WITTY_KEY")]
        key: PathBuf,
    },
    /// Check the catalogue's shape, order and signature, and report every problem
    Check {
        /// The catalogue
        #[arg(long)]
        catalog: PathBuf,
        /// The store's public key, as ed25519:... It must have signed the catalogue.
        #[arg(long = "pub")]
        public: Option<String>,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Severity {
    Broken,
    Security,
}

impl From<Severity> for withdrawals::Severity {
    fn from(s: Severity) -> Self {
        match s {
            Severity::Broken => Self::Broken,
            Severity::Security => Self::Security,
        }
    }
}

#[derive(clap::Args)]
struct ListArgs {
    /// The list of withdrawn versions. withdrawals.json in the module's folder, without it.
    #[arg(long)]
    list: Option<PathBuf>,
    /// The module's id, needed only when there is no list yet and no witty.json
    #[arg(long)]
    module: Option<String>,
    /// The private key of the module's publisher. The signature goes in the file of the list and .sig.
    #[arg(long, env = "WITTY_KEY")]
    key: PathBuf,
}

/// What a command came to: its result as JSON, and whether it found something wrong.
struct Done {
    json: Value,
    text: String,
    code: u8,
}

impl Done {
    fn ok(json: Value, text: impl Into<String>) -> Self {
        Self { json, text: text.into(), code: 0 }
    }

    fn found(found: Vec<Diagnostic>, strict: bool) -> Self {
        let text = found.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        // A missing toolchain isn't the module's mistake.
        let code = if found.iter().any(|d| ["WM6003", "WM5010", "WM6018"].contains(&d.code.as_str())) { 3 } else { 1 };
        let r = Report::new("witty", found, strict);
        let sum = match (r.errors, r.warnings) {
            (0, 0) => "Nothing is wrong.".to_owned(),
            (e, w) => format!("{e} error{}, {w} warning{}.", if e == 1 { "" } else { "s" }, if w == 1 { "" } else { "s" }),
        };
        let text = if text.is_empty() { sum } else { format!("{}\n\n{sum}", text.trim_end()) };
        Self { code: if r.ok { 0 } else { code }, json: json!(r), text }
    }
}

impl From<Vec<Diagnostic>> for Done {
    fn from(d: Vec<Diagnostic>) -> Self {
        Self::found(d, false)
    }
}
impl From<Diagnostic> for Done {
    fn from(d: Diagnostic) -> Self {
        Self::found(vec![d], false)
    }
}

fn main() -> ExitCode {
    let c = Cli::parse();
    // A window belongs on the program's first thread, and the app has a runtime of its own.
    if let Command::App { open, browser, data, release } = c.command {
        return shown(app(&c.dir, open, browser || c.ci, data, release).unwrap_or_else(|d| d), c.json);
    }
    match tokio::runtime::Runtime::new() {
        Ok(rt) => rt.block_on(start(c)),
        Err(e) => {
            eprintln!("witty couldn't start: {e}");
            ExitCode::from(3)
        }
    }
}

/// `witty app`: builds the module and runs it as its app until that is closed.
fn app(dir: &std::path::Path, open: Vec<String>, browser: bool, data: Option<PathBuf>, release: bool) -> Result<Done, Done> {
    let failed = |text: String| Done { json: json!({"error": text}), text, code: 3 };
    let project = project::open(dir)?;
    let programs = project.programs(release, &mut say)?;
    let (processes, own): (BTreeMap<_, _>, BTreeMap<_, _>) =
        programs.into_iter().partition(|(n, _)| project.manifest.processes.contains_key(n));
    let commands = processes.into_iter().map(|(n, p)| (n, vec![p.to_string_lossy().into_owned()])).collect();
    let dir = std::path::absolute(&project.dir).map_err(|e| failed(format!("{}: {e}", project.dir.display())))?;
    let data = data.map(|d| std::path::absolute(&d).unwrap_or(d));
    let setup = witty_app::Setup::with(dir, project.manifest, project.routes, commands, own, data).map_err(failed)?;
    let at = setup.data.clone();
    say(&format!("{} keeps its things in {}", setup.name(), at.display()));
    witty_app::run(witty_app::Start { setup, open, browser }).map_err(failed)?;
    Ok(Done::ok(json!({ "data": at }), "The app is closed."))
}

async fn start(c: Cli) -> ExitCode {
    let json = c.json;
    if let Command::Screens(command) = c.command {
        return witty_screens_kit::cli::run(command, &c.dir, json).await;
    }
    let d = tokio::select! {
        d = run(c) => d.unwrap_or_else(|d| d),
        _ = tokio::signal::ctrl_c() => return ExitCode::from(130),
    };
    shown(d, json)
}

fn shown(d: Done, json: bool) -> ExitCode {
    if json {
        println!("{}", serde_json::to_string_pretty(&d.json).expect("it is JSON"));
    } else if d.code == 0 {
        println!("{}", d.text);
    } else {
        eprintln!("{}", d.text);
    }
    ExitCode::from(d.code)
}

fn say(line: &str) {
    eprintln!("{line}");
}

async fn run(c: Cli) -> Result<Done, Done> {
    let dir = c.dir;
    Ok(match c.command {
        Command::New { folder, template, name, publisher, sdk } => {
            let folder = std::path::absolute(&folder).unwrap_or(folder);
            let files = new::new(&new::New { dir: folder.clone(), template, name, publisher, sdk })?;
            let text = format!("Made {} with {} files. Next:\n\n  cd {}\n  witty dev", folder.display(), files.len(), folder.display());
            Done::ok(json!({"folder": folder, "files": files}), text)
        }
        Command::Workflows { force, tool } => {
            let files = new::workflows(&dir, force, tool.as_deref())?;
            let text =
                if files.is_empty() { "Everything is as it should be already.".to_owned() } else { format!("Wrote {}", files.join(", ")) };
            Done::ok(json!({"folder": dir, "files": files}), text)
        }
        Command::Changelog { version, file } => {
            let file = file.unwrap_or_else(|| dir.join("CHANGELOG.md"));
            let md = std::fs::read_to_string(&file).map_err(|e| Done {
                json: json!({"error": e.to_string()}),
                text: format!("{}: {e}", file.display()),
                code: 3,
            })?;
            let notes = catalog::changelog_for(&md, version.trim_start_matches('v'));
            if notes.is_empty() {
                let text = format!("{} has nothing under {version}", file.display());
                return Err(Done { json: json!({"error": text, "version": version}), text, code: 1 });
            }
            Done::ok(json!({"version": version, "notes": notes}), notes)
        }
        Command::Check { folders, strict, server, line } => {
            let many = folders.len() > 1;
            let folders = if folders.is_empty() { vec![dir] } else { folders };
            let mut all = vec![];
            for dir in folders {
                let (project, mut found) = project::check(&dir);
                if let (Some(p), Some(server)) = (&project, &server) {
                    found.extend(project::check_server(&dir, &p.manifest, server, line.as_deref()).map_err(usage)?);
                }
                if many {
                    // Say which module each is in.
                    for d in &mut found {
                        d.file = format!("{}/{}", dir.display(), d.file);
                    }
                }
                all.extend(found);
            }
            Done::found(all, strict)
        }
        Command::Bump { to, note, changelog, consumer } => {
            let by = bump::Bump::parse(&to).map_err(usage)?;
            let b = bump::bump(&dir, &by, note.as_deref(), changelog.as_deref(), &consumer)?;
            let mut text = vec![format!("{} to {}", b.from, b.to)];
            text.extend(b.files.iter().map(|f| format!("  changed {}", f.display())));
            text.extend(b.changelog.iter().map(|f| format!("  added an entry to {}", f.display())));
            text.extend(b.consumers.iter().map(|(f, r)| format!("  {} now asks for {r}", f.display())));
            let consumers: Vec<_> = b.consumers.iter().map(|(f, r)| json!({"folder": f, "range": r})).collect();
            Done::ok(
                json!({"from": b.from, "to": b.to, "files": b.files, "changelog": b.changelog, "consumers": consumers}),
                text.join("\n"),
            )
        }
        Command::NeedsBump => {
            let found = needs_bump::needs_bump(&dir)?;
            Done::ok(json!({"ok": true, "tag": found.tag(), "state": found.state()}), found.to_string())
        }
        Command::Dev { port, open } => dev(Some(dir), port, open && !c.ci, c.json).await?,
        Command::Studio { port } => dev(dir.join("witty.json").is_file().then_some(dir), port, !c.ci, c.json).await?,
        Command::Test { junit } => test(&dir, junit).await?,
        Command::Build(p) => {
            let project = project::open(&dir)?;
            let mut all = vec![];
            for to in p.list() {
                for (name, program) in build::all(&project, to, true, &mut say)? {
                    all.push(json!({"process": name, "platform": to.to_string(), "program": program}));
                }
            }
            let text: Vec<&str> = all.iter().filter_map(|a| a["program"].as_str()).collect();
            Done::ok(json!({ "programs": all }), text.join("\n"))
        }
        Command::Pack { platforms, app, tools, sdk, key, out, channel, date, build } => {
            let project = project::open(&dir)?;
            let dated = match (channel, build) {
                (Some(c), Some(build)) => {
                    Some(pack::Dated { channel: c.parse().map_err(usage)?, date: date.unwrap_or_else(pack::today), build })
                }
                _ => None,
            };
            if app {
                return packed_apps(&project, &platforms, app::AppOptions { dated, tools, sdk }, out.as_deref());
            }
            let (version, line) = match &dated {
                Some(d) => pack::dated(&project.manifest.version, d).map(|(r, l)| (r, Some(l.to_string())))?,
                None => (project.manifest.version.parse::<Release>().map_err(usage)?, project.manifest.said_line().map(str::to_owned)),
            };
            let mut all = vec![];
            // Without a program, one package is for every platform.
            let to = if project.manifest.processes.is_empty() { vec![Platform::here()] } else { platforms.list() };
            let mut left_out = vec![];
            for to in to {
                let file = match pack::pack(&project, to, dated.as_ref(), &mut say) {
                    Ok(f) => f,
                    // With --all, a system a helper has no program for is left out.
                    Err(found) if platforms.all && found.iter().all(|d| d.code == "WM1040") => {
                        say(&format!("Left out {to}: there is no program for it"));
                        left_out.push(found);
                        continue;
                    }
                    Err(found) => return Err(found.into()),
                };
                if let Some(k) = &key {
                    pack::sign(&file, k)?;
                }
                all.push(match &out {
                    Some(out) => moved(&file, out).map_err(|e| Done {
                        json: json!({"error": e.to_string()}),
                        text: format!("{}: {e}", out.display()),
                        code: 3,
                    })?,
                    None => file,
                });
            }
            if all.is_empty() {
                return Err(left_out.into_iter().flatten().collect::<Vec<_>>().into());
            }
            let text: Vec<String> = all.iter().map(|f| f.display().to_string()).collect();
            Done::ok(
                json!({"packages": all, "signed": key.is_some(), "version": version, "channel": version.channel(), "line": line}),
                text.join("\n"),
            )
        }
        Command::Screens(_) | Command::App { .. } => unreachable!("main runs it"),
        Command::Key { command: KeyCommand::Convert { pem, out } } => {
            let fail = |text: String| Done { json: json!({"error": text}), text, code: 3 };
            let text = std::fs::read_to_string(&pem).map_err(|e| fail(format!("{}: {e}", pem.display())))?;
            let (private, public) = pack::convert_pem(&text).map_err(|e| fail(format!("{}: {e}", pem.display())))?;
            write_private(&out, &private).map_err(|e| fail(format!("{}: {e}", out.display())))?;
            let text = format!("Wrote the same key to {}. Its public key stays {public}.", out.display());
            Done::ok(json!({"file": out, "public": public}), text)
        }
        Command::Keygen { file } => {
            let (private, public) = pack::keygen();
            write_private(&file, &private).map_err(|e| Done {
                json: json!({"error": e.to_string()}),
                text: format!("{}: {e}", file.display()),
                code: 3,
            })?;
            let text = format!(
                "Wrote the private key to {}. Keep it secret, and keep a copy: without it you can't release updates.\n\nPublic key: {public}",
                file.display()
            );
            Done::ok(json!({"file": file, "public": public}), text)
        }
        Command::Sign { packages, key } => {
            let key = key.or_else(default_key).ok_or_else(|| {
                usage("there is no key: give --key, set WITTY_KEY, or keep one in .witty/release.key in your home folder".into())
            })?;
            let mut by = String::new();
            for p in &packages {
                by = pack::sign(p, &key)?;
            }
            Done::ok(json!({"packages": packages, "public": by}), format!("Signed {} with {by}", packages.len()))
        }
        Command::Verify { package, key } => {
            let (m, by) = pack::verify(&package, key.as_deref())?;
            let text = format!("{} {} is whole, and signed with {by}", m.name, m.version);
            Done::ok(json!({"id": m.id, "version": m.version, "line": m.said_line(), "publisher": m.publisher, "public": by}), text)
        }
        Command::Withdraw { version, severity, reason, list: l } => {
            let file = withdraw::list_file(&dir, l.list.as_deref());
            let c = withdraw::withdraw(&dir, &file, l.module.as_deref(), &version, severity.into(), &reason, &l.key)?;
            let text = format!("Withdrew {version} in {}, and signed it with {}", file.display(), c.public);
            Done::ok(json!({"list": file, "signature": c.sig, "public": c.public, "version": version, "withdrawn": c.list.withdrawn}), text)
        }
        Command::Restore { version, list: l } => {
            let file = withdraw::list_file(&dir, l.list.as_deref());
            let c = withdraw::restore(&dir, &file, l.module.as_deref(), &version, &l.key)?;
            let text = format!("Took {version} off {}, and signed it with {}", file.display(), c.public);
            Done::ok(json!({"list": file, "signature": c.sig, "public": c.public, "version": version, "withdrawn": c.list.withdrawn}), text)
        }
        Command::Catalog { command } => match command {
            CatalogCommand::Add { packages, catalog: file, base, changelog, withdrawn } => {
                let all = catalog::add(&file, &packages, base.as_deref(), changelog.as_deref(), withdrawn.as_deref())?;
                let text: Vec<String> = all
                    .iter()
                    .map(|a| {
                        format!(
                            "{} {} ({}) for {} {} in {}",
                            a.id,
                            a.version,
                            a.channel.name(),
                            a.platform,
                            if a.replaced { "replaced" } else { "listed" },
                            file.display()
                        )
                    })
                    .collect();
                let list: Vec<_> = all
                    .iter()
                    .map(|a| json!({"id": a.id, "version": a.version, "channel": a.channel, "platform": a.platform, "url": a.url, "replaced": a.replaced, "newModule": a.new_module}))
                    .collect();
                let text = format!("{}\nSign it again with: witty catalog sign --catalog {} --key <file>", text.join("\n"), file.display());
                Done::ok(json!({"catalog": file, "added": list}), text)
            }
            CatalogCommand::Sign { catalog: file, key } => {
                let public = catalog::sign(&file, &key)?;
                Done::ok(json!({"catalog": file, "public": public}), format!("Signed {} with {public}", file.display()))
            }
            CatalogCommand::Check { catalog: file, public } => {
                let c = catalog::check(&file, public.as_deref());
                if !c.problems.is_empty() {
                    return Err(Done::found(c.problems, false));
                }
                let by = c.public.unwrap_or_default();
                let text = format!("{}: {} modules, {} versions, signed with {by}", file.display(), c.modules, c.versions);
                Done::ok(json!({"ok": true, "modules": c.modules, "versions": c.versions, "public": by}), text)
            }
        },
        Command::Doctor => {
            let all = doctor::doctor().await;
            let mark = |f: &doctor::Finding| {
                if f.ok {
                    "ok     "
                } else if f.needed {
                    "missing"
                } else {
                    "-      "
                }
            };
            let text: Vec<String> = all.iter().map(|f| format!("{}  {:<22} {}", mark(f), f.what, f.detail)).collect();
            let code = if all.iter().any(|f| f.needed && !f.ok) { 3 } else { 0 };
            Done { json: json!({"ok": code == 0, "findings": all}), text: text.join("\n"), code }
        }
        Command::Explain { code: None } => {
            let all: Vec<_> = witty_engine::codes().collect();
            let text: Vec<String> = all.iter().map(|c| format!("{}  {}", c.code, c.title)).collect();
            Done::ok(json!(all.iter().map(|c| json!({"code": c.code, "title": c.title})).collect::<Vec<_>>()), text.join("\n"))
        }
        Command::Explain { code: Some(code) } => match witty_engine::explain(&code) {
            Some(c) => Done::ok(
                json!({"code": c.code, "title": c.title, "explain": c.explain, "fix": c.fix}),
                format!("{}: {}\n\n{}\n\n{}", c.code, c.title, c.explain, c.fix),
            ),
            None => return Err(usage(format!("there is no code {code}. witty explain lists them all."))),
        },
        Command::Schema { name: None } => {
            let names: Vec<&str> =
                witty_schemas::ALL.iter().map(|(n, _)| *n).chain(witty_screens_kit::generate::schemas().iter().map(|(n, _)| *n)).collect();
            Done::ok(json!(names), names.join("\n"))
        }
        Command::Schema { name: Some(name) } => match witty_schemas::ALL.iter().find(|(n, _)| *n == name) {
            Some((_, text)) => Done::ok(serde_json::from_str(text).unwrap_or_default(), text.trim_end()),
            None if witty_screens_kit::generate::schema_of(&name).is_some() => {
                let schema = witty_screens_kit::generate::schema_of(&name).cloned().unwrap_or_default();
                let text = serde_json::to_string_pretty(&schema).unwrap_or_default();
                Done::ok(schema, text)
            }
            None => return Err(usage(format!("there is no schema {name}. witty schema lists them all."))),
        },
    })
}

/// The key `sign` takes when none is named: `.witty/release.key` in the home folder, when it is
/// there.
fn default_key() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".witty/release.key")).filter(|k| k.is_file())
}

/// Moves a package into another folder, which may be on another disk.
fn moved(file: &std::path::Path, out: &std::path::Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(out)?;
    let to = out.join(file.file_name().unwrap_or_default());
    std::fs::copy(file, &to)?;
    std::fs::remove_file(file)?;
    Ok(to)
}

/// `witty pack --app`: the module's app for each platform.
fn packed_apps(p: &project::Project, platforms: &Platforms, o: app::AppOptions, out: Option<&std::path::Path>) -> Result<Done, Done> {
    let mut all = vec![];
    for to in platforms.list() {
        let file = app::pack(p, to, &o, &mut say)?;
        all.push(match out {
            Some(out) => moved(&file, out).map_err(|e| Done {
                json: json!({"error": e.to_string()}),
                text: format!("{}: {e}", out.display()),
                code: 3,
            })?,
            None => file,
        });
    }
    let text: Vec<String> = all.iter().map(|f| f.display().to_string()).collect();
    Ok(Done::ok(json!({"apps": all, "signed": false}), text.join("\n")))
}

fn usage(text: String) -> Done {
    Done { json: json!({ "error": text }), text, code: 2 }
}

/// Writes a file only this account can read, and never over one that is there.
fn write_private(file: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(file)?, text.as_bytes())
}

async fn test(dir: &std::path::Path, junit: Option<PathBuf>) -> Result<Done, Done> {
    let p = project::open(dir)?;
    // As it is released: a debug program says nothing about what people will run.
    let programs = p.programs(true, &mut say)?;
    let colour = std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let r = conformance::test(&p, &programs, &mut |t| {
        let (mark, c) = match t.outcome {
            Outcome::Passed => ("passed ", "32"),
            Outcome::Failed => ("FAILED ", "31"),
            Outcome::Skipped => ("skipped", "2"),
            Outcome::Warned => ("warning", "33"),
        };
        let mark = if colour { format!("\x1b[{c}m{mark}\x1b[0m") } else { mark.into() };
        eprintln!("{mark}  {} ({} ms)", t.title, t.ms);
        t.found.iter().for_each(|f| eprintln!("         {f}"));
    })
    .await
    .map_err(|e| Done { json: json!(e), text: e.to_string(), code: 3 })?;
    if let Some(f) = junit {
        std::fs::write(&f, r.junit()).map_err(|e| Done {
            json: json!({"error": e.to_string()}),
            text: format!("{}: {e}", f.display()),
            code: 3,
        })?;
    }
    let mb = |b: u64| b as f64 / 1_048_576.0;
    let used: Vec<String> = r
        .used
        .iter()
        .map(|(n, u)| {
            format!(
                "{n}: {:.1} MB idle, {:.1} MB at most, of {:.0} MB; {} ms of CPU to start; {:.2}% of a core idle",
                mb(u.idle_memory),
                mb(u.peak_memory),
                mb(u.budget),
                u.start_cpu_ms,
                u.idle_cpu * 100.0
            )
        })
        .collect();
    let end = if r.ok { "Every host can count on it." } else { "It isn't ready: see what failed above." };
    Ok(Done { json: json!(r), text: format!("{}\n{end}", used.join("\n")), code: u8::from(!r.ok) })
}

async fn dev(dir: Option<PathBuf>, port: u16, open: bool, json: bool) -> Result<Done, Done> {
    let failed = |e: std::io::Error| Done { json: json!({"error": e.to_string()}), text: e.to_string(), code: 3 };
    let s = Studio::default();
    let mut news = s.follow();
    let server = witty_studio::serve(s.clone(), port).await.map_err(failed)?;
    if json {
        println!("{}", json!({"what": "page", "is": server.url}));
    } else {
        println!("WittyStudio: {}", server.url);
    }
    if open {
        browse(&server.url);
    }
    if let Some(d) = dir {
        if !d.join("witty.json").is_file() {
            return Err(Done::found(project::check(&d).1, false));
        }
        s.open(&d).await.map_err(failed)?;
        let s = s.clone();
        tokio::spawn(async move { s.start().await });
    }
    let show = async {
        loop {
            match news.recv().await {
                Ok(n) if json => println!("{}", serde_json::to_string(&n).unwrap_or_default()),
                Ok(n) => print(&n),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                Err(_) => {}
            }
        }
    };
    tokio::select! {
        () = show => {}
        _ = tokio::signal::ctrl_c() => eprintln!("\nStopping"),
    }
    s.stop().await;
    server.stop();
    Ok(Done { json: Value::Null, text: String::new(), code: 130 })
}

fn print(n: &News) {
    match n {
        News::Say(l) => println!("{l}"),
        News::Problems(all) => all.iter().for_each(|d| println!("{d}")),
        News::Test(t) => println!("{:?}  {}", t.outcome, t.title),
        News::Entry(e) => {
            let d = &e.data;
            let text = |k: &str| d[k].as_str().unwrap_or_default().to_owned();
            let bad = if d["problem"].is_string() { format!("  {}", text("problem")) } else { String::new() };
            let line = match e.kind {
                Kind::Log => format!("{:<5} {}", text("level"), text("text")),
                Kind::State => format!("{} {}", text("state"), text("why")),
                Kind::RouteCall => format!("{} {} {} ({} ms){bad}", text("method"), text("path"), d["status"], d["ms"]),
                Kind::HostCall => match d["refused"].as_str() {
                    Some(why) => format!("asked the host for {}, refused: {why}", text("operation")),
                    None => format!("asked the host for {}", text("operation")),
                },
                Kind::Event => format!("event {}{bad}", text("type")),
                Kind::Network => match d["refused"].as_str() {
                    Some(why) => format!("connection to {}:{} refused: {why}", text("host"), d["port"]),
                    None => format!("connected to {}:{}", text("host"), d["port"]),
                },
                Kind::Emitted => format!("sent the event {}", text("type")),
                Kind::Job => format!("job {} {}{bad}", text("job"), text("state")),
                Kind::Check => format!("check {} {}{bad}", text("check"), text("state")),
                Kind::Notification => format!("notification: {}", text("title")),
            };
            println!("{:<8} {}", e.process, line.trim_end());
        }
        News::Changed | News::Reload => {}
    }
}

fn browse(url: &str) {
    let mut c = match std::env::consts::OS {
        "macos" => std::process::Command::new("open"),
        "windows" => {
            let mut c = std::process::Command::new("rundll32");
            c.arg("url.dll,FileProtocolHandler");
            c
        }
        _ => std::process::Command::new("xdg-open"),
    };
    let _ = c.arg(url).spawn(); // the address is printed too
}
