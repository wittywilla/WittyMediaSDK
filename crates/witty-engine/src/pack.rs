// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Packages: making, signing and checking them.

use crate::{WM6007, WM6008, build, build::Platform, project::Project};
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
use witty_manifest::{FILE, Manifest};
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub use witty_hostkit::package::{DIGESTS, SIGNATURE, verify};

pub(crate) type Files = BTreeMap<String, Vec<u8>>;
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
    let one = [&m.description, &m.icon, &m.routes, &m.settings, &m.native].into_iter();
    out.extend(
        one.chain(m.provides.iter().map(|p| &p.contract)).chain(m.events.emit.iter().map(|e| &e.schema)).filter(|f| !f.is_empty()).cloned(),
    );
    for d in m.views.values().map(|v| &v.root).chain([&m.locales]).filter(|d| !d.is_empty()) {
        out.extend(witty_manifest::files(dir, &format!("{}/**", d.trim_end_matches('/'))));
    }
    out.extend(m.ui.documents.iter().flat_map(|p| witty_manifest::files(dir, p)));
    if let Some(v) = &m.extends.visualizer {
        for p in [&v.effects, &v.library, &v.transitions, &v.palettes, &v.guard].into_iter().filter(|p| !p.is_empty()) {
            let pattern = if dir.join(p).is_dir() { format!("{}/**", p.trim_end_matches('/')) } else { p.clone() };
            out.extend(witty_manifest::files(dir, &pattern));
        }
    }
    out
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn options(name: &str) -> SimpleFileOptions {
    let mode = if name.starts_with("bin/") { 0o755 } else { 0o644 };
    let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).last_modified_time(DateTime::default());
    o.unix_permissions(mode)
}

pub(crate) fn write(out: &Path, files: &Files) -> Result<()> {
    let bad = |e: zip::result::ZipError| vec![Diagnostic::new(&WM6008, format!("{}: {e}", out.display()))];
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        z.start_file(name, options(name)).map_err(bad)?;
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
    z.start_file(SIGNATURE, options(SIGNATURE)).map_err(bad)?;
    z.write_all(signature.as_bytes()).map_err(io(&new))?;
    z.finish().map_err(bad)?;
    drop(from);
    std::fs::rename(&new, package).map_err(io(package))?;
    Ok(public(&k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_hostkit::{
        package::{Host, install},
        withdrawals::{Entry, Severity, Withdrawals},
    };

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
        assert_eq!(read(&p).keys().collect::<Vec<_>>(), [DIGESTS, "i.svg", "witty.json"]);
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
        let host = Host { version: "0.10.3-alpha", api: "7.2", platform: "linux-x64" };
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

        let old = Host { version: "0.9.5-alpha", ..host };
        assert_eq!(code(install(&make("1.1.0", "", &ours), None, &old, &modules, None)), "WM6010");
        let old = Host { api: "8.0", ..host };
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
        let host = Host { version: "0.10.3-alpha", api: "7.2", platform: "linux-x64" };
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
