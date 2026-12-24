// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Device profiles: what a page has to fit, and the numbers a renderer lays it out with. The
//! profiles are data (`schemas/sdui/9/catalogue/profiles.json`); this is the arithmetic.
//!
//! Sizes are in points: what platforms call points, dp or CSS pixels.

use crate::Shell;
use crate::catalogue::{lists, profiles};
use std::collections::BTreeMap;

wire! {
    /// A width and a height, in points.
    Viewport {
        /// Across.
        width: i64,
        /// Down.
        height: i64,
        ;
    }
}

wire! {
    /// The margin content keeps inside.
    Insets {
        /// At the top.
        top: i64,
        /// At the right.
        right: i64,
        /// At the bottom.
        bottom: i64,
        /// At the left.
        left: i64,
        ;
    }
}

wire! {
    /// How big one card style is.
    CardMetrics {
        /// Its shape.
        shape: String,
        /// Its width by card size: s, m, l.
        width: BTreeMap<String, i64>,
        ;
        /// Its picture's aspect ratio, which gives the height.
        aspect: String,
        /// How many medium cards a grid has across, where grids don't follow the window.
        columns: i64,
    }
}

wire! {
    /// How much of a page one device is sent at once.
    Budget {
        /// The most sections.
        max_sections: usize,
        /// How many of them arrive with their items; the rest are asked for as they near the screen.
        eager_sections: usize,
        /// The most items of a row's first page.
        shelf_items: usize,
        /// The most of a grid's.
        grid_items: usize,
        /// The most of a list's.
        list_items: usize,
        /// The size of each page after.
        page_size: usize,
        /// The most titles a Hero goes through.
        hero_items: usize,
        /// The most copies of a repeated section.
        repeats: usize,
        ;
    }
}

wire! {
    /// The most characters of each kind of text.
    TextLimits {
        /// A title.
        title: usize,
        /// A subtitle.
        subtitle: usize,
        /// A synopsis.
        synopsis: usize,
        /// How much of an overview to show until More is pressed; a title's page is sent all of it.
        overview: usize,
        ;
    }
}

wire! {
    /// Where the Dock goes.
    DockMetrics {
        /// "bottom", a bar across the foot of the screen, or "sheet", behind an Options button.
        placement: String,
        /// How tall the bar is.
        height: i64,
        /// The size of the key legend's text.
        hint_size: i64,
        ;
    }
}

wire! {
    /// A device profile.
    Layout {
        /// tv, phone, tablet, desktop, web or headset.
        form_factor: String,
        /// How many picture pixels a point is.
        scale: i64,
        /// compact (under 600 points wide), medium (840), expanded (1200) or large.
        breakpoint: String,
        /// The margin content keeps inside.
        safe_area: Insets,
        /// Whether focus is the only pointer.
        focus_engine: bool,
        /// compact, comfortable or spacious.
        density: String,
        /// Each step of spacing.
        spacing: BTreeMap<String, i64>,
        /// The size of each role of text.
        text: BTreeMap<String, i64>,
        /// The size of each card style.
        cards: BTreeMap<String, CardMetrics>,
        /// The size of a Hero.
        hero: Viewport,
        /// How much of the next card shows at the end of a row, as a fraction of it.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        peek: f64,
        /// Where the Dock goes.
        dock: DockMetrics,
        /// The widths pictures are asked for at.
        image_widths: Vec<i64>,
        /// How much is sent at once.
        budget: Budget,
        /// How long texts may be.
        text_limits: TextLimits,
        /// Whether the device can open a web page.
        external_links: bool,
        ;
        /// Tells devices of one form factor apart: hd and 4k for a television.
        class: String,
        /// The screen, where it is known.
        canvas: Viewport,
        /// The person asked for less motion.
        reduced_motion: bool,
        /// Sections were left out to fit the budget.
        truncated: bool,
        /// The look it was made for and how the app's frame is drawn with it.
        shell: Option<Shell>,
    }
}

/// The profile of a form factor and class. One that isn't known gets the web's; a television's
/// class that isn't known, the smaller one's.
pub fn profile_for(form_factor: &str, class: &str) -> Layout {
    let profiles = profiles();
    profiles.get(&format!("{form_factor}-{class}")).or_else(|| profiles.get(form_factor)).unwrap_or(&profiles["web"]).clone()
}

/// The name of a window's width in points.
pub fn breakpoint(width: i64) -> &'static str {
    match width {
        ..600 => "compact",
        600..840 => "medium",
        840..1200 => "expanded",
        _ => "large",
    }
}

impl Layout {
    /// The profile for a window of this size. A television's canvas is fixed.
    #[must_use]
    pub fn with_viewport(mut self, v: &Viewport) -> Self {
        if self.form_factor != "tv" && v.width > 0 {
            self.breakpoint = breakpoint(v.width).into();
            self.canvas = v.clone();
        }
        self
    }

    /// The profile at another density: compact takes a quarter off the spacing, spacious adds one.
    #[must_use]
    pub fn with_density(mut self, density: &str) -> Self {
        if density == self.density || !lists().densities.iter().any(|d| d == density) {
            return self;
        }
        let percent = match density {
            "compact" => 75,
            "spacious" => 125,
            _ => 100,
        };
        self.density = density.into();
        self.spacing = profile_for(&self.form_factor, &self.class).spacing;
        for v in self.spacing.values_mut() {
            *v = *v * percent / 100 / 2 * 2;
        }
        self
    }

    /// One step of spacing.
    pub fn space(&self, step: &str) -> i64 {
        self.spacing.get(step).copied().unwrap_or(0)
    }

    /// The picture width a card this wide asks for: the smallest that covers it, or the largest.
    pub fn image_width(&self, points: i64) -> i64 {
        self.image_width_at(points, self.scale)
    }

    /// The width of a picture behind text that spans a window this wide: at most twice the
    /// width, since a third pixel per point under a scrim is never worth its bytes.
    pub fn backdrop_width(&self, points: i64) -> i64 {
        self.image_width_at(points, self.scale.min(2))
    }

    fn image_width_at(&self, points: i64, scale: i64) -> i64 {
        let want = points * scale.max(1);
        self.image_widths.iter().copied().find(|w| *w >= want).or(self.image_widths.last().copied()).unwrap_or(want)
    }

    /// The gap between cards.
    pub fn card_gap(&self) -> i64 {
        if self.breakpoint == "compact" { self.space("s") + self.space("xs") } else { self.space("m") }
    }

    /// How many columns a grid of these cards has: a television's fixed count, or as many as
    /// fit, and at least two (three for cards under 130 points, one for those that would be far too narrow).
    pub fn grid_columns(&self, style: &str, size: &str) -> i64 {
        let Some(m) = self.cards.get(style) else { return 0 };
        if m.columns > 0 {
            return match size {
                "s" => m.columns + 1,
                "l" => m.columns - 1,
                _ => m.columns,
            };
        }
        let card = m.width.get(size).copied().unwrap_or(0);
        if card <= 0 {
            return 0;
        }
        // Two on a narrow screen, unless that makes them less than two thirds as wide as the look has them.
        let two = (self.content_width() - self.card_gap()) / 2;
        let least = if card < 130 {
            3
        } else if two * 3 < card * 2 {
            1
        } else {
            2
        };
        ((self.content_width() + self.card_gap()) / (card + self.card_gap())).max(least)
    }

    /// The window's width: what the app said, else the usual for its breakpoint.
    pub fn window_width(&self) -> i64 {
        match self.breakpoint.as_str() {
            _ if self.canvas.width > 0 => self.canvas.width,
            "compact" => 390,
            "medium" => 720,
            "expanded" => 1024,
            _ => 1440,
        }
    }

    /// The width a page's sections have to themselves.
    pub fn content_width(&self) -> i64 {
        let sides = self.safe_area.left + self.safe_area.right;
        self.window_width() - if sides > 0 { sides } else { 2 * self.side_margin() }
    }

    /// The margin at each side of a page: the safe area's on a television, the l spacing on a
    /// computer, and the m spacing on a phone or tablet.
    pub fn side_margin(&self) -> i64 {
        if self.safe_area.left + self.safe_area.right > 0 {
            self.safe_area.left
        } else {
            self.space(if matches!(self.form_factor.as_str(), "desktop" | "web") { "l" } else { "m" })
        }
    }

    /// How many grey placeholders a row of cards this wide shows while it loads.
    pub fn placeholders(&self, card: i64) -> i64 {
        if card <= 0 {
            return 0;
        }
        let gap = self.card_gap();
        ((self.content_width() + gap) / (card + gap) + 1).clamp(1, self.budget.shelf_items.max(1) as i64)
    }
}

/// The height of a picture of this width and aspect ratio ("16/9").
pub fn aspect_height(width: i64, aspect: &str) -> i64 {
    let ratio = aspect.split_once('/').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?)));
    match ratio {
        Some((w, h)) if w > 0.0 && h > 0.0 => (width as f64 * h / w).round() as i64,
        _ => width,
    }
}

/// Cuts a text to at most `limit` characters, at a space near the end when there is one, and
/// adds an ellipsis. Every renderer that shortens text itself uses this rule.
pub fn truncate(s: &str, limit: usize) -> String {
    let s = s.trim();
    // Bytes are at least characters, so a short string is no longer than the limit in either.
    if limit == 0 || s.len() <= limit || s.char_indices().nth(limit).is_none() {
        return s.into();
    }
    let end = limit - 1;
    let lo = end.saturating_sub(19).max(1);
    let space = s.char_indices().enumerate().skip(lo).take((end + 1).saturating_sub(lo)).filter(|(_, (_, c))| *c == ' ').last();
    let cut = match space {
        Some((_, (at, _))) => at,
        None => s.char_indices().nth(end).map_or(s.len(), |(at, _)| at),
    };
    let mut kept = s[..cut].trim_end_matches([' ', ',', '.', ';', ':', '-', '–', '—']).to_owned();
    kept.push('…');
    kept
}
