// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Themes: the built-in ones reproduce what 0.9 shipped, colours worked out from a few stay
//! readable, overrides are laid in order, and packages are checked.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use witty_screens::catalogue::catalogue;
use witty_screens::themes::{
    self, Layers, Made, Palette, PersonalColours, Scheme, Seeds, Shape, ThemeData, ThemeFile, ThemeMemo, check_contrast, check_overrides,
    contrast_ratio, derive, normalise_colour, resolve,
};

fn shipped() -> serde_json::Map<String, Value> {
    let v: Value = serde_json::from_str(include_str!("themes-0.9.json")).unwrap();
    v["themes"].as_object().unwrap().clone()
}

fn upper(v: &Value) -> Palette {
    v.as_object().unwrap().iter().map(|(k, c)| (k.clone(), normalise_colour(c.as_str().unwrap()).unwrap())).collect()
}

fn palette(id: &str) -> Palette {
    themes::built_in(id).unwrap().colours.clone()
}

fn merged(base: &Palette, over: &Palette) -> Palette {
    let mut out = base.clone();
    out.extend(over.iter().map(|(k, v)| (k.clone(), v.clone())));
    out
}

fn p(pairs: &[(&str, &str)]) -> Palette {
    pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
}

/// A small, steady source of numbers: the same seeds every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn colour(&mut self, lo: u8, hi: u8) -> String {
        let mut c = || (u64::from(lo) + self.next() % (u64::from(hi) - u64::from(lo) + 1)) as u8;
        format!("#{:02X}{:02X}{:02X}", c(), c(), c())
    }
}

// LAY-004, LAY-013, LAY-014: every built-in theme, worked out from its seeds and the few colours
// it sets itself, has exactly the 29 colours 0.9 shipped, but for the main button of three light
// themes pointed at, whose white words were too faint.
#[test]
fn the_built_in_themes_are_what_shipped() {
    let all = shipped();
    let ids: Vec<&str> = themes::built_in_ids().collect();
    assert_eq!(ids.len(), 15);
    assert_eq!(ids[0], "default");
    let want: BTreeSet<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(ids.iter().copied().collect::<BTreeSet<_>>(), want);
    let tokens: BTreeSet<&str> = themes::colour_tokens().into_iter().collect();
    for (id, want) in &all {
        let t = themes::built_in(id).unwrap();
        assert_eq!(t.colours, upper(&want["colors"]), "{id}");
        assert_eq!(t.colours.keys().map(String::as_str).collect::<BTreeSet<_>>(), tokens, "{id} has every colour token");
        assert_eq!(t.file.scheme.as_str(), want["scheme"], "{id}");
        assert_eq!(themes::is_dark(&t.colours["bg"]), t.file.scheme == Scheme::Dark, "{id}: its scheme is what its page colour is");
        assert!(t.warnings().is_empty(), "{id}: {:?}", t.warnings());
    }
}

// LAY-016, LAY-017: corners, focus ring and type are what shipped.
#[test]
fn shape_and_type_are_what_shipped() {
    for (id, want) in shipped() {
        let t = themes::built_in(&id).unwrap();
        let shape: BTreeMap<&str, f64> = t.shape.each().into_iter().collect();
        let want_shape: BTreeMap<&str, f64> =
            want["shape"].as_object().unwrap().iter().map(|(k, v)| (k.as_str(), v.as_f64().unwrap())).collect();
        assert_eq!(shape, want_shape, "{id}");
        assert_eq!(t.shape, Shape::for_radius(want["radius"].as_f64().unwrap()), "{id}");
        assert_eq!(serde_json::to_value(&t.type_tokens).unwrap(), want["type"], "{id}");
    }
    let s = Shape::for_radius(4.0);
    assert_eq!((s.card, s.badge, s.dialog, s.chip, s.pill, s.focus_width), (4.0, 1.6, 8.0, 999.0, 999.0, 2.0));
    assert_eq!(Shape::for_radius(-3.0).radius, 0.0);
    let roles = &themes::design()["shape"]["roles"];
    for (part, step) in roles.as_object().unwrap() {
        assert!(Shape::PARTS.contains(&part.as_str()), "{part}");
        assert!(step == "pill" || themes::design()["shape"]["radiusMultiple"][step.as_str().unwrap()].is_number());
    }
}

// LAY-018, LAY-019: ten-foot colours, finish and scene are what shipped, or what 0.9 worked out
// for a theme that had none.
#[test]
fn tv_finish_and_scene_are_what_shipped() {
    for (id, want) in shipped() {
        let t = themes::built_in(&id).unwrap();
        let tv = t.tv_for(&t.colours);
        let same = |a: &str, b: &Value| assert!(normalise_colour(a) == normalise_colour(b.as_str().unwrap()), "{id}: {a} {b}");
        same(&tv.ring_color, &want["tv"]["ringColor"]);
        same(&tv.tv_text, &want["tv"]["tvText"]);
        assert_eq!(tv.hero_scrim, want["tv"]["heroScrim"].as_f64().unwrap(), "{id}");
        assert!(tv.units["safe"].is_object() && tv.units["dock"].is_object());
        for s in ["bg", "bg2", "bg3"] {
            assert!(contrast_ratio(&tv.tv_text, &t.colours[s]).unwrap() >= 7.0, "{id}: tvText on {s}");
            assert!(contrast_ratio(&tv.ring_color, &t.colours[s]).unwrap() >= 4.5, "{id}: ringColor on {s}");
        }
        if let Some(f) = want.get("finish").filter(|f| !f.is_null()) {
            assert_eq!(serde_json::to_value(&t.finish).unwrap(), *f, "{id}");
        } else {
            assert_eq!(t.finish.gloss.len(), 5, "{id}");
            assert_eq!(t.finish.gloss[1], t.colours["accent"], "{id}");
        }
        if let Some(s) = want.get("scene").filter(|s| !s.is_null()) {
            assert_eq!(serde_json::to_value(&t.scene).unwrap(), *s, "{id}");
        } else {
            assert_eq!(t.scene.layers.len(), 1, "{id}");
            assert_eq!(t.scene.layers[0]["type"], "gradient");
        }
    }
}

// Every look names a theme there is.
#[test]
fn every_experience_names_a_theme_there_is() {
    for e in catalogue().experiences.iter() {
        assert!(themes::built_in(&e.theme).is_some(), "{} names {:?}", e.id, e.theme);
    }
    for t in &themes::theme_set().themes {
        assert!(ThemeData::work_out(t.clone(), true).is_ok(), "{}", t.id);
    }
}

// LAY-014: an overridden accent is followed, and stays readable.
#[test]
fn derive_follows_the_overridden_accent() {
    for (theme, accent) in [
        ("default", "#3AD29F"),
        ("default", "#D02060"),
        ("light", "#D02060"),
        ("light", "#FFCC00"),
        ("midnight", "#FF8800"),
        ("contrast", "#00AAFF"),
    ] {
        let base = palette(theme);
        let d = derive(&base, &p(&[("accent", accent)]));
        let pal = merged(&base, &d);
        assert_eq!((d["accentSoft"].clone(), d["accentLine"].clone()), (format!("{accent}24"), format!("{accent}73")), "{theme}{accent}");
        assert!(d["focus"] == d["accentText"] && d["brandAccent"] == d["accentText"] && !d["accentText"].is_empty());
        assert!(d["accentHover"] != accent);
        assert!(check_contrast(&pal, Some(&d)).is_empty(), "{theme}{accent}: {:?}", check_contrast(&pal, Some(&d)));
        assert!(!d.contains_key("bg"), "nothing that doesn't follow the accent is derived");
    }
}

// LAY-014: what is set wins, and what is set to what it was derives nothing.
#[test]
fn derive_keeps_what_is_set_and_what_is_unchanged() {
    let base = palette("default");
    let d = derive(&base, &p(&[("accent", "#3AD29F"), ("focus", "#FFFFFF"), ("accentText", "#EEEEEE")]));
    assert_eq!((d["focus"].as_str(), d["accentText"].as_str(), d["brandAccent"].as_str()), ("#FFFFFF", "#EEEEEE", "#EEEEEE"));
    assert_eq!(derive(&base, &p(&[("accent", &base["accent"].to_lowercase())])).len(), 1);
    assert!(derive(&base, &Palette::new()).is_empty());
    // The high contrast theme's strong hairlines stay strong when the text colour changes.
    let c = derive(&palette("contrast"), &p(&[("fg", "#FFFF00")]));
    assert_eq!((c["border"].as_str(), c["hover"].as_str()), ("#FFFF0066", "#FFFF0012"));
    // New surfaces get outlines that still show on them.
    let s = derive(&base, &p(&[("bg", "#203040"), ("bg2", "#253545"), ("bg3", "#2A3A4A")]));
    for surface in ["#203040", "#253545", "#2A3A4A"] {
        assert!(contrast_ratio(&s["controlLine"], surface).unwrap() >= 3.0);
    }
    assert_eq!(base, palette("default"), "the base isn't touched");
}

// The overlay derivation reproduces the built-in themes where they follow its rules.
#[test]
fn derive_matches_the_themes() {
    for id in ["default", "light", "paper", "contrast"] {
        let base = palette(id);
        let blank = merged(&base, &p(&[("accent", "#000001"), ("fg", "#000001")]));
        let d = derive(&blank, &p(&[("accent", &base["accent"]), ("fg", &base["fg"])]));
        for k in ["accentSoft", "accentLine", "border", "borderStrong", "hover", "pressed", "accentFg"] {
            if id == "contrast" && (k == "accentFg" || k == "border") {
                continue;
            }
            assert!(d[k].eq_ignore_ascii_case(&base[k]), "{id} {k}: {} vs {}", d[k], base[k]);
        }
        if id != "contrast" {
            assert!(d["accentText"].eq_ignore_ascii_case(&base["accentText"]), "{id}");
        }
    }
}

// The properties derivation keeps for any accent and any surfaces: the accent as text reads on
// every surface and on the accent's soft fill, the label reads on the accent as well as white or
// ink can, and outlines show on every surface.
#[test]
fn derived_colours_stay_readable_for_many_seeds() {
    let mut r = Rng(0x5eed_1234_abcd_ef01);
    for i in 0..3000 {
        let base = palette(["default", "light", "midnight", "paper", "oled", "aeroday"][i % 6]);
        let accent = r.colour(0, 255);
        let d = derive(&base, &p(&[("accent", &accent)]));
        let pal = merged(&base, &d);
        for s in ["bg", "bg2", "bg3"] {
            assert!(contrast_ratio(&pal["accentText"], &pal[s]).unwrap() >= 4.5, "{accent} on {s}");
        }
        let label = contrast_ratio(&pal["accentFg"], &accent).unwrap();
        let best = contrast_ratio("#FFFFFF", &accent).unwrap().max(contrast_ratio("#0E1013", &accent).unwrap());
        assert!(label >= 4.5 || label == best, "{accent}: label {label}");
        // Surfaces of a dark or a light theme.
        let (lo, hi) = if i % 2 == 0 { (0, 50) } else { (215, 255) };
        let surfaces = [r.colour(lo, hi), r.colour(lo, hi), r.colour(lo, hi)];
        let base = if i % 2 == 0 { palette("default") } else { palette("light") };
        let d = derive(&base, &p(&[("bg", &surfaces[0]), ("bg2", &surfaces[1]), ("bg3", &surfaces[2])]));
        for s in &surfaces {
            assert!(contrast_ratio(&d["controlLine"], s).unwrap() >= 3.0, "{surfaces:?}");
        }
        // A theme made from any seeds has every colour, each a colour.
        let mut seeds = Seeds::default();
        let dark = i % 2 == 0;
        let c = |r: &mut Rng, text: bool| if dark ^ text { r.colour(0, 60) } else { r.colour(200, 255) };
        (seeds.bg, seeds.bg2, seeds.bg3, seeds.bg4) = (c(&mut r, false), c(&mut r, false), c(&mut r, false), c(&mut r, false));
        (seeds.fg, seeds.fg2, seeds.fg3) = (c(&mut r, true), c(&mut r, true), c(&mut r, true));
        (seeds.accent, seeds.danger, seeds.ok, seeds.warn) = (r.colour(0, 255), r.colour(0, 255), r.colour(0, 255), r.colour(0, 255));
        let file = ThemeFile { name: "x".into(), seeds, scheme: if dark { Scheme::Dark } else { Scheme::Light }, ..ThemeFile::default() };
        let pal = file.palette();
        assert_eq!(pal.len(), themes::colour_tokens().len());
        assert!(pal.values().all(|v| normalise_colour(v).as_deref() == Some(v.as_str())));
    }
}

// Reading colours never fails badly, whatever it is given.
#[test]
fn any_text_is_read_or_refused_as_a_colour() {
    let mut r = Rng(7);
    let alphabet: Vec<char> = "#0123456789abcdefABCDEFrgba(),.% /;:-xyz\u{e9}\u{1F600}".chars().collect();
    for _ in 0..20000 {
        let len = (r.next() % 24) as usize;
        let s: String = (0..len).map(|_| alphabet[(r.next() % alphabet.len() as u64) as usize]).collect();
        if let Some(c) = normalise_colour(&s) {
            assert!(c.len() == 7 || c.len() == 9, "{s:?} as {c:?}");
            assert_eq!(normalise_colour(&c).as_deref(), Some(c.as_str()));
        }
    }
    for (text, want) in [
        ("#abc", Some("#AABBCC")),
        ("#abcd", Some("#AABBCCDD")),
        ("rgb(1, 2, 3)", Some("#010203")),
        ("rgba(255,255,255,.5)", Some("#FFFFFF80")),
        ("rgb(1 2 3 / 50%)", Some("#01020380")),
        ("transparent", Some("#00000000")),
        ("rgb(256,0,0)", None),
        ("url(x)", None),
        ("#abcde", None),
    ] {
        assert_eq!(normalise_colour(text).as_deref(), want, "{text}");
    }
}

// LAY-020, LAY-021: the density and elevation tables.
#[test]
fn elevation_and_density_tables() {
    let t = themes::built_in("default").unwrap();
    let e = t.elevation_for(&t.colours);
    assert_eq!(e.len(), 4);
    assert_eq!((e["0"].fill.as_str(), e["0"].line_token.as_str()), (t.colours["bg"].as_str(), ""));
    assert_eq!((e["1"].fill.as_str(), e["1"].line.as_str()), (t.colours["bg2"].as_str(), t.colours["border"].as_str()));
    assert!(e["1"].shadow.is_empty() && !e["2"].shadow.is_empty());
    assert_eq!((e["2"].shadow[0].opacity, e["3"].shadow[0].opacity, e["3"].shadow[0].color.as_str()), (0.5, 0.45, "#000000"));
    let light = themes::built_in("light").unwrap();
    let l = light.elevation_for(&light.colours);
    assert_eq!((l["2"].shadow[0].opacity, l["3"].shadow[0].opacity, l["3"].shadow[0].color.as_str()), (0.18, 0.12, "#141928"));
    let d = themes::density();
    assert_eq!((d.default.as_str(), d.tv_default.as_str()), ("comfortable", "comfortable"));
    assert_eq!((d.steps["compact"]["space"], d.steps["compact"]["control"]), (0.75, 0.875));
    assert_eq!((d.steps["spacious"]["space"], d.steps["spacious"]["control"]), (1.25, 1.125));
}

// LAY-019: where an override changes the text colour, the ten-foot colours follow it.
#[test]
fn tv_colours_follow_a_changed_text_colour() {
    let t = themes::built_in("default").unwrap();
    let over = merged(&t.colours, &p(&[("fg", "#FFCC00")]));
    let tv = t.tv_for(&over);
    assert_eq!(tv.ring_color, "#FFCC00");
    assert!(tv.tv_text != "#EAECF2" && !tv.tv_text.is_empty());
    let light = themes::built_in("light").unwrap();
    let mine = merged(&light.colours, &p(&[("fg", "#222222")]));
    assert!(light.tv_for(&mine).tv_text.as_str() < "#222222", "a light theme's ten-foot text is darker");
}

// LAY-003: the list: the house theme first, then the built-in ones, then the rest by name.
#[test]
fn the_list_puts_the_house_theme_first() {
    let mut mine = themes::built_in("paper").unwrap().meta(10, 20);
    (mine.id, mine.name, mine.builtin) = ("aaa".into(), "Aardvark".into(), false);
    let mut shadow = themes::built_in("cinema").unwrap().meta(5, 6);
    (shadow.name, shadow.builtin) = ("My cinema".into(), false);
    let l = themes::list(vec![mine, shadow]);
    assert_eq!(l.len(), 16);
    assert_eq!(l[0].id, "default");
    assert!(l[1..14].iter().all(|m| m.builtin));
    assert_eq!((l[14].name.as_str(), l[15].name.as_str()), ("Aardvark", "My cinema"));
    assert_eq!((l[14].size, l[14].mod_time), (10, 20));
    let one = serde_json::to_value(&l[0]).unwrap();
    for k in ["colors", "radius", "shape", "type", "tv", "finish", "scene", "preview", "builtin", "size", "modTime", "scheme"] {
        assert!(one.get(k).is_some(), "{k}");
    }
    assert_eq!(one["preview"]["surface"], one["colors"]["bg3"]);
}

// LAY-012: a theme's tokens for apps that are not browsers.
#[test]
fn tokens_are_colours_shape_and_type() {
    let t = themes::built_in("midnight").unwrap().tokens();
    let v = serde_json::to_value(&t).unwrap();
    assert_eq!(v["id"], "midnight");
    assert_eq!(v["colors"].as_object().unwrap().len(), 29);
    assert!(v["colors"]["accent2"].is_null() && v["colors"]["accentHover"] == "#2560D4");
    assert_eq!(v["shape"]["card"], 10.0);
    assert!(v["type"]["mono"].as_array().unwrap().len() > 2);
}

// LAY-008: the theme maker.
#[test]
fn the_theme_maker_checks_and_derives() {
    let d = &themes::built_in("default").unwrap().file;
    let made =
        Made { name: "  My  Blue\u{7}! ".into(), scheme: Scheme::Dark, seeds: d.seeds.clone(), overrides: BTreeMap::new(), radius: 6.0 };
    let f = themes::make(&made).unwrap();
    assert_eq!((f.id.as_str(), f.name.as_str(), f.author.as_str()), ("custom-my-blue", "My Blue!", "Made in the app"));
    let t = ThemeData::work_out(f, false).unwrap();
    assert_eq!(t.colours.len(), 29);
    assert_eq!(t.shape.dialog, 12.0);
    for (change, says) in [
        (Made { name: String::new(), ..made.clone() }, "name"),
        (Made { name: "x".repeat(41), ..made.clone() }, "name"),
        (Made { radius: 25.0, ..made.clone() }, "corners"),
        (Made { seeds: Seeds { accent: "red".into(), ..d.seeds.clone() }, ..made.clone() }, "accent needs"),
        (Made { overrides: [("accentText".into(), "#12345".into())].into(), ..made.clone() }, "accentText needs"),
        (Made { overrides: [("nope".into(), "#123456".into())].into(), ..made.clone() }, "not a colour token"),
    ] {
        let e = themes::make(&change).unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
    }
    assert_eq!(themes::make(&Made { name: "!!!".into(), ..made }).unwrap().id, "custom-theme");
}

// The strict check of a theme file names everything wrong.
#[test]
fn a_theme_file_is_checked_strictly() {
    let good = themes::built_in("aeroday").unwrap().file.clone();
    assert!(good.check(&BTreeSet::new()).is_ok());
    let mut f = good.clone();
    f.id = "Bad Id".into();
    f.overrides.insert("bg".into(), "#000000".into());
    f.overrides.insert("focus".into(), "url(x)".into());
    f.radius = 99.0;
    f.tv = Some(themes::TvOwn { hero_scrim: Some(0.0), ..Default::default() });
    f.scene.as_mut().unwrap().layers.push(serde_json::json!({"type": "image", "file": "missing.png"}));
    f.tv_theme = "nope".into();
    let e = f.check(&BTreeSet::new()).unwrap_err();
    for says in ["id", "overrides.bg", "overrides.focus", "radius", "heroScrim", "scene.layers", "tvTheme"] {
        assert!(e.0.iter().any(|p| p.contains(says)), "{says}: {e}");
    }
    let unknown = r##"{"name": "x", "builtin": true, "seeds": {}}"##;
    assert!(serde_json::from_str::<ThemeFile>(unknown).is_err());
}

// LAY-032 to LAY-035: overrides are checked, and laid in order: the theme, everyone's, the
// module scope's own and the administrator's for it, then the profile's own and its own for the
// scope.
#[test]
fn overrides_are_checked_and_laid_in_order() {
    let many: BTreeMap<String, String> = (0..65).map(|i| (format!("t{i}"), "#000".into())).collect();
    assert!(check_overrides(&many).unwrap_err().to_string().contains("at most 64"));
    let e = check_overrides(&[("bogus".into(), "#fff".into()), ("accent".into(), "nope".into())].into()).unwrap_err().to_string();
    assert!(e.contains("bogus: not a colour token") && e.contains("accent: not a colour") && e.contains("known tokens"));
    assert_eq!(check_overrides(&[("accent".into(), "#ff8800".into())].into()).unwrap()["accent"], "#FF8800");

    let global = p(&[("accent", "#FF8800")]);
    let scopes: BTreeMap<String, Palette> = [("music".into(), p(&[("accent", "#00AA55")]))].into();
    let admin_scopes: BTreeMap<String, Palette> = [("music".into(), p(&[("ok", "#11CC66")]))].into();
    let personal = PersonalColours {
        tokens: [("fg2".into(), "#DDDDDD".into())].into(),
        modules: [("music".into(), [("danger".into(), "#FF7777".into())].into())].into(),
    }
    .checked()
    .unwrap();
    let layers = Layers { global: &global, scopes: &scopes, module_overrides: &admin_scopes, personal: &personal };
    let r = resolve("midnight", |_| None, &layers);
    assert_eq!((r.id.as_str(), r.scheme.as_str()), ("midnight", "dark"));
    assert_eq!(r.tokens["accent"], "#FF8800");
    assert_eq!(r.tokens["accentSoft"], "#FF880024", "a layer brings what follows from it");
    assert_eq!(r.tokens["fg2"], "#DDDDDD");
    let music = &r.modules["music"];
    assert_eq!((music["accent"].as_str(), music["ok"].as_str(), music["danger"].as_str()), ("#00AA55", "#11CC66", "#FF7777"));
    assert_eq!(music["fg2"], "#DDDDDD", "the profile's own reach the scope");
    assert_eq!(r.scope_differences()["music"].get("fg2"), None);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(r.etag, resolve("midnight", |_| None, &layers).etag);
    assert!(r.etag.starts_with("W/\"theme-"));

    // The profile's own theme: the caller leaves everyone's colours out.
    let none = Palette::new();
    let mine = resolve("paper", |_| None, &Layers { global: &none, ..layers });
    assert_ne!(mine.tokens["accent"], "#FF8800");
    assert_ne!(mine.etag, r.etag);

    // The automatic theme has both looks, each warned about on its own.
    let pale = PersonalColours { tokens: [("fg".into(), "#EEEEEE".into())].into(), ..Default::default() };
    let auto = resolve("auto", |_| None, &Layers { personal: &pale, ..layers });
    assert_eq!(auto.scheme, "auto");
    assert_eq!(auto.variants.keys().map(String::as_str).collect::<Vec<_>>(), ["dark", "light"]);
    assert_eq!((auto.variants["dark"].id.as_str(), auto.variants["light"].id.as_str()), ("default", "light"));
    let bad: Vec<_> = auto.personal_warnings().into_iter().filter(|w| w.scope == "personal").collect();
    assert!(!bad.is_empty() && bad.iter().all(|w| w.variant == "light" && w.issue.text == "fg"), "{bad:?}");
    assert!(!auto.warnings.iter().any(|w| w.scope == "personal:music" && w.issue.text == "fg"), "the scope's copy of a warning goes");

    // A theme that is gone is the house theme; an installed one is found.
    assert_eq!(resolve("gone", |_| None, &layers).variants["dark"].id, "default");
    let made = ThemeData::work_out(ThemeFile { id: "mine".into(), ..themes::built_in("cinema").unwrap().file.clone() }, false).unwrap();
    assert_eq!(resolve("mine", |id| (id == "mine").then_some(&made), &layers).variants["dark"].id, "mine");
}

// LAY-032: a profile's own colours are read strictly.
#[test]
fn personal_colours_are_read_strictly() {
    assert!(PersonalColours::read(br##"{"tokens": {"accent": "#fff"}, "extra": 1}"##).is_err());
    let many =
        format!("{{\"modules\": {{{}}}}}", (0..17).map(|i| format!("\"m{i}\": {{\"accent\": \"#fff\"}}")).collect::<Vec<_>>().join(","));
    assert!(PersonalColours::read(many.as_bytes()).unwrap_err().to_string().contains("at most 16"));
    assert!(PersonalColours::read(br##"{"modules": {"Bad!": {"accent": "#fff"}}}"##).unwrap_err().to_string().contains("scope"));
    let p = PersonalColours::read(br##"{"tokens": {"accent": "#fff"}, "modules": {"music": {}}}"##).unwrap();
    assert_eq!(p.tokens["accent"], "#FFFFFF");
    assert!(p.modules.is_empty());
    assert!(themes::valid_scope("my-module_2") && !themes::valid_scope("2x") && !themes::valid_scope(""));
}

// LAY-022: a theme is worked out once while its package is the same.
#[test]
fn installed_themes_are_kept_while_their_package_is_the_same() {
    let memo = ThemeMemo::new();
    let mut reads = 0;
    let file = themes::built_in("oled").unwrap().file.clone();
    let read = |n: &mut i32| -> Result<ThemeData, ()> {
        *n += 1;
        Ok(ThemeData::work_out(ThemeFile { id: "x".into(), ..file.clone() }, false).unwrap())
    };
    let a = memo.get_or_read("x", 1, 2, || read(&mut reads)).unwrap();
    let b = memo.get_or_read("x", 1, 2, || read(&mut reads)).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    memo.get_or_read("x", 1, 3, || read(&mut reads)).unwrap();
    assert_eq!(reads, 2);
    for i in 0..300 {
        memo.get_or_read(&format!("t{i}"), 0, 0, || read(&mut reads)).unwrap();
    }
    assert!(memo.len() <= themes::MEMO_SIZE);
    memo.forget("t299");
    assert!(memo.get_or_read("t299", 0, 0, || Err::<ThemeData, _>("read again")).is_err());
}

// LAY-036: a built-in theme is worked out once, and resolving costs little.
#[test]
fn a_built_in_theme_is_worked_out_once() {
    assert!(std::ptr::eq(themes::built_in("midnight").unwrap(), themes::built_in("midnight").unwrap()));
    let global = p(&[("accent", "#FF8800")]);
    let (none, scopes, personal) = (BTreeMap::new(), BTreeMap::new(), PersonalColours::default());
    let layers = Layers { global: &global, scopes: &none, module_overrides: &scopes, personal: &personal };
    let start = std::time::Instant::now();
    for _ in 0..200 {
        resolve("midnight", |_| None, &layers);
    }
    let each = start.elapsed() / 200;
    println!("resolving a theme with an override: {each:?}");
    assert!(each < std::time::Duration::from_millis(50), "{each:?}");
}

// LAY-006, LAY-007, LAY-010, LAY-011: a theme's package.
#[cfg(feature = "package")]
#[test]
fn a_package_is_written_read_and_served() {
    use themes::ThemePackage;
    let mut theme = themes::built_in("aeroday").unwrap().file.clone();
    theme.id = "sky".into();
    theme.scene.as_mut().unwrap().layers.push(serde_json::json!({"type": "image", "file": "pics/hill.png", "fit": "cover"}));
    theme.fonts.push(themes::FontFace { family: "Sky".into(), file: "fonts/sky.woff2".into(), weight: Some(700), italic: false });
    let files: BTreeMap<String, Vec<u8>> = [("pics/hill.png".into(), vec![1, 2, 3]), ("fonts/sky.woff2".into(), vec![4])].into();
    let pkg = ThemePackage::new(theme.clone(), files).unwrap();
    let zip = pkg.write().unwrap();
    let back = ThemePackage::read(&zip, "whatever.zip").unwrap();
    assert_eq!(back, pkg);
    assert_eq!(back.file("pics/hill.png").unwrap(), (vec![1, 2, 3], "image/png"));
    assert_eq!(back.file("/x/../pics/./hill.png").unwrap().1, "image/png");
    assert_eq!(back.file("../../theme.json").unwrap().1, "application/json");
    assert!(back.file("pics/../../etc/passwd").is_none());
    assert_eq!(back.file_names().collect::<Vec<_>>(), ["theme.json", "fonts/sky.woff2", "pics/hill.png"]);
    assert_eq!(back.data().colours, themes::built_in("aeroday").unwrap().colours);

    // The ID comes from the file's name when theme.json has none.
    theme.id = String::new();
    let mut pkg = ThemePackage::new(ThemeFile { id: "placeholder".into(), ..theme.clone() }, BTreeMap::new());
    assert!(pkg.is_err(), "the scene's picture must be in the package");
    theme.scene = None;
    theme.fonts.clear();
    pkg = ThemePackage::new(ThemeFile { id: "placeholder".into(), ..theme.clone() }, BTreeMap::new());
    let mut written = pkg.unwrap();
    written.theme.id = String::new();
    let zip = zip_of(&[("theme.json", &serde_json::to_vec(&written.theme).unwrap())]);
    assert_eq!(ThemePackage::read(&zip, "C:\\Downloads\\My Theme.zip").unwrap().theme.id, "my-theme");

    // A built-in theme downloads as a starting point, and can't be uploaded under its own ID.
    let d = themes::built_in_package("cinema").unwrap();
    assert!(ThemePackage::read(&d, "cinema.zip").unwrap_err().to_string().contains("built-in"));
    assert!(themes::built_in_package("nope").is_none());
}

#[cfg(feature = "package")]
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in files {
        w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(body).unwrap();
    }
    w.finish().unwrap().into_inner()
}

// LAY-006: what a package may not be.
#[cfg(feature = "package")]
#[test]
fn a_package_that_breaks_the_rules_is_refused() {
    use themes::ThemePackage;
    let mut theme = themes::built_in("paper").unwrap().file.clone();
    theme.id = "mine".into();
    let json = serde_json::to_vec(&theme).unwrap();
    let ok = zip_of(&[("theme.json", &json), ("notes.md", b"hello")]);
    assert!(ThemePackage::read(&ok, "x.zip").is_ok());
    let refused = |files: &[(&str, &[u8])], says: &str| {
        let e = ThemePackage::read(&zip_of(files), "x.zip").unwrap_err().to_string();
        assert!(e.contains(says), "{says}: {e}");
    };
    refused(&[("notes.md", b"x")], "theme.json is missing");
    refused(&[("theme.json", &json), ("theme.css", b":root{}")], "no stylesheet");
    refused(&[("theme.json", &json), ("run.exe", b"x")], "not allowed");
    refused(&[("theme.json", &json), ("../evil.png", b"x")], "unsafe");
    refused(&[("theme.json", &json), ("a\\b.png", b"x")], "unsafe");
    refused(&[("theme.json", &json), ("/abs.png", b"x")], "unsafe");
    refused(&[("theme.json", &json), ("x.svg", b"<svg><image href='https://tracker.example/x.png'/></svg>")], "another site");
    refused(&[("theme.json", &json), ("x.svg", b"<svg onload='alert(1)'></svg>")], "script");
    refused(&[("theme.json", &json), ("more.json", b"{}")], "theme.json at the top");
    refused(&[("theme.json", br#"{"name": "x", "builtin": true}"#)], "theme.json");
    let big = vec![0u8; (themes::MAX_FILE_BYTES + 1) as usize];
    refused(&[("theme.json", &json), ("big.png", &big)], "larger than 10 MB");
    let names: Vec<String> = (0..themes::MAX_FILES).map(|i| format!("{i}.txt")).collect();
    let mut many: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x".as_slice())).collect();
    many.push(("theme.json", &json));
    refused(&many, "at most 200 files");
    assert!(ThemePackage::read(b"not a zip", "x.zip").unwrap_err().to_string().contains("not a ZIP"));
    assert!(ThemePackage::read(&vec![0; themes::MAX_ZIP_BYTES + 1], "x.zip").is_err());
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'><rect width='1' height='1' fill='#fff'/></svg>";
    assert!(ThemePackage::read(&zip_of(&[("theme.json", &json), ("ok.svg", svg)]), "x.zip").is_ok());
}

// Whatever bytes are uploaded, reading them answers.
#[cfg(feature = "package")]
#[test]
fn any_upload_is_read_or_refused() {
    let json = serde_json::to_vec(&ThemeFile { id: "m".into(), ..themes::built_in("teletext").unwrap().file.clone() }).unwrap();
    let good = zip_of(&[("theme.json", &json), ("a.png", b"png")]);
    let mut r = Rng(99);
    for i in 0..2000 {
        let mut b = good.clone();
        for _ in 0..1 + i % 8 {
            let at = (r.next() % b.len() as u64) as usize;
            b[at] = r.next() as u8;
        }
        if i % 5 == 0 {
            b.truncate((r.next() % b.len() as u64) as usize);
        }
        let _ = themes::ThemePackage::read(&b, "../../x.zip");
    }
}

// The scene's theme is a built-in theme or one worked out from seeds.
#[cfg(feature = "scene")]
#[test]
fn a_scene_theme_is_named_or_derived() {
    use witty_screens::scene::{Colour, Theme};
    let t = Theme::sample();
    assert_eq!(t, Theme::named("default").unwrap());
    assert_eq!(t.colour("accent"), Colour::parse("#6334ff").unwrap());
    assert_eq!(t.colour("border"), Colour::parse("#e8eaf01a").unwrap());
    assert_eq!(t.shape["dialog"], 20.0);
    assert_eq!(t.weights["heading"], 650);
    assert!(Theme::named("nope").is_none());
    let mut f = themes::built_in("evergreen").unwrap().file.clone();
    f.overrides.clear();
    let made = Theme::derive(&f).unwrap();
    assert_eq!(made.colour("bg"), Theme::named("evergreen").unwrap().colour("bg"));
    f.seeds.accent = "blue".into();
    assert!(Theme::derive(&f).unwrap_err().to_string().contains("seeds.accent"));
}
