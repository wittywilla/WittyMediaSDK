// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! WittyStudio: a page on your own computer for making a module. `witty dev` and `witty studio`
//! both run it. Everything it does is `witty-engine`'s or WittyHost's work: this only shows it.

mod server;

use serde::Serialize;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{broadcast, mpsc};
use witty_diag::Diagnostic;
use witty_engine::project::{self, Project};
use witty_host::{Entry, WittyHost};

pub use server::{Server, serve};

/// Something the page, or a terminal, is told.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "what", content = "is", rename_all = "kebab-case")]
pub enum News {
    /// Something happened on the host.
    Entry(Entry),
    /// A line about what the tools are doing.
    Say(String),
    /// What is wrong with the module now.
    Problems(Vec<Diagnostic>),
    /// The module was started, stopped or opened: look again.
    Changed,
    /// A file of a view or page changed: load it again.
    Reload,
    /// A conformance test ended.
    Test(witty_engine::conformance::Test),
}

/// A module being worked on. Clones are the same one.
#[derive(Clone)]
pub struct Studio(Arc<Inner>);

struct Inner {
    dir: Mutex<Option<PathBuf>>,
    host: Mutex<Option<WittyHost>>,
    /// Held while the module is built, started or stopped, as only one of those can go on.
    busy: tokio::sync::Mutex<()>,
    news: broadcast::Sender<News>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
    /// Counts the folders opened, so a watcher of an old one ends.
    opened: AtomicU64,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio").field("dir", &self.dir()).finish_non_exhaustive()
    }
}

impl Default for Studio {
    fn default() -> Self {
        Self(Arc::new(Inner {
            dir: Mutex::default(),
            host: Mutex::default(),
            busy: tokio::sync::Mutex::default(),
            news: broadcast::Sender::new(4096),
            watcher: Mutex::default(),
            opened: AtomicU64::new(0),
        }))
    }
}

impl Studio {
    /// The module's folder.
    pub fn dir(&self) -> Option<PathBuf> {
        self.0.dir.lock().expect("never held over a panic").clone()
    }

    /// The host it runs on, when it runs.
    pub fn host(&self) -> Option<WittyHost> {
        self.0.host.lock().expect("never held over a panic").clone()
    }

    /// Hears all news from now on.
    pub fn follow(&self) -> broadcast::Receiver<News> {
        self.0.news.subscribe()
    }

    fn tell(&self, n: News) {
        let _ = self.0.news.send(n); // nobody may be listening
    }

    /// Opens a module's folder, and watches it: a change starts the module again if it runs.
    pub async fn open(&self, dir: &Path) -> std::io::Result<()> {
        let dir = dir.canonicalize()?;
        self.stop().await;
        let number = self.0.opened.fetch_add(1, Ordering::SeqCst) + 1;
        *self.0.dir.lock().expect("never held over a panic") = Some(dir.clone());
        let (changed, changes) = mpsc::unbounded_channel();
        let root = dir.clone();
        let mut w = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            for p in e.into_iter().filter(|e| !e.kind.is_access()).flat_map(|e| e.paths) {
                let inside = p.strip_prefix(&root).unwrap_or(&p).to_owned();
                let first = inside.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default();
                if !first.is_empty()
                    && !first.starts_with('.')
                    && !["target", "dist", "node_modules", "Cargo.lock"].contains(&first.as_str())
                {
                    let _ = changed.send(inside);
                }
            }
        })
        .map_err(std::io::Error::other)?;
        notify::Watcher::watch(&mut w, &dir, notify::RecursiveMode::Recursive).map_err(std::io::Error::other)?;
        *self.0.watcher.lock().expect("never held over a panic") = Some(w);
        tokio::spawn(self.clone().watch(changes, number));
        self.problems();
        self.tell(News::Changed);
        Ok(())
    }

    async fn watch(self, mut changes: mpsc::UnboundedReceiver<PathBuf>, number: u64) {
        while let Some(first) = changes.recv().await {
            let mut all = vec![first];
            // One save is often several changes, so wait until it is quiet.
            while let Ok(Some(p)) = tokio::time::timeout(Duration::from_millis(250), changes.recv()).await {
                all.push(p);
            }
            if self.0.opened.load(Ordering::SeqCst) != number {
                return;
            }
            let Some(p) = self.problems() else { continue };
            let shown = |f: &PathBuf| p.manifest.views.values().any(|v| f.starts_with(&v.root));
            if all.iter().all(shown) {
                self.tell(News::Reload);
            } else if self.host().is_some() {
                self.tell(News::Say("A file changed, so the module starts again".into()));
                let _ = self.start().await;
            }
        }
    }

    /// Checks the module, tells what is wrong, and gives the project when its manifest can be read.
    pub fn problems(&self) -> Option<Project> {
        let (p, found) = project::check(&self.dir()?);
        self.tell(News::Problems(found));
        p
    }

    /// Builds the module and starts it, in place of one that runs. When it can't be built, the
    /// one that runs goes on.
    pub async fn start(&self) -> Result<(), Vec<Diagnostic>> {
        let one = self.0.busy.lock().await;
        let dir = self.dir().unwrap_or_default();
        self.tell(News::Changed); // it is building now
        let s = self.clone();
        let built = tokio::task::spawn_blocking(move || {
            let p = project::open(&dir)?;
            let programs = p.programs(false, &mut |l| s.tell(News::Say(l.into())))?;
            Ok::<_, Vec<Diagnostic>>((p, programs))
        });
        let (p, programs) = match built.await.expect("building doesn't panic") {
            Ok(b) => b,
            Err(found) => {
                drop(one);
                self.tell(News::Problems(found.clone()));
                self.tell(News::Changed);
                return Err(found);
            }
        };
        self.end().await;
        let keep = p.own();
        let h = p.run(&programs, |o| o.keep = Some(keep)).map_err(|e| {
            let found = vec![Diagnostic::new(&witty_host::CODES[0], e.to_string())];
            self.tell(News::Problems(found.clone()));
            found
        })?;
        let (mut live, s, before) = (h.record().follow(), self.clone(), h.record().since(0));
        tokio::spawn(async move {
            let last = before.last().map_or(0, |e| e.id);
            before.into_iter().for_each(|e| s.tell(News::Entry(e)));
            loop {
                match live.recv().await {
                    Ok(e) if e.id > last => s.tell(News::Entry(e)),
                    Err(broadcast::error::RecvError::Closed) => return,
                    _ => {}
                }
            }
        });
        // So that a module that can't start says so now, not at the first call.
        for p in h.processes().values() {
            let p = p.clone();
            tokio::spawn(async move { drop(p.acquire().await) });
        }
        *self.0.host.lock().expect("never held over a panic") = Some(h);
        drop(one);
        self.tell(News::Say("The module runs".into()));
        self.tell(News::Changed);
        Ok(())
    }

    async fn end(&self) {
        let h = self.0.host.lock().expect("never held over a panic").take();
        if let Some(h) = h {
            h.stop().await;
        }
    }

    /// Stops the module.
    pub async fn stop(&self) {
        let one = self.0.busy.lock().await;
        self.end().await;
        drop(one);
        self.tell(News::Changed);
    }

    /// Builds the module as it is released and runs the conformance tests.
    pub async fn test(&self) -> Result<witty_engine::conformance::Results, Vec<Diagnostic>> {
        let _one = self.0.busy.lock().await;
        let (dir, s) = (self.dir().unwrap_or_default(), self.clone());
        let built = tokio::task::spawn_blocking(move || {
            let p = project::open(&dir)?;
            let programs = p.programs(true, &mut |l| s.tell(News::Say(l.into())))?;
            Ok::<_, Vec<Diagnostic>>((p, programs))
        });
        let (p, programs) = built.await.expect("building doesn't panic")?;
        let r = witty_engine::conformance::test(&p, &programs, &mut |t| self.tell(News::Test(t.clone()))).await;
        r.map_err(|e| vec![Diagnostic::new(&witty_host::CODES[0], e.to_string())])
    }

    /// Everything the page shows that isn't news.
    pub fn state(&self) -> Value {
        let Some(dir) = self.dir() else { return json!({"folder": null, "templates": templates()}) };
        let (p, found) = project::check(&dir);
        let h = self.host();
        let processes: Vec<Value> = h.iter().flat_map(WittyHost::processes).map(|(name, p)| {
            let u = p.usage();
            json!({"name": name, "state": p.state(), "why": p.why(), "pid": p.pid(), "memory": u.map(|u| u.memory), "cpuMs": u.map(|u| u.cpu.as_millis() as u64)})
        }).collect();
        let ops: Vec<Value> = p.iter().filter_map(|p| p.routes.as_ref()).flat_map(|d| &d.ops).map(|o| {
            let params: Vec<&str> = o.params.iter().map(|p| p.name.as_str()).collect();
            json!({"id": o.id, "method": o.method, "path": o.path, "summary": o.summary, "auth": o.ext.get("x-witty-auth"), "params": params, "body": o.body.is_some()})
        }).collect();
        let screens = p.as_ref().map(Project::screens);
        json!({
            "folder": dir,
            "screens": screens,
            "templates": templates(),
            "manifest": p.map(|p| p.manifest),
            "text": std::fs::read_to_string(dir.join(witty_manifest::FILE)).unwrap_or_default(),
            "problems": found,
            "running": h.is_some(),
            "busy": self.0.busy.try_lock().is_err(),
            "processes": processes,
            "routes": ops,
            "people": witty_host::people(),
            "books": h.as_ref().map(|h| h.books().iter().map(|b| json!({"item": b.item, "format": b.format, "title": b.title})).collect::<Vec<_>>()),
            "events": witty_api::host::events::ALL,
            "settings": h.as_ref().map(|h| {
                let mine = h.person_setting_names();
                h.settings().into_iter().filter(|(k, _)| !mine.contains(k)).collect::<std::collections::BTreeMap<_, _>>()
            }),
            "personSettings": h.as_ref().filter(|h| !h.person_setting_names().is_empty()).map(|h| {
                witty_host::people().iter().map(|p| (p.id.to_string(), h.person_settings(p.id))).collect::<std::collections::BTreeMap<_, _>>()
            }),
            "capabilities": witty_schemas::capabilities().iter().map(|c| json!({"name": c.name, "summary": c.summary, "risk": format!("{:?}", c.risk).to_lowercase()})).collect::<Vec<_>>(),
        })
    }
}

fn templates() -> Vec<Value> {
    witty_engine::new::TEMPLATES.iter().map(|t| json!({"name": t.name, "about": t.about})).collect()
}
