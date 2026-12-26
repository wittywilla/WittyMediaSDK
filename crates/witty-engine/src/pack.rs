// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packages: making, signing and checking them.

use crate::{WM6007, WM6008, WM6022, WM6025, WM6031, build, build::Platform, project::Project};
use base64::prelude::{BASE64_STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufReader, Cursor, Write},
    path::{Path, PathBuf},
};
use witty_diag::Diagnostic;
use witty_hostkit::package::Package;
use witty_manifest::{
    FILE,
    release::{Channel, Line, Release},
};
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub use witty_hostkit::package::{DIGESTS, SIGNATURE, verify};

pub(crate) type Files = BTreeMap<String, Vec<u8>>;
type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

/// A testing or nightly build to make: which one of which day, in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dated {
    /// Testing or nightly.
    pub channel: Channel,
    /// A year, a month and a day.
    pub date: (u16, u8, u8),
    /// Which build of that day, from 1.
    pub build: u32,
}

/// Reads a day such as `2026-12-22`.
pub fn day(s: &str) -> std::result::Result<(u16, u8, u8), String> {
    let d: jiff::civil::Date = s.parse().ok().filter(|_| s.len() == 10).ok_or_else(|| format!("{s:?} isn't a day, such as 2026-12-22"))?;
    Ok(split(d))
}

/// Today, in UTC.
pub fn today() -> (u16, u8, u8) {
    split(jiff::Timestamp::now().to_zoned_datetime(jiff::tz::TimeZone::UTC).date())
}

fn split(d: jiff::civil::Date) -> (u16, u8, u8) {
    (d.year().unsigned_abs(), d.month().unsigned_abs(), d.day().unsigned_abs())
}

/// The version and the line a build of a module gets. Its own `witty.json` has a number, whose
/// first two parts are the line.
pub fn dated(version: &str, d: &Dated) -> Result<(Release, Line)> {
    let wrong = |why| vec![Diagnostic::new(&WM6025, why).at(FILE, "/version")];
    let own: Release = version.parse().map_err(wrong)?;
    if own.in_progress() {
        return Err(wrong(format!("the module's own version is {own}, and only a number says which release a build leads to")));
    }
    Ok((Release::dated(d.channel, d.date, d.build).map_err(wrong)?, own.line(None).map_err(wrong)?))
}

/// Builds a module for a platform and makes its package, at `dist/<id>-<version>-<platform>.wmod`.
/// The same files always make the same package, byte for byte.
///
/// A testing or nightly build has its date and line in the package's `witty.json`. The module's own
/// stays as it is.
///
/// The package holds the programs (a helper's under `bundled/<platform>/`), what the manifest
/// names, that platform's own `bundled/<platform>/` and nothing of another's, and the credits:
/// `credits.json` and `CREDITS.md`, of the manifest's `bundled` entries and of the crates each
/// program built with cargo links for its target. A file no package may hold (WM1041), a crate
/// without a licence text (WM1039) or a bundled part without its credit stops it, and so does a
/// file that names the home folder of whoever packs it (WM6031).
pub fn pack(p: &Project, to: Platform, build: Option<&Dated>, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let mut files = Files::new();
    let mut version = p.manifest.version.clone();
    if let Some(d) = build {
        let (release, line) = dated(&version, d)?;
        version = release.to_string();
        let path = p.dir.join(FILE);
        let text = std::fs::read_to_string(&path).map_err(io(&path))?;
        // Right after the version, so the rest of the file stays as it was written.
        let text = crate::bump::set_json(&text, &["version"], &format!("{version}\", \"line\": \"{line}")).unwrap_or(text);
        let made = witty_manifest::parse(&text)?;
        if (&made.version, &made.line) != (&version, &line.to_string()) {
            return Err(vec![Diagnostic::new(&WM6025, "the version can't be written into it").at(FILE, "/version")]);
        }
        files.insert(FILE.into(), text.into_bytes());
    }
    let mut linked: BTreeSet<(PathBuf, Option<&'static str>)> = BTreeSet::new();
    for (name, built) in build::built(p, to, true, say)? {
        let at = match p.manifest.processes.get(&name) {
            Some(process) => format!("{}/{}", process.folder(&to.to_string()), to.file(process.program(&name))),
            // It is packed where it is, with the rest of that folder.
            None if built.program.starts_with(p.dir.join(witty_manifest::BUNDLED)) => continue,
            None => format!("bin/{to}/{}", to.file(&name)),
        };
        files.insert(at, std::fs::read(&built.program).map_err(io(&built.program))?);
        linked.extend(built.cargo);
    }
    // Looked for now that the programs are built, which may have made some of it.
    let lacking = witty_manifest::unpacked(&p.dir, &p.manifest);
    if !lacking.is_empty() {
        return Err(lacking);
    }
    let own = witty_manifest::files(&p.dir, &format!("{}/{to}/**", witty_manifest::BUNDLED));
    for name in witty_manifest::packed(&p.dir, &p.manifest).into_iter().chain(own) {
        let path = p.dir.join(&name);
        files.entry(name).or_insert(std::fs::read(&path).map_err(io(&path))?);
    }
    // Nothing no package may hold, and no Windows program or library that needs a Visual C++
    // runtime the package doesn't bring: a computer without the redistributable doesn't have it.
    let lacks = |f: &str, b: &[u8]| witty_manifest::lacks_vc_runtime(f, b, files.keys().map(String::as_str));
    let home = crate::private::home();
    let told = |f: &str, b: &[u8]| {
        let named = home.as_deref().is_some_and(|h| crate::private::names(b, h));
        named.then(|| Diagnostic::new(&WM6031, format!("{f} names the home folder of this computer")))
    };
    let refused: Vec<Diagnostic> = files.iter().flat_map(|(f, b)| [witty_manifest::refuse(f), lacks(f, b), told(f, b)]).flatten().collect();
    if !refused.is_empty() {
        return Err(refused);
    }
    let credits = credits(p, &linked)?;
    files.insert(witty_credits::JSON_FILE.into(), credits.json().into_bytes());
    files.insert(witty_credits::MARKDOWN_FILE.into(), credits.markdown().into_bytes());
    let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b)))).collect();
    files.insert(DIGESTS.into(), digests.into_bytes());

    let on = if p.manifest.processes.is_empty() { "any".to_owned() } else { to.to_string() };
    let out = p.dir.join("dist").join(format!("{}-{version}-{on}.wmod", p.manifest.id));
    write(&out, &files)?;
    Ok(out)
}

/// The credits of a package: the manifest's `bundled` entries, and the crates of each package
/// cargo built a program from, for the target it was built for.
fn credits(p: &Project, linked: &BTreeSet<(PathBuf, Option<&'static str>)>) -> Result<witty_credits::Credits> {
    let mut c = witty_credits::Credits::default();
    let mut seen = BTreeSet::new();
    for (manifest_path, target) in linked {
        let collect = witty_credits::Collect {
            manifest_path: manifest_path.clone(),
            target: target.map(Into::into),
            ..witty_credits::Collect::default()
        };
        let found = witty_credits::Credits::collect(&collect).map_err(|e| vec![Diagnostic::new(&WM6008, format!("the credits: {e}"))])?;
        for e in found.entries {
            if seen.insert((e.name.clone(), e.version.clone())) {
                c.entries.push(e);
            }
        }
    }
    let mut wrong = Vec::new();
    let read = |f: &str| std::fs::read_to_string(p.dir.join(f)).unwrap_or_default();
    for b in &p.manifest.bundled {
        c.add(witty_credits::Native {
            name: b.name.clone(),
            version: b.version.clone(),
            license: b.license.clone(),
            source: b.source.clone(),
            text: read(&b.text),
            offer: Some(b.offer.as_str()).filter(|o| !o.is_empty()).map(read),
        });
    }
    let page = |c: &str| crate::explain(c).expect("witty-manifest has it");
    for problem in c.check(&witty_credits::Policy::default()).problems {
        let (code, what) = match (problem.why, problem.kind) {
            (witty_credits::Why::NoText, witty_credits::Kind::Crate) => (page("WM1039"), "crate"),
            (witty_credits::Why::NoSource, _) => (page("WM1038"), "bundled part"),
            (_, witty_credits::Kind::Crate) => continue, // a crate's licence that isn't SPDX is its makers' to fix
            _ => (page("WM1037"), "bundled part"),
        };
        wrong.push(Diagnostic::new(code, format!("the {what} {problem}")).at(if what == "crate" { "Cargo.toml" } else { FILE }, ""));
    }
    if wrong.is_empty() { Ok(c) } else { Err(wrong) }
}

/// The crates the module's own package links with no licence text (WM1039), for `witty check`.
/// Only for a module with its own `Cargo.toml` and `Cargo.lock`, and only from what is already
/// downloaded, so a check never writes a lock file or reaches the network; `witty pack` checks
/// every program it builds.
pub(crate) fn unlicensed(dir: &Path) -> Vec<Diagnostic> {
    if !dir.join("Cargo.toml").is_file() || !dir.join("Cargo.lock").is_file() {
        return Vec::new();
    }
    let collect = witty_credits::Collect { manifest_path: dir.join("Cargo.toml"), offline: true, ..witty_credits::Collect::default() };
    let Ok(c) = witty_credits::Credits::collect(&collect) else { return Vec::new() };
    let page = crate::explain("WM1039").expect("witty-manifest has it");
    c.check(&witty_credits::Policy::default())
        .problems
        .into_iter()
        .filter(|p| p.why == witty_credits::Why::NoText)
        .map(|p| Diagnostic::new(page, format!("the crate {p}")).at("Cargo.toml", ""))
        .collect()
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the start of a file says it is a program: ELF, Mach-O (also a universal binary, in
/// either byte order), PE (`MZ`) or a script (`#!`).
pub(crate) fn is_program(head: &[u8]) -> bool {
    const MACHO: [[u8; 4]; 6] = [
        [0xfe, 0xed, 0xfa, 0xce],
        [0xfe, 0xed, 0xfa, 0xcf],
        [0xca, 0xfe, 0xba, 0xbe],
        [0xce, 0xfa, 0xed, 0xfe],
        [0xcf, 0xfa, 0xed, 0xfe],
        [0xbe, 0xba, 0xfe, 0xca],
    ];
    head.starts_with(b"\x7fELF")
        || head.starts_with(b"MZ")
        || head.starts_with(b"#!")
        || head.get(..4).is_some_and(|m| MACHO.iter().any(|x| x == m))
}

/// A file's mode in the package: a program of `bin/` always runs, a file of `bundled/` only when
/// it is a program, and nothing else does.
fn options(name: &str, bytes: &[u8]) -> SimpleFileOptions {
    let run = name.starts_with("bin/") || (name.starts_with("bundled/") && is_program(bytes));
    let mode = if run { 0o755 } else { 0o644 };
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).last_modified_time(DateTime::default());
    // Said on every system: a package made on Windows would otherwise lose the modes, and differ.
    o.system(zip::System::Unix).unix_permissions(mode)
}

pub(crate) fn write(out: &Path, files: &Files) -> Result<()> {
    // Room for the signature witty sign adds, so a package that fits still fits once signed.
    let bytes = files.values().map(|b| b.len() as u64).sum();
    if let Some(why) = witty_hostkit::package::too_big(files.len() + 1, bytes) {
        return Err(vec![Diagnostic::new(&WM6022, format!("{}: {why}", out.display()))]);
    }
    let bad = |e: zip::result::ZipError| vec![Diagnostic::new(&WM6008, format!("{}: {e}", out.display()))];
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        z.start_file(name, options(name, bytes)).map_err(bad)?;
        z.write_all(bytes).map_err(io(out))?;
    }
    let bytes = z.finish().map_err(bad)?.into_inner();
    let new = out.with_extension("new");
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new("."))).map_err(io(out))?;
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, out)).map_err(io(out))
}

/// Makes a new key, as the text of its private file (the 32 bytes of the key, in base64, on one line),
/// and its public half.
pub fn keygen() -> (String, String) {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).expect("the system gives random numbers");
    let k = SigningKey::from_bytes(&seed);
    (format!("{}\n", BASE64_STANDARD.encode(seed)), public(&k))
}

fn public(k: &SigningKey) -> String {
    format!("ed25519:{}", BASE64_STANDARD.encode(k.verifying_key().as_bytes()))
}

/// The PKCS#8 header of an Ed25519 private key; the 32 bytes of the key follow it.
const PKCS8_ED25519: [u8; 16] = [0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];

/// Turns a PEM key, as the old tools made it, into the same key as `keygen` writes it now: the text
/// of its private file, and its public half, which stays what it was. A one-time step, kept only
/// until the old keys are all moved.
pub fn convert_pem(text: &str) -> std::result::Result<(String, String), String> {
    let body: String = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("-----")).collect();
    if !text.contains("-----BEGIN PRIVATE KEY-----") {
        return Err("this isn't a PEM private key (-----BEGIN PRIVATE KEY-----)".into());
    }
    let der = BASE64_STANDARD.decode(body).map_err(|e| format!("the PEM's base64 is broken: {e}"))?;
    match der.split_at_checked(PKCS8_ED25519.len()) {
        Some((head, seed)) if head == PKCS8_ED25519 && seed.len() == 32 => {
            let seed: [u8; 32] = seed.try_into().expect("it is 32 bytes");
            Ok((format!("{}\n", BASE64_STANDARD.encode(seed)), public(&SigningKey::from_bytes(&seed))))
        }
        _ => Err("this PEM isn't an Ed25519 private key".into()),
    }
}

fn load(key: &Path) -> Result<SigningKey> {
    let text = std::fs::read_to_string(key).map_err(io(key))?;
    let bad = |why: &str| vec![Diagnostic::new(&WM6007, format!("{}: {why}", key.display()))];
    if text.contains("-----BEGIN") {
        return Err(bad("this is a key in the old PEM form. Convert it once with `witty key convert`, which keeps the same key"));
    }
    let seed: [u8; 32] = BASE64_STANDARD
        .decode(text.trim())
        .map_err(|e| bad(&format!("a key is the 32 bytes of it in base64: {e}")))?
        .try_into()
        .map_err(|_| bad("a key is the 32 bytes of it in base64, and this isn't that long"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Signs some bytes with the key in a file, as the line of a signature file: `ed25519:<public key>
/// <signature>`. A list or a catalogue is signed so, over its exact bytes. Gives the line, and the
/// public key.
pub fn sign_bytes(data: &[u8], key: &Path) -> Result<(String, String)> {
    let k = load(key)?;
    Ok((format!("{} {}\n", public(&k), BASE64_STANDARD.encode(k.sign(data).to_bytes())), public(&k)))
}

/// Where the signature of a list or a catalogue is: its file's name and `.sig`.
pub fn sig_file(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_os_string();
    name.push(".sig");
    name.into()
}

/// Writes a file whole or not at all.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let new = path.with_file_name(name);
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, path)).map_err(io(path))
}

/// Signs a package, in place, with the key in a file. Gives the public key.
pub fn sign(package: &Path, key: &Path) -> Result<String> {
    let k = load(key)?;
    let mut p = Package::open(package)?;
    p.files(None)?;
    let signature = format!("{} {}\n", public(&k), BASE64_STANDARD.encode(k.sign(p.list()).to_bytes()));
    drop(p);
    // The files are copied as they are packed, so signing a large package takes little memory.
    let bad = |e: zip::result::ZipError| vec![Diagnostic::new(&WM6008, format!("{}: {e}", package.display()))];
    let mut from = ZipArchive::new(BufReader::new(File::open(package).map_err(io(package))?)).map_err(bad)?;
    let new = package.with_extension("new");
    let mut z = ZipWriter::new(File::create(&new).map_err(io(&new))?);
    for i in 0..from.len() {
        let f = from.by_index_raw(i).map_err(bad)?;
        if f.name().map_err(bad)? != SIGNATURE {
            z.raw_copy_file(f).map_err(bad)?;
        }
    }
    z.start_file(SIGNATURE, options(SIGNATURE, &[])).map_err(bad)?;
    z.write_all(signature.as_bytes()).map_err(io(&new))?;
    z.finish().map_err(bad)?;
    drop(from);
    std::fs::rename(&new, package).map_err(io(package))?;
    Ok(public(&k))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_package_a_host_would_refuse_is_not_made() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("big.wmod");
        let many: super::Files = (0..witty_hostkit::package::FILES).map(|i| (format!("f/{i}"), vec![])).collect();
        let e = super::write(&out, &many).unwrap_err();
        assert_eq!(e[0].code, "WM6022", "the signature makes it one too many");
        assert!(e[0].message.contains("may have 20000"), "{}", e[0].message);
        assert!(!out.exists());
        let fits: super::Files = (0..witty_hostkit::package::FILES - 1).map(|i| (format!("f/{i}"), vec![])).collect();
        super::write(&out, &fits).unwrap();
        assert_eq!(
            witty_hostkit::package::too_big(1, witty_hostkit::package::LARGEST + 1).unwrap(),
            format!("it is {} bytes opened up, and may be {}", witty_hostkit::package::LARGEST + 1, witty_hostkit::package::LARGEST)
        );
    }

    use super::*;
    use serde_json::json;
    use witty_hostkit::{
        package::{Choice, Host, install},
        withdrawals::{Entry, Severity, Withdrawals},
    };
    use witty_manifest::release::Server;

    fn read(p: &Path) -> Files {
        let mut z = ZipArchive::new(BufReader::new(File::open(p).unwrap())).unwrap();
        let one = |i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = vec![];
            std::io::Read::read_to_end(&mut f, &mut b).unwrap();
            (f.name().unwrap().into_owned(), b)
        };
        (0..).take(ZipArchive::new(File::open(p).unwrap()).unwrap().len()).map(one).collect()
    }

    fn package(dir: &Path) -> PathBuf {
        std::fs::write(dir.join("witty.json"), r#"{"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha","icon":"i.svg"}"#).unwrap();
        std::fs::write(dir.join("i.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"/>"#).unwrap();
        std::fs::write(dir.join("signing.key"), "not for anyone").unwrap();
        pack(&crate::project::open(dir).unwrap(), Platform::here(), None, &mut |_| {}).unwrap()
    }

    fn code<T: std::fmt::Debug>(r: Result<T>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    #[test]
    fn packs_the_same_twice_and_only_what_is_named() {
        let d = tempfile::tempdir().unwrap();
        let p = package(d.path());
        assert!(p.ends_with("dist/hello-1.0.0-alpha-any.wmod"));
        let first = std::fs::read(&p).unwrap();
        assert_eq!(first, std::fs::read(package(d.path())).unwrap());
        assert_eq!(read(&p).keys().collect::<Vec<_>>(), ["CREDITS.md", DIGESTS, "credits.json", "i.svg", "witty.json"]);
    }

    #[test]
    fn never_packs_who_built_it() {
        let d = tempfile::tempdir().unwrap();
        package(d.path());
        // The account of a build machine is nobody's, and is let through.
        let own = crate::private::home().unwrap();
        let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><!-- {}/x --></svg>", own.display());
        std::fs::write(d.path().join("i.svg"), &svg).unwrap();
        let made = pack(&crate::project::open(d.path()).unwrap(), Platform::here(), None, &mut |_| {});
        if crate::private::names(svg.as_bytes(), &own) {
            assert_eq!(code(made), "WM6031");
        } else {
            made.unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn packs_the_other_programs_a_module_starts() {
        let d = tempfile::tempdir().unwrap();
        let here = Platform::here();
        let program = |names: serde_json::Value| {
            json!({"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
            "api":"7","server":">=0.10.0-alpha",
            "permissions": [{"capability": "programs", "why": "Runs games.", "programs": names}],
            "build": {"runner": {"kind": "command", "command": ["sh", "-c", "printf runner > \"$WITTY_OUT\""]}}})
        };
        let project =
            |m: serde_json::Value| Project { dir: d.path().into(), manifest: witty_manifest::parse(&m.to_string()).unwrap(), routes: None };
        std::fs::write(d.path().join(FILE), "{}").unwrap();
        let there = d.path().join(format!("bundled/{here}"));
        std::fs::create_dir_all(&there).unwrap();
        std::fs::write(there.join("agent"), "agent").unwrap();
        let files = read(&pack(&project(program(json!(["runner", "agent", "tool:ffmpeg"]))), here, None, &mut |_| {}).unwrap());
        assert_eq!(files[&format!("bin/{here}/runner")], b"runner");
        assert_eq!(files[&format!("bundled/{here}/agent")], b"agent");
        assert!(!files.contains_key(&format!("bin/{here}/agent")), "once");
        assert_eq!(code(pack(&project(program(json!(["runner", "nowhere"]))), here, None, &mut |_| {})), "WM6002");
        // One that only the host starts, in a room, is built and packed as well, without being listed twice.
        let mut room = program(json!(["agent"]));
        room["rooms"] = json!({"game": {"program": {"package": "runner"}, "memoryMb": 64, "seconds": 60, "why": "Runs a game."}});
        let files = read(&pack(&project(room), here, None, &mut |_| {}).unwrap());
        assert_eq!(files[&format!("bin/{here}/runner")], b"runner");
    }

    /// A module with a helper put in by hand and a bundled library for this platform and another.
    fn bundled(dir: &Path, here: Platform, other: Platform, extra: &str) -> Project {
        let file = |p: Platform| format!("bundled/{p}/libpart.so.2");
        let manifest = json!({"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
            "api":"7","server":">=0.10.0-alpha",
            "processes": {"conv": {"helper": true, "limits": {"memory": "32MB", "cpu": 0.5}}},
            "bundled": [{"name": "libpart", "version": "2.1.0", "license": "LGPL-2.1-or-later",
                "source": "https://example.org/libpart-2.1.0.tar.xz", "text": "licenses/libpart.txt",
                "files": {here.to_string(): [file(here)], other.to_string(): [file(other)]}}]});
        let put = |f: &str, b: &[u8]| {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        };
        put(FILE, manifest.to_string().as_bytes());
        put("licenses/libpart.txt", b"the licence");
        put(&file(here), b"here");
        put(&file(other), b"other");
        put(&format!("bundled/{here}/{}", here.file("conv")), b"the helper");
        if !extra.is_empty() {
            put(extra, b"x");
        }
        Project { dir: dir.into(), manifest: witty_manifest::parse(&manifest.to_string()).unwrap(), routes: None }
    }

    #[test]
    fn packs_its_own_platforms_bundled_files_with_their_credits() {
        let here = Platform::here();
        let other = build::PLATFORMS.into_iter().find(|p| *p != here).unwrap();
        let d = tempfile::tempdir().unwrap();
        let project = bundled(d.path(), here, other, "");
        assert!(crate::project::check(d.path()).1.is_empty(), "{:?}", crate::project::check(d.path()).1);
        let p = pack(&project, here, None, &mut |_| {}).unwrap();
        let files = read(&p);
        assert_eq!(files[&format!("bundled/{here}/libpart.so.2")], b"here");
        assert_eq!(files[&format!("bundled/{here}/{}", here.file("conv"))], b"the helper");
        assert!(!files.keys().any(|k| k.starts_with(&format!("bundled/{other}/"))), "nothing of another platform");
        assert!(!files.keys().any(|k| k.starts_with("bin/")), "a helper's program is under bundled/");
        assert_eq!(files["licenses/libpart.txt"], b"the licence");
        let credits = witty_credits::CreditsFile::parse(&files[witty_credits::JSON_FILE]).unwrap();
        assert_eq!(credits.entries.len(), 1);
        let e = &credits.entries[0];
        assert_eq!((e.name.as_str(), e.kind, e.text.as_str()), ("libpart", witty_credits::Kind::Native, "the licence"));
        let md = String::from_utf8(files[witty_credits::MARKDOWN_FILE].clone()).unwrap();
        assert!(md.contains("### libpart 2.1.0") && md.contains("https://example.org/libpart-2.1.0.tar.xz"), "{md}");
        // The signature covers them as any file.
        let k = d.path().join("k.key");
        std::fs::write(&k, keygen().0).unwrap();
        sign(&p, &k).unwrap();
        verify(&p, None).unwrap();
        let mut changed = read(&p);
        changed.insert(format!("bundled/{here}/libpart.so.2"), b"changed".to_vec());
        write(&p, &changed).unwrap();
        assert_eq!(code(verify(&p, None)), "WM6005");

        // The helper has no program for the other platform.
        assert_eq!(code(pack(&project, other, None, &mut |_| {})), "WM1040");
    }

    #[test]
    fn packs_a_listed_tree_and_gives_only_programs_the_run_bit() {
        let here = Platform::here();
        let d = tempfile::tempdir().unwrap();
        let tree = format!("bundled/{here}/jre/");
        let manifest = json!({"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
            "api":"7","server":">=0.10.0-alpha",
            "bundled": [{"name": "jre", "version": "1", "license": "MIT", "source": "https://example.org/jre-1.tar.xz",
                "text": format!("{tree}legal/LICENSE"), "files": {here.to_string(): [tree.clone()]}}]});
        let programs: [(&str, &[u8]); 8] = [
            ("bin/java", b"\x7fELF.."),
            ("bin/script", b"#!/bin/sh\n"),
            ("bin/exe", b"MZ\x90\x00"),
            ("bin/macho", &[0xcf, 0xfa, 0xed, 0xfe, 0]),
            ("bin/fat", &[0xca, 0xfe, 0xba, 0xbe, 0]),
            ("bin/fat-be", &[0xbe, 0xba, 0xfe, 0xca, 0]),
            ("bin/macho32", &[0xfe, 0xed, 0xfa, 0xce, 0]),
            ("bin/macho32-le", &[0xce, 0xfa, 0xed, 0xfe, 0]),
        ];
        let others: [(&str, &[u8]); 3] = [("lib/modules", b"data"), ("legal/LICENSE", b"text"), ("conf/empty", b"")];
        let put = |f: &str, b: &[u8]| {
            let p = d.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        };
        put(FILE, manifest.to_string().as_bytes());
        for (f, b) in programs.iter().chain(&others) {
            put(&format!("{tree}{f}"), b);
        }
        let project = Project { dir: d.path().into(), manifest: witty_manifest::parse(&manifest.to_string()).unwrap(), routes: None };
        assert!(crate::project::check(d.path()).1.is_empty(), "{:?}", crate::project::check(d.path()).1);
        let p = pack(&project, here, None, &mut |_| {}).unwrap();
        let mut z = ZipArchive::new(BufReader::new(File::open(&p).unwrap())).unwrap();
        for (f, _) in programs.iter().chain(&others) {
            let name = format!("{tree}{f}");
            let mode = z.by_name(&name).unwrap_or_else(|_| panic!("{name} is packed")).unix_mode().unwrap() & 0o777;
            assert_eq!(mode, if f.starts_with("bin/") { 0o755 } else { 0o644 }, "{name}");
        }
        assert_eq!(z.by_name("witty.json").unwrap().unix_mode().unwrap() & 0o777, 0o644);
    }

    #[test]
    fn never_packs_what_no_package_may_hold() {
        let here = Platform::here();
        let other = build::PLATFORMS.into_iter().find(|p| *p != here).unwrap();
        let d = tempfile::tempdir().unwrap();
        let extra = format!("bundled/{here}/libdvdcss.so.2");
        let project = bundled(d.path(), here, other, &extra);
        let found = crate::project::check(d.path()).1;
        assert!(found.iter().any(|f| f.code == "WM1041" && f.file == extra), "{found:?}");
        let refused = pack(&project, here, None, &mut |_| {}).unwrap_err();
        assert_eq!((refused[0].code.as_str(), refused[0].file.as_str()), ("WM1041", extra.as_str()));
        assert!(!d.path().join("dist").exists(), "no package is made");
    }

    #[test]
    fn signed_packages_verify_and_changed_ones_do_not() {
        let d = tempfile::tempdir().unwrap();
        let p = package(d.path());
        assert_eq!(code(verify(&p, None)), "WM6006");
        let (private, public) = keygen();
        // A PEM key of the old tools is the same key once converted.
        let seed = BASE64_STANDARD.decode(private.trim()).unwrap();
        let der = [&PKCS8_ED25519[..], &seed].concat();
        let pem = format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", BASE64_STANDARD.encode(der));
        assert_eq!(convert_pem(&pem).unwrap(), (private.clone(), public.clone()));
        assert!(convert_pem(&private).is_err());
        let k = d.path().join("k.key");
        std::fs::write(&k, private).unwrap();
        assert_eq!(sign(&p, &k).unwrap(), public);
        assert_eq!(verify(&p, Some(&public)).unwrap().0.id, "hello");
        assert_eq!(code(verify(&p, Some(&keygen().1))), "WM6006");

        let good = read(&p);
        let mut changed = good.clone();
        changed.insert("i.svg".into(), b"<svg>!</svg>".to_vec());
        write(&p, &changed).unwrap();
        assert_eq!(code(verify(&p, None)), "WM6005");
        let mut more = good.clone();
        more.insert("bin/x".into(), b"!".to_vec());
        write(&p, &more).unwrap();
        assert_eq!(code(verify(&p, None)), "WM6005");
        let mut relisted = changed;
        let list = relisted
            .iter()
            .filter(|(n, _)| !n.starts_with("META"))
            .map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b))))
            .collect::<String>();
        relisted.insert(DIGESTS.into(), list.into_bytes());
        write(&p, &relisted).unwrap();
        assert_eq!(code(verify(&p, None)), "WM6006");
        let mut outside = good;
        outside.insert("../x".into(), vec![]);
        write(&p, &outside).unwrap();
        assert_eq!(code(verify(&p, None)), "WM6005");
    }

    #[test]
    fn a_module_only_goes_forward_and_stays_with_its_publisher() {
        let d = tempfile::tempdir().unwrap();
        let key = |n: &str| {
            let k = d.path().join(n);
            std::fs::write(&k, keygen().0).unwrap();
            k
        };
        let (ours, theirs) = (key("a.key"), key("b.key"));
        let make = |version: &str, more: &str, k: &Path| {
            let dir = tempfile::tempdir_in(d.path()).unwrap().keep();
            let p = package(&dir);
            let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
            let text = text.replace("1.0.0-alpha", version).replace(r#""icon""#, &format!(r#"{more}"icon""#));
            std::fs::write(dir.join(FILE), text).unwrap();
            std::fs::remove_file(p).unwrap();
            let p = pack(&crate::project::open(&dir).unwrap(), Platform::here(), None, &mut |_| {}).unwrap();
            sign(&p, k).unwrap();
            p
        };
        let modules = d.path().join("modules");
        let host = Host { server: Server { version: "0.10.3-alpha", line: None, api: "7.2" }, platform: "linux-x64" };
        let any = Choice { channel: Channel::Alpha, installed: None, data: None };
        let has = |v: &'static str| Choice { installed: Some(v), ..any };
        let put = |p: &Path, c: Choice<'_>| install(p, None, &host, &modules, &c, None);
        let first = make("1.0.0-alpha", "", &ours);
        let i = put(&first, any).unwrap();
        assert_eq!(i.dir, modules.join("hello/1.0.0-alpha"));
        assert!(i.dir.join("i.svg").is_file());
        put(&first, has("1.0.0-alpha")).unwrap(); // the very same again is fine
        assert_eq!(code(put(&make("1.0.0-alpha", r#""summary":"Other","#, &ours), has("1.0.0-alpha"))), "WM6011");
        assert_eq!(code(put(&make("0.9.0", "", &ours), has("1.0.0-alpha"))), "WM6011");
        // Another publisher's, whether or not the version in use is named.
        assert_eq!(code(put(&make("1.0.0-beta", "", &theirs), has("1.0.0-alpha"))), "WM6006");
        assert_eq!(code(put(&make("1.0.0-beta", "", &theirs), any)), "WM6006");
        put(&make("1.0.0-beta", "", &ours), has("1.0.0-alpha")).unwrap();

        let old = Host { server: Server { version: "0.9.5-alpha", ..host.server }, ..host };
        assert_eq!(code(install(&make("1.1.0", "", &ours), None, &old, &modules, &any, None)), "WM6010");
        let old = Host { server: Server { api: "8.0", ..host.server }, ..host };
        assert_eq!(code(install(&make("1.1.0", "", &ours), None, &old, &modules, &any, None)), "WM6010");
        let runs = r#""processes":{"main":{"limits":{"memory":"8MB","cpu":0.1}}},"build":{"main":{"kind":"command","command":["sh","-c","echo > $WITTY_OUT"]}},"#;
        if cfg!(unix) {
            let p = make("1.1.0", runs, &ours);
            assert_eq!(code(install(&p, None, &Host { platform: "other-x64", ..host }, &modules, &any, None)), "WM6010");
            let i = install(&p, None, &Host { platform: &Platform::here().to_string(), ..host }, &modules, &any, None).unwrap();
            assert!(i.dir.join(format!("bin/{}/main", Platform::here())).is_file());
        }

        // A package that fails half way leaves nothing.
        let p = make("2.0.0", "", &ours);
        let mut files = read(&p);
        files.insert("i.svg".into(), b"changed".to_vec());
        write(&p, &files).unwrap();
        assert_eq!(code(put(&p, any)), "WM6005");
        let left: Vec<_> = std::fs::read_dir(modules.join("hello")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(left.iter().all(|n| n.to_str().unwrap().starts_with("1.")), "{left:?}");
    }

    /// A package of a module at a version, signed. A dated one is made as `witty pack` makes it.
    fn release(root: &Path, version: &str, data: &str, k: &Path) -> PathBuf {
        let dir = tempfile::tempdir_in(root).unwrap().keep();
        let r: Release = version.parse().unwrap();
        let own = if r.in_progress() { "0.5.2" } else { version };
        let more = if data.is_empty() {
            String::new()
        } else {
            format!(
                r#","data":{data},"processes":{{"main":{{"limits":{{"memory":"8MB","cpu":0.1}}}}}},"permissions":[{{"capability":"data","why":"Keeps what people save."}}]"#
            )
        };
        let text = format!(
            r#"{{"id":"hello","name":"H","version":"{own}","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"{more}}}"#
        );
        std::fs::write(dir.join(FILE), &text).unwrap();
        let mut files = Files::from([(FILE.to_owned(), text.clone().into_bytes())]);
        if r.in_progress() {
            files.insert(FILE.into(), text.replace("\"0.5.2\"", &format!("\"{version}\",\"line\":\"0.5\"")).into_bytes());
        }
        if !data.is_empty() {
            files.insert("bin/linux-x64/main".into(), b"program".to_vec());
        }
        let list: String = files.iter().map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b)))).collect();
        files.insert(DIGESTS.into(), list.into_bytes());
        let p = dir.join("p.wmod");
        write(&p, &files).unwrap();
        sign(&p, k).unwrap();
        p
    }

    #[test]
    fn a_changed_channel_installs_any_number_that_opens_the_data() {
        let d = tempfile::tempdir().unwrap();
        let k = d.path().join("k.key");
        std::fs::write(&k, keygen().0).unwrap();
        let modules = d.path().join("modules");
        let host = Host { server: Server { version: "2026.12.22-testing.1", line: Some("0.10"), api: "7.2" }, platform: "linux-x64" };
        let two = r#"{"format":2,"migrations":"main"}"#;
        let put = |version: &str, data: &str, channel, installed, has| {
            install(&release(d.path(), version, data, &k), None, &host, &modules, &Choice { channel, installed, data: has }, None)
                .map(|i| i.dir)
        };
        let test = "2026.12.22-testing.1";
        assert_eq!(put("0.6.0-alpha", two, Channel::Alpha, None, None).unwrap(), modules.join("hello/0.6.0-alpha"));
        // From alpha to stable is a lower number, and to testing is no number at all.
        put("0.5.0", two, Channel::Stable, Some("0.6.0-alpha"), Some(2)).unwrap();
        put(test, two, Channel::Testing, Some("0.5.0"), Some(2)).unwrap();
        put("2026.12.1-nightly.1", two, Channel::Nightly, Some(test), Some(2)).unwrap();
        // On one channel it only goes forward.
        assert_eq!(code(put("0.4.0", two, Channel::Stable, Some("0.5.0"), Some(2))), "WM6011");
        assert_eq!(code(put("2026.12.21-testing.9", two, Channel::Testing, Some(test), Some(2))), "WM6011");
        put("2026.12.22-testing.2", two, Channel::Testing, Some(test), Some(2)).unwrap();
        // The channel has to offer it.
        for (version, channel) in [("0.7.0-alpha", Channel::Beta), ("0.7.0", Channel::Testing), ("2026.12.23-testing.1", Channel::Nightly)]
        {
            assert_eq!(code(put(version, two, channel, None, Some(2))), "WM6024", "{version} {channel}");
        }
        // And it has to open the data, whichever way the number goes.
        let why = |r: Result<PathBuf>| {
            let e = r.unwrap_err().remove(0);
            assert_eq!(e.code, "WM6023");
            e.message
        };
        assert!(why(put("0.4.1", two, Channel::Stable, Some(test), Some(3))).contains("newer than"));
        assert!(why(put("0.8.0", "", Channel::Stable, Some("0.5.0"), Some(1))).contains("keeps no data"));
        let late = r#"{"format":4,"migratesFrom":3,"migrations":"main"}"#;
        assert!(why(put("0.9.0", late, Channel::Stable, Some("0.5.0"), Some(2))).contains("too old"));
        put("0.9.0", late, Channel::Stable, Some("0.5.0"), Some(3)).unwrap();
        for not in ["0.4.0", "0.4.1", "0.8.0", "0.7.0"] {
            assert!(!modules.join("hello").join(not).exists(), "{not}");
        }
        // A server of another line isn't the one it runs on.
        let old = Host { server: Server { line: Some("0.9"), ..host.server }, ..host };
        let choice = Choice { channel: Channel::Stable, installed: None, data: None };
        assert_eq!(code(install(&release(d.path(), "1.0.0", "", &k), None, &old, &modules, &choice, None)), "WM6010");
    }

    #[test]
    fn a_testing_package_has_its_date_and_line_and_the_module_keeps_its_number() {
        let d = tempfile::tempdir().unwrap();
        package(d.path());
        let own = std::fs::read(d.path().join(FILE)).unwrap();
        let p = crate::project::open(d.path()).unwrap();
        let build = Dated { channel: Channel::Testing, date: day("2026-12-02").unwrap(), build: 3 };
        let made = pack(&p, Platform::here(), Some(&build), &mut |_| {}).unwrap();
        assert!(made.ends_with("dist/hello-2026.12.2-testing.3-any.wmod"), "{made:?}");
        let text = String::from_utf8(read(&made).remove(FILE).unwrap()).unwrap();
        assert!(text.contains(r#""version":"2026.12.2-testing.3", "line": "1.0","publisher""#), "{text}");
        let m = witty_manifest::parse(&text).unwrap();
        assert_eq!((m.version.as_str(), m.line.as_str()), ("2026.12.2-testing.3", "1.0"));
        assert_eq!(std::fs::read(d.path().join(FILE)).unwrap(), own, "the source is as it was");
        // What can't be: a release with a date, no first build, and a module that has a date itself.
        for bad in [Dated { channel: Channel::Stable, ..build }, Dated { build: 0, ..build }, Dated { date: (2026, 2, 30), ..build }] {
            assert_eq!(code(pack(&p, Platform::here(), Some(&bad), &mut |_| {})), "WM6025", "{bad:?}");
        }
        assert_eq!(code(dated("2026.12.2-testing.3", &build)), "WM6025");
        for bad in ["", "2026-2-3", "2026-02-30", "20261222", "2026-12-22T10:00:00Z", "22-12-2026"] {
            assert!(day(bad).is_err(), "{bad}");
        }
        assert!(Release::dated(Channel::Nightly, today(), 1).is_ok());
    }

    #[test]
    fn a_version_withdrawn_for_security_is_not_installed_and_a_broken_one_says_so() {
        let d = tempfile::tempdir().unwrap();
        let p = package(d.path());
        let k = d.path().join("k.key");
        std::fs::write(&k, keygen().0).unwrap();
        sign(&p, &k).unwrap();
        let modules = d.path().join("modules");
        let host = Host { server: Server { version: "0.10.3-alpha", line: None, api: "7.2" }, platform: "linux-x64" };
        let list = |module: &str, version: &str, severity| Withdrawals {
            format: 1,
            module: module.into(),
            withdrawn: vec![Entry { version: version.into(), severity, reason: "It is bad.".into(), at: "2026-12-01T10:00:00Z".into() }],
        };
        let choice = Choice { channel: Channel::Alpha, installed: None, data: None };
        let put = |w: Option<&Withdrawals>| install(&p, None, &host, &modules, &choice, w);

        assert_eq!(code(put(Some(&list("hello", "1.0.0-alpha", Severity::Security)))), "WM6012");
        let why = put(Some(&list("hello", "1.0.0-alpha", Severity::Security))).unwrap_err();
        assert!(why[0].message.contains("It is bad."), "{why:?}");
        assert!(!modules.join("hello").exists(), "nothing is left of a refused version");
        // Another module's list says nothing about this one, and isn't trusted to.
        assert_eq!(code(put(Some(&list("other", "1.0.0-alpha", Severity::Security)))), "WM6013");
        // Other versions of it are fine.
        assert!(put(Some(&list("hello", "0.9.0", Severity::Security))).unwrap().withdrawn.is_none());
        std::fs::remove_dir_all(&modules).unwrap();

        let i = put(Some(&list("hello", "1.0.0-alpha", Severity::Broken))).unwrap();
        assert_eq!(i.withdrawn.unwrap().severity, Severity::Broken);
        assert!(i.dir.join("i.svg").is_file());
        assert!(put(None).unwrap().withdrawn.is_none());
    }
}
