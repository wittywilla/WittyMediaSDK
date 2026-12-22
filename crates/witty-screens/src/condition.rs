// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Conditions: when a section, a variant or a menu entry is shown.

use crate::{Condition, RenderContext, catalogue::catalogue};

impl Condition {
    /// Whether nothing is asked, so it always holds.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the answer depends on the time, so a page that asks isn't kept for long.
    pub fn uses_clock(&self) -> bool {
        !self.time_from.is_empty()
            || !self.time_to.is_empty()
            || !self.weekday.is_empty()
            || self.not.as_ref().is_some_and(|c| c.uses_clock())
            || self.all.iter().chain(&self.any).any(Self::uses_clock)
    }
}

/// Whether a condition holds for whoever a page is rendered for.
pub fn evaluate(c: &Condition, ctx: &RenderContext<'_>) -> bool {
    let within = |list: &[String], v: &str| list.is_empty() || list.iter().any(|x| x == v);
    let has = |list: &[String], v: &str| v.is_empty() || list.iter().any(|x| x == v);
    c.all.iter().all(|x| evaluate(x, ctx))
        && (c.any.is_empty() || c.any.iter().any(|x| evaluate(x, ctx)))
        && c.not.as_ref().is_none_or(|x| !evaluate(x, ctx))
        && within(&c.form_factor, &ctx.profile.form_factor)
        && within(&c.platform, &ctx.platform)
        && within(&c.profile_kind, &ctx.profile_kind)
        && c.admin.is_none_or(|a| a == ctx.admin)
        && has(&ctx.features, &c.feature)
        && has(&ctx.modules, &c.module)
        && has(&ctx.tools, &c.tool)
        && (c.can.is_empty() || !ctx.cannot.contains(&c.can))
        && has(&ctx.library_kinds, &c.has_library)
        && (c.library_kind.is_empty() || ctx.var("libraryKind") == c.library_kind)
        && has(&ctx.capabilities, &c.capability)
        && (c.flag.is_empty() || ctx.flags.get(&c.flag).copied().unwrap_or(false))
        && width(c, ctx.viewport.width)
        && clock(c, ctx)
        && (c.locale.is_empty() || locale_matches(&ctx.locale, &c.locale))
}

fn width(c: &Condition, w: i64) -> bool {
    w <= 0 || ((c.min_width <= 0 || w >= c.min_width) && (c.max_width <= 0 || w <= c.max_width))
}

fn clock(c: &Condition, ctx: &RenderContext<'_>) -> bool {
    let now = &ctx.now;
    if !c.weekday.is_empty() {
        let today = &catalogue().lists.weekdays[usize::from(now.weekday().to_sunday_zero_offset() as u8)];
        if !c.weekday.contains(today) {
            return false;
        }
    }
    if c.time_from.is_empty() && c.time_to.is_empty() {
        return true;
    }
    let now = i64::from(now.hour()) * 60 + i64::from(now.minute());
    let from = parse_clock(&c.time_from).unwrap_or(0);
    let to = parse_clock(&c.time_to).unwrap_or(24 * 60);
    // A range from later to earlier passes midnight.
    if from <= to { (from..to).contains(&now) } else { now >= from || now < to }
}

fn parse_clock(s: &str) -> Option<i64> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (i64, i64) = (h.parse().ok()?, m.parse().ok()?);
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some(h * 60 + m)
}

fn locale_matches(have: &str, want: &str) -> bool {
    let (have, want) = (have.to_lowercase(), want.to_lowercase());
    have == want || have.strip_prefix(&want).is_some_and(|rest| rest.starts_with(['-', '_']))
}
