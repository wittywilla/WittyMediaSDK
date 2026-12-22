// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A book read aloud: its words a sentence at a time, for the voice of the app's own system. The page follows
//! the sentence that is said, with the sentence marked on it, and the place is kept as it is while reading.
//! No sound is made here: the app has the voice.

use crate::{
    book::{Book, Parts},
    core::locked,
};
use std::ops::Range;
use witty_api::Problem;

/// A sentence of a book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sentence {
    /// Its words, as they are said.
    pub text: String,
    /// The language the chapter says it is in, as BCP 47 names it.
    pub language: Option<String>,
    chapter: usize,
    letters: Range<usize>,
}

impl Book {
    /// It has words to read aloud. Pages that are pictures have none that the app knows.
    pub fn reads_aloud(&self) -> bool {
        matches!(self.0.parts, Parts::Chapters(_))
    }

    /// The language the open chapter says it is in, as BCP 47 names it: for a voice, or a dictionary.
    pub fn language(&self) -> Option<String> {
        locked(&self.0.now).chapter.language.clone()
    }

    /// The sentence to begin with: the one that is selected, else the first that begins on the page that
    /// shows. It goes on to a later chapter when this one has no more. None: there is nothing left to say.
    pub async fn sentence(&self) -> Result<Option<Sentence>, Problem> {
        let from = {
            let r = locked(&self.0.now);
            r.selected.as_ref().map_or(r.on_page().start, |s| s.start)
        };
        // One that began on the page before is said from there, when nothing begins on this page.
        match self.here(|of| of.start >= from, false).or_else(|| self.here(|of| of.end > from, false)) {
            Some(s) => Ok(Some(s)),
            None => self.on(true).await,
        }
    }

    /// The sentence after one, or the one before it, in the next chapter with words when it has to be. None:
    /// there is none further that way.
    pub async fn beside(&self, s: &Sentence, after: bool) -> Result<Option<Sentence>, Problem> {
        if !self.reads_aloud() {
            return Ok(None);
        }
        // The person may have gone to another chapter meanwhile.
        self.load(s.chapter, |_| s.letters.start).await?;
        let found = if after { self.here(|of| of.start >= s.letters.end, false) } else { self.here(|of| of.end <= s.letters.start, true) };
        match found {
            Some(s) => Ok(Some(s)),
            None => self.on(after).await,
        }
    }

    /// Marks the sentence that is being said, turns to it and keeps the place. None: nothing is said now.
    pub async fn say(&self, s: Option<&Sentence>) -> Result<(), Problem> {
        let Some(s) = s else {
            locked(&self.0.now).said = None;
            return Ok(());
        };
        self.load(s.chapter, |_| s.letters.start).await?;
        locked(&self.0.now).said = Some(s.letters.clone());
        self.keep().await
    }

    /// A sentence of the chapter that is open: the first that fits, or the last.
    fn here(&self, fits: impl Fn(&Range<usize>) -> bool, last: bool) -> Option<Sentence> {
        let (chapter, at) = {
            let r = locked(&self.0.now);
            (r.chapter.clone(), r.at)
        };
        let mut all = chapter.sentences().into_iter().filter(|(of, _)| fits(of));
        let (letters, text) = if last { all.next_back() } else { all.next() }?;
        Some(Sentence { text, language: chapter.language.clone(), chapter: at, letters })
    }

    /// The first sentence of a chapter after this one, or the last of one before it.
    async fn on(&self, after: bool) -> Result<Option<Sentence>, Problem> {
        let (was, letters) = {
            let r = locked(&self.0.now);
            (r.at, r.letters)
        };
        let mut at = was;
        while let Some(next) = if after { Some(at + 1).filter(|n| *n < self.len()) } else { at.checked_sub(1) } {
            at = next;
            self.load(at, |_| 0).await?;
            if let Some(s) = self.here(|_| true, !after) {
                return Ok(Some(s));
            }
        }
        // The person stays where they were.
        self.load(was, |_| letters).await?;
        Ok(None)
    }
}
