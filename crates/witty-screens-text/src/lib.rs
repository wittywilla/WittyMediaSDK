// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Shapes, measures and breaks text for [`witty_screens::Stage`], with right-to-left and every script
//! the fonts have. Every app, the editor and `witty screens draw` measure with this, so a line breaks
//! in the same place everywhere.
//!
//! The apps bring their own letters (Inter, under the SIL Open Font License: `fonts/OFL.txt`), so
//! text is the same width on every platform. The system's fonts are only for scripts Inter lacks.

use std::collections::HashMap;
use std::sync::Arc;

use parley::fontique::Blob;
use parley::{FontContext, FontFamily, FontWeight, Layout, LayoutContext, LineHeight, StyleProperty};
use witty_screens::scene::{TextMeasure, TextSize, TextStyle};

/// The family every app draws with.
pub const FAMILY: &str = "Inter";

/// The fonts, as files an app or a browser loads: name, then bytes.
pub const FONTS: [(&str, &[u8]); 2] =
    [("Inter-Regular.ttf", include_bytes!("../fonts/Inter-Regular.ttf")), ("Inter-Bold.ttf", include_bytes!("../fonts/Inter-Bold.ttf"))];

/// Layouts kept before the oldest half goes. A busy screen has a few hundred.
const KEEP: usize = 2048;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    size: u32,
    line: u32,
    weight: u16,
    width: u32,
}

/// Text shaped with the apps' fonts. Keep one for as long as the app runs: shaping is the costly part,
/// and what was shaped is kept.
pub struct Text {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    done: HashMap<Key, (u64, Arc<Layout<()>>)>,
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
    /// Text broken into lines no wider than `width`.
    pub fn layout(&mut self, text: &str, style: &TextStyle, width: f32) -> Arc<Layout<()>> {
        let key = Key {
            text: text.to_owned(),
            size: style.size.to_bits(),
            line: style.line.to_bits(),
            weight: style.weight,
            width: width.to_bits(),
        };
        self.uses += 1;
        if let Some((used, layout)) = self.done.get_mut(&key) {
            *used = self.uses;
            return layout.clone();
        }
        let layout = Arc::new(self.shape(text, style, width));
        if self.done.len() >= KEEP {
            let mut used: Vec<u64> = self.done.values().map(|(used, _)| *used).collect();
            used.sort_unstable();
            let oldest = used[used.len() / 2];
            self.done.retain(|_, (used, _)| *used > oldest);
        }
        self.done.insert(key, (self.uses, layout.clone()));
        layout
    }

    fn shape(&mut self, text: &str, style: &TextStyle, width: f32) -> Layout<()> {
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(FontFamily::named(FAMILY));
        builder.push_default(if style.line > 0.0 { LineHeight::Absolute(style.line) } else { LineHeight::FontSizeRelative(1.3) });
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight.into())));
        let mut layout = builder.build(text);
        layout.break_all_lines(Some(width));
        layout
    }
}

impl TextMeasure for Text {
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32, lines: u32) -> TextSize {
        if text.is_empty() {
            return TextSize::default();
        }
        let layout = self.layout(text, style, width);
        let shown = (layout.len() as u32).min(lines.max(1));
        // A text cut short is as wide as the box, for its ellipsis; rounded up, as a box a hair
        // narrower than its text would break it.
        let wide = if (layout.len() as u32) > shown { width } else { layout.width().ceil().min(width.ceil()) };
        TextSize { width: wide, lines: shown }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_screens::scene::Family;

    fn style(size: f32) -> TextStyle {
        TextStyle { size, line: size * 1.3, weight: 400, family: Family::Body }
    }

    #[test]
    fn long_text_breaks_and_stops_at_its_lines() {
        let mut text = Text::default();
        let words = "A long title that can't possibly fit on one short line";
        let one = text.measure(words, &style(16.0), 120.0, 1);
        assert_eq!((one.lines, one.width), (1, 120.0));
        assert_eq!(text.measure(words, &style(16.0), 120.0, 2).lines, 2);
        assert!(text.measure(words, &style(16.0), 120.0, 99).lines > 2);
        let short = text.measure("Play", &style(16.0), 300.0, 1);
        assert!(short.width > 20.0 && short.width < 60.0, "{short:?}");
        assert!(text.measure("Play", &style(32.0), 300.0, 1).width > short.width * 1.8);
        assert_eq!(text.measure("", &style(16.0), 100.0, 1), TextSize::default());
        assert!(text.layout("שלום עולם", &style(16.0), 300.0).is_rtl());
    }
}
