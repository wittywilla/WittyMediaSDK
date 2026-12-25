// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a reader view asks for with the bridge's `reader.*` calls, from a made-up library of three
//! books: a comic (pictures drawn by code), a PDF (a few hundred bytes, written by hand) and an
//! EPUB (two chapters of made-up text). A real host answers the same calls from the server's own
//! files; this one lets a reader be made and tested without any.

use crate::{Kind, WittyHost};
use axum::{body::Body, http::Request};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use witty_api::{Problem, module::Person};
use witty_hostkit::{routes, token::Claims};
use witty_schemas::MAX_SEARCH_HITS;

/// How long the address of a page or a chapter is good for.
pub const LASTS: Duration = Duration::from_secs(10 * 60);

/// How long the address of the book's file is good for: long enough to read from with range
/// requests for a sitting, since a PDF viewer can't swap the address of a document it has open.
pub const FILE_LASTS: Duration = Duration::from_secs(60 * 60);

/// The most a page a book module answers may be: 16 MiB.
pub const PAGE_MOST: usize = 16 << 20;

/// The most a chapter a book module answers may be: 8 MiB (and the same for its info and search).
pub const CHAPTER_MOST: usize = 8 << 20;

/// The made-up PDF: one page, with one line of text.
pub const PDF: &[u8] = include_bytes!("book.pdf");
/// The novel and the comic, for a module that takes books apart itself and reads the item's file.
const EPUB: &[u8] = include_bytes!("book.epub");
const CBZ: &[u8] = include_bytes!("book.cbz");

/// What is in the file of the library's book with this path, if it is one.
pub(crate) fn made_file(path: &str) -> Option<&'static [u8]> {
    let b = BOOKS.iter().find(|b| b.file == path.rsplit('/').next().unwrap_or(path))?;
    Some(match b.format {
        "epub" => EPUB,
        "cbz" => CBZ,
        _ => PDF,
    })
}

/// One book of the test library.
#[derive(Debug, Clone, Copy)]
pub struct Book {
    /// The item that is the book.
    pub item: &'static str,
    /// Its format.
    pub format: &'static str,
    /// Its title.
    pub title: &'static str,
    /// Who made it up.
    pub author: &'static str,
    /// The file the library says the item has.
    pub file: &'static str,
}

/// The books: one of each format.
pub const BOOKS: [Book; 3] = [
    Book { item: "9", format: "cbz", title: "Sample comic", author: "A. Nobody", file: "sample-comic.cbz" },
    Book { item: "10", format: "pdf", title: "Sample paper", author: "B. Nobody", file: "sample-paper.pdf" },
    Book { item: "11", format: "epub", title: "Sample novel", author: "C. Nobody", file: "sample-novel.epub" },
];

/// How many pages the comic has.
pub const PAGES: usize = 5;

/// The chapters of the novel: path, title and the chapter as a publisher's tool might have left it,
/// with what a host must not hand to a view (a script, an event handler, a frame).
const CHAPTERS: [(&str, &str, &str); 2] = [
    (
        "text/one.xhtml",
        "The harbour lantern",
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title><style>p{margin:0 0 1em}</style><script>steal()</script></head><body onload="steal()"><h1>The harbour lantern</h1><p onclick="steal()">The keeper lit the lantern at dusk, as she had every evening of that long autumn.</p><p>Fog came in over the harbour, and the lantern's light grew soft at its edges. <a href="javascript:steal()">Nobody</a> came.</p><iframe src="https://example.com/x"></iframe></body></html>"#,
    ),
    (
        "text/two.xhtml",
        "The long way home",
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Two</title></head><body><h1>The long way home</h1><p>By morning the fog had gone. She walked the long way home, past the quiet boats.</p><p>The lantern would keep until evening.</p></body></html>"#,
    ),
];

/// A book of the library, if the item is one.
pub fn book(item: &str) -> Option<&'static Book> {
    BOOKS.iter().find(|b| b.item == item)
}

/// A page of the comic, drawn by code: a coloured panel, a circle and the number.
pub fn page_svg(n: usize) -> String {
    let hue = (n * 67 + 20) % 360;
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="1200" viewBox="0 0 800 1200"><title>Page {p}</title><rect width="800" height="1200" fill="hsl({hue} 40% 85%)"/><rect x="40" y="40" width="720" height="520" fill="hsl({hue} 45% 60%)" stroke="black" stroke-width="6"/><rect x="40" y="600" width="340" height="560" fill="hsl({h2} 45% 70%)" stroke="black" stroke-width="6"/><rect x="420" y="600" width="340" height="560" fill="hsl({h3} 45% 70%)" stroke="black" stroke-width="6"/><circle cx="400" cy="300" r="{r}" fill="white" stroke="black" stroke-width="6"/><text x="400" y="340" font-family="sans-serif" font-size="120" text-anchor="middle">{p}</text></svg>"#,
        p = n + 1,
        h2 = (hue + 120) % 360,
        h3 = (hue + 240) % 360,
        r = 90 + 12 * (n % 4)
    )
}

/// The text of a chapter's HTML, without its tags.
fn text_of(html: &str) -> String {
    // What a page doesn't show: its title and styles.
    let mut shown = html.to_owned();
    for name in ["style", "title"] {
        while let Some(from) = shown.to_ascii_lowercase().find(&format!("<{name}")) {
            let end = shown.to_ascii_lowercase()[from..].find(&format!("</{name}>")).map_or(shown.len(), |e| from + e + name.len() + 3);
            shown.replace_range(from..end, "");
        }
    }
    let html = shown.as_str();
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The chapter as it is given to a view: the text and its markup, with no script, no frames, no
/// event handlers and no address that runs code. A real host does this with a real parser; this is
/// the same contract in a few lines, for a library of one's own made-up chapters.
pub fn sanitise(html: &str) -> String {
    const WITH_CONTENT: [&str; 5] = ["script", "iframe", "object", "embed", "noscript"];
    const ALONE: [&str; 3] = ["base", "link", "meta"];
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |e| &after[e + 3..]);
            continue;
        }
        // A tag that never ends is dropped with whatever follows it.
        let Some(end) = tag_end(rest) else {
            rest = "";
            break;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or_default().to_lowercase();
        if WITH_CONTENT.contains(&name.as_str()) {
            if !closing && !tag.ends_with('/') {
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&format!("</{name}")).and_then(|c| rest[c..].find('>').map(|e| &rest[c + e + 1..])).unwrap_or("");
            }
            continue;
        }
        if ALONE.contains(&name.as_str()) {
            continue;
        }
        if closing {
            out.push_str(&format!("<{tag}>"));
            continue;
        }
        out.push('<');
        out.push_str(&name);
        out.push_str(&clean_attributes(&tag[name.len()..]));
        out.push('>');
    }
    out.push_str(rest);
    out
}

/// Where a tag ends: the first `>` that isn't inside a quoted value.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// A tag's attributes without the ones that run code or load a page: on*, srcdoc, and addresses
/// that start with javascript:, vbscript: or data:text/html.
fn clean_attributes(s: &str) -> String {
    let (selfclosed, s) = s.strip_suffix('/').map_or((false, s), |s| (true, s));
    let mut out = String::new();
    let mut c = s.trim_start().chars().peekable();
    loop {
        while c.next_if(|c| c.is_whitespace()).is_some() {}
        let mut name = String::new();
        while let Some(x) = c.next_if(|x| !x.is_whitespace() && *x != '=') {
            name.push(x);
        }
        if name.is_empty() {
            break;
        }
        while c.next_if(|c| c.is_whitespace()).is_some() {}
        let mut value = None;
        if c.next_if(|c| *c == '=').is_some() {
            while c.next_if(|c| c.is_whitespace()).is_some() {}
            let mut v = String::new();
            match c.next_if(|c| *c == '"' || *c == '\'') {
                Some(q) => {
                    for x in c.by_ref() {
                        if x == q {
                            break;
                        }
                        v.push(x);
                    }
                }
                None => {
                    while let Some(x) = c.next_if(|x| !x.is_whitespace()) {
                        v.push(x);
                    }
                }
            }
            value = Some(v);
        }
        let lower = name.to_lowercase();
        let address = value.as_deref().unwrap_or_default().trim_start().to_lowercase();
        let runs = lower.starts_with("on")
            || lower == "srcdoc"
            || ["javascript:", "vbscript:", "data:text/html"].iter().any(|p| address.replace(['\t', '\n', '\r'], "").starts_with(p));
        if runs {
            continue;
        }
        out.push(' ');
        out.push_str(&name);
        if let Some(v) = value {
            out.push_str(&format!("=\"{}\"", v.replace('"', "&quot;")));
        }
    }
    if selfclosed {
        out.push_str(" /");
    }
    out
}

/// A line a reader reported, kept by the host.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The module and its view.
    pub from: String,
    /// `error`, `warn` or `info`.
    pub level: String,
    /// What it said.
    pub message: String,
    /// Its detail.
    pub detail: Value,
}

/// The book a reader view was opened for: one of the test library, or a file of a folder library.
#[derive(Debug, Clone)]
struct Opened {
    item: String,
    format: String,
    title: String,
    author: String,
    year: Option<i64>,
    /// Its file, for a book of a folder library. None for one of the test library.
    file: Option<PathBuf>,
}

/// The format a file's name says it has: its ending, in lower case.
fn format_of(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default()
}

#[derive(Debug, Default)]
struct Shared {
    progress: BTreeMap<(String, String), Stopped>,
    reports: Vec<Report>,
    /// Where the places are written after each change, if anywhere.
    file: Option<PathBuf>,
}

/// Where a person stopped in a book.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Stopped {
    /// Where, as the reader counts it.
    pub position: f64,
    /// Out of how much.
    pub total: f64,
    /// When, if it is known.
    #[serde(default)]
    pub at: Option<jiff::Timestamp>,
}

/// One place, as the file keeps it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Place {
    person: String,
    item: String,
    #[serde(flatten)]
    at: Stopped,
}

/// What readers keep, for every person: where each stopped (per person and book) and what they
/// reported. Annotations, bookmarks, reader settings and definitions are the reader module's own
/// data, kept by its own routes. Hosts started with clones of the same `Readers` share what is
/// kept, and a host started with its own has it to itself.
#[derive(Debug, Clone, Default)]
pub struct Readers(Arc<Mutex<Shared>>);

impl Readers {
    /// Readers whose places are kept in a file, so they are there when the host starts again. A file
    /// that isn't there yet, or can't be read, is no places.
    pub fn kept(file: impl Into<PathBuf>) -> Self {
        let file = file.into();
        let places: Vec<Place> = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let progress = places.into_iter().map(|p| ((p.person, p.item), p.at)).collect();
        Self(Arc::new(Mutex::new(Shared { progress, reports: vec![], file: Some(file) })))
    }

    /// Keeps where a person stopped in a book.
    fn stopped(&self, person: &str, item: &str, at: Stopped) -> Result<(), Problem> {
        let mut s = self.get();
        s.progress.insert((person.to_owned(), item.to_owned()), at);
        let Some(file) = &s.file else { return Ok(()) };
        let one = |((person, item), at): (&(String, String), &Stopped)| Place { person: person.clone(), item: item.clone(), at: *at };
        let all: Vec<Place> = s.progress.iter().map(one).collect();
        let new = file.with_extension("new");
        std::fs::write(&new, serde_json::to_vec(&all).unwrap_or_default())
            .and_then(|()| std::fs::rename(&new, file))
            .map_err(|e| Problem::new(500, "WM3004", "Something went wrong", format!("the place in the book can't be kept: {e}")))
    }

    fn get(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().expect("never held over a panic")
    }

    /// Where a person stopped in a book: the position and the total they last saved.
    pub fn progress(&self, person: &str, item: &str) -> Option<(f64, f64)> {
        self.get().progress.get(&(person.to_owned(), item.to_owned())).map(|s| (s.position, s.total))
    }

    /// Where a person stopped in every book, by its item.
    pub fn places(&self, person: &str) -> BTreeMap<String, Stopped> {
        self.get().progress.iter().filter(|((p, _), _)| p == person).map(|((_, i), at)| (i.clone(), *at)).collect()
    }

    /// Takes in where a person stopped in a book, as an app does with what it kept elsewhere.
    pub fn put_place(&self, person: &str, item: &str, at: Stopped) -> Result<(), Problem> {
        if ![at.position, at.total].iter().all(|n| n.is_finite() && *n >= 0.0) {
            return Err(Problem::mismatch("a place is a position and a total, 0 or more"));
        }
        self.stopped(person, item, at)
    }

    /// What readers reported, oldest first.
    pub fn reports(&self) -> Vec<Report> {
        self.get().reports.clone()
    }
}

/// What a reader view asks for the address of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asset {
    /// The book's file.
    File,
    /// A page of a comic, counting from 0.
    Page(usize),
    /// A chapter of an EPUB, by its path.
    Chapter(String),
}

impl Asset {
    fn claims(&self, item: &str) -> Vec<String> {
        let (kind, arg) = match self {
            Self::File => ("file", String::new()),
            Self::Page(n) => ("page", n.to_string()),
            Self::Chapter(p) => ("chapter", p.clone()),
        };
        vec![format!("reader:{kind}"), item.to_owned(), arg]
    }
}

const CODE_NOT_READER: &str = "WM4015";
const CODE_KIND: &str = "WM4016";
const CODE_NOT_CLAIMED: &str = "WM4019";

fn gone(what: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what}"))
}

fn wrong_kind(item: &str, what: &str) -> Problem {
    Problem::new(409, CODE_KIND, "Not for this kind of book", format!("{what} isn't for item {item:?}'s format"))
        .fix("Ask reader.info what the book has.")
}

impl WittyHost {
    /// The test library's books.
    pub fn books(&self) -> Vec<Book> {
        BOOKS.to_vec()
    }

    /// What readers keep. Clones are the same.
    pub fn readers(&self) -> &Readers {
        &self.0.o.readers
    }

    /// Checks that a view is one the manifest names as a reader of this item's format, and that the
    /// item is a book. Every reader call starts here.
    fn reader_of(&self, view: &str, item: Option<&str>) -> Result<Opened, Problem> {
        let claims = self.0.o.manifest.extends.readers.iter().filter(|r| r.view == view).collect::<Vec<_>>();
        if claims.is_empty() {
            return Err(Problem::new(
                403,
                CODE_NOT_READER,
                "Not a reader view",
                format!("the view {view:?} isn't named in extends.readers, so it has no reader calls"),
            )
            .fix("Declare it in extends.readers with the formats it reads."));
        }
        let Some(item) = item else {
            return Err(Problem::new(
                403,
                CODE_NOT_READER,
                "Not a reader view",
                "the view wasn't opened for a book, so it has no reader calls",
            ));
        };
        if self.state().item(item).is_none() {
            return Err(gone(&format!("item {item:?}")));
        }
        let b = self
            .opened(item)
            .ok_or_else(|| Problem::new(404, CODE_NOT_CLAIMED, "Not a book this reader reads", format!("item {item:?} isn't a book")))?;
        if !claims.iter().any(|r| r.formats.iter().any(|f| f.eq_ignore_ascii_case(&b.format))) {
            return Err(Problem::new(
                404,
                CODE_NOT_CLAIMED,
                "Not a book this reader reads",
                format!("the view {view:?} doesn't claim the format {}", b.format),
            )
            .fix("List the format in extends.readers[].formats."));
        }
        Ok(b)
    }

    /// The book an item is: one of the test library, or in a folder library the item's first file, whose
    /// ending is its format.
    fn opened(&self, item: &str) -> Option<Opened> {
        if let Some(b) = self.made_book(item) {
            let year = (b.format != "pdf").then(|| 2000 + b.item.parse::<i64>().unwrap_or(0));
            let (item, format) = (b.item.to_owned(), b.format.to_owned());
            return Some(Opened { item, format, title: b.title.to_owned(), author: b.author.to_owned(), year, file: None });
        }
        let s = self.state();
        let i = s.item(item)?.clone();
        let first = i.files.first()?;
        let file = s.disk_file(&i, &first.path)?;
        let author = i.fields.iter().find(|(k, _)| k.rsplit('.').next() == Some("author")).and_then(|(_, v)| v.as_str());
        Some(Opened {
            format: format_of(&first.path),
            author: author.unwrap_or_default().to_owned(),
            title: i.title.clone(),
            year: i.year,
            item: i.id.clone(),
            file: Some(file),
        })
    }

    /// A book of the test library, which an app has none of.
    fn made_book(&self, item: &str) -> Option<&'static Book> {
        book(item).filter(|_| !self.0.o.app)
    }

    /// The file of a folder library's book, for whoever holds the ticket of an address made for it:
    /// [`serve_file`](crate::serve_file) sends it a piece at a time. None for a book of the test
    /// library, which [`reader_file`](Self::reader_file) gives.
    pub fn reader_disk_file(&self, item: &str, ticket: &str) -> Result<Option<PathBuf>, Problem> {
        self.reader_ticket(item, &Asset::File, ticket)?;
        Ok(self.opened(item).and_then(|b| b.file))
    }

    /// What a host gives a reader view that is opened for an item: the params of its `hello`.
    pub fn reader_open(&self, person: &Person, view: &str, item: &str) -> Result<Value, Problem> {
        let b = self.reader_of(view, Some(item))?;
        let start = self.0.o.readers.progress(&person.id, item).map_or(0.0, |p| p.0);
        let mut book = json!({"title": b.title, "year": b.year});
        if !b.author.is_empty() {
            book["author"] = b.author.clone().into();
        }
        let mut params = json!({"item": b.item, "format": b.format, "start": start, "key": b.item, "book": book});
        if b.format == "cbz" {
            params["reading"] = json!("ltr");
        }
        Ok(params)
    }

    /// The address of something a reader view asked for, for a person, for a time of its own. The
    /// address is made for this item and this one page, chapter or file, and for nothing else.
    pub fn reader_url_lasting(&self, base: &str, person: &Person, item: &str, what: &Asset, lasts: Duration) -> String {
        let claims = Claims {
            module: self.0.o.manifest.id.clone(),
            process: String::new(),
            person: Some(person.clone()),
            capabilities: what.claims(item),
        };
        let ticket = self.0.signer.mint(claims, lasts).0;
        let id = witty_api::rt::escape(item);
        let base = base.trim_end_matches('/');
        match what {
            Asset::File => format!("{base}/api/reader/{id}/file?ticket={ticket}"),
            Asset::Page(n) => format!("{base}/api/reader/{id}/page/{n}?ticket={ticket}"),
            Asset::Chapter(p) => format!("{base}/api/reader/{id}/chapter?path={}&ticket={ticket}", witty_api::rt::escape(p)),
        }
    }

    fn reader_ticket(&self, item: &str, what: &Asset, ticket: &str) -> Result<Person, Problem> {
        let c = self.0.signer.verify(ticket)?;
        if c.module != self.0.o.manifest.id || c.capabilities != what.claims(item) {
            return Err(Problem::new(403, "WM2003", "Not for this item", "the address was made for another book, page or chapter"));
        }
        c.person.ok_or_else(|| Problem::new(403, "WM2003", "Not for this item", "the address was made for nobody"))
    }

    /// The book's file an address made for it serves: its type and bytes.
    pub fn reader_file(&self, item: &str, ticket: &str) -> Result<(&'static str, Vec<u8>), Problem> {
        self.reader_ticket(item, &Asset::File, ticket)?;
        let b = self.made_book(item).ok_or_else(|| gone(&format!("book {item:?}")))?;
        match b.format {
            "pdf" => Ok(("application/pdf", PDF.to_vec())),
            _ => Err(wrong_kind(item, "the file")),
        }
    }

    /// The picture of a page an address made for it serves: the module's own route when it takes
    /// books apart (`book: true`), at most 16 MiB, else the comic of the test library.
    pub async fn reader_page(&self, item: &str, n: usize, ticket: &str) -> Result<(String, Vec<u8>), Problem> {
        let person = self.reader_ticket(item, &Asset::Page(n), ticket)?;
        if let Some(b) = self.opened(item).filter(|b| self.takes_books(&b.format)) {
            let path = format!("/reader/{}/pages/{n}", witty_api::rt::escape(&b.item));
            return self.book_route(&person, "readerPage", &path, PAGE_MOST).await;
        }
        match self.made_book(item) {
            Some(b) if b.format == "cbz" && n < PAGES => Ok(("image/svg+xml".into(), page_svg(n).into_bytes())),
            Some(b) if b.format == "cbz" => Err(gone(&format!("page {n}"))),
            _ => Err(wrong_kind(item, "a page")),
        }
    }

    /// The chapter an address made for it serves, sanitised: the module's own route when it takes
    /// books apart (`book: true`), at most 8 MiB, else the EPUB of the test library.
    pub async fn reader_chapter(&self, item: &str, path: &str, ticket: &str) -> Result<(String, Vec<u8>), Problem> {
        let person = self.reader_ticket(item, &Asset::Chapter(path.to_owned()), ticket)?;
        if let Some(b) = self.opened(item).filter(|b| self.takes_books(&b.format)) {
            let at = format!("/reader/{}/chapter?path={}", witty_api::rt::escape(&b.item), witty_api::rt::escape(path));
            return self.book_route(&person, "readerChapter", &at, CHAPTER_MOST).await;
        }
        match self.made_book(item) {
            Some(b) if b.format == "epub" => {
                let c = CHAPTERS.iter().find(|c| c.0 == path).ok_or_else(|| gone(&format!("chapter {path:?}")))?;
                Ok(("text/html; charset=utf-8".into(), sanitise(c.2).into_bytes()))
            }
            _ => Err(wrong_kind(item, "a chapter")),
        }
    }

    /// Whether the module takes books of this format apart: a reader entry with `book: true`
    /// that lists the format. Then it answers info, page, chapter and search; the host keeps the
    /// file, progress and report.
    pub fn takes_books(&self, format: &str) -> bool {
        self.0.o.manifest.extends.readers.iter().any(|r| r.book && r.formats.iter().any(|f| f.eq_ignore_ascii_case(format)))
    }

    /// Asks one of the module's host routes, as the host does for a person, and gives its answer's
    /// Content-Type and body, which can't be longer than `most` bytes.
    async fn book_route(&self, person: &Person, operation: &str, target: &str, most: usize) -> Result<(String, Vec<u8>), Problem> {
        let broken = |why: String| Problem::new(502, "WM3004", "Something went wrong", format!("{operation}: {why}"));
        let table = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = table.named(operation).ok_or_else(|| Problem::not_answered(operation))?;
        let name = match routes::process(op) {
            "" => self.0.o.manifest.main().unwrap_or("main"),
            n => n,
        };
        let req = Request::get(target).body(Body::empty()).map_err(|_| Problem::mismatch("the request can't be made"))?;
        let asked = self.asked(Some(person), name, Duration::from_secs(30));
        let a = routes::forward(self.process(name)?.acquire().await?, &asked, req).await?;
        let status = a.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                404 => gone(&format!("answer of {operation}")),
                n => {
                    // The module's own reason, such as a book locked with a password, is what a person can act on.
                    let said = axum::body::to_bytes(a.into_body(), 16 << 10).await.unwrap_or_default();
                    match serde_json::from_slice::<Problem>(&said) {
                        Ok(p) if n < 500 && p.status == n && !p.title.is_empty() => p,
                        _ => broken(format!("the module answered {n}")),
                    }
                }
            });
        }
        let kind = a.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream").to_owned();
        let body = axum::body::to_bytes(a.into_body(), most)
            .await
            .map_err(|_| broken(format!("the answer is longer than {most} bytes, or could not be read")))?;
        Ok((kind, body.to_vec()))
    }

    /// `reader.info`, `reader.search` or `reader.words` from the module's route, checked as the bridge's answer is.
    async fn book_json(&self, person: &Person, method: &str, item: &str, params: &Value) -> Result<Value, Problem> {
        let id = witty_api::rt::escape(item);
        let (operation, target) = match method {
            "reader.info" => ("readerInfo", format!("/reader/{id}/info")),
            "reader.words" => ("readerWords", format!("/reader/{id}/pages/{}/words", params["n"].as_u64().unwrap_or_default())),
            _ => ("readerSearch", format!("/reader/{id}/search?q={}", witty_api::rt::escape(params["q"].as_str().unwrap_or_default()))),
        };
        let (_, bytes) = self.book_route(person, operation, &target, CHAPTER_MOST).await?;
        let mut answer: Value = serde_json::from_slice(&bytes)
            .map_err(|e| Problem::new(502, "WM3004", "Something went wrong", format!("{operation}: the answer isn't JSON: {e}")))?;
        if let Some(hits) = answer.get_mut("hits").and_then(Value::as_array_mut) {
            hits.truncate(MAX_SEARCH_HITS);
        }
        if let Some(m) = witty_schemas::check_reader_result(method, &answer).first() {
            return Err(Problem::new(502, "WM3004", "Something went wrong", format!("{operation}: {}: {}", m.pointer, m.message)));
        }
        Ok(answer)
    }

    /// Answers a reader call as a real host does. With a module that takes this book's format apart
    /// (`book: true`), `reader.info`, `reader.search` and `reader.words` are the module's answers, and
    /// `reader.page` and `reader.chapter` give addresses that [`reader_page`](Self::reader_page)
    /// and [`reader_chapter`](Self::reader_chapter) answer from the module. Everything else is
    /// the host's, as [`reader_call`](Self::reader_call) answers it.
    pub async fn reader_ask(
        &self,
        base: &str,
        person: &Person,
        view: &str,
        item: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, Problem> {
        if matches!(method, "reader.info" | "reader.search" | "reader.words") {
            let b = self.reader_ready(view, item, method, &params)?;
            if self.takes_books(&b.format) {
                return self.book_json(person, method, &b.item, &params).await;
            }
        }
        self.reader_call(base, person, view, item, method, params)
    }

    /// Checks what every reader call starts with: the method, the view, the item and the params.
    fn reader_ready(&self, view: &str, item: Option<&str>, method: &str, params: &Value) -> Result<Opened, Problem> {
        if !witty_schemas::READER_METHODS.contains(&method) {
            return Err(Problem::mismatch(format!("{method} isn't a reader call")));
        }
        let b = self.reader_of(view, item)?;
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        if let Some(m) = witty_schemas::check_bridge(&message).first() {
            return Err(Problem::mismatch(format!("{method}: {}: {}", m.pointer, m.message)));
        }
        Ok(b)
    }

    /// Answers a reader call of a view that was opened for an item, as the person looking, from the
    /// test library alone (`reader_ask` asks the module first when it takes books apart). `item` is
    /// what the host opened the view with; the view can't change it. Everything else about the book
    /// follows from it.
    pub fn reader_call(
        &self,
        base: &str,
        person: &Person,
        view: &str,
        item: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, Problem> {
        let b = self.reader_ready(view, item, method, &params)?;
        let own = !self.takes_books(&b.format);
        // A file no part of the module takes apart: only a PDF can be drawn from its file alone.
        if own && b.file.is_some() && !matches!(method, "reader.file" | "reader.progress" | "reader.report") {
            let why = format!("nothing here takes a {} file apart for {method}", b.format);
            return Err(Problem::new(501, "WM3001", "The book can't be taken apart", why)
                .fix("The module can do it itself: extends.readers with book: true."));
        }
        let p = params.as_object().cloned().unwrap_or_default();
        let r = &self.0.o.readers;
        let epub = || (b.format == "epub").then_some(()).ok_or_else(|| wrong_kind(&b.item, method));
        match method {
            "reader.info" => Ok(match b.format.as_str() {
                "cbz" => json!({"pages": PAGES}),
                "pdf" => json!({"pages": 1}),
                _ => json!({
                    "spine": CHAPTERS.iter().map(|c| c.0).collect::<Vec<_>>(),
                    "toc": CHAPTERS.iter().map(|c| json!({"title": c.1, "href": c.0})).collect::<Vec<_>>(),
                    "words": CHAPTERS.iter().map(|c| text_of(&sanitise(c.2)).split_whitespace().count()).collect::<Vec<_>>(),
                }),
            }),
            "reader.page" => {
                let n = p["n"].as_u64().unwrap_or_default() as usize;
                // A module that takes books apart knows its pages; the address is its to answer.
                if own && b.format != "cbz" {
                    return Err(wrong_kind(&b.item, method));
                }
                if own && n >= PAGES {
                    return Err(gone(&format!("page {n}")));
                }
                Ok(json!({"url": self.reader_url_lasting(base, person, &b.item, &Asset::Page(n), LASTS)}))
            }
            "reader.file" => {
                if b.format != "pdf" {
                    return Err(wrong_kind(&b.item, method));
                }
                let size = match &b.file {
                    Some(f) => std::fs::metadata(f).map_err(|e| gone(&format!("file of the book: {e}")))?.len(),
                    None => PDF.len() as u64,
                };
                Ok(json!({"url": self.reader_url_lasting(base, person, &b.item, &Asset::File, FILE_LASTS), "size": size}))
            }
            "reader.chapter" => {
                let path = p["path"].as_str().unwrap_or_default();
                if own {
                    epub()?;
                }
                if own && !CHAPTERS.iter().any(|c| c.0 == path) {
                    return Err(gone(&format!("chapter {path:?}")));
                }
                Ok(json!({"url": self.reader_url_lasting(base, person, &b.item, &Asset::Chapter(path.to_owned()), LASTS)}))
            }
            "reader.search" => {
                epub()?;
                let q: Vec<char> = p["q"].as_str().unwrap_or_default().to_lowercase().chars().collect();
                let mut hits = vec![];
                for (i, c) in CHAPTERS.iter().enumerate() {
                    let text: Vec<char> = text_of(&sanitise(c.2)).chars().collect();
                    let lower: Vec<char> = text.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
                    let mut at = 0;
                    while at + q.len() <= lower.len() && hits.len() < MAX_SEARCH_HITS {
                        if lower[at..at + q.len()] == q[..] {
                            let from = |n: usize| at.saturating_sub(n);
                            let side = |a: usize, b: usize| text[a..b.min(text.len())].iter().collect::<String>();
                            hits.push(json!({
                                "chapter": i,
                                "snippet": side(from(40), at + q.len() + 40),
                                "quote": side(at, at + q.len()),
                                "prefix": side(from(30), at),
                            }));
                            at += q.len().max(1);
                        } else {
                            at += 1;
                        }
                    }
                }
                Ok(json!({"hits": hits}))
            }
            // The test library has no words with places: a module that gives them is asked instead.
            "reader.words" => Err(wrong_kind(&b.item, method)),
            "reader.progress" => {
                let n = |k: &str| p[k].as_f64().unwrap_or_default();
                r.stopped(&person.id, &b.item, Stopped { position: n("position"), total: n("total"), at: Some(jiff::Timestamp::now()) })?;
                Ok(json!({}))
            }
            _ => {
                let (level, message) = (p["level"].as_str().unwrap_or("error"), p["message"].as_str().unwrap_or_default());
                let detail = p.get("detail").cloned().unwrap_or_else(|| Value::Object(Map::new()));
                let from = format!("{}:{view}", self.0.o.manifest.id);
                self.0.record.add(Kind::Log, &from, json!({"level": level, "text": message, "fields": detail}));
                let mut s = r.get();
                if s.reports.len() >= 1000 {
                    s.reports.remove(0);
                }
                s.reports.push(Report { from, level: level.into(), message: message.into(), detail });
                Ok(json!({}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chapter_loses_what_runs_code_and_keeps_its_text() {
        let html = r#"<p onclick = "x()" class=a>Hi <b>there</b></p><SCRIPT type="text/javascript">alert(1)</SCRIPT><a href="  JavaScript:x()">l</a><a href="two.xhtml#n">fine</a><img src="data:image/png;base64,AA" onerror='x()' /><base href="https://example.com/"><!-- <script> --><iframe src=x>no</iframe><object data=x></object><p srcdoc="<script>">q > r</p><p title="a > b">end</p><script>never closed"#;
        let out = sanitise(html);
        assert_eq!(
            out,
            r#"<p class="a">Hi <b>there</b></p><a>l</a><a href="two.xhtml#n">fine</a><img src="data:image/png;base64,AA" /><p>q > r</p><p title="a > b">end</p>"#
        );
        // The same twice, and nothing is left that a browser would run.
        assert_eq!(sanitise(&out), out);
        assert_eq!(text_of("<style>p{}</style><p>Hi <b>there</b></p><title>t</title>"), "Hi there");
    }

    #[test]
    fn the_made_up_pdf_has_a_table_that_points_at_its_objects() {
        assert!(PDF.len() < 1024, "a few hundred bytes");
        let text = String::from_utf8_lossy(PDF);
        let start: usize = text.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert!(PDF[start..].starts_with(b"xref\n0 6\n"), "startxref points at the table");
        let table = text[start..].lines().skip(2).take(6).collect::<Vec<_>>();
        for (n, line) in table.iter().enumerate().skip(1) {
            let at: usize = line[..10].parse().unwrap();
            assert!(PDF[at..].starts_with(format!("{n} 0 obj\n").as_bytes()), "object {n} is at {at}");
        }
        assert!(text.contains("(A made-up paper about lanterns.) Tj"));
    }

    #[test]
    fn the_comics_pages_are_pictures_drawn_by_code() {
        let pages: Vec<String> = (0..PAGES).map(page_svg).collect();
        assert!(pages.iter().all(|p| p.starts_with("<svg ") && p.ends_with("</svg>")));
        assert!(pages.windows(2).all(|w| w[0] != w[1]), "each is its own");
        assert!(pages[4].contains("<title>Page 5</title>"));
    }
}
