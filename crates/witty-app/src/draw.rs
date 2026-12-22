// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A page as the app's window paints it. The renderer every app shares lays the page out, measures its
//! words and says what goes where; what is sent is ready to put there, so the page looks as it does
//! everywhere else. Words come already broken into lines and icons as their shapes.

use crate::core::Core;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use witty_screens::{
    Document, Frame, FrameState, Menu, Node, PropsExt, ServerName, Shell, Stage, catalogue,
    scene::{Colour, Paint, Rect, Scene, Stop, TextStyle, Theme, Towards, View, Window},
};
use witty_screens_text::Text;

/// The window as the app's page has it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    pub width: f32,
    pub height: f32,
    /// How much larger the person wants text.
    pub text_scale: f32,
    pub right_to_left: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
    pub bold_text: bool,
    pub dark: bool,
    pub touch: bool,
    /// The language, as the browser names it.
    pub locale: String,
    /// The time zone, by name.
    pub zone: String,
}

impl Look {
    pub fn window(&self) -> Window {
        let size = |v: f32, most: f32| if v.is_finite() { v.clamp(200.0, most) } else { 800.0 };
        Window {
            text_scale: if self.text_scale.is_finite() { self.text_scale.clamp(0.5, 4.0) } else { 1.0 },
            right_to_left: self.right_to_left,
            reduce_motion: self.reduce_motion,
            high_contrast: self.high_contrast,
            bold_text: self.bold_text,
            ..Window::new(size(self.width, 16_000.0), size(self.height, 16_000.0))
        }
    }

    pub fn theme(&self) -> Theme {
        Theme::named(if self.dark { "default" } else { "light" }).unwrap_or_else(Theme::sample)
    }

    /// The kind of device a window this wide is laid out as.
    pub fn form(&self) -> &'static str {
        if self.width < 600.0 { "phone" } else { "desktop" }
    }
}

/// How far the page is scrolled, and what is open in its frame.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Seen {
    /// The page, down.
    pub page: f32,
    /// Its rows, along.
    pub rows: BTreeMap<String, f32>,
    /// The slide each banner shows.
    pub slides: BTreeMap<String, usize>,
    /// Where focus was in each group.
    pub remembered: BTreeMap<String, String>,
    /// The frame's menu's own scroll.
    pub menu: BTreeMap<String, f32>,
    pub frame: FrameState,
}

impl Seen {
    fn view(&self) -> View {
        View { page: self.page.max(0.0), rows: self.rows.clone(), slides: self.slides.clone(), remembered: self.remembered.clone() }
    }

    fn menu(&self) -> View {
        View { rows: self.menu.clone(), remembered: self.remembered.clone(), ..View::default() }
    }
}

/// The nodes of a page, by ID.
fn nodes(doc: &Document) -> HashMap<&str, (&Node, Option<&Node>)> {
    fn walk<'d>(n: &'d Node, parent: Option<&'d Node>, out: &mut HashMap<&'d str, (&'d Node, Option<&'d Node>)>) {
        out.entry(&n.id).or_insert((n, parent));
        n.children.iter().for_each(|c| walk(c, Some(n), out));
    }
    let mut out = HashMap::new();
    walk(&doc.root, None, &mut out);
    out
}

/// What a stop with no action of its own is for: a control to change, a choice of a filter, the rest of
/// a list, a search to type.
fn does(s: &Stop<'_>, n: &Node, parent: Option<&Node>) -> Option<Value> {
    if s.part.is_empty()
        && let Some(c) = n.props.object("control")
    {
        let rows = parent.map_or(std::slice::from_ref(n), |p| p.children.as_slice());
        return witty_screens::enabled(n, rows).then(|| json!({"control": c, "title": n.props.text("title")}));
    }
    match n.component.as_str() {
        "FilterBar" => choice(n, s.part),
        // A season's button has the address of its episodes for its part.
        "SeasonList" if s.part.contains("/sections/") => Some(json!({"more": {"url": s.part}})),
        "SearchBox" if s.part.is_empty() => Some(json!({"search": n.props})),
        _ if s.action.is_none() && matches!(s.part, "more" | "retry") => Some(json!({"more": n.props.object("more")})),
        _ => None,
    }
}

/// The choices of one of a filter bar's buttons.
pub fn choice(n: &Node, part: &str) -> Option<Value> {
    if part == "sort" {
        let sort = n.props.object("sort")?;
        return Some(
            json!({"choice": {"name": "sort", "label": "Sort", "value": sort.text("value"), "desc": sort.flag("desc", false), "options": sort.get("options")}}),
        );
    }
    let field = n.props.get("fields")?.as_array()?.iter().filter_map(Value::as_object).find(|f| f.text("id") == part)?;
    Some(json!({"choice": {"name": part, "label": field.text("label"), "value": field.id("value"), "options": field.get("options")}}))
}

/// The squares of a QR code, as a path over a box as wide as it says.
fn code(value: &str) -> Option<(usize, String)> {
    let c = qrcode::QrCode::new(value).ok()?;
    let side = c.width();
    let mut d = String::new();
    for (i, _) in c.to_colors().iter().enumerate().filter(|(_, c)| **c == qrcode::Color::Dark) {
        d += &format!("M{} {}h1v1h-1z", i % side, i / side);
    }
    Some((side, d))
}

/// A scene as the window paints it. `base` is where the app is, for what a phone scans.
fn painted(scene: &Scene<'_>, doc: Option<&Document>, base: &str, text: &mut Text) -> Value {
    let found = doc.map(nodes).unwrap_or_default();
    let mut out = serde_json::to_value(scene).unwrap_or_default();
    let Some(o) = out.as_object_mut() else { return Value::Null };
    for (p, v) in scene.pieces.iter().zip(o.get_mut("pieces").and_then(Value::as_array_mut).into_iter().flatten()) {
        let paint = &mut v["paint"];
        match &p.paint {
            Paint::Text { text: words, style, lines, .. } => {
                let TextStyle { size, line, weight, family } = *style;
                // One line is never broken for want of a hair's breadth: it was measured to fit.
                let laid = text.layout(words, style, p.rect.w.max(1.0) + 0.5, (*lines).max(1));
                paint["text"] = laid.lines().map(Value::from).collect();
                paint["style"] =
                    json!({"size": size, "line": if line > 0.0 { line } else { size * 1.3 }, "weight": weight, "font": family.font()});
            }
            Paint::Icon { name, .. } => paint["path"] = catalogue::icon(name).map(|i| i.path.clone()).unwrap_or_default().into(),
            Paint::Code { value, route } => {
                let whole = if *route { format!("{base}{value}") } else { (*value).to_owned() };
                if let Some((side, d)) = code(&whole) {
                    (paint["side"], paint["path"]) = (side.into(), d.into());
                }
            }
            Paint::View { .. } => {
                let own = found.get(p.node).map(|(n, _)| n.props.iter().filter(|(k, _)| !matches!(k.as_str(), "view" | "library")));
                paint["params"] = own.into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())).collect::<Map<_, _>>().into();
            }
            _ => {}
        }
    }
    for (s, v) in scene.stops.iter().zip(o.get_mut("stops").and_then(Value::as_array_mut).into_iter().flatten()) {
        if let Some(does) = found.get(s.node).and_then(|(n, parent)| does(s, n, *parent)) {
            v["does"] = does;
        }
    }
    out
}

/// What is drawn: a page in its frame, or in a layer over one with no frame.
pub struct Drawing<'a> {
    pub menu: &'a Menu,
    pub doc: Option<&'a Document>,
    pub layer: bool,
    pub look: &'a Look,
    pub seen: &'a Seen,
}

fn hex(c: Colour) -> Value {
    c.to_string().into()
}

/// What of the frame someone selected: nothing left to do, or the action.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Picked {
    pub action: Option<Value>,
    pub frame: FrameState,
}

/// Where focus goes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Moved {
    /// page, frame or dock.
    pub area: &'static str,
    pub node: String,
    pub part: String,
    /// Where the page is scrolled to for it to be seen.
    pub page: f32,
    /// The scene holds nothing further: the page is to be scrolled, and asked again.
    pub scroll: bool,
}

/// The scenes of a drawing, laid out.
struct Laid<'a> {
    frame: Option<Frame<'a>>,
    window: Window,
    theme: Theme,
    stage: Option<Stage<'a>>,
}

impl<'a> Drawing<'a> {
    fn lay(&self, server: &'a ServerName, text: &mut Text) -> Laid<'a> {
        let (window, theme) = (self.look.window(), self.look.theme());
        let whole = self.doc.is_some_and(|d| d.page.frame == "fullscreen");
        let shell = self.doc.and_then(|d| d.layout.as_ref()).and_then(|l| l.shell.clone()).or_else(|| self.menu.shell.clone());
        let shell: Shell = shell.unwrap_or_default();
        let frame = (!self.layer && !whole).then(|| Frame::new(self.menu, &shell, &window, &theme, server, text));
        let inner = frame.as_ref().map_or_else(|| window.clone(), |f| f.page(self.doc));
        let stage = self.doc.map(|d| Stage::new(d, &inner, &theme, text));
        Laid { frame, window: inner, theme, stage }
    }

    /// Everything the window paints.
    pub fn draw(&self, core: &Core, text: &mut Text) -> Value {
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let base = core.base.get().map_or("", String::as_str);
        let (view, mut state) = (self.seen.view(), self.seen.frame.clone());
        let page = l.stage.as_ref().map(|s| s.scene(&view, text));
        let dock = l.stage.as_ref().and_then(|s| s.dock(&view, text));
        let at = dock.as_ref().and_then(|d| match &l.frame {
            Some(f) => f.dock_at(self.doc, d.width, d.scene.height),
            None => Some(Rect::new(0.0, l.window.height - d.scene.height, d.width, d.scene.height)),
        });
        state.dock = dock.as_ref().filter(|d| !d.side && !d.sheet).map_or(0.0, |d| d.scene.height);
        let frame = l.frame.as_ref().map(|f| f.scene(&state, self.doc, text));
        let mut out = json!({
            "corners": {},
            "page": page.as_ref().map(|s| painted(s, self.doc, base, text)),
            "frame": frame.as_ref().map(|s| painted(s, None, base, text)),
            "dock": dock.as_ref().zip(at).map(|(d, at)| json!({"at": at, "sheet": d.sheet, "scene": painted(&d.scene, self.doc, base, text)})),
            "insets": l.window.insets,
            "colours": {},
        });
        for name in [
            "bg",
            "bg2",
            "bg3",
            "fg",
            "fg2",
            "accent",
            "accentFg",
            "border",
            "controlLine",
            "danger",
            "focus",
            "hover",
            "scrim",
            "ok",
            "warn",
        ] {
            out["colours"][name] = hex(l.theme.colour(name));
        }
        for name in ["card", "button", "field"] {
            out["corners"][name] = l.theme.shape.get(name).copied().unwrap_or_default().into();
        }
        out
    }

    /// What selecting something of the frame does.
    pub fn pick(&self, core: &Core, node: &str, part: &str, text: &mut Text) -> Picked {
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let mut state = self.seen.frame.clone();
        let Some(f) = &l.frame else { return Picked { action: None, frame: state } };
        let scene = f.scene(&state, self.doc, text);
        let stop = scene.stops.iter().position(|s| s.node == node && s.part == part);
        let action = stop.and_then(|i| f.pick(&scene, i, &mut state)).and_then(|a| serde_json::to_value(&*a).ok());
        Picked { action, frame: state }
    }

    /// Where focus goes from a stop: along the page as every app has it, and between the page, its
    /// dock and the frame.
    pub fn step(&self, core: &Core, from: (&str, &str, &str), towards: Towards, text: &mut Text) -> Option<Moved> {
        let (area, node, part) = from;
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let (view, menu) = (self.seen.view(), self.seen.menu());
        let page = l.stage.as_ref().map(|s| s.scene(&view, text)).unwrap_or_default();
        let dock = l.stage.as_ref().and_then(|s| s.dock(&view, text)).map(|d| d.scene).unwrap_or_default();
        let frame = l.frame.as_ref().map(|f| f.scene(&self.seen.frame, self.doc, text)).unwrap_or_default();
        let at = |s: &Scene<'_>| s.stops.iter().position(|s| s.node == node && s.part == part);
        let to = |area: &'static str, s: &Scene<'_>, i: usize| {
            let there = &s.stops[i];
            let page = if area == "page" { page.reveal(i, &view, &l.window) } else { view.page };
            Moved { area, node: there.node.into(), part: there.part.into(), page, scroll: false }
        };
        let onto = |scene: &Scene<'_>, r: Rect, by: f32| scene.towards(Rect { y: r.y + by, ..r }, towards, &view);
        match area {
            "frame" => {
                let i = at(&frame)?;
                if let Some(n) = frame.next(i, towards, &menu) {
                    return Some(to("frame", &frame, n));
                }
                // Out of the menu again, on the side the page is.
                let edge = l.frame.as_ref()?.edge()?;
                (towards == opposite(edge) && !page.stops.is_empty())
                    .then(|| onto(&page, frame.stops[i].rect, view.page))
                    .flatten()
                    .map(|n| to("page", &page, n))
            }
            "dock" => {
                let i = at(&dock)?;
                match dock.next(i, towards, &view) {
                    Some(n) => Some(to("dock", &dock, n)),
                    None if towards == Towards::Up => page.stops.len().checked_sub(1).map(|n| to("page", &page, n)),
                    None => None,
                }
            }
            _ => {
                let Some(i) = at(&page) else {
                    return page
                        .stops
                        .iter()
                        .position(|s| s.rect.y >= view.page)
                        .or((!page.stops.is_empty()).then_some(0))
                        .map(|n| to("page", &page, n));
                };
                if let Some(n) = page.next(i, towards, &view) {
                    return Some(to("page", &page, n));
                }
                // The page goes on where this scene ends: scroll there first.
                let step = l.window.height * 0.6;
                let further = match towards {
                    Towards::Down if page.covers[1] < page.height && view.page + l.window.height < page.height => Some(view.page + step),
                    Towards::Up if page.covers[0] > 0.0 => Some((view.page - step).max(0.0)),
                    _ => None,
                };
                if let Some(p) = further {
                    return Some(Moved { area: "page", node: node.into(), part: part.into(), page: p, scroll: true });
                }
                if towards == Towards::Down && !dock.stops.is_empty() {
                    return Some(to("dock", &dock, 0));
                }
                let f = l.frame.as_ref().filter(|f| f.edge() == Some(towards))?;
                let r = page.stops[i].rect;
                let from = Rect { y: r.y - view.page, ..r };
                f.enter(&frame, &self.seen.frame, from, &menu).map(|n| to("frame", &frame, n))
            }
        }
    }
}

fn opposite(t: Towards) -> Towards {
    match t {
        Towards::Left => Towards::Right,
        Towards::Right => Towards::Left,
        Towards::Up => Towards::Down,
        Towards::Down => Towards::Up,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_no_size_still_has_one() {
        let w = Look { width: f32::NAN, height: -4.0, text_scale: 1e9, ..Look::default() }.window();
        assert_eq!((w.width, w.height, w.text_scale), (800.0, 200.0, 4.0));
    }

    #[test]
    fn a_code_is_drawn_square_by_square() {
        let (side, d) = code("http://127.0.0.1/").unwrap();
        assert!(side >= 21 && d.starts_with("M0 0h1v1h-1z"));
    }
}
