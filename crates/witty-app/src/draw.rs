// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A page laid out for a window: the renderer every app shares measures its words and says what goes
//! where, and the app paints it, so the page looks as it does everywhere else.

use crate::core::{Core, clock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use witty_screens::{
    Action, DockScene, Document, Frame, FrameState, GuideGo, GuideMove, Menu, Node, PropsExt, Rereads, ServerName, Shell, Stage,
    scene::{Family, Rect, Scene, Stop, TextMeasure, Theme, Towards, View, Window},
};

/// The window an app draws in, and what the person's system says of how they see and hear it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Look {
    /// How wide it is, in the units pages are laid out in (a CSS pixel).
    pub width: f32,
    /// How high.
    pub height: f32,
    /// How much larger the person wants text.
    pub text_scale: f32,
    /// The language is read from the right.
    pub right_to_left: bool,
    /// Nothing is to move that needn't.
    pub reduce_motion: bool,
    /// More contrast.
    pub high_contrast: bool,
    /// Bolder text.
    pub bold_text: bool,
    /// Light on dark.
    pub dark: bool,
    /// It is touched, not pointed at.
    pub touch: bool,
    /// It is seen from across a room and steered with a remote or a controller: pages have a television's layout. It is
    /// then as large as a television's pages are laid out, whatever the panel has.
    pub tv: bool,
    /// The language, as BCP 47 names it, such as en-GB.
    pub locale: String,
    /// The time zone, by name.
    pub zone: String,
    /// The theme the person chose, when it isn't the plain light or dark one.
    #[serde(skip)]
    pub wears: Option<std::sync::Arc<Theme>>,
    /// How the books the app draws itself are set.
    pub books: BookStyle,
}

/// How books are set. The person chooses it once, and every module's books have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BookStyle {
    /// The letters of the text.
    pub letters: Letters,
    /// How much room there is around it. Pages that are pictures fill the window unless it is wide.
    pub margins: Margins,
    /// How far its lines are from each other.
    pub lines: Lines,
}

/// The letters of a book's text. All of them come with the app, but for the book's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Letters {
    /// As in a printed book.
    #[default]
    Serif,
    /// As the app's own words.
    Plain,
    /// Narrow ones, for more words on a line.
    Narrow,
    /// All as wide as each other.
    Even,
    /// The ones the book brings and names, shown as "Book's own". An app offers it for a book that
    /// [brings some](crate::Book::own_letters); any other is set as in a printed book.
    Own,
}

/// The room around a book's text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Margins {
    /// Little, for a small window.
    Slim,
    /// As usual.
    #[default]
    Usual,
    /// Much, and shorter lines.
    Wide,
}

/// How far a book's lines are from each other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lines {
    /// Close to each other.
    Close,
    /// As usual.
    #[default]
    Usual,
    /// Far from each other, which some find easier to follow.
    Open,
}

impl BookStyle {
    pub(crate) fn family(self) -> Family {
        match self.letters {
            Letters::Serif | Letters::Own => Family::Serif,
            Letters::Plain => Family::Body,
            Letters::Narrow => Family::Narrow,
            Letters::Even => Family::Mono,
        }
    }

    /// How high a line is, in heights of its letters.
    pub(crate) fn leading(self) -> f32 {
        match self.lines {
            Lines::Close => 1.35,
            Lines::Usual => 1.55,
            Lines::Open => 1.9,
        }
    }

    /// The room at the edge of a window of this width, and the longest line in heights of its letters.
    pub(crate) fn room(self, width: f32) -> (f32, f32) {
        match self.margins {
            Margins::Slim => ((width * 0.03).clamp(8.0, 32.0), 44.0),
            Margins::Usual => ((width * 0.06).clamp(16.0, 64.0), 36.0),
            Margins::Wide => ((width * 0.12).clamp(24.0, 128.0), 30.0),
        }
    }
}

impl Look {
    /// The window as the renderer has it.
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

    /// The colours and shapes pages have in it.
    pub fn theme(&self) -> Theme {
        if let Some(own) = &self.wears {
            return (**own).clone();
        }
        Theme::named(if self.dark { "default" } else { "light" }).unwrap_or_else(Theme::sample)
    }

    /// The kind of device a window is laid out as: a television's, or by how wide it is.
    pub fn form(&self) -> &'static str {
        match self.width {
            _ if self.tv => "tv",
            ..600.0 => "phone",
            _ => "desktop",
        }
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
    /// What is open in the frame around the page.
    pub frame: FrameState,
}

impl Seen {
    fn view(&self, elapsed: i64) -> View {
        View {
            page: self.page.max(0.0),
            rows: self.rows.clone(),
            slides: self.slides.clone(),
            remembered: self.remembered.clone(),
            elapsed,
        }
    }

    fn menu(&self) -> View {
        View { rows: self.menu.clone(), remembered: self.remembered.clone(), ..View::default() }
    }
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

/// A place laid out for a window: what is painted, and what someone can select.
#[derive(Debug)]
pub struct Drawn<'a> {
    /// The page, which scrolls. None for a view, which the app shows in its place.
    pub page: Option<Scene<'a>>,
    /// The frame around it with the menu, which doesn't. None for a layer.
    pub frame: Option<Scene<'a>>,
    /// The page's dock, and where it goes in the window.
    pub dock: Option<(Rect, DockScene<'a>)>,
    /// The part of the window the page has.
    pub window: Window,
    /// The colours and shapes it is drawn with.
    pub theme: Theme,
    /// The page's document.
    pub document: Option<&'a Document>,
    /// In how many seconds to call [`Place::tick`](crate::Place::tick) and draw again: something counts
    /// down, or a live section is due. None: nothing here follows the clock, so no timer is needed.
    pub next: Option<f64>,
}

/// Finds a node of a page, and the one it is in.
fn find<'d>(n: &'d Node, parent: Option<&'d Node>, id: &str) -> Option<(&'d Node, Option<&'d Node>)> {
    if n.id == id { Some((n, parent)) } else { n.children.iter().find_map(|c| find(c, Some(n), id)) }
}

impl Drawn<'_> {
    /// A node of the page.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.document.and_then(|d| find(&d.root, None, id)).map(|(n, _)| n)
    }

    /// What selecting a stop that has no action of its own is for:
    ///
    /// - `{"control": {...}, "title"}`: a control to change, with [`Place::set`](crate::Place::set);
    /// - `{"choice": {name, label, value, options}}`: a filter or the order, for
    ///   [`Place::param`](crate::Place::param);
    /// - `{"more": {"url"}}`: the rest of a list, for [`Place::more`](crate::Place::more);
    /// - `{"search": {...}}`: a search to type, which is the param `q`.
    pub fn does(&self, s: &Stop<'_>) -> Option<Value> {
        let (n, parent) = find(&self.document?.root, None, s.node)?;
        does(s, n, parent)
    }
}

/// What is drawn: a page in its frame, or in a layer over one with no frame.
pub(crate) struct Drawing<'a> {
    pub menu: &'a Menu,
    pub doc: Option<&'a Document>,
    pub layer: bool,
    pub look: &'a Look,
    pub seen: &'a Seen,
    /// How many seconds ago the page came.
    pub elapsed: i64,
    /// When its live sections are asked for again.
    pub rereads: &'a Rereads,
}

/// What selecting something of the frame came to.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Picked {
    /// What to do now, with [`Place::act`](crate::Place::act).
    pub action: Option<Action>,
    /// What is open in the frame from here on.
    pub frame: FrameState,
}

/// Where focus goes.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Moved {
    /// page, frame or dock.
    pub area: &'static str,
    /// The stop's node.
    pub node: String,
    /// Its part of the node.
    pub part: String,
    /// Where the page is scrolled to for it to be seen.
    pub page: f32,
    /// The scene holds nothing further: the page is to be scrolled, and asked again.
    pub scroll: bool,
}

/// What a key that moves through a guide comes to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Guided {
    /// Focus goes there, on another row.
    To(Moved),
    /// This is carried out with [`Place::act`](crate::Place::act): the guide at another time.
    Act(Box<Action>),
}

/// The scenes of a drawing, laid out.
struct Laid<'a> {
    frame: Option<Frame<'a>>,
    window: Window,
    theme: Theme,
    stage: Option<Stage<'a>>,
}

impl<'a> Drawing<'a> {
    fn lay(&self, server: &'a ServerName, text: &mut dyn TextMeasure) -> Laid<'a> {
        let (window, theme) = (self.look.window(), self.look.theme());
        let whole = self.doc.is_some_and(|d| d.page.frame == "fullscreen");
        let shell = self.doc.and_then(|d| d.layout.as_ref()).and_then(|l| l.shell.clone()).or_else(|| self.menu.shell.clone());
        let shell: Shell = shell.unwrap_or_default();
        // The frame of a module's world is in the world's look.
        let own = self.doc.and_then(|d| d.theme.as_ref()).filter(|_| shell.world.is_some());
        let framed = own.map_or_else(|| theme.clone(), |scope| theme.scoped(scope));
        let frame = (!self.layer && !whole).then(|| Frame::new(self.menu, &shell, &window, &framed, server, text));
        let inner = frame.as_ref().map_or_else(|| window.clone(), |f| f.page(self.doc));
        let stage = self.doc.map(|d| Stage::new(d, &inner, &theme, text));
        Laid { frame, window: inner, theme: framed, stage }
    }

    /// Lays out everything the window paints, and gives it to `with`.
    pub fn draw<T>(&self, core: &Core, text: &mut dyn TextMeasure, with: impl FnOnce(&Drawn<'_>) -> T) -> T {
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let (view, mut state) = (self.seen.view(self.elapsed), self.seen.frame.clone());
        let page = l.stage.as_ref().map(|s| s.scene(&view, text));
        let dock = l.stage.as_ref().and_then(|s| s.dock(&view, text));
        let at = dock.as_ref().and_then(|d| match &l.frame {
            Some(f) => f.dock_at(self.doc, d.width, d.scene.height),
            None => Some(Rect::new(0.0, l.window.height - d.scene.height, d.width, d.scene.height)),
        });
        state.dock = dock.as_ref().filter(|d| !d.side && !d.sheet).map_or(0.0, |d| d.scene.height);
        let frame = l.frame.as_ref().map(|f| f.scene(&state, self.doc, text));
        let next = self.doc.and_then(|d| {
            let (ticks, live) = page.as_ref().map_or((0, &[][..]), |p| (p.ticks, &p.refresh[..]));
            let counts = (ticks > 0).then(|| f64::from(ticks));
            let out = d.expires(self.elapsed).map(|s| s as f64);
            [counts, out, self.rereads.next(d, live, clock())].into_iter().flatten().reduce(f64::min)
        });
        with(&Drawn { page, frame, dock: at.zip(dock), window: l.window.clone(), theme: l.theme.clone(), document: self.doc, next })
    }

    /// What selecting something of the frame does.
    pub fn pick(&self, core: &Core, node: &str, part: &str, text: &mut dyn TextMeasure) -> Picked {
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let mut state = self.seen.frame.clone();
        let Some(f) = &l.frame else { return Picked { action: None, frame: state } };
        let scene = f.scene(&state, self.doc, text);
        let stop = scene.stops.iter().position(|s| s.node == node && s.part == part);
        let action = stop.and_then(|i| f.pick(&scene, i, &mut state)).map(|a| a.into_owned());
        Picked { action, frame: state }
    }

    /// Where a move through the guide around a node leads. A page of it is as many rows as the window shows.
    pub fn guide(&self, core: &Core, node: &str, to: GuideMove, text: &mut dyn TextMeasure) -> Option<Guided> {
        let doc = self.doc?;
        let rows = &doc.guide_around(node)?.children;
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let view = self.seen.view(self.elapsed);
        let page = l.stage.as_ref()?.scene(&view, text);
        // The rows this scene holds, with their places in the guide.
        let held: Vec<(usize, Rect)> = page
            .access
            .iter()
            .filter(|a| a.role == "row")
            .filter_map(|a| rows.iter().position(|r| r.id == a.node).map(|i| (i, a.rect)))
            .collect();
        let (top, bottom) = (view.page + l.window.insets[0], view.page + l.window.height - l.window.insets[2]);
        let whole = held.iter().filter(|(_, r)| r.y >= top && r.bottom() <= bottom).count();
        let id = match doc.guide_move(node, to, whole)? {
            GuideGo::Run(a) => return Some(Guided::Act(Box::new(a))),
            GuideGo::Focus(id) => id,
        };
        let moved = |part: &str, page: f32| Guided::To(Moved { area: "page", node: id.clone(), part: part.into(), page, scroll: false });
        if let Some(i) = page.stops.iter().position(|s| s.node == id) {
            return Some(moved(page.stops[i].part, page.reveal(i, &view, &l.window)));
        }
        // Further than this scene goes: every row is as high as the ones that are here.
        let there = rows.iter().position(|r| r.children.iter().any(|s| s.id == id))?;
        let (i, r) = held.first()?;
        let y = r.y + (there as f32 - *i as f32) * r.h;
        let most = (page.height - l.window.height).max(0.0);
        Some(moved("", (y - (l.window.height - r.h) / 2.0).clamp(0.0, most)))
    }

    /// Where focus goes from a stop: along the page as every app has it, and between the page, its
    /// dock and the frame.
    pub fn step(&self, core: &Core, from: (&str, &str, &str), towards: Towards, text: &mut dyn TextMeasure) -> Option<Moved> {
        let (area, node, part) = from;
        let server = ServerName::plain(core.name.clone());
        let l = self.lay(&server, text);
        let (view, menu) = (self.seen.view(self.elapsed), self.seen.menu());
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
                if l.frame.as_ref()?.leaves(&frame, i, towards)
                    && let Some(there) = onto(&page, frame.stops[i].rect, view.page)
                {
                    return Some(to("page", &page, there));
                }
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
                let f = l.frame.as_ref().filter(|f| f.leads(towards))?;
                let r = page.stops[i].rect;
                let from = Rect { y: r.y - view.page, ..r };
                f.enter_towards(&frame, &self.seen.frame, from, towards, &menu).map(|n| to("frame", &frame, n))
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
}
