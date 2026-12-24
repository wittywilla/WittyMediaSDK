// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The app's frame for a browser: [`witty_screens::Frame`] as WebAssembly, so the web app lays out its
//! menu and regions exactly as every other app does, and keeps doing so as the frame changes.
//!
//! Everything goes in and out as JSON text, in the forms the schemas and `screens.ts` describe.
//! Text is measured by the page, with the letters it draws with (Inter): the frame only ever asks how
//! wide one line is, which a canvas answers exactly. So no fonts or text shaping are downloaded twice.

use serde::Deserialize;
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;
#[cfg(feature = "golden")]
use witty_screens::canned::{Case, FrameCase};
use witty_screens::scene::{Family, Rect, TextMeasure, TextSize, TextStyle, Theme, Towards, View, Window};
use witty_screens::{Document, FrameState, Menu, Props, PropsExt, ServerName, Shell};

/// Measures with a function of the page's: `(text, size, weight, family) => width`, family being
/// "body", "display", "narrow", "mono" or "serif".
struct PageMeasure<'a>(&'a js_sys::Function);

impl TextMeasure for PageMeasure<'_> {
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32, _lines: u32) -> TextSize {
        if text.is_empty() {
            return TextSize::default();
        }
        let family = match style.family {
            Family::Display => "display",
            Family::Body => "body",
            Family::Narrow => "narrow",
            Family::Mono => "mono",
            Family::Serif | Family::Book(_) => "serif",
        };
        let args = js_sys::Array::of4(&text.into(), &style.size.into(), &style.weight.into(), &family.into());
        let wide = self.0.apply(&JsValue::NULL, &args).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        TextSize { width: wide.ceil().min(width.ceil()), lines: 1 }
    }
}

/// The window, as the page knows it.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct WindowIn {
    width: f32,
    height: f32,
    insets: [f32; 4],
    text_scale: Option<f32>,
    min_target: f32,
    right_to_left: bool,
    reduce_motion: bool,
    high_contrast: bool,
    bold_text: bool,
    reduce_transparency: bool,
}

/// How far things are scrolled and where focus was, as [`View`].
#[derive(Deserialize, Default)]
#[serde(default)]
struct ViewIn {
    page: f32,
    rows: BTreeMap<String, f32>,
    remembered: BTreeMap<String, String>,
}

fn read<T: for<'de> Deserialize<'de>>(what: &str, text: &str) -> Result<T, JsError> {
    serde_json::from_str(text).map_err(|e| JsError::new(&format!("{what}: {e}")))
}

fn document(text: &str) -> Result<Option<Document>, JsError> {
    if text.is_empty() || text == "null" { Ok(None) } else { read("the document", text).map(Some) }
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// A look of live TV as one whole set of values in a theme: `{name, density, shape, tones, panel, parts}`, the
/// proportions, type, clock, focus, motion and rules, every colour, what lies over a picture and what is shown, so a
/// page that draws its own guide or banner draws what every other app does. `look` is a guide's rendered look, or a
/// name with what a person changed by a `TimeGrid`'s own names. A look with no name of its own takes the theme's
/// `tvTheme`, then `experience`, the `tvTheme` of the app's look.
#[wasm_bindgen(js_name = guideLook)]
pub fn guide_look(look: &str, theme: &str, experience: Option<String>) -> Result<String, JsError> {
    #[derive(Deserialize)]
    struct Suggests {
        #[serde(rename = "tvTheme", default)]
        tv_theme: String,
    }
    let mut look: Props = read("the look", look)?;
    let suggests: Suggests = read("the theme", theme)?;
    let mine = look.text_or("name", look.text("look")).to_owned();
    let name = witty_screens::tv_look(&mine, &suggests.tv_theme, "", experience.as_deref().unwrap_or_default());
    look.insert("name".into(), name.into());
    let theme = Theme::from_json(theme).map_err(|e| JsError::new(&format!("the theme: {e}")))?;
    Ok(json(&witty_screens::guide::tv_theme(&look, &theme)))
}

/// A small picture of a look of live TV, `width` by `height` points, for a list to choose from: the pieces to draw,
/// each a box with its place, its fill and its corner. `look` and `theme` as for `guideLook`.
#[wasm_bindgen(js_name = guideThumb)]
pub fn guide_thumb(look: &str, theme: &str, width: f32, height: f32) -> Result<String, JsError> {
    let look: Props = read("the look", look)?;
    let theme = Theme::from_json(theme).map_err(|e| JsError::new(&format!("the theme: {e}")))?;
    let values = witty_screens::guide::tv_theme(&look, &theme);
    Ok(json(&witty_screens::guide::tv_thumb(&values, width, height)))
}

/// Which look live TV has, for what isn't a guide: what is on now and next, the small guide over a picture,
/// a channel's banner. `mine` is the person's own; `theme` the chosen theme's `tvTheme`; `owner` what the owner chose
/// for everyone; `experience` the `tvTheme` of the app's look. The first that is a look wins. Each may be empty.
#[wasm_bindgen(js_name = tvLook)]
pub fn tv_look(mine: &str, theme: &str, owner: &str, experience: &str) -> String {
    witty_screens::tv_look(mine, theme, owner, experience).into()
}

fn way(towards: &str) -> Option<Towards> {
    Some(match towards {
        "up" => Towards::Up,
        "down" => Towards::Down,
        "left" => Towards::Left,
        "right" => Towards::Right,
        _ => return None,
    })
}

/// The frame of one menu, look and window.
#[wasm_bindgen]
pub struct Frame {
    menu: Menu,
    shell: Shell,
    window: Window,
    theme: Theme,
    server: ServerName,
    measure: js_sys::Function,
}

#[wasm_bindgen]
impl Frame {
    /// Reads the frame's parts: the menu, the shell of the look on this device, the window, the
    /// theme, the server's name, and the page's way of measuring a line.
    #[wasm_bindgen(constructor)]
    pub fn new(menu: &str, shell: &str, window: &str, theme: &str, server: &str, measure: js_sys::Function) -> Result<Frame, JsError> {
        let w: WindowIn = read("the window", window)?;
        let window = Window {
            insets: w.insets,
            text_scale: w.text_scale.filter(|s| *s > 0.0).unwrap_or(1.0),
            min_target: w.min_target,
            right_to_left: w.right_to_left,
            reduce_motion: w.reduce_motion,
            high_contrast: w.high_contrast,
            bold_text: w.bold_text,
            reduce_transparency: w.reduce_transparency,
            ..Window::new(w.width, w.height)
        };
        let theme = Theme::from_json(theme).map_err(|e| JsError::new(&format!("the theme: {e}")))?;
        Ok(Frame {
            menu: read("the menu", menu)?,
            shell: read("the shell", shell)?,
            window,
            theme,
            server: read("the server's name", server)?,
            measure,
        })
    }

    /// Only in a build with the `golden` feature, which a page never needs.
    ///
    /// The frame of a golden frame (`schemas/sdui/9/frames/<id>.json`), in the sample theme: how a
    /// renderer writes `<id>.frame.json` for `witty screens test --layouts`.
    #[cfg(feature = "golden")]
    pub fn golden(case: &str, measure: js_sys::Function) -> Result<Frame, JsError> {
        let c: FrameCase = read("the golden frame", case)?;
        Ok(Frame { menu: c.menu(), shell: c.shell(), window: c.window(), theme: Theme::sample(), server: c.server, measure })
    }

    /// The same frame in the colours, corners and type of a document's `theme`, as JSON: what a page
    /// in a module's world is drawn in, its frame too.
    #[wasm_bindgen(js_name = withScope)]
    pub fn with_scope(&self, scope: &str) -> Result<Frame, JsError> {
        let scope: witty_screens::ThemeScope = read("the document's theme", scope)?;
        Ok(Frame {
            menu: self.menu.clone(),
            shell: self.shell.clone(),
            window: self.window.clone(),
            theme: self.theme.scoped(&scope),
            server: self.server.clone(),
            measure: self.measure.clone(),
        })
    }

    /// Whether focus that can go no further this way ("up", "down", "left", "right") on the page goes
    /// into the frame: towards the menu, and in a module's world also up, to the way back to the server.
    pub fn leads(&self, towards: &str) -> bool {
        way(towards).is_some_and(|t| self.laid().leads(t))
    }

    /// Whether focus goes this way from a stop of the frame's onto the page, though the frame has a stop further on: in a
    /// module's world the page lies between the way back and the menu.
    pub fn leaves(&self, state: &str, doc: &str, stop: u32, towards: &str) -> Result<bool, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let frame = self.laid();
        let scene = frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure));
        Ok(way(towards).is_some_and(|t| frame.leaves(&scene, stop as usize, t)))
    }

    fn laid(&self) -> witty_screens::Frame<'_> {
        witty_screens::Frame::new(&self.menu, &self.shell, &self.window, &self.theme, &self.server, &mut PageMeasure(&self.measure))
    }

    /// The window the page is laid out in, as JSON: the screen, with insets where the frame takes room.
    pub fn page(&self, doc: &str) -> Result<String, JsError> {
        let doc = document(doc)?;
        let w = self.laid().page(doc.as_ref());
        Ok(json(&serde_json::json!({"width": w.width, "height": w.height, "insets": w.insets})))
    }

    /// What to paint and select in the frame now, as the Scene's JSON.
    pub fn scene(&self, state: &str, doc: &str) -> Result<String, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let frame = self.laid();
        Ok(json(&frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure))))
    }

    /// Where the corner view is when the state has one, as JSON `{"card": rect, "view": rect}`, or
    /// `null`. Draw the view in `view` after painting the scene.
    #[wasm_bindgen(js_name = cornerAt)]
    pub fn corner_at(&self, state: &str, doc: &str) -> Result<String, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let at = self.laid().corner_at(doc.as_ref(), &state);
        Ok(json(&at.map(|a| serde_json::json!({"card": a.card, "view": a.view}))))
    }

    /// Where the page's dock goes, `width` by `height` (the window's width for a bar; for a
    /// column at the side, `sideDockWidth()`), as JSON `{"x","y","w","h"}`, or `null` when the
    /// look hides it.
    #[wasm_bindgen(js_name = dockAt)]
    pub fn dock_at(&self, doc: &str, width: f32, height: f32) -> Result<String, JsError> {
        let doc = document(doc)?;
        Ok(json(&self.laid().dock_at(doc.as_ref(), width, height)))
    }

    /// How wide a dock at the side is, for a page laid out as `doc` says: a column three bar
    /// heights wide. Whether the dock is at the side is the shell's `placements.dock.position`.
    #[wasm_bindgen(js_name = sideDockWidth)]
    pub fn side_dock_width(&self, doc: &str) -> Result<f32, JsError> {
        let doc = document(doc)?;
        let layout = doc.and_then(|d| d.layout).unwrap_or_else(|| witty_screens::profile_for("web", ""));
        Ok(witty_screens::side_dock_width(&layout))
    }

    /// Only in a build with the `golden` feature: the frame as `witty screens test --layouts` compares it,
    /// a `NormalisedFrame`.
    #[cfg(feature = "golden")]
    pub fn normalise(&self, state: &str, doc: &str) -> Result<String, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let frame = self.laid();
        let scene = frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure));
        Ok(json(&frame.normalise(&scene, doc.as_ref())))
    }

    /// The way from the page into the menu: "up", "down", "left", "right", or "" when there is none.
    pub fn edge(&self) -> String {
        match self.laid().edge() {
            Some(Towards::Up) => "up",
            Some(Towards::Down) => "down",
            Some(Towards::Left) => "left",
            Some(Towards::Right) => "right",
            None => "",
        }
        .into()
    }

    /// Back on a page goes to the menu first: a television.
    #[wasm_bindgen(js_name = backToMenu)]
    pub fn back_to_menu(&self) -> bool {
        self.laid().back_to_menu()
    }

    /// The stop focus goes to on coming into the frame from `from` ([x, y, width, height] on the
    /// screen), or -1.
    pub fn enter(&self, state: &str, doc: &str, from: &str, view: &str) -> Result<i32, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let [x, y, w, h]: [f32; 4] = read("where focus comes from", from)?;
        let v: ViewIn = read("the view", if view.is_empty() { "{}" } else { view })?;
        let view = View { page: v.page, rows: v.rows, remembered: v.remembered, ..View::default() };
        let frame = self.laid();
        let scene = frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure));
        Ok(frame.enter(&scene, &state, Rect::new(x, y, w, h), &view).map_or(-1, |i| i as i32))
    }

    /// [`Frame::enter`] for focus that comes this way ("up", "down", "left", "right"), where `leads` says it may.
    #[wasm_bindgen(js_name = enterTowards)]
    pub fn enter_towards(&self, state: &str, doc: &str, from: &str, towards: &str, view: &str) -> Result<i32, JsError> {
        let (state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let [x, y, w, h]: [f32; 4] = read("where focus comes from", from)?;
        let v: ViewIn = read("the view", if view.is_empty() { "{}" } else { view })?;
        let view = View { page: v.page, rows: v.rows, remembered: v.remembered, ..View::default() };
        let frame = self.laid();
        let scene = frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure));
        let towards = way(towards).ok_or_else(|| JsError::new("towards is up, down, left or right"))?;
        Ok(frame.enter_towards(&scene, &state, Rect::new(x, y, w, h), towards, &view).map_or(-1, |i| i as i32))
    }

    /// Selecting a stop: `{"state": …, "action": …}`, the action left out when selecting it only
    /// opened or closed something.
    pub fn pick(&self, state: &str, doc: &str, stop: u32) -> Result<String, JsError> {
        let (mut state, doc): (FrameState, _) = (read("the state", state)?, document(doc)?);
        let frame = self.laid();
        let scene = frame.scene(&state, doc.as_ref(), &mut PageMeasure(&self.measure));
        let action = frame.pick(&scene, stop as usize, &mut state).map(|a| a.into_owned());
        Ok(json(&serde_json::json!({"state": state, "action": action})))
    }
}

/// Only in a build with the `golden` feature.
///
/// The page inside a golden frame, as JSON, or "null" for an empty screen: `case` is the golden frame,
/// `page` the golden case it names (`schemas/sdui/9/cases/<page>.json`), or "" when it names none.
#[cfg(feature = "golden")]
#[wasm_bindgen(js_name = goldenDocument)]
pub fn golden_document(case: &str, page: &str) -> Result<String, JsError> {
    let c: FrameCase = read("the golden frame", case)?;
    let mut doc = if c.page.is_empty() {
        c.regions.clone().map(|regions| Document { regions: Some(regions), ..Document::default() })
    } else {
        let inner: Case = read("the golden case", page)?;
        inner.input.run().map_err(|e| JsError::new(&e.to_string()))?.document
    };
    if let (Some(d), Some(r)) = (&mut doc, &c.regions) {
        d.regions = Some(r.clone());
    }
    Ok(json(&doc))
}
