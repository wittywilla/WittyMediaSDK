// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a person writes on a book the app draws itself: bookmarks, highlights and handwriting. The module
//! keeps them, by the operations its own view uses too (`listAnnotations`, `addAnnotation`,
//! `updateAnnotation` and `removeAnnotation`), so what is written in either is in both.

use crate::{
    book::{Book, Parts, Reading},
    core::{App, Core, locked},
    flow::{Bit, Ink, Page},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::ops::Range;
use witty_api::Problem;
use witty_screens::scene::{Colour, Rect, TextMeasure};

/// The operations a module keeps marks with.
const ALL: [&str; 4] = ["listAnnotations", "addAnnotation", "updateAnnotation", "removeAnnotation"];
/// How much of a book's words is kept on each side of a mark, in letters.
const BESIDE: usize = 40;
/// The most letters a highlight has.
const MOST: usize = 4000;

/// Something the person wrote on a book.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// Its number in the module.
    pub id: i64,
    /// `bookmark`, `highlight` or `ink`.
    pub kind: String,
    /// The chapter or page, from 0.
    pub chapter: usize,
    /// The chapter or page plus how far into it.
    pub pos: f64,
    /// The words it is on.
    pub quote: String,
    /// A little text before them.
    pub prefix: String,
    /// A little text after them.
    pub suffix: String,
    /// `yellow`, `green`, `blue`, `pink`, any `#rrggbb`, or empty.
    pub color: String,
    /// What the person wrote about it.
    pub note: String,
    /// Handwriting, or the boxes of a highlight on a page, as JSON.
    pub data: String,
    /// When it was made, in Unix seconds.
    pub created: i64,
}

/// What handwriting is made with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    /// A pen: its lines are wider where it is pressed harder.
    #[default]
    Pen,
    /// A pencil.
    Pencil,
    /// A highlighter: flat, and seen through.
    Marker,
}

/// A line of handwriting, in points of the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stroke {
    /// The mark it is, or 0 for one that isn't kept yet.
    pub id: i64,
    /// What it was made with.
    pub tool: Tool,
    /// How thick it is.
    pub width: f32,
    /// How much it covers, from 0 to 1.
    pub opacity: f32,
    /// Its colour: a name of [`Mark::color`], or `#rrggbb`.
    pub color: String,
    /// Where it goes: across, down, and how hard it was pressed (0 to 1, 0.5 for a finger or a mouse).
    pub points: Vec<[f32; 3]>,
}

impl Stroke {
    /// The line touches a place, or comes nearer to it than `tolerance`.
    pub fn touches(&self, x: f32, y: f32, tolerance: f32) -> bool {
        let near = tolerance + self.width / 2.0;
        (0..self.points.len()).any(|i| {
            let ([ax, ay, _], [bx, by, _]) = (self.points[i], self.points[(i + 1).min(self.points.len() - 1)]);
            let (vx, vy) = (bx - ax, by - ay);
            let long = vx * vx + vy * vy;
            let t = if long > 0.0 { (((x - ax) * vx + (y - ay) * vy) / long).clamp(0.0, 1.0) } else { 0.0 };
            (ax + t * vx - x).hypot(ay + t * vy - y) <= near
        })
    }
}

/// Handwriting as it is kept. In a chapter it hangs on a letter and is in heights of its text; on a page it is
/// in points from the page's corner.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    t: Tool,
    w: f32,
    o: f32,
    a: usize,
    pts: Vec<f32>,
}

/// The colour a mark is, by its name or its digits. One that isn't a colour is yellow.
pub(crate) fn colour(name: &str) -> Colour {
    let hex = match name {
        "green" => "#34c759",
        "blue" => "#0a84ff",
        "pink" => "#ff375f",
        hex if hex.starts_with('#') => hex,
        _ => "#ffd60a",
    };
    Colour::parse(hex).unwrap_or(Colour(0xffd6_0aff))
}

fn through(c: Colour) -> Colour {
    Colour(c.0 & !255 | 97)
}

/// The highlights of a page that is a picture. Their boxes are parts of the page: its number, then where from
/// its left and top, and how wide and high.
pub(crate) fn on_picture(marks: &[Mark], r: &Reading) -> Vec<(Rect, Colour)> {
    let mut out = Vec::new();
    for m in marks.iter().filter(|m| m.kind == "highlight") {
        let boxes: Vec<[f32; 5]> = serde_json::from_str(&m.data).unwrap_or_default();
        for [page, x, y, w, h] in boxes {
            if page as usize == r.at {
                let s = r.shown;
                out.push((Rect::new(s.x + x * s.w, s.y + y * s.h, w * s.w, h * s.h), through(colour(&m.color))));
            }
        }
    }
    out
}

/// How many letters a piece of a line has.
fn letters(b: &Bit) -> usize {
    match &b.paint {
        Ink::Words { text, .. } => text.chars().count(),
        _ => 1,
    }
}

/// How far into a piece its first `n` letters go.
fn width(b: &Bit, n: usize, measure: &mut dyn TextMeasure) -> f32 {
    let Ink::Words { text, style, .. } = &b.paint else { return if n == 0 { 0.0 } else { b.rect.w } };
    match text.char_indices().nth(n) {
        Some((0, _)) => 0.0,
        Some((i, _)) => measure.measure(&text[..i], style, f32::INFINITY, 1).width.min(b.rect.w),
        None => b.rect.w,
    }
}

fn from_right(b: &Bit) -> bool {
    let Ink::Words { text, .. } = &b.paint else { return false };
    let first = text.chars().find(|c| c.is_alphabetic());
    first.is_some_and(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}'))
}

/// A list's number or dot is no letter of the chapter's.
fn counts(b: &Bit) -> bool {
    !matches!(b.paint, Ink::Words { faint: true, .. })
}

/// Where some letters are on a page.
fn boxes(page: &Page, of: &Range<usize>, measure: &mut dyn TextMeasure) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for b in page.bits.iter().filter(|b| counts(b)) {
        let end = b.from + letters(b);
        if b.from >= of.end || end <= of.start {
            continue;
        }
        let from = width(b, of.start.saturating_sub(b.from), measure);
        let to = width(b, of.end - b.from, measure);
        let x = if from_right(b) { b.rect.x + b.rect.w - to } else { b.rect.x + from };
        let one = Rect::new(x, b.rect.y, to - from, b.rect.h);
        // Pieces of one line that touch are one box, blanks and all.
        match out.last_mut().filter(|l| (l.y - one.y).abs() < 1.0 && one.x > l.x) {
            Some(l) => l.w = one.x + one.w - l.x,
            None => out.push(one),
        }
    }
    out
}

/// What is painted behind the words of a page: its highlights, the sentence that is read aloud, and what is
/// selected.
pub(crate) fn behind_words(marks: &[Mark], r: &Reading, page: &Page, accent: Colour, measure: &mut dyn TextMeasure) -> Vec<(Rect, Colour)> {
    let mut out = Vec::new();
    for m in marks.iter().filter(|m| m.kind == "highlight" && m.chapter == r.at) {
        if let Some(of) = r.chapter.range(&m.prefix, &m.quote) {
            out.extend(boxes(page, &of, measure).into_iter().map(|b| (b, through(colour(&m.color)))));
        }
    }
    for of in r.said.iter().chain(&r.selected) {
        out.extend(boxes(page, of, measure).into_iter().map(|b| (b, through(accent))));
    }
    out
}

/// The letter at a place of a page, or the nearest one of the nearest line.
fn letter_at(page: &Page, x: f32, y: f32, measure: &mut dyn TextMeasure) -> Option<usize> {
    let off = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.0);
    let b = page.bits.iter().filter(|b| counts(b) && matches!(b.paint, Ink::Words { .. })).min_by(|a, b| {
        let far = |b: &Bit| off(b.rect.y, b.rect.bottom(), y) * 1000.0 + off(b.rect.x, b.rect.right(), x);
        far(a).total_cmp(&far(b))
    })?;
    let into = if from_right(b) { b.rect.x + b.rect.w - x } else { x - b.rect.x };
    let (mut low, mut high) = (0, letters(b));
    while low < high {
        let middle = (low + high).div_ceil(2);
        if width(b, middle, measure) <= into { low = middle } else { high = middle - 1 }
    }
    Some(b.from + low.min(letters(b).saturating_sub(1)))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’' | '-')
}

impl Reading {
    fn sheet(&self) -> Option<&Page> {
        self.laid.as_ref().map(|(_, p)| &p[self.page()])
    }

    /// The letters the page that shows has.
    pub(crate) fn on_page(&self) -> Range<usize> {
        let next = self.laid.as_ref().and_then(|(_, p)| p.get(self.page() + 1)).map_or(self.chapter.letters + 1, |p| p.from);
        self.sheet().map_or(self.letters, |p| p.from)..next
    }

    /// Where a letter stands on the page, and how high the chapter's text is.
    fn hangs(&self, letter: usize, measure: &mut dyn TextMeasure) -> Option<(f32, f32, f32)> {
        let size = self.laid.as_ref()?.0.size;
        let b = self.sheet()?.bits.iter().filter(|b| counts(b)).find(|b| (b.from..b.from + letters(b)).contains(&letter))?;
        let into = width(b, letter - b.from, measure);
        let x = if from_right(b) { b.rect.x + b.rect.w - into } else { b.rect.x + into };
        Some((x, b.rect.y, size))
    }
}

async fn ask(core: &Core, item: &str, id: &str, mut given: Map<String, Value>) -> Result<Value, Problem> {
    let op = core.operation(id).ok_or_else(|| Problem::mismatch(format!("{} keeps no notes", core.name)))?;
    given.insert("item".into(), item.into());
    crate::act::answer(core, op, &given).await
}

/// The marks of a module's answer. One that can't be read is left out, and the rest stay.
fn marks_of(mut a: Value) -> Vec<Mark> {
    let list = a["annotations"].as_array_mut().map(std::mem::take).unwrap_or_default();
    list.into_iter().filter_map(|m| serde_json::from_value(m).ok()).collect()
}

/// What a module is sent for a new mark.
fn new(m: &Mark) -> Map<String, Value> {
    let mut given = json!(m).as_object().cloned().unwrap_or_default();
    given.retain(|k, v| !matches!(k.as_str(), "id" | "created") && *v != "");
    given
}

fn added(mut a: Value) -> Result<Mark, Problem> {
    serde_json::from_value(a["annotation"].take()).map_err(|e| Problem::mismatch(e.to_string()))
}

impl App {
    /// Everything the person wrote on an item, without opening it. None when the module keeps no notes.
    pub async fn marks(&self, item: &str) -> Result<Vec<Mark>, Problem> {
        if ALL.iter().any(|id| self.0.operation(id).is_none()) {
            return Ok(Vec::new());
        }
        Ok(marks_of(ask(&self.0, item, ALL[0], Map::new()).await?))
    }

    /// Keeps a new mark on an item, such as one of another device.
    pub async fn add_mark(&self, item: &str, m: &Mark) -> Result<Mark, Problem> {
        added(ask(&self.0, item, ALL[1], new(m)).await?)
    }

    /// Takes a mark of an item away.
    pub async fn remove_mark(&self, item: &str, id: i64) -> Result<(), Problem> {
        ask(&self.0, item, ALL[3], json!({"id": id}).as_object().cloned().unwrap_or_default()).await.map(|_| ())
    }
}

impl Book {
    /// The module keeps bookmarks, highlights and handwriting. Without that there are none, and an app offers
    /// nothing to make them with.
    pub fn keeps_marks(&self) -> bool {
        ALL.iter().all(|id| self.0.core.operation(id).is_some())
    }

    /// Handwriting can be kept where the person is: in a chapter, or on a page whose size the module says.
    pub fn takes_ink(&self) -> bool {
        self.keeps_marks() && (matches!(self.0.parts, Parts::Chapters(_)) || !self.0.sizes.is_empty())
    }

    /// Words can be selected on its pages.
    pub fn takes_selections(&self) -> bool {
        matches!(self.0.parts, Parts::Chapters(_))
    }

    async fn ask(&self, id: &str, given: Map<String, Value>) -> Result<Value, Problem> {
        ask(&self.0.core, &self.0.item, id, given).await
    }

    /// Asks the module for what was written, as the book opens and after it was changed elsewhere.
    pub async fn read_marks(&self) -> Result<(), Problem> {
        if self.keeps_marks() {
            let all = marks_of(self.ask(ALL[0], Map::new()).await?);
            *locked(&self.0.marks) = all;
        }
        Ok(())
    }

    /// Everything the person wrote on it, in the order of the book.
    pub fn marks(&self) -> Vec<Mark> {
        let mut all = locked(&self.0.marks).clone();
        all.sort_by(|a, b| a.pos.total_cmp(&b.pos).then(a.id.cmp(&b.id)));
        all
    }

    /// Keeps a new mark, such as what [`written`](Self::written) gives.
    pub async fn add_mark(&self, m: &Mark) -> Result<Mark, Problem> {
        let made = added(self.ask(ALL[1], new(m)).await?)?;
        locked(&self.0.marks).push(made.clone());
        Ok(made)
    }

    /// Changes a mark's colour and what is written about it.
    pub async fn change_mark(&self, id: i64, color: &str, note: &str) -> Result<(), Problem> {
        let given = json!({"id": id, "color": color, "note": note}).as_object().cloned().unwrap_or_default();
        self.ask(ALL[2], given).await?;
        if let Some(m) = locked(&self.0.marks).iter_mut().find(|m| m.id == id) {
            (m.color, m.note) = (color.into(), note.into());
        }
        Ok(())
    }

    /// Takes a mark away.
    pub async fn remove_mark(&self, id: i64) -> Result<(), Problem> {
        let given = json!({"id": id}).as_object().cloned().unwrap_or_default();
        self.ask(ALL[3], given).await?;
        locked(&self.0.marks).retain(|m| m.id != id);
        Ok(())
    }

    /// The bookmark of the page that shows.
    pub fn bookmark(&self) -> Option<Mark> {
        let r = locked(&self.0.now);
        let here = r.on_page();
        let on = |m: &&Mark| {
            let letter = ((m.pos - m.chapter as f64).max(0.0) * r.chapter.letters as f64).round() as usize;
            m.kind == "bookmark" && m.chapter == r.at && (r.chapter.letters == 0 || here.contains(&letter))
        };
        locked(&self.0.marks).iter().find(on).cloned()
    }

    /// Puts a bookmark on the page that shows, or takes it away. It answers whether there is one now.
    pub async fn toggle_bookmark(&self) -> Result<bool, Problem> {
        if let Some(m) = self.bookmark() {
            self.remove_mark(m.id).await?;
            return Ok(false);
        }
        let (pos, _) = self.place();
        let quote = {
            let r = locked(&self.0.now);
            let words: String = r.chapter.text().iter().skip(r.on_page().start).take(80).collect();
            words.trim().to_owned()
        };
        self.add_mark(&Mark { kind: "bookmark".into(), chapter: pos as usize, pos, quote, ..Mark::default() }).await?;
        Ok(true)
    }

    /// Selects the words from one place of the window to another, whole ones, and gives them. None: there are
    /// no words there, and nothing is selected.
    pub fn select(&self, from: (f32, f32), to: (f32, f32), measure: &mut dyn TextMeasure) -> Option<String> {
        let mut r = locked(&self.0.now);
        r.selected = None;
        let page = r.sheet()?;
        let (a, b) = (letter_at(page, from.0, from.1, measure)?, letter_at(page, to.0, to.1, measure)?);
        let text = r.chapter.text();
        let (mut a, mut b) = (a.min(b), (a.max(b) + 1).min(text.len()));
        while a > 0 && word(text[a - 1]) && word(text[a]) {
            a -= 1;
        }
        while b < text.len() && word(text[b]) && word(text[b - 1]) {
            b += 1;
        }
        let words: String = text.get(a..b)?.iter().take(MOST).collect();
        if words.trim().is_empty() {
            return None;
        }
        r.selected = Some(a..b.min(a + MOST));
        Some(words)
    }

    /// Selects nothing.
    pub fn unselect(&self) {
        locked(&self.0.now).selected = None;
    }

    /// The words that are selected.
    pub fn selected(&self) -> Option<String> {
        let r = locked(&self.0.now);
        let of = r.selected.clone()?;
        Some(r.chapter.text().get(of)?.iter().collect())
    }

    /// Highlights the words that are selected.
    pub async fn highlight(&self, color: &str, note: &str) -> Result<Option<Mark>, Problem> {
        let m = {
            let mut r = locked(&self.0.now);
            let Some(of) = r.selected.take() else { return Ok(None) };
            let text = r.chapter.text();
            let some = |of: Range<usize>| text[of].iter().collect::<String>();
            Mark {
                kind: "highlight".into(),
                chapter: r.at,
                pos: r.at as f64 + of.start as f64 / r.chapter.letters.max(1) as f64,
                quote: some(of.clone()),
                prefix: some(of.start.saturating_sub(BESIDE)..of.start),
                suffix: some(of.end..(of.end + BESIDE).min(text.len())),
                color: color.into(),
                note: note.into(),
                ..Mark::default()
            }
        };
        self.add_mark(&m).await.map(Some)
    }

    /// The highlight at a place of the window, the last one made first.
    pub fn highlight_at(&self, x: f32, y: f32, measure: &mut dyn TextMeasure) -> Option<Mark> {
        let r = locked(&self.0.now);
        let marks = locked(&self.0.marks);
        let hit = |b: &Rect| x >= b.x && x <= b.right() && y >= b.y && y <= b.bottom();
        let found = marks.iter().rev().filter(|m| m.kind == "highlight").find(|m| match (&self.0.parts, r.sheet()) {
            (Parts::Pages(_), _) => on_picture(std::slice::from_ref(m), &r).iter().any(|(b, _)| hit(b)),
            (Parts::Chapters(_), Some(page)) if m.chapter == r.at => {
                r.chapter.range(&m.prefix, &m.quote).is_some_and(|of| boxes(page, &of, measure).iter().any(hit))
            }
            _ => false,
        });
        found.cloned()
    }

    /// Goes to a mark.
    pub async fn show_mark(&self, m: &Mark) -> Result<(), Problem> {
        if matches!(self.0.parts, Parts::Pages(_)) || m.kind == "bookmark" || m.quote.is_empty() {
            return self.go(m.pos).await;
        }
        let into = m.pos - m.chapter as f64;
        self.load(m.chapter, |c| c.find(&m.prefix, &m.quote).unwrap_or((into * c.letters as f64) as usize)).await?;
        self.keep().await
    }

    /// The handwriting on the page as it was last drawn, for the app to draw over it.
    pub fn strokes(&self, measure: &mut dyn TextMeasure) -> Vec<Stroke> {
        let r = locked(&self.0.now);
        let mut out = Vec::new();
        for m in locked(&self.0.marks).iter().filter(|m| m.kind == "ink" && m.chapter == r.at) {
            let Ok(k) = serde_json::from_str::<Kept>(&m.data) else { continue };
            let from = match &self.0.parts {
                Parts::Pages(_) => self.0.sizes.get(r.at).map(|(w, _)| (r.shown.x, r.shown.y, r.shown.w / w)),
                // Its words find its place: a view may count the blanks between them otherwise.
                Parts::Chapters(_) => r.hangs(r.chapter.find("", &m.quote).unwrap_or(k.a), measure),
            };
            let Some((x, y, by)) = from else { continue };
            out.push(Stroke {
                id: m.id,
                tool: k.t,
                width: k.w * by,
                opacity: k.o.clamp(0.0, 1.0),
                color: m.color.clone(),
                points: k.pts.chunks_exact(3).map(|p| [x + p[0] * by, y + p[1] * by, p[2]]).collect(),
            });
        }
        out
    }

    /// A line of handwriting on the page as it was last drawn, as it is kept: [`add_mark`](Self::add_mark)
    /// keeps it.
    pub fn written(&self, s: &Stroke, measure: &mut dyn TextMeasure) -> Result<Mark, Problem> {
        let r = locked(&self.0.now);
        let nowhere = || Problem::mismatch("handwriting can't be kept on this page");
        let [sx, sy, _] = *s.points.first().ok_or_else(nowhere)?;
        let (a, (x, y, by), quote, into) = match &self.0.parts {
            Parts::Pages(_) => {
                let (w, h) = self.0.sizes.get(r.at).ok_or_else(nowhere)?;
                let by = r.shown.w / w;
                (0, (r.shown.x, r.shown.y, by), format!("Page {}", r.at + 1), f64::from(((sy - r.shown.y) / by / h).clamp(0.0, 0.999)))
            }
            Parts::Chapters(_) => {
                let page = r.sheet().ok_or_else(nowhere)?;
                let a = letter_at(page, sx, sy, measure).ok_or_else(nowhere)?;
                let words: String = r.chapter.text().iter().skip(a).take(60).collect();
                let quote = words.trim().to_owned();
                // It hangs where its words are found again.
                let a = r.chapter.find("", &quote).filter(|a| r.on_page().contains(a)).unwrap_or(a);
                (a, r.hangs(a, measure).ok_or_else(nowhere)?, quote, a as f64 / r.chapter.letters.max(1) as f64)
            }
        };
        let fine = |n: f32| (n * 1000.0).round() / 1000.0;
        let pts = s.points.iter().flat_map(|[px, py, p]| [fine((px - x) / by), fine((py - y) / by), fine(*p)]).collect();
        let k = Kept { t: s.tool, w: fine(s.width / by), o: s.opacity, a, pts };
        let data = serde_json::to_string(&k).map_err(|e| Problem::mismatch(e.to_string()))?;
        let (chapter, pos) = (r.at, r.at as f64 + into);
        Ok(Mark { kind: "ink".into(), chapter, pos, quote, color: s.color.clone(), data, ..Mark::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Chapter, Sheet};
    use witty_screens::scene::RoughMeasure;

    #[test]
    fn a_place_on_a_page_is_a_letter_and_letters_have_a_place() {
        let c = Chapter::read("<p>Some <b>bold</b> words that go on.</p><ul><li>one</ul>");
        let sheet = Sheet { area: Rect::new(20.0, 20.0, 600.0, 400.0), size: 16.0, heavier: 0, books: Default::default() };
        let pages = c.pages(sheet, &Default::default(), &mut RoughMeasure);
        let of = c.range("Some ", "bold words").unwrap();
        assert_eq!(c.text()[of.clone()].iter().collect::<String>(), "bold words");
        let found = boxes(&pages[0], &of, &mut RoughMeasure);
        assert_eq!(found.len(), 1, "one line is one box: {found:?}");
        let middle = found[0].y + found[0].h / 2.0;
        assert_eq!(letter_at(&pages[0], found[0].x + 1.0, middle, &mut RoughMeasure), Some(of.start));
    }

    #[test]
    fn a_line_is_touched_beside_it_and_not_past_its_end() {
        let s = Stroke { width: 4.0, points: vec![[0.0, 0.0, 0.5], [100.0, 0.0, 0.5]], ..Stroke::default() };
        assert!(s.touches(50.0, 7.0, 6.0) && !s.touches(50.0, 9.0, 6.0) && !s.touches(110.0, 0.0, 6.0));
        assert!(!Stroke::default().touches(0.0, 0.0, 6.0));
    }
}
