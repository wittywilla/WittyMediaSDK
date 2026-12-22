// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is in the person's folders, as plain data: for an app that runs more than one module and shows
//! what they read together, which no page of one module can.

use crate::core::{App, Core, ME};
use jiff::Timestamp;
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf};
use witty_api::{Problem, host as api};
use witty_host::Stopped;

/// How many items are asked for at a time.
const PART: i64 = 100;

/// A file the module has an item for.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// The item, for this app only.
    pub item: String,
    /// What it is called.
    pub title: String,
    /// Who made it, when the module says.
    pub author: String,
    /// The series it is in, when the module says.
    pub series: String,
    /// Its place in the series.
    pub number: Option<f64>,
    /// When it came out.
    pub year: i64,
    /// Its first file on this computer.
    pub file: PathBuf,
    /// Its cover, for [`App::get`]. Empty: it has none.
    pub picture: String,
    /// Its place in the app, for [`App::visit`].
    pub route: String,
    /// When it was found.
    pub added: Option<Timestamp>,
    /// How far the person got, from 0 to 1.
    pub reached: f64,
    /// They finished it.
    pub done: bool,
    /// When they were last in it.
    pub opened: Option<Timestamp>,
    /// It was opened on its own, and is in none of the person's folders.
    pub alone: bool,
}

impl Core {
    fn entry(&self, i: &api::Item, alone: bool, places: &BTreeMap<String, Stopped>) -> Entry {
        let own = |k: &str| i.fields.iter().find(|(f, _)| f.rsplit('.').next() == Some(k)).map(|(_, v)| v);
        let text = |k: &str| match own(k) {
            Some(serde_json::Value::Array(l)) => l.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
            v => v.and_then(|v| v.as_str()).unwrap_or_default().to_owned(),
        };
        let number = |k: &str| own(k).and_then(|v| v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()));
        let shown = self.shown(i);
        let place = places.get(&i.id);
        let watched = i.watched.first();
        // A reader says where in the book, and a player where in time.
        let read = place.filter(|p| p.total > 0.0).map(|p| (p.position / p.total).clamp(0.0, 1.0));
        Entry {
            title: i.title.clone(),
            author: [text("author"), text("artist")].into_iter().find(|t| !t.is_empty()).unwrap_or_default(),
            series: text("series"),
            number: ["seriesIndex", "number", "issue", "volume"].into_iter().find_map(number),
            year: i.year.unwrap_or_default(),
            file: self.host.disk_files(&i.id).into_iter().next().unwrap_or_default(),
            picture: shown.images.get("poster").cloned().unwrap_or_default(),
            route: match self.opens(i) {
                Some(_) => format!("/play/{}", witty_api::rt::escape(&i.id)),
                None => format!("/item/{}", witty_api::rt::escape(&i.id)),
            },
            added: i.added.clone(),
            reached: read.unwrap_or(shown.progress),
            done: watched.is_some_and(|w| w.done),
            opened: place.and_then(|p| p.at).or_else(|| watched.and_then(|w| w.at.clone())),
            alone,
            item: i.id.clone(),
        }
    }
}

impl App {
    /// Everything the module found in the person's folders, and what was opened on its own since the app
    /// started. In no order.
    pub async fn entries(&self) -> Result<Vec<Entry>, Problem> {
        let (core, loose, places) = (&self.0, self.0.host.loose_libraries(), self.0.readers.places(ME));
        let mut q = api::ListItemsParams { limit: Some(PART), watched_by: Some(ME.into()), detail: Some(true), ..Default::default() };
        let mut out = Vec::new();
        loop {
            let page = core.client().list_items(&q).await?;
            for i in &page.items {
                out.push(core.entry(i, loose.contains(&i.library), &places));
            }
            match page.next {
                Some(next) => q.cursor = Some(next),
                None => return Ok(out),
            }
        }
    }

    /// One item, as [`entries`](Self::entries) gives it: for a file that was just opened.
    pub async fn entry(&self, item: &str) -> Result<Entry, Problem> {
        let i = self.0.item(item).await?;
        let alone = self.0.host.loose_libraries().contains(&i.library);
        Ok(self.0.entry(&i, alone, &self.0.readers.places(ME)))
    }

    /// Takes a folder away from those the module scans. Its files stay, and so does what the person did in
    /// them.
    pub fn remove_folder(&self, path: &std::path::Path) -> Result<(), String> {
        self.0.remove_folder(path)
    }

    /// The kinds of library the module scans folders for. None: it has no folders.
    pub fn kinds(&self) -> &[String] {
        self.0.kinds()
    }

    /// Looks through the folders again.
    pub fn rescan(&self) {
        self.0.rescan(None);
    }
}
