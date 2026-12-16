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
use witty_manifest::Manifest;

/// A module whose manifest could be read.
#[derive(Debug)]
pub struct Project {
    /// Its folder.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// Its routes.
    pub routes: Option<witty_gen::Doc>,
}

/// Runs every check that needs nothing built. The project is there unless the manifest itself is
/// wrong.
pub fn check(dir: &Path) -> (Option<Project>, Vec<Diagnostic>) {
    let mut c = witty_manifest::check(dir, None);
    c.found.extend(crate::weight::check(dir));
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.into());
    (c.manifest.map(|manifest| Project { dir, manifest, routes: c.routes }), c.found)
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

    /// Builds every process for this computer, and gives the program of each.
    pub fn programs(&self, release: bool, say: &mut dyn FnMut(&str)) -> Result<BTreeMap<String, PathBuf>, Vec<Diagnostic>> {
        build::all(self, Platform::here(), release, say)
    }

    /// Starts the module on WittyHost, from programs built before.
    pub fn run(&self, programs: &BTreeMap<String, PathBuf>, change: impl FnOnce(&mut Options)) -> Result<WittyHost, witty_api::Problem> {
        let commands = programs.iter().map(|(n, p)| (n.clone(), vec![p.to_string_lossy().into_owned()])).collect();
        let mut o = Options::new(&self.dir, self.manifest.clone(), self.routes.clone(), commands);
        change(&mut o);
        WittyHost::start(o)
    }
}
