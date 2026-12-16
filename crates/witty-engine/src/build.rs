// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Building a module's processes.

use crate::{WM6001, WM6002, WM6003, project::Project};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fmt,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    str::FromStr,
};
use witty_diag::{Diagnostic, pointer};
use witty_manifest::FILE;

/// A system and processor a module is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// `macos`, `linux` or `windows`.
    pub os: &'static str,
    /// `x64` or `arm64`.
    pub arch: &'static str,
    /// What Rust calls it.
    pub target: &'static str,
}

/// Every platform WittyMediaServer runs on. Linux programs carry their own C library, so one
/// works on every distribution.
pub const PLATFORMS: [Platform; 6] = [
    Platform { os: "linux", arch: "x64", target: "x86_64-unknown-linux-musl" },
    Platform { os: "linux", arch: "arm64", target: "aarch64-unknown-linux-musl" },
    Platform { os: "macos", arch: "x64", target: "x86_64-apple-darwin" },
    Platform { os: "macos", arch: "arm64", target: "aarch64-apple-darwin" },
    Platform { os: "windows", arch: "x64", target: "x86_64-pc-windows-msvc" },
    Platform { os: "windows", arch: "arm64", target: "aarch64-pc-windows-msvc" },
];

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.os, self.arch)
    }
}

impl FromStr for Platform {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let all = PLATFORMS.map(|p| p.to_string()).join(", ");
        PLATFORMS.into_iter().find(|p| p.to_string() == s).ok_or(format!("{s} isn't one of {all}"))
    }
}

impl Platform {
    /// This computer's.
    pub fn here() -> Self {
        let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
        let os = if cfg!(windows) { "windows" } else { std::env::consts::OS };
        PLATFORMS.into_iter().find(|p| p.os == os && p.arch == arch).unwrap_or(PLATFORMS[0])
    }

    /// A program's file name there.
    pub fn file(&self, name: &str) -> String {
        if self.os == "windows" { format!("{name}.exe") } else { name.into() }
    }
}

/// Builds every process of a module, and gives the program of each.
pub fn all(p: &Project, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<BTreeMap<String, PathBuf>, Vec<Diagnostic>> {
    let mut out = BTreeMap::new();
    for name in p.manifest.processes.keys() {
        out.insert(name.clone(), one(p, name, to, release, say).map_err(|d| vec![d])?);
    }
    Ok(out)
}

fn one(p: &Project, name: &str, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<PathBuf, Diagnostic> {
    let at = pointer!["processes", name];
    match p.manifest.build.get(name) {
        Some(b) if b.kind == "command" => command(p, name, &b.command, to, say),
        Some(b) => cargo(p, name, if b.main.is_empty() { name } else { &b.main }, to, release, say),
        None if p.dir.join("Cargo.toml").is_file() => cargo(p, name, name, to, release, say),
        None => Err(Diagnostic::new(&WM6002, format!("nothing says how to build {name}")).at(FILE, at)),
    }
}

fn failed(name: &str, why: impl fmt::Display) -> Diagnostic {
    Diagnostic::new(&WM6001, format!("{name}: {why}")).at(FILE, pointer!["processes", name])
}

/// Runs a program, passing on what it prints to standard error, and gives its output's lines.
fn run(mut c: Command, say: &mut dyn FnMut(&str), mut line: impl FnMut(&str)) -> Result<bool, String> {
    let program = c.get_program().to_string_lossy().into_owned();
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{program}: {e}"))?;
    let out = child.stdout.take().expect("it is piped");
    let mut err = child.stderr.take().expect("it is piped");
    // Both are read at once, or a program that fills one would wait forever.
    let errors = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = err.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    BufReader::new(out).lines().map_while(Result::ok).for_each(|l| line(&l));
    let ok = child.wait().map_err(|e| e.to_string())?.success();
    let errors = errors.join().unwrap_or_default();
    if !ok {
        errors.lines().for_each(say);
    }
    Ok(ok)
}

fn cargo(p: &Project, name: &str, bin: &str, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<PathBuf, Diagnostic> {
    let here = to == Platform::here();
    // A module must not be built with what this tool was started with.
    let mut c = Command::new("cargo");
    c.current_dir(&p.dir).args(["build", "--message-format=json-render-diagnostics", "--bin", bin]);
    if release {
        c.arg("--release");
    }
    // This computer's own C library is right for a program that is only run here.
    if !here || (release && to.os == "linux") {
        let installed = Command::new("rustup").args(["target", "list", "--installed"]).output().map(|o| o.stdout).unwrap_or_default();
        if !installed.is_empty() && !String::from_utf8_lossy(&installed).lines().any(|l| l == to.target) {
            let d = Diagnostic::new(&WM6003, format!("{name} can't be built for {to} here: rustup doesn't have {}", to.target));
            return Err(d.at(FILE, pointer!["processes", name]).fix(format!("Run: rustup target add {}", to.target)));
        }
        c.args(["--target", to.target]);
    }
    say(&format!("Building {name} for {to}"));
    let mut made = None;
    let ok = run(c, say, |l| {
        let Ok(v) = serde_json::from_str::<Value>(l) else { return };
        if v["reason"] == "compiler-artifact" && v["target"]["name"] == bin && v["target"]["kind"][0] == "bin" {
            made = v["executable"].as_str().map(PathBuf::from);
        }
    });
    match ok.map_err(|e| failed(name, e))? {
        true => made.ok_or_else(|| failed(name, format!("cargo made no program called {bin}"))),
        false => Err(failed(name, "cargo stopped with an error")),
    }
}

fn command(p: &Project, name: &str, command: &[String], to: Platform, say: &mut dyn FnMut(&str)) -> Result<PathBuf, Diagnostic> {
    let out = p.own().join("build").join(to.to_string()).join(to.file(name));
    let folder = out.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder).map_err(|e| failed(name, e))?;
    let (program, args) = command.split_first().ok_or_else(|| failed(name, "its build has no command"))?;
    let mut c = Command::new(program);
    c.args(args).current_dir(&p.dir).env("WITTY_OS", to.os).env("WITTY_ARCH", to.arch).env("WITTY_OUT", &out);
    say(&format!("Building {name} for {to}"));
    let mut printed = Vec::new();
    let ok = run(c, say, |l| printed.push(l.to_owned())).map_err(|e| failed(name, e))?;
    if !ok {
        printed.iter().for_each(|l| say(l));
        return Err(failed(name, "its build command stopped with an error"));
    }
    if out.is_file() { Ok(out) } else { Err(failed(name, format!("its build command left nothing at WITTY_OUT, {}", out.display()))) }
}
