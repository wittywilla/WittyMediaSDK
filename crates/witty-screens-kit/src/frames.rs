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

/// The page's first window and the frame over it, as one scene in the screen's points.
pub fn screen<'a>(frame: &'a Frame<'_>, case: &FrameCase, doc: Option<&'a Document>, measure: &mut dyn TextMeasure) -> Scene<'a> {
    let theme = Theme::sample();
    let mut all = match doc.filter(|d| !d.root.children.is_empty()) {
        Some(d) => {
            let stage = Stage::new(d, &frame.page(Some(d)), &theme, measure);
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
    let mut text = crate::Measure::default();
    let (menu, shell, window) = (case.menu(), case.shell(), case.window());
    let doc = case.document(dir)?;
    let frame = Frame::new(&menu, &shell, &window, &Theme::sample(), &case.server, &mut text);
    let mut scene = screen(&frame, case, doc.as_ref(), &mut text);
    // A screen, not a page: what is below the window is left out.
    scene.pieces.retain(|p| p.when == When::Always && p.rect.y < window.height);
    let mut ground = Scene::default();
    ground.pieces.push(witty_screens::scene::Piece {
        node: "screen",
        part: "",
        rect: witty_screens::scene::Rect { x: 0.0, y: 0.0, w: window.width, h: window.height },
        scroller: None,
        when: When::Always,
        paint: witty_screens::scene::Paint::Box { fill: Theme::sample().colour("bg"), line: Default::default(), thick: 0.0, corner: 0.0 },
    });
    let n = ground.scrollers.len();
    ground.pieces.extend(scene.pieces.into_iter().map(|mut p| {
        p.scroller = p.scroller.map(|s| s + n);
        p
    }));
    ground.scrollers.extend(scene.scrollers);
    Ok(crate::svg::svg("frame", &ground, &View::default(), window.width, window.height, window.right_to_left, &mut text))
}
