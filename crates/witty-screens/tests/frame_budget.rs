// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's frame may cost, held to `frame` in `schemas/sdui/9/budgets.json`: laying it out
//! once, when the menu, the window or the look changes, and painting it, every frame drawn. One
//! test, alone in its program: it counts every allocation.

use serde::Deserialize;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;
use std::path::Path;
use std::time::Instant;
use witty_screens::Frame;
use witty_screens::canned::FrameCase;
use witty_screens::scene::{RoughMeasure, Theme};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Budget {
    /// Held by crates/witty-screens-wasm/build.sh, not here.
    #[allow(dead_code)]
    wasm_gzip_bytes: u64,
    layout_micros: u128,
    layout_allocated_bytes: usize,
    scene_micros: u128,
    scene_allocated_bytes: usize,
}

fn least(mut f: impl FnMut()) -> u128 {
    (0..5)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_micros()
        })
        .min()
        .unwrap()
}

#[test]
fn every_frame_is_within_budget() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9");
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{root}/budgets.json")).unwrap()).unwrap();
    let b: Budget = serde_json::from_value(all["frame"].clone()).unwrap();
    let theme = Theme::sample();
    witty_screens::catalogue::read_all();
    let mut worst = [const { (0u128, String::new()) }; 4];
    let mut paths: Vec<_> = std::fs::read_dir(format!("{root}/frames")).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        let case: FrameCase = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let doc = case.document(Path::new(root)).unwrap();
        let (menu, shell, window) = (case.menu(), case.shell(), case.window());
        let lay = || Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let region = Region::new(ALLOCATOR);
        let frame = lay();
        let laid = region.change().bytes_allocated;
        let region = Region::new(ALLOCATOR);
        drop(frame.scene(&case.state, doc.as_ref(), &mut RoughMeasure));
        let painted = region.change().bytes_allocated;
        let costs = [
            least(|| drop(lay())),
            laid as u128,
            least(|| drop(frame.scene(&case.state, doc.as_ref(), &mut RoughMeasure))),
            painted as u128,
        ];
        for (w, c) in worst.iter_mut().zip(costs) {
            if c > w.0 {
                *w = (c, case.id.clone());
            }
        }
    }
    let most = [
        ("microseconds to lay a frame out", b.layout_micros),
        ("the bytes laying a frame out allocates", b.layout_allocated_bytes as u128),
        ("microseconds to paint a frame", b.scene_micros),
        ("the bytes painting a frame allocates", b.scene_allocated_bytes as u128),
    ];
    let mut over = Vec::new();
    for ((what, most), (cost, case)) in most.into_iter().zip(&worst) {
        println!("{what}: {cost} of {most} ({case})");
        // Times are only held to the budget in a release build: a debug build says nothing.
        // Memory over its budget is an alarm, said and not failed: a feature that needs more keeps
        // it, and the budget is raised with a reason. Times fail, in a release build only.
        if *cost > most && !what.contains("microseconds") {
            println!("warning: over budget: {what}: {cost}, the most is {most} ({case})");
        } else if *cost > most && !cfg!(debug_assertions) {
            over.push(format!("{what}: {cost}, the most is {most} ({case})"));
        }
    }
    assert!(over.is_empty(), "over budget:\n{}", over.join("\n"));
}
