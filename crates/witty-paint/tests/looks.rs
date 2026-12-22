//! Every look at every size, drawn in memory from WittyScreens' made-up pages: what the design pass looks at.
//!
//! It draws only when `WITTY_SNAPSHOTS` names a folder: one picture per look, size and page, and a sheet per look and
//! size with all its pages. `WITTY_LOOKS`, `WITTY_SIZES`, `WITTY_PAGES` and `WITTY_RUNS` (lists with commas) keep it
//! to some of them. Without the folder it lays out a few and checks that they have something to focus.

use std::path::Path;
use std::sync::Arc;

use witty_page::{Chrome, Page, Space, parse, parse_menu};
use witty_paint::{Marks, Pictures, Pixmap, Text, Views, render};
use witty_scene::{Paint, Scene};
use witty_screens::canned::Case;
use witty_screens::scene::Theme;
use witty_screens::{NameColour, NamePart, ServerName, catalogue, themes};

/// A size: its name, the device the server lays out for, the window, and pixels per point of the picture.
type Size = (&'static str, &'static str, (f32, f32), f32);

const SIZES: [Size; 5] = [
    ("phone", "phone", (393.0, 852.0), 2.0),
    ("tablet", "tablet", (820.0, 1180.0), 1.0),
    ("desktop", "desktop", (1440.0, 900.0), 1.0),
    ("wide", "desktop", (1920.0, 1080.0), 1.0),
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
const PAGES: [(&str, &str); 11] = [
    ("home", "exp-{look}-{form}"),
    ("library", "library-films-desktop"),
    ("grid", "library-films-filtered"),
    ("list", "library-films-as-a-list"),
    ("movie", "detail-film-credits"),
    ("show", "detail-show"),
    ("album", "detail-album"),
    ("search", "search-results"),
    ("empty", "library-empty"),
    ("nothing", "home-no-libraries"),
    ("failed", "home-source-fails"),
];

/// How a run differs from the plain one: its name, right to left, and how large the text is.
const RUNS: [(&str, bool, f32); 3] = [("plain", false, 1.0), ("rtl", true, 1.0), ("large", false, 2.0)];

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
) -> Option<Drawn> {
    let (_, case) = PAGES.iter().find(|(name, _)| *name == page)?;
    let theme = Theme::named(theme)?;
    let document = document(case, look, form, size)?;
    let menu = parse_menu(&witty_mock_server::menu(form, look)?).ok()?;
    let space = Space { size, right_to_left: rtl, text_scale: large, ..Space::default() };
    let mut chrome = Chrome::new(menu, server(), &space, &theme, text);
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
                    let drawn = draw(look, &theme, page, *size, (*rtl, *large), &mut text)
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
                    let copy = Pixmap::from_parts(shot.data().to_vec(), shot.width(), shot.height());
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
                    let drawn = draw(look, theme, page, size, (false, 1.0), &mut text)
                        .unwrap_or_else(|| panic!("{look} in {theme}"));
                    let shot = pixels(&drawn, size.3, &mut text);
                    let copy = Pixmap::from_parts(shot.data().to_vec(), shot.width(), shot.height());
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
