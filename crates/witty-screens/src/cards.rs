// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Cards: what each style shows of an item. The rules are in one place, so every app shows the
//! same words.

use crate::catalogue::{card_style, icon};
use crate::render::{Renderer, numbered, safe_id};
use crate::rules::limits;
use crate::wire::number;
use crate::{Action, Control, Item, ItemAction, Node, Programme, Props, PropsExt, aspect_height, truncate};
use serde_json::{Value, json};

/// A length as cards and facts show it: "45 sec", "42 min", "2 hr", "1 hr 58 min"; "" for none.
pub fn format_runtime(sec: f64) -> String {
    if sec <= 0.0 {
        return String::new();
    }
    if sec < 59.5 {
        return format!("{} sec", ((sec + 0.5) as i64).max(1));
    }
    let m = (sec / 60.0 + 0.5) as i64;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} hr"),
        (h, m) => format!("{h} hr {m} min"),
    }
}

/// How much is left of an item someone is part-way through: "42 min left"; "" when it isn't known.
pub fn remaining(it: &Item) -> String {
    if !in_progress(it.progress) {
        return String::new();
    }
    let left = format_runtime(it.runtime_sec * (1.0 - it.progress));
    if left.is_empty() { left } else { left + " left" }
}

pub(crate) fn in_progress(p: f64) -> bool {
    p > 0.0 && p < 1.0
}

pub(crate) fn round3(f: f64) -> Value {
    number((f * 1000.0 + 0.5).floor() / 1000.0)
}

pub(crate) fn first_image<'a>(it: &'a Item, kinds: &[&'a str]) -> Option<(&'a str, &'a str)> {
    kinds.iter().find_map(|k| it.images.get(*k).filter(|u| !u.is_empty()).map(|u| (*k, u.as_str())))
}

/// The forms a game's cover can be drawn in ([`Item::form`]).
pub(crate) const FORMS: [&str; 9] =
    ["cartridge", "cartridge-wide", "cartridge-notched", "card", "disc", "box", "tape", "marquee", "floppy"];

fn plural(n: i64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

pub(crate) fn count_text(it: &Item) -> String {
    if it.count <= 0 {
        return String::new();
    }
    let one = match it.kind.as_str() {
        "show" | "season" | "podcast" => "episode",
        "album" | "audiobook" => "track",
        "artist" => "album",
        _ => "title",
    };
    plural(it.count, one)
}

pub(crate) fn titles_text(n: usize) -> String {
    plural(n as i64, "title")
}

pub(crate) fn top_genres(it: &Item) -> String {
    it.genres.iter().take(3).map(String::as_str).collect::<Vec<_>>().join(", ")
}

/// One of the catalogue's mapFields, read from an item.
fn field(it: &Item, name: &str) -> String {
    match name {
        "title" => it.title.clone(),
        "subtitle" => it.subtitle.clone(),
        "overview" => it.overview.clone(),
        "tagline" => it.tagline.clone(),
        "year" if it.year > 0 => it.year.to_string(),
        "studio" => it.studio.clone(),
        "contentRating" => it.content_rating.clone(),
        "artist" => it.artist.clone(),
        "showTitle" => it.show_title.clone(),
        "count" => count_text(it),
        "number" => it.number.clone(),
        "runtime" => format_runtime(it.runtime_sec),
        "genres" => top_genres(it),
        _ => String::new(),
    }
}

/// The title and subtitle of a card before its source's "map": an episode is "3. Title" with its
/// length; one in progress is its show with "S1 E3 · Title"; the rest say their own.
fn words(loc: &str, style: &str, it: &Item) -> (String, String) {
    match style {
        "episode" if it.episode > 0 => (format!("{}. {}", it.episode, it.title), format_runtime(it.runtime_sec)),
        "episode" => (it.title.clone(), format_runtime(it.runtime_sec)),
        "progress" if it.kind == "episode" && !it.show_title.is_empty() && it.season <= 0 && it.episode <= 0 => {
            (it.show_title.clone(), it.title.clone())
        }
        "progress" if it.kind == "episode" && !it.show_title.is_empty() => {
            (it.show_title.clone(), format!("{} · {}", numbered(loc, it), it.title))
        }
        "circle" | "chip" | "photo" | "tile" => (it.title.clone(), String::new()),
        _ => (it.title.clone(), it.subtitle.clone()),
    }
}

fn programme(p: &Programme, limit: usize) -> Value {
    let mut m = json!({"title": truncate(&p.title, limit)});
    if p.start > 0 {
        m["start"] = p.start.into();
    }
    if p.end > 0 {
        m["end"] = p.end.into();
    }
    m
}

/// An item's buttons as a node carries them: at most four, each with a label and an action.
pub(crate) fn clean_actions(list: &[ItemAction]) -> Vec<ItemAction> {
    sound_actions(list, 4)
}

/// The first `most` of an item's buttons that say something and can be carried out.
pub(crate) fn sound_actions(list: &[ItemAction], most: usize) -> Vec<ItemAction> {
    let mut out: Vec<ItemAction> =
        list.iter().filter(|a| a.action.as_ref().is_some_and(sound) && !a.label.is_empty()).take(most).cloned().collect();
    for a in &mut out {
        if icon(&a.icon).is_none() {
            a.icon.clear();
        }
        if !matches!(a.glyph.as_str(), "a" | "b" | "x" | "y") {
            a.glyph.clear();
        }
        a.kinds.clear(); // it is among these for this title already
    }
    out
}

/// Whether an app can carry an action out: a download is of a path on the same server, never a
/// full address (that is what `external` is for), and an upload has the name the server knows
/// its limit by.
pub(crate) fn sound(a: &Action) -> bool {
    match a.kind.as_str() {
        "download" => a.url.starts_with('/') && !a.url.starts_with("//"),
        "play" => crate::play::sound(a),
        "launch" => crate::launch::opens(a).is_some(),
        "upload" => !a.params.text("name").is_empty() && !a.op.is_empty() && a.params.get("accept").is_none_or(accepts),
        "copy" => !a.params.text("text").is_empty(),
        _ => true,
    }
}

/// Whether a stream to play is a path of this server's: under /api/v2/, with nothing that
/// leaves it.
pub(crate) fn stream_path(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    url.starts_with("/api/v2/")
        && url.len() <= 2048
        && !url.contains('\\')
        && !url.to_ascii_lowercase().contains("%2e")
        && !url.to_ascii_lowercase().contains("%2f")
        && !url.to_ascii_lowercase().contains("%5c")
        && path.split('/').all(|seg| !matches!(seg, "." | ".."))
        && url.chars().all(|c| c.is_ascii_graphic())
}

/// Whether an upload's accept is a list of file types (video/*, image/png) or endings (.zip).
pub(crate) fn accepts(v: &serde_json::Value) -> bool {
    let kind = |s: &str| {
        let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-');
        match s.split_once('/') {
            Some((a, b)) => !a.is_empty() && a.chars().all(ok) && (b == "*" || (!b.is_empty() && b.chars().all(ok))),
            None => s.len() > 1 && s.starts_with('.') && s[1..].chars().all(|c| c.is_ascii_alphanumeric()),
        }
    };
    v.as_array().is_some_and(|l| !l.is_empty() && l.len() <= 20 && l.iter().all(|x| x.as_str().is_some_and(|s| s.len() <= 100 && kind(s))))
}

/// Whether a field's pattern reads alike in Rust and in JavaScript: no lookaround and no
/// backreferences, and it compiles. It is always matched against the whole text.
pub(crate) fn portable(pattern: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    let b = pattern.as_bytes();
    let backreference = b.windows(2).any(|w| w[0] == b'\\' && ((w[1].is_ascii_digit() && w[1] != b'0') || w[1] == b'k'));
    let lookaround = ["(?=", "(?!", "(?<=", "(?<!"].iter().any(|l| pattern.contains(l));
    !backreference && !lookaround && regex::Regex::new(&format!("^(?:{pattern})$")).is_ok()
}

/// A control as an app is sent it, or none when it can't be drawn. A secret's value never leaves
/// the server: it says only that one is stored.
pub(crate) fn clean_control(c: Option<&Control>) -> Option<Control> {
    let kinds = ["switch", "select", "field", "secret", "slider", "check", "radio", "path", "colour"];
    let mut c = c.filter(|c| kinds.contains(&c.kind.as_str()))?.clone();
    // A password or a pin is a secret, never a field: an app would draw a field's text plainly.
    if c.kind == "field" && matches!(c.input.as_str(), "password" | "pin") {
        return None;
    }
    // A check or a radio stands for a value, and is one of a named choice.
    if matches!(c.kind.as_str(), "check" | "radio") && (c.option.is_empty() || c.name.is_empty()) {
        return None;
    }
    if !portable(&c.pattern) {
        c.pattern.clear();
    }
    c.save = c.save.filter(sound);
    // Only a field of more than one line holds a long text.
    if c.kind == "field" {
        let most = if c.multiline { limits::LONG_TEXT } else { limits::TEXT } as i64;
        c.max_length = c.max_length.clamp(0, most);
    } else {
        c.multiline = false;
    }
    match c.kind.as_str() {
        "switch" | "check" | "radio" if !c.value.as_ref().is_some_and(Value::is_boolean) => c.value = Some(false.into()),
        "colour" if !c.value.as_ref().and_then(Value::as_str).is_some_and(is_colour) => {
            c.value = c.allow_empty.then(|| "".into());
        }
        _ => {}
    }
    if c.kind == "secret" {
        // A secret's value never leaves the server: only whether one is stored.
        let stored = c.value.take().is_some_and(|v| v.as_str().is_none_or(|s| !s.is_empty()));
        c.has_value |= stored;
        if c.input != "pin" {
            c.input = "password".into();
        }
    } else {
        c.reveal = false;
    }
    if !c.kind.eq("path") {
        (c.browse, c.pick, c.root, c.multiple) = (None, String::new(), String::new(), false);
    }
    Some(c)
}

/// `#rrggbb`.
fn is_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// The form an item's cover is drawn in when there is such a form, and its colour: a cover drawn for want of a picture
/// has it too.
pub(crate) fn form(it: &Item, mut set: impl FnMut(&str, Value)) {
    if FORMS.contains(&it.form.as_str()) {
        set("form", it.form.clone().into());
    }
    if is_colour(&it.form_colour) {
        set("formColour", it.form_colour.clone().into());
    }
}

impl Renderer<'_> {
    /// The card of one item in one style.
    pub(crate) fn card(&mut self, parent: &str, style: &str, size: &str, it: &Item, source: &Props) -> Node {
        let spec = card_style(style).or_else(|| card_style("poster")).expect("the catalogue has posters");
        let lim = self.l.text_limits.clone();
        let shows = |f: &str| spec.shows.iter().any(|s| s == f);
        let (mut title, mut subtitle) = words(&self.ctx.locale, &spec.style, it);
        let mut synopsis = if shows("synopsis") { it.overview.clone() } else { String::new() };
        let map = source.object("map");
        for (prop, name) in map.into_iter().flatten() {
            let value = field(it, name.as_str().unwrap_or(""));
            match prop.as_str() {
                "title" if !value.is_empty() => title = value,
                "subtitle" => subtitle = value,
                "synopsis" => synopsis = value,
                _ => {}
            }
        }
        let mut n = Node { component: "Card".into(), id: self.unique_id(&format!("{parent}:{}", safe_id(&it.id))), ..Node::default() };
        let p = &mut n.props;
        let mut set = |k: &str, v: Value| {
            p.insert(k.into(), v);
        };
        set("style", spec.style.clone().into());
        set("shape", spec.shape.clone().into());
        set("title", truncate(&title, lim.title).into());
        set("itemId", it.id.clone().into());
        set("kind", it.kind.clone().into());
        if !subtitle.is_empty() && (spec.subtitle_lines > 0 || map.is_some()) {
            set("subtitle", truncate(&subtitle, lim.subtitle).into());
        }
        if !synopsis.is_empty() {
            set("synopsis", truncate(&synopsis, lim.synopsis).into());
        }
        if shows("progress") && in_progress(it.progress) && it.now.is_none() {
            set("progress", round3(it.progress));
        }
        let left = remaining(it);
        if shows("remaining") && !left.is_empty() {
            set("remaining", left.into());
        }
        if shows("watched") && it.watched {
            set("watched", true.into());
        }
        if shows("unwatched") && it.unwatched > 0 {
            set("unwatched", it.unwatched.into());
        }
        if shows("badges") && !it.badges.is_empty() {
            set("badges", json!(&it.badges[..it.badges.len().min(3)]));
        }
        if shows("count") && it.count > 0 {
            set("count", it.count.into());
        }
        // An episode's numbers on their own, so no app reads them back out of the title.
        if spec.style == "episode" && it.episode > 0 {
            set("season", it.season.into());
            set("episode", it.episode.into());
            if it.episode_end > it.episode {
                set("episodeEnd", it.episode_end.into());
            }
        }
        if shows("number") && !it.number.is_empty() {
            set("number", it.number.clone().into());
        }
        if let Some(now) = it.now.as_ref().filter(|_| shows("now")) {
            set("now", programme(now, lim.title));
            if now.end > now.start {
                let f = (self.ctx.now.timestamp().as_second() - now.start) as f64 / (now.end - now.start) as f64;
                if in_progress(f) {
                    set("progress", round3(f));
                }
            }
        }
        if let Some(next) = it.next.as_ref().filter(|_| shows("next")) {
            set("next", programme(next, lim.title));
        }
        // A style that shows facts has the line a hero slide has; one that shows a logo has the
        // title's own art, when the item has any.
        if shows("facts") {
            let line = crate::render::facts(&self.ctx.locale, it, &["year", "runtime", "contentRating", "genres"]);
            if !line.is_empty() {
                set("facts", line.into());
            }
        }
        if let Some((_, src)) = first_image(it, &["logo"]).filter(|_| shows("logo")) {
            set("logo", self.picture(src, self.l.hero.width / 3, "", "logo"));
        }
        let kinds: Vec<&str> = spec.image.iter().map(String::as_str).collect();
        match first_image(it, &kinds) {
            Some((kind, src)) if !spec.aspect.is_empty() => {
                let width = self.l.cards.get(&spec.style).and_then(|m| m.width.get(size)).copied().unwrap_or(0);
                set("image", self.picture(src, width, &spec.aspect, kind));
                if it.poster_titled && kind == "poster" && title == it.title {
                    set("titled", true.into());
                }
            }
            _ if !it.icon.is_empty() => set("icon", it.icon.clone().into()),
            _ => {}
        }
        if !it.console.is_empty() {
            set("console", it.console.clone().into());
        }
        if matches!(spec.style.as_str(), "case" | "game") {
            form(it, &mut set);
            // On the label of a form there is a place for how far it has got.
            if FORMS.contains(&it.form.as_str()) && in_progress(it.progress) {
                set("progress", round3(it.progress));
            }
        }
        if let Some(t) = it.titles.as_ref().filter(|t| it.kind == "game" && !(t.native.is_empty() && t.english.is_empty())) {
            let names = [("native", &t.native), ("english", &t.english), ("romanized", &t.romanized)];
            let known = names.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| ((*k).to_owned(), truncate(v, lim.title).into()));
            set("titles", Value::Object(known.collect()));
        }
        let actions = clean_actions(&it.actions);
        if !actions.is_empty() {
            set("actions", json!(actions));
        }
        if let Some(c) = clean_control(it.control.as_ref()) {
            set("control", json!(c));
        }
        if !it.play_id.is_empty() && it.can.iter().any(|c| c == "play") {
            set("playId", it.play_id.clone().into());
        }
        n.action = it.action.clone().filter(sound).or_else(|| (!it.route.is_empty()).then(|| Action::navigate(&it.route))).map(Box::new);
        self.scope(&mut n, &it.scope);
        n
    }

    /// A picture sized for the device: its address with the width to ask for, and its size.
    pub(crate) fn picture(&self, src: &str, points: i64, aspect: &str, kind: &str) -> Value {
        picture_at(src, self.l.image_width(points), aspect, kind)
    }

    /// A 16/9 picture behind text, as wide as a window.
    pub(crate) fn backdrop(&self, src: &str, points: i64) -> Value {
        picture_at(src, self.l.backdrop_width(points), "16/9", "backdrop")
    }
}

fn picture_at(src: &str, w: i64, aspect: &str, kind: &str) -> Value {
    let url = if src.starts_with("/api/") { format!("{src}{}w={w}", if src.contains('?') { '&' } else { '?' }) } else { src.into() };
    json!({"url": url, "width": w, "height": aspect_height(w, aspect), "aspect": aspect, "kind": kind})
}
