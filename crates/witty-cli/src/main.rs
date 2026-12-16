// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The `witty` command. Each command calls `witty-engine` and shows what comes back.
//!
//! It ends with 0 when all is well, 1 when a check or test found something wrong, 2 for a mistake
//! in the command itself, 3 when this computer lacks something, and 130 when it is interrupted.

use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{io::IsTerminal, path::PathBuf, process::ExitCode};
use witty_diag::{Diagnostic, Report};
use witty_engine::{
    build::{self, PLATFORMS, Platform},
    conformance::{self, Outcome},
    doctor, new, pack, project,
};
use witty_host::Kind;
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
    /// Find mistakes without running the module
    Check {
        /// Fail on warnings too
        #[arg(long)]
        strict: bool,
    },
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
        /// Sign each package with this key
        #[arg(long, env = "WITTY_KEY")]
        key: Option<PathBuf>,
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
        /// The private key
        #[arg(long, env = "WITTY_KEY")]
        key: PathBuf,
    },
    /// Check that a package is whole and signed
    Verify {
        /// The package
        package: PathBuf,
        /// The public key it must be signed with
        #[arg(long)]
        key: Option<String>,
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
        /// Such as manifest, host-api or module-ui. Their names, without one.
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
        let code = if found.iter().any(|d| ["WM6003", "WM5010"].contains(&d.code.as_str())) { 3 } else { 1 };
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

#[tokio::main]
async fn main() -> ExitCode {
    let c = Cli::parse();
    let json = c.json;
    if let Command::Screens(command) = c.command {
        return witty_screens_kit::cli::run(command, &c.dir, json).await;
    }
    let d = tokio::select! {
        d = run(c) => d.unwrap_or_else(|d| d),
        _ = tokio::signal::ctrl_c() => return ExitCode::from(130),
    };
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
        Command::Check { strict } => Done::found(project::check(&dir).1, strict),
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
        Command::Pack { platforms, key } => {
            let project = project::open(&dir)?;
            let mut all = vec![];
            // Without a program, one package is for every platform.
            let to = if project.manifest.processes.is_empty() { vec![Platform::here()] } else { platforms.list() };
            for to in to {
                let file = pack::pack(&project, to, &mut say)?;
                if let Some(k) = &key {
                    pack::sign(&file, k)?;
                }
                all.push(file);
            }
            let text: Vec<String> = all.iter().map(|f| f.display().to_string()).collect();
            Done::ok(json!({"packages": all, "signed": key.is_some()}), text.join("\n"))
        }
        Command::Screens(_) => unreachable!("main runs it"),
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
            let mut by = String::new();
            for p in &packages {
                by = pack::sign(p, &key)?;
            }
            Done::ok(json!({"packages": packages, "public": by}), format!("Signed {} with {by}", packages.len()))
        }
        Command::Verify { package, key } => {
            let (m, by) = pack::verify(&package, key.as_deref())?;
            let text = format!("{} {} is whole, and signed with {by}", m.name, m.version);
            Done::ok(json!({"id": m.id, "version": m.version, "publisher": m.publisher, "public": by}), text)
        }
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
