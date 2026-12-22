// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's folder.

use crate::{build, build::Platform};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use witty_diag::Diagnostic;
use witty_host::{Options, WittyHost};
use witty_manifest::{Manifest, release};

/// A module whose manifest could be read.
#[derive(Debug)]
pub struct Project {
    /// Its folder.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// Its routes.
    pub routes: Option<witty_doc::Doc>,
}

/// Runs every check that needs nothing built. The project is there unless the manifest itself is
/// wrong.
pub fn check(dir: &Path) -> (Option<Project>, Vec<Diagnostic>) {
    let mut c = witty_manifest::check(dir, Some(witty_screens_kit::lint));
    c.found.extend(crate::weight::check(dir));
    c.found.extend(crate::pack::unlicensed(dir));
    c.found.extend(c.manifest.iter().flat_map(|m| crate::picture::check(dir, m)));
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.into());
    let p = c.manifest.map(|manifest| Project { dir, manifest, routes: c.routes });
    c.found.extend(p.iter().flat_map(Project::calls));
    (p, c.found)
}

/// Says whether a server version is in the `server` range of the module in a folder. A server whose
/// version is a date is known by its line, such as `0.10`. `Err` when the version isn't one.
pub fn check_server(dir: &Path, manifest: &Manifest, server: &str, line: Option<&str>) -> Result<Option<Diagnostic>, String> {
    let version = server.strip_prefix('v').unwrap_or(server);
    version.parse::<release::Release>()?.line(line)?;
    match release::fits(&manifest.server, version, line) {
        Some(true) => Ok(None),
        Some(false) => {
            let text = std::fs::read_to_string(dir.join(witty_manifest::FILE)).unwrap_or_default();
            let why = format!("it runs on servers {}, and that doesn't include {version}", manifest.server);
            Ok(Some(Diagnostic::new(&crate::WM6021, why).at(witty_manifest::FILE, "/server").locate(&text)))
        }
        None => Err(format!("the range {:?} in witty.json can't be read", manifest.server)),
    }
}

/// Opens a module that is fine, or says what is wrong with it.
pub fn open(dir: &Path) -> Result<Project, Vec<Diagnostic>> {
    match check(dir) {
        (Some(p), found) if !found.iter().any(|d| d.severity == witty_diag::Severity::Error) => Ok(p),
        (_, found) => Err(found),
    }
}

impl Project {
    /// The folder the tools keep things in, which is never part of the module.
    pub fn own(&self) -> PathBuf {
        self.dir.join(".witty")
    }

    /// The commands on its screens that call an operation its routes don't have, and data sources
    /// that nothing runs.
    fn calls(&self) -> Vec<Diagnostic> {
        let Some(unknown) = crate::explain("WM1007") else { return Vec::new() };
        let mut found = Vec::new();
        for file in self.screens() {
            let (Some(f), _) = witty_screens_kit::open(&self.dir, &file) else { continue };
            let witty_screens_kit::Content::Module(mut ui) = f.content else { continue };
            // A data source is answered by a process of the module.
            if let (false, true, Some(idle)) = (ui.sources.is_empty(), self.manifest.processes.is_empty(), crate::explain("WM1009")) {
                let why = "the screens have data sources of the module's own, and it has no process to answer them";
                found.push(Diagnostic::new(idle, why).at(&file, "/sources").locate(&f.text));
            }
            // The password is asked by the app and checked at the route: both have to say it.
            if let Some(password) = crate::explain("WM1094") {
                let own = format!("/api/v2/modules/{}", self.manifest.id);
                for (i, c) in ui.commands.iter().enumerate().filter(|(_, c)| !c.ui_command()) {
                    let ours = |o: &&witty_doc::Op| match c.path.strip_prefix(&own) {
                        Some(path) => o.path == path && o.method.eq_ignore_ascii_case(if c.method.is_empty() { "POST" } else { &c.method }),
                        None => o.id == c.call,
                    };
                    let Some(route) = self.routes.iter().flat_map(|d| &d.ops).find(ours) else { continue };
                    if witty_hostkit::routes::confirms(route) != c.reauth {
                        let why = format!("{} and its route {} have to agree on it", c.op, route.id);
                        found.push(Diagnostic::new(password, why).at(&file, format!("/commands/{i}")).locate(&f.text));
                    }
                }
            }
            let op = |id: &str| self.routes.iter().flat_map(|d| &d.ops).find(|o| o.id == id).map(|o| (o.method.clone(), o.path.clone()));
            for i in ui.resolve(op) {
                let why = format!("no route has the operationId {:?}", ui.commands[i].call);
                found.push(Diagnostic::new(unknown, why).at(&file, format!("/commands/{i}/call")).locate(&f.text));
            }
        }
        found
    }

    /// Its SDUI files, as paths in its folder.
    pub fn screens(&self) -> Vec<String> {
        self.manifest.ui.documents.iter().flat_map(|pattern| witty_manifest::files(&self.dir, pattern)).collect()
    }

    /// Builds every process for this computer, and gives the program of each.
    pub fn programs(&self, release: bool, say: &mut dyn FnMut(&str)) -> Result<BTreeMap<String, PathBuf>, Vec<Diagnostic>> {
        build::all(self, Platform::here(), release, say)
    }

    /// Starts the module on WittyHost, from programs built before.
    pub fn run(&self, programs: &BTreeMap<String, PathBuf>, change: impl FnOnce(&mut Options)) -> Result<WittyHost, witty_api::Problem> {
        let (processes, own): (BTreeMap<_, _>, BTreeMap<_, _>) =
            programs.iter().map(|(n, p)| (n.clone(), p.clone())).partition(|(n, _)| self.manifest.processes.contains_key(n));
        let commands = processes.into_iter().map(|(n, p)| (n, vec![p.to_string_lossy().into_owned()])).collect();
        let mut o = Options::new(&self.dir, self.manifest.clone(), self.routes.clone(), commands);
        o.programs = own;
        change(&mut o);
        WittyHost::start(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_says_which_servers_it_runs_on() {
        let d = tempfile::tempdir().unwrap();
        let text = r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7",
  "server":">=0.10.2-alpha <0.11.0"}"#;
        std::fs::write(d.path().join(witty_manifest::FILE), text).unwrap();
        let m = witty_manifest::parse(text).unwrap();
        for ok in ["0.10.2-alpha", "0.10.3-beta", "v0.10.9", "0.10.99"] {
            assert_eq!(check_server(d.path(), &m, ok, None), Ok(None), "{ok}");
        }
        for not in ["0.10.1-alpha", "0.11.0-alpha", "0.11.0", "1.0.0"] {
            let found = check_server(d.path(), &m, not, None).unwrap().unwrap_or_else(|| panic!("{not}"));
            assert_eq!((found.code.as_str(), found.pointer.as_str(), found.line), ("WM6021", "/server", 2), "{not}");
            assert!(found.message.contains(not), "{}", found.message);
        }
        assert!(check_server(d.path(), &m, "soon", None).is_err());
        let day = "2026.12.22-nightly.1";
        assert_eq!(check_server(d.path(), &m, day, Some("0.10")), Ok(None));
        assert!(check_server(d.path(), &m, day, Some("0.11")).unwrap().is_some());
        assert!(check_server(d.path(), &m, day, None).unwrap_err().contains("line"));
    }
}
