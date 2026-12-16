// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a page may cost, so that the slowest computer people have can serve and show it. The
//! numbers are in `schemas/sdui/9/budgets.json`, and docs/plans/SDUI-SDK-0.10.md says where they
//! come from. One test, alone in its program: it counts every allocation.

use serde::Deserialize;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;
use std::time::Instant;
use witty_screens::canned::Case;
use witty_screens::{Document, diff, normalise, render};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Budgets {
    #[serde(rename = "$comment")]
    _comment: String,
    #[serde(rename = "page")]
    _page: serde_json::Value, // the linter's
    document_bytes: usize,
    render_allocated_bytes: usize,
    render_allocations: usize,
    render_micros: u128,
    read_micros: u128,
    read_allocated_bytes: usize,
    layout_micros: u128,
    catalogue_bytes: usize,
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
fn every_case_is_within_budget() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/sdui/9");
    let b: Budgets = serde_json::from_str(&std::fs::read_to_string(format!("{root}/budgets.json")).unwrap()).unwrap();
    let region = Region::new(ALLOCATOR);
    witty_screens::catalogue::catalogue();
    let s = region.change();
    let catalogue = s.bytes_allocated - s.bytes_deallocated;
    let mut worst = [
        (0u128, String::new()),
        (0, String::new()),
        (0, String::new()),
        (0, String::new()),
        (0, String::new()),
        (0, String::new()),
        (0, String::new()),
    ];
    let mut paths: Vec<_> = std::fs::read_dir(format!("{root}/cases")).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    for path in paths {
        let case: Case = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let (modules, page) = (case.input.modules(), &case.input.page);
        let ctx = case.input.context(&modules);
        let region = Region::new(ALLOCATOR);
        let Ok(doc) = render(page, &ctx) else { continue };
        let made = region.change();
        let json = serde_json::to_vec(&doc).unwrap();
        let region = Region::new(ALLOCATOR);
        let read: Document = serde_json::from_slice(&json).unwrap();
        let kept = region.change();
        assert!(diff(&doc, &read).is_empty(), "{}: a document read back is the same one", case.id);
        let costs = [
            json.len() as u128,
            made.bytes_allocated as u128,
            made.allocations as u128,
            least(|| drop(render(page, &ctx))),
            least(|| drop(serde_json::from_slice::<Document>(&json).unwrap())),
            (kept.bytes_allocated - kept.bytes_deallocated) as u128,
            least(|| drop(normalise(&doc))),
        ];
        for (w, c) in worst.iter_mut().zip(costs) {
            if c > w.0 {
                *w = (c, case.id.clone());
            }
        }
    }
    let most = [
        ("a document's bytes", b.document_bytes as u128),
        ("the bytes a render allocates", b.render_allocated_bytes as u128),
        ("a render's allocations", b.render_allocations as u128),
        ("a render's microseconds", b.render_micros),
        ("microseconds to read a document", b.read_micros),
        ("the memory a document holds", b.read_allocated_bytes as u128),
        ("microseconds to lay a document out", b.layout_micros),
    ];
    let mut over = Vec::new();
    println!("the catalogue's memory: {catalogue} of {}", b.catalogue_bytes);
    if catalogue > b.catalogue_bytes {
        over.push("the catalogue's memory".to_owned());
    }
    for ((what, most), (cost, case)) in most.into_iter().zip(&worst) {
        println!("{what}: {cost} of {most} ({case})");
        // Times are only held to the budget in a release build: a debug build says nothing.
        if *cost > most && !(cfg!(debug_assertions) && what.contains("microseconds")) {
            over.push(format!("{what}: {cost}, the most is {most} ({case})"));
        }
    }
    assert!(over.is_empty(), "over budget:\n{}", over.join("\n"));
}
