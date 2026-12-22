// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backup, restore, export and removal of the module, with the calls it gets around each. Every one
//! fails closed: what goes wrong leaves the data as it was.

use crate::WittyHost;
use axum::{body::Body, http::Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};
use witty_api::{Problem, module};

/// How long each lifecycle call has.
const WITHIN: Duration = Duration::from_secs(120);

/// The file of a backup that says what it is of.
const ABOUT: &str = "witty-backup.json";

/// What a backup is of, and what the host itself keeps for the module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackedUp {
    /// The module's id.
    pub module: String,
    /// Its version when the backup was made.
    pub version: String,
    /// The format of its data (`data.format`).
    pub format: u32,
    /// Whether the data folder is in it, in `data/`.
    pub files: bool,
    /// The settings an administrator changed.
    pub settings: BTreeMap<String, Value>,
    /// What each person set for themselves.
    pub mine: BTreeMap<String, BTreeMap<String, Value>>,
    /// The module's store.
    pub store: BTreeMap<String, (i64, Value)>,
}

fn broke(what: &str, e: impl std::fmt::Display) -> Problem {
    Problem::new(500, "WM5010", "The files couldn't be copied", format!("{what}: {e}"))
}

/// Copies a folder's files and folders. A link isn't followed, so nothing outside the folder comes
/// along, and nothing is written over.
fn copy_all(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (kind, there) = (e.file_type()?, to.join(e.file_name()));
        if kind.is_dir() {
            copy_all(&e.path(), &there)?;
        } else if kind.is_file() && !there.exists() {
            std::fs::copy(e.path(), there)?;
        }
    }
    Ok(())
}

/// Copies one path of the data folder, a file or a folder, to the same place in the copy. Each part of
/// the path must be there itself and not be a link.
fn copy_extra(data: &Path, to: &Path, path: &str) -> Result<(), Problem> {
    crate::relative(path, "extra")?;
    let mut from = data.to_owned();
    for part in path.split('/') {
        from.push(part);
        let kind = std::fs::symlink_metadata(&from).map_err(|e| broke(path, e))?.file_type();
        if kind.is_symlink() {
            return Err(Problem::mismatch(format!("extra: {path:?} goes through a link, which could lead out of the data folder")));
        }
    }
    let there = to.join(path);
    if from.is_dir() {
        return copy_all(&from, &there).map_err(|e| broke(path, e));
    }
    if let Some(d) = there.parent() {
        std::fs::create_dir_all(d).map_err(|e| broke(path, e))?;
    }
    std::fs::copy(&from, &there).map(drop).map_err(|e| broke(path, e))
}

/// Empties a folder, leaving the folder.
fn empty(dir: &Path) -> Result<(), Problem> {
    let gone = std::fs::remove_dir_all(dir).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    gone.and_then(|()| std::fs::create_dir_all(dir)).map_err(|e| broke("emptying the data folder", e))
}

impl WittyHost {
    /// Calls the module's main process for the host itself.
    async fn hook(&self, process: &str) -> Result<module::ModuleClient, Problem> {
        let c = self.process(process)?.acquire().await?.client(&self.asked(None, process, WITHIN))?;
        Ok(module::ModuleClient(c.0.within(WITHIN)))
    }

    fn data_format(&self) -> u32 {
        self.manifest().data.as_ref().and_then(|d| d.format).unwrap_or(1)
    }

    /// Makes a backup of the module in an empty or new folder: what the host keeps for it and, unless
    /// `data.backup` is `settings`, its `db/` and `files/` with what `lifecycleBackup` adds. `None` when
    /// `data.backup` is `none`. `lifecycleBackup` comes first and an error of it stops the backup;
    /// `lifecycleBackedUp` always comes last, with whether it worked. Secrets are never in it.
    ///
    /// # Errors
    /// The module refused, or the files couldn't be copied. What was copied by then is removed.
    pub async fn backup(&self, to: &Path) -> Result<Option<BackedUp>, Problem> {
        let kind = self.manifest().data.as_ref().map(|d| d.backup.clone()).unwrap_or_default();
        if kind == "none" {
            return Ok(None);
        }
        if std::fs::read_dir(to).is_ok_and(|mut d| d.next().is_some()) {
            return Err(Problem::mismatch(format!("{} isn't empty", to.display())));
        }
        let c = self.hook("").await?;
        let made = match c.lifecycle_backup().await {
            Ok(p) => self.write_backup(to, kind != "settings", &p.extra),
            Err(p) => Err(p),
        };
        if made.is_err() {
            drop(std::fs::remove_dir_all(to)); // half a backup is none
        }
        // The backup stands whatever the module says to this, but it is told in any case.
        if let Err(p) = c.lifecycle_backed_up(&module::BackedUp { worked: made.is_ok() }).await {
            self.record().log("", &format!("after the backup: {p}"));
        }
        made.map(Some)
    }

    fn write_backup(&self, to: &Path, files: bool, extra: &[String]) -> Result<BackedUp, Problem> {
        std::fs::create_dir_all(to).map_err(|e| broke("the backup's folder", e))?;
        if files {
            let copy = to.join("data");
            std::fs::create_dir_all(&copy).map_err(|e| broke("data", e))?;
            for part in ["db", "files"].into_iter().filter(|p| self.data().join(p).is_dir()) {
                copy_all(&self.data().join(part), &copy.join(part)).map_err(|e| broke(part, e))?;
            }
            for path in extra {
                copy_extra(self.data(), &copy, path)?;
            }
        }
        let about = {
            let s = self.state();
            BackedUp {
                module: self.manifest().id.clone(),
                version: self.manifest().version.clone(),
                format: self.data_format(),
                files,
                settings: s.settings.iter().filter(|(k, _)| s.set.contains(*k)).map(|(k, v)| (k.clone(), v.clone())).collect(),
                mine: s.mine.clone(),
                store: s.store.clone(),
            }
        };
        let b = serde_json::to_vec_pretty(&about).map_err(|e| broke(ABOUT, e))?;
        std::fs::write(to.join(ABOUT), b).map_err(|e| broke(ABOUT, e))?;
        Ok(about)
    }

    /// Puts a backup back. `lifecycleRestoring` comes first, to the running module; then the module
    /// stops, its data folder is replaced and it starts again; then come `lifecycleMigrate` when the
    /// backup is of an older format, and `lifecycleRestore`.
    ///
    /// # Errors
    /// The backup is of another module, or of a format this version can't take: nothing was touched. The
    /// module refused, before or after, or the files couldn't be copied: the data that was there is there.
    pub async fn restore(&self, from: &Path) -> Result<(), Problem> {
        let text = std::fs::read(from.join(ABOUT)).map_err(|e| broke(ABOUT, e))?;
        let about: BackedUp = serde_json::from_slice(&text).map_err(|e| Problem::mismatch(format!("{ABOUT}: {e}")))?;
        if about.module != self.manifest().id {
            return Err(Problem::mismatch(format!("the backup is of the module {}", about.module)));
        }
        let to = self.data_format();
        let oldest = self.manifest().data.as_ref().and_then(|d| d.migrates_from).unwrap_or(1);
        if about.format > to || about.format < oldest {
            let why = format!("the backup has data of format {}, and this version takes {oldest} to {to}", about.format);
            return Err(Problem::mismatch(why));
        }
        if about.files && !from.join("data").is_dir() {
            return Err(Problem::mismatch("the backup says it has files, and has no data folder"));
        }
        self.hook("").await?.lifecycle_restoring().await?;

        self.stop_processes().await;
        let before = self.data().with_file_name("data.before");
        let kept = {
            let s = self.state();
            (s.settings.clone(), s.set.clone(), s.mine.clone(), s.store.clone())
        };
        let put = self.put_back(from, &about, &before);
        let done = match put {
            Ok(()) => self.restored(about.format, to).await,
            Err(p) => Err(p),
        };
        if let Err(p) = done {
            self.stop_processes().await;
            let mut undone = Ok(());
            if before.is_dir() {
                undone = std::fs::remove_dir_all(self.data()).and_then(|()| std::fs::rename(&before, self.data()));
            }
            {
                let mut s = self.state();
                (s.settings, s.set, s.mine, s.store) = kept;
                s.save()?;
            }
            // Were the module to start on half the data, it could write over it: it stays off.
            undone.map_err(|e| broke(&format!("the data that was there is in {}", before.display()), e))?;
            self.resume_processes().await;
            return Err(p);
        }
        drop(std::fs::remove_dir_all(&before)); // the restore worked; what is left takes only room
        Ok(())
    }

    /// Puts a backup's files and what the host keeps in place, with the old folder set aside.
    fn put_back(&self, from: &Path, about: &BackedUp, before: &Path) -> Result<(), Problem> {
        if about.files {
            if before.exists() {
                let why = "it is of a restore that didn't end: look at what is in it, and move it away";
                return Err(broke(&before.display().to_string(), why));
            }
            std::fs::rename(self.data(), before).map_err(|e| broke("setting the data aside", e))?;
            copy_all(&from.join("data"), self.data()).map_err(|e| broke("data", e))?;
        }
        let mut s = self.state();
        let old: Vec<String> = s.set.iter().cloned().collect();
        for k in old {
            s.settings.remove(&k);
        }
        s.set = about.settings.keys().cloned().collect();
        s.settings.extend(about.settings.clone());
        (s.mine, s.store) = (about.mine.clone(), about.store.clone());
        s.save()
    }

    /// Starts the module on restored data, and has it take the data over.
    async fn restored(&self, from: u32, to: u32) -> Result<(), Problem> {
        self.resume_processes().await;
        if from < to {
            let migrations = self.manifest().data.as_ref().map(|d| d.migrations.clone()).unwrap_or_default();
            self.hook(&migrations).await?.lifecycle_migrate(&module::Migrate { from: from.into(), to: to.into() }).await?;
        }
        self.hook("").await?.lifecycle_restore().await
    }

    async fn stop_processes(&self) {
        for p in self.processes().values() {
            p.stop().await;
        }
    }

    async fn resume_processes(&self) {
        for p in self.processes().values() {
            p.resume().await;
        }
    }

    /// The module's data as the zip it gives (`lifecycleExport`).
    ///
    /// # Errors
    /// The manifest doesn't say `data.export`, or the module refused.
    pub async fn export(&self) -> Result<Response<Body>, Problem> {
        if !self.manifest().data.as_ref().is_some_and(|d| d.export) {
            return Err(Problem::not_answered("an export: the manifest doesn't say data.export"));
        }
        self.hook("").await?.lifecycle_export(Default::default()).await
    }

    /// Removes the module: `lifecycleUninstall`, then its processes stop, and then its data goes if it is
    /// to. `remove_data` is the administrator's answer; without one the data stays, unless the manifest
    /// says `data.uninstall: remove`, and with `keep` it stays whatever the answer. Gives whether the
    /// data went.
    ///
    /// # Errors
    /// The module refused, or couldn't be asked: it and its data stay as they are.
    pub async fn uninstall(&self, remove_data: Option<bool>) -> Result<bool, Problem> {
        let remove = match self.manifest().data.as_ref().map_or("ask", |d| d.uninstall.as_str()) {
            "remove" => remove_data != Some(false),
            "keep" => false,
            _ => remove_data == Some(true),
        };
        self.hook("").await?.lifecycle_uninstall(&module::Uninstall { remove_data: remove }).await?;
        self.stop().await;
        let cache: PathBuf = self.cache();
        empty(&cache)?;
        if remove {
            empty(self.data())?;
            let mut s = self.state();
            s.settings.clear();
            s.set.clear();
            s.mine.clear();
            s.store.clear();
            s.kept.clear();
            s.save()?;
        }
        Ok(remove)
    }
}
