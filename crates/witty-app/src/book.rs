// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A book, a comic or a paper that is read in the app's own window, with no web view: the module takes it
//! apart (`extends.readers` with `book: true`), and the app draws its pages as the scenes it draws
//! everything else with. Where the person is, is kept as the module's own view keeps it, so either goes on
//! where the other stopped.

use crate::{
    core::{Core, locked},
    draw::{Look, Margins},
    flow::{Chapter, Ink, Page, Sheet, What, inline},
    fonts::{Fonts, Names},
    marks::{self, Mark},
    place::Place,
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, Mutex},
};
use witty_api::Problem;
use witty_host::{Asset, FILE_LASTS};
use witty_screens::{
    Action,
    scene::{Access, Align, Paint, Piece, Rect, Scene, Stop, TextMeasure, When},
};

/// How many pictures of a chapter are asked for at the same time.
const PICTURES_AT_ONCE: usize = 4;

/// The node every piece of a page belongs to.
const NODE: &str = "page";

/// Where to turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// One page on.
    Next,
    /// One page back.
    Back,
    /// To the first page.
    First,
    /// To the last one.
    Last,
}

/// An entry of a book's table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// What it is called.
    pub title: String,
    /// How deep it is under others.
    pub depth: usize,
    /// Where it leads, for [`Book::follow`].
    pub to: String,
}

/// Words that were found in a book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The chapter, from 0.
    pub chapter: usize,
    /// The words with some around them.
    pub snippet: String,
    /// The words as they are written.
    pub quote: String,
    /// A little text before them.
    pub before: String,
}

/// What it is made of.
#[derive(Debug)]
pub(crate) enum Parts {
    /// Pages that are pictures.
    Pages(usize),
    /// Chapters, by their paths.
    Chapters(Vec<String>),
}

/// A word of a page of pictures, and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// Its letters.
    pub text: String,
    /// On the page as it is shown, in the units of the page's own size.
    pub at: Rect,
    /// What comes after it.
    pub after: After,
}

/// What comes after a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// The next word, with nothing between.
    Nothing,
    /// A space.
    Space,
    /// The end of a line.
    Line,
    /// The end of a paragraph.
    Paragraph,
}

#[derive(Debug, Default)]
pub(crate) struct Reading {
    /// The page or chapter that is open, from 0.
    pub at: usize,
    /// How many letters of the chapter are behind the person.
    pub letters: usize,
    /// The address of the picture, or the chapter.
    picture: String,
    pub chapter: Arc<Chapter>,
    /// The book's own letters, as far as they are here.
    own: Names,
    /// The chapter as it was last laid out, and for what.
    pub laid: Option<(Sheet, Vec<Page>)>,
    /// Where the picture was last drawn.
    pub shown: Rect,
    /// The letters that are selected.
    pub selected: Option<Range<usize>>,
    /// The sentence that is read aloud.
    pub said: Option<Range<usize>>,
}

impl Reading {
    /// The page of the chapter the person is on.
    pub fn page(&self) -> usize {
        self.laid.as_ref().map_or(0, |(_, p)| p.iter().rposition(|p| p.from <= self.letters).unwrap_or(0))
    }
}

/// A book that is open. Clones are the same one.
#[derive(Clone)]
pub struct Book(pub(crate) Arc<Open>);

pub(crate) struct Open {
    pub core: Arc<Core>,
    view: String,
    pub item: String,
    title: String,
    right_to_left: bool,
    pub parts: Parts,
    contents: Vec<Content>,
    /// The size of each page, when the module says them.
    pub sizes: Vec<(f32, f32)>,
    pub now: Mutex<Reading>,
    /// What the person wrote on it.
    pub marks: Mutex<Vec<Mark>>,
    /// The fonts it brings, given back when it closes.
    fonts: tokio::sync::Mutex<Fonts>,
}

impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Book").field("title", &self.0.title).field("place", &self.place()).finish_non_exhaustive()
    }
}

/// A picture of a book by the address its scene has: a page the module draws, or one that is in the text.
pub(crate) async fn picture(core: &Core, address: &str) -> Result<(String, Vec<u8>), Problem> {
    let gone = || Problem::new(404, "WM4001", "It isn't there", "there is no such picture in the book");
    if address.starts_with("data:") {
        return inline(address).ok_or_else(gone);
    }
    let (path, query) = crate::visit::split(address);
    if let Some(item) = path.strip_prefix("/api/reader/").and_then(|p| p.strip_suffix("/chapter")) {
        let item = percent_encoding::percent_decode_str(item).decode_utf8_lossy();
        let of = |k: &str| query.get(k).map_or("", String::as_str);
        let (kind, bytes) = core.host.reader_chapter(&item, of("path"), of("ticket")).await?;
        return if kind.starts_with("image/") { Ok((kind, bytes)) } else { Err(gone()) };
    }
    let (item, n) = path.strip_prefix("/api/reader/").and_then(|p| p.split_once("/page/")).ok_or_else(gone)?;
    let item = percent_encoding::percent_decode_str(item).decode_utf8_lossy();
    let n = n.parse().map_err(|_| gone())?;
    core.host.reader_page(&item, n, query.get("ticket").map_or("", String::as_str)).await
}

impl Place {
    /// The book this place is, to be drawn by the app itself. None when the place isn't one of the module's
    /// readers, or the module doesn't take such a file apart (`book: true`): then its view is the only way
    /// to read it.
    pub async fn book(&self) -> Result<Option<Book>, Problem> {
        let Some((view, item)) = self.view().and_then(|s| Some((s.name, s.reads?))) else { return Ok(None) };
        let (core, me) = (self.core.clone(), &self.core.me);
        let given = core.host.reader_open(me, &view, &item)?;
        if !core.host.takes_books(given["format"].as_str().unwrap_or_default()) {
            return Ok(None);
        }
        let info = core.host.reader_ask("", me, &view, Some(&item), "reader.info", json!({})).await?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let list = |k: &str| info[k].as_array().into_iter().flatten();
        let spine: Vec<String> = list("spine").map(text).collect();
        let parts = match info["pages"].as_u64() {
            Some(n) if spine.is_empty() && n > 0 => Parts::Pages(usize::try_from(n).unwrap_or(0)),
            _ if !spine.is_empty() => Parts::Chapters(spine),
            _ => return Err(Problem::new(422, "WM3004", "There is nothing to read", "The file has no pages and no chapters.")),
        };
        let contents = list("toc")
            .map(|t| {
                let title = text(&t["title"]);
                // Two blanks before a title are a level.
                let depth = (title.len() - title.trim_start_matches(' ').len()) / 2;
                Content { title: title.trim().into(), depth, to: text(&t["href"]) }
            })
            .collect();
        let named = text(&given["book"]["title"]);
        let said = text(&info["title"]);
        let title = [said, named].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_else(|| self.title());
        let side = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n > 0.0);
        let sizes: Vec<(f32, f32)> = list("sizes").filter_map(|s| side(&s[0]).zip(side(&s[1]))).collect();
        // One that can't be read would put the others on the wrong pages.
        let sizes = if matches!(parts, Parts::Pages(n) if n == sizes.len()) { sizes } else { Vec::new() };
        let right_to_left = given["reading"] == "rtl";
        let book = Book(Arc::new(Open {
            core,
            view,
            item,
            title,
            right_to_left,
            parts,
            contents,
            sizes,
            now: Mutex::default(),
            marks: Mutex::default(),
            fonts: tokio::sync::Mutex::default(),
        }));
        book.open(given["start"].as_f64().unwrap_or_default()).await?;
        book.read_marks().await?;
        Ok(Some(book))
    }
}

impl Book {
    /// What it is called.
    pub fn title(&self) -> &str {
        &self.0.title
    }

    /// Its table of contents. None for one of pictures that says none.
    pub fn contents(&self) -> &[Content] {
        &self.0.contents
    }

    /// Its pages go from right to left, so the left arrow turns to the next one.
    pub fn right_to_left(&self) -> bool {
        self.0.right_to_left
    }

    /// How many pages of pictures or chapters it has.
    pub fn len(&self) -> usize {
        match &self.0.parts {
            Parts::Pages(n) => *n,
            Parts::Chapters(s) => s.len(),
        }
    }

    /// Never: a book with nothing in it doesn't open.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether it brings letters of its own, so that [`Letters::Own`](crate::Letters::Own) is one to offer. It
    /// goes by the chapters that were opened so far: a cover with no styles says nothing of the rest.
    pub fn own_letters(&self) -> bool {
        !locked(&self.0.now).own.is_empty()
    }

    /// Where the person is: the pages or chapters behind them with how far into this one as a fraction, and
    /// how many there are.
    pub fn place(&self) -> (f64, usize) {
        let r = locked(&self.0.now);
        // Its end is the next one's beginning, so only the last one is ever read whole.
        let most = if r.at + 1 < self.len() { r.chapter.letters.saturating_sub(1) } else { r.chapter.letters };
        let into = if r.chapter.letters == 0 { 0.0 } else { r.letters.min(most) as f64 / r.chapter.letters as f64 };
        (r.at as f64 + into, self.len())
    }

    /// The page of the chapter that shows, from 0, and how many it has in the window it was last drawn for.
    pub fn sheet(&self) -> (usize, usize) {
        let r = locked(&self.0.now);
        (r.page(), r.laid.as_ref().map_or(1, |(_, p)| p.len()))
    }

    /// Goes to a page or chapter, and into it by a number of letters that `into` finds.
    pub(crate) async fn load(&self, at: usize, into: impl FnOnce(&Chapter) -> usize) -> Result<(), Problem> {
        let (o, at) = (&*self.0, at.min(self.len().saturating_sub(1)));
        let (me, host) = (&o.core.me, &o.core.host);
        let address = |a: &Asset| host.reader_url_lasting("", me, &o.item, a, FILE_LASTS);
        locked(&o.now).selected = None;
        let read = match &o.parts {
            Parts::Pages(_) => Reading { at, picture: address(&Asset::Page(at)), ..Reading::default() },
            Parts::Chapters(spine) => {
                {
                    let mut r = locked(&o.now);
                    if r.at == at && !r.chapter.blocks.is_empty() {
                        r.letters = into(&r.chapter);
                        return Ok(());
                    }
                }
                let a = Asset::Chapter(spine[at].clone());
                let ticket = crate::visit::split(&address(&a)).1.remove("ticket").unwrap_or_default();
                let (_, bytes) = host.reader_chapter(&o.item, &spine[at], &ticket).await?;
                let mut chapter = Chapter::read(&String::from_utf8_lossy(&bytes));
                self.pictures(&mut chapter).await;
                let chapter = Arc::new(chapter);
                let own = self.fonts(&chapter).await;
                Reading { at, letters: into(&chapter), chapter, own, ..Reading::default() }
            }
        };
        *locked(&o.now) = read;
        Ok(())
    }

    /// Finds the pictures a chapter names by their path in the book. Their size has to be known before the pages are
    /// laid out; the picture itself is fetched again when its page shows, so a long chapter doesn't hold them all.
    async fn pictures(&self, chapter: &mut Chapter) {
        let o = &*self.0;
        let fetch = |path: String| async move {
            let a = Asset::Chapter(path.clone());
            let address = o.core.host.reader_url_lasting("", &o.core.me, &o.item, &a, FILE_LASTS);
            let bytes = picture(&o.core, &address).await.map(|(_, bytes)| bytes);
            (path, address, bytes)
        };
        let mut all = stream::iter(chapter.pictures()).map(fetch).buffer_unordered(PICTURES_AT_ONCE);
        while let Some((path, address, bytes)) = all.next().await {
            // One that isn't there stays an empty place that says what it was.
            chapter.found(&path, &address, &bytes.unwrap_or_default());
        }
    }

    /// Fetches the fonts a chapter brings that aren't here yet, from the book and nowhere else.
    async fn fonts(&self, chapter: &Chapter) -> Names {
        let o = &*self.0;
        let mut fonts = o.fonts.lock().await;
        // A file of the book is asked for as a chapter is.
        let fetch = |path: String| async move {
            let a = Asset::Chapter(path.clone());
            let address = o.core.host.reader_url_lasting("", &o.core.me, &o.item, &a, FILE_LASTS);
            let ticket = crate::visit::split(&address).1.remove("ticket").unwrap_or_default();
            o.core.host.reader_chapter(&o.item, &path, &ticket).await.ok().map(|(_, bytes)| bytes)
        };
        fonts.take(&chapter.fonts, fetch).await;
        fonts.names()
    }

    async fn open(&self, position: f64) -> Result<(), Problem> {
        let position = if position.is_finite() { position.clamp(0.0, self.len() as f64) } else { 0.0 };
        // The end of the last one is in it, not after it.
        let at = (position as usize).min(self.len() - 1);
        self.load(at, |c| ((position - at as f64) * c.letters as f64).round() as usize).await
    }

    /// Goes to a place as [`place`](Self::place) gives it, and keeps it.
    pub async fn go(&self, position: f64) -> Result<(), Problem> {
        self.open(position).await?;
        self.keep().await
    }

    /// Turns the page, and keeps the place. It goes by the page as it was last drawn. False: there is none
    /// further that way.
    pub async fn turn(&self, to: Turn) -> Result<bool, Problem> {
        let (at, page, from) = {
            let r = locked(&self.0.now);
            let from: Vec<usize> = r.laid.as_ref().map_or_else(|| vec![0], |(_, p)| p.iter().map(|p| p.from).collect());
            (r.at, r.page(), from)
        };
        let last = self.len() - 1;
        match to {
            Turn::Next if page + 1 < from.len() => locked(&self.0.now).letters = from[page + 1],
            Turn::Next if at < last => self.load(at + 1, |_| 0).await?,
            Turn::Back if page > 0 => locked(&self.0.now).letters = from[page - 1],
            Turn::Back if at > 0 => self.load(at - 1, |c| c.letters).await?,
            Turn::First if at > 0 || page > 0 => self.load(0, |_| 0).await?,
            Turn::Last if at < last || page + 1 < from.len() => self.load(last, |c| c.letters).await?,
            _ => return Ok(false),
        }
        self.keep().await?;
        Ok(true)
    }

    /// Goes where a link of a page or an entry of the contents leads: a chapter's path, with `#` and a place
    /// in it. False: it leads to nothing in the book.
    pub async fn follow(&self, to: &str) -> Result<bool, Problem> {
        let (path, place) = to.split_once('#').unwrap_or((to, ""));
        let at = match &self.0.parts {
            _ if path.is_empty() => Some(locked(&self.0.now).at),
            Parts::Chapters(s) => s.iter().position(|p| p == path),
            Parts::Pages(n) => path.parse().ok().filter(|p| p < n),
        };
        let Some(at) = at else { return Ok(false) };
        let place = percent_encoding::percent_decode_str(place).decode_utf8_lossy().into_owned();
        self.load(at, |c| c.places.get(&place).copied().unwrap_or(0)).await?;
        self.keep().await?;
        Ok(true)
    }

    /// Finds words in it.
    pub async fn search(&self, words: &str) -> Result<Vec<Hit>, Problem> {
        let o = &*self.0;
        let got = o.core.host.reader_ask("", &o.core.me, &o.view, Some(&o.item), "reader.search", json!({"q": words})).await?;
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let hit = |h: &Value| Hit {
            chapter: h["chapter"].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0),
            snippet: text(&h["snippet"]),
            quote: text(&h["quote"]),
            before: text(&h["prefix"]),
        };
        Ok(got["hits"].as_array().into_iter().flatten().map(hit).collect())
    }

    /// The words of a page of pictures, in the order they are read. None when the page is only a picture, or the
    /// module doesn't say them.
    pub async fn words(&self, page: usize) -> Result<Vec<Word>, Problem> {
        let o = &*self.0;
        if !matches!(o.parts, Parts::Pages(n) if page < n) {
            return Ok(Vec::new());
        }
        let got = match o.core.host.reader_ask("", &o.core.me, &o.view, Some(&o.item), "reader.words", json!({"n": page})).await {
            Err(p) if p.status == 501 => return Ok(Vec::new()),
            got => got?,
        };
        let word = |w: &Value| {
            let side = |i: usize| w["box"][i].as_f64().unwrap_or_default() as f32;
            Word {
                text: w["text"].as_str().unwrap_or_default().to_owned(),
                at: Rect::new(side(0), side(1), side(2), side(3)),
                after: match w["after"].as_str() {
                    Some("nothing") => After::Nothing,
                    Some("line") => After::Line,
                    Some("paragraph") => After::Paragraph,
                    _ => After::Space,
                },
            }
        };
        Ok(got["words"].as_array().into_iter().flatten().map(word).collect())
    }

    /// Goes to words that were found.
    pub async fn show(&self, h: &Hit) -> Result<(), Problem> {
        self.load(h.chapter, |c| c.find(&h.before, &h.quote).unwrap_or(0)).await?;
        self.keep().await
    }

    /// Keeps where the person is.
    pub(crate) async fn keep(&self) -> Result<(), Problem> {
        let o = &*self.0;
        let (position, total) = self.place();
        let at = json!({"position": position, "total": total});
        o.core.host.reader_ask("", &o.core.me, &o.view, Some(&o.item), "reader.progress", at).await.map(|_| ())
    }

    /// Lays out the page for a window and gives its scene to `paint`, with the app's own fonts. It asks the
    /// module nothing. A picture's address is for [`App::get`](crate::App::get). A link is a stop: one with
    /// `to` in its params is for [`follow`](Self::follow), and one of the kind `external` is for the
    /// person's browser.
    pub fn draw<T>(&self, look: &Look, measure: &mut dyn TextMeasure, paint: impl FnOnce(&Scene<'_>) -> T) -> T {
        let (window, theme) = (look.window(), look.theme());
        let [top, right, bottom, left] = window.insets;
        let inner = Rect::new(left, top, window.width - left - right, window.height - top - bottom);
        let mut r = locked(&self.0.now);
        let mut scene = Scene { height: window.height, covers: [0.0, 0.0], still: window.reduce_motion, ..Scene::default() };
        let piece = |part, rect, paint| Piece { node: NODE, part, rect, scroller: None, when: When::Always, paint };
        let ground = Paint::Box { fill: theme.colour("bg"), line: Default::default(), thick: 0.0, corner: 0.0 };
        scene.pieces.push(piece("", Rect::new(0.0, 0.0, window.width, window.height), ground));
        let (edge, widest) = look.books.room(inner.w);
        if let Parts::Pages(n) = self.0.parts {
            let inner = if look.books.margins == Margins::Wide { inner.inset(edge) } else { inner };
            r.shown = match self.0.sizes.get(r.at) {
                Some((w, h)) => {
                    let fit = (inner.w / w).min(inner.h / h);
                    let (w, h) = (w * fit, h * fit);
                    Rect::new(inner.x + (inner.w - w) / 2.0, inner.y + (inner.h - h) / 2.0, w, h)
                }
                None => inner,
            };
            let picture =
                Paint::Picture { url: &r.picture, fill: false, corner: 0.0, before: theme.colour("bg"), tint: None, whole: false };
            scene.pieces.push(piece("", r.shown, picture));
            for (rect, colour) in marks::on_picture(&locked(&self.0.marks), &r) {
                scene.pieces.push(piece("", rect, Paint::Box { fill: colour, line: Default::default(), thick: 0.0, corner: 2.0 }));
            }
            scene.access.push(told("", inner, "image", format!("{}, page {} of {n}", self.0.title, r.at + 1)));
            return paint(&scene);
        }
        let size = 18.0 * window.text_scale;
        let wide = (inner.w - 2.0 * edge).min(size * widest).max(80.0);
        let high = (inner.h - 2.0 * edge).max(size * 3.0);
        let sheet = Sheet {
            area: Rect::new((inner.x + (inner.w - wide) / 2.0).round(), inner.y + edge, wide.round(), high.round()),
            size,
            heavier: if window.bold_text { 200 } else { 0 },
            books: look.books,
        };
        if r.laid.as_ref().is_none_or(|(s, _)| *s != sheet) {
            let pages = r.chapter.pages(sheet, &r.own, measure);
            r.laid = Some((sheet, pages));
        }
        let r = &*r;
        let page = &r.laid.as_ref().expect("it was just laid out").1[r.page()];
        for (rect, colour) in marks::behind_words(&locked(&self.0.marks), r, page, theme.colour("accent"), measure) {
            scene.pieces.push(piece("", rect, Paint::Box { fill: colour, line: Default::default(), thick: 0.0, corner: 2.0 }));
        }
        // A stop has a name of its own, by its place on the page.
        let names: Vec<String> = (0..page.bits.len()).map(|i| format!("link{i}")).collect();
        let mut told_of: BTreeMap<usize, (Rect, String)> = BTreeMap::new();
        for (b, name) in page.bits.iter().zip(&names) {
            let what = &r.chapter.blocks[b.block].what;
            let mut part = "";
            let shown = match (&b.paint, what) {
                (Ink::Words { text, style, link, faint }, _) => {
                    let (rect, words) = told_of.entry(b.block).or_insert_with(|| (b.rect, String::new()));
                    *rect = around(*rect, b.rect);
                    if !words.is_empty() && !words.ends_with(char::is_whitespace) && !text.starts_with(char::is_whitespace) {
                        words.push(' ');
                    }
                    words.push_str(text);
                    if let Some(to) = link {
                        part = name;
                        let web = ["https://", "http://", "mailto:"].iter().any(|p| to.starts_with(p));
                        let action = if web {
                            Action { kind: "external".into(), url: to.clone(), ..Action::default() }
                        } else {
                            Action::command("book.follow", "").with("to", to.as_str())
                        };
                        scene.stops.push(Stop {
                            node: NODE,
                            part,
                            rect: b.rect,
                            scroller: None,
                            focus: None,
                            action: Some(Cow::Owned(action)),
                        });
                        scene.access.push(told(part, b.rect, "link", text.clone()));
                    }
                    let token = if link.is_some() {
                        "accentText"
                    } else if *faint {
                        "fg2"
                    } else {
                        "fg"
                    };
                    let colour = theme.colour(if *faint && window.high_contrast { "fg" } else { token });
                    Paint::Text { text: Cow::Borrowed(text), style: *style, colour, lines: 1, align: Align::Start }
                }
                (Ink::Picture, What::Picture { src, alt, .. }) => {
                    scene.access.push(told("", b.rect, "image", alt.clone()));
                    Paint::Picture { url: src, fill: false, corner: 0.0, before: theme.colour("bg2"), tint: None, whole: false }
                }
                _ => Paint::Box { fill: theme.colour("fg3"), line: Default::default(), thick: 0.0, corner: 0.0 },
            };
            scene.pieces.push(piece(part, b.rect, shown));
        }
        for (block, (rect, words)) in told_of {
            let role = match &r.chapter.blocks[block].what {
                What::Words { level, .. } if *level > 0 => format!("heading {level}"),
                _ => "paragraph".into(),
            };
            scene.access.push(told("", rect, &role, words));
        }
        // It is read out from the top down.
        scene.access.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y));
        paint(&scene)
    }
}

fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

fn told<'d>(part: &'d str, rect: Rect, role: &str, label: String) -> Access<'d> {
    Access {
        node: NODE,
        part,
        rect,
        scroller: None,
        parent: None,
        role: role.into(),
        label,
        place: None,
        progress: None,
        selected: false,
        expanded: None,
        checked: None,
        mixed: false,
        disabled: false,
        range: None,
        input: "",
        secret: false,
        reveal: false,
        multiline: false,
    }
}
