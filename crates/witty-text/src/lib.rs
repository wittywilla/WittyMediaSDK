//! Shapes, measures and breaks text, with right-to-left and every script the fonts have.

pub mod flow;
mod lent;

pub use lent::{Lent, font_file, lend};

use std::collections::HashMap;
use std::sync::Arc;

use parley::fontique::{Blob, FontInfoOverride};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontFamilyName, FontStyle, FontWeight, Layout, LayoutContext,
    LineHeight, OverflowWrap, StyleProperty,
};
use witty_scene::{Align, Family, TextMeasure, TextSize, TextStyle};

/// The app brings its own letters, so text is the same width on every platform. The system's fonts are only for
/// scripts these don't have.
const INTER: &str = "Inter";
const NARROW: &str = "Witty Narrow";
const MONO: &str = "Witty Mono";
const SERIF: &str = "Witty Serif";
/// WittyScreens' own letters, the same in every app and in a browser: Inter has a weight axis from 100 to 900, and the
/// others are a guide's.
const FONTS: [(&str, &[u8]); 5] = [
    (INTER, witty_screens_assets::INTER),
    (NARROW, witty_screens_assets::NARROW),
    (NARROW, witty_screens_assets::NARROW_BOLD),
    (MONO, witty_screens_assets::MONO),
    (SERIF, witty_screens_assets::SERIF),
];

/// One face of a family that a theme brings.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    /// 100 to 900. `None`: what the file says.
    pub weight: Option<u16>,
    pub italic: bool,
    /// An OpenType or TrueType font.
    pub data: Arc<Vec<u8>>,
}

/// The families a theme sets text in, best first, and the faces it brings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typefaces {
    pub display: Vec<String>,
    pub body: Vec<String>,
    pub mono: Vec<String>,
    pub faces: Vec<Face>,
}

/// What each of a theme's kinds of text is set in now.
#[derive(Debug, PartialEq)]
struct Worn {
    display: String,
    body: String,
    mono: String,
}

/// Layouts kept before the oldest half goes. A busy screen has a few hundred.
const KEEP: usize = 2048;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    size: u32,
    line: u32,
    weight: u16,
    italic: bool,
    family: Family,
    align: Align,
    lines: usize,
    width: u32,
}

pub struct Text {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    done: HashMap<Key, (u64, Arc<Layout<()>>)>,
    uses: u64,
    worn: Worn,
    /// The faces of the theme that is worn.
    theme: Vec<Face>,
    /// Which state of the lent letters is in `fonts`.
    lent: u64,
}

/// Adds the app's own letters, by the names they go by here.
fn own(fonts: &mut FontContext) {
    for (family, font) in FONTS {
        let named = FontInfoOverride { family_name: Some(family), ..FontInfoOverride::default() };
        fonts.collection.register_fonts(Blob::new(Arc::new(font)), Some(named));
    }
}

impl Default for Text {
    fn default() -> Self {
        let mut fonts = FontContext::new();
        own(&mut fonts);
        let worn = Worn { display: INTER.into(), body: INTER.into(), mono: MONO.into() };
        Self { fonts, layouts: LayoutContext::new(), done: HashMap::new(), uses: 0, worn, theme: Vec::new(), lent: 0 }
    }
}

impl Text {
    /// Sets text in a theme's typefaces from now on. What was laid out before has to be laid out again.
    ///
    /// Of the families a theme names, only those it brings and the app's own are used, and the general ones for the app's
    /// own of that kind: a system's fonts are other ones on each system, and the app looks the same on all of them.
    pub fn wear(&mut self, faces: &Typefaces) {
        self.theme.clone_from(&faces.faces);
        let brought = self.stock();
        let first = |families: &[String], otherwise: &str| {
            let known = families.iter().find_map(|family| {
                if let Some(brought) = brought.iter().find(|brought| brought.eq_ignore_ascii_case(family)) {
                    return Some(brought.as_str());
                }
                if let Some((own, _)) = FONTS.iter().find(|(own, _)| own.eq_ignore_ascii_case(family)) {
                    return Some(*own);
                }
                match family.as_str() {
                    "serif" | "ui-serif" => Some(SERIF),
                    "monospace" | "ui-monospace" => Some(MONO),
                    "sans-serif" | "system-ui" | "ui-sans-serif" => Some(INTER),
                    _ => None,
                }
            });
            known.unwrap_or(otherwise).to_owned()
        };
        let body = first(&faces.body, INTER);
        self.worn = Worn { display: first(&faces.display, &body), mono: first(&faces.mono, MONO), body };
    }

    /// Puts together the letters there are to set text in: the app's own, the theme's and the lent ones.
    /// Answers the families the theme brought.
    fn stock(&mut self) -> Vec<String> {
        self.done.clear();
        self.fonts.collection.clear();
        own(&mut self.fonts);
        let mut brought = Vec::new();
        for face in &self.theme {
            // A theme may not stand in for the app's own letters: what isn't the theme's is set in those.
            let taken = FONTS.iter().any(|(family, _)| family.eq_ignore_ascii_case(&face.family));
            if !taken && register(&mut self.fonts, &face.family, face) {
                brought.push(face.family.clone());
            }
        }
        self.lent = lent::add(&mut self.fonts);
        brought
    }

    /// Takes in letters that were lent or given back since the last time.
    fn catch_up(&mut self) {
        if self.lent != lent::state() {
            self.stock();
        }
    }

    /// Text broken into lines no wider than `max_width`, ending in an ellipsis when there is more than fits.
    pub fn layout(&mut self, text: &str, style: &TextStyle, max_width: f32) -> Arc<Layout<()>> {
        self.catch_up();
        let key = Key {
            text: text.to_owned(),
            size: style.size.to_bits(),
            line: style.line.to_bits(),
            weight: style.weight,
            italic: style.italic,
            family: style.family,
            align: style.align,
            lines: style.max_lines,
            width: max_width.to_bits(),
        };
        self.uses += 1;
        if let Some((used, layout)) = self.done.get_mut(&key) {
            *used = self.uses;
            return layout.clone();
        }
        let parted = isolated(text);
        let text: &str = &parted;
        let mut layout = self.shape(text, style, max_width);
        if layout.len() > style.max_lines {
            layout = self.shorten(text, style, max_width, &layout);
        }
        let layout = Arc::new(layout);
        if self.done.len() >= KEEP {
            let mut used: Vec<u64> = self.done.values().map(|(used, _)| *used).collect();
            used.sort_unstable();
            let oldest = used[used.len() / 2];
            self.done.retain(|_, (used, _)| *used > oldest);
        }
        self.done.insert(key, (self.uses, layout.clone()));
        layout
    }

    /// The families a text of this kind is set in, best first: a letter the first hasn't comes from the next.
    fn families(&self, family: Family) -> FontFamily<'static> {
        let one = |name: &str| FontFamilyName::named(name).into_owned();
        let names = match family {
            Family::Body => vec![one(&self.worn.body)],
            Family::Display => vec![one(&self.worn.display)],
            Family::Mono => vec![one(&self.worn.mono)],
            Family::Narrow => vec![one(NARROW)],
            Family::Serif => vec![one(SERIF)],
            Family::Book(id) => vec![one(&lent::name(id)), one(SERIF), one(INTER)],
        };
        FontFamily::List(names.into())
    }

    fn shape(&mut self, text: &str, style: &TextStyle, max_width: f32) -> Layout<()> {
        let family = self.families(style.family);
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(family);
        builder.push_default(if style.line > 0.0 {
            LineHeight::Absolute(style.line)
        } else {
            LineHeight::FontSizeRelative(1.3)
        });
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight.into())));
        if style.italic {
            builder.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        // A word wider than the box is broken, so that it wraps or is cut and never runs into what stands beside it.
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::BreakWord));
        let mut layout = builder.build(text);
        // Lines are placed as they're broken, so this has to come first.
        let align = match style.align {
            Align::Start => Alignment::Start,
            Align::Center => Alignment::Center,
            Align::Left => Alignment::Left,
            Align::Right => Alignment::Right,
        };
        layout.set_alignment(align, AlignmentOptions::default());
        layout.break_all_lines(Some(max_width));
        layout
    }

    fn shorten(&mut self, text: &str, style: &TextStyle, max_width: f32, full: &Layout<()>) -> Layout<()> {
        let last = style.max_lines.saturating_sub(1);
        // The last line goes on to its edge, into a word that doesn't fit whole: "The Extraor…", not "The…". Its spaces
        // don't break, so what is too long shows as one line too many.
        let from = full.get(last).map_or(0, |line| line.text_range().start);
        let end = full.get(last + 1).or_else(|| full.get(last)).map_or(0, |line| line.text_range().end);
        // Cuts are between characters; the longest that fits is found by halving.
        let cuts: Vec<usize> = text.char_indices().map(|(at, _)| at).take_while(|at| *at <= end).collect();
        let (mut low, mut high) = (0, cuts.len().saturating_sub(1));
        let mut best = None;
        while low <= high {
            let middle = (low + high) / 2;
            let cut = cuts.get(middle).copied().unwrap_or(0);
            let kept = text[..cut].trim_end();
            let (before, line) = kept.split_at(from.min(kept.len()));
            let shorter = self.shape(&format!("{before}{}…", line.replace(' ', "\u{a0}")), style, max_width);
            if shorter.len() <= style.max_lines {
                best = Some(shorter);
                low = middle + 1;
            } else if middle == 0 {
                break;
            } else {
                high = middle - 1;
            }
        }
        best.unwrap_or_else(|| self.shape("…", style, max_width))
    }
}

impl TextMeasure for Text {
    fn measure(&mut self, text: &str, style: &TextStyle, max_width: f32) -> TextSize {
        let layout = self.layout(text, style, max_width);
        // Rounded up: a box a hair narrower than its text would wrap it.
        TextSize { width: layout.width().ceil(), height: layout.height().ceil(), lines: layout.len() as u32 }
    }
}

/// Adds a face to a family of this name. False: its bytes are no font.
fn register(fonts: &mut FontContext, family: &str, face: &Face) -> bool {
    let named = FontInfoOverride {
        family_name: Some(family),
        weight: face.weight.map(|weight| FontWeight::new(weight.into())),
        style: face.italic.then_some(FontStyle::Italic),
        ..FontInfoOverride::default()
    };
    let data: Arc<Vec<u8>> = face.data.clone();
    !fonts.collection.register_fonts(Blob::new(data), Some(named)).is_empty()
}

/// What joins the parts of a line: a title, its year, how long it is.
const JOIN: &str = " · ";

/// Right-to-left text among other parts of a line keeps to itself: each part is isolated (U+2068 and U+2069), so the
/// digits and dashes of its neighbours aren't moved. Text with nothing right-to-left in it is left alone.
fn isolated(text: &str) -> std::borrow::Cow<'_, str> {
    let right_to_left = |c: char| matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF);
    if !text.contains(JOIN) || !text.chars().any(right_to_left) {
        return text.into();
    }
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| line.split(JOIN).map(|part| format!("\u{2068}{part}\u{2069}")).collect::<Vec<_>>().join(JOIN))
        .collect();
    lines.join("\n").into()
}

#[cfg(test)]
mod isolation {
    #[test]
    fn each_part_of_a_mixed_line_keeps_its_own_order() {
        assert_eq!(super::isolated("2018 · 2 hr"), "2018 · 2 hr");
        assert_eq!(
            super::isolated("\u{05d0}\u{05d1} · 2018"),
            "\u{2068}\u{05d0}\u{05d1}\u{2069} · \u{2068}2018\u{2069}"
        );
        assert_eq!(super::isolated("\u{05d0} 00-made-up-2019"), "\u{05d0} 00-made-up-2019");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_scene::Rgba;

    #[test]
    fn long_text_is_cut_to_its_lines_and_rtl_is_seen() {
        let mut text = Text::default();
        let style = TextStyle::new(16.0, Rgba([255; 4]));
        let words = "A long title that can't possibly fit on one short line";
        assert_eq!(text.layout(words, &style, 120.0).len(), 1);
        assert_eq!(text.layout(words, &style.lines(2), 120.0).len(), 2);
        assert!(text.measure(words, &style, 120.0).width <= 120.0);
        assert!(text.layout(words, &style.lines(99), 120.0).len() > 2);
        assert!(text.measure("Unbreakablyverylongsingleword", &style, 80.0).width <= 80.0);
        assert!(text.layout("שלום עולם", &style, 300.0).is_rtl());
        // A cut line goes on to its edge, also into a long word.
        for lines in [1, 2] {
            let cut = text.layout("The Extraordinary Lighthousekeepers", &style.lines(lines), 110.0);
            let line = cut.lines().last().unwrap();
            assert!(line.metrics().advance > 80.0, "{} on {lines}", line.metrics().advance);
        }
        let mut first = |style| {
            let layout = text.layout("Play", &style, 300.0);
            layout.lines().next().and_then(|line| line.items().next()).map(|item| match item {
                parley::PositionedLayoutItem::GlyphRun(run) => run.offset(),
                _ => 0.0,
            })
        };
        assert_eq!(first(style), Some(0.0));
        assert!(first(style.centered()).unwrap() > 100.0);
        assert_eq!(text.measure("", &style, 100.0).width, 0.0);
    }

    #[test]
    fn each_family_has_letters_of_its_own_and_a_themes_are_worn_until_the_next_one() {
        let mut text = Text::default();
        let style = |family| TextStyle { family, ..TextStyle::new(16.0, Rgba([255; 4])) };
        let wide = |text: &mut Text, family| text.measure("Illuminating", &style(family), 1000.0).width;
        let all = [Family::Body, Family::Narrow, Family::Mono, Family::Serif].map(|family| wide(&mut text, family));
        let [body, narrow, mono, serif] = all;
        assert!(narrow < body && mono > body && serif != body, "{all:?}");
        assert_eq!(wide(&mut text, Family::Display), body);

        let face = |family: &str, data: &[u8]| Face {
            family: family.into(),
            weight: None,
            italic: false,
            data: Arc::new(data.to_vec()),
        };
        text.wear(&Typefaces {
            display: vec!["Sky".into(), "Inter".into()],
            body: vec!["Never Heard Of".into(), "serif".into()],
            mono: Vec::new(),
            faces: vec![
                face("Sky", witty_screens_assets::MONO),
                face("Inter", witty_screens_assets::MONO),
                face("Broken", b"no font"),
            ],
        });
        assert_eq!(wide(&mut text, Family::Display), mono);
        assert_eq!(wide(&mut text, Family::Body), serif);
        text.wear(&Typefaces { body: vec!["Inter".into()], ..Typefaces::default() });
        assert_eq!((wide(&mut text, Family::Display), wide(&mut text, Family::Body)), (body, body));
    }
}
