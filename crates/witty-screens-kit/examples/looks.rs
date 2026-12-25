// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Draws the frame of every look, on every device and in the states that are hard to get right,
//! as SVG pictures in a folder: `cargo run -p witty-screens-kit --example looks -- <folder> [look]`.
//! Each look is in its own theme; the light themes are drawn in Lumen and Classic too. Every
//! name in them is made up.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use witty_screens::{
    canned::FrameCase,
    catalogue::catalogue,
    scene::{Theme, When},
};
use witty_screens_kit::frames::{Shown, picture_in};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9");

fn libraries(names: &[(&str, &str)]) -> Value {
    names.iter().enumerate().map(|(i, (name, kind))| json!({"id": i + 1, "name": name, "kind": kind, "count": 40 + i * 37})).collect()
}

fn name() -> Value {
    json!({"name": "Riverside Home", "parts": [{"text": "River"}, {"text": "side", "accent": true}, {"text": " Home", "color": {"kind": "static", "hex": "#ff7ab8"}}]})
}

fn long_name() -> Value {
    json!({"name": "The Riverside Family Media Library", "parts": [
        {"text": "The "}, {"text": "Riverside", "color": {"kind": "gradient", "stops": ["#ff7ab8", "#ffd84a", "#5ad1ff"]}, "bold": true},
        {"text": " Family "}, {"text": "Media Library", "accent": true}]})
}

const USUAL: &[(&str, &str)] = &[("Movies", "movies"), ("Shows", "shows"), ("Music", "music"), ("Photos", "photos"), ("Books", "books")];
const MANY: &[(&str, &str)] = &[
    ("Movies", "movies"),
    ("Shows", "shows"),
    ("Music", "music"),
    ("Photos", "photos"),
    ("Books", "books"),
    ("Games", "games"),
    ("Family Videos", "videos"),
    ("Documentaries", "movies"),
    ("Podcasts", "podcasts"),
    ("Audiobooks", "audiobooks"),
    ("Concerts", "videos"),
    ("Kids", "shows"),
    ("Home Movies", "videos"),
    ("Radio Plays", "audiobooks"),
];
const LONG: &[(&str, &str)] = &[
    ("Feature Movies and Short Movies", "movies"),
    ("Television Series and Miniseries", "shows"),
    ("Grandmother's Record Collection", "music"),
    ("Holiday Photographs 1998 to 2026", "photos"),
];
const FEW: &[(&str, &str)] = &[("Movies", "movies")];
const ARABIC: &[(&str, &str)] = &[("أفلام", "movies"), ("مسلسلات", "shows"), ("موسيقى", "music"), ("صور", "photos"), ("كتب", "books")];

struct Variant {
    id: &'static str,
    form: &'static str,
    size: (u32, u32),
    insets: [u32; 4],
    libraries: &'static [(&'static str, &'static str)],
    scale: f32,
    rtl: bool,
    long_name: bool,
    state: Value,
    states: &'static [(&'static str, &'static str, When)],
    bold: bool,
    page: bool,
}

const fn v(id: &'static str, form: &'static str, size: (u32, u32)) -> Variant {
    Variant {
        id,
        form,
        size,
        insets: [0; 4],
        libraries: USUAL,
        scale: 1.0,
        rtl: false,
        long_name: false,
        state: Value::Null,
        states: &[],
        bold: false,
        page: true,
    }
}

fn variants() -> Vec<Variant> {
    let phone = [47, 0, 34, 0];
    vec![
        Variant { state: json!({"current": "home"}), ..v("web-1440", "web", (1440, 900)) },
        Variant { state: json!({"current": "lib-2"}), ..v("web-1920", "web", (1920, 1080)) },
        Variant { state: json!({"current": "lib-1"}), insets: [24, 0, 20, 0], ..v("tablet", "tablet", (820, 1180)) },
        Variant { state: json!({"current": "home"}), insets: phone, ..v("phone", "phone", (393, 852)) },
        Variant { state: json!({"current": "home", "clock": "20:00"}), ..v("tv", "tv", (1920, 1080)) },
        Variant {
            state: json!({"current": "lib-1", "open": true, "clock": "20:00"}),
            libraries: MANY,
            ..v("tv-open-many", "tv", (1920, 1080))
        },
        Variant { state: json!({"current": "lib-2"}), rtl: true, libraries: ARABIC, ..v("web-rtl", "web", (1440, 900)) },
        Variant { state: json!({"current": "lib-2"}), rtl: true, libraries: ARABIC, insets: phone, ..v("phone-rtl", "phone", (393, 852)) },
        Variant { state: json!({"current": "lib-1"}), scale: 2.0, page: false, ..v("web-200", "web", (1440, 900)) },
        Variant { state: json!({"current": "lib-1"}), scale: 2.0, insets: phone, page: false, ..v("phone-200", "phone", (393, 852)) },
        Variant { state: json!({"current": "lib-1", "clock": "20:00"}), scale: 2.0, page: false, ..v("tv-200", "tv", (1920, 1080)) },
        Variant { state: json!({"current": "lib-2"}), libraries: LONG, page: false, ..v("web-long-labels", "web", (1440, 900)) },
        Variant {
            state: json!({"current": "lib-2"}),
            libraries: LONG,
            insets: phone,
            page: false,
            ..v("phone-long-labels", "phone", (393, 852))
        },
        Variant {
            state: json!({"current": "lib-9", "more": true}),
            libraries: MANY,
            page: false,
            ..v("web-many-more", "web", (1440, 900))
        },
        Variant {
            state: json!({"current": "lib-9", "more": true}),
            libraries: MANY,
            insets: phone,
            page: false,
            ..v("phone-many-more", "phone", (393, 852))
        },
        Variant {
            state: json!({"current": "lib-3"}),
            libraries: MANY,
            insets: [24, 0, 20, 0],
            page: false,
            ..v("tablet-many", "tablet", (820, 1180))
        },
        Variant { state: json!({"current": "home"}), libraries: FEW, page: false, ..v("web-few", "web", (1440, 900)) },
        Variant { state: json!({"current": "home"}), long_name: true, page: false, ..v("web-long-name", "web", (1440, 900)) },
        Variant {
            state: json!({"current": "home"}),
            long_name: true,
            insets: phone,
            page: false,
            ..v("phone-long-name", "phone", (393, 852))
        },
        Variant {
            state: json!({"current": "home"}),
            long_name: true,
            page: false,
            insets: [24, 0, 20, 0],
            ..v("tablet-long-name", "tablet", (820, 1180))
        },
        Variant {
            state: json!({"current": "home", "open": true}),
            states: &[
                ("lib-1", "", When::Focused),
                ("lib-2", "", When::Hovered),
                ("lib-3", "", When::Pressed),
                ("search", "", When::Hovered),
            ],
            page: false,
            ..v("web-states", "web", (1440, 900))
        },
        Variant {
            state: json!({"current": "home"}),
            states: &[("lib-1", "", When::Focused), ("lib-2", "", When::Pressed)],
            insets: phone,
            page: false,
            ..v("phone-states", "phone", (393, 852))
        },
        Variant {
            state: json!({"current": "home", "open": true, "clock": "20:00"}),
            states: &[("search", "", When::Focused), ("settings", "", When::Focused)],
            ..v("tv-focus", "tv", (1920, 1080))
        },
        Variant { state: json!({"current": "home"}), bold: true, page: false, ..v("web-bold", "web", (1440, 900)) },
        Variant {
            state: json!({"current": "lib-1", "drawer": 1, "open": true, "route": "/library/1?sort=added"}),
            ..v("web-drawer", "web", (1440, 900))
        },
    ]
}

fn case(look: &str, var: &Variant) -> FrameCase {
    let device = match var.form {
        "web" | "tablet" => "desktop",
        f => f,
    };
    let page = format!("exp-{look}-{device}");
    let page = if var.page && Path::new(ROOT).join("cases").join(format!("{page}.json")).exists() { page } else { String::new() };
    serde_json::from_value(json!({
        "id": format!("{look}-{}", var.id),
        "title": var.id,
        "look": look,
        "formFactor": var.form,
        "width": var.size.0,
        "height": var.size.1,
        "insets": var.insets,
        "textScale": var.scale,
        "rightToLeft": var.rtl,
        "server": if var.long_name { long_name() } else { name() },
        "libraries": libraries(var.libraries),
        "state": if var.state.is_null() { json!({}) } else { var.state.clone() },
        "page": page,
    }))
    .expect("a frame case")
}

/// Says which of the frame's colours can't be told apart well enough in a theme (WCAG 2.2: 4.5 to 1
/// for words, 3 to 1 for icons, outlines and the focus ring).
fn contrast() {
    use witty_screens::scene::Colour;
    let over = |top: Colour, under: Colour| {
        let ([r, g, b, a], [r2, g2, b2, _]) = (top.parts(), under.parts());
        let share = f32::from(a) / 255.0;
        let m = |x: u8, y: u8| (f32::from(x) * share + f32::from(y) * (1.0 - share)).round() as u32;
        Colour(m(r, r2) << 24 | m(g, g2) << 16 | m(b, b2) << 8 | 255)
    };
    for id in witty_screens::themes::built_in_ids() {
        let t = Theme::named(id).expect("built in");
        let role = |r: &str| t.role("Frame", r);
        let ground = role("background");
        let tint = over(role("selected"), ground);
        let hover = over(role("hover"), ground);
        let pairs = [
            ("text on background", role("text"), ground, 4.5),
            ("text on hover", role("text"), hover, 4.5),
            ("hint on background", role("hintText"), ground, 4.5),
            ("current text on its tint", role("selectedText"), tint, 4.5),
            ("icon on background", role("icon"), ground, 3.0),
            ("onAccent on accent", role("onAccent"), role("accent"), 4.5),
            ("focus ring on background", over(role("focus"), ground), ground, 3.0),
            ("focus ring on the page", over(role("focus"), t.colour("bg")), t.colour("bg"), 3.0),
            ("field outline on surface", over(role("fieldOutline"), role("surface")), role("surface"), 3.0),
            ("name on background", role("name"), ground, 4.5),
            ("name accent on background", role("brand"), ground, 4.5),
            ("name accent on surface (badge)", role("brand"), role("surface"), 3.0),
            ("accent underline on background", role("accent"), ground, 3.0),
        ];
        for (what, a, b, least) in pairs {
            let c = a.contrast(b);
            if c < least {
                println!("{id}: {what} is {c:.2} to 1, and must be {least}");
            }
        }
    }
}

/// Each look's own guide, as its `tvTheme` names it, in every size: `looks guide <out> <dir>`,
/// where `<dir>/cases/guide-<tvTheme>-<device>.json` are the pages.
fn guides(out: &Path, dir: &Path) {
    std::fs::create_dir_all(out).expect("the folder");
    let phone = [47, 0, 34, 0];
    let sizes = [
        v("web-1440", "web", (1440, 900)),
        v("web-1920", "web", (1920, 1080)),
        Variant { insets: [24, 0, 20, 0], ..v("tablet", "tablet", (820, 1180)) },
        Variant { insets: phone, ..v("phone", "phone", (393, 852)) },
        v("tv", "tv", (1920, 1080)),
        Variant { rtl: true, ..v("web-rtl", "web", (1440, 900)) },
        Variant { rtl: true, insets: phone, ..v("phone-rtl", "phone", (393, 852)) },
        Variant { scale: 2.0, ..v("web-200", "web", (1440, 900)) },
        Variant { scale: 2.0, insets: phone, ..v("phone-200", "phone", (393, 852)) },
        Variant { scale: 2.0, ..v("tv-200", "tv", (1920, 1080)) },
    ];
    let mut n = 0;
    for look in &catalogue().experiences {
        let Some(t) = Theme::named(&look.theme) else { continue };
        for var in &sizes {
            let device = if var.form == "web" { "desktop" } else { var.form };
            let mut c = case(&look.id, var);
            c.page = format!("guide-{}-{device}", look.tv_theme);
            c.state.current = "home".into();
            let shown = Shown { theme: t.clone(), bold_text: false, high_contrast: false, states: &[] };
            let name = format!("guide-{}-{}", look.id, var.id);
            match picture_in(dir, &c, &shown) {
                Ok(svg) => {
                    std::fs::write(out.join(format!("{name}.svg")), svg).expect("written");
                    n += 1;
                }
                Err(e) => eprintln!("{name}: {e}"),
            }
        }
    }
    println!("{n} guides in {}", out.display());
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().expect("the folder to write to"));
    if out.as_os_str() == "contrast" {
        return contrast();
    }
    if out.as_os_str() == "guide" {
        let out = PathBuf::from(args.next().expect("the folder to write to"));
        let dir = PathBuf::from(args.next().expect("the folder whose cases folder holds the guides"));
        return guides(&out, &dir);
    }
    let only: Vec<String> = args.collect();
    std::fs::create_dir_all(&out).expect("the folder");
    let mut index = Vec::new();
    for look in &catalogue().experiences {
        if !only.is_empty() && !only.contains(&look.id) {
            continue;
        }
        let mut themes = vec![look.theme.clone()];
        if matches!(look.id.as_str(), "lumen" | "classic" | "stage") {
            themes.extend(witty_screens::themes::built_in_ids().filter(|t| *t != look.theme).map(str::to_owned));
        }
        for (k, theme) in themes.iter().enumerate() {
            let Some(t) = Theme::named(theme) else { continue };
            for var in variants().iter().filter(|v| k == 0 || matches!(v.id, "web-1440" | "phone" | "web-states")) {
                let c = case(&look.id, var);
                let shown = Shown { theme: t.clone(), bold_text: var.bold, high_contrast: false, states: var.states };
                let name = if k == 0 { format!("{}-{}", look.id, var.id) } else { format!("{}-theme-{theme}-{}", look.id, var.id) };
                match picture_in(Path::new(ROOT), &c, &shown) {
                    Ok(svg) => {
                        std::fs::write(out.join(format!("{name}.svg")), svg).expect("written");
                        index.push(
                            json!({"name": name, "look": look.id, "variant": var.id, "theme": theme, "w": var.size.0, "h": var.size.1}),
                        );
                    }
                    Err(e) => eprintln!("{name}: {e}"),
                }
            }
        }
    }
    std::fs::write(out.join("index.json"), serde_json::to_string_pretty(&index).expect("json")).expect("written");
    println!("{} pictures in {}", index.len(), out.display());
}
