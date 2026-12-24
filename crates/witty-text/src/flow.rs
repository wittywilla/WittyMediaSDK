//! A paragraph of a book: words of more than one style, broken into lines, with where each word is, so that a reader can
//! mark, choose and look up words.

use std::ops::Range;

use parley::{
    Alignment, AlignmentOptions, FontFamily, FontStyle, FontWeight, IndentOptions, LineHeight, StyleProperty,
};
use witty_scene::{Align, Rgba, TextStyle};

use crate::Text;

/// A stretch of a paragraph that is set one way. The stretches of a paragraph follow each other and leave nothing out.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    /// Its line height is the paragraph's.
    pub style: TextStyle,
}

/// Letters that are drawn at one go: a text of `style`, on one line, that goes at this place of the paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub range: Range<usize>,
    pub span: usize,
}

/// A word and where it is on its line.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub x: f32,
    pub width: f32,
    pub range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub top: f32,
    pub height: f32,
    pub range: Range<usize>,
    pub pieces: Vec<Piece>,
    pub words: Vec<Word>,
}

/// How a paragraph is set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    pub width: f32,
    /// From one line to the next.
    pub line: f32,
    /// How far the first line starts in.
    pub indent: f32,
    pub align: Align,
    /// The lines are as wide as the paragraph, but its last.
    pub justify: bool,
}

impl Text {
    /// Breaks a paragraph into lines.
    pub fn flow(&mut self, text: &str, spans: &[Span], set: &Setting) -> Vec<Line> {
        if text.is_empty() || spans.is_empty() {
            return Vec::new();
        }
        self.catch_up();
        let families: Vec<FontFamily<'static>> = spans.iter().map(|span| self.families(span.style.family)).collect();
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontSize(spans[0].style.size));
        builder.push_default(LineHeight::Absolute(set.line));
        for (span, family) in spans.iter().zip(&families) {
            let range = span.range.clone();
            builder.push(family.clone(), range.clone());
            builder.push(StyleProperty::FontSize(span.style.size), range.clone());
            builder.push(StyleProperty::FontWeight(FontWeight::new(span.style.weight.into())), range.clone());
            if span.style.italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range);
            }
        }
        let mut layout = builder.build(text);
        let align = match set.align {
            _ if set.justify => Alignment::Justify,
            Align::Start => Alignment::Start,
            Align::Center => Alignment::Center,
            Align::Left => Alignment::Left,
            Align::Right => Alignment::Right,
        };
        layout.set_alignment(align, AlignmentOptions::default());
        if set.indent != 0.0 {
            layout.set_text_indent(set.indent, IndentOptions::default());
        }
        layout.break_all_lines(Some(set.width));

        let span_at = |at: usize| spans.partition_point(|span| span.range.end <= at).min(spans.len() - 1);
        let mut lines = Vec::with_capacity(layout.len());
        for line in layout.lines() {
            let metrics = line.metrics();
            let mut x = metrics.offset;
            let (mut words, mut pieces): (Vec<Word>, Vec<Piece>) = (Vec::new(), Vec::new());
            for run in line.runs() {
                let font = run.font_metrics();
                let (ascent, descent) = (font.ascent, font.descent);
                // Where the letters' own line starts, for them to stand on this one's baseline.
                let y = metrics.baseline - ((set.line - ascent - descent) / 2.0 + ascent);
                // A new run starts a new piece, and goes on with the word before when no space is between them.
                let (mut open_word, mut open_piece) = (false, false);
                for cluster in run.visual_clusters() {
                    let (range, advance) = (cluster.text_range(), cluster.advance());
                    let blank = text[range.clone()].chars().all(char::is_whitespace);
                    let span = span_at(range.start);
                    if blank {
                        open_word = false;
                        // Words that are pulled apart are drawn one by one.
                        open_piece &= !set.justify;
                        x += advance;
                        continue;
                    }
                    match words.last_mut() {
                        Some(word)
                            if open_word || (word.x + word.width - x).abs() < 0.01 && touches(&word.range, &range) =>
                        {
                            word.width = x + advance - word.x;
                            word.range = join(&word.range, &range);
                        }
                        _ => words.push(Word { x, width: advance, range: range.clone() }),
                    }
                    match pieces.last_mut() {
                        Some(piece) if open_piece && piece.span == span => {
                            piece.width = x + advance - piece.x;
                            piece.range = join(&piece.range, &range);
                        }
                        _ => pieces.push(Piece { x, y, width: advance, range, span }),
                    }
                    (open_word, open_piece) = (true, true);
                    x += advance;
                }
            }
            lines.push(Line {
                top: metrics.block_min_coord,
                height: metrics.line_height,
                range: line.text_range(),
                pieces,
                words,
            });
        }
        lines
    }

    /// A style with nothing but the letters: for a paragraph's own.
    pub fn plain(size: f32, color: Rgba) -> TextStyle {
        TextStyle { align: Align::Left, ..TextStyle::new(size, color) }
    }
}

fn touches(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.end == other.start || other.end == one.start
}

fn join(one: &Range<usize>, other: &Range<usize>) -> Range<usize> {
    one.start.min(other.start)..one.end.max(other.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paragraph_keeps_its_styles_and_says_where_each_word_is() {
        let mut text = Text::default();
        let words = "One two three four five six seven eight nine ten";
        let plain = Text::plain(16.0, Rgba([0, 0, 0, 255]));
        let spans = [
            Span { range: 0..8, style: plain },
            Span { range: 8..13, style: TextStyle { weight: 700, ..plain } },
            Span { range: 13..words.len(), style: plain },
        ];
        let set = Setting { width: 140.0, line: 24.0, indent: 10.0, align: Align::Start, justify: true };
        let lines = text.flow(words, &spans, &set);
        assert!(lines.len() > 1);
        let all: Vec<&str> = lines.iter().flat_map(|line| &line.words).map(|word| &words[word.range.clone()]).collect();
        assert_eq!(all, words.split(' ').collect::<Vec<_>>());
        assert!((lines[0].words[0].x - 10.0).abs() < 0.5);
        let end = lines[0].words.last().map(|word| word.x + word.width).unwrap();
        assert!((end - 140.0).abs() < 1.0, "{end}");
        assert!(lines.iter().flat_map(|line| &line.pieces).any(|piece| piece.span == 1));
    }
}
