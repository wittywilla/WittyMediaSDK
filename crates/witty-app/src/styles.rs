// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The little a book's styles are read for: the fonts they bring (`@font-face`), and which family, weight and slant
//! they give an element, a class or both. Everything else in them is passed over. The styles are anybody's.

use cssparser::{Delimiter, ParseError, Parser, Token};
use std::{collections::HashMap, sync::Arc};

/// The most of a chapter's styles that are read.
const MOST: usize = 1 << 20;
/// The most selectors and faces that are kept.
const RULES: usize = 4000;
const FACES: usize = 64;

/// What the styles say of some letters. `None`: nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub(crate) struct Css {
    /// The families, best first, in lower case.
    pub families: Option<Arc<[String]>>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
}

impl Css {
    /// Takes what `over` says in place of this.
    fn take(&mut self, over: &Css) {
        if over.families.is_some() {
            self.families.clone_from(&over.families);
        }
        self.weight = over.weight.or(self.weight);
        self.italic = over.italic.or(self.italic);
    }
}

/// A font the styles bring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Font {
    /// In lower case.
    pub family: String,
    /// Where it may be had in the book, best first.
    pub paths: Vec<String>,
    /// `None`: a range, or what the file says.
    pub weight: Option<u16>,
    pub italic: bool,
}

/// Where a rule is in the order of the styles, and what it says of one thing.
type Said<T> = Option<(u32, T)>;

#[derive(Debug, Default)]
struct Rule {
    families: Said<Arc<[String]>>,
    weight: Said<u16>,
    italic: Said<bool>,
}

fn later<'a, T>(rules: impl Iterator<Item = &'a Said<T>>) -> Option<&'a T>
where
    T: 'a,
{
    rules.filter_map(Option::as_ref).max_by_key(|said| said.0).map(|said| &said.1)
}

/// A chapter's styles.
#[derive(Debug, Default)]
pub(crate) struct Styles {
    pub fonts: Vec<Font>,
    /// By element and class. Neither: the chapter itself (`html`, `body`, `:host`).
    rules: HashMap<(Option<String>, Option<String>), Rule>,
    count: u32,
}

impl Styles {
    /// Reads a style sheet, adding to what was read before.
    pub fn read(&mut self, sheet: &str) {
        let mut end = sheet.len().min(MOST);
        while !sheet.is_char_boundary(end) {
            end -= 1;
        }
        let p = &mut Parser::new(&sheet[..end]);
        loop {
            p.skip_whitespace();
            let start = p.position();
            let Ok(first) = p.next().cloned() else { break };
            let at = match &first {
                Token::AtKeyword(name) => Some(name.to_ascii_lowercase()),
                _ => None,
            };
            let mut token = first;
            // Up to the block, or to the end of a statement that has none.
            let prelude = loop {
                match token {
                    Token::CurlyBracketBlock => {
                        let with = p.slice_from(start);
                        break Some(&with[..with.len().saturating_sub(1)]);
                    }
                    Token::Semicolon if at.is_some() => break None,
                    _ => {}
                }
                match p.next() {
                    Ok(next) => token = next.clone(),
                    Err(_) => break None,
                }
            };
            let Some(prelude) = prelude else { continue };
            match at.as_deref() {
                None => {
                    let selectors = selectors(prelude);
                    if !selectors.is_empty() {
                        let css = block(p, |p| declarations(p).0);
                        for key in selectors {
                            self.rule(key, &css);
                        }
                    }
                }
                Some("font-face") if self.fonts.len() < FACES => {
                    let (css, paths) = block(p, declarations);
                    if let Some(family) = css.families.as_ref().and_then(|f| f.first()).filter(|_| !paths.is_empty()) {
                        // A face that says no weight is an ordinary one.
                        let font = Font { family: family.clone(), paths, weight: css.weight, italic: css.italic == Some(true) };
                        self.fonts.push(font);
                    }
                }
                _ => {}
            }
        }
    }

    fn rule(&mut self, key: (Option<String>, Option<String>), css: &Css) {
        if *css == Css::default() || (self.rules.len() >= RULES && !self.rules.contains_key(&key)) {
            return;
        }
        self.count += 1;
        let (rule, n) = (self.rules.entry(key).or_default(), self.count);
        if let Some(f) = &css.families {
            rule.families = Some((n, f.clone()));
        }
        if let Some(w) = css.weight {
            rule.weight = Some((n, w));
        }
        if let Some(i) = css.italic {
            rule.italic = Some((n, i));
        }
    }

    /// What holds for the chapter as a whole.
    pub fn root(&self) -> Css {
        let mut css = Css::default();
        if let Some(r) = self.rules.get(&(None, None)) {
            css = Css {
                families: later([&r.families].into_iter()).cloned(),
                weight: later([&r.weight].into_iter()).copied(),
                italic: later([&r.italic].into_iter()).copied(),
            };
        }
        css
    }

    /// Lays the rules of an element with these classes, and then its own `style`, over `css`.
    pub fn apply(&self, css: &mut Css, element: &str, classes: &str, style: Option<&str>) {
        let classes: Vec<String> = classes.split_ascii_whitespace().take(16).map(str::to_owned).collect();
        let element = Some(element.to_owned());
        // An element is beaten by a class, and a class by an element with it.
        let keys = [
            vec![(element.clone(), None)],
            classes.iter().map(|c| (None, Some(c.clone()))).collect(),
            classes.iter().map(|c| (element.clone(), Some(c.clone()))).collect(),
        ];
        for level in &keys {
            let rules: Vec<&Rule> = level.iter().filter_map(|k| self.rules.get(k)).collect();
            css.take(&Css {
                families: later(rules.iter().map(|r| &r.families)).cloned(),
                weight: later(rules.iter().map(|r| &r.weight)).copied(),
                italic: later(rules.iter().map(|r| &r.italic)).copied(),
            });
        }
        if let Some(style) = style.filter(|s| s.len() <= 4096) {
            css.take(&declarations(&mut Parser::new(style)).0);
        }
    }
}

/// The selectors of a list that are read: `element`, `.class`, `element.class`, and `:host`, `html` and `body` for
/// the chapter itself. A list with a bracket or a string in it could be cut in the wrong places, and says nothing.
fn selectors(list: &str) -> Vec<(Option<String>, Option<String>)> {
    if list.contains(['(', '[', '"', '\'', '\\']) {
        return Vec::new();
    }
    let name = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    let one = |s: &str| {
        let s = s.trim();
        if matches!(s, ":host" | "html" | "body") {
            return Some((None, None));
        }
        match s.split_once('.') {
            None => name(s).then(|| (Some(s.to_ascii_lowercase()), None)),
            Some(("", class)) => name(class).then(|| (None, Some(class.to_owned()))),
            Some((element, class)) => (name(element) && name(class)).then(|| (Some(element.to_ascii_lowercase()), Some(class.to_owned()))),
        }
    };
    list.split(',').take(RULES).filter_map(one).collect()
}

/// Reads the block that was just opened.
fn block<T: Default>(p: &mut Parser<'_>, read: impl FnOnce(&mut Parser<'_>) -> T) -> T {
    p.parse_nested_block(|p| Ok::<_, ParseError<()>>(read(p))).unwrap_or_default()
}

/// The declarations that are read, and where an `@font-face`'s `src` leads in the book.
fn declarations(p: &mut Parser<'_>) -> (Css, Vec<String>) {
    let (mut css, mut paths) = (Css::default(), Vec::new());
    while !p.is_exhausted() {
        // One that makes no sense is left out; the next one starts after its semicolon.
        let _ = p.parse_until_after(Delimiter::Semicolon, |p| {
            let name = p.expect_ident()?.to_ascii_lowercase();
            p.expect_colon()?;
            match name.as_str() {
                "font-family" => css.families = families(p).or(css.families.take()),
                "font-weight" => css.weight = weight(p).or(css.weight),
                "font-style" => {
                    css.italic = match p.expect_ident()?.to_ascii_lowercase().as_str() {
                        "italic" | "oblique" => Some(true),
                        "normal" => Some(false),
                        _ => css.italic,
                    }
                }
                "src" => paths = sources(p),
                _ => {}
            }
            while p.next().is_ok() {}
            Ok::<_, ParseError<()>>(())
        });
    }
    (css, paths)
}

/// `"A B", C D, serif`.
fn families(p: &mut Parser<'_>) -> Option<Arc<[String]>> {
    let (mut all, mut words) = (Vec::new(), String::new());
    loop {
        match p.next().cloned() {
            Ok(Token::QuotedString(s)) => words = s.to_string(),
            Ok(Token::Ident(s)) => {
                if !words.is_empty() {
                    words.push(' ');
                }
                words.push_str(&s);
            }
            next => {
                let name = std::mem::take(&mut words).to_lowercase();
                if !name.is_empty() && name.len() <= 128 && all.len() < 16 {
                    all.push(name);
                }
                if !matches!(next, Ok(Token::Comma)) {
                    break;
                }
            }
        }
    }
    all.retain(|n| !matches!(n.as_str(), "inherit" | "initial" | "unset" | "revert"));
    (!all.is_empty()).then(|| all.into())
}

/// One weight. A range, as a face of many weights says it, is none.
fn weight(p: &mut Parser<'_>) -> Option<u16> {
    let one = match p.next().ok()? {
        Token::Number { value, .. } if (1.0..=1000.0).contains(value) => *value as u16,
        Token::Ident(s) => match s.to_ascii_lowercase().as_str() {
            "normal" => 400,
            "bold" | "bolder" => 700,
            "lighter" => 300,
            _ => return None,
        },
        _ => return None,
    };
    let more = p.try_parse(|p| p.expect_number()).is_ok();
    (!more).then_some(one)
}

/// The places in the book a `src` names that hold a kind of font that is read, as `wkres:` paths.
fn sources(p: &mut Parser<'_>) -> Vec<String> {
    let mut paths = Vec::new();
    let (mut url, mut unread) = (None::<String>, false);
    loop {
        let next = p.next().cloned();
        match &next {
            Ok(Token::UnquotedUrl(u)) => url = Some(u.to_string()),
            Ok(Token::Function(f)) => {
                let function = f.to_ascii_lowercase();
                let inner = block(p, |p| match p.next() {
                    Ok(Token::QuotedString(s) | Token::Ident(s)) => Some(s.to_string()),
                    _ => None,
                });
                match function.as_str() {
                    "url" => url = inner,
                    "format" => {
                        unread |= inner.is_some_and(|f| {
                            ["woff2", "woff2-variations", "embedded-opentype", "svg", "collection"]
                                .contains(&f.to_ascii_lowercase().as_str())
                        });
                    }
                    _ => {}
                }
            }
            Ok(Token::Comma) | Err(_) => {
                let of_book = url.take().filter(|_| !std::mem::take(&mut unread));
                if let Some(path) = of_book.as_deref().and_then(|u| u.strip_prefix("wkres:")) {
                    let path = percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned();
                    let kind = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
                    if !path.is_empty() && !["woff2", "eot", "svg", "ttc"].contains(&kind.as_str()) && paths.len() < 8 {
                        paths.push(path);
                    }
                }
                if next.is_err() {
                    return paths;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(s: &Styles, element: &str, classes: &str, style: Option<&str>) -> (String, Option<u16>, Option<bool>) {
        let mut css = s.root();
        s.apply(&mut css, element, classes, style);
        (css.families.map(|f| f.join("|")).unwrap_or_default(), css.weight, css.italic)
    }

    #[test]
    fn fonts_and_simple_rules_are_read_and_the_rest_is_passed_over() {
        let mut s = Styles::default();
        s.read(
            "@charset 'x'; @import url(a.css); @media print { p { font-family: No } }\n\
             @font-face { font-family: 'Own Face'; src: local(Own), url(wkres:a/own%20face.woff2) format('woff2'),\n\
               url(\"wkres:a/own%20face.otf\") format('opentype'), url(https://example.com/x.ttf); font-weight: bold; font-style: italic }\n\
             @font-face { font-family: Far; src: url(https://example.com/y.ttf), url(data:font/ttf;base64,AAAA), url(y.ttf) }\n\
             @font-face { font-family: Many; src: url(wkres:many.ttf); font-weight: 100 900 }\n\
             :host { font-family: Own Face, serif; color: red }\n\
             p, .b { font-weight: 500 }\n\
             p.b { font-style: italic !important }\n\
             .c { font-family: \"Many\"; font-weight: normal }\n\
             div p, a[title=\",q,\"], q::after, #i { font-family: No }",
        );
        let font = |family: &str, path: &str, weight, italic| Font { family: family.into(), paths: vec![path.into()], weight, italic };
        assert_eq!(s.fonts, [font("own face", "a/own face.otf", Some(700), true), font("many", "many.ttf", None, false)]);
        let root = "own face|serif".to_owned();
        assert_eq!(of(&s, "span", "", None), (root.clone(), None, None));
        assert_eq!(of(&s, "p", "", None), (root.clone(), Some(500), None));
        assert_eq!(of(&s, "p", "b c", None), ("many".into(), Some(400), Some(true)));
        assert_eq!(of(&s, "q", "", None), (root.clone(), None, None));
        assert_eq!(of(&s, "p", "c", Some("font-family: 'Other'; font-weight: 300; nonsense")), ("other".into(), Some(300), None));
    }

    #[test]
    fn made_up_styles_never_stop_it() {
        let good = "@font-face{font-family:'A';src:url(wkres:a.ttf) format('truetype')}p.a,b{font-weight:bold;font-family:x y,z}";
        let odd = ['{', '}', '(', ')', '"', '\'', ';', ':', '@', ',', '.', '\\', 'u', 'r', 'l', ' ', '\n', '\0', 'é', '*', '/'];
        let mut seed = 7_u64;
        let mut next = move |most: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % most as u64) as usize
        };
        for _ in 0..3000 {
            let mut chars: Vec<char> = good.chars().collect();
            for _ in 0..1 + next(30) {
                let at = next(chars.len());
                chars.insert(at, odd[next(odd.len())]);
            }
            chars.truncate(next(chars.len()) + 1);
            let sheet: String = chars.into_iter().collect();
            let mut s = Styles::default();
            s.read(&sheet);
            s.apply(&mut Css::default(), "p", "a", Some(&sheet));
        }
        let mut s = Styles::default();
        s.read(&"{".repeat(200_000));
        s.read(&"a(".repeat(200_000));
    }
}
