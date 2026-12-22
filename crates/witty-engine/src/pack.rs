// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packages: making, signing and checking them.

use crate::{WM6007, WM6008, WM6022, build, build::Platform, project::Project};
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
use witty_manifest::FILE;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub use witty_hostkit::package::{DIGESTS, SIGNATURE, verify};

pub(crate) type Files = BTreeMap<String, Vec<u8>>;
type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

/// Builds a module for a platform and makes its package, at `dist/<id>-<version>-<platform>.wmod`.
/// The same files always make the same package, byte for byte.
///
/// The package holds the programs (a helper's under `bundled/<platform>/`), what the manifest
/// names, that platform's own `bundled/<platform>/` and nothing of another's, and the credits:
/// `credits.json` and `CREDITS.md`, of the manifest's `bundled` entries and of the crates each
/// program built with cargo links for its target. A file no package may hold (WM1041), a crate
/// without a licence text (WM1039) or a bundled part without its credit stops it.
pub fn pack(p: &Project, to: Platform, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let mut files = Files::new();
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
    let own = witty_manifest::files(&p.dir, &format!("{}/{to}/**", witty_manifest::BUNDLED));
    for name in witty_manifest::packed(&p.dir, &p.manifest).into_iter().chain(own) {
        let path = p.dir.join(&name);
        files.entry(name).or_insert(std::fs::read(&path).map_err(io(&path))?);
    }
    // Nothing no package may hold, and no Windows program or library that needs the Visual C++
    // runtime, which a computer without its redistributable doesn't have.
    let refused: Vec<Diagnostic> =
        files.iter().flat_map(|(f, b)| [witty_manifest::refuse(f), witty_manifest::needs_vc_runtime(f, b)]).flatten().collect();
    if !refused.is_empty() {
        return Err(refused);
    }
    let credits = credits(p, &linked)?;
    files.insert(witty_credits::JSON_FILE.into(), credits.json().into_bytes());
    files.insert(witty_credits::MARKDOWN_FILE.into(), credits.markdown().into_bytes());
    let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b)))).collect();
    files.insert(DIGESTS.into(), digests.into_bytes());

    let on = if p.manifest.processes.is_empty() { "any".to_owned() } else { to.to_string() };
    let out = p.dir.join("dist").join(format!("{}-{}-{on}.wmod", p.manifest.id, p.manifest.version));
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
        package::{Host, install},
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
        std::fs::write(dir.join("i.svg"), "<svg/>").unwrap();
        std::fs::write(dir.join("signing.key"), "not for anyone").unwrap();
        pack(&crate::project::open(dir).unwrap(), Platform::here(), &mut |_| {}).unwrap()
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
        let files = read(&pack(&project(program(json!(["runner", "agent", "tool:ffmpeg"]))), here, &mut |_| {}).unwrap());
        assert_eq!(files[&format!("bin/{here}/runner")], b"runner");
        assert_eq!(files[&format!("bundled/{here}/agent")], b"agent");
        assert!(!files.contains_key(&format!("bin/{here}/agent")), "once");
        assert_eq!(code(pack(&project(program(json!(["runner", "nowhere"]))), here, &mut |_| {})), "WM6002");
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
        let p = pack(&project, here, &mut |_| {}).unwrap();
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
        assert_eq!(code(pack(&project, other, &mut |_| {})), "WM1040");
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
        let p = pack(&project, here, &mut |_| {}).unwrap();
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
        let refused = pack(&project, here, &mut |_| {}).unwrap_err();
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
            let p = pack(&crate::project::open(&dir).unwrap(), Platform::here(), &mut |_| {}).unwrap();
            sign(&p, k).unwrap();
            p
        };
        let modules = d.path().join("modules");
        let host = Host { server: Server { version: "0.10.3-alpha", line: None, api: "7.2" }, platform: "linux-x64" };
        let put = |p: &Path| install(p, None, &host, &modules, None);
        let first = make("1.0.0-alpha", "", &ours);
        let i = put(&first).unwrap();
        assert_eq!(i.dir, modules.join("hello/1.0.0-alpha"));
        assert!(i.dir.join("i.svg").is_file());
        put(&first).unwrap(); // the very same again is fine
        assert_eq!(code(put(&make("1.0.0-alpha", r#""summary":"Other","#, &ours))), "WM6011");
        assert_eq!(code(put(&make("0.9.0", "", &ours))), "WM6011");
        assert_eq!(code(put(&make("1.0.0-beta", "", &theirs))), "WM6006");
        put(&make("1.0.0-beta", "", &ours)).unwrap();

        let old = Host { server: Server { version: "0.9.5-alpha", ..host.server }, ..host };
        assert_eq!(code(install(&make("1.1.0", "", &ours), None, &old, &modules, None)), "WM6010");
        let old = Host { server: Server { api: "8.0", ..host.server }, ..host };
        assert_eq!(code(install(&make("1.1.0", "", &ours), None, &old, &modules, None)), "WM6010");
        let runs = r#""processes":{"main":{"limits":{"memory":"8MB","cpu":0.1}}},"build":{"main":{"kind":"command","command":["sh","-c","echo > $WITTY_OUT"]}},"#;
        if cfg!(unix) {
            let p = make("1.1.0", runs, &ours);
            assert_eq!(code(install(&p, None, &Host { platform: "other-x64", ..host }, &modules, None)), "WM6010");
            let i = install(&p, None, &Host { platform: &Platform::here().to_string(), ..host }, &modules, None).unwrap();
            assert!(i.dir.join(format!("bin/{}/main", Platform::here())).is_file());
        }

        // A package that fails half way leaves nothing.
        let p = make("2.0.0", "", &ours);
        let mut files = read(&p);
        files.insert("i.svg".into(), b"changed".to_vec());
        write(&p, &files).unwrap();
        assert_eq!(code(put(&p)), "WM6005");
        let left: Vec<_> = std::fs::read_dir(modules.join("hello")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert!(left.iter().all(|n| n.to_str().unwrap().starts_with("1.")), "{left:?}");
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
        let put = |w: Option<&Withdrawals>| install(&p, None, &host, &modules, w);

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
