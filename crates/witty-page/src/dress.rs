//! What WittyScreens draws, brought to the web app's look, the one place for it: the web's CSS is the reference for
//! the page's margins, the shape and fill of buttons, the focus ring on a television and the keys in the hint bar.

use witty_screens::{Document, Node, PropsExt, scene as screens};

use crate::{Space, controls, window};

/// The web's `--gutter: clamp(16px, 3vw, 40px)`, and the widest its column gets (`--page-max`).
const GUTTER: (f32, f32, f32) = (16.0, 0.03, 40.0);
const PAGE_MAX: f32 = 1600.0;
/// `--r-full`.
const PILL: f32 = 999.0;
/// `.btn[disabled] { opacity: .45 }`.
const DISABLED: f32 = 0.45;

pub(crate) fn tv(document: &Document) -> bool {
    document.layout.as_ref().is_some_and(|layout| layout.form_factor == "tv")
}

/// The window a page is laid out in, with the web's side margins. A television keeps the profile's safe area.
pub(crate) fn page_window(space: &Space, document: &Document) -> screens::Window {
    let mut window = window(space);
    let layout = document.layout.as_ref();
    if tv(document) || layout.is_some_and(|layout| layout.safe_area.left > 0) {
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
pub(crate) fn buttons<'d>(scene: &mut screens::Scene<'d>, document: &'d Document, theme: &screens::Theme) {
    let theme = document.theme.as_ref().map_or_else(|| theme.clone(), |scope| theme.with(&scope.tokens));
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
        for piece in scene.pieces.iter_mut().filter(|piece| (piece.node, piece.part) == (id, part)) {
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
fn glyph(action: &str, remote: bool) -> &'static str {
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
    measure: &mut dyn screens::TextMeasure,
) {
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
    scene.pieces.retain(|piece| piece.node != legend.id);
    let buttons = scene.stops.iter().map(|stop| ltr(stop.rect)).fold(0.0_f32, |most, at| most.max(at.x + at.w));
    let remote = tv(document);
    let (inner, between) = if remote { (16.0, 24.0) } else { (8.0, 16.0) };
    let colour = theme.colour("fg2");
    let key_style = screens::TextStyle { family: screens::Family::Mono, ..style };
    let entries = legend.props.get("entries").and_then(serde_json::Value::as_array);
    for entry in entries.into_iter().flatten().rev() {
        let field = |name: &'static str| entry.get(name).and_then(serde_json::Value::as_str).unwrap_or_default();
        let (label, key) = (field("label"), glyph(field("action"), remote));
        let wide = measure.measure(label, &style, 10_000.0, 1).width.ceil() + 2.0;
        let cap = measure.measure(key, &key_style, 10_000.0, 1).width.ceil() + 2.0;
        let gap = if key.is_empty() { 0.0 } else { inner };
        let start = end - wide - gap - cap;
        if start < buttons + between {
            break;
        }
        for (words, x, w, style) in [(key, start, cap, key_style), (label, end - wide, wide, style)] {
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
