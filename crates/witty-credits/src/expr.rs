// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! SPDX licence expressions: `MIT OR Apache-2.0`, `(MIT AND Zlib) OR BSL-1.0`,
//! `GPL-2.0-or-later WITH Classpath-exception-2.0`. Cargo's old `MIT/Apache-2.0` is read as `OR`.

use std::fmt;

/// A licence expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// One licence, perhaps with an exception.
    Id {
        /// Its SPDX id, such as `MIT` or `GPL-2.0+`.
        id: String,
        /// The exception after `WITH`.
        exception: Option<String>,
    },
    /// All of these apply.
    And(Vec<Expr>),
    /// Any one of these may be chosen.
    Or(Vec<Expr>),
}

impl Expr {
    /// Reads an expression.
    pub fn parse(text: &str) -> Result<Self, String> {
        let tokens = tokens(text);
        if tokens.is_empty() {
            return Err("there is no licence".into());
        }
        let mut p = Parser { tokens: &tokens, at: 0 };
        let e = p.or()?;
        match p.tokens.get(p.at) {
            None => Ok(e),
            Some(t) => Err(format!("{t:?} can't stand there in {text:?}")),
        }
    }

    /// Every licence id in it, each once, in the order they are written.
    pub fn ids(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.each(&mut |id| {
            if !out.contains(&id) {
                out.push(id);
            }
        });
        out
    }

    fn each<'a>(&'a self, f: &mut impl FnMut(&'a str)) {
        match self {
            Self::Id { id, .. } => f(id),
            Self::And(all) | Self::Or(all) => all.iter().for_each(|e| e.each(f)),
        }
    }

    /// The part of the expression that holds when only the ids `ok` accepts may be used: for
    /// `OR` the first branch that holds, for `AND` all of them. `None` when nothing holds.
    pub fn choose(&self, ok: &dyn Fn(&str) -> bool) -> Option<Self> {
        match self {
            Self::Id { id, .. } => ok(id).then(|| self.clone()),
            Self::And(all) => all.iter().map(|e| e.choose(ok)).collect::<Option<Vec<_>>>().map(Self::And).map(Self::flat),
            Self::Or(all) => all.iter().find_map(|e| e.choose(ok)),
        }
    }

    fn flat(self) -> Self {
        match self {
            Self::And(mut all) | Self::Or(mut all) if all.len() == 1 => all.remove(0),
            e => e,
        }
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn list(f: &mut fmt::Formatter<'_>, all: &[Expr], op: &str, inner: fn(&Expr) -> bool) -> fmt::Result {
            for (i, e) in all.iter().enumerate() {
                if i > 0 {
                    write!(f, " {op} ")?;
                }
                if inner(e) { write!(f, "({e})")? } else { write!(f, "{e}")? }
            }
            Ok(())
        }
        match self {
            Self::Id { id, exception: None } => f.write_str(id),
            Self::Id { id, exception: Some(x) } => write!(f, "{id} WITH {x}"),
            Self::And(all) => list(f, all, "AND", |e| matches!(e, Self::Or(_))),
            Self::Or(all) => list(f, all, "OR", |_| false),
        }
    }
}

fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if c.is_whitespace() || matches!(c, '(' | ')' | '/') {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            match c {
                '(' | ')' => out.push(c.to_string()),
                '/' => out.push("OR".into()),
                _ => {}
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

struct Parser<'a> {
    tokens: &'a [String],
    at: usize,
}

impl Parser<'_> {
    fn is(&self, word: &str) -> bool {
        self.tokens.get(self.at).is_some_and(|t| t.eq_ignore_ascii_case(word))
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut all = vec![self.and()?];
        while self.is("OR") {
            self.at += 1;
            all.push(self.and()?);
        }
        Ok(Expr::Or(all).flat())
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut all = vec![self.with()?];
        while self.is("AND") {
            self.at += 1;
            all.push(self.with()?);
        }
        Ok(Expr::And(all).flat())
    }

    fn with(&mut self) -> Result<Expr, String> {
        if self.is("(") {
            self.at += 1;
            let e = self.or()?;
            if !self.is(")") {
                return Err("a ( is never closed".into());
            }
            self.at += 1;
            return Ok(e);
        }
        let id = self.id()?;
        let exception = if self.is("WITH") {
            self.at += 1;
            Some(self.id()?)
        } else {
            None
        };
        Ok(Expr::Id { id, exception })
    }

    fn id(&mut self) -> Result<String, String> {
        match self.tokens.get(self.at) {
            Some(t) if !["(", ")"].contains(&t.as_str()) && !["AND", "OR", "WITH"].iter().any(|w| t.eq_ignore_ascii_case(w)) => {
                let ok = t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+' | ':'));
                if !ok {
                    return Err(format!("{t:?} isn't a licence id"));
                }
                self.at += 1;
                Ok(t.clone())
            }
            Some(t) => Err(format!("a licence id is missing before {t:?}")),
            None => Err("a licence id is missing at the end".into()),
        }
    }
}

/// Whether an id matches a pattern such as `GPL-*`: `*` is any text and `?` one character, and
/// case doesn't count, as in SPDX. `GPL-*` doesn't match `LGPL-2.1`.
pub fn matches(pattern: &str, id: &str) -> bool {
    fn go(p: &[u8], s: &[u8]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(b'*'), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some(b'?'), Some(_)) => go(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), id.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(s: &str) -> Expr {
        Expr::Id { id: s.into(), exception: None }
    }

    #[test]
    fn reads_expressions() {
        assert_eq!(Expr::parse("MIT").unwrap(), id("MIT"));
        assert_eq!(Expr::parse("MIT OR Apache-2.0").unwrap(), Expr::Or(vec![id("MIT"), id("Apache-2.0")]));
        assert_eq!(Expr::parse("MIT/Apache-2.0").unwrap(), Expr::Or(vec![id("MIT"), id("Apache-2.0")]), "cargo's old form");
        assert_eq!(
            Expr::parse("MIT AND Zlib OR BSL-1.0").unwrap(),
            Expr::Or(vec![Expr::And(vec![id("MIT"), id("Zlib")]), id("BSL-1.0")]),
            "AND binds tighter"
        );
        assert_eq!(
            Expr::parse("(Apache-2.0 OR MIT) AND Unicode-3.0").unwrap(),
            Expr::And(vec![Expr::Or(vec![id("Apache-2.0"), id("MIT")]), id("Unicode-3.0")])
        );
        let with = Expr::parse("Apache-2.0 WITH LLVM-exception OR MIT").unwrap();
        assert_eq!(with.to_string(), "Apache-2.0 WITH LLVM-exception OR MIT");
        assert_eq!(with.ids(), ["Apache-2.0", "MIT"]);
        assert_eq!(Expr::parse("GPL-2.0+ or mit").unwrap().ids(), ["GPL-2.0+", "mit"]);
        assert_eq!(Expr::parse("(A OR B) AND C").unwrap().to_string(), "(A OR B) AND C");
        for bad in ["", "MIT OR", "(MIT", "MIT)", "AND MIT", "MIT Apache-2.0", "MIT WITH", "M!T"] {
            assert!(Expr::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn chooses_what_is_allowed() {
        let e = Expr::parse("(MIT OR GPL-3.0-only) AND (LGPL-2.1-or-later OR Zlib)").unwrap();
        let no_gpl = |i: &str| !matches("GPL-*", i) && !matches("LGPL-*", i);
        assert_eq!(e.choose(&no_gpl).unwrap().to_string(), "MIT AND Zlib");
        assert_eq!(e.choose(&|_| true).unwrap().to_string(), "MIT AND LGPL-2.1-or-later");
        assert!(Expr::parse("GPL-2.0-only AND MIT").unwrap().choose(&no_gpl).is_none());
    }

    #[test]
    fn globs_match_whole_ids() {
        assert!(matches("GPL-*", "GPL-2.0-only"));
        assert!(matches("gpl-*", "GPL-3.0-or-later"));
        assert!(!matches("GPL-*", "LGPL-2.1"));
        assert!(!matches("GPL-*", "AGPL-3.0-only"));
        assert!(matches("*GPL-*", "AGPL-3.0-only"));
        assert!(matches("MIT", "mit"));
        assert!(!matches("MIT", "MIT-0"));
        assert!(matches("BSD-?-Clause", "BSD-3-Clause"));
    }
}
