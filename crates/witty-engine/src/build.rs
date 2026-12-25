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
    /// `macos`, `linux`, `windows` or `freebsd`.
    pub os: &'static str,
    /// `x64` or `arm64`, and on Linux also `armv7` or `x86` (32-bit).
    pub arch: &'static str,
    /// What Rust calls it.
    pub target: &'static str,
}

/// Every platform WittyMediaServer runs on. Linux programs carry their own C library, so one
/// works on every distribution. A helper (`helper: true`) and a program with `loadsLibraries` are the exception: see
/// [`Platform::helper_target`].
pub const PLATFORMS: [Platform; 9] = [
    Platform { os: "linux", arch: "x64", target: "x86_64-unknown-linux-musl" },
    Platform { os: "linux", arch: "arm64", target: "aarch64-unknown-linux-musl" },
    Platform { os: "linux", arch: "armv7", target: "armv7-unknown-linux-musleabihf" },
    Platform { os: "linux", arch: "x86", target: "i686-unknown-linux-musl" },
    Platform { os: "macos", arch: "x64", target: "x86_64-apple-darwin" },
    Platform { os: "macos", arch: "arm64", target: "aarch64-apple-darwin" },
    Platform { os: "windows", arch: "x64", target: "x86_64-pc-windows-msvc" },
    Platform { os: "windows", arch: "arm64", target: "aarch64-pc-windows-msvc" },
    // FreeBSD on arm64 has no Rust standard library to build with.
    Platform { os: "freebsd", arch: "x64", target: "x86_64-unknown-freebsd" },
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
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "arm" => "armv7",
            "x86" => "x86",
            _ => "x64",
        };
        // Rust calls them `macos`, `linux`, `windows` and `freebsd` too.
        let os = std::env::consts::OS;
        PLATFORMS.into_iter().find(|p| p.os == os && p.arch == arch).unwrap_or(PLATFORMS[0])
    }

    /// The Rust target a helper process is built for: on Linux the system's C library (glibc),
    /// so it can load the module's bundled shared libraries, which a static musl program can't.
    /// Elsewhere the platform's own.
    pub fn helper_target(&self) -> &'static str {
        match self.target {
            "x86_64-unknown-linux-musl" => "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl" => "aarch64-unknown-linux-gnu",
            "armv7-unknown-linux-musleabihf" => "armv7-unknown-linux-gnueabihf",
            "i686-unknown-linux-musl" => "i686-unknown-linux-gnu",
            t => t,
        }
    }

    /// A program's file name there.
    pub fn file(&self, name: &str) -> String {
        if self.os == "windows" { format!("{name}.exe") } else { name.into() }
    }
}

/// Builds every process of a module and every other program of its own that it starts, and gives the
/// program of each.
pub fn all(p: &Project, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<BTreeMap<String, PathBuf>, Vec<Diagnostic>> {
    Ok(built(p, to, release, say)?.into_iter().map(|(n, b)| (n, b.program)).collect())
}

/// A program that was built, or found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// The program.
    pub program: PathBuf,
    /// The `Cargo.toml` of the package cargo built it from, and the Rust target it was built for
    /// (`None`: this computer's). Nothing for a program a command made or one put in the module.
    pub cargo: Option<(PathBuf, Option<&'static str>)>,
}

/// Builds every process of a module, and says how each was made. A helper is built for
/// [`Platform::helper_target`]; one with no build entry and no `Cargo.toml` is the program the
/// module has under `bundled/<platform>/`.
pub fn built(p: &Project, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<BTreeMap<String, Built>, Vec<Diagnostic>> {
    let mut out = BTreeMap::new();
    for name in p.manifest.processes.keys() {
        out.insert(name.clone(), one(p, name, to, release, say).map_err(|d| vec![d])?);
    }
    for name in p.manifest.own_programs() {
        out.insert(name.to_owned(), own(p, name, to, release, say).map_err(|d| vec![d])?);
    }
    Ok(out)
}

/// A program the module starts that is no process of it: built as `build` says, or found under
/// `bundled/<platform>/`, or a cargo binary of that name.
fn own(p: &Project, name: &str, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<Built, Diagnostic> {
    let there = p.dir.join(witty_manifest::BUNDLED).join(to.to_string()).join(to.file(name));
    match p.manifest.build.get(name) {
        Some(b) if b.kind == "command" => command(p, name, &b.command, to, say).map(|program| Built { program, cargo: None }),
        Some(b) => cargo(p, name, if b.main.is_empty() { name } else { &b.main }, to, release, say),
        None if there.is_file() => Ok(Built { program: there, cargo: None }),
        None if p.dir.join("Cargo.toml").is_file() => cargo(p, name, name, to, release, say),
        None => Err(Diagnostic::new(&WM6002, format!("nothing says how to build the program {name}, and there is no {}", there.display()))
            .at(FILE, "/permissions")),
    }
}

fn one(p: &Project, name: &str, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<Built, Diagnostic> {
    let at = pointer!["processes", name];
    let process = &p.manifest.processes[name];
    let plain = |program| Built { program, cargo: None };
    match p.manifest.build.get(name) {
        Some(b) if b.kind == "command" => command(p, name, &b.command, to, say).map(plain),
        Some(b) => cargo(p, name, if b.main.is_empty() { name } else { &b.main }, to, release, say),
        None if p.dir.join("Cargo.toml").is_file() => cargo(p, name, name, to, release, say),
        None if process.helper => {
            let there = p.dir.join(process.folder(&to.to_string())).join(to.file(process.program(name)));
            if there.is_file() {
                return Ok(plain(there));
            }
            let why = format!("the helper {name} has no program for {to}: nothing builds it, and there is no {}", there.display());
            let code = crate::explain("WM1040").expect("witty-manifest has it");
            Err(Diagnostic::new(code, why).at(FILE, at))
        }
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

/// Whether a program is linked with the system's C library on Linux: a helper, and one whose build entry says that it
/// opens shared libraries.
fn loads(p: &Project, name: &str) -> bool {
    p.manifest.processes.get(name).is_some_and(|p| p.helper) || p.manifest.build.get(name).is_some_and(|b| b.loads_libraries)
}

fn cargo(p: &Project, name: &str, bin: &str, to: Platform, release: bool, say: &mut dyn FnMut(&str)) -> Result<Built, Diagnostic> {
    let target = if loads(p, name) { to.helper_target() } else { to.target };
    let here = to == Platform::here();
    // Linux programs for another processor, or from another system, need a linker and a C
    // compiler for it. cargo-zigbuild brings both, so it is used when it is installed.
    let cross = !here && to.os == "linux";
    let zig = cross && Command::new("cargo").args(["zigbuild", "--help"]).output().is_ok_and(|o| o.status.success());
    // A module must not be built with what this tool was started with.
    let mut c = Command::new("cargo");
    let subcommand = if zig { "zigbuild" } else { "build" };
    c.current_dir(&p.dir).args([subcommand, "--message-format=json-render-diagnostics", "--bin", bin]);
    if release {
        c.arg("--release");
    }
    // This computer's own C library is right for a program that is only run here.
    let mut chosen = None;
    // A Windows program carries its C runtime, so it starts on a computer without the Visual
    // C++ Redistributable. Always with --target, so the flag reaches only the program, not
    // build scripts and procedural macros.
    let msvc = target.ends_with("-pc-windows-msvc");
    if msvc {
        static_crt(&mut c);
    }
    if !here || msvc || (release && to.os == "linux") {
        let installed = Command::new("rustup").args(["target", "list", "--installed"]).output().map(|o| o.stdout).unwrap_or_default();
        if !installed.is_empty() && !String::from_utf8_lossy(&installed).lines().any(|l| l == target) {
            let d = Diagnostic::new(&WM6003, format!("{name} can't be built for {to} here: rustup doesn't have {target}"));
            return Err(d.at(FILE, pointer!["processes", name]).fix(format!("Run: rustup target add {target}")));
        }
        c.args(["--target", target]);
        chosen = Some(target);
    }
    say(&format!("Building {name} for {to}"));
    let mut made = None;
    let ok = run(c, say, |l| {
        let Ok(v) = serde_json::from_str::<Value>(l) else { return };
        if v["reason"] == "compiler-artifact" && v["target"]["name"] == bin && v["target"]["kind"][0] == "bin" {
            made = v["executable"]
                .as_str()
                .map(PathBuf::from)
                .map(|program| Built { program, cargo: v["manifest_path"].as_str().map(|m| (PathBuf::from(m), chosen)) });
        }
    });
    match ok.map_err(|e| failed(name, e))? {
        true => made.ok_or_else(|| failed(name, format!("cargo made no program called {bin}"))),
        false => {
            let d = failed(name, "cargo stopped with an error");
            Err(if cross && !zig {
                d.fix(format!("Building for {to} here needs its linker. Run: pip install ziglang cargo-zigbuild"))
            } else {
                d
            })
        }
    }
}

/// The flag that links the C runtime into a Windows program, added to what the caller set:
/// `CARGO_ENCODED_RUSTFLAGS` when it is set (cargo then ignores `RUSTFLAGS`), else `RUSTFLAGS`.
pub const STATIC_CRT: &str = "-C target-feature=+crt-static";

fn static_crt(c: &mut Command) {
    let (name, value) = static_crt_flags(std::env::var("CARGO_ENCODED_RUSTFLAGS").ok(), std::env::var("RUSTFLAGS").ok());
    c.env(name, value);
}

/// Which variable to set, and to what, from what the caller set.
fn static_crt_flags(encoded: Option<String>, plain: Option<String>) -> (&'static str, String) {
    match encoded.filter(|e| !e.is_empty()) {
        Some(had) => ("CARGO_ENCODED_RUSTFLAGS", format!("{had}\u{1f}-C\u{1f}target-feature=+crt-static")),
        None => match plain.filter(|p| !p.trim().is_empty()) {
            Some(had) => ("RUSTFLAGS", format!("{had} {STATIC_CRT}")),
            None => ("RUSTFLAGS", STATIC_CRT.to_owned()),
        },
    }
}

#[cfg(test)]
#[test]
fn windows_programs_carry_their_c_runtime_and_keep_the_callers_flags() {
    assert_eq!(static_crt_flags(None, None), ("RUSTFLAGS", STATIC_CRT.to_owned()));
    assert_eq!(static_crt_flags(None, Some("-D warnings".into())), ("RUSTFLAGS", format!("-D warnings {STATIC_CRT}")));
    assert_eq!(
        static_crt_flags(Some("-D\u{1f}warnings".into()), Some("ignored".into())),
        ("CARGO_ENCODED_RUSTFLAGS", "-D\u{1f}warnings\u{1f}-C\u{1f}target-feature=+crt-static".to_owned())
    );
    assert_eq!(
        Platform::here().helper_target(),
        if cfg!(target_os = "linux") { Platform::here().target.replace("musl", "gnu") } else { Platform::here().target.to_owned() }
    );
}

fn command(p: &Project, name: &str, command: &[String], to: Platform, say: &mut dyn FnMut(&str)) -> Result<PathBuf, Diagnostic> {
    let out = p.own().join("build").join(to.to_string()).join(to.file(name));
    let folder = out.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder).map_err(|e| failed(name, e))?;
    let (program, args) = command.split_first().ok_or_else(|| failed(name, "its build has no command"))?;
    let mut c = Command::new(program);
    c.args(args).current_dir(&p.dir).env("WITTY_OS", to.os).env("WITTY_ARCH", to.arch).env("WITTY_OUT", &out);
    // A helper is linked with the system's C library, and may load shared libraries.
    if p.manifest.processes.get(name).is_some_and(|p| p.helper) {
        c.env("WITTY_HELPER", "1");
    }
    if loads(p, name) {
        c.env("WITTY_TARGET", to.helper_target());
    }
    say(&format!("Building {name} for {to}"));
    let mut printed = Vec::new();
    let ok = run(c, say, |l| printed.push(l.to_owned())).map_err(|e| failed(name, e))?;
    if !ok {
        printed.iter().for_each(|l| say(l));
        return Err(failed(name, "its build command stopped with an error"));
    }
    if out.is_file() { Ok(out) } else { Err(failed(name, format!("its build command left nothing at WITTY_OUT, {}", out.display()))) }
}

/// The platforms are the server's, and each is one the manifest's `bundled` lists can name.
#[cfg(test)]
#[test]
fn every_platform_reads_back_and_is_one_the_manifest_takes() {
    let schema: Value = serde_json::from_str(witty_schemas::MANIFEST).expect("the schema is JSON");
    let pattern = schema.pointer("/$defs/bundled/properties/files/propertyNames/pattern").and_then(Value::as_str);
    for p in PLATFORMS {
        assert_eq!(p.to_string().parse::<Platform>(), Ok(p));
        assert!(!p.helper_target().contains("musl"), "{p}");
        let (os, arch) = (p.os, p.arch);
        assert!(pattern.is_none_or(|x| x.contains(os) && x.contains(arch)), "{p}");
    }
    assert!(pattern.is_some());
    assert!("freebsd-arm64".parse::<Platform>().is_err());
}
