// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a reader view asks for with the bridge's `reader.*` calls, from a made-up library of three
//! books: a comic (pictures drawn by code), a PDF (a few hundred bytes, written by hand) and an
//! EPUB (two chapters of made-up text). A real host answers the same calls from the server's own
//! files; this one lets a reader be made and tested without any.

use crate::{Kind, WittyHost};
use axum::{body::Body, http::Request};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use witty_api::{Problem, module::Person};
use witty_hostkit::{routes, token::Claims};
use witty_schemas::{MAX_ANNOTATIONS, MAX_SEARCH_HITS};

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

/// What the test dictionary knows.
fn dictionary(word: &str) -> Vec<Value> {
    let one = |word: &str, phonetic: &str, part: &str, meaning: &str, example: &str| json!({"word": word, "phonetic": phonetic, "meanings": [{"partOfSpeech": part, "definitions": [{"definition": meaning, "example": example}]}]});
    match word.trim().to_lowercase().as_str() {
        "lantern" => {
            vec![one("lantern", "/ˈlæn.tən/", "noun", "A case with a light inside, to carry or hang.", "The keeper lit the lantern.")]
        }
        "harbour" => vec![one("harbour", "/ˈhɑː.bə/", "noun", "A place where boats may shelter.", "Fog came in over the harbour.")],
        "fog" => vec![one("fog", "/fɒɡ/", "noun", "Cloud at ground level, which makes it hard to see.", "By morning the fog had gone.")],
        _ => vec![],
    }
}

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

/// One annotation, as the host keeps it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Ann {
    id: i64,
    kind: String,
    chapter: i64,
    pos: f64,
    quote: String,
    prefix: String,
    suffix: String,
    color: String,
    note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
    created: i64,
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

#[derive(Debug)]
struct Shared {
    annotations: BTreeMap<(i64, String), Vec<Ann>>,
    next: i64,
    progress: BTreeMap<(i64, String), (f64, f64)>,
    settings: BTreeMap<i64, Value>,
    reports: Vec<Report>,
    dictionary: bool,
}

/// What readers keep, for every person: annotations and where each stopped (per person and book),
/// and reader settings (per person). A real server keeps these once, for every reader module; so
/// hosts started with clones of the same `Readers` share them, as two reader modules on one server
/// do, and a host started with its own has them to itself.
#[derive(Debug, Clone)]
pub struct Readers(Arc<Mutex<Shared>>);

impl Default for Readers {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Readers {
    /// Nothing is kept yet. Without a dictionary, `reader.define` is answered with WM4017.
    pub fn new(dictionary: bool) -> Self {
        Self(Arc::new(Mutex::new(Shared {
            annotations: BTreeMap::new(),
            next: 1,
            progress: BTreeMap::new(),
            settings: BTreeMap::new(),
            reports: vec![],
            dictionary,
        })))
    }

    /// Readers with no dictionary.
    pub fn without_dictionary() -> Self {
        Self::new(false)
    }

    fn get(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().expect("never held over a panic")
    }

    /// Where a person stopped in a book: the position and the total they last saved.
    pub fn progress(&self, person: i64, item: &str) -> Option<(f64, f64)> {
        self.get().progress.get(&(person, item.to_owned())).copied()
    }

    /// How many annotations a person has in a book.
    pub fn annotations(&self, person: i64, item: &str) -> usize {
        self.get().annotations.get(&(person, item.to_owned())).map_or(0, Vec::len)
    }

    /// The reader settings a person saved.
    pub fn settings(&self, person: i64) -> Value {
        self.get().settings.get(&person).cloned().unwrap_or_else(|| json!({}))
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
const CODE_NO_DICTIONARY: &str = "WM4017";
const CODE_LIMIT: &str = "WM4018";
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
    fn reader_of(&self, view: &str, item: Option<&str>) -> Result<&'static Book, Problem> {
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
        let b = book(item).ok_or_else(|| {
            Problem::new(404, CODE_NOT_CLAIMED, "Not a book this reader reads", format!("item {item:?} isn't a book of the test library"))
        })?;
        if !claims.iter().any(|r| r.formats.iter().any(|f| f.eq_ignore_ascii_case(b.format))) {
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

    /// What a host gives a reader view that is opened for an item: the params of its `hello`.
    pub fn reader_open(&self, person: &Person, view: &str, item: &str) -> Result<Value, Problem> {
        let b = self.reader_of(view, Some(item))?;
        let start = self.0.o.readers.progress(person.id, item).map_or(0.0, |p| p.0);
        let mut book = json!({"title": b.title, "author": b.author, "year": 2000 + b.item.parse::<i64>().unwrap_or(0)});
        if b.format == "pdf" {
            book["year"] = Value::Null;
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
        let b = book(item).ok_or_else(|| gone(&format!("book {item:?}")))?;
        match b.format {
            "pdf" => Ok(("application/pdf", PDF.to_vec())),
            _ => Err(wrong_kind(item, "the file")),
        }
    }

    /// The picture of a page an address made for it serves: the module's own route when it takes
    /// books apart (`book: true`), at most 16 MiB, else the comic of the test library.
    pub async fn reader_page(&self, item: &str, n: usize, ticket: &str) -> Result<(String, Vec<u8>), Problem> {
        let person = self.reader_ticket(item, &Asset::Page(n), ticket)?;
        if let Some(b) = book(item).filter(|b| self.takes_books(b.format)) {
            let path = format!("/reader/{}/pages/{n}", witty_api::rt::escape(b.item));
            return self.book_route(&person, "readerPage", &path, PAGE_MOST).await;
        }
        match book(item) {
            Some(b) if b.format == "cbz" && n < PAGES => Ok(("image/svg+xml".into(), page_svg(n).into_bytes())),
            Some(b) if b.format == "cbz" => Err(gone(&format!("page {n}"))),
            _ => Err(wrong_kind(item, "a page")),
        }
    }

    /// The chapter an address made for it serves, sanitised: the module's own route when it takes
    /// books apart (`book: true`), at most 8 MiB, else the EPUB of the test library.
    pub async fn reader_chapter(&self, item: &str, path: &str, ticket: &str) -> Result<(String, Vec<u8>), Problem> {
        let person = self.reader_ticket(item, &Asset::Chapter(path.to_owned()), ticket)?;
        if let Some(b) = book(item).filter(|b| self.takes_books(b.format)) {
            let at = format!("/reader/{}/chapter?path={}", witty_api::rt::escape(b.item), witty_api::rt::escape(path));
            return self.book_route(&person, "readerChapter", &at, CHAPTER_MOST).await;
        }
        match book(item) {
            Some(b) if b.format == "epub" => {
                let c = CHAPTERS.iter().find(|c| c.0 == path).ok_or_else(|| gone(&format!("chapter {path:?}")))?;
                Ok(("text/html; charset=utf-8".into(), sanitise(c.2).into_bytes()))
            }
            _ => Err(wrong_kind(item, "a chapter")),
        }
    }

    /// Whether the module takes books of this format apart: a reader entry with `book: true`
    /// that lists the format. Then it answers info, page, chapter and search; the host keeps the
    /// file, annotations, progress, settings and define.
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
                n => broken(format!("the module answered {n}")),
            });
        }
        let kind = a.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("application/octet-stream").to_owned();
        let body = axum::body::to_bytes(a.into_body(), most)
            .await
            .map_err(|_| broken(format!("the answer is longer than {most} bytes, or could not be read")))?;
        Ok((kind, body.to_vec()))
    }

    /// `reader.info` or `reader.search` from the module's route, checked as the bridge's answer is.
    async fn book_json(&self, person: &Person, method: &str, item: &str, params: &Value) -> Result<Value, Problem> {
        let id = witty_api::rt::escape(item);
        let (operation, target) = match method {
            "reader.info" => ("readerInfo", format!("/reader/{id}/info")),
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
    /// (`book: true`), `reader.info` and `reader.search` are the module's answers, and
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
        if matches!(method, "reader.info" | "reader.search") {
            let b = self.reader_ready(view, item, method, &params)?;
            if self.takes_books(b.format) {
                return self.book_json(person, method, b.item, &params).await;
            }
        }
        self.reader_call(base, person, view, item, method, params)
    }

    /// Checks what every reader call starts with: the method, the view, the item and the params.
    fn reader_ready(&self, view: &str, item: Option<&str>, method: &str, params: &Value) -> Result<&'static Book, Problem> {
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
        let own = !self.takes_books(b.format);
        let p = params.as_object().cloned().unwrap_or_default();
        let r = &self.0.o.readers;
        let key = (person.id, b.item.to_owned());
        let epub = || (b.format == "epub").then_some(()).ok_or_else(|| wrong_kind(b.item, method));
        match method {
            "reader.info" => Ok(match b.format {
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
                    return Err(wrong_kind(b.item, method));
                }
                if own && n >= PAGES {
                    return Err(gone(&format!("page {n}")));
                }
                Ok(json!({"url": self.reader_url_lasting(base, person, b.item, &Asset::Page(n), LASTS)}))
            }
            "reader.file" => {
                if b.format != "pdf" {
                    return Err(wrong_kind(b.item, method));
                }
                Ok(json!({"url": self.reader_url_lasting(base, person, b.item, &Asset::File, FILE_LASTS), "size": PDF.len()}))
            }
            "reader.chapter" => {
                let path = p["path"].as_str().unwrap_or_default();
                if own {
                    epub()?;
                }
                if own && !CHAPTERS.iter().any(|c| c.0 == path) {
                    return Err(gone(&format!("chapter {path:?}")));
                }
                Ok(json!({"url": self.reader_url_lasting(base, person, b.item, &Asset::Chapter(path.to_owned()), LASTS)}))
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
            "reader.annotations.list" => {
                let list = r.get().annotations.get(&key).cloned().unwrap_or_default();
                Ok(json!({"annotations": list}))
            }
            "reader.annotations.add" => {
                let mut s = r.get();
                if s.annotations.get(&key).map_or(0, Vec::len) >= MAX_ANNOTATIONS {
                    return Err(Problem::new(
                        413,
                        CODE_LIMIT,
                        "A reader's limit",
                        format!("a person may have {MAX_ANNOTATIONS} annotations in one book"),
                    )
                    .fix("Remove some annotations first."));
                }
                let a = &p["annotation"];
                let text = |k: &str| a[k].as_str().unwrap_or_default().to_owned();
                let ann = Ann {
                    id: s.next,
                    kind: text("kind"),
                    chapter: a["chapter"].as_i64().unwrap_or_default(),
                    pos: a["pos"].as_f64().unwrap_or_default(),
                    quote: text("quote"),
                    prefix: text("prefix"),
                    suffix: text("suffix"),
                    color: text("color"),
                    note: text("note"),
                    data: a["data"].as_str().map(str::to_owned),
                    created: jiff::Timestamp::now().as_millisecond(),
                };
                s.next += 1;
                s.annotations.entry(key).or_default().push(ann.clone());
                Ok(json!({"annotation": ann}))
            }
            "reader.annotations.update" => {
                let id = p["id"].as_i64().unwrap_or_default();
                let mut s = r.get();
                let ann = s
                    .annotations
                    .get_mut(&key)
                    .and_then(|l| l.iter_mut().find(|a| a.id == id))
                    .ok_or_else(|| gone(&format!("annotation {id}")))?;
                let mut v = serde_json::to_value(&*ann).expect("it is JSON");
                v.as_object_mut().expect("an object").extend(p["patch"].as_object().cloned().unwrap_or_default());
                *ann = serde_json::from_value(v).map_err(|e| Problem::mismatch(e.to_string()))?;
                Ok(json!({}))
            }
            "reader.annotations.remove" => {
                let id = p["id"].as_i64().unwrap_or_default();
                let mut s = r.get();
                let list = s
                    .annotations
                    .get_mut(&key)
                    .filter(|l| l.iter().any(|a| a.id == id))
                    .ok_or_else(|| gone(&format!("annotation {id}")))?;
                list.retain(|a| a.id != id);
                Ok(json!({}))
            }
            "reader.progress" => {
                r.get().progress.insert(key, (p["position"].as_f64().unwrap_or_default(), p["total"].as_f64().unwrap_or_default()));
                Ok(json!({}))
            }
            "reader.define" => {
                if !r.get().dictionary {
                    return Err(Problem::new(404, CODE_NO_DICTIONARY, "No dictionary", "this host has no dictionary to define words from")
                        .fix("Hide the define button when the call is answered with this code."));
                }
                Ok(json!({"definitions": dictionary(p["word"].as_str().unwrap_or_default())}))
            }
            "reader.settings.get" => Ok(json!({"values": r.settings(person.id)})),
            "reader.settings.save" => {
                r.get().settings.insert(person.id, p["values"].clone());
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
