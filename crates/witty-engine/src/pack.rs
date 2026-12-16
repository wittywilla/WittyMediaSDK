// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packages: making, signing and checking them.

use crate::{WM6005, WM6006, WM6007, WM6008, build, build::Platform, project::Project};
use base64::prelude::{BASE64_STANDARD, Engine};
use ed25519_dalek::{
    Signature, Signer, SigningKey, VerifyingKey,
    pkcs8::{DecodePrivateKey, EncodePrivateKey, spki::der::pem::LineEnding},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use witty_diag::Diagnostic;
use witty_manifest::{FILE, Manifest};
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

/// The list of every file's digest, in a package.
pub const DIGESTS: &str = "META-INF/DIGESTS";
/// The publisher's signature of that list.
pub const SIGNATURE: &str = "META-INF/SIGNATURE";
/// The most a package may be, opened up, so a small file can't fill a disk.
const LARGEST: u64 = 4 << 30;

type Files = BTreeMap<String, Vec<u8>>;
type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

/// Builds a module for a platform and makes its package, at `dist/<id>-<version>-<platform>.wmod`.
/// The same files always make the same package, byte for byte.
pub fn pack(p: &Project, to: Platform, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let mut files = Files::new();
    for (name, program) in build::all(p, to, true, say)? {
        let entry = p.manifest.processes[&name].program(&name).to_owned();
        files.insert(format!("bin/{to}/{}", to.file(&entry)), std::fs::read(&program).map_err(io(&program))?);
    }
    for name in named(&p.dir, &p.manifest) {
        let path = p.dir.join(&name);
        files.insert(name, std::fs::read(&path).map_err(io(&path))?);
    }
    let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", hex(&Sha256::digest(b)))).collect();
    files.insert(DIGESTS.into(), digests.into_bytes());

    let on = if p.manifest.processes.is_empty() { "any".to_owned() } else { to.to_string() };
    let out = p.dir.join("dist").join(format!("{}-{}-{on}.wmod", p.manifest.id, p.manifest.version));
    write(&out, &files)?;
    Ok(out)
}

/// Everything the manifest names, and the manifest. Nothing else of the folder is packed, so a key
/// or a note left in it isn't published.
fn named(dir: &Path, m: &Manifest) -> BTreeSet<String> {
    let mut out = BTreeSet::from([FILE.to_owned()]);
    for f in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
        if dir.join(f).is_file() {
            out.insert(f.into());
        }
    }
    let one = [&m.description, &m.icon, &m.routes, &m.settings].into_iter();
    out.extend(
        one.chain(m.provides.iter().map(|p| &p.contract)).chain(m.events.emit.iter().map(|e| &e.schema)).filter(|f| !f.is_empty()).cloned(),
    );
    for d in m.views.values().map(|v| &v.root).chain([&m.locales]).filter(|d| !d.is_empty()) {
        out.extend(witty_manifest::files(dir, &format!("{}/**", d.trim_end_matches('/'))));
    }
    out.extend(m.ui.documents.iter().flat_map(|p| witty_manifest::files(dir, p)));
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn write(out: &Path, files: &Files) -> Result<()> {
    let bad = |e: zip::result::ZipError| vec![Diagnostic::new(&WM6008, format!("{}: {e}", out.display()))];
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        let mode = if name.starts_with("bin/") { 0o755 } else { 0o644 };
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).last_modified_time(DateTime::default());
        z.start_file(name, o.unix_permissions(mode)).map_err(bad)?;
        z.write_all(bytes).map_err(io(out))?;
    }
    let bytes = z.finish().map_err(bad)?.into_inner();
    let new = out.with_extension("new");
    std::fs::create_dir_all(out.parent().unwrap_or(Path::new("."))).map_err(io(out))?;
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, out)).map_err(io(out))
}

fn read(file: &Path) -> Result<Files> {
    let bad = |e: String| vec![Diagnostic::new(&WM6005, format!("{}: {e}", file.display()))];
    let bytes = std::fs::read(file).map_err(io(file))?;
    let mut z = ZipArchive::new(Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let (mut files, mut left) = (Files::new(), LARGEST);
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| bad(e.to_string()))?;
        let name = f.name().to_owned();
        let safe = name.split('/').all(|s| !s.is_empty() && s != "." && s != "..") && !name.contains(['\\', ':', '\0']);
        if !safe || !f.is_file() || f.is_symlink() {
            return Err(bad(format!("{name:?} isn't a file that belongs in a package")));
        }
        let mut b = Vec::new();
        (&mut f).take(left + 1).read_to_end(&mut b).map_err(|e| bad(e.to_string()))?;
        left = left.checked_sub(b.len() as u64).ok_or_else(|| bad("it is too large, opened up".into()))?;
        if files.insert(name.clone(), b).is_some() {
            return Err(bad(format!("{name} is there twice")));
        }
    }
    Ok(files)
}

/// Makes a new key, as the text of its private file, and its public half.
pub fn keygen() -> (String, String) {
    let mut seed = [0; 32];
    getrandom::fill(&mut seed).expect("the system gives random numbers");
    let k = SigningKey::from_bytes(&seed);
    (k.to_pkcs8_pem(LineEnding::LF).expect("a key can be written").to_string(), public(&k))
}

fn public(k: &SigningKey) -> String {
    format!("ed25519:{}", BASE64_STANDARD.encode(k.verifying_key().as_bytes()))
}

/// Signs a package, in place, with the key in a file. Gives the public key.
pub fn sign(package: &Path, key: &Path) -> Result<String> {
    let text = std::fs::read_to_string(key).map_err(io(key))?;
    let k = SigningKey::from_pkcs8_pem(&text).map_err(|e| vec![Diagnostic::new(&WM6007, format!("{}: {e}", key.display()))])?;
    let mut files = read(package)?;
    sound(package, &files)?;
    let s = k.sign(&files[DIGESTS]);
    files.insert(SIGNATURE.into(), format!("{} {}\n", public(&k), BASE64_STANDARD.encode(s.to_bytes())).into_bytes());
    write(package, &files)?;
    Ok(public(&k))
}

/// Checks that a package holds exactly what its list says.
fn sound(package: &Path, files: &Files) -> Result<()> {
    let bad = |e: String| vec![Diagnostic::new(&WM6005, format!("{}: {e}", package.display()))];
    let list = files.get(DIGESTS).ok_or_else(|| bad(format!("it has no {DIGESTS}")))?;
    let list = std::str::from_utf8(list).map_err(|e| bad(e.to_string()))?;
    let listed: BTreeMap<&str, &str> = list.lines().filter_map(|l| l.split_once("  ")).map(|(d, n)| (n, d)).collect();
    for (name, b) in files.iter().filter(|(n, _)| ![DIGESTS, SIGNATURE].contains(&n.as_str())) {
        if listed.get(name.as_str()) != Some(&hex(&Sha256::digest(b)).as_str()) {
            return Err(bad(format!("{name} isn't as it was packed")));
        }
    }
    match listed.keys().find(|n| !files.contains_key(**n)) {
        Some(n) => Err(bad(format!("{n} is missing"))),
        None => Ok(()),
    }
}

/// Checks a package: what it holds, its signature, and its manifest. With a key, it must be
/// signed with that one. Gives the manifest, and the key it is signed with.
pub fn verify(package: &Path, key: Option<&str>) -> Result<(Manifest, String)> {
    let files = read(package)?;
    sound(package, &files)?;
    let bad = |e: &str| vec![Diagnostic::new(&WM6006, format!("{}: {e}", package.display()))];
    let line = files.get(SIGNATURE).ok_or_else(|| bad("it isn't signed"))?;
    let (by, s) =
        std::str::from_utf8(line).ok().and_then(|l| l.trim().split_once(' ')).ok_or_else(|| bad("the signature can't be read"))?;
    let decode = |s: &str| BASE64_STANDARD.decode(s).unwrap_or_default();
    let public = by.strip_prefix("ed25519:").and_then(|k| decode(k).try_into().ok()).and_then(|k| VerifyingKey::from_bytes(&k).ok());
    let s = Signature::from_slice(&decode(s)).map_err(|_| bad("the signature can't be read"))?;
    public
        .ok_or_else(|| bad("the key can't be read"))?
        .verify_strict(&files[DIGESTS], &s)
        .map_err(|_| bad("the signature doesn't match"))?;
    if key.is_some_and(|k| k != by) {
        return Err(bad(&format!("it is signed with another key, {by}")));
    }
    let text = files.get(FILE).map(|b| String::from_utf8_lossy(b)).ok_or_else(|| bad("it has no witty.json"))?;
    Ok((witty_manifest::parse(&text)?, by.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path) -> PathBuf {
        std::fs::write(dir.join("witty.json"), r#"{"id":"hello","name":"H","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha","icon":"i.svg"}"#).unwrap();
        std::fs::write(dir.join("i.svg"), "<svg/>").unwrap();
        std::fs::write(dir.join("signing.key"), "not for anyone").unwrap();
        pack(&crate::project::open(dir).unwrap(), Platform::here(), &mut |_| {}).unwrap()
    }

    fn code(r: Result<(Manifest, String)>) -> String {
        r.unwrap_err()[0].code.clone()
    }

    #[test]
    fn packs_the_same_twice_and_only_what_is_named() {
        let d = tempfile::tempdir().unwrap();
        let p = package(d.path());
        assert!(p.ends_with("dist/hello-1.0.0-alpha-any.wmod"));
        let first = std::fs::read(&p).unwrap();
        assert_eq!(first, std::fs::read(package(d.path())).unwrap());
        assert_eq!(read(&p).unwrap().keys().collect::<Vec<_>>(), [DIGESTS, "i.svg", "witty.json"]);
    }

    #[test]
    fn signed_packages_verify_and_changed_ones_do_not() {
        let d = tempfile::tempdir().unwrap();
        let p = package(d.path());
        assert_eq!(code(verify(&p, None)), "WM6006");
        let (private, public) = keygen();
        let k = d.path().join("k.pem");
        std::fs::write(&k, private).unwrap();
        assert_eq!(sign(&p, &k).unwrap(), public);
        assert_eq!(verify(&p, Some(&public)).unwrap().0.id, "hello");
        assert_eq!(code(verify(&p, Some(&keygen().1))), "WM6006");

        let good = read(&p).unwrap();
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
}
