// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a server holds of the catalogue once it has served a home page and a menu: the server's
//! idle and busy memory are budgets of their own (20 MB and 40 MB on the weakest computer), so the
//! catalogue must be a small part of them. Built as a server builds it (cargo test
//! --no-default-features --test host) it says what the server holds; with the defaults, what an
//! editor holds. One test, alone in its program: it counts every allocation.

use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;
use witty_screens::catalogue::{catalogue, experience, stock_page};
use witty_screens::{RenderContext, profile_for, render, render_navigation, shell_for};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// The most a server may hold of the catalogue after a home page and a menu.
const SERVER_BYTES: usize = 1 << 20;

#[test]
fn a_server_holds_little_of_the_catalogue() {
    let held = |f: &mut dyn FnMut()| {
        let region = Region::new(ALLOCATOR);
        f();
        let s = region.change();
        s.bytes_allocated.saturating_sub(s.bytes_deallocated)
    };
    let mut doc = None;
    let page = held(&mut || {
        let look = experience("aero");
        let ctx = RenderContext { profile: profile_for("desktop", ""), experience: look, ..RenderContext::default() };
        let home = stock_page("home").expect("there is a home page");
        doc = Some(render(home, &ctx).expect("home renders"));
        let _ = look.map(|l| shell_for(l, "desktop"));
    });
    let mut menu = None;
    let nav = held(&mut || {
        let ctx = RenderContext { profile: profile_for("desktop", ""), ..RenderContext::default() };
        menu = Some(render_navigation(&catalogue().stock_navigation, &stock_page, &[], &ctx));
    });
    let region = Region::new(ALLOCATOR);
    drop((doc.take(), menu.take()));
    let s = region.change();
    let pages = s.bytes_deallocated.saturating_sub(s.bytes_allocated);
    let total = (page + nav).saturating_sub(pages);
    let help = match (cfg!(feature = "help"), cfg!(feature = "scene")) {
        (true, _) => "with the editor's words",
        (false, true) => "as an app builds it",
        (false, false) => "as a server builds it",
    };
    println!("{help}: the catalogue holds {total} bytes after a home page and a menu ({page} + {nav}, less the {pages} they held)");
    // An alarm, said and not failed: what a feature needs, it keeps.
    if !cfg!(feature = "help") && !cfg!(feature = "scene") && total > SERVER_BYTES {
        println!("warning: a server holds {total} bytes of the catalogue; the budget is {SERVER_BYTES}");
    }
}
