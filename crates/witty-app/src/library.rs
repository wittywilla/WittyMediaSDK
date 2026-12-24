// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a page's sections show: the person's folders, what the module's own data sources answer, and
//! the app's own rows. A source only a server has gives nothing, so its section isn't on the page.

use crate::{
    core::{Core, ME, number},
    own,
};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, sync::Arc};
use tokio::runtime::Handle;
use witty_api::{Problem, host as api, module};
use witty_screens::{
    Each, EnumOption, Facet, Item, ItemAction, PropsExt, Resolver, SourceError, SourceRequest, SourceResult, catalogue, module_of,
};

/// Answers for one page. It is used away from the runtime's own threads, as it waits for the host.
pub(crate) struct Shelf<'a> {
    pub core: &'a Arc<Core>,
    pub rt: Handle,
    pub libraries: &'a [api::Library],
    /// What the page was opened with.
    pub params: &'a BTreeMap<String, String>,
}

fn said(p: Problem) -> SourceError {
    if p.status == 404 { SourceError::NotFound } else { SourceError::Said(if p.detail.is_empty() { p.title } else { p.detail }) }
}

/// The facet a filter of a page is, as the host names it.
fn facet(filter: &str) -> Option<&'static str> {
    Some(match filter {
        "genre" => "genre",
        "studio" => "studio",
        "network" => "network",
        "content" => "certificate",
        "year" => "year",
        "decade" => "decade",
        "tag" => "tag",
        "kind" => "kind",
        _ => return None,
    })
}

/// How a page's order is said to the host, and whether it starts from the highest.
fn order(sort: &str) -> Option<(&'static str, bool)> {
    Some(match sort {
        "title" => ("title", false),
        "added" => ("added", true),
        "released" | "year" => ("year", true),
        "rating" => ("score", true),
        _ => return None,
    })
}

impl Shelf<'_> {
    fn id_of(&self, library: &str) -> Option<String> {
        self.libraries.iter().find(|l| l.id == library || number(&l.id).to_string() == library).map(|l| l.id.clone())
    }

    fn list(&self, mut q: api::ListItemsParams, offset: usize, limit: usize) -> Result<SourceResult, SourceError> {
        q.offset = Some(offset as i64).filter(|n| *n > 0);
        q.limit = Some(limit.clamp(1, 100) as i64);
        q.detail = Some(true);
        q.watched_by = Some(ME.into());
        let page = self.rt.block_on(self.core.client().list_items(&q)).map_err(said)?;
        // A file that was opened on its own is in none of the person's folders.
        let loose = self.core.host.loose_libraries();
        Ok(SourceResult {
            more: page.next.is_some(),
            items: page.items.iter().filter(|i| !loose.contains(&i.library)).map(|i| self.core.shown(i)).collect(),
            ..SourceResult::default()
        })
    }

    /// The items a source of the catalogue asks for.
    fn asked(&self, req: &SourceRequest) -> Option<api::ListItemsParams> {
        let text = |k: &str| Some(req.source.id(k)).filter(|v| !v.is_empty());
        let mut q = api::ListItemsParams { kind: text("kind"), ..Default::default() };
        if let Some(l) = text("library") {
            // A library that went has nothing in it, not everything there is.
            q.library = Some(self.id_of(&l)?);
        }
        let chosen = |k: &str| req.filter.get(k).cloned().filter(|v| !v.is_empty()).or_else(|| text(k));
        let mut facets = Map::new();
        for k in ["genre", "studio", "network", "content", "year", "decade", "tag", "kind"] {
            if let (Some(name), Some(v)) = (facet(k), chosen(k)) {
                facets.insert(name.into(), v.into());
            }
        }
        if !facets.is_empty() {
            q.r#where = Some(Value::Object(facets).to_string());
        }
        q.min_score = chosen("minRating").and_then(|v| v.parse().ok());
        Some(q)
    }

    fn sorted(q: &mut api::ListItemsParams, sort: &str, desc: Option<bool>) {
        if let Some((by, down)) = order(sort) {
            q.sort = Some(by.into());
            q.desc = Some(desc.unwrap_or(down)).filter(|d| *d);
        }
    }

    /// What was started and not finished, the last first.
    fn started(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        let Some(mut q) = self.asked(req) else { return Ok(SourceResult::default()) };
        (q.watched_by, q.limit) = (Some(ME.into()), Some(100));
        let mut all = Vec::new();
        for _ in 0..50 {
            let page = self.rt.block_on(self.core.client().list_items(&q)).map_err(said)?;
            all.extend(page.items.into_iter().filter(|i| i.watched.iter().any(|w| !w.done && w.position.is_some_and(|p| p > 0.0))));
            match page.next {
                Some(next) => q.cursor = Some(next),
                None => break,
            }
        }
        all.sort_by_key(|i| std::cmp::Reverse(i.watched.first().and_then(|w| w.at)));
        let total = all.len();
        let mut items = Vec::new();
        for i in all.iter().skip(req.offset).take(req.limit) {
            let whole = self.rt.block_on(self.core.item(&i.id)).map_err(said)?;
            items.push(self.core.shown(&whole));
        }
        Ok(SourceResult { more: req.offset + items.len() < total, items, total, ..SourceResult::default() })
    }

    /// Some of the items, others each day.
    fn mixed(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        let Some(mut q) = self.asked(req) else { return Ok(SourceResult::default()) };
        q.limit = Some(100);
        let page = self.rt.block_on(self.core.client().list_items(&q)).map_err(said)?;
        let day = jiff::Timestamp::now().as_second() / 86_400;
        let mut ids: Vec<(i64, String)> = page.items.into_iter().map(|i| (number(&format!("{day} {}", i.id)), i.id)).collect();
        ids.sort();
        let mut out = SourceResult::default();
        for (_, id) in ids.iter().skip(req.offset).take(req.limit) {
            out.items.push(self.core.shown(&self.rt.block_on(self.core.item(id)).map_err(said)?));
        }
        Ok(out)
    }

    /// What one of the module's own sources answers.
    fn modules(&self, kind: &str, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        let own = req.source.iter().filter(|(k, _)| !matches!(k.as_str(), "type" | "filterable")).map(|(k, v)| (k.clone(), v.clone()));
        let filters = req.filter.iter().map(|(k, v)| (k.clone(), Value::from(v.clone())));
        let mut params: BTreeMap<String, Value> = own.chain(filters).collect();
        self.rt.block_on(self.core.real(&mut params));
        let key = |offset: usize| format!("{kind} {offset} {}", json!(params));
        let cursor = (req.offset > 0).then(|| self.core.cursor(&key(req.offset))).flatten();
        if req.offset > 0 && cursor.is_none() {
            return Ok(SourceResult::default());
        }
        let ask = module::SourceRequest { params: params.clone(), cursor, limit: Some(req.limit as i64) };
        let id = kind.split_once('.').map_or(kind, |(_, id)| id);
        let a = self.rt.block_on(self.core.host.source(Some(&self.core.me), id, &ask)).map_err(said)?;
        // One that can't be read is left out, as a server leaves it out, and the rest stay.
        let items: Vec<Item> =
            a.items.into_iter().filter_map(|i| serde_json::from_value(Value::Object(i.into_iter().collect())).ok()).collect();
        if let Some(next) = a.next.clone() {
            self.core.keep_cursor(key(req.offset + items.len()), next);
        }
        Ok(SourceResult {
            more: a.next.is_some(),
            total: a.total.and_then(|t| usize::try_from(t).ok()).unwrap_or_default(),
            refresh_sec: a.refresh_sec.unwrap_or_default(),
            options: a.options.into_iter().collect(),
            items,
            ..SourceResult::default()
        })
    }

    /// The library as a page shows it.
    fn library_item(&self, l: &api::Library) -> Item {
        let n = number(&l.id);
        Item {
            id: n.to_string(),
            kind: "library".into(),
            title: l.name.clone(),
            count: l.item_count,
            icon: witty_screens::library_icon(&l.kind).into(),
            route: format!("/library/{n}"),
            ..Item::default()
        }
    }

    /// What the module's `extends.actions` offer for an item or a library.
    pub fn actions(&self, on: &str, id: &str, library_kind: &str, media_kind: &str) -> Vec<ItemAction> {
        let all = &self.core.setup.manifest.extends.actions;
        let fits = all.iter().filter(|a| a.on == on && Core::action_fits(a, library_kind, media_kind));
        fits.map(|a| ItemAction {
            id: a.id.clone(),
            label: a.label.clone(),
            action: Some(own::runs(&a.run, &a.id, on, id, &a.confirm)),
            icon: a.icon.clone(),
            ..ItemAction::default()
        })
        .collect()
    }
}

impl Resolver for Shelf<'_> {
    /// The app is the module on its own: there is no server around it to go back to.
    fn has_server(&self) -> bool {
        false
    }

    fn items(&self, req: &SourceRequest) -> Result<SourceResult, SourceError> {
        let kind = req.source.text("type");
        match module_of(kind) {
            "" => {}
            own::MODULE => {
                return self
                    .rt
                    .block_on(own::rows(self.core, kind, &req.source, self.params))
                    .map(|items| SourceResult { total: items.len(), items, ..SourceResult::default() })
                    .map_err(SourceError::Said);
            }
            _ => return self.modules(kind, req),
        }
        let desc = match req.filter.get("desc").map(String::as_str) {
            Some("1" | "true") => Some(true),
            Some("0" | "false") => Some(false),
            _ => req.source.get("desc").and_then(Value::as_bool),
        };
        let listed = |sort: &str, desc: Option<bool>| match self.asked(req) {
            Some(mut q) => {
                Self::sorted(&mut q, sort, desc);
                self.list(q, req.offset, req.limit)
            }
            None => Ok(SourceResult::default()),
        };
        match kind {
            "libraries" => {
                let of = req.source.text("kind");
                let items: Vec<Item> =
                    self.libraries.iter().filter(|l| of.is_empty() || l.kind == of).map(|l| self.library_item(l)).collect();
                Ok(SourceResult {
                    total: items.len(),
                    items: items.into_iter().skip(req.offset).take(req.limit).collect(),
                    ..SourceResult::default()
                })
            }
            "recentlyAdded" => listed("added", None),
            "recentlyReleased" => listed("year", None),
            "topRated" => listed("rating", None),
            "browse" | "genre" | "studio" | "tag" => {
                let sort = req.filter.get("sort").map_or(req.source.text_or("sort", "title"), String::as_str).to_owned();
                listed(&sort, desc)
            }
            "random" => self.mixed(req),
            "continueWatching" | "continuePlaying" => self.started(req),
            "search" => {
                let words = req.source.text("query").trim();
                match self.asked(req).filter(|_| !words.is_empty()) {
                    Some(q) => self.list(api::ListItemsParams { q: Some(words.into()), ..q }, req.offset, req.limit),
                    None => Ok(SourceResult::default()),
                }
            }
            _ => Ok(SourceResult::default()),
        }
    }

    fn each(&self, over: &str, kinds: &[String], limit: usize) -> Result<Vec<Each>, SourceError> {
        if over != "libraries" {
            return Ok(Vec::new());
        }
        let wanted = self.libraries.iter().filter(|l| kinds.is_empty() || kinds.contains(&l.kind)).take(limit);
        Ok(wanted
            .map(|l| {
                let n = number(&l.id).to_string();
                Each { key: n.clone(), label: l.name.clone(), kind: l.kind.clone(), id: n }
            })
            .collect())
    }

    fn subject(&self) -> Result<Item, SourceError> {
        let id = self.params.get("item").ok_or(SourceError::NotFound)?;
        let i = self.rt.block_on(self.core.item(id)).map_err(said)?;
        let mut shown = self.core.shown(&i);
        let kind = self.params.get("libraryKind").map_or("", String::as_str);
        shown.actions = self.actions("item", &i.id, kind, &i.kind);
        Ok(shown)
    }

    fn seasons(&self, _: &str) -> Result<Vec<Item>, SourceError> {
        // Files of a folder are items of their own: there are no seasons to put them under.
        Ok(Vec::new())
    }

    fn facets(&self, library: &str, fields: &[String]) -> Result<Vec<Facet>, SourceError> {
        let named: Vec<(&String, &'static str)> = fields.iter().filter_map(|f| Some((f, facet(f)?))).collect();
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let by: Vec<&str> = named.iter().map(|(_, n)| *n).collect();
        let q = api::ListFacetsParams { by: by.join(","), library: self.id_of(library), ..Default::default() };
        let found = self.rt.block_on(self.core.client().list_facets(&q)).map_err(said)?;
        let labels = catalogue::component("FilterBar").and_then(|c| c.prop("fields")).map_or(&[][..], |p| &p.options);
        let one = |(field, name): &(&String, &'static str)| {
            let values = &found.facets.iter().find(|f| f.name == *name)?.values;
            let options = values
                .iter()
                .take(200)
                .map(|v| EnumOption { value: v.value.clone(), label: v.value.clone(), ..EnumOption::default() })
                .collect();
            let label = labels.iter().find(|o| o.value == **field).map_or_else(|| (*field).clone(), |o| o.label.clone());
            Some(Facet { id: (*field).clone(), label, options })
        };
        Ok(named.iter().filter_map(one).collect())
    }
}
