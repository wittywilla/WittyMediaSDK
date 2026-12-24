// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Shapes, measures and breaks text for [`witty_screens::Stage`], with right-to-left and every script
//! the fonts have. Every app, the editor and `witty screens draw` use this, so a line breaks in the
//! same place everywhere.
//!
//! Measuring and painting come from one [`Laid`] text: what [`TextMeasure`] answers is the size of
//! exactly what [`Text::layout`] gives an app to paint, ellipsis and all.
//!
//! The apps bring their own letters (Inter, under the SIL Open Font License, from witty-screens-assets), so
//! text is the same width on every platform. The system's fonts are only for scripts Inter lacks.

use std::collections::HashMap;
use std::sync::Arc;

pub use parley;
use parley::fontique::Blob;
use parley::{FontContext, FontFamily, FontStyle, FontWeight, Layout, LayoutContext, LineHeight, StyleProperty};
use witty_screens::scene::{Family, TextMeasure, TextSize, TextStyle};

/// The family every app draws with.
pub const FAMILY: &str = "Inter";

/// The fonts, as files an app loads: name, then bytes. Inter with a weight axis from 100 to 900, its
/// optical size held at 14, so text is measured at the weight it is drawn with, whatever that is. A
/// browser loads the same font as witty-screens-assets' `fonts/Inter.woff2`. The rest are a guide's.
pub const FONTS: [(&str, &[u8]); 5] = [
    ("Inter.ttf", witty_screens_assets::INTER),
    ("Narrow.ttf", witty_screens_assets::NARROW),
    ("Narrow-Bold.ttf", witty_screens_assets::NARROW_BOLD),
    ("Mono.ttf", witty_screens_assets::MONO),
    ("Serif.ttf", witty_screens_assets::SERIF),
];

/// Texts kept before the oldest half goes. A busy screen has a few hundred.
const KEEP: usize = 2048;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    size: u32,
    line: u32,
    weight: u16,
    family: Family,
    italic: bool,
    width: u32,
    lines: u32,
}

/// A text broken into lines, as it is painted: when it had more lines than it may, the last ends in
/// an ellipsis.
pub struct Laid {
    /// What is shown: the text, or the part of it that fits and an ellipsis.
    pub shown: String,
    /// Its glyphs, placed. Each line's `text_range` is into `shown`.
    pub layout: Layout<()>,
    /// Whether it was cut short.
    pub cut: bool,
}

impl Laid {
    /// The text of each line.
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.layout.lines().map(|l| self.shown[l.text_range()].trim_end_matches(['\n', '\r']))
    }
}

/// Text shaped with the apps' fonts. Keep one for as long as the app runs: shaping is the costly part,
/// and what was shaped is kept.
pub struct Text {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    done: HashMap<Key, (u64, Arc<Laid>)>,
    uses: u64,
}

impl Default for Text {
    fn default() -> Self {
        let mut fonts = FontContext::new();
        for (_, font) in FONTS {
            fonts.collection.register_fonts(Blob::new(Arc::new(font)), None);
        }
        Self { fonts, layouts: LayoutContext::new(), done: HashMap::new(), uses: 0 }
    }
}

impl Text {
    /// Text broken into lines no wider than `width`, at most `lines` of them (at least one).
    pub fn layout(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> Arc<Laid> {
        let lines = lines.max(1);
        let key = Key {
            text: text.to_owned(),
            size: style.size.to_bits(),
            line: style.line.to_bits(),
            weight: style.weight,
            family: style.family,
            italic: style.italic,
            width: width.to_bits(),
            lines,
        };
        self.uses += 1;
        if let Some((used, laid)) = self.done.get_mut(&key) {
            *used = self.uses;
            return laid.clone();
        }
        let full = self.shape(text, style, width);
        let laid = Arc::new(if full.len() > lines as usize {
            self.shorten(text, style, width, lines as usize, &full)
        } else {
            Laid { shown: text.to_owned(), layout: full, cut: false }
        });
        if self.done.len() >= KEEP {
            let mut used: Vec<u64> = self.done.values().map(|(used, _)| *used).collect();
            used.sort_unstable();
            let oldest = used[used.len() / 2];
            self.done.retain(|_, (used, _)| *used > oldest);
        }
        self.done.insert(key, (self.uses, laid.clone()));
        laid
    }

    fn shape(&mut self, text: &str, style: &TextStyle, width: f32) -> Layout<()> {
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(FontFamily::named(style.family.font()));
        builder.push_default(if style.line > 0.0 { LineHeight::Absolute(style.line) } else { LineHeight::FontSizeRelative(1.3) });
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight.into())));
        if style.italic {
            builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(width.is_finite().then_some(width));
        layout
    }

    /// The longest start of the text that fits in its lines with an ellipsis, found by halving.
    fn shorten(&mut self, text: &str, style: &TextStyle, width: f32, lines: usize, full: &Layout<()>) -> Laid {
        let end = full.get(lines - 1).map_or(0, |line| line.text_range().end);
        let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).take_while(|at| *at <= end).collect();
        let (mut low, mut high) = (0, cuts.len().saturating_sub(1));
        let mut best = None;
        while low <= high {
            let middle = (low + high) / 2;
            let shown = format!("{}…", text[..cuts.get(middle).copied().unwrap_or(0)].trim_end());
            let layout = self.shape(&shown, style, width);
            if layout.len() <= lines {
                best = Some(Laid { shown, layout, cut: true });
                low = middle + 1;
            } else if middle == 0 {
                break;
            } else {
                high = middle - 1;
            }
        }
        best.unwrap_or_else(|| Laid { layout: self.shape("…", style, width), shown: "…".into(), cut: true })
    }
}

impl TextMeasure for Text {
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> TextSize {
        if text.is_empty() {
            return TextSize::default();
        }
        let laid = self.layout(text, style, width, lines);
        // Rounded up: a box a hair narrower than its text would break it.
        // One line is as wide as what is drawn up to where the next thing begins: its last spaces too.
        let wide = if lines <= 1 { laid.layout.full_width() } else { laid.layout.width() };
        TextSize { width: wide.ceil().min(width.ceil()), lines: laid.layout.len() as u32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(size: f32) -> TextStyle {
        TextStyle { size, line: size * 1.3, weight: 400, family: Family::Body, italic: false }
    }

    #[test]
    fn long_text_breaks_and_ends_in_an_ellipsis_where_it_stops() {
        let mut text = Text::default();
        let words = "A long title that can't possibly fit on one short line";
        let one = text.layout(words, &style(16.0), 120.0, 1);
        assert!(one.cut && one.shown.ends_with('…') && one.layout.len() == 1, "{}", one.shown);
        assert!(one.layout.width() <= 120.0);
        let two = text.layout(words, &style(16.0), 120.0, 2);
        assert_eq!((two.layout.len(), two.lines().count()), (2, 2));
        assert!(!text.layout(words, &style(16.0), 120.0, 99).cut);
        assert_eq!(text.measure(words, &style(16.0), 120.0, 2).lines, 2);
    }

    #[test]
    fn what_is_measured_is_what_is_painted() {
        let mut text = Text::default();
        for (words, weight) in [("Sort: Title", 400), ("Sort: Title", 600), ("Continue watching", 700)] {
            let s = TextStyle { weight, ..style(14.0) };
            let wide = text.measure(words, &s, f32::INFINITY, 1);
            let laid = text.layout(words, &s, wide.width, 1);
            assert!(!laid.cut && laid.shown == words, "{words} at {weight}: {}", laid.shown);
        }
        let short = text.measure("Play", &style(16.0), 300.0, 1);
        assert!(short.width > 20.0 && short.width < 60.0, "{short:?}");
        assert_eq!(text.measure("", &style(16.0), 100.0, 1), TextSize::default());
        assert!(text.layout("שלום עולם", &style(16.0), 300.0, 1).layout.is_rtl());
    }

    /// Each kind of type is a font of its own, not one standing in for another.
    #[test]
    fn a_guides_typefaces_are_their_own() {
        let mut text = Text::default();
        let mut wide =
            |family, words: &str, weight| text.measure(words, &TextStyle { family, weight, ..style(20.0) }, f32::INFINITY, 1).width;
        let words = "The Lantern Hour";
        let [plain, narrow, serif] = [Family::Body, Family::Narrow, Family::Serif].map(|f| wide(f, words, 400));
        assert!(narrow < plain * 0.95 && serif != plain && serif > narrow, "{plain} {narrow} {serif}");
        assert!(wide(Family::Narrow, words, 700) > narrow, "bold is its own");
        assert_eq!(wide(Family::Mono, "iiii", 400), wide(Family::Mono, "WWWW", 700), "all as wide");
    }

    /// One font with every weight: 600 is its own, between 400 and 700, as a browser draws it.
    #[test]
    fn every_weight_is_measured_as_it_is_drawn() {
        let mut text = Text::default();
        let wide = |text: &mut Text, weight| text.measure("Collections", &TextStyle { weight, ..style(18.0) }, f32::INFINITY, 1).width;
        let (regular, semi, bold) = (wide(&mut text, 400), wide(&mut text, 600), wide(&mut text, 700));
        assert!(regular < semi && semi < bold, "{regular} {semi} {bold}");
        // Inter's own widths (HarfBuzz gives 94.61, 97.70, 99.22), its optical size held at 14: not a
        // system font standing in for it.
        assert!((regular - 94.61).abs() < 1.0 && (semi - 97.7).abs() < 1.0 && (bold - 99.22).abs() < 1.0, "{regular} {semi} {bold}");
    }
}
