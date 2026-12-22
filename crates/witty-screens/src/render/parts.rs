// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sections of an administrator's and a module's own pages: tables, logs, progress, codes and
//! countdowns, and the keys a page gives something to do.

use super::*;
use crate::keys::{PAGE_KEYS, given};

/// The tones a row, a line or a progress may have.
const TONES: [&str; 4] = ["info", "success", "warning", "danger"];
/// The most columns of a table.
const COLUMNS: usize = 12;
/// The most characters of a code, and of a line of a log.
const CODE: usize = 4000;
const LINE: usize = 1000;
/// The most characters of a notice's text, and buttons of a progress card.
const NOTICE: usize = 400;
const CARD_BUTTONS: usize = 3;

fn tone(n: &mut Node, tone: &str) {
    if TONES.contains(&tone) {
        n.props.insert("tone".into(), tone.into());
    }
}

impl Renderer<'_> {
    /// What a section's `keys` do: each key once, and only what can be carried out.
    pub(super) fn keys(&self, p: &Props, each: Option<&Each>) -> Vec<Value> {
        let mut out: Vec<Value> = Vec::new();
        for k in p.array("keys").iter().filter_map(Value::as_object) {
            let key = k.text("key");
            if !PAGE_KEYS.contains(&key) || out.iter().any(|o| o["key"] == key) {
                continue;
            }
            let Some(a) = self.link(k).filter(sound) else { continue };
            let label = self.fill(k.text("label"), each, None);
            let mut m = json!({"key": key, "action": a});
            if !label.is_empty() {
                m["label"] = truncate(&label, 40).into();
            }
            out.push(m);
        }
        out
    }

    /// The first item of a section's source; `None` when it has none or it failed.
    fn one(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<Option<Item>, RenderError> {
        if at.sec.source_type().is_empty() {
            return Ok(None);
        }
        self.eager += 1;
        match or_missing(self.ask(&at.sec.source, at.each.as_ref(), 0, 1))? {
            Ok((res, _)) => Ok(res.items.into_iter().next()),
            Err(words) => {
                self.broke(n, at, words);
                Ok(None)
            }
        }
    }

    fn heading(&self, n: &mut Node, at: &Instance<'_>) {
        let title = self.fill(at.sec.props.text("title"), at.each.as_ref(), Some(&at.sec.source));
        if !title.is_empty() {
            n.props.insert("title".into(), truncate(&title, self.l.text_limits.title).into());
        }
    }

    /// The page's address asked for in the order of a column, with the rest it was asked for with.
    fn sorted_by(&self, key: &str, desc: bool) -> Action {
        let mut a = Action::navigate(self.address());
        let kept = self.ctx.params.iter().filter(|(k, v)| !v.is_empty() && !matches!(k.as_str(), "sort" | "desc" | "tab"));
        for (k, v) in kept {
            a = given(a, k, v.clone());
        }
        a = given(a, "sort", key);
        if desc { given(a, "desc", "1") } else { a }
    }

    /// Fills a Table: its columns, and a row for each item with its `cells` in their order.
    pub(super) fn table(&mut self, n: &mut Node, at: &Instance<'_>, offset: usize) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        self.heading(n, at);
        let columns: Vec<&Props> =
            p.array("columns").iter().filter_map(Value::as_object).filter(|c| !c.text("key").is_empty()).take(COLUMNS).collect();
        if columns.is_empty() {
            return Ok(false);
        }
        // The order asked for, when it is of a column that can be sorted by; else the table's own.
        let sortable = |key: &str| sort_value(key) && columns.iter().any(|c| c.text("key") == key && c.flag("sortable", false));
        let asked = self.ctx.param("sort");
        let (by, desc) =
            if sortable(asked) { (asked, matches!(self.ctx.param("desc"), "1" | "true")) } else { (p.text("sort"), p.flag("desc", false)) };
        let by = if sortable(by) { by.to_owned() } else { String::new() };
        let heads: Vec<Value> = columns
            .iter()
            .map(|c| {
                let key = c.text("key");
                let mut m = json!({"key": key, "label": self.fill(c.text("label"), at.each.as_ref(), None)});
                if matches!(c.text("align"), "end" | "center") {
                    m["align"] = c.text("align").into();
                }
                if sortable(key) {
                    let now = by == key;
                    if now {
                        m["sorted"] = if desc { "desc" } else { "asc" }.into();
                    }
                    m["action"] = json!(self.sorted_by(key, if now { !desc } else { c.flag("descFirst", false) }));
                }
                m
            })
            .collect();
        n.props.insert("columns".into(), heads.into());
        if p.text("look") == "facts" {
            n.props.insert("look".into(), "facts".into());
        }
        let limit = if offset == 0 { self.first_page(s) } else { self.l.budget.page_size };
        self.eager += 1;
        self.sort = (!by.is_empty()).then_some((by, desc));
        let answer = self.ask(&s.source, at.each.as_ref(), offset, limit);
        self.sort = None;
        let res = match or_missing(answer)? {
            Ok((res, _)) => res,
            Err(words) => {
                self.failed(n, offset, words);
                return Ok(true);
            }
        };
        if res.items.is_empty() && offset == 0 {
            if p.text("empty") != "message" {
                return Ok(false);
            }
            n.state = "empty".into();
            let text = self.fill(p.text_or("emptyText", self.word("nothingHere")), at.each.as_ref(), Some(&s.source));
            n.props.insert("emptyText".into(), text.into());
            return Ok(true);
        }
        for it in &res.items {
            let id = self.unique_id(&format!("{}:{}", n.id, safe_id(&it.id)));
            let mut row = Node { component: "TableRow".into(), id, ..Node::default() };
            let cell = |c: &&Props| {
                let own = it.cells.get(c.text("key")).map_or("", String::as_str);
                truncate(own, self.l.text_limits.title)
            };
            let cells: Vec<String> = columns.iter().map(cell).collect();
            let title = if it.title.is_empty() { cells.first().cloned().unwrap_or_default() } else { it.title.clone() };
            row.props = object(json!({"title": truncate(&title, self.l.text_limits.title), "itemId": it.id, "cells": cells}));
            tone(&mut row, &it.tone);
            let actions = clean_actions(&it.actions);
            if !actions.is_empty() {
                row.props.insert("actions".into(), json!(actions));
            }
            row.action = match it {
                Item { action: Some(a), .. } => Some(a.clone()).filter(sound),
                Item { route, .. } if !route.is_empty() => Some(Action::navigate(route)),
                _ => None,
            }
            .map(Box::new);
            n.children.push(row);
        }
        if res.total > 0 {
            n.props.insert("total".into(), res.total.into());
            self.totals.insert(at.id.clone(), res.total);
        }
        if res.more && self.source_spec(s.source_type()).is_some_and(|s| s.paged) {
            n.props.insert("more".into(), json!({"url": self.more_url(&n.id, offset + res.items.len(), &[])}));
        }
        Ok(true)
    }

    /// Fills a LogView: a line for each item, the oldest first.
    pub(super) fn log(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let (s, p) = (at.sec, &at.sec.props);
        self.heading(n, at);
        copy(&mut n.props, p, &["follow", "rows"]);
        let keep = p.int("keep", 500).clamp(10, 2000) as usize;
        self.eager += 1;
        let res = match or_missing(self.ask(&s.source, at.each.as_ref(), 0, keep))? {
            Ok((res, _)) => res,
            Err(words) => {
                self.failed(n, 0, words);
                return Ok(true);
            }
        };
        if res.items.is_empty() {
            n.state = "empty".into();
            let text = self.fill(p.text_or("emptyText", self.word("nothingHere")), at.each.as_ref(), Some(&s.source));
            n.props.insert("emptyText".into(), text.into());
            return Ok(true);
        }
        for it in &res.items {
            let id = self.unique_id(&format!("{}:{}", n.id, safe_id(&it.id)));
            let mut line = Node { component: "LogLine".into(), id, ..Node::default() };
            line.props = object(json!({"text": truncate(&it.title, LINE)}));
            if it.at > 0 {
                line.props.insert("at".into(), it.at.into());
                line.props.insert("time".into(), self.clock_time(it.at).into());
            }
            if !it.subtitle.is_empty() {
                line.props.insert("from".into(), truncate(&it.subtitle, 40).into());
            }
            tone(&mut line, &it.tone);
            n.children.push(line);
        }
        Ok(true)
    }

    /// A moment to the second, as a log says it: always 24 hours, so that lines stand in columns.
    fn clock_time(&self, at: i64) -> String {
        let Ok(t) = jiff::Timestamp::from_second(at) else { return String::new() };
        let z = t.to_zoned_datetime(self.ctx.now.time_zone().clone());
        format!("{:02}:{:02}:{:02}", z.hour(), z.minute(), z.second())
    }

    /// Fills a Progress from its own properties, or from its source's first item: its title,
    /// subtitle (the step it is at), progress and tone.
    pub(super) fn progress(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        let each = at.each.as_ref();
        let (mut label, mut phase) = (self.fill(p.text("label"), each, None), self.fill(p.text("phase"), each, None));
        let mut kind = p.text("tone").to_owned();
        let max = p.num("max").filter(|m| *m > 0.0).unwrap_or(100.0);
        let mut value = p.num("value").map(|v| v / max);
        if !at.sec.source_type().is_empty() {
            // Nothing is in progress: there is nothing to show.
            let Some(it) = self.one(n, at)? else { return Ok(n.state == "error") };
            if label.is_empty() {
                label = it.title;
            }
            phase = if it.subtitle.is_empty() { phase } else { it.subtitle };
            kind = if it.tone.is_empty() { kind } else { it.tone };
            value = (it.progress > 0.0).then_some(it.progress);
            let buttons = sound_actions(&it.actions, CARD_BUTTONS);
            if p.flag("card", false) && !buttons.is_empty() {
                n.props.insert("actions".into(), json!(buttons));
            }
        }
        if label.is_empty() {
            return Ok(false);
        }
        copy(&mut n.props, p, &["card"]);
        n.props.insert("label".into(), truncate(&label, self.l.text_limits.title).into());
        if !phase.is_empty() {
            n.props.insert("phase".into(), truncate(&phase, self.l.text_limits.subtitle).into());
        }
        // Without a value nobody knows how far it is, and the bar says only that it goes on.
        if let Some(v) = value.filter(|v| v.is_finite()) {
            let v = v.clamp(0.0, 1.0);
            n.props.insert("value".into(), round3(v));
            n.props.insert("text".into(), format!("{}%", (v * 100.0).floor()).into());
        }
        tone(n, &kind);
        Ok(true)
    }

    /// Fills a Notice from its own properties, or from its source's first item: its title, overview
    /// and tone, and its action with `trailing` for the button's words.
    pub(super) fn notice(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        let each = at.each.as_ref();
        copy(&mut n.props, p, &["tone", "icon"]);
        let (mut title, mut text) = (self.fill(p.text("title"), each, None), self.fill(p.text("text"), each, None));
        let mut button = self.link(p).map(|a| (p.text("buttonLabel").to_owned(), a));
        if !at.sec.source_type().is_empty() {
            // Nothing to know: there is nothing to show.
            let Some(it) = self.one(n, at)? else { return Ok(n.state == "error") };
            title = if title.is_empty() { it.title } else { title };
            text = if text.is_empty() { it.overview } else { text };
            tone(n, &it.tone);
            if catalogue::icon(&it.icon).is_some() {
                n.props.insert("icon".into(), it.icon.into());
            }
            button = button.or_else(|| it.action.filter(sound).map(|a| (it.trailing, a)));
        }
        if text.is_empty() {
            text = std::mem::take(&mut title);
        }
        if text.is_empty() {
            return Ok(false);
        }
        n.props.insert("text".into(), truncate(&text, NOTICE).into());
        if !title.is_empty() {
            n.props.insert("title".into(), truncate(&title, self.l.text_limits.title).into());
        }
        if let Some((label, a)) = button.filter(|(label, _)| !label.is_empty()) {
            n.props.insert("buttonLabel".into(), truncate(&label, 40).into());
            n.action = Some(Box::new(a));
        }
        Ok(true)
    }

    /// Fills a Code from its own properties, or from its source's first item: its title is the
    /// code, its subtitle what it is for and its link what the QR code holds.
    pub(super) fn code(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        let each = at.each.as_ref();
        let (mut text, mut label) = (self.fill(p.text("text"), each, None), self.fill(p.text("label"), each, None));
        let mut link = self.fill(p.text("link"), each, None);
        if !at.sec.source_type().is_empty() {
            let Some(it) = self.one(n, at)? else { return Ok(n.state == "error") };
            text = it.title;
            label = if label.is_empty() { it.subtitle } else { label };
            link = if it.link.is_empty() { link } else { it.link };
        }
        if text.trim().is_empty() {
            return Ok(false);
        }
        n.props.insert("text".into(), text.chars().take(CODE).collect::<String>().into());
        if !label.is_empty() {
            n.props.insert("label".into(), truncate(&label, self.l.text_limits.title).into());
        }
        if valid_route(&link) || valid_url(&link) {
            n.props.insert("isRoute".into(), link.starts_with('/').into());
            n.props.insert("link".into(), link.into());
        }
        for k in ["copyable", "covered"] {
            if p.flag(k, false) {
                n.props.insert(k.into(), true.into());
            }
        }
        Ok(true)
    }

    /// Fills a Countdown: to a moment, or for so many seconds from when the page came.
    pub(super) fn countdown(&mut self, n: &mut Node, at: &Instance<'_>) -> Result<bool, RenderError> {
        let p = &at.sec.props;
        let each = at.each.as_ref();
        let now = self.ctx.now.timestamp().as_second();
        let mut label = self.fill(p.text("label"), each, None);
        let mut until = self.fill(p.text("until"), each, None).trim().parse::<i64>().unwrap_or(0);
        if !at.sec.source_type().is_empty() {
            let Some(it) = self.one(n, at)? else { return Ok(n.state == "error") };
            until = it.at;
            label = if label.is_empty() { it.title } else { label };
        }
        let seconds = if until > 0 { until - now } else { p.int("seconds", 0) }.clamp(0, 99 * 3600);
        if until <= 0 && seconds == 0 {
            return Ok(false);
        }
        n.props.insert("seconds".into(), seconds.into());
        if !label.is_empty() {
            n.props.insert("label".into(), truncate(&label, self.l.text_limits.title).into());
        }
        // One that has run out already does nothing more, or a page that opens itself again then
        // would never stop.
        if let Some(a) = p.object("expired").filter(|_| seconds > 0).and_then(|a| self.link(a)).filter(sound) {
            n.props.insert("expired".into(), json!(a));
        }
        Ok(true)
    }
}

/// Adds the labelled keys of a page's guides, and of the legend itself, to its key legend. One that
/// isn't about the highlighted slot can be pressed there too.
pub(super) fn legend_keys(root: &mut Node) {
    fn gather(n: &Node, out: &mut Vec<Value>) {
        for k in n.props.array("keys").iter().filter_map(Value::as_object).filter(|k| !k.text("label").is_empty()) {
            let key = k.text("key");
            if out.iter().any(|o| o["action"] == key) {
                continue;
            }
            let mut m = json!({"action": key, "label": k.text("label")});
            if let Some(a) = k.get("action") {
                let about = match a["kind"].as_str() {
                    Some("navigate") => a["to"].as_str().is_some_and(|to| to.contains("{item}") || to.contains("{row}")),
                    Some("command" | "upload" | "play") => a["item"].as_str().unwrap_or("").is_empty(),
                    _ => false,
                };
                if !about || n.component == "KeyLegend" {
                    m["run"] = a.clone();
                }
            }
            out.push(m);
        }
        n.children.iter().for_each(|c| gather(c, out));
    }
    fn put(n: &mut Node, keys: &[Value]) -> bool {
        if n.component != "KeyLegend" {
            return n.children.iter_mut().any(|c| put(c, keys));
        }
        if let Some(Value::Array(entries)) = n.props.get_mut("entries") {
            // A key the page has a use for says that, not what it usually does.
            entries.retain(|e| !keys.iter().any(|k| k["action"] == e["action"]));
            entries.extend(keys.iter().cloned());
        }
        true
    }
    let mut keys = Vec::new();
    gather(root, &mut keys);
    if !keys.is_empty() {
        put(root, &keys);
    }
}
