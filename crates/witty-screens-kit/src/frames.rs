// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The golden frames: a look's frame on one device with a golden case's page inside, drawn the
//! way an app draws them, the page first and the frame over it.

use std::{io, path::Path};
use witty_screens::{
    Document, Frame, Stage,
    canned::FrameCase,
    scene::{Scene, TextMeasure, Theme, View, When},
};

/// Every frame case in `<dir>/frames`, by name.
pub fn frame_cases(dir: &Path) -> io::Result<Vec<FrameCase>> {
    let mut paths: Vec<_> = match std::fs::read_dir(dir.join("frames")) {
        Ok(d) => d.filter_map(|e| Some(e.ok()?.path())).collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    paths.retain(|p| p.extension().is_some_and(|e| e == "json"));
    paths.sort();
    let read = |p: &std::path::PathBuf| {
        let wrong = |e: serde_json::Error| io::Error::other(format!("{}: {e}", p.display()));
        serde_json::from_str(&std::fs::read_to_string(p)?).map_err(wrong)
    };
    paths.iter().map(read).collect()
}

/// What a picture of a frame is drawn with, past its case: the theme, what the person asked of
/// their system, and the nodes shown as they are with focus, a pointer over them or pressed.
#[derive(Debug, Clone)]
pub struct Shown<'a> {
    /// The theme.
    pub theme: Theme,
    /// The person asked for bold text.
    pub bold_text: bool,
    /// The person asked for more contrast.
    pub high_contrast: bool,
    /// The states drawn too: a node (and its part) with what it is in.
    pub states: &'a [(&'a str, &'a str, When)],
}

impl Default for Shown<'_> {
    fn default() -> Self {
        Self { theme: Theme::sample(), bold_text: false, high_contrast: false, states: &[] }
    }
}

/// The page's first window and the frame over it, as one scene in the screen's points.
pub fn screen<'a>(frame: &'a Frame<'_>, case: &FrameCase, doc: Option<&'a Document>, measure: &mut dyn TextMeasure) -> Scene<'a> {
    screen_in(frame, case, doc, &Theme::sample(), measure)
}

/// [`screen`], with the page in a theme.
pub fn screen_in<'a>(
    frame: &'a Frame<'_>,
    case: &FrameCase,
    doc: Option<&'a Document>,
    theme: &Theme,
    measure: &mut dyn TextMeasure,
) -> Scene<'a> {
    let mut all = match doc.filter(|d| !d.root.children.is_empty()) {
        Some(d) => {
            let stage = Stage::new(d, &frame.page(Some(d)), theme, measure);
            stage.scene(&View::default(), measure)
        }
        None => Scene::default(),
    };
    let over = frame.scene(&case.state, doc, measure);
    let before = all.scrollers.len();
    all.pieces.extend(over.pieces.into_iter().map(|mut p| {
        p.scroller = p.scroller.map(|s| s + before);
        p
    }));
    all.scrollers.extend(over.scrollers);
    all
}

/// A frame case as an SVG picture of one screen.
pub fn picture(dir: &Path, case: &FrameCase) -> io::Result<String> {
    picture_in(dir, case, &Shown::default())
}

/// A frame case as an SVG picture of one screen, in a theme and with some of its states shown.
pub fn picture_in(dir: &Path, case: &FrameCase, shown: &Shown<'_>) -> io::Result<String> {
    let mut text = crate::Measure::default();
    let (menu, shell) = (case.menu(), case.shell());
    let window = witty_screens::scene::Window { bold_text: shown.bold_text, high_contrast: shown.high_contrast, ..case.window() };
    let theme = &shown.theme;
    let doc = case.document(dir)?;
    let frame = Frame::new(&menu, &shell, &window, theme, &case.server, &mut text);
    let mut scene = screen_in(&frame, case, doc.as_ref(), theme, &mut text);
    // A screen, not a page: what is below the window is left out.
    scene.pieces.retain(|p| {
        p.rect.y < window.height
            && (p.when == When::Always || shown.states.iter().any(|(n, part, w)| p.node == *n && p.part == *part && p.when == *w))
    });
    let mut ground = Scene::default();
    ground.pieces.push(witty_screens::scene::Piece {
        node: "screen",
        part: "",
        rect: witty_screens::scene::Rect { x: 0.0, y: 0.0, w: window.width, h: window.height },
        scroller: None,
        when: When::Always,
        paint: witty_screens::scene::Paint::Box { fill: theme.colour("bg"), line: Default::default(), thick: 0.0, corner: 0.0 },
    });
    let n = ground.scrollers.len();
    ground.pieces.extend(scene.pieces.into_iter().map(|mut p| {
        p.scroller = p.scroller.map(|s| s + n);
        // A state that is shown is drawn like the rest.
        p.when = When::Always;
        p
    }));
    ground.scrollers.extend(scene.scrollers);
    Ok(crate::svg::svg("frame", &ground, &View::default(), window.width, window.height, window.right_to_left, &mut text))
}
