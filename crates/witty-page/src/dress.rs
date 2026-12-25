//! What WittyScreens draws, brought to the web app's look, the one place for it: the web's CSS is the reference for
//! the page's margins, the shape and fill of buttons, the focus ring on a television and the keys in the hint bar.

use std::borrow::Cow;

use witty_screens::{Document, Held, Node, PropsExt, scene as screens};

use crate::{Space, controls, window};

/// The web's `--gutter: clamp(16px, 3vw, 40px)`, and the widest its column gets (`--page-max`).
const GUTTER: (f32, f32, f32) = (16.0, 0.03, 40.0);
const PAGE_MAX: f32 = 1600.0;
/// `--r-full`.
const PILL: f32 = 999.0;
/// `.btn[disabled] { opacity: .45 }`.
const DISABLED: f32 = 0.45;
/// `--control-h`, and what WittyScreens gives a button under a pointer.
const CONTROL: f32 = 40.0;
const SCREENS_CONTROL: f32 = 36.0;
/// `.btn { font-weight: 600 }`.
const LABEL: u16 = 600;
/// `--r-lg` in the house theme, for a television's slideshow.
const LARGE_CORNER: f32 = 1.4;
/// The slideshow's shade: `.hero .shade` is the page's colour, this strong at the side reading starts and gone at this
/// part of the width.
const SHADE: (f32, f32) = (0.94, 0.82);

pub(crate) fn tv(document: &Document) -> bool {
    document.layout.as_ref().is_some_and(|layout| layout.form_factor == "tv")
}

/// The window a page is laid out in, with the web's side margins. A television keeps the profile's safe area.
pub(crate) fn page_window(space: &Space, document: &Document) -> screens::Window {
    let mut window = window(space);
    let layout = document.layout.as_ref();
    if tv(document) || in_world(document) || layout.is_some_and(|layout| layout.safe_area.left > 0) {
        return window;
    }
    let (least, share, most) = GUTTER;
    let free = space.size.0 - space.insets.left - space.insets.right;
    let gutter = (space.size.0 * share).clamp(least, most).max((free - PAGE_MAX) / 2.0);
    // WittyScreens adds its own middle step of space inside what is covered.
    let own = layout.map_or(least, |layout| layout.space("m") as f32);
    let more = (gutter - own).max(0.0);
    window.insets[1] += more;
    window.insets[3] += more;
    window
}

/// The theme as the web has it on a television: every button a pill, and a ring 4 wide, 4 out, in the text's colour.
pub(crate) fn theme(theme: &screens::Theme, tv: bool) -> screens::Theme {
    if !tv {
        return theme.clone();
    }
    let mut theme = theme.with(&[("focus".to_owned(), theme.colour("fg").to_string())].into());
    for (part, points) in [("button", PILL), ("focusWidth", 4.0), ("focusOffset", 4.0)] {
        theme.shape.insert(part.to_owned(), points);
    }
    theme
}

/// The theme a page is in: in a module's world that world's, else the app's.
pub(crate) fn scoped<'t>(theme: &'t screens::Theme, document: &Document) -> Cow<'t, screens::Theme> {
    match document.theme.as_ref().filter(|scope| scope.world.is_some()) {
        Some(scope) => Cow::Owned(theme.scoped(scope)),
        None => Cow::Borrowed(theme),
    }
}

/// [`theme`] for a document. A world's corners and ring are its own.
pub(crate) fn theme_of(from: &screens::Theme, document: &Document) -> screens::Theme {
    match scoped(from, document) {
        Cow::Owned(own) => own,
        Cow::Borrowed(from) => theme(from, tv(document)),
    }
}

/// Whether a page is drawn in the frame of a module's world.
pub(crate) fn in_world(document: &Document) -> bool {
    let shell = document.layout.as_ref().and_then(|layout| layout.shell.as_ref());
    shell.is_some_and(|shell| shell.world.is_some())
}

fn taller_by(at: screens::Rect, by: f32) -> screens::Rect {
    screens::Rect { y: at.y - by, h: at.h + by * 2.0, ..at }
}

/// Whether a button's icon is at its right: a language read from the right.
fn rtl_of(scene: &screens::Scene<'_>, id: &str, part: &str, at: screens::Rect) -> bool {
    scene.pieces.iter().any(|piece| {
        (piece.node, piece.part) == (id, part)
            && matches!(piece.paint, screens::Paint::Icon { .. })
            && piece.rect.y >= at.y
            && piece.rect.y < at.y + at.h
            && piece.rect.x + piece.rect.w / 2.0 > at.x + at.w / 2.0
    })
}

fn with_alpha(colour: screens::Colour, part: f32) -> screens::Colour {
    screens::Colour(colour.0 & !255 | (255.0 * part).round() as u32)
}

/// Everything a page's scene is dressed with, in the order it matters.
pub(crate) fn page<'d>(
    scene: &mut screens::Scene<'d>,
    document: &'d Document,
    theme: &screens::Theme,
    window: &screens::Window,
    measure: &mut dyn screens::TextMeasure,
) {
    buttons(scene, document, theme, measure);
    chips(scene, document, theme);
    headings(scene, document, window, measure);
    slideshow(scene, document, theme, window);
}

/// Chips as `.chip`: pills with a strong hairline and no fill. The one that is chosen keeps its own colours.
fn chips<'d>(scene: &mut screens::Scene<'d>, document: &'d Document, theme: &screens::Theme) {
    let theme = document.theme.as_ref().map_or_else(|| theme.clone(), |scope| theme.with(&scope.tokens));
    // The cards of a row of chips.
    fn chip_cards<'n>(node: &'n Node, into: &mut Vec<&'n str>) {
        if node.props.text("cardStyle") == "chip" {
            into.extend(node.children.iter().map(|card| card.id.as_str()));
        }
        for child in &node.children {
            chip_cards(child, into);
        }
    }
    let mut cards = Vec::new();
    chip_cards(&document.root, &mut cards);
    let found: Vec<(&str, &str, screens::Rect)> = scene
        .stops
        .iter()
        .filter(|stop| {
            cards.contains(&stop.node)
                || controls::find(&document.root, stop.node).is_some_and(|node| node.component == "FilterBar")
        })
        .map(|stop| (stop.node, stop.part, stop.rect))
        .collect();
    let (strong, none) = (theme.colour("borderStrong"), screens::Colour::default());
    for (id, part, at) in found {
        for piece in scene.pieces.iter_mut().filter(|piece| (piece.node, piece.part) == (id, part)) {
            let around = (at.x - piece.rect.x, piece.rect.w - at.w);
            let ring =
                piece.when == screens::When::Focused && around.0 > 0.0 && (around.1 - around.0 * 2.0).abs() < 0.5;
            let (ground, when) = (piece.rect == at, piece.when);
            if let screens::Paint::Box { fill, line, thick, corner } = &mut piece.paint
                && (ground || ring)
            {
                *corner = piece.rect.h / 2.0;
                // One with a fill of its own is the one chosen.
                let plain = *fill == none || *fill == theme.colour("bg2") || *fill == theme.colour("bg3");
                if ground && when == screens::When::Always && plain {
                    (*fill, *line, *thick) = (none, strong, 1.0);
                }
            }
        }
    }
}

/// A section's heading at the size the web has it: `.hub-head h2` is the `title` size, not `heading`. Only the
/// credits keep the larger one. The words stay on the line they had, so nothing below moves.
fn headings<'d>(
    scene: &mut screens::Scene<'d>,
    document: &'d Document,
    window: &screens::Window,
    measure: &mut dyn screens::TextMeasure,
) {
    let Some(layout) = &document.layout else { return };
    let size = |role: &str| layout.text.get(role).copied().unwrap_or(16) as f32 * window.text_scale;
    let (heading, title) = (size("heading"), size("title"));
    if title >= heading {
        return;
    }
    let said: Vec<(&str, screens::Rect)> = scene
        .access
        .iter()
        .filter(|said| said.role == "heading 2")
        .filter(|said| controls::find(&document.root, said.node).is_some_and(|node| node.component != "Credits"))
        .map(|said| (said.node, said.rect))
        .collect();
    for (node, at) in said {
        for piece in scene.pieces.iter_mut().filter(|piece| piece.node == node && piece.part.is_empty()) {
            if let screens::Paint::Text { text, style, lines, .. } = &mut piece.paint
                && (piece.rect.x, piece.rect.y) == (at.x, at.y)
                && style.size == heading
            {
                let line = (title * 1.2).round();
                (style.size, style.line) = (title, line);
                let lines = if *lines > 1 { measure.measure(text, style, piece.rect.w, *lines).lines } else { 1 };
                let high = line * lines as f32;
                piece.rect.y += piece.rect.h - high;
                piece.rect.h = high;
            }
        }
    }
}

/// The slideshow as `.hero` has it: shaded with the page's colour and not with black, its title in the text colour
/// and its facts quieter. On a television it stands inside the page's margins, below the menu, with large corners.
fn slideshow<'d>(
    scene: &mut screens::Scene<'d>,
    document: &'d Document,
    theme: &screens::Theme,
    window: &screens::Window,
) {
    let theme = document.theme.as_ref().map_or_else(|| theme.clone(), |scope| theme.with(&scope.tokens));
    let Some(layout) = &document.layout else { return };
    let far = tv(document);
    let size = |role: &str| layout.text.get(role).copied().unwrap_or(16) as f32 * window.text_scale;
    let (ground, scrim) = (theme.colour("bg"), theme.role("Hero", "scrim"));
    let (text, quiet) = (theme.colour("fg"), theme.colour("fg2"));
    let on_image = theme.role("Hero", "onImage");
    let rtl = window.right_to_left;
    let margin = layout.safe_area.left as f32;
    let corner = theme.shape.get("card").copied().unwrap_or(10.0) * LARGE_CORNER;
    for hero in
        document.root.children.iter().filter(|node| node.component == "Hero" && node.props.text("style") != "continue")
    {
        let id = hero.id.as_str();
        // The picture is as wide as the window.
        let Some(whole) = scene
            .pieces
            .iter()
            .find(|piece| {
                piece.node == id && piece.rect.w >= window.width && !matches!(piece.paint, screens::Paint::Text { .. })
            })
            .map(|piece| piece.rect)
        else {
            continue;
        };
        // On a television it starts below the menu, which it ran under.
        let top = if far && whole.y <= 0.0 { (window.insets[0] - whole.y).clamp(0.0, whole.h / 2.0) } else { 0.0 };
        for piece in scene.pieces.iter_mut().filter(|piece| piece.node == id) {
            let across = piece.rect.w >= window.width;
            match &mut piece.paint {
                screens::Paint::Fade { from, to, down, corner: round } => {
                    if *down {
                        // As strong as it was: on a phone two of these meet, and a step between them shows as a band.
                        *to = screens::Colour(ground.0 & !255 | to.0 & 255);
                    } else if *from == scrim {
                        *from = with_alpha(ground, SHADE.0);
                        let wide = piece.rect.w * SHADE.1;
                        if rtl {
                            piece.rect.x += piece.rect.w - wide;
                        }
                        piece.rect.w = wide;
                    }
                    // Two of these stand side by side, and rounded they would leave a notch where they meet. They are the
                    // page's own colour, so their outer corners aren't seen.
                    if far && margin > 0.0 {
                        *round = if *down { corner } else { 0.0 };
                    }
                }
                screens::Paint::Picture { corner: round, .. } | screens::Paint::Box { corner: round, .. }
                    if across && far =>
                {
                    *round = corner;
                }
                screens::Paint::Text { style, colour, .. } if *colour == on_image && piece.part.is_empty() => {
                    *colour =
                        if style.size == size("caption") || (far && style.size == size("body")) { quiet } else { text };
                }
                _ => {}
            }
            if far && margin > 0.0 {
                let end = whole.x + whole.w;
                if across || matches!(piece.paint, screens::Paint::Fade { .. }) {
                    // Inside the margins, and below the menu.
                    let (left, right) =
                        (piece.rect.x.max(whole.x + margin), (piece.rect.x + piece.rect.w).min(end - margin));
                    (piece.rect.x, piece.rect.w) = (left, (right - left).max(0.0));
                    let foot = piece.rect.y + piece.rect.h;
                    piece.rect.y = piece.rect.y.max(whole.y + top);
                    piece.rect.h = (foot - piece.rect.y).max(0.0);
                } else {
                    // Its words and buttons stand in from its edge, and its dots from the other.
                    let dot = piece.rect.w <= 8.0 && piece.rect.h == piece.rect.w;
                    piece.rect.x += if dot != rtl { -margin } else { margin };
                }
            }
        }
        if far && margin > 0.0 {
            let inward = if rtl { -margin } else { margin };
            for stop in scene.stops.iter_mut().filter(|stop| stop.node == id) {
                stop.rect.x += inward;
            }
            for said in scene.access.iter_mut().filter(|said| said.node == id && said.rect.w < window.width) {
                said.rect.x += inward;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Primary,
    Secondary,
    Ghost,
}

fn faded(colour: screens::Colour) -> screens::Colour {
    let alpha = (f32::from(colour.parts()[3]) * DISABLED).round() as u32;
    screens::Colour(colour.0 & !255 | alpha)
}

/// Buttons as `.btn` in the web's styles: a secondary one is filled grey with no line, lighter under the pointer; a
/// quiet one has a strong hairline; a title's page has pills; one that is off is faint. Chips aren't buttons.
pub(crate) fn buttons<'d>(
    scene: &mut screens::Scene<'d>,
    document: &'d Document,
    theme: &screens::Theme,
    measure: &mut dyn screens::TextMeasure,
) {
    let theme = document.theme.as_ref().map_or_else(|| theme.clone(), |scope| theme.with(&scope.tokens));
    let layout = document.layout.as_ref();
    // `--control-h` where there is a pointer: WittyScreens has 36.
    let taller = if layout.is_some_and(|layout| matches!(layout.form_factor.as_str(), "desktop" | "web")) {
        (CONTROL - SCREENS_CONTROL) / 2.0
    } else {
        0.0
    };
    let found: Vec<(&str, &str, screens::Rect, Kind, &Node)> = scene
        .stops
        .iter()
        .filter_map(|stop| {
            let node = controls::find(&document.root, stop.node)?;
            let component = node.component.as_str();
            if matches!(component, "Card" | "FilterBar") {
                return None;
            }
            let ground = scene.pieces.iter().find(|piece| {
                piece.when == screens::When::Always
                    && (piece.node, piece.part, piece.rect) == (stop.node, stop.part, stop.rect)
                    && matches!(piece.paint, screens::Paint::Box { .. })
            })?;
            let screens::Paint::Box { fill, line, thick, .. } = ground.paint else { return None };
            let none = screens::Colour::default();
            let role = |name| theme.role(component, name);
            let kind = if thick > 0.0 && line == role("outline") && (fill == none || fill == role("scrim")) {
                Kind::Secondary
            } else if thick == 0.0 && fill == none && line == none {
                Kind::Ghost
            } else if thick == 0.0 && fill == role("accent") {
                Kind::Primary
            } else {
                return None;
            };
            Some((stop.node, stop.part, stop.rect, kind, node))
        })
        .collect();
    for (id, part, at, kind, node) in found {
        let pill = node.component == "DetailHeader";
        let off = node.component == "Button" && node.props.flag("disabled", false);
        let grow = if at.h == SCREENS_CONTROL { taller } else { 0.0 };
        // The label is heavier, so it is wider: it and its icon stay in the middle.
        let mut wider = 0.0;
        for piece in scene.pieces.iter_mut().filter(|piece| (piece.node, piece.part) == (id, part)) {
            if let screens::Paint::Text { text, style, lines: 1, .. } = &mut piece.paint
                && piece.rect.y >= at.y
                && piece.rect.y + piece.rect.h <= at.y + at.h + 0.5
                && style.weight < LABEL
            {
                let before = measure.measure(&**text, &*style, 10_000.0, 1).width.ceil();
                style.weight = LABEL;
                wider = (measure.measure(&**text, &*style, 10_000.0, 1).width.ceil() - before).max(0.0);
                piece.rect.x -= wider / 2.0;
                piece.rect.w += wider;
            }
        }
        let towards = if rtl_of(scene, id, part, at) { 1.0 } else { -1.0 };
        for stop in scene.stops.iter_mut().filter(|stop| (stop.node, stop.part, stop.rect) == (id, part, at)) {
            stop.rect = taller_by(stop.rect, grow);
        }
        for said in scene.access.iter_mut().filter(|said| (said.node, said.part, said.rect) == (id, part, at)) {
            said.rect = taller_by(said.rect, grow);
        }
        for piece in scene.pieces.iter_mut().filter(|piece| (piece.node, piece.part) == (id, part)) {
            let ground = piece.rect == at;
            // The ring around it, which is larger than it by the same on every side.
            let around = (at.x - piece.rect.x, piece.rect.w - at.w);
            let ring =
                piece.when == screens::When::Focused && around.0 > 0.0 && (around.1 - around.0 * 2.0).abs() < 0.5;
            if ground || ring {
                piece.rect = taller_by(piece.rect, grow);
            }
            if matches!(piece.paint, screens::Paint::Icon { .. }) && piece.rect.y >= at.y && piece.rect.y < at.y + at.h
            {
                piece.rect.x += towards * wider / 2.0;
            }
            let at = taller_by(at, grow);
            let ground = piece.rect == at;
            let inside = piece.rect.x >= at.x
                && piece.rect.y >= at.y
                && piece.rect.x + piece.rect.w <= at.x + at.w + 0.5
                && piece.rect.y + piece.rect.h <= at.y + at.h + 0.5;
            let when = piece.when;
            match &mut piece.paint {
                screens::Paint::Box { fill, line, thick, corner } => {
                    if pill && (ground || when == screens::When::Focused) {
                        *corner = piece.rect.h / 2.0;
                    }
                    match (kind, when) {
                        (Kind::Secondary, screens::When::Always) if ground => {
                            (*fill, *line, *thick) = (theme.colour("bg3"), screens::Colour::default(), 0.0);
                        }
                        (Kind::Secondary, screens::When::Hovered | screens::When::Pressed) if ground => {
                            *fill = theme.colour("bg4");
                        }
                        (Kind::Ghost, screens::When::Always) if ground => {
                            (*line, *thick) = (theme.colour("borderStrong"), 1.0);
                        }
                        _ => {}
                    }
                    if off && when == screens::When::Always && inside {
                        (*fill, *line) = (faded(*fill), faded(*line));
                    }
                }
                screens::Paint::Text { colour, .. } | screens::Paint::Icon { colour, .. } if inside => {
                    if kind == Kind::Secondary {
                        *colour = theme.colour("fg");
                    }
                    if off {
                        *colour = faded(*colour);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The key, button or remote key for what a page's hint bar names: the web's `keyGlyph`, for a remote on a television
/// and a keyboard everywhere else.
fn glyph(action: &str, own: bool, remote: bool, held: Held) -> &'static str {
    // A key the page names itself: `select` is a controller's then, not OK.
    let cap = if own { witty_screens::key_cap(action, held) } else { "" };
    if !cap.is_empty() {
        return cap;
    }
    let (on_remote, on_keys) = match action {
        "select" => ("OK", "Enter"),
        "back" => ("Back", "Esc"),
        "options" => ("Hold OK", "."),
        "play" => ("Play", "K"),
        "search" => ("Search", "/"),
        "menu" => ("Menu", "F6"),
        "left" => ("←", "←"),
        "right" => ("→", "→"),
        "up" => ("↑", "↑"),
        "down" => ("↓", "↓"),
        "red" => ("Red", ""),
        "green" => ("Green", ""),
        "yellow" => ("Yellow", ""),
        "blue" => ("Blue", ""),
        "info" => ("Info", "I"),
        _ => ("", ""),
    };
    if remote { on_remote } else { on_keys }
}

/// The hint bar's keys: each the key in letters all as wide, then its word, at the end of the bar. WittyScreens leaves
/// the keys to the app to draw.
pub(crate) fn legend<'d>(
    scene: &mut screens::Scene<'d>,
    document: &'d Document,
    theme: &screens::Theme,
    window: &screens::Window,
    held: Option<Held>,
    from: f32,
    measure: &mut dyn screens::TextMeasure,
) {
    let held = held.unwrap_or(if tv(document) { Held::Remote } else { Held::Keyboard });
    let dock = document.root.children.iter().find(|node| node.component == "Dock");
    let Some(legend) = dock.and_then(|dock| dock.children.iter().find(|node| node.component == "KeyLegend")) else {
        return;
    };
    let (width, rtl) = (window.width, window.right_to_left);
    // Where a piece is in a language read from the left.
    let ltr = |at: screens::Rect| if rtl { screens::Rect { x: width - at.x - at.w, ..at } } else { at };
    let words = scene.pieces.iter().filter(|piece| piece.node == legend.id).filter_map(|piece| match &piece.paint {
        screens::Paint::Text { style, .. } => Some((ltr(piece.rect), *style)),
        _ => None,
    });
    let mut end = 0.0_f32;
    let mut set = None;
    for (at, style) in words {
        end = end.max(at.x + at.w);
        set = Some((at.y, style));
    }
    let Some((y, style)) = set else { return };
    // What stands above the page or pulses is named by its place, which moves as the words go.
    let mut place = Vec::with_capacity(scene.pieces.len());
    let mut kept = 0;
    for piece in &scene.pieces {
        let stays = piece.node != legend.id;
        place.push(stays.then_some(kept));
        kept += usize::from(stays);
    }
    scene.pieces.retain(|piece| piece.node != legend.id);
    scene.pulses = scene.pulses.iter().filter_map(|at| *place.get(*at)?).collect();
    scene.raised.retain_mut(|raised| match place.get(raised.piece) {
        Some(Some(at)) => {
            raised.piece = *at;
            true
        }
        _ => false,
    });
    let own = scene.stops.iter().filter(|stop| stop.node != legend.id);
    let buttons = own.map(|stop| ltr(stop.rect)).fold(0.0_f32, |most, at| most.max(at.x + at.w));
    let remote = tv(document);
    let (inner, between, pad) = if remote { (12.0, 28.0, 12.0) } else { (6.0, 16.0, 5.0) };
    let colour = theme.colour("fg2");
    let key_style = screens::TextStyle { family: screens::Family::Mono, ..style };
    let entries = legend.props.get("entries").and_then(serde_json::Value::as_array);
    for entry in entries.into_iter().flatten().rev() {
        let field = |name: &'static str| entry.get(name).and_then(serde_json::Value::as_str).unwrap_or_default();
        let (label, key) = (field("label"), glyph(field("action"), entry.get("run").is_some(), remote, held));
        // A hint is of use only with the key to press: the colour keys are a remote's.
        if key.is_empty() {
            continue;
        }
        // A key that says what it does ("Back") isn't said twice.
        let label = if key.eq_ignore_ascii_case(label) { "" } else { label };
        let wide = if label.is_empty() { 0.0 } else { measure.measure(label, &style, 10_000.0, 1).width.ceil() + 2.0 };
        let letters = measure.measure(key, &key_style, 10_000.0, 1).width.ceil() + 2.0;
        // `kbd`: a cap around the key, at least a letter and a half wide, round for a remote.
        let cap = (letters + pad * 2.0).max(style.size * 1.5);
        let gap = if label.is_empty() { 0.0 } else { inner };
        let start = end - wide - gap - cap;
        if start < (buttons + between).max(from) {
            break;
        }
        // A key of the page's own can be pressed here, so what is pressed goes with its words.
        let action = field("action");
        let run = |node: &str, part: &str| node == legend.id && part == action;
        if let Some(stop) = scene.stops.iter_mut().find(|stop| run(stop.node, stop.part)) {
            let was = stop.rect;
            stop.rect = ltr(screens::Rect::new(start - 4.0, ltr(was).y, end - start + 8.0, was.h));
            for access in scene.access.iter_mut().filter(|access| run(access.node, access.part)) {
                access.rect = stop.rect;
            }
        }
        if cap > 0.0 {
            let high = style.line + pad;
            scene.pieces.push(screens::Piece {
                node: &legend.id,
                part: "",
                rect: ltr(screens::Rect::new(start, y - pad / 2.0, cap, high)),
                scroller: None,
                when: screens::When::Always,
                paint: screens::Paint::Box {
                    fill: theme.colour("bg3"),
                    line: theme.colour("borderStrong"),
                    thick: 1.0,
                    corner: if remote { high / 2.0 } else { 4.0 },
                },
            });
        }
        let words = [(key, start + (cap - letters) / 2.0, letters, key_style), (label, end - wide, wide, style)];
        for (words, x, w, style) in words.into_iter().filter(|(words, ..)| !words.is_empty()) {
            scene.pieces.push(screens::Piece {
                node: &legend.id,
                part: "",
                rect: ltr(screens::Rect::new(x, y, w, style.line)),
                scroller: None,
                when: screens::When::Always,
                paint: screens::Paint::Text {
                    text: words.into(),
                    style,
                    colour,
                    lines: 1,
                    align: screens::Align::Start,
                },
            });
        }
        end = start - between;
    }
}
