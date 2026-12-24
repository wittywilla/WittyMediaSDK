// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The fonts a book brings, fetched from the book as its chapters name them and lent to the text for as long as the
//! book is open. A book gets only so many and so much, and a font that can't be had leaves the usual letters.

use crate::styles::Font;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use witty_text::{Face, Lent, font_file, lend};

/// The most files that are asked for of one book.
const FILES: usize = 16;
/// The most bytes the fonts of one book take, unpacked.
const ALL: usize = 24 << 20;

/// One family of a book: its faces by weight and slant, each the path it came from.
#[derive(Debug, Default)]
struct Kin {
    faces: BTreeMap<(Option<u16>, bool), String>,
    lent: Option<Lent>,
}

#[derive(Debug, Default)]
pub(crate) struct Fonts {
    /// The files that were asked for, by path. `None`: it was no use.
    files: HashMap<String, Option<Arc<Vec<u8>>>>,
    bytes: usize,
    families: HashMap<String, Kin>,
}

/// The number each family of a book has in the text, by its name in lower case.
pub(crate) type Names = Arc<HashMap<String, u32>>;

impl Fonts {
    /// Takes in the fonts a chapter's styles bring. `fetch` gives a file of the book by its path.
    pub async fn take<F: Future<Output = Option<Vec<u8>>> + Send>(&mut self, wanted: &[Font], fetch: impl Fn(String) -> F) {
        let mut changed = Vec::new();
        for font in wanted {
            for path in &font.paths {
                if !self.files.contains_key(path) {
                    if self.files.len() >= FILES {
                        continue;
                    }
                    let got = fetch(path.clone()).await.and_then(|bytes| font_file(&bytes));
                    let got = got.filter(|data| self.bytes + data.len() <= ALL);
                    self.bytes += got.as_ref().map_or(0, Vec::len);
                    self.files.insert(path.clone(), got.map(Arc::new));
                }
                if self.files[path].is_some() {
                    let kin = self.families.entry(font.family.clone()).or_default();
                    if kin.faces.insert((font.weight, font.italic), path.clone()).as_ref() != Some(path) {
                        changed.push(font.family.clone());
                    }
                    break;
                }
            }
        }
        changed.sort_unstable();
        changed.dedup();
        for name in changed {
            let Some(kin) = self.families.get_mut(&name) else { continue };
            let face = |(&(weight, italic), path): (&(Option<u16>, bool), &String)| {
                let data = self.files.get(path)?.clone()?;
                Some(Face { family: name.clone(), weight, italic, data })
            };
            kin.lent = lend(kin.faces.iter().filter_map(face).collect());
        }
    }

    pub fn names(&self) -> Names {
        Arc::new(self.families.iter().filter_map(|(name, kin)| Some((name.clone(), kin.lent.as_ref()?.id()))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn font(family: &str, paths: &[&str]) -> Font {
        Font { family: family.into(), paths: paths.iter().map(|p| (*p).to_owned()).collect(), weight: None, italic: false }
    }

    #[tokio::test]
    async fn a_book_gets_so_many_fonts_and_so_much_and_a_broken_one_is_none() {
        let asked = RefCell::new(Vec::new());
        let fetch = |path: String| {
            let file = match path.as_str() {
                "gone" => None,
                "broken" => Some(b"\0\x01\0\0 and no more".to_vec()),
                "large" => Some(vec![0; (4 << 20) + 1]),
                _ => Some(witty_screens_assets::MONO.to_vec()),
            };
            asked.borrow_mut().push(path);
            async move { file }
        };
        let mut fonts = Fonts::default();
        fonts.take(&[font("a", &["gone", "broken", "one"]), font("b", &["large"]), font("c", &["one"])], fetch).await;
        let names = fonts.names();
        assert!(names.contains_key("a") && names.contains_key("c") && !names.contains_key("b"));
        assert_eq!(*asked.borrow(), ["gone", "broken", "one", "large"], "none is asked for twice");

        let many: Vec<Font> = (0..40).map(|i| font(&format!("f{i}"), &[&format!("p{i}")])).collect();
        fonts.take(&many, fetch).await;
        assert_eq!(asked.borrow().len(), FILES);
        assert!(fonts.bytes <= ALL);

        let mut full = Fonts { bytes: ALL - 10, ..Fonts::default() };
        full.take(&[font("a", &["one"])], fetch).await;
        assert!(full.names().is_empty(), "no room for it");
    }
}
