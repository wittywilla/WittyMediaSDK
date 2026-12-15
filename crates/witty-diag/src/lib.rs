// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The one shape every tool of the Witty SDK reports a problem in: the `witty` CLI, Studio, the
//! SDUI tools, the dev host and conformance.
//!
//! A diagnostic has a stable code with a page of its own, says where the problem is (a file and
//! an RFC 6901 JSON Pointer, with a line and column when known) and, when there is one, how to
//! fix it. Codes carry the tool that owns them: `WM` for the module SDK, `SD` for the SDUI SDK.
//! A code is never reused for a different problem, and a retired one stays reserved.
//!
//! | Codes | What | Codes | What |
//! |---|---|---|---|
//! | WM1xxx | manifest and package shape | SD1xxx | SDUI schema |
//! | WM2xxx | permissions and tokens | SD2xxx | SDUI lint and accessibility |
//! | WM3xxx | Host and Module API contract | SD3xxx | focus and TV |
//! | WM4xxx | build, pack, sign, publish | SD4xxx | SDUI data and actions |
//! | WM5xxx | running a module | SD5xxx | SDUI conformance |
//! | WM6xxx | conformance | | |
//! | WM7xxx | custom views | | |
//! | WM9xxx | the CLI itself | | |

use serde::{Deserialize, Serialize};
use std::fmt;

/// How much a diagnostic matters. Only errors fail a check; warnings do with `--strict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// The module doesn't work, or a host refuses it.
    Error,
    /// It works, and should be better.
    Warning,
    /// Worth knowing.
    Info,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        })
    }
}

/// The published description of a code: what its page says. Each tool has a table of its own.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Code {
    /// `WM1001`, `SD2004`.
    pub code: &'static str,
    /// A short name, such as "Unknown capability".
    pub title: &'static str,
    /// Why this is a problem, in a paragraph.
    pub explain: &'static str,
    /// The usual fix.
    pub fix: &'static str,
}

/// Checks a tool's table of codes: their shape, their order, and that each says something. Call
/// it from a test of the crate that has the table.
pub fn check_codes(codes: &[Code]) -> Result<(), String> {
    for pair in codes.windows(2) {
        if pair[0].code >= pair[1].code {
            return Err(format!("{} must come before {}, once", pair[1].code, pair[0].code));
        }
    }
    for c in codes {
        if !valid_code(c.code) {
            return Err(format!("{} isn't a code", c.code));
        }
        if c.title.is_empty() || c.explain.is_empty() || c.fix.is_empty() {
            return Err(format!("{} needs a title, an explanation and a fix", c.code));
        }
    }
    Ok(())
}

/// Whether a string has the shape of a code.
pub fn valid_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 6 && (code.starts_with("WM") || code.starts_with("SD")) && b[2..].iter().all(u8::is_ascii_digit)
}

/// Where every code's page is published.
pub const DOCS: &str = "https://wittymediaserver.com/sdk/errors/";

/// One problem found by a tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// `WM1001`, `SD2004`.
    pub code: String,
    /// How much it matters.
    pub severity: Severity,
    /// The file, relative to the module's root, with forward slashes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file: String,
    /// An RFC 6901 pointer into the file; empty for all of it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pointer: String,
    /// The line, from 1; 0 when unknown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub line: u32,
    /// The column, from 1; 0 when unknown.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub col: u32,
    /// What is wrong, in one sentence.
    pub message: String,
    /// What to do about it, in one sentence.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fix: String,
    /// The code's page.
    pub docs: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Diagnostic {
    /// An error with this code; its fix is the code's own until [`Diagnostic::fix`] gives a better one.
    pub fn new(code: &Code, message: impl Into<String>) -> Self {
        Self {
            code: code.code.into(),
            severity: Severity::Error,
            file: String::new(),
            pointer: String::new(),
            line: 0,
            col: 0,
            message: message.into(),
            fix: code.fix.into(),
            docs: format!("{DOCS}{}", code.code),
        }
    }

    /// Makes it a warning.
    pub fn warning(mut self) -> Self {
        self.severity = Severity::Warning;
        self
    }

    /// Makes it a note.
    pub fn info(mut self) -> Self {
        self.severity = Severity::Info;
        self
    }

    /// Says which file, and where in it.
    pub fn at(mut self, file: impl Into<String>, pointer: impl Into<String>) -> Self {
        self.file = file.into();
        self.pointer = pointer.into();
        self
    }

    /// Finds the line and column of its pointer in the file's text.
    pub fn locate(mut self, doc: &str) -> Self {
        if let Some((line, col)) = position(doc, &self.pointer) {
            (self.line, self.col) = (line, col);
        }
        self
    }

    /// Says how to fix this one.
    pub fn fix(mut self, fix: impl Into<String>) -> Self {
        self.fix = fix.into();
        self
    }
}

/// As a compiler prints it: `file:line:col: error WM1001: message`.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.file.is_empty() {
            f.write_str(&self.file)?;
            if self.line > 0 {
                write!(f, ":{}:{}", self.line, self.col)?;
            }
            if !self.pointer.is_empty() {
                write!(f, " ({})", self.pointer)?;
            }
            f.write_str(": ")?;
        }
        write!(f, "{} {}: {}", self.severity, self.code, self.message)?;
        if !self.fix.is_empty() {
            write!(f, "\n    fix: {}", self.fix)?;
        }
        Ok(())
    }
}

/// What a tool's run found: what `--json` prints, stable and versioned for CI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// The `$id` of this shape's own schema.
    #[serde(rename = "$schema")]
    pub schema: String,
    /// Which tool ran: `check`, `test`.
    pub tool: String,
    /// Whether it passed.
    pub ok: bool,
    /// How many errors there are.
    pub errors: usize,
    /// How many warnings there are.
    pub warnings: usize,
    /// All of them, by file and place.
    pub diagnostics: Vec<Diagnostic>,
}

/// The `$id` of [`Report`]'s schema.
pub const REPORT_SCHEMA: &str = "https://schemas.wittymediaserver.com/sdk/1/diagnostics.json";

impl Report {
    /// Makes the report of a run. With `strict`, a warning fails it too.
    pub fn new(tool: &str, mut diagnostics: Vec<Diagnostic>, strict: bool) -> Self {
        diagnostics.sort_by(|a, b| (&a.file, a.line, a.col, &a.pointer, &a.code).cmp(&(&b.file, b.line, b.col, &b.pointer, &b.code)));
        let count = |s| diagnostics.iter().filter(|d| d.severity == s).count();
        let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
        Self {
            schema: REPORT_SCHEMA.into(),
            tool: tool.into(),
            ok: errors == 0 && !(strict && warnings > 0),
            errors,
            warnings,
            diagnostics,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for d in &self.diagnostics {
            writeln!(f, "{d}")?;
        }
        match (self.errors, self.warnings) {
            (0, 0) => write!(f, "{}: no problems", self.tool),
            (e, w) => write!(f, "{}: {e} error(s), {w} warning(s)", self.tool),
        }
    }
}

/// Escapes one segment of a JSON Pointer.
pub fn escape(segment: &str) -> String {
    segment.replace('~', "~0").replace('/', "~1")
}

/// Builds a JSON Pointer: `pointer!("permissions", 0, "why")` is `/permissions/0/why`.
#[macro_export]
macro_rules! pointer {
    ($($segment:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut p = String::new();
        $( p.push('/'); p.push_str(&$crate::escape(&$segment.to_string())); )*
        p
    }};
}

/// Finds the line and column, from 1, of the value a pointer names in a JSON document. It reads
/// as far as it can, so it works in a document with an error further on.
pub fn position(doc: &str, pointer: &str) -> Option<(u32, u32)> {
    let mut want = Vec::new();
    if !pointer.is_empty() {
        want = pointer.strip_prefix('/')?.split('/').map(|s| s.replace("~1", "/").replace("~0", "~")).collect();
    }
    let mut s = Scan { b: doc.as_bytes(), i: 0 };
    s.space();
    for segment in &want {
        s.enter(segment)?;
    }
    (s.i < s.b.len()).then(|| line_col(doc, s.i))
}

/// The line and column, from 1, of a byte offset. Columns count characters.
pub fn line_col(doc: &str, offset: usize) -> (u32, u32) {
    let mut end = offset.min(doc.len());
    while !doc.is_char_boundary(end) {
        end -= 1;
    }
    let before = &doc[..end];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (1 + before.matches('\n').count() as u32, 1 + before[start..].chars().count() as u32)
}

/// Steps through JSON text without building anything, so a deep document can't exhaust the stack.
struct Scan<'a> {
    b: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b':')) {
            self.i += 1;
        }
    }

    /// Reads a string's raw text, quotes included.
    fn string(&mut self) -> Option<std::ops::Range<usize>> {
        let start = self.i;
        self.i += 1;
        loop {
            match self.peek()? {
                b'\\' => self.i += 2,
                b'"' => {
                    self.i += 1;
                    return Some(start..self.i);
                }
                _ => self.i += 1,
            }
        }
    }

    fn skip(&mut self) -> Option<()> {
        let mut depth = 0usize;
        loop {
            self.space();
            match self.peek()? {
                b'"' => {
                    self.string()?;
                }
                b'{' | b'[' => {
                    depth += 1;
                    self.i += 1;
                }
                b'}' | b']' => {
                    depth = depth.checked_sub(1)?;
                    self.i += 1;
                }
                _ => {
                    while !matches!(self.peek(), None | Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b':' | b'}' | b']')) {
                        self.i += 1;
                    }
                }
            }
            if depth == 0 {
                return Some(());
            }
        }
    }

    /// Moves from a container's start to the start of one of its values.
    fn enter(&mut self, segment: &str) -> Option<()> {
        let object = match self.peek()? {
            b'{' => true,
            b'[' => false,
            _ => return None,
        };
        self.i += 1;
        for n in 0usize.. {
            self.space();
            match self.peek()? {
                b'}' | b']' => return None,
                b'"' if object => {
                    let raw = self.string()?;
                    let key: String = serde_json::from_slice(&self.b[raw]).ok()?;
                    self.space();
                    if key == segment {
                        return Some(());
                    }
                }
                _ if object => return None,
                _ if n.to_string() == segment => return Some(()),
                _ => {}
            }
            self.skip()?;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Code = Code { code: "WM1001", title: "t", explain: "e", fix: "do it" };
    const TWO: Code = Code { code: "WM1002", title: "t", explain: "e", fix: "f" };

    #[test]
    fn pointers_escape() {
        assert_eq!(pointer!("permissions", 0, "a/b~c"), "/permissions/0/a~1b~0c");
        assert_eq!(pointer!(), "");
    }

    #[test]
    fn positions() {
        let doc = "{\n  \"a\": [1, {\"b/c~d\": true}],\n  \"é\": \"x\\\"}\", \"z\": {\n    \"k\" : -2 }\n}\n";
        for (p, want) in [
            ("", (1, 1)),
            ("/a", (2, 8)),
            ("/a/0", (2, 9)),
            ("/a/1", (2, 12)),
            ("/a/1/b~1c~0d", (2, 22)),
            ("/é", (3, 8)),
            ("/z", (3, 21)),
            ("/z/k", (4, 11)),
        ] {
            assert_eq!(position(doc, p), Some(want), "{p}");
        }
        for p in ["/nope", "/a/2", "/a/0/x", "a", "/z/k/0"] {
            assert_eq!(position(doc, p), None, "{p}");
        }
        assert_eq!(position("{\"a\": 1, \"b\": oops", "/a"), Some((1, 7)));
        let deep = "[".repeat(200_000);
        assert_eq!(position(&format!("[{deep}"), "/1"), None);
    }

    #[test]
    fn report_counts_sorts_and_round_trips() {
        let l = vec![
            Diagnostic::new(&TWO, "second").at("witty.json", "/b").warning(),
            Diagnostic::new(&ONE, "first").at("witty.json", "/a"),
            Diagnostic::new(&ONE, "other file").at("a.json", ""),
        ];
        let r = Report::new("check", l.clone(), false);
        assert!(!r.ok && r.errors == 2 && r.warnings == 1);
        assert_eq!(r.diagnostics[0].file, "a.json");
        assert_eq!(r.diagnostics[1].message, "first");
        let back: Report = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.diagnostics, r.diagnostics);
        assert!(Report::new("check", l[..1].to_vec(), false).ok);
        assert!(!Report::new("check", l[..1].to_vec(), true).ok);
    }

    #[test]
    fn prints_like_a_compiler() {
        let d = Diagnostic::new(&ONE, "bad id").at("witty.json", "/id").locate("{\n \"id\": 1}");
        assert_eq!(d.to_string(), "witty.json:2:8 (/id): error WM1001: bad id\n    fix: do it");
        assert_eq!(d.docs, format!("{DOCS}WM1001"));
    }

    #[test]
    fn code_tables() {
        assert!(check_codes(&[ONE, TWO]).is_ok());
        assert!(check_codes(&[TWO, ONE]).is_err());
        assert!(check_codes(&[ONE, ONE]).is_err());
        assert!(check_codes(&[Code { code: "E1", ..ONE }]).is_err());
        assert!(check_codes(&[Code { fix: "", ..ONE }]).is_err());
    }
}
