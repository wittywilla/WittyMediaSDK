//! Every look at every size, drawn in memory from WittyScreens' made-up pages: what the design pass looks at.
//!
//! It draws only when `WITTY_SNAPSHOTS` names a folder: one picture per look, size and page, and a sheet per look and
//! size with all its pages. `WITTY_LOOKS`, `WITTY_SIZES`, `WITTY_PAGES` and `WITTY_RUNS` (lists with commas) keep it
//! to some of them. Without the folder it lays out a few and checks that they have something to focus.

use std::path::Path;
use std::sync::Arc;

use witty_page::{Chrome, Measure, Page, Space, parse, parse_menu};
use witty_paint::{Marks, Pictures, Pixmap, Text, Typefaces, Views, render};
use witty_scene::{Paint, Scene};
use witty_screens::canned::Case;
use witty_screens::scene::{Colour, Paint as Drawing, TextMeasure, Theme, Window};
use witty_screens::{Frame, FrameState, NameColour, NameHue, NamePart, ServerName, catalogue, themes};

/// A size: its name, the device the server lays out for, the window, and pixels per point of the picture.
type Size = (&'static str, &'static str, (f32, f32), f32);

const SIZES: [Size; 6] = [
    ("phone", "phone", (393.0, 852.0), 2.0),
    ("tablet", "tablet", (820.0, 1180.0), 1.0),
    ("desktop", "desktop", (1440.0, 900.0), 1.0),
    ("wide", "desktop", (1920.0, 1080.0), 1.0),
    ("lowtv", "tv", (2304.0, 1296.0), 1.0),
    ("tv", "tv", (1920.0, 1080.0), 1.0),
];

const LOOKS: [&str; 14] = [
    "lumen",
    "rail",
    "stage",
    "aero",
    "classic",
    "classicCable",
    "classicSatellite",
    "compact",
    "paper",
    "marquee",
    "crossbar",
    "bigpicture",
    "dashboard",
    "retro",
];

/// A page: its name, and the golden case it is made from. `{look}` and `{form}` are filled in.
const PAGES: [(&str, &str); 12] = [
    ("home", "exp-{look}-{form}"),
    ("library", "library-films-desktop"),
    ("grid", "library-films-filtered"),
    ("list", "library-films-as-a-list"),
    ("movie", "detail-film-credits"),
    ("facts", "detail-film-facts-{form}"),
    ("show", "detail-show"),
    ("album", "detail-album"),
    ("search", "search-results"),
    ("empty", "library-empty"),
    ("nothing", "home-no-libraries"),
    ("failed", "home-source-fails"),
];

/// How a run differs from the plain one: its name, right to left, and how large the text is.
const RUNS: [(&str, bool, f32); 4] =
    [("plain", false, 1.0), ("rtl", true, 1.0), ("large", false, 2.0), ("large-rtl", true, 2.0)];

fn listed(variable: &str) -> Option<Vec<String>> {
    let said = std::env::var(variable).ok().filter(|said| !said.is_empty())?;
    Some(said.split(',').map(|one| one.trim().to_owned()).collect())
}

fn wanted(list: Option<&Vec<String>>, name: &str) -> bool {
    list.is_none_or(|list| list.iter().any(|one| one == name))
}

/// The server's name in the owner's colours: the text colour, a colour of its own, the accent and a gradient.
fn server() -> ServerName {
    let part = |text: &str, kind: &str, hex: &str, stops: &[&str]| NamePart {
        text: text.to_owned(),
        color: Some(NameColour {
            kind: kind.to_owned(),
            hex: hex.to_owned(),
            stops: stops.iter().map(|stop| (*stop).to_owned()).collect(),
            ..NameColour::default()
        }),
        bold: kind == "static",
        ..NamePart::default()
    };
    ServerName {
        name: "Test server".into(),
        parts: vec![
            part("Test ", "fg", "", &[]),
            part("se", "static", witty_mock_server::NAME_COLOUR, &[]),
            part("r", "accent", "", &[]),
            part("ver", "gradient", "", &witty_mock_server::NAME_GRADIENT),
        ],
        ..ServerName::default()
    }
}

/// The page a look's server answers for a window: a golden case, asked for in this look on this device.
fn document(case: &str, look: &str, form: &str, size: (f32, f32)) -> Option<witty_screens::Document> {
    let home = match form {
        "tv" => "tv",
        "phone" => "phone",
        _ => "desktop",
    };
    let id = case.replace("{look}", look).replace("{form}", home);
    let mut case: Case = serde_json::from_str(witty_screens_assets::case(&id)?).ok()?;
    let request = &mut case.input.request;
    request.experience = look.to_owned();
    request.form_factor = form.to_owned();
    request.viewport = format!("{}x{}", size.0 as u32, size.1 as u32);
    request.device_class = if form == "tv" { "hd".into() } else { String::new() };
    // A server greets on Home, with the way to something to watch together in the greeting's line, as here.
    if id.starts_with("exp-") {
        let line = serde_json::json!({"id": "greeting", "component": "Stack",
        "props": {"direction": "row", "gap": "l", "align": "center", "wrap": true},
        "children": [
            {"id": "greeting-text", "component": "Text",
                "props": {"text": "{greeting}, {user}", "role": "pageTitle"}},
            {"id": "what-to-watch", "component": "Button", "props": {"label": "What shall we watch?",
                "icon": "users", "variant": "secondary", "to": "/page/pick"}},
        ]});
        let sections = &mut case.input.page.sections;
        let at = sections.iter().position(|section| section.id == "hero").map_or(0, |at| at + 1);
        sections.insert(at, serde_json::from_value(line).ok()?);
    }
    let document = serde_json::to_vec(&case.input.run().ok()?.document?).ok()?;
    // The page as the server sent it, for whoever wonders why it is drawn as it is.
    if let Some(folder) = std::env::var_os("WITTY_PAGES_JSON") {
        let name = format!("{id}-{look}-{form}.json");
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::write(Path::new(&folder).join(name), &document).ok()?;
    }
    parse(&document).ok()
}

/// A made-up picture for an address: two colours of its own across it and a few rounds, so that a poster, a backdrop
/// and a face can be told apart and no two are alike.
fn picture(url: &str, wide: bool) -> Arc<Pixmap> {
    let mut seed = url
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 24) as u8
    };
    let (width, height) = if wide { (320_u32, 180_u32) } else { (160, 240) };
    let (from, to) = ([next(), next(), next()], [next() / 2, next() / 2, next() / 2]);
    let rounds: Vec<(f32, f32, f32, [u8; 3])> = (0..4)
        .map(|_| {
            let place = |part: u8, side: u32| f32::from(part) / 255.0 * side as f32;
            (place(next(), width), place(next(), height), 12.0 + f32::from(next()) / 6.0, [next(), next(), next()])
        })
        .collect();
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let along = (x as f32 / width as f32 + y as f32 / height as f32) / 2.0;
            let mut colour: [f32; 3] =
                std::array::from_fn(|at| f32::from(from[at]) + (f32::from(to[at]) - f32::from(from[at])) * along);
            for (cx, cy, r, tint) in &rounds {
                if (x as f32 - cx).hypot(y as f32 - cy) < *r {
                    colour = std::array::from_fn(|at| (colour[at] + f32::from(tint[at])) / 2.0);
                }
            }
            rgba.extend([colour[0] as u8, colour[1] as u8, colour[2] as u8, 255]);
        }
    }
    Pictures::from_rgba(width, height, &rgba).expect("a picture of the size it says")
}

/// A picture for everything in a scene that shows one.
fn pictures(scene: &Scene, into: &mut Pictures) {
    for node in &scene.nodes {
        if let Paint::Image { url, .. } = &node.paint
            && !into.contains(url)
            && !url.is_empty()
        {
            into.insert(url.clone(), picture(url, node.rect.w > node.rect.h));
        }
    }
}

struct Drawn {
    scene: Scene,
    theme: Theme,
}

/// A page in its look's frame, as the app puts the two together.
fn draw(
    look: &str,
    theme: &str,
    page: &str,
    (_, form, size, _): Size,
    (rtl, large): (bool, f32),
    text: &mut Text,
    name: ServerName,
) -> Option<Drawn> {
    let (_, case) = PAGES.iter().find(|(name, _)| *name == page)?;
    let theme = Theme::named(theme)?;
    let document = document(case, look, form, size)?;
    let menu = parse_menu(&witty_mock_server::menu(form, look)?).ok()?;
    // What is pressed on a phone is at least as large as a finger needs.
    let min_target = if form == "phone" { 48.0 } else { 0.0 };
    let space = Space { size, right_to_left: rtl, text_scale: large, min_target, ..Space::default() };
    let mut chrome = Chrome::new(menu, name, &space, &theme, text);
    let around = chrome.as_ref().map_or_else(|| space.clone(), |chrome| chrome.page_space(&document));
    let mut sheet = Page::new(document, around.clone(), &theme, text);
    let mut scene = sheet.scene(&around, None, text);
    if let Some(chrome) = &mut chrome {
        chrome.show(sheet.document(), false);
        chrome.set_dock(sheet.dock_height());
        if let Some((width, height)) = sheet.side_dock()
            && let Some(at) = chrome.dock_at(sheet.document(), width, height)
        {
            sheet.place_side_dock(&mut scene, at);
        }
        if chrome.wants_clock() {
            chrome.set_clock("19:30");
        }
        // With its menu open and the list under More beside it, for whoever wants to see that.
        if std::env::var_os("WITTY_OPEN").is_some() {
            chrome.toggle_rail();
            chrome.paint(&mut scene.clone(), None, text);
            _ = (0..60).find(|stop| {
                chrome.pick(*stop);
                chrome.list_open()
            });
        }
        chrome.paint(&mut scene, None, text);
    }
    Some(Drawn { scene, theme })
}

fn pixels(drawn: &Drawn, scale: f32, text: &mut Text) -> Pixmap {
    let mut all = Pictures::default();
    pictures(&drawn.scene, &mut all);
    let marks = Marks { focused: drawn.scene.default_focus, ..Marks::default() };
    render(&drawn.scene, scale, marks, text, &all, None, &Views::default())
}

/// Pictures side by side, each made narrower than `cell`, on the page's colour.
fn sheet(shots: &[Pixmap], cell: u16, columns: usize, ground: [u8; 4]) -> Pixmap {
    const GAP: u16 = 8;
    let small: Vec<(u16, u16, u16)> = shots
        .iter()
        .map(|shot| {
            let by = shot.width().div_ceil(cell).max(1);
            (shot.width() / by, shot.height() / by, by)
        })
        .collect();
    let rows = shots.len().div_ceil(columns);
    let tall = small.iter().map(|(_, h, _)| *h).max().unwrap_or(1);
    let (width, height) = ((cell + GAP) * columns as u16 + GAP, (tall + GAP) * rows as u16 + GAP);
    let mut out = Pixmap::new(width, height);
    for pixel in out.data_as_u8_slice_mut().as_chunks_mut::<4>().0 {
        *pixel = ground;
    }
    for (at, (shot, (w, h, by))) in shots.iter().zip(&small).enumerate() {
        let (left, top) = (GAP + (cell + GAP) * (at % columns) as u16, GAP + (tall + GAP) * (at / columns) as u16);
        let from = shot.data_as_u8_slice();
        let stride = usize::from(shot.width()) * 4;
        for y in 0..*h {
            for x in 0..*w {
                // The mean of the pixels it stands for.
                let mut sum = [0_u32; 4];
                for dy in 0..*by {
                    for dx in 0..*by {
                        let source = usize::from(y * by + dy) * stride + usize::from(x * by + dx) * 4;
                        for (part, value) in sum.iter_mut().zip(&from[source..source + 4]) {
                            *part += u32::from(*value);
                        }
                    }
                }
                let count = u32::from(*by) * u32::from(*by);
                let to = (usize::from(top + y) * usize::from(width) + usize::from(left + x)) * 4;
                for (part, value) in out.data_as_u8_slice_mut()[to..to + 4].iter_mut().zip(sum) {
                    *part = (value / count) as u8;
                }
            }
        }
    }
    out
}

fn write(folder: &Path, name: &str, pixels: Pixmap) {
    std::fs::create_dir_all(folder).expect("the folder for pictures");
    std::fs::write(folder.join(format!("{name}.png")), pixels.into_png().expect("a PNG"))
        .expect("a picture is written");
}

fn own_theme(look: &str) -> String {
    catalogue::experience(look)
        .map(|look| look.theme.clone())
        .filter(|theme| !theme.is_empty())
        .unwrap_or_else(|| themes::DEFAULT_THEME.into())
}

#[test]
fn every_look_draws_every_page_at_every_size() {
    let folder = std::env::var_os("WITTY_SNAPSHOTS").map(std::path::PathBuf::from);
    let (looks, sizes, pages, runs) =
        (listed("WITTY_LOOKS"), listed("WITTY_SIZES"), listed("WITTY_PAGES"), listed("WITTY_RUNS"));
    let mut text = Text::default();
    for look in LOOKS.iter().filter(|look| wanted(looks.as_ref(), look)) {
        let theme = own_theme(look);
        for size in SIZES.iter().filter(|size| wanted(sizes.as_ref(), size.0)) {
            for (run, rtl, large) in
                RUNS.iter().filter(|run| wanted(runs.as_ref().or(Some(&vec!["plain".to_owned()])), run.0))
            {
                let mut shots = Vec::new();
                let mut ground = [0, 0, 0, 255];
                for (page, _) in PAGES.iter().filter(|page| wanted(pages.as_ref(), page.0)) {
                    let what = format!("{look} {} {page} {run}", size.0);
                    let drawn = draw(look, &theme, page, *size, (*rtl, *large), &mut text, server())
                        .unwrap_or_else(|| panic!("{what} isn't drawn"));
                    assert!(drawn.scene.nodes.len() > 8, "{what} has only {} nodes", drawn.scene.nodes.len());
                    // A page that is only words to read has nowhere for focus to go but the menu.
                    assert!(drawn.scene.nodes.iter().any(|node| node.focus.is_some()), "{what} has nothing to focus");
                    let Some(folder) = &folder else { continue };
                    let [r, g, b, _] = drawn.theme.colour("bg2").parts();
                    ground = [r, g, b, 255];
                    let shot = pixels(&drawn, size.3, &mut text);
                    let name =
                        format!("{page}-{}{}", size.0, if *run == "plain" { String::new() } else { format!("-{run}") });
                    let copy = shot.clone();
                    write(&folder.join(look), &name, shot);
                    shots.push(copy);
                }
                if let Some(folder) = &folder
                    && shots.len() > 1
                {
                    let (cell, columns) = if size.0 == "phone" {
                        (393, 6)
                    } else if size.0 == "tablet" {
                        (410, 6)
                    } else {
                        (720, 3)
                    };
                    let name = format!(
                        "sheet-{look}-{}{}",
                        size.0,
                        if *run == "plain" { String::new() } else { format!("-{run}") }
                    );
                    write(&folder.join("sheets"), &name, sheet(&shots, cell, columns, ground));
                }
            }
        }
        // Without a folder, one look is enough to know the pages lay out.
        if folder.is_none() {
            break;
        }
    }
}

/// Every theme once in Lumen and once in Classic, at a computer's size and a phone's.
#[test]
fn every_theme_draws_in_two_looks() {
    let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS").map(std::path::PathBuf::from) else { return };
    if listed("WITTY_THEMES").is_none() {
        return;
    }
    let mut text = Text::default();
    for look in ["lumen", "classic"] {
        for size in [SIZES[2], SIZES[0]] {
            let mut shots = Vec::new();
            for theme in themes::built_in_ids() {
                for page in ["home", "movie"] {
                    let drawn = draw(look, theme, page, size, (false, 1.0), &mut text, server())
                        .unwrap_or_else(|| panic!("{look} in {theme}"));
                    let shot = pixels(&drawn, size.3, &mut text);
                    let copy = shot.clone();
                    write(&folder.join("themes"), &format!("{look}-{theme}-{page}-{}", size.0), shot);
                    shots.push(copy);
                }
            }
            let (cell, columns) = if size.0 == "phone" { (393, 6) } else { (720, 2) };
            write(
                &folder.join("sheets"),
                &format!("themes-{look}-{}", size.0),
                sheet(&shots, cell, columns, [24, 24, 24, 255]),
            );
        }
    }
}

/// A made-up long name in four colours: the text colour, one of its own, the accent and a gradient.
fn long_name() -> ServerName {
    let mut name = server();
    name.name = "The Long Harbour House Media".to_owned();
    for (part, text) in name.parts.iter_mut().zip(["The ", "Long ", "Harbour ", "House Media"]) {
        part.text = text.to_owned();
    }
    name
}

const NAME_SIZES: [Size; 6] = [
    ("phone", "phone", (390.0, 844.0), 1.0),
    ("tablet", "tablet", (820.0, 1180.0), 1.0),
    ("computer", "desktop", (1280.0, 800.0), 1.0),
    ("wide", "desktop", (1920.0, 1080.0), 1.0),
    ("tv", "tv", (1920.0, 1080.0), 1.0),
    ("tv-small", "tv", (1280.0, 720.0), 1.0),
];

/// Lays one frame out and checks every place the name is drawn in it.
fn check_name(look: &str, (_, form, size, _): Size, large: f32, open: bool, text: &mut Text) -> Result<(), String> {
    let theme = Theme::named(&own_theme(look)).ok_or("no theme")?;
    let menu = parse_menu(&witty_mock_server::menu(form, look).ok_or("no menu")?)?;
    let shell = menu.shell.clone().ok_or("no shell")?;
    let window = Window { text_scale: large, ..Window::new(size.0, size.1) };
    let server = long_name();
    let frame = Frame::new(&menu, &shell, &window, &theme, &server, &mut Measure(text));
    let state = FrameState { open, scrolled: true, ..FrameState::default() };
    let scene = frame.scene(&state, None, &mut Measure(text));
    // Each letter of the name with its colour, spaces left out: they are what a line's end drops.
    let want: Vec<(char, NameHue)> = server
        .runs(&theme)
        .iter()
        .flat_map(|run| run.text.chars().filter(|c| *c != ' ').map(|c| (c, run.colour)))
        .collect();
    let (mut at, mut places) = (0, 0);
    let mut shown = String::new();
    for piece in scene.pieces.iter().filter(|p| p.node == "frame.brand" || p.node == "frame.statusBar") {
        let Drawing::Text { text: said, style, colour, .. } = &piece.paint else { continue };
        if said == "T" {
            continue;
        }
        let r = piece.rect;
        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > size.0 + 0.5 || r.y + r.h > size.1 + 0.5 {
            return Err(format!("{said:?} is off the screen at {r:?}"));
        }
        // Measured a hundred times as large, so the measure's rounding up to whole points doesn't count.
        let large_style =
            witty_screens::scene::TextStyle { size: style.size * 100.0, line: style.line * 100.0, ..*style };
        let wide = Measure(text).measure(said.trim_end(), &large_style, f32::INFINITY, 1).width / 100.0;
        if wide > r.w + 0.05 {
            return Err(format!("{said:?} is {wide} wide in {}: whoever draws it cuts it", r.w));
        }
        shown.push_str(said);
        shown.push(' ');
        for c in said.chars().filter(|c| *c != ' ') {
            let Some(&(expected, hue)) = want.get(at) else { return Err(format!("more than the name: {shown:?}")) };
            if c != expected {
                return Err(format!("{c:?} where {expected:?} belongs: {shown:?}"));
            }
            let coloured = match hue {
                NameHue::Own(own) => *colour == own,
                other => *colour == other.colour(&theme),
            };
            if !coloured {
                return Err(format!("{c:?} isn't in its colour in {shown:?}"));
            }
            at += 1;
        }
        if at == want.len() {
            (at, places, shown) = (0, places + 1, String::new());
        }
    }
    if at != 0 {
        return Err(format!("only {shown:?} is shown"));
    }
    if places == 0 {
        return Err("the name isn't there".to_owned());
    }
    Ok(())
}

/// The owner's rule: the server's name is whole and coloured in every look and on every size, and is
/// never cut: in too small a room it is drawn smaller.
#[test]
fn the_servers_name_is_whole_in_every_look() {
    let mut text = Text::default();
    let mut wrong = Vec::new();
    for (face, faces, scales) in [
        ("plain", Typefaces::default(), &[1.0_f32, 2.0][..]),
        (
            "serif",
            Typefaces { display: vec!["serif".into()], body: vec!["serif".into()], ..Typefaces::default() },
            &[1.0, 2.0][..],
        ),
    ] {
        text.wear(&faces);
        for look in LOOKS {
            for size in NAME_SIZES {
                for &large in scales {
                    for open in [false, true] {
                        let what = format!("{look} {} {large} {face}{}", size.0, if open { " open" } else { "" });
                        if let Err(why) = check_name(look, size, large, open, &mut text) {
                            wrong.push(format!("{what}: {why}"));
                        }
                    }
                }
            }
        }
    }
    // Also in a window narrower than any device's.
    text.wear(&Typefaces::default());
    for look in LOOKS {
        if let Err(why) = check_name(look, ("narrow", "phone", (240.0, 600.0), 1.0), 2.0, false, &mut text) {
            wrong.push(format!("{look} narrow: {why}"));
        }
    }
    // A television's keys stand on the theme's ground, and are read on it.
    for theme in themes::built_in_ids() {
        let t = Theme::named(theme).expect("a theme");
        let [bg, fg, fg2]: [Colour; 3] = ["bg", "fg", "fg2"].map(|c| t.colour(c));
        if fg.contrast(bg) < 4.5 || fg2.contrast(bg) < 4.5 {
            wrong.push(format!("{theme}: a television's keys can't be read on the ground"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// The top of every look's Home with the long name, a sheet for each size and text size.
#[test]
fn pictures_of_the_servers_name() {
    let Some(folder) = std::env::var_os("WITTY_NAME_PICS").map(std::path::PathBuf::from) else { return };
    let mut text = Text::default();
    for size in NAME_SIZES {
        for large in [1.0_f32, 2.0] {
            let mut tops = Vec::new();
            for look in LOOKS {
                let Some(drawn) = draw(look, &own_theme(look), "home", size, (false, large), &mut text, long_name())
                else {
                    panic!("{look} {} isn't drawn", size.0)
                };
                let shot = pixels(&drawn, 1.0, &mut text);
                write(&folder.join(look), &format!("home-{}-{large}", size.0), shot.clone());
                tops.push(top(&shot, (170.0 * large) as u16));
            }
            let (cell, columns) = match size.0 {
                "phone" => (390, 5),
                "tablet" => (820, 2),
                "computer" => (640, 2),
                _ => (960, 2),
            };
            write(&folder, &format!("sheet-{}-{large}", size.0), sheet(&tops, cell, columns, [255, 0, 255, 255]));
        }
    }
}

/// On a television Home shows its whole first row, its cards' titles too, over the line of keys: also on a low one and
/// with letters twice as large. The way to something to watch together is still there, and covers no other button.
#[test]
fn a_televisions_home_shows_the_titles_of_its_first_row() {
    let mut text = Text::default();
    let mut wrong = Vec::new();
    for look in ["lumen", "rail", "paper", "aero", "marquee"].iter().filter(|look| LOOKS.contains(look)) {
        for size in SIZES.iter().filter(|size| size.1 == "tv" && size.0 != "tv-small") {
            for large in [1.0, 2.0] {
                let what = format!("{look} {} {large}", size.0);
                let drawn = draw(look, &own_theme(look), "home", *size, (false, large), &mut text, server()).unwrap();
                let said = |words: &str| {
                    let is =
                        |node: &&witty_scene::Node| matches!(&node.paint, Paint::Text { text, .. } if text == words);
                    drawn.scene.nodes.iter().find(is).map(|node| node.rect)
                };
                if said("Good evening, Sam").is_some() {
                    wrong.push(format!("{what}: the greeting takes the row's room"));
                }
                let (Some(title), Some(keys)) = (said("Movie 3"), said("Select")) else { continue };
                if title.y + title.h > keys.y {
                    wrong.push(format!("{what}: a title at {title:?}, the keys at {keys:?}"));
                }
                let Some(ask) = said("What shall we watch?") else {
                    wrong.push(format!("{what}: a button is missing"));
                    continue;
                };
                // Not every look's spotlight has buttons of its own.
                let Some(info) = said("More info") else { continue };
                if ask.y < info.y + info.h && info.y < ask.y + ask.h && ask.x < info.x + info.w {
                    wrong.push(format!("{what}: {ask:?} over {info:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The first rows of a picture.
fn top(shot: &Pixmap, rows: u16) -> Pixmap {
    let mut out = Pixmap::new(shot.width(), rows.min(shot.height()));
    let n = out.data_as_u8_slice().len();
    out.data_as_u8_slice_mut().copy_from_slice(&shot.data_as_u8_slice()[..n]);
    out
}

/// A name in two colours of its own, bold and plain.
fn name_of(first: &str, last: &str) -> ServerName {
    let part = |text: &str, bold: bool, hex: &str| NamePart {
        text: text.to_owned(),
        bold,
        color: Some(NameColour { kind: "static".to_owned(), hex: hex.to_owned(), ..NameColour::default() }),
        ..NamePart::default()
    };
    let parts = vec![part(first, true, "#e03131"), part(last, false, "#2f9e44")];
    ServerName { name: format!("{first}{last}"), parts, ..ServerName::default() }
}

/// How a name is drawn in one place of a frame: the colours of its letters, how large it is, and what cuts it.
#[derive(Default)]
struct Shown {
    letters: Vec<(char, Colour)>,
    size: f32,
    wrong: String,
}

/// The owner's rule for a bar: the name is whole and in its colours, whatever the look, the window and the letters.
/// The menu gives way: beside a name that had to be made smaller stand only Home, Search and More, as icons.
#[test]
fn a_long_name_is_whole_and_the_menu_gives_way() {
    let mut text = Text::default();
    let names = [
        name_of("WittyMedia", "Server"),
        name_of("The Long Harbour House ", "of Quiet Lanterns"),
        name_of("Thelongharbourhouse", "ofquietlanternsandtide"),
    ];
    let sizes = [
        ("tv", (1280.0, 720.0)),
        ("tv", (1024.0, 576.0)),
        ("tv", (1920.0, 1080.0)),
        ("desktop", (1280.0, 720.0)),
        ("desktop", (1024.0, 700.0)),
        ("tablet", (1024.0, 768.0)),
        ("headset", (1280.0, 720.0)),
        ("phone", (390.0, 844.0)),
    ];
    let mut wrong = Vec::new();
    for look in LOOKS {
        let theme = Theme::named(&own_theme(look)).unwrap();
        for (form, (width, height)) in sizes {
            let menu = parse_menu(&witty_mock_server::menu(form, look).unwrap()).unwrap();
            let shell = menu.shell.clone().unwrap();
            for (at, server) in names.iter().enumerate() {
                let runs = [1.0, 1.15, 1.3, 1.5, 2.0].into_iter().flat_map(|scale| [(scale, false), (scale, true)]);
                for (text_scale, right_to_left) in runs {
                    let window = Window { text_scale, right_to_left, ..Window::new(width, height) };
                    let frame = Frame::new(&menu, &shell, &window, &theme, server, &mut Measure(&mut text));
                    let scene =
                        frame.scene(&FrameState { open: true, ..FrameState::default() }, None, &mut Measure(&mut text));
                    let mut shown = Shown::default();
                    for piece in scene.pieces.iter().filter(|piece| piece.node == "frame.brand") {
                        let Drawing::Text { text: said, style, colour, .. } = &piece.paint else { continue };
                        // The badge has one letter.
                        if said.chars().count() == 1 && shown.letters.is_empty() {
                            continue;
                        }
                        let r = piece.rect;
                        let exact = witty_screens::scene::TextStyle {
                            size: style.size * 100.0,
                            line: style.line * 100.0,
                            ..*style
                        };
                        let wide = Measure(&mut text).measure(said.trim_end(), &exact, f32::INFINITY, 1).width / 100.0;
                        if wide > r.w + 0.05 {
                            shown.wrong = format!("{said:?} is {wide} wide in {}", r.w);
                        }
                        if r.x < -0.5 || r.y < -0.5 || r.x + r.w > width + 0.5 || r.y + r.h > height + 0.5 {
                            shown.wrong = format!("{said:?} is off the screen");
                        }
                        shown.letters.extend(said.chars().filter(|c| *c != ' ').map(|c| (c, *colour)));
                        shown.size = style.size;
                    }
                    let want: Vec<(char, Colour)> = server
                        .runs(&theme)
                        .iter()
                        .flat_map(|run| run.text.chars().filter(|c| *c != ' ').map(|c| (c, run.colour.colour(&theme))))
                        .collect();
                    if shown.wrong.is_empty() && shown.letters != want {
                        shown.wrong = format!("drawn as {:?}", shown.letters.iter().map(|l| l.0).collect::<String>());
                    }
                    let brand = scene.stops.iter().find(|stop| stop.node == "frame.brand").map(|stop| stop.rect);
                    let brand = brand.or_else(|| scene.access.iter().find(|a| a.node == "frame.brand").map(|a| a.rect));
                    let beside: Vec<&str> = scene
                        .stops
                        .iter()
                        .filter(|stop| stop.node != "frame.brand" && stop.focus.is_some_and(|f| f.group == "frame.nav"))
                        .filter(|stop| {
                            brand.is_some_and(|b| stop.rect.y < b.y + b.h && b.y < stop.rect.y + stop.rect.h)
                        })
                        // Home and Search always stay; as icons they take no more than they must.
                        .filter(|stop| !(matches!(stop.node, "home" | "search") && stop.rect.w <= stop.rect.h * 1.25))
                        .map(|stop| stop.node)
                        .collect();
                    if let Some(b) = brand {
                        for stop in
                            scene.stops.iter().filter(|stop| stop.node != "frame.brand" && stop.scroller.is_none())
                        {
                            let r = stop.rect;
                            if r.x + 0.5 < b.x + b.w
                                && b.x + 0.5 < r.x + r.w
                                && r.y + 0.5 < b.y + b.h
                                && b.y + 0.5 < r.y + r.h
                            {
                                shown.wrong = format!("under {}", stop.node);
                            }
                        }
                    }
                    let short = name_of("Mo", "on");
                    let usual = Frame::new(&menu, &shell, &window, &theme, &short, &mut Measure(&mut text));
                    let usual = usual.scene(&FrameState::default(), None, &mut Measure(&mut text));
                    let whole = usual.pieces.iter().find_map(|piece| match &piece.paint {
                        Drawing::Text { text: said, style, .. } if said == "Mo" => Some(style.size),
                        _ => None,
                    });
                    let whole = whole.unwrap_or(0.0);
                    if shown.wrong.is_empty()
                        && shown.size + 0.01 < whole
                        && beside.iter().any(|node| *node != "frame.more")
                    {
                        shown.wrong = format!("{} of {whole}, beside {beside:?}", shown.size);
                    }
                    // Nothing in the frame as it stands lies over something else in it.
                    let closed = frame.scene(&FrameState::default(), None, &mut Measure(&mut text));
                    for (k, a) in closed.stops.iter().enumerate() {
                        for b in closed.stops[k + 1..].iter().filter(|b| a.scroller == b.scroller) {
                            let (r, b, other) = (a.rect, b.rect, b.node);
                            if r.x + 0.5 < b.x + b.w
                                && b.x + 0.5 < r.x + r.w
                                && r.y + 0.5 < b.y + b.h
                                && b.y + 0.5 < r.y + r.h
                            {
                                shown.wrong = format!("{} lies over {other}", a.node);
                            }
                        }
                    }
                    if !shown.wrong.is_empty() {
                        wrong.push(format!(
                            "{look} {form} {width} name {at} text {text_scale}{}: {}",
                            if right_to_left { " rtl" } else { "" },
                            shown.wrong
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}
