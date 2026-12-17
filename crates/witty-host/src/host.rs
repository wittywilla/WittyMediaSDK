// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The Host API, from made-up people and items.

use crate::{Kind, Options, Weak, failed, people};
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use witty_api::{
    Problem,
    host::*,
    module::{self, Person},
};
use witty_hostkit::token::{self, Claims};

/// Everything the host keeps. What is serialised is kept between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub settings: BTreeMap<String, Value>,
    /// What each person has set for themselves, by the person's id: only what they changed.
    pub mine: BTreeMap<i64, BTreeMap<String, Value>>,
    pub secrets: BTreeMap<String, String>,
    pub store: BTreeMap<String, (i64, Value)>,
    #[serde(skip)]
    pub people: Vec<Person>,
    #[serde(skip)]
    items: Vec<Item>,
    #[serde(skip)]
    libraries: Vec<Library>,
    /// Who may see statistics, and how many readings have been given.
    #[serde(skip)]
    pub stats: crate::stats::Stats,
    #[serde(skip)]
    file: Option<PathBuf>,
    #[serde(skip)]
    schema: Option<Value>,
}

/// The bytes of the one made-up file every item has.
fn sample() -> Vec<u8> {
    (0..=255).cycle().take(64 << 10).collect()
}

fn libraries() -> Vec<Library> {
    let one = |id: &str, name: &str, kind: &str| Library { id: id.into(), name: name.into(), kind: kind.into() };
    [("films", "Films", "movies"), ("songs", "Songs", "music"), ("pictures", "Pictures", "photos"), ("shelf", "Shelf", "books")]
        .map(|(id, name, kind)| one(id, name, kind))
        .into()
}

fn items() -> Vec<Item> {
    let one = |n: usize, library: &str, kind: &str, title: &str| Item {
        id: format!("item-{n}"),
        library: library.into(),
        kind: kind.into(),
        title: title.into(),
        year: Some(2000 + n as i64),
        files: vec![ItemFile { index: 0, name: format!("sample-{n}.bin"), size: 64 << 10, mime: Some("application/octet-stream".into()) }],
        ..Default::default()
    };
    vec![
        one(1, "films", "movie", "Sample film one"),
        one(2, "films", "movie", "Sample film two"),
        one(3, "films", "movie", "A much longer sample title, to see how a page copes with one that doesn't fit"),
        one(4, "songs", "track", "Sample song"),
        one(5, "pictures", "photo", "Sample picture"),
        one(6, "shelf", "book", "Sample book"),
    ]
    .into_iter()
    .chain(crate::BOOKS.iter().map(|b| {
        let n = b.item.trim_start_matches("item-").parse().unwrap_or_default();
        let mut i = one(n, "shelf", "book", b.title);
        i.files = vec![ItemFile { index: 0, name: b.file.into(), size: 64 << 10, mime: Some("application/octet-stream".into()) }];
        i
    }))
    .collect()
}

impl State {
    pub fn load(o: &Options) -> Result<Self, Problem> {
        let file = o.keep.as_ref().map(|k| k.join("host.json"));
        let mut s: Self = match file.as_ref().map(std::fs::read) {
            Some(Ok(b)) => serde_json::from_slice(&b).map_err(|e| failed("host.json", e))?,
            _ => Self::default(),
        };
        (s.file, s.people, s.items, s.libraries) = (file, people().into(), items(), libraries());
        if !o.manifest.settings.is_empty() {
            let text = std::fs::read_to_string(o.dir.join(&o.manifest.settings)).map_err(|e| failed(&o.manifest.settings, e))?;
            let schema: Value = serde_json::from_str(&text).map_err(|e| failed(&o.manifest.settings, e))?;
            let mine = witty_schemas::person_settings(&schema);
            for (k, v) in schema["properties"].as_object().into_iter().flatten().filter(|(k, _)| !mine.contains(k)) {
                if let Some(d) = v.get("default") {
                    s.settings.entry(k.clone()).or_insert_with(|| d.clone());
                }
            }
            s.schema = Some(schema);
        }
        Ok(s)
    }

    /// Writes what is kept, in one step, so a crash leaves the old file or the new one.
    pub fn save(&self) -> Result<(), Problem> {
        let Some(f) = &self.file else { return Ok(()) };
        let new = f.with_extension("new");
        let b = serde_json::to_vec_pretty(self).map_err(|e| failed("host.json", e))?;
        std::fs::write(&new, b).and_then(|()| std::fs::rename(&new, f)).map_err(|e| failed("host.json", e))
    }

    /// The names of the properties each person sets for themselves.
    pub fn person_names(&self) -> Vec<String> {
        self.schema.as_ref().map(witty_schemas::person_settings).unwrap_or_default()
    }

    /// The defaults of the properties each person sets for themselves.
    fn person_defaults(&self) -> BTreeMap<String, Value> {
        let Some(schema) = &self.schema else { return BTreeMap::new() };
        let mine = witty_schemas::person_settings(schema);
        let all = schema["properties"].as_object().into_iter().flatten();
        all.filter(|(k, _)| mine.contains(k)).filter_map(|(k, v)| Some((k.clone(), v.get("default")?.clone()))).collect()
    }

    /// The server's settings, and the defaults of what each person sets, so a job that acts for
    /// nobody reads something.
    pub fn values(&self) -> BTreeMap<String, Value> {
        let mut all = self.person_defaults();
        all.extend(self.settings.clone());
        all
    }

    /// What a person has: the defaults, and what they set.
    pub fn person_values(&self, person: i64) -> BTreeMap<String, Value> {
        let mut all = self.person_defaults();
        all.extend(self.mine.get(&person).cloned().unwrap_or_default());
        all
    }

    /// Takes a library and its items away, and gives its kind.
    pub fn remove_library(&mut self, id: &str) -> Result<String, Problem> {
        let at = self.libraries.iter().position(|l| l.id == id).ok_or_else(|| missing("library", id))?;
        self.items.retain(|i| i.library != id);
        Ok(self.libraries.remove(at).kind)
    }

    /// An item of the test library, if there is one.
    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn set_settings(&mut self, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let mut all = self.settings.clone();
        all.extend(changed.clone());
        if let Some(s) = &self.schema {
            let mine = witty_schemas::person_settings(s);
            if let Some(k) = changed.keys().find(|k| mine.contains(k)) {
                return Err(Problem::mismatch(format!("{k} is a setting each person sets for themselves, not the server's")));
            }
            let v = witty_schemas::compile(&witty_schemas::split_settings(s).0).map_err(Problem::mismatch)?;
            let wrong = witty_schemas::mismatches(&v, &json!(all));
            if let Some(m) = wrong.first() {
                return Err(Problem::mismatch(format!("{}: {}", m.pointer, m.message)));
            }
        }
        self.settings = all;
        self.save()
    }

    /// Changes what a person has set for themselves. A null takes a value away, so the default
    /// applies again.
    pub fn set_person_settings(&mut self, person: i64, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let Some(schema) = &self.schema else {
            let k = changed.keys().next().map_or(String::new(), |k| format!(" ({k})"));
            return Err(Problem::mismatch(format!("the module has no settings schema{k}")));
        };
        let mine = witty_schemas::person_settings(schema);
        if let Some(k) = changed.keys().find(|k| !mine.contains(k)) {
            let how = if schema["properties"].get(k).is_some() {
                "is a setting of the server's, not a person's"
            } else {
                "isn't one of the module's settings"
            };
            return Err(Problem::mismatch(format!("{k} {how}")));
        }
        let mut own = self.mine.get(&person).cloned().unwrap_or_default();
        for (k, v) in changed {
            if v.is_null() {
                own.remove(&k);
            } else {
                own.insert(k, v);
            }
        }
        let v = witty_schemas::compile(&witty_schemas::split_settings(schema).1).map_err(Problem::mismatch)?;
        if let Some(m) = witty_schemas::mismatches(&v, &json!(own)).first() {
            return Err(Problem::mismatch(format!("{}: {}", m.pointer, m.message)));
        }
        if own.is_empty() {
            self.mine.remove(&person);
        } else {
            self.mine.insert(person, own);
        }
        self.save()
    }
}

pub struct Api(pub Weak);

fn gone() -> Problem {
    Problem::unreachable("WittyHost is stopping")
}

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

/// A page of a list: the cursor is how many came before it.
fn page<T: Clone>(all: &[T], cursor: Option<&str>, limit: i64) -> Result<(Vec<T>, Option<String>), Problem> {
    let from: usize = cursor.unwrap_or("0").parse().map_err(|_| Problem::mismatch("cursor isn't one of the host's"))?;
    let to = from.saturating_add(limit.clamp(1, 500) as usize);
    Ok((all.iter().skip(from).take(to - from).cloned().collect(), (to < all.len()).then(|| to.to_string())))
}

impl HostApi for Api {
    type Ctx = Claims;

    async fn hello(&self, c: Claims) -> Result<HostInfo, Problem> {
        Ok(HostInfo {
            host: "witty dev".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            api: witty_schemas::API.into(),
            module: c.module,
            process: c.process,
            capabilities: c.capabilities,
        })
    }

    async fn renew_token(&self, c: Claims) -> Result<Token, Problem> {
        let (token, expires) = self.0.get().ok_or_else(gone)?.0.signer.mint(c, token::PROCESS);
        Ok(Token { token, expires })
    }

    async fn grants(&self, c: Claims) -> Result<Grants, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let one = |p: &witty_manifest::Permission| Grant {
            capability: p.capability.clone(),
            granted: c.capabilities.contains(&p.capability),
            hosts: p.hosts.clone(),
            programs: p.programs.clone(),
            devices: p.devices.clone(),
            features: p.features.clone(),
        };
        Ok(Grants { grants: h.manifest().permissions.iter().map(one).collect() })
    }

    async fn list_libraries(&self, _: Claims) -> Result<Libraries, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let libraries = h.state().libraries.clone();
        Ok(Libraries { libraries })
    }

    async fn rescan_library(&self, _: Claims, id: String) -> Result<ScanStarted, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        if !h.state().libraries.iter().any(|l| l.id == id) {
            return Err(missing("library", &id));
        }
        h.send(events::LIBRARY_SCAN_FINISHED, json!({"library": id, "added": 0, "changed": 0, "removed": 0}));
        Ok(ScanStarted { task: format!("scan-{id}") })
    }

    async fn list_items(&self, _: Claims, q: ListItemsParams) -> Result<ItemPage, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let text = q.q.unwrap_or_default().to_lowercase();
        let fits = |i: &&Item| {
            q.library.as_ref().is_none_or(|l| *l == i.library)
                && q.kind.as_ref().is_none_or(|k| *k == i.kind)
                && i.title.to_lowercase().contains(&text)
        };
        let state = h.state();
        let all: Vec<Item> = match q.ids.as_deref() {
            None => state.items.iter().filter(fits).cloned().collect(),
            Some(ids) => {
                let ids: Vec<&str> = ids.split(',').filter(|i| !i.is_empty()).collect();
                if ids.len() > 500 {
                    return Err(Problem::mismatch("ids has more than 500 ids"));
                }
                // In the order asked; what the person may see is every item here.
                ids.iter().filter_map(|id| state.items.iter().find(|i| i.id == *id)).filter(fits).cloned().collect()
            }
        };
        drop(state);
        let (items, next) = page(&all, q.cursor.as_deref(), q.limit.unwrap_or(50))?;
        Ok(ItemPage { items, next })
    }

    async fn get_item(&self, _: Claims, id: String) -> Result<Item, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        h.state().items.iter().find(|i| i.id == id).cloned().ok_or_else(|| missing("item", &id))
    }

    async fn update_item(&self, _: Claims, id: String, b: ItemPatch) -> Result<Item, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let item = {
            let mut s = h.state();
            let i = s.items.iter_mut().find(|i| i.id == id).ok_or_else(|| missing("item", &id))?;
            if let Some(t) = b.title {
                i.title = t;
            }
            i.year = b.year.or(i.year);
            i.fields.extend(b.fields);
            i.clone()
        };
        h.send(events::LIBRARY_ITEM_CHANGED, json!({"item": item.id, "library": item.library, "kind": item.kind}));
        Ok(item)
    }

    async fn read_item_file(&self, c: Claims, headers: HeaderMap, id: String, index: i64) -> Result<Response, Problem> {
        let item = self.get_item(c, id).await?;
        item.files.iter().find(|f| f.index == index).ok_or_else(|| missing("file", &index.to_string()))?;
        Ok(ranged(&headers, sample()))
    }

    async fn get_image(&self, _: Claims, _: HeaderMap, path: String) -> Result<Response, Problem> {
        Err(missing("image", &path))
    }

    async fn transcode(&self, c: Claims, b: TranscodeRequest) -> Result<TranscodeStream, Problem> {
        if let Some(id) = b.item {
            self.get_item(c, id).await?;
        }
        let id = format!("stream-{}", &witty_hostkit::secret()[..8]);
        Ok(TranscodeStream { url: format!("/api/streams/{id}/index.m3u8"), id })
    }

    async fn get_settings(&self, c: Claims) -> Result<Settings, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let person = c.person.map(|p| h.state().person_values(p.id)).unwrap_or_default();
        Ok(Settings { values: h.settings(), person })
    }

    async fn put_my_settings(&self, c: Claims, b: PersonSettings) -> Result<(), Problem> {
        let Some(p) = c.person else {
            return Err(Problem::new(
                403,
                "WM4003",
                "No person",
                "putMySettings changes a person's own settings, and this call acts for nobody",
            )
            .fix("Call it with a person's token: from a route a person called, not from a job or an event."));
        };
        self.0.get().ok_or_else(gone)?.set_person_settings(p.id, b.values)
    }

    async fn list_places(&self, c: Claims) -> Result<Places, Problem> {
        if !c.person.as_ref().is_some_and(|p| p.admin) {
            return Err(crate::browse::admins_only());
        }
        tokio::task::spawn_blocking(crate::browse::places).await.map_err(|e| Problem::unreachable(e.to_string()))
    }

    async fn list_folder(&self, c: Claims, q: ListFolderParams) -> Result<Folder, Problem> {
        if !c.person.as_ref().is_some_and(|p| p.admin) {
            return Err(crate::browse::admins_only());
        }
        tokio::task::spawn_blocking(move || crate::browse::folder(&q)).await.map_err(|e| Problem::unreachable(e.to_string()))?
    }

    async fn get_stats_catalog(&self, c: Claims) -> Result<StatsCatalog, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::catalog(viewers, c.person.as_ref())
    }

    async fn get_stats_now(&self, c: Claims, q: GetStatsNowParams) -> Result<StatsNow, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        let (viewers, n) = (s.stats.viewers, s.stats.readings);
        let out = crate::stats::now(viewers, c.person.as_ref(), &q, n)?;
        s.stats.readings += 1;
        Ok(out)
    }

    async fn get_stats_history(&self, c: Claims, q: GetStatsHistoryParams) -> Result<StatsHistory, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::history(viewers, c.person.as_ref(), &q)
    }

    async fn get_stats_drives(&self, c: Claims) -> Result<StatsDrives, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let viewers = h.state().stats.viewers;
        crate::stats::drives(viewers, c.person.as_ref())
    }

    async fn get_stats_report(&self, c: Claims) -> Result<StatsReport, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let s = h.state();
        let libraries: Vec<(String, String, String)> = s.libraries.iter().map(|l| (l.id.clone(), l.name.clone(), l.kind.clone())).collect();
        crate::stats::report(s.stats.viewers, c.person.as_ref(), &libraries)
    }

    async fn get_secret(&self, _: Claims, name: String) -> Result<Secret, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let value = h.state().secrets.get(&name).cloned().ok_or_else(|| missing("secret", &name))?;
        Ok(Secret { name, value })
    }

    async fn list_store(&self, _: Claims, q: ListStoreParams) -> Result<StoreList, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let prefix = q.prefix.unwrap_or_default();
        let one = |(k, (version, value)): (&String, &(i64, Value))| StoreValue { key: k.clone(), value: value.clone(), version: *version };
        let all: Vec<StoreValue> = h.state().store.iter().filter(|(k, _)| k.starts_with(&prefix)).map(one).collect();
        let (entries, next) = page(&all, q.cursor.as_deref(), 100)?;
        Ok(StoreList { entries, next })
    }

    async fn get_store(&self, _: Claims, key: String) -> Result<StoreValue, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let (version, value) = h.state().store.get(&key).cloned().ok_or_else(|| missing("store entry", &key))?;
        Ok(StoreValue { key, value, version })
    }

    async fn put_store(&self, _: Claims, key: String, q: PutStoreParams, b: StorePut) -> Result<StoreValue, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        let now = s.store.get(&key).map_or(0, |e| e.0);
        if let Some(want) = q.if_match.as_ref().filter(|w| w.trim_matches('"') != now.to_string()) {
            return Err(Problem::new(412, "WM4002", "It changed in the meantime", format!("{key} is at version {now}, not {want}")));
        }
        s.store.insert(key.clone(), (now + 1, b.value.clone()));
        s.save()?;
        Ok(StoreValue { key, value: b.value, version: now + 1 })
    }

    async fn delete_store(&self, _: Claims, key: String) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let mut s = h.state();
        s.store.remove(&key);
        s.save()
    }

    async fn notify(&self, c: Claims, b: Notification) -> Result<(), Problem> {
        self.0.get().ok_or_else(gone)?.record().add(Kind::Notification, &c.process, json!(b));
        Ok(())
    }

    async fn job_progress(&self, c: Claims, b: Progress) -> Result<(), Problem> {
        let d = json!({"run": b.run, "state": "running", "done": b.done, "note": b.note});
        self.0.get().ok_or_else(gone)?.record().add(Kind::Job, &c.process, d);
        Ok(())
    }

    async fn list_users(&self, _: Claims) -> Result<Users, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let one = |p: &Person| User { id: p.id, name: p.name.clone(), admin: p.admin, avatar: None };
        let users = h.state().people.iter().map(one).collect();
        Ok(Users { users })
    }

    async fn get_feature(&self, _: Claims, name: String) -> Result<Feature, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let m = h.manifest();
        let f = m.provides.iter().find(|p| p.name == name).ok_or_else(|| missing("shared feature here", &name))?;
        Ok(Feature { name, version: f.version.clone(), provider: m.id.clone() })
    }

    async fn call_feature(&self, c: Claims, name: String, call: String, b: FeatureCall) -> Result<FeatureAnswer, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let f = h.manifest().provides.iter().find(|p| p.name == name).ok_or_else(|| missing("shared feature here", &name))?;
        let l = h.process(&f.process)?.acquire().await?;
        let asked = h.asked(c.person.as_ref(), &f.process, std::time::Duration::from_secs(30));
        l.client(&asked)?.answer_feature(&name, &call, &b).await
    }

    async fn emit_event(&self, c: Claims, b: EmitEvent) -> Result<(), Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let m = h.manifest();
        let declared = m.events.emit.iter().find(|e| e.r#type == b.r#type);
        let declared = declared.ok_or_else(|| Problem::mismatch(format!("witty.json's events.emit has no {}", b.r#type)))?;
        let schema = std::fs::read_to_string(h.0.o.dir.join(Path::new(&declared.schema))).map_err(|e| Problem::mismatch(e.to_string()))?;
        let schema = serde_json::from_str(&schema).map_err(|e| Problem::mismatch(e.to_string()))?;
        let v = witty_schemas::compile(&schema).map_err(Problem::mismatch)?;
        if let Some(w) = witty_schemas::mismatches(&v, &b.data).first() {
            return Err(Problem::mismatch(format!("the event's data{}: {}", w.pointer, w.message)));
        }
        let kind = format!("{}.{}", m.id, b.r#type);
        h.record().add(Kind::Emitted, &c.process, json!({"type": kind, "data": b.data}));
        let e = module::Event { source: m.id.clone(), ..Default::default() };
        h.queue(module::Event { id: witty_hostkit::secret()[..16].into(), r#type: kind, time: jiff::Timestamp::now(), data: b.data, ..e });
        Ok(())
    }

    async fn list_tools(&self, _: Claims) -> Result<Tools, Problem> {
        let h = self.0.get().ok_or_else(gone)?;
        let asked = h.manifest().permission("programs").map(|p| p.programs.clone()).unwrap_or_default();
        let find = |name: &str| {
            let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() };
            let path = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&file)).find(|p| p.is_file())?;
            Some(Tool { name: name.into(), version: None, path: path.to_string_lossy().into_owned() })
        };
        Ok(Tools { tools: asked.iter().filter_map(|p| p.strip_prefix("tool:")).filter_map(find).collect() })
    }
}

/// Answers with a part of a file, or all of it.
fn ranged(h: &HeaderMap, all: Vec<u8>) -> Response {
    let kind = (header::CONTENT_TYPE, "application/octet-stream".to_owned());
    let takes = (header::ACCEPT_RANGES, "bytes".to_owned());
    let Some(r) = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("bytes=")) else {
        return ([kind, takes], all).into_response();
    };
    let (from, to) = r.split_once('-').unwrap_or((r, ""));
    let len = all.len();
    let (from, to) = match (from.parse::<usize>(), to.parse::<usize>()) {
        (Ok(f), Ok(t)) => (f, t.min(len - 1)),
        (Ok(f), Err(_)) => (f, len - 1),
        (Err(_), Ok(last)) => (len.saturating_sub(last), len - 1),
        _ => (1, 0),
    };
    if from > to || from >= len {
        return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))]).into_response();
    }
    let range = (header::CONTENT_RANGE, format!("bytes {from}-{to}/{len}"));
    (StatusCode::PARTIAL_CONTENT, [kind, takes, range], all[from..=to].to_vec()).into_response()
}
