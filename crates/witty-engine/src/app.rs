// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `witty pack --app`: a module as an app of its own for Windows, macOS or Linux, in one archive with
//! everything in it. The app's program is made here from a few lines around `witty-app`, so it has the
//! module's name and icon; the module in it is the package `witty pack` makes, unpacked. Nothing is
//! signed.

use crate::{
    WM6001, WM6003, WM6008, WM6031,
    build::{self, Platform},
    pack::{self, Dated},
    project::Project,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::Command,
};
use witty_app::{Extras, extras, paths};
use witty_diag::Diagnostic;
use witty_hostkit::package::Package;
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

type Result<T> = std::result::Result<T, Vec<Diagnostic>>;

/// How an app is made.
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    /// A testing or nightly build.
    pub dated: Option<Dated>,
    /// The programs the app brings for `tool:` permissions: a folder of them, or one with a folder per
    /// platform. `tools/` in the module's folder, without it.
    pub tools: Option<PathBuf>,
    /// A copy of the SDK on this computer, in place of the published one.
    pub sdk: Option<PathBuf>,
}

/// A file of the archive.
struct Entry {
    bytes: Vec<u8>,
    runs: bool,
}
type Entries = BTreeMap<String, Entry>;

fn io(p: &Path) -> impl Fn(std::io::Error) -> Vec<Diagnostic> + '_ {
    move |e| vec![Diagnostic::new(&WM6008, format!("{}: {e}", p.display()))]
}

fn wrong(why: impl Into<String>) -> Vec<Diagnostic> {
    vec![Diagnostic::new(&WM6031, why.into())]
}

/// What an app is called, and what it looks like.
struct Face {
    name: String,
    /// The name of its program and folder.
    file: String,
    id: String,
    icon: Option<image::DynamicImage>,
}

fn face(p: &Project, e: &Extras) -> Result<Face> {
    let name = if e.name.is_empty() { p.manifest.name.clone() } else { e.name.clone() };
    let icon = match e.picture(&p.dir, &p.manifest.icon) {
        None => None,
        Some(file) => {
            let i = image::ImageReader::open(&file).and_then(image::ImageReader::with_guessed_format).map_err(io(&file))?;
            let i = i.decode().map_err(|e| wrong(format!("the icon {}: {e}", file.display())))?;
            if i.width() != i.height() || i.width() < 256 {
                return Err(wrong(format!("the icon {} is {} by {} pixels", file.display(), i.width(), i.height())));
            }
            Some(i)
        }
    };
    Ok(Face { file: paths::file_name(&name), id: e.id(&p.manifest.id), name, icon })
}

impl Face {
    fn sized(&self, size: u32) -> Option<image::DynamicImage> {
        self.icon.as_ref().map(|i| i.resize_exact(size, size, image::imageops::FilterType::Lanczos3))
    }

    /// The icon of a Windows program.
    fn ico(&self) -> Result<Option<Vec<u8>>> {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let mut frames = Vec::new();
        for size in [16, 24, 32, 48, 64, 128, 256] {
            let Some(i) = self.sized(size) else { return Ok(None) };
            let i = i.into_rgba8();
            frames.push(IcoFrame::as_png(&i, size, size, image::ExtendedColorType::Rgba8).map_err(|e| wrong(format!("the icon: {e}")))?);
        }
        let mut out = Vec::new();
        IcoEncoder::new(&mut out).encode_images(&frames).map_err(|e| wrong(format!("the icon: {e}")))?;
        Ok(Some(out))
    }

    /// The icon of a macOS app.
    fn icns(&self) -> Result<Option<Vec<u8>>> {
        let bad = |e: std::io::Error| wrong(format!("the icon: {e}"));
        let mut family = icns::IconFamily::new();
        for size in [16, 32, 64, 128, 256, 512, 1024] {
            let Some(i) = self.sized(size) else { return Ok(None) };
            let i = icns::Image::from_data(icns::PixelFormat::RGBA, size, size, i.into_rgba8().into_raw()).map_err(bad)?;
            family.add_icon(&i).map_err(bad)?;
        }
        let mut out = Vec::new();
        family.write(&mut out).map_err(bad)?;
        Ok(Some(out))
    }
}

/// The folder the app's program is built in, with a package of a few lines around `witty-app`.
fn package(p: &Project, f: &Face, version: &str, o: &AppOptions) -> Result<PathBuf> {
    let dir = p.own().join("app");
    std::fs::create_dir_all(dir.join("src")).map_err(io(&dir))?;
    let from = match &o.sdk {
        Some(sdk) => {
            let at = sdk.join("crates/witty-app");
            let at = at.canonicalize().map_err(io(&at))?;
            json!({"path": at})
        }
        None => json!({"git": "https://github.com/wittywilla/WittyModule", "tag": format!("v{}", env!("CARGO_PKG_VERSION"))}),
    };
    let ico = f.ico()?;
    let mut cargo = json!({
        "package": {"name": "witty-packed-app", "version": version, "edition": "2024", "publish": false, "description": f.name, "license": p.manifest.license},
        "bin": [{"name": "witty-packed-app", "path": "src/main.rs"}],
        "features": {"window": ["witty-app/window"]},
        "dependencies": {"witty-app": from},
        "profile": {"release": {"lto": true, "codegen-units": 1, "strip": true}},
        "workspace": {},
    });
    // Only a computer with Windows builds for Windows, and there the program gets its icon and name.
    cargo["target"] = json!({"cfg(windows)": {"build-dependencies": {"winresource": "0.1"}}});
    let icon = if ico.is_some() { "r.set_icon(\"icon.ico\");" } else { "" };
    let build = format!(
        "fn main() {{\n    println!(\"cargo:rerun-if-changed=icon.ico\");\n    #[cfg(windows)]\n    {{\n        let mut r = winresource::WindowsResource::new();\n        \
         r.set(\"ProductName\", {name}).set(\"FileDescription\", {name});\n        {icon}\n        r.compile().expect(\"the app's icon and name\");\n    }}\n}}\n",
        // As Rust source has it.
        name = format!("{:?}", f.name)
    );
    let main =
        "#![cfg_attr(windows, windows_subsystem = \"windows\")]\n\nfn main() -> std::process::ExitCode {\n    witty_app::program()\n}\n";
    let toml = toml::to_string(&cargo).map_err(|e| wrong(format!("the app's Cargo.toml: {e}")))?;
    let mut files = vec![("Cargo.toml", toml.into_bytes()), ("build.rs", build.into_bytes()), ("src/main.rs", main.as_bytes().to_vec())];
    files.extend(ico.map(|i| ("icon.ico", i)));
    for (name, bytes) in files {
        let path = dir.join(name);
        // Written only when it differs, so cargo builds again only when something changed.
        if std::fs::read(&path).ok().as_deref() != Some(&bytes) {
            std::fs::write(&path, bytes).map_err(io(&path))?;
        }
    }
    Ok(dir)
}

/// Builds the app's program for a Rust target.
fn program(dir: &Path, target: &str, window: bool, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let installed = Command::new("rustup").args(["target", "list", "--installed"]).output().map(|o| o.stdout).unwrap_or_default();
    if !installed.is_empty() && !String::from_utf8_lossy(&installed).lines().any(|l| l == target) {
        let d = Diagnostic::new(&WM6003, format!("the app can't be built here: rustup doesn't have {target}"));
        return Err(vec![d.fix(format!("Run: rustup target add {target}"))]);
    }
    let mut c = Command::new("cargo");
    c.current_dir(dir).args(["build", "--release", "--message-format=json-render-diagnostics", "--target", target]);
    if window {
        c.args(["--features", "window"]);
    }
    if target.ends_with("-pc-windows-msvc") {
        build::static_crt(&mut c);
    }
    say(&format!("Building the app for {target}"));
    let mut made = None;
    let ok = build::run(c, say, |l| {
        let Ok(v) = serde_json::from_str::<Value>(l) else { return };
        if v["reason"] == "compiler-artifact" && v["target"]["name"] == "witty-packed-app" && v["target"]["kind"][0] == "bin" {
            made = v["executable"].as_str().map(PathBuf::from);
        }
    });
    let failed = |why: String| vec![Diagnostic::new(&WM6001, format!("the app: {why}"))];
    match ok.map_err(failed)? {
        true => made.ok_or_else(|| failed("cargo made no program".into())),
        false => Err(failed("cargo stopped with an error".into())),
    }
}

/// The programs the app brings for the module, and what is wrong with them.
fn tools(p: &Project, to: Platform, o: &AppOptions, say: &mut dyn FnMut(&str)) -> Result<Entries> {
    let permission = p.manifest.permission("programs");
    let asked: Vec<&str> =
        permission.map(|x| x.programs.as_slice()).unwrap_or_default().iter().filter_map(|x| x.strip_prefix("tool:")).collect();
    if asked.is_empty() {
        return Ok(Entries::new());
    }
    let all = o.tools.clone().unwrap_or_else(|| p.dir.join("tools"));
    let own = all.join(to.to_string());
    let dir = if own.is_dir() { own } else { all };
    let missing: Vec<&str> = asked.iter().copied().filter(|t| !dir.join(to.file(t)).is_file()).collect();
    if !missing.is_empty() {
        let why = format!("the module asks for {} and {} has no such program for {to}", missing.join(" and "), dir.display());
        if !permission.is_some_and(|x| x.optional) {
            return Err(wrong(why));
        }
        say(&format!("{why}: the app goes without, as the module says it can"));
    }
    let mut out = Entries::new();
    let mut refused = Vec::new();
    for name in witty_manifest::files(&dir, "**") {
        let path = dir.join(&name);
        let bytes = std::fs::read(&path).map_err(io(&path))?;
        refused.extend([witty_manifest::refuse(&name), witty_manifest::needs_vc_runtime(&name, &bytes)].into_iter().flatten());
        out.insert(name, Entry { runs: pack::is_program(&bytes), bytes });
    }
    if refused.is_empty() { Ok(out) } else { Err(refused) }
}

/// The files of the module as its package has them, and what only its app reads.
fn module(p: &Project, wmod: &Path, e: &Extras) -> Result<Entries> {
    let folder = tempfile::tempdir().map_err(io(wmod))?;
    let dir = folder.path().join("module");
    std::fs::create_dir(&dir).map_err(io(&dir))?;
    Package::open(wmod).and_then(|mut p| p.files(Some(&dir)))?;
    let mut out = Entries::new();
    for name in witty_manifest::files(&dir, "**") {
        let bytes = std::fs::read(dir.join(&name)).map_err(io(wmod))?;
        let runs = name.starts_with("bin/") || (name.starts_with("bundled/") && pack::is_program(&bytes));
        out.insert(name, Entry { bytes, runs });
    }
    for name in [extras::FILE, &e.icon].into_iter().filter(|n| !n.is_empty()) {
        let path = p.dir.join(name);
        if path.is_file() {
            out.insert(name.to_owned(), Entry { bytes: std::fs::read(&path).map_err(io(&path))?, runs: false });
        }
    }
    Ok(out)
}

/// What macOS reads of an app.
fn info(f: &Face, e: &Extras, version: &str) -> Result<Vec<u8>> {
    // It takes numbers alone: a build's words are left to the long text.
    let numbers = version.split(['-', '+']).next().unwrap_or(version);
    let types: Vec<Value> = e
        .files
        .iter()
        .map(|k| {
            json!({"CFBundleTypeName": k.name, "CFBundleTypeRole": "Viewer", "LSHandlerRank": "Alternate", "CFBundleTypeExtensions": k.extensions, "CFBundleTypeMIMETypes": k.types})
        })
        .collect();
    let mut all = json!({
        "CFBundleName": f.name, "CFBundleDisplayName": f.name, "CFBundleIdentifier": f.id, "CFBundleExecutable": f.file,
        "CFBundlePackageType": "APPL", "CFBundleInfoDictionaryVersion": "6.0", "CFBundleShortVersionString": numbers, "CFBundleVersion": numbers,
        "CFBundleGetInfoString": format!("{} {version}", f.name), "NSHighResolutionCapable": true, "LSMinimumSystemVersion": "11.0",
        // Its own page is at this computer's loopback address, and only there.
        "NSAppTransportSecurity": {"NSAllowsLocalNetworking": true},
    });
    if f.icon.is_some() {
        all["CFBundleIconFile"] = json!("icon.icns");
    }
    if !types.is_empty() {
        all["CFBundleDocumentTypes"] = json!(types);
    }
    let mut out = Vec::new();
    plist::to_writer_xml(&mut out, &all).map_err(|e| wrong(format!("Info.plist: {e}")))?;
    Ok(out)
}

/// Whose work the app's own program holds.
fn credits(dir: &Path, target: &str, say: &mut dyn FnMut(&str)) -> Result<witty_credits::Credits> {
    let collect = witty_credits::Collect {
        manifest_path: dir.join("Cargo.toml"),
        target: Some(target.to_owned()),
        features: vec!["window".into()],
        ..witty_credits::Collect::default()
    };
    let c = witty_credits::Credits::collect(&collect).map_err(|e| vec![Diagnostic::new(&WM6008, format!("the app's credits: {e}"))])?;
    for p in c.check(&witty_credits::Policy::default()).problems {
        say(&format!("The app's credits: {p}"));
    }
    Ok(c)
}

/// Makes the app for a platform, in `dist/`, and gives the archive: a zip for Windows and macOS, a
/// `.tar.gz` for Linux.
pub fn pack(p: &Project, to: Platform, o: &AppOptions, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let e = Extras::read(&p.dir).map_err(wrong)?;
    let f = face(p, &e)?;
    let brought = tools(p, to, o, say)?;
    let version = match &o.dated {
        Some(d) => pack::dated(&p.manifest.version, d)?.0.to_string(),
        None => p.manifest.version.clone(),
    };
    let wmod = pack::pack(p, to, o.dated.as_ref(), say)?;
    let files = module(p, &wmod, &e)?;
    let dir = package(p, &f, &version, o)?;

    let (root, programs, inside) = match to.os {
        "macos" => (format!("{}.app/Contents", f.file), format!("MacOS/{}", f.file), "Resources/"),
        "windows" => (f.file.clone(), to.file(&f.file), ""),
        _ => (f.file.clone(), p.manifest.id.clone(), ""),
    };
    let mut all = Entries::new();
    let mut put = |name: String, bytes: Vec<u8>, runs: bool| all.insert(format!("{root}/{name}"), Entry { bytes, runs });
    let read = |file: PathBuf| std::fs::read(&file).map_err(io(&file));
    if to.os == "linux" {
        // A program linked with the system's web view doesn't even start where there is none. So the
        // one people start needs nothing of the system, and starts the other when that can run.
        put(programs.clone(), read(program(&dir, to.target, false, say)?)?, true);
        put(format!("window/{programs}"), read(program(&dir, to.helper_target(), true, say)?)?, true);
    } else {
        put(programs, read(program(&dir, to.target, true, say)?)?, true);
    }
    if to.os == "macos" {
        put("Info.plist".into(), info(&f, &e, &version)?, false);
        put("PkgInfo".into(), b"APPL????".to_vec(), false);
        if let Some(i) = f.icns()? {
            put("Resources/icon.icns".into(), i, false);
        }
    }
    let c = credits(&dir, to.helper_target(), say)?;
    put(format!("{inside}{}", witty_credits::JSON_FILE), c.json().into_bytes(), false);
    put(format!("{inside}{}", witty_credits::MARKDOWN_FILE), c.markdown().into_bytes(), false);
    for (folder, files) in [("module", files), ("tools", brought)] {
        for (name, file) in files {
            put(format!("{inside}{folder}/{name}"), file.bytes, file.runs);
        }
    }

    let end = if to.os == "linux" { "tar.gz" } else { "zip" };
    let out = p.dir.join("dist").join(format!("{}-app-{version}-{to}.{end}", p.manifest.id));
    let bytes = if to.os == "linux" { tarred(&all) } else { zipped(&all) }.map_err(io(&out))?;
    let new = out.with_extension("new");
    std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, &out)).map_err(io(&out))?;
    Ok(out)
}

fn mode(e: &Entry) -> u32 {
    if e.runs { 0o755 } else { 0o644 }
}

fn zipped(all: &Entries) -> std::io::Result<Vec<u8>> {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, e) in all {
        let o = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).last_modified_time(DateTime::default());
        z.start_file(name, o.system(zip::System::Unix).unix_permissions(mode(e)))?;
        z.write_all(&e.bytes)?;
    }
    Ok(z.finish()?.into_inner())
}

fn tarred(all: &Entries) -> std::io::Result<Vec<u8>> {
    let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    let mut folders = BTreeSet::new();
    let header = |kind: tar::EntryType, mode: u32, size: usize| {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_mode(mode);
        h.set_size(size as u64);
        h
    };
    for (name, e) in all {
        // Its folders first, or they would get whatever modes the system that unpacks it likes.
        for (i, _) in name.match_indices('/') {
            let folder = &name[..=i];
            if folders.insert(folder) {
                t.append_data(&mut header(tar::EntryType::Directory, 0o755, 0), folder, std::io::empty())?;
            }
        }
        t.append_data(&mut header(tar::EntryType::Regular, mode(e), e.bytes.len()), name, e.bytes.as_slice())?;
    }
    t.into_inner()?.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_keeps_what_runs_and_what_macos_reads() {
        let all = Entries::from([
            ("Sample/sample".to_owned(), Entry { bytes: b"\x7fELF".to_vec(), runs: true }),
            ("Sample/module/witty.json".to_owned(), Entry { bytes: b"{}".to_vec(), runs: false }),
        ]);
        let bytes = tarred(&all).unwrap();
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()));
        let modes: Vec<(String, u32)> = t
            .entries()
            .unwrap()
            .map(std::result::Result::unwrap)
            .map(|e| (e.path().unwrap().to_string_lossy().into_owned(), e.header().mode().unwrap()))
            .collect();
        assert!(modes.iter().any(|(n, m)| n == "Sample/sample" && *m == 0o755));
        assert!(modes.iter().any(|(n, m)| n == "Sample/module/witty.json" && *m == 0o644));
        assert_eq!(zip::ZipArchive::new(Cursor::new(zipped(&all).unwrap())).unwrap().len(), 2);

        let f = Face { name: "Photos & more".into(), file: "Photos & more".into(), id: "org.example.photos".into(), icon: None };
        let e = Extras {
            files: vec![extras::Files { name: "Photo".into(), extensions: vec!["jpg".into()], types: vec!["image/jpeg".into()] }],
            ..Extras::default()
        };
        let text = String::from_utf8(info(&f, &e, "2026.12.22-nightly.1").unwrap()).unwrap();
        for has in ["Photos &amp; more", "<string>2026.12.22</string>", "CFBundleDocumentTypes", "NSAllowsLocalNetworking"] {
            assert!(text.contains(has), "{has}");
        }
    }
}
