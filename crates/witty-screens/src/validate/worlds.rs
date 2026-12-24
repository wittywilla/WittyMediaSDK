// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is wrong with a module's worlds, in plain words.

use super::{Validator, or};
use crate::rules::suggest;
use crate::themes;
use crate::{
    ModuleUi, Page, WORLD_BACKGROUNDS, WORLD_DEVICES, WORLD_FONTS, WORLD_NAVS, WORLD_WIDTH, World, WorldTheme, limits, valid_id,
    valid_route,
};
use regex_lite::Regex;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// The page of the module's a route opens.
fn page_at<'u>(ui: &'u ModuleUi, route: &str) -> Option<&'u Page> {
    let path = route.split('?').next().unwrap_or_default();
    let id = match path.strip_prefix("/page/") {
        Some(id) => id.to_owned(),
        None => crate::route::find(ui.routes.iter(), route)?.page,
    };
    ui.pages.iter().find(|p| p.id == id)
}

impl Validator<'_> {
    pub(super) fn module_worlds(&mut self, ui: &ModuleUi) {
        let names: Vec<String> = ui.worlds.iter().map(|w| w.id.clone()).collect();
        for (i, p) in ui.pages.iter().enumerate().filter(|(_, p)| !p.world.is_empty() && !names.contains(&p.world)) {
            let fix =
                if names.is_empty() { "Describe the world under worlds.".to_owned() } else { format!("Use one of {}.", names.join(", ")) };
            self.err(format!("/pages/{i}/world"), or(suggest(&p.world, &names), fix), format!("the module has no world {:?}", p.world));
        }
        for (i, w) in ui.worlds.iter().enumerate() {
            let p = format!("/worlds/{i}");
            if !valid_id(&w.id) {
                self.err(format!("{p}/id"), "Use lower-case letters, digits, - and _.", format!("{:?} can't name a world", w.id));
            } else if names[..i].contains(&w.id) {
                self.err(format!("{p}/id"), "Give each world its own ID.", format!("there are two worlds {:?}", w.id));
            }
            if w.title.trim().is_empty() {
                self.err(format!("{p}/title"), "Say what it is called.", "the world has no title");
            }
            self.at_most(format!("{p}/title"), "a title", &w.title, 40);
            if w.icon.is_empty() {
                self.err(format!("{p}/icon"), "Name one of the built-in icons.", "the world has no icon");
            }
            self.icon(format!("{p}/icon"), &w.icon);
            self.world_menu(ui, w, &p);
            for (device, nav) in &w.nav {
                let at = format!("{p}/nav/{device}");
                self.choice(&at, "a device", device, &WORLD_DEVICES.map(str::to_owned));
                self.choice(&at, "how a world's menu is drawn", nav, &WORLD_NAVS.map(str::to_owned));
            }
            let [least, most, _] = WORLD_WIDTH;
            if w.width != 0 && !(least..=most).contains(&w.width) {
                self.err(
                    format!("{p}/width"),
                    format!("Use {least} to {most}, or leave it out."),
                    format!("a world's content is {least} to {most} points wide"),
                );
            }
            self.world_settings(ui, w, &p);
            self.world_themes(w, &p);
        }
    }

    fn world_menu(&mut self, ui: &ModuleUi, w: &World, p: &str) {
        let inside = |route: &str| page_at(ui, route).map(|page| page.world == w.id);
        // A place the world goes to: one of its own pages.
        let place = |v: &mut Self, at: String, route: &str, what: &str| {
            if !valid_route(route) {
                v.err(
                    at,
                    "Give the route of one of the world's pages, such as /page/<id>.",
                    format!("{what} opens {route:?}, which is not a place"),
                );
                return false;
            }
            match inside(route) {
                Some(true) => return true,
                Some(false) => v.err(
                    at,
                    format!("Put \"world\": \"{}\" on that page, or open one that has it.", w.id),
                    format!("{what} leads out of the world: the page at {route} isn't in {:?}", w.id),
                ),
                None => v.err(at, "Open one of the module's own pages.", format!("{what} opens {route}, and the module has no such page")),
            }
            false
        };
        let home = place(self, format!("{p}/home"), &w.home, "the world's home");
        if w.menu.len() > limits::WORLD_MENU {
            let message = format!("a world's menu has at most {} entries, not {}", limits::WORLD_MENU, w.menu.len());
            self.err(format!("{p}/menu"), "Leave some out, or put them on a page.", message);
        }
        for (j, e) in w.menu.iter().enumerate() {
            let at = format!("{p}/menu/{j}");
            if !valid_id(&e.id) || w.menu[..j].iter().any(|o| o.id == e.id) {
                self.err(
                    format!("{at}/id"),
                    "Give each entry its own ID, in lower-case letters, digits, - and _.",
                    format!("{:?} can't name this entry", e.id),
                );
            }
            if e.label.trim().is_empty() {
                self.err(format!("{at}/label"), "Say what it opens in a word or two.", "the entry has no label");
            }
            self.at_most(format!("{at}/label"), "an entry's label", &e.label, 24);
            if e.icon.is_empty() {
                self.err(
                    format!("{at}/icon"),
                    "Name one of the built-in icons.",
                    "the entry has no icon: a dock and a phone's tabs are drawn with them",
                );
            }
            self.icon(format!("{at}/icon"), &e.icon);
            if let Some(c) = &e.when {
                self.condition(c, &format!("{at}/when"), 0);
            }
            place(self, format!("{at}/route"), &e.route, &format!("the entry {:?}", e.label));
        }
        // Someone with a remote has to come somewhere.
        let first = page_at(ui, &w.home).filter(|_| home);
        if first.is_some_and(|page| page.tv == "desktopOnly") {
            self.err(
                format!("{p}/home"),
                "Give its first page \"tv\": \"full\" or \"view\", or open another.",
                "there is no way to use this world on a television: its first page is only for a desktop",
            );
        }
        if w.menu.len() > 1 && w.menu.iter().filter_map(|e| page_at(ui, &e.route)).all(|page| page.tv == "desktopOnly") {
            self.err(
                format!("{p}/menu"),
                "Give a page of it \"tv\": \"full\" or \"view\".",
                "a television has nothing in this world's menu to open",
            );
        }
    }

    /// The settings that hold a person's choice are ones each person sets.
    fn world_settings(&mut self, ui: &ModuleUi, w: &World, p: &str) {
        let rows: Vec<_> = ui.settings.iter().flat_map(|s| &s.groups).flat_map(|g| &g.rows).filter(|r| !r.key.is_empty()).collect();
        for (field, key) in
            [("themeSetting", &w.theme_setting), ("accentSetting", &w.accent_setting), ("backgroundSetting", &w.background_setting)]
        {
            if key.is_empty() {
                continue;
            }
            let at = format!("{p}/{field}");
            // A setting of settings.json alone has no row here: the check that reads that file too knows it.
            let Some(row) = rows.iter().find(|r| r.key == *key) else { continue };
            if row.scope != "profile" {
                self.err(
                    at,
                    "Use a setting with \"scope\": \"profile\".",
                    format!("{key:?} isn't a setting each person sets, so nobody could choose for themselves"),
                );
                continue;
            }
            if field == "themeSetting" {
                for o in row.options.iter().filter(|o| !w.themes.iter().any(|t| t.id == o.value)) {
                    self.err(
                        &at,
                        "Offer the IDs of the world's themes.",
                        format!("{key:?} offers {:?}, which is not a theme of this world", o.value),
                    );
                }
            }
        }
    }

    fn world_themes(&mut self, w: &World, p: &str) {
        if w.themes.is_empty() {
            self.err(format!("{p}/themes"), "Add a theme: its ID, label and seeds.", "the world has no look of its own");
        }
        if w.themes.len() > limits::WORLD_THEMES {
            self.err(
                format!("{p}/themes"),
                "Leave some out.",
                format!("a world has at most {} themes, not {}", limits::WORLD_THEMES, w.themes.len()),
            );
        }
        for (i, t) in w.themes.iter().enumerate() {
            let at = format!("{p}/themes/{i}");
            if w.themes[..i].iter().any(|o| o.id == t.id) || matches!(t.id.as_str(), "" | "still" | "moving" | "plain") {
                self.err(
                    format!("{at}/id"),
                    "Give each theme its own ID; still, moving and plain say how a background is.",
                    format!("{:?} can't name this theme", t.id),
                );
            }
            self.world_theme(t, &at);
        }
    }

    fn world_theme(&mut self, t: &WorldTheme, at: &str) {
        static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z][A-Za-z0-9_-]{0,39}$").expect("it is a pattern"));
        static WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^[^\x00-\x1f<>&;:{}()\[\]'`!*/\\@$^=|~?\x22]{0,80}$").expect("it is a pattern"));
        let fonts = WORLD_FONTS.map(|(n, _)| n.to_owned());
        self.choice(format!("{at}/body"), "a typeface", &t.body, &fonts);
        self.choice(format!("{at}/heading"), "a typeface", &t.heading, &fonts);
        for (field, v, most) in [("radius", t.radius, 48.0), ("controlRadius", t.control_radius, 999.0), ("focusWidth", t.focus_width, 8.0)]
        {
            let least = if field == "focusWidth" { 2.0 } else { 0.0 };
            if v.is_some_and(|v| !(least..=most).contains(&v)) {
                self.err(format!("{at}/{field}"), format!("Use {least} to {most}."), format!("{field} is {least} to {most} points"));
            }
        }
        let sizes = ["radius", "shape."];
        let file = t.file();
        let good = match file.check(&BTreeSet::new()) {
            Ok(()) => true,
            Err(e) => {
                for said in e.0.iter().filter(|s| !sizes.iter().any(|k| s.starts_with(k))) {
                    self.err(at, "Write it as the server's own looks are.", format!("the theme {:?}: {said}", t.id));
                }
                false
            }
        };
        let b = &t.background;
        self.choice(format!("{at}/background/kind"), "a background", &b.kind, &WORLD_BACKGROUNDS.map(str::to_owned));
        for (j, c) in b.colours.iter().enumerate().filter(|(_, c)| !themes::is_plain_hex(c)) {
            self.err(format!("{at}/background/colours/{j}"), "Use #rrggbb.", format!("{c:?} is not a colour"));
        }
        let count = match b.kind.as_str() {
            "gradient" => 2..=2,
            "glow" => 1..=3,
            _ => 0..=0,
        };
        if !count.contains(&b.colours.len()) {
            let want = if b.kind == "gradient" {
                "two colours"
            } else if b.kind == "glow" {
                "one to three colours"
            } else {
                "no colours"
            };
            self.err(format!("{at}/background/colours"), format!("Give it {want}."), format!("this background has {want}"));
        }
        let inside = |f: &str| {
            let kind = [".jpg", ".jpeg", ".png", ".webp", ".avif"].iter().any(|e| f.to_ascii_lowercase().ends_with(e));
            kind && f.len() <= 200
                && !f.starts_with('/')
                && !f.contains(['\\', ':', '?', '#', '%'])
                && f.split('/').all(|s| !matches!(s, "" | "." | ".."))
        };
        if (b.kind == "picture") != !b.picture.is_empty() || (b.kind == "picture" && !inside(&b.picture)) {
            self.err(
                format!("{at}/background/picture"),
                "Name a jpg, png, webp or avif of the package with \"kind\": \"picture\", such as art/night.webp.",
                format!("{:?} is not a picture of the module's package", b.picture),
            );
        }
        if t.values.len() > limits::WORLD_VALUES {
            self.err(
                format!("{at}/values"),
                "Leave some out.",
                format!("a theme has at most {} values, not {}", limits::WORLD_VALUES, t.values.len()),
            );
        }
        for (k, v) in &t.values {
            let path = format!("{at}/values/{k}");
            if !NAME.is_match(k) {
                self.err(&path, "Use letters, digits, - and _, a letter first.", format!("{k:?} can't name a value"));
            }
            let fine = match v {
                Value::String(s) => WORD.is_match(s),
                Value::Number(_) | Value::Bool(_) => true,
                _ => false,
            };
            if !fine {
                self.err(&path, "Use a word or two, a number, true or false.", format!("{v} is not a plain value"));
            }
        }
        if !good {
            return;
        }
        let colours = t.data().colours;
        for x in themes::check_contrast(&colours, None) {
            self.err(
                format!("{at}/seeds"),
                format!("Move {} further from {} until it is {}:1.", x.text, x.surface, x.need),
                format!("{} on {} is {}:1 in the theme {:?}, which is hard to read", x.text, x.surface, x.ratio, t.id),
            );
        }
        if let Some(c) = b.unread(&colours) {
            self.err(
                format!("{at}/background/colours"),
                "Bring it closer to the page's colour (bg).",
                format!("the theme's text can't be read on {c}"),
            );
        }
    }
}
