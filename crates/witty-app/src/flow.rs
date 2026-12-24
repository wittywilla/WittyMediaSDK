// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A chapter of a book as pages: its HTML is read into blocks, and the blocks are broken into lines and
//! pages for a window, with the app's own fonts. A place in it is a number of letters from its start, so
//! it stays the same place in a window of another size or with larger text. With the book's own letters, the
//! families, weights and slants its styles give are kept to.

use crate::{
    draw::{BookStyle, Letters},
    styles::{Css, Font, Styles},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts, states::RawKind},
};
use icu_segmenter::{LineSegmenter, SentenceSegmenter};
use std::{cell::RefCell, collections::HashMap, ops::Range};
use witty_screens::scene::{Family, Rect, TextMeasure, TextStyle};

/// The most letters of a chapter that are laid out. The module gives at most 8 MiB, pictures and all.
const MOST: usize = 8 << 20;
/// How deep lists and quotes are set in.
const DEEPEST: u16 = 6;
/// How deep in elements the styles are followed.
const NESTED: usize = 256;
/// A word is measured this much larger, so that rounding its width up to a whole point doesn't add up.
const FINE: f32 = 16.0;

/// How some letters are set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Set {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// A note's number, or small print.
    pub small: bool,
    /// Where it leads.
    pub link: Option<String>,
    /// What the book's styles say of them, for its own letters.
    css: Css,
}

/// Letters set the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub set: Set,
}

/// What a block is.
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    /// Words: a heading of a level from 1 to 6, or 0 for a paragraph.
    Words { runs: Vec<Run>, level: u8, marker: String, exact: bool },
    /// A picture: its address, what it shows, and its size when it says one.
    Picture { src: String, alt: String, size: Option<(f32, f32)> },
    /// A line across.
    Rule,
}

/// A part of a chapter that starts on a line of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub what: What,
    /// How far it is set in, in steps.
    pub depth: u16,
    /// How many letters of the chapter come before it.
    pub from: usize,
}

/// A chapter, read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    pub blocks: Vec<Block>,
    /// How many letters it has. A picture and a line count as one.
    pub letters: usize,
    /// The places its links lead to.
    pub places: HashMap<String, usize>,
    /// The language it says it is in, as BCP 47 names it.
    pub language: Option<String>,
    /// The fonts its styles bring.
    pub(crate) fonts: Vec<Font>,
}

#[derive(Default)]
struct Reading {
    done: Chapter,
    runs: Vec<Run>,
    /// Letters of the block being read.
    count: usize,
    marker: String,
    level: u8,
    depth: u16,
    exact: u16,
    /// How many of each are open.
    open: HashMap<&'static str, u16>,
    links: Vec<Option<String>>,
    /// The lists around: the next number of each, or none for one with dots.
    lists: Vec<Option<i64>>,
    /// A picture's words, while one is described by its own elements.
    hidden: u16,
    /// The text of the style sheet being read.
    sheet: Option<String>,
    styles: Styles,
    /// The elements around, and what the styles say inside each. Only in a book that brings fonts.
    around: Vec<(String, Css)>,
}

impl Reading {
    fn at(&self) -> usize {
        self.done.letters + self.count
    }

    /// Ends the block being read.
    fn end(&mut self) {
        while let Some(r) = self.runs.last_mut() {
            let kept = if self.exact > 0 { r.text.trim_end_matches('\n').len() } else { r.text.trim_end().len() };
            self.count -= r.text[kept..].chars().count();
            r.text.truncate(kept);
            if kept > 0 {
                break;
            }
            self.runs.pop();
        }
        if self.runs.is_empty() {
            return;
        }
        let runs = std::mem::take(&mut self.runs);
        let what = What::Words { runs, level: self.level, marker: std::mem::take(&mut self.marker), exact: self.exact > 0 };
        self.done.blocks.push(Block { what, depth: self.depth.min(DEEPEST), from: self.done.letters });
        self.done.letters += std::mem::take(&mut self.count);
    }

    fn alone(&mut self, what: What) {
        self.end();
        self.done.blocks.push(Block { what, depth: self.depth.min(DEEPEST), from: self.done.letters });
        self.done.letters += 1;
    }

    fn is(&self, what: &str) -> bool {
        self.open.get(what).is_some_and(|n| *n > 0)
    }

    fn css(&self) -> Css {
        match self.around.last() {
            Some((_, css)) => css.clone(),
            None if self.styles.fonts.is_empty() => Css::default(),
            None => self.styles.root(),
        }
    }

    /// Follows the styles into and out of elements.
    fn style(&mut self, tag: &Tag) {
        let name = &*tag.name;
        if self.styles.fonts.is_empty() || matches!(name, "br" | "hr" | "img" | "image" | "wbr" | "col" | "source" | "style") {
            return;
        }
        if tag.kind != TagKind::StartTag {
            if let Some(i) = self.around.iter().rposition(|(n, _)| n == name) {
                self.around.truncate(i);
            }
            return;
        }
        if tag.self_closing || self.around.len() >= NESTED {
            return;
        }
        let mut css = self.css();
        // What an element is set in of itself, whatever it is in.
        match name {
            "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => css.weight = None,
            "i" | "em" | "cite" | "dfn" | "var" => css.italic = None,
            "code" | "kbd" | "samp" | "tt" | "pre" => css.families = None,
            _ => {}
        }
        let said = |n: &str| value(tag, n);
        self.styles.apply(&mut css, name, said("class").as_deref().unwrap_or_default(), said("style").as_deref());
        self.around.push((name.to_owned(), css));
    }

    fn words(&mut self, text: &str) {
        if let Some(sheet) = &mut self.sheet {
            if sheet.len() < MOST {
                sheet.push_str(text);
            }
            return;
        }
        if self.hidden > 0 || self.at() > MOST {
            return;
        }
        let set = Set {
            bold: self.is("bold"),
            italic: self.is("italic"),
            mono: self.is("mono") || self.exact > 0,
            small: self.is("small"),
            link: self.links.iter().rev().flatten().next().cloned(),
            css: self.css(),
        };
        let mut plain = String::with_capacity(text.len());
        if self.exact > 0 {
            plain.push_str(&text.replace('\t', "    "));
        } else {
            // A run of blanks is one, also over the edge of an element. A blank that holds words together stays.
            let mut blank = self.runs.last().is_none_or(|r| r.text.ends_with([' ', '\n']));
            for c in text.chars() {
                if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                    if !blank {
                        plain.push(' ');
                    }
                    blank = true;
                } else if c != '\u{ad}' {
                    plain.push(c);
                    blank = false;
                }
            }
        }
        if plain.is_empty() {
            return;
        }
        self.count += plain.chars().count();
        match self.runs.last_mut().filter(|r| r.set == set) {
            Some(r) => r.text.push_str(&plain),
            None => self.runs.push(Run { text: plain, set }),
        }
    }

    fn line(&mut self) {
        if let Some(r) = self.runs.last_mut() {
            r.text.push('\n');
            self.count += 1;
        }
    }

    fn picture(&mut self, tag: &Tag) {
        let src = ["src", "href"].iter().find_map(|n| value(tag, n)).unwrap_or_default();
        // An address outside the book is none of the chapter's and isn't asked for. A picture is in the chapter, or
        // named by its path in the book: `Chapter::pictures` gives those, for whoever can fetch them.
        if !src.starts_with("data:image/") && !src.starts_with(IN_BOOK) {
            return;
        }
        let said = |n: &str| value(tag, n).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).filter(|v| *v > 0.0);
        let size = sized(&src).or_else(|| said("width").zip(said("height")));
        let alt = value(tag, "alt").unwrap_or_default();
        self.alone(What::Picture { src, alt, size });
    }

    fn tag(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let (name, opens) = (&*tag.name, tag.kind == TagKind::StartTag);
        if opens && let Some(id) = value(tag, "id").or_else(|| value(tag, "name").filter(|_| name == "a")) {
            let at = self.at();
            self.done.places.entry(id).or_insert(at);
        }
        if opens && self.done.language.is_none() {
            self.done.language = value(tag, "lang").map(|l| l.trim().to_owned()).filter(|l| !l.is_empty() && l.len() < 36);
        }
        let kind = match name {
            "b" | "strong" | "th" => "bold",
            "i" | "em" | "cite" | "dfn" | "var" => "italic",
            "code" | "kbd" | "samp" | "tt" => "mono",
            "small" | "sup" | "sub" => "small",
            _ => "",
        };
        if !kind.is_empty() {
            let n = self.open.entry(kind).or_default();
            *n = if opens { *n + 1 } else { n.saturating_sub(1) };
        }
        self.style(tag);
        match name {
            "style" | "script" | "title" if opens => {
                if name == "style" && !tag.self_closing {
                    self.sheet = Some(String::new());
                }
                self.hidden += u16::from(!tag.self_closing);
                return TokenSinkResult::RawData(if name == "script" { RawKind::ScriptData } else { RawKind::Rawtext });
            }
            "style" | "script" | "title" => {
                if let Some(sheet) = self.sheet.take() {
                    self.styles.read(&sheet);
                }
                self.hidden = self.hidden.saturating_sub(1);
            }
            "a" if opens => self.links.push(value(tag, "href").filter(|h| !h.is_empty())),
            "a" => {
                self.links.pop();
            }
            "br" => self.line(),
            "hr" => self.alone(What::Rule),
            "img" | "image" if opens => self.picture(tag),
            "td" | "th" if !opens => self.words("  "),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.end();
                self.level = if opens { name.as_bytes()[1] - b'0' } else { 0 };
            }
            "pre" => {
                self.end();
                self.exact = if opens { self.exact + 1 } else { self.exact.saturating_sub(1) };
            }
            "ul" | "ol" | "blockquote" | "dd" => {
                self.end();
                self.depth = if opens { self.depth + 1 } else { self.depth.saturating_sub(1) };
                if name == "ol" || name == "ul" {
                    if opens {
                        let from = value(tag, "start").and_then(|s| s.parse().ok()).unwrap_or(1);
                        self.lists.push((name == "ol").then_some(from));
                    } else {
                        self.lists.pop();
                    }
                }
            }
            "li" => {
                self.end();
                self.marker = match self.lists.last_mut() {
                    _ if !opens => String::new(),
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "•".into(),
                };
            }
            "p" | "div" | "section" | "article" | "aside" | "header" | "footer" | "main" | "nav" | "figure" | "figcaption" | "table"
            | "caption" | "tr" | "dl" | "dt" | "body" | "address" | "details" | "summary" | "center" => self.end(),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn value(tag: &Tag, name: &str) -> Option<String> {
    tag.attrs.iter().find(|a| a.name.local.rsplit(':').next() == Some(name)).map(|a| a.value.to_string())
}

/// The size an SVG says it has: its width and height, else those of its viewBox.
fn drawing(bytes: &[u8]) -> Option<(f32, f32)> {
    let doc = roxmltree::Document::parse(std::str::from_utf8(bytes).ok()?).ok()?;
    let root = Some(doc.root_element()).filter(|r| r.tag_name().name() == "svg")?;
    let side = |n: &str| root.attribute(n)?.trim().trim_end_matches("px").parse::<f32>().ok();
    let seen = || {
        let v = root.attribute("viewBox")?.split([' ', ',', '\n', '\t']).filter(|p| !p.is_empty()).map(|p| p.parse().ok());
        v.collect::<Option<Vec<f32>>>().and_then(|v| Some((*v.get(2)?, *v.get(3)?)))
    };
    side("width").zip(side("height")).or_else(seen).filter(|(w, h)| w.is_finite() && h.is_finite() && *w >= 1.0 && *h >= 1.0)
}

/// How a chapter names a file of its book: this, then the file's path, percent-encoded.
const IN_BOOK: &str = "wkres:";

fn in_book(src: &str) -> Option<String> {
    let path = percent_encoding::percent_decode_str(src.strip_prefix(IN_BOOK)?).decode_utf8().ok()?;
    (!path.is_empty()).then(|| path.into_owned())
}

/// The bytes of a picture that is in the page itself.
pub fn inline(src: &str) -> Option<(String, Vec<u8>)> {
    let (kind, data) = src.strip_prefix("data:")?.split_once(',')?;
    let mime = kind.split(';').next().filter(|m| m.starts_with("image/"))?.to_owned();
    let bytes = if kind.ends_with(";base64") {
        let tight: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        STANDARD.decode(tight).ok()?
    } else {
        percent_encoding::percent_decode_str(data).collect()
    };
    Some((mime, bytes))
}

fn sized(src: &str) -> Option<(f32, f32)> {
    size_of(&inline(src)?.1)
}

/// How large a picture is, by its first bytes; a drawing by what it says.
fn size_of(bytes: &[u8]) -> Option<(f32, f32)> {
    let Ok(s) = imagesize::blob_size(bytes) else { return drawing(bytes) };
    (s.width > 0 && s.height > 0).then_some((s.width as f32, s.height as f32))
}

#[derive(Default)]
struct Sink(RefCell<Reading>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut r = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(t) => r.words(&t),
            Token::TagToken(t) => return r.tag(&t),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

impl Chapter {
    /// Reads a chapter as the module gives it: HTML that is safe already. Nothing in it runs or is fetched here.
    pub fn read(html: &str) -> Self {
        let input = BufferQueue::default();
        input.push_back(StrTendril::from_slice(html));
        let reader = Tokenizer::new(Sink::default(), TokenizerOpts::default());
        let _ = reader.feed(&input);
        reader.end();
        let mut r = reader.sink.0.into_inner();
        r.end();
        r.done.fonts = r.styles.fonts;
        r.done
    }

    /// The paths in the book of the pictures that aren't in the chapter itself, each once.
    pub fn pictures(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for b in &self.blocks {
            if let What::Picture { src, .. } = &b.what
                && let Some(path) = in_book(src)
                && !all.contains(&path)
            {
                all.push(path);
            }
        }
        all
    }

    /// Gives a picture of the book the address it is fetched from, and its size when its bytes tell it.
    pub fn found(&mut self, path: &str, address: &str, bytes: &[u8]) {
        for b in &mut self.blocks {
            if let What::Picture { src, size, .. } = &mut b.what
                && in_book(src).as_deref() == Some(path)
            {
                *src = address.to_owned();
                *size = size_of(bytes).or(*size);
            }
        }
    }

    /// Its letters, one for each it counts.
    pub fn text(&self) -> Vec<char> {
        let mut all = Vec::with_capacity(self.letters);
        for b in &self.blocks {
            match &b.what {
                What::Words { runs, .. } => all.extend(runs.iter().flat_map(|r| r.text.chars())),
                _ => all.push('\n'),
            }
        }
        all
    }

    /// Where each block's letters are.
    fn block_letters(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let ends = self.blocks.iter().skip(1).map(|b| b.from).chain([self.letters]);
        self.blocks.iter().zip(ends).map(|(b, end)| b.from..end)
    }

    /// The letters of the block a letter is in; none past the end.
    pub fn around(&self, letter: usize) -> Range<usize> {
        self.block_letters().find(|r| r.contains(&letter)).unwrap_or(letter..letter)
    }

    /// Some of its letters as someone reads them, for a quote: between one block and the next stands a space.
    pub fn quote(&self, letters: Range<usize>) -> String {
        let text = self.text();
        let parts = self.block_letters().filter_map(|b| text.get(b.start.max(letters.start)..b.end.min(letters.end)));
        let parts: Vec<String> = parts.map(|p| p.iter().collect::<String>().trim().to_owned()).filter(|p| !p.is_empty()).collect();
        parts.join(" ")
    }

    /// Its sentences: the letters each one is, and its words as they are said. The number of a note stands in
    /// a sentence without being a part of it.
    pub fn sentences(&self) -> Vec<(Range<usize>, String)> {
        let cut = SentenceSegmenter::new(Default::default());
        let mut out = Vec::new();
        for b in &self.blocks {
            let What::Words { runs, .. } = &b.what else { continue };
            let note = |r: &Run| r.set.small && r.text.chars().all(|c| c.is_numeric() || matches!(c, '*' | '†' | '‡' | '[' | ']' | ' '));
            let letters: Vec<(char, bool)> = runs.iter().flat_map(|r| r.text.chars().map(|c| (c, !note(r)))).collect();
            let whole: String = letters.iter().map(|(c, _)| *c).collect();
            let mut from = 0;
            for piece in cut.segment_str(&whole).collect::<Vec<_>>().windows(2) {
                let long = whole[piece[0]..piece[1]].chars().count();
                let of = from..from + long;
                from = of.end;
                let said: String = letters[of.clone()].iter().filter(|(_, said)| *said).map(|(c, _)| *c).collect();
                if !said.chars().any(char::is_alphanumeric) {
                    continue;
                }
                let blank = |i: &usize| letters[*i].0.is_whitespace();
                let start = of.clone().find(|i| !blank(i)).unwrap_or(of.start);
                let end = of.clone().rev().find(|i| !blank(i)).map_or(of.end, |i| i + 1);
                out.push((b.from + start..b.from + end, said.split_whitespace().collect::<Vec<_>>().join(" ")));
            }
        }
        out
    }

    /// Where words are in it, as a number of letters: the first place `before` and `quote` stand together, else
    /// where `quote` does.
    pub fn find(&self, before: &str, quote: &str) -> Option<usize> {
        self.range(before, quote).map(|r| r.start)
    }

    /// The letters some words are, looked for as [`find`](Self::find) does.
    pub fn range(&self, before: &str, quote: &str) -> Option<Range<usize>> {
        // The module's words have one blank where a block ends, and here a block just ends.
        let (mut all, mut at) = (Vec::new(), Vec::new());
        for b in &self.blocks {
            let What::Words { runs, .. } = &b.what else { continue };
            for (i, c) in runs.iter().flat_map(|r| r.text.chars()).enumerate().filter(|(_, c)| !c.is_whitespace()) {
                for low in c.to_lowercase() {
                    all.push(low);
                    at.push(b.from + i);
                }
            }
        }
        let (before, quote) = (tight(before), tight(quote));
        if quote.is_empty() {
            return None;
        }
        let whole: Vec<char> = before.iter().chain(&quote).copied().collect();
        let place = |what: &[char]| all.windows(what.len()).position(|w| w == what);
        let i = place(&whole).map(|i| i + before.len()).or_else(|| place(&quote))?;
        Some(at[i]..at[i + quote.len() - 1] + 1)
    }
}

/// Something on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Bit {
    /// The block it is of, by its place in the chapter.
    pub block: usize,
    /// How many letters of the chapter come before it.
    pub from: usize,
    pub rect: Rect,
    pub paint: Ink,
}

/// Letters without blanks, in lower case, as words are looked for.
fn tight(s: &str) -> Vec<char> {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

/// What it is.
#[derive(Debug, Clone, PartialEq)]
pub enum Ink {
    Words { text: String, style: TextStyle, link: Option<String>, faint: bool },
    Picture,
    Rule,
}

/// One page of a chapter.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    /// How many letters of the chapter come before it.
    pub from: usize,
    pub bits: Vec<Bit>,
}

/// How a page is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    /// Where its words go.
    pub area: Rect,
    /// How large they are.
    pub size: f32,
    /// How much heavier than usual.
    pub heavier: u16,
    /// Which letters they have, and how far their lines are from each other.
    pub books: BookStyle,
}

impl Sheet {
    /// `own`: the numbers of the book's families.
    fn style(&self, level: u8, set: &Set, own: &HashMap<String, u32>) -> TextStyle {
        let scale = [1.0, 1.7, 1.45, 1.25, 1.1, 1.0, 1.0][usize::from(level.min(6))];
        let size = self.size * scale * if set.small { 0.75 } else { 1.0 };
        let css = (self.books.letters == Letters::Own).then_some(&set.css);
        let brought = css.and_then(|c| c.families.as_deref()).and_then(|f| f.iter().find_map(|n| own.get(n)));
        let weight = css.and_then(|c| c.weight).unwrap_or(if level > 0 || set.bold { 700 } else { 400 });
        TextStyle {
            size,
            line: (self.size * scale * if level > 0 { 1.25 } else { self.books.leading() }).round(),
            weight: (weight + self.heavier).min(900),
            family: match brought {
                Some(&id) => Family::Book(id),
                None if set.mono => Family::Mono,
                None if level > 0 => Family::Display,
                None => self.books.family(),
            },
            italic: css.and_then(|c| c.italic).unwrap_or(set.italic),
        }
    }
}

/// A piece of a line: letters set one way, that no line breaks.
struct Word<'t> {
    text: &'t str,
    run: usize,
    /// Its width without the blanks at its end, and with them.
    tight: f32,
    wide: f32,
    letters: usize,
    /// The line may break after it.
    breaks: bool,
    /// The line ends after it.
    ends: bool,
}

/// Lays words out, and keeps how wide each was.
struct Laying<'m> {
    text: &'m mut dyn TextMeasure,
    own: &'m HashMap<String, u32>,
    wide: HashMap<(String, Set, u8), f32>,
    sheet: Sheet,
    pages: Vec<Page>,
    /// How far down the page the next line goes.
    y: f32,
}

impl Laying<'_> {
    fn measure(&mut self, word: &str, set: &Set, level: u8) -> f32 {
        let key = (word.to_owned(), Set { link: None, ..set.clone() }, level);
        if let Some(w) = self.wide.get(&key) {
            return *w;
        }
        let s = self.sheet.style(level, set, self.own);
        let w = self.text.measure(word, &TextStyle { size: s.size * FINE, line: s.line * FINE, ..s }, f32::INFINITY, 1).width / FINE;
        self.wide.insert(key, w);
        w
    }

    /// Room for something this high: on this page, or at the top of the next one, which starts at `from`.
    fn room(&mut self, height: f32, from: usize) -> f32 {
        if self.y + height > self.sheet.area.bottom() + 0.5 && self.pages.last().is_some_and(|p| !p.bits.is_empty()) {
            self.pages.push(Page { from, bits: vec![] });
            self.y = self.sheet.area.y;
        }
        let y = self.y;
        self.y += height;
        y
    }

    /// Leaves some space, unless it is at the top of a page.
    fn space(&mut self, by: f32) {
        if self.y > self.sheet.area.y {
            self.y += by;
        }
    }

    fn put(&mut self, b: Bit) {
        self.pages.last_mut().expect("there is always one").bits.push(b);
    }

    /// The words of a block, no wider than `most` each.
    fn cut<'t>(&mut self, runs: &'t [Run], level: u8, most: f32) -> Vec<Word<'t>> {
        let whole: String = runs.iter().map(|r| r.text.as_str()).collect();
        let stops: Vec<usize> = LineSegmenter::new_auto(Default::default()).segment_str(&whole).skip(1).collect();
        let (mut out, mut start, mut next) = (Vec::new(), 0, 0);
        for (i, r) in runs.iter().enumerate() {
            let mut from = 0;
            while from < r.text.len() {
                while next < stops.len() && stops[next] <= start + from {
                    next += 1;
                }
                let stop = stops.get(next).copied().unwrap_or(whole.len());
                let to = (stop - start).min(r.text.len());
                let word = &r.text[from..to];
                let breaks = start + to == stop;
                let ends = breaks && word.ends_with('\n');
                let body = word.trim_end_matches('\n');
                self.pieces(body, i, &r.set, level, most, &mut out);
                // A line with nothing on it is one all the same.
                if body.is_empty() {
                    out.push(Word { text: "", run: i, tight: 0.0, wide: 0.0, letters: 0, breaks, ends });
                }
                if let Some(w) = out.last_mut() {
                    (w.breaks, w.ends) = (breaks, ends);
                    w.letters += word.len() - body.len();
                }
                from = to;
            }
            start += r.text.len();
        }
        out
    }

    /// A word, or its parts when it is wider than a line.
    fn pieces<'t>(&mut self, word: &'t str, run: usize, set: &Set, level: u8, most: f32, out: &mut Vec<Word<'t>>) {
        if word.is_empty() {
            return;
        }
        let bare = word.trim_end();
        let (tight, wide) = (self.measure(bare, set, level), self.measure(&format!("{word}."), set, level) - self.measure(".", set, level));
        if tight <= most || word.chars().count() < 2 {
            out.push(Word { text: word, run, tight, wide: wide.max(tight), letters: word.chars().count(), breaks: false, ends: false });
            return;
        }
        let half = word.char_indices().nth(word.chars().count() / 2).map_or(word.len(), |(i, _)| i);
        self.pieces(&word[..half], run, set, level, most, out);
        if let Some(w) = out.last_mut() {
            w.breaks = true;
        }
        self.pieces(&word[half..], run, set, level, most, out);
    }

    fn words(&mut self, block: usize, b: &Block, runs: &[Run], level: u8, marker: &str) {
        let area = self.sheet.area;
        let step = self.sheet.size * 1.6;
        let inset = (step * f32::from(b.depth)).min(area.w * 0.4);
        let most = area.w - inset;
        let first = runs.iter().flat_map(|r| r.text.chars()).find(|c| c.is_alphabetic());
        let right = first.is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'));
        let words = self.cut(runs, level, most);
        let line = self.sheet.style(level, &Set::default(), self.own).line;
        self.space(if level > 0 {
            line * 0.9
        } else if marker.is_empty() {
            line * 0.5
        } else {
            line * 0.2
        });
        if level > 0 {
            // A heading stays with the first lines after it.
            let after = line + self.sheet.size * self.sheet.books.leading() * 3.0;
            if self.y + after > area.bottom() && after < area.h {
                self.y = area.bottom() + 1.0;
            }
        }
        let (mut i, mut at) = (0, b.from);
        while i < words.len() {
            let (mut used, mut fits, mut j) = (0.0f32, i, i);
            while j < words.len() {
                if used + words[j].tight > most + 0.1 && fits > i {
                    break;
                }
                used += words[j].wide;
                if words[j].breaks || j + 1 == words.len() {
                    fits = j + 1;
                }
                j += 1;
                if words[j - 1].ends {
                    fits = j;
                    break;
                }
            }
            let end = if fits > i { fits } else { j.max(i + 1) };
            let y = self.room(line, at);
            if i == 0 && !marker.is_empty() {
                // The number or dot is in the letters of the words after it.
                let css = Css { families: runs.first().and_then(|r| r.set.css.families.clone()), ..Css::default() };
                let style = self.sheet.style(0, &Set { css, ..Set::default() }, self.own);
                let w = self.text.measure(marker, &style, f32::INFINITY, 1).width;
                let x = if right { area.right() - inset + step * 0.35 } else { area.x + inset - w - step * 0.35 };
                let paint = Ink::Words { text: marker.into(), style, link: None, faint: true };
                self.put(Bit { block, from: b.from, rect: Rect::new(x, y, w, line), paint });
            }
            // Letters set the same way are one text, so the fonts join them as they should.
            let mut x = 0.0;
            let mut k = i;
            while k < end {
                let (run, from) = (words[k].run, k);
                let before: usize = words[i..k].iter().map(|w| w.letters).sum();
                let mut text = String::new();
                let (set, style) = (&runs[run].set, self.sheet.style(level, &runs[run].set, self.own));
                let alike = |other: &Set| other.link == set.link && self.sheet.style(level, other, self.own) == style;
                while k < end && (words[k].run == run || alike(&runs[words[k].run].set)) {
                    text.push_str(words[k].text);
                    k += 1;
                }
                let advance: f32 = words[from..k].iter().map(|w| w.wide).sum();
                let bare = text.trim_end();
                if !bare.is_empty() {
                    let w = self.text.measure(bare, &style, f32::INFINITY, 1).width;
                    let left = if right { area.right() - inset - x - w } else { area.x + inset + x };
                    // Small letters of a note stand a little higher than the line's.
                    let up = if set.small { line * 0.12 } else { 0.0 };
                    let paint = Ink::Words { text: bare.into(), style, link: set.link.clone(), faint: false };
                    self.put(Bit { block, from: at + before, rect: Rect::new(left, y - up, w, line), paint });
                }
                x += advance;
            }
            at += words[i..end].iter().map(|w| w.letters).sum::<usize>();
            i = end;
        }
    }
}

impl Chapter {
    /// Lays it out as pages. There is always one.
    pub fn pages(&self, sheet: Sheet, own: &HashMap<String, u32>, text: &mut dyn TextMeasure) -> Vec<Page> {
        let mut l = Laying { text, own, wide: HashMap::new(), sheet, pages: vec![Page::default()], y: sheet.area.y };
        for (i, b) in self.blocks.iter().enumerate() {
            match &b.what {
                What::Words { runs, level, marker, .. } => l.words(i, b, runs, *level, marker),
                What::Picture { size, .. } => {
                    let (w, h) = size.unwrap_or((sheet.area.w, sheet.area.w * 0.6));
                    let fit = (sheet.area.w / w).min(sheet.area.h / h).min(1.0);
                    let (w, h) = (w * fit, h * fit);
                    l.space(sheet.size * 0.8);
                    let y = l.room(h, b.from);
                    l.put(Bit {
                        block: i,
                        from: b.from,
                        rect: Rect::new(sheet.area.x + (sheet.area.w - w) / 2.0, y, w, h),
                        paint: Ink::Picture,
                    });
                }
                What::Rule => {
                    let y = l.room(sheet.size * 2.0, b.from);
                    let third = sheet.area.w / 3.0;
                    l.put(Bit {
                        block: i,
                        from: b.from,
                        rect: Rect::new(sheet.area.x + third, y + sheet.size, third, 1.0),
                        paint: Ink::Rule,
                    });
                }
            }
        }
        l.pages
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_screens::scene::RoughMeasure;

    fn said(c: &Chapter) -> Vec<String> {
        let text = |b: &Block| match &b.what {
            What::Words { runs, marker, .. } => format!("{marker}{}", runs.iter().map(|r| r.text.as_str()).collect::<String>()),
            What::Picture { alt, .. } => format!("[{alt}]"),
            What::Rule => "--".into(),
        };
        c.blocks.iter().map(text).collect()
    }

    #[test]
    fn a_chapter_is_read_into_blocks() {
        let c = Chapter::read(
            "<style>p{}</style><h1 id=a>One</h1>\n<p>Some <b>bold</b>\n words &amp; <a href='two.xhtml#n'>a link</a>.</p><ol start=3><li>x<li>y</ol><hr><img alt=dot src='data:image/png;base64,AA'><img src='https://example.com/a.png'>",
        );
        assert_eq!(said(&c), ["One", "Some bold words & a link.", "3.x", "4.y", "--", "[dot]"]);
        assert_eq!(c.places["a"], 0);
        assert_eq!(c.letters, 3 + 25 + 1 + 1 + 1 + 1);
        assert_eq!(c.find("bold ", "WORDS"), Some(3 + 10));
    }

    #[test]
    fn a_picture_named_by_its_path_in_the_book_gets_its_address_and_size() {
        let mut c = Chapter::read(
            "<img alt=a src='wkres:art/a%20b.gif'><svg><image xlink:href='wkres:art/a%20b.gif'/></svg><img src='wkres:c.png' width=30 height=20><img src='wkres:d.svg'>",
        );
        assert_eq!(c.pictures(), ["art/a b.gif", "c.png", "d.svg"]);
        c.found("art/a b.gif", "/there", b"GIF89a\x07\0\x05\0\0\0\0");
        let of = |c: &Chapter| -> Vec<(String, Option<(f32, f32)>)> {
            let one = |b: &Block| match &b.what {
                What::Picture { src, size, .. } => Some((src.clone(), *size)),
                _ => None,
            };
            c.blocks.iter().filter_map(one).collect()
        };
        c.found("d.svg", "/drawn", b"<svg xmlns='http://www.w3.org/2000/svg' width='100%' viewBox='0 0 40 25'/>");
        let there = ("/there".to_owned(), Some((7.0, 5.0)));
        assert_eq!(of(&c), [there.clone(), there, ("wkres:c.png".into(), Some((30.0, 20.0))), ("/drawn".into(), Some((40.0, 25.0)))]);
    }

    #[test]
    fn a_quote_has_a_space_between_a_heading_and_its_text_and_is_found_again() {
        let c = Chapter::read("<h1>One</h1><p>It rained.</p><hr><p>All day.</p>");
        assert_eq!(c.quote(0..c.letters), "One It rained. All day.");
        assert_eq!(c.quote(1..5), "ne It");
        assert_eq!(c.quote(500..600), "");
        assert_eq!(c.range("", &c.quote(1..5)), Some(1..5));
        assert_eq!((c.around(2), c.around(3), c.around(99)), (0..3, 3..13, 99..99));
    }

    #[test]
    fn sentences_are_what_is_said_and_know_their_letters() {
        let c = Chapter::read("<html lang='en-GB'><h1>One</h1><p>It rained. <b>Then</b> it stopped.<sup>12</sup> \n</p><hr><p>* * *</p>");
        let all = c.sentences();
        let said: Vec<&str> = all.iter().map(|(_, s)| s.as_str()).collect();
        assert_eq!(said, ["One", "It rained.", "Then it stopped."]);
        assert_eq!(c.text()[all[1].0.clone()].iter().collect::<String>(), "It rained.");
        assert_eq!(c.language.as_deref(), Some("en-GB"));
    }

    #[test]
    fn the_books_own_letters_are_the_families_its_styles_name() {
        let c = Chapter::read(
            "<style>@font-face{font-family:Own;src:url(wkres:a.ttf)}:host{font-family:own}.i{font-style:italic;font-weight:300}\
             .o{font-family:none here}b.n{font-weight:normal}</style>\
             <p>One <span class=i>two <b>bold</b></span> <span class=o>three</span> <b class=n>four</b> <code>five</code></p><h1>Six</h1>",
        );
        assert_eq!(c.fonts.len(), 1);
        let own = HashMap::from([("own".to_owned(), 9)]);
        let set = |letters| {
            let books = BookStyle { letters, ..BookStyle::default() };
            let sheet = Sheet { area: Rect::new(0.0, 0.0, 600.0, 400.0), size: 16.0, heavier: 0, books };
            let pages = c.pages(sheet, &own, &mut RoughMeasure);
            let words = pages.into_iter().flat_map(|p| p.bits).filter_map(|b| match b.paint {
                Ink::Words { text, style, .. } => Some((text, style.family, style.weight, style.italic)),
                _ => None,
            });
            words.collect::<Vec<_>>()
        };
        let book = Family::Book(9);
        let one = |t: &str, f, w, i| (t.to_owned(), f, w, i);
        assert_eq!(
            set(Letters::Own),
            [
                one("One", book, 400, false),
                one("two", book, 300, true),
                one("bold", book, 700, true),
                one("three", Family::Serif, 400, false),
                // The blank before it is set as it is.
                one(" four", book, 400, false),
                one("five", Family::Mono, 400, false),
                one("Six", book, 700, false),
            ]
        );
        // Any other choice passes the styles over.
        let usual = set(Letters::Serif);
        assert!(usual.iter().all(|w| w.1 != book && !w.3), "{usual:?}");
        assert_eq!(usual[0].0, "One two");
        // Styles of a book with no fonts aren't followed.
        assert!(Chapter::read("<style>p{font-weight:300}</style><p>x</p>").fonts.is_empty());
    }

    #[test]
    fn every_letter_is_on_one_page_and_places_go_up() {
        let html: String =
            (0..60).map(|i| format!("<p>Paragraph {i} has <i>some</i> words that go on for more than a line.</p>")).collect();
        let c = Chapter::read(&html);
        let sheet = Sheet { area: Rect::new(20.0, 20.0, 300.0, 400.0), size: 16.0, heavier: 0, books: BookStyle::default() };
        let pages = c.pages(sheet, &HashMap::new(), &mut RoughMeasure);
        assert!(pages.len() > 3 && pages.windows(2).all(|p| p[0].from < p[1].from));
        let tight = |s: &str| s.split_whitespace().collect::<String>();
        let shown: String = pages
            .iter()
            .flat_map(|p| &p.bits)
            .map(|b| if let Ink::Words { text, .. } = &b.paint { tight(text) } else { String::new() })
            .collect();
        assert_eq!(shown, tight(&said(&c).concat()));
        for b in pages.iter().flat_map(|p| &p.bits) {
            assert!(b.rect.y + b.rect.h <= 420.5 && b.rect.x + b.rect.w <= 321.5, "{b:?}");
        }
    }
}
