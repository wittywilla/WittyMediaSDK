// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The effect file format (VIS-030): one text file, a JSON description in a comment at the
//! top and GLSL after it. Built-in effects are ours; a file someone adds is untrusted, so
//! [`validate_user_shader`] holds it to a small safe subset whose worst case can be counted
//! before it runs. The module's build and every app read effect files with this, so a file that
//! is fine in one place is fine in all of them.
//!
//! Pure red is shown as raspberry red, because flashing red can trigger seizures. The guard does it to
//! whatever an effect draws ([`crate::safety::without_pure_red`]).

use crate::cycle::Motion;
use crate::session::EffectMeta;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

/// The only format version this reads.
pub const FORMAT_VERSION: u64 = 1;
/// The most an effect someone adds may weigh.
pub const MAX_USER_BYTES: usize = 16 * 1024;
/// The furthest from zero a loop's counter may start or end, and its smallest step: beyond them a
/// `float` counter can stop moving, and the loop never end.
const LOOP_REACH: f64 = 10000.0;
const LOOP_STEP: f64 = 0.01;
/// Most times one loop may run, in an effect someone adds.
pub const MAX_ITERATIONS: u64 = 64;
/// How deep braces and brackets may go: shader compilers follow them down by calling themselves,
/// and one that runs out of stack takes the app with it.
const MOST_BRACES: usize = 16;
const MOST_BRACKETS: usize = 32;
/// The most operations one pixel may cost in the worst case, in an effect someone adds: every loop
/// counted as often as it goes round, those inside others multiplied, and what is called from a
/// loop counted every time.
pub const MAX_COST: u64 = 60_000;

/// What a shader may spend for one pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Operations in the worst case.
    pub cost: u64,
    /// Turns of any one loop.
    pub iterations: u64,
}

/// The budget of an effect someone adds.
pub const OWN_BUDGET: Budget = Budget { cost: MAX_COST, iterations: MAX_ITERATIONS };
/// The budget of an effect from the module's own package, which is signed. Its heaviest (a
/// landscape of wires) comes to some 175,000 and its longest loop to 160 turns.
pub const MODULE_BUDGET: Budget = Budget { cost: 250_000, iterations: 256 };

/// What a call to a helper of the shared library costs, its own loops counted: the module's build
/// compiles that library in front of every effect.
fn helper_cost(name: &str) -> u64 {
    match name {
        "fbm" => 824,
        "noise" => 176,
        "wave" => 81,
        "segment" => 47,
        "history" => 40,
        "hash2" | "hash" => 36,
        "waveL" | "waveR" => 33,
        "spectrum" | "peak" => 29,
        "rot" => 28,
        "palette" => 26,
        "centred" => 16,
        "prev" => 11,
        _ => 0,
    }
}

const OPEN: &str = "/*wittyvisualizer";

/// One setting an effect offers, with its range.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    /// Short name, same rules as an effect id.
    pub id: String,
    /// What a person reads.
    pub name: String,
    /// Smallest value.
    pub min: f64,
    /// Largest value.
    pub max: f64,
    /// Starting value, within the range.
    pub default: f64,
}

/// What an effect file says about itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectInfo {
    /// Up to 40 lower-case letters, numbers and dashes.
    pub id: String,
    /// Plain text, up to 40 characters.
    pub name: String,
    /// Plain text, up to 280 characters.
    pub description: String,
    /// Who made it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Its licence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Up to 8 short words.
    pub tags: Vec<String>,
    /// How hard it works the graphics card: 1, 2 or 3.
    pub cost: u8,
    /// `gentle` or `lively`; calm mode leaves out the lively ones.
    pub motion: String,
    /// It reads its own last picture.
    pub feedback: bool,
    /// Its own settings.
    pub params: Vec<Param>,
}

/// An effect read from a file. Only [`parse_effect`] makes one, and only of a source that passed
/// the check, so what takes an `EffectFile` needs no check of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectFile {
    info: EffectInfo,
    source: String,
    budget: Budget,
}

impl EffectFile {
    /// What its source was held to, and what a translation of it is held to again.
    pub fn budget(&self) -> Budget {
        self.budget
    }

    /// The description.
    pub fn info(&self) -> &EffectInfo {
        &self.info
    }

    /// The GLSL after the description.
    pub fn source(&self) -> &str {
        &self.source
    }
}

fn hidden(c: char) -> bool {
    let c = c as u32;
    c < 32 || (127..=159).contains(&c) || c == 0x2028 || c == 0x2029 || (0x202a..=0x202e).contains(&c) || (0x2066..=0x2069).contains(&c)
}

// Lengths count UTF-16 units, as the web side's did.
fn printable(s: &str, max: usize) -> bool {
    s.encode_utf16().count() <= max && !s.chars().any(hidden)
}

fn id_ok(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn fail<T>(s: impl Into<String>) -> Result<T, String> {
    Err(s.into())
}

/// Reads an effect file. `builtin` is for one read from the module's own package, and only for
/// that, never for what a file says of itself: it may be larger and spend [`MODULE_BUDGET`]. The error says what is wrong in words a person can act on.
pub fn parse_effect(text: &str, builtin: bool) -> Result<EffectFile, String> {
    if !builtin && text.encode_utf16().count() > MAX_USER_BYTES {
        return fail(format!("This file is too large. An effect can be up to {} KB.", MAX_USER_BYTES / 1024));
    }
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(text).trim_start();
    if !trimmed.starts_with(OPEN) {
        return fail("This isn't an effect file: it should start with a /*wittyvisualizer comment holding its description.");
    }
    let Some(end) = trimmed.find("*/") else {
        return fail("The description at the top of the file is never closed with */.");
    };
    let meta: Value = match serde_json::from_str(trimmed.get(OPEN.len()..end).unwrap_or("")) {
        Ok(v @ Value::Object(_)) => v,
        Ok(_) => return fail("The description at the top of the file isn't valid JSON: not an object"),
        Err(e) => return fail(format!("The description at the top of the file isn't valid JSON: {e}")),
    };
    let meta = meta.as_object().cloned().unwrap_or_default();
    if meta.get("format").and_then(Value::as_u64) != Some(FORMAT_VERSION) {
        let said = meta.get("format").map_or("undefined".to_string(), |v| v.to_string());
        return fail(format!("This effect is for format {said}, and this version reads format {FORMAT_VERSION}."));
    }
    let id = match meta.get("id") {
        Some(Value::String(s)) if id_ok(s) => s.clone(),
        _ => return fail("Its \"id\" should be up to 40 lower-case letters, numbers and dashes."),
    };
    let name = match meta.get("name") {
        Some(Value::String(s)) if !s.trim().is_empty() && printable(s, 40) => s.trim().to_string(),
        _ => return fail("Its \"name\" should be plain text of up to 40 characters."),
    };
    let description = match meta.get("description") {
        None => String::new(),
        Some(Value::String(s)) if printable(s, 280) => s.clone(),
        _ => return fail("Its \"description\" should be plain text of up to 280 characters."),
    };
    let opt = |k: &str| -> Result<Option<String>, String> {
        match meta.get(k) {
            None => Ok(None),
            Some(Value::String(s)) if printable(s, 80) => Ok(if s.is_empty() { None } else { Some(s.clone()) }),
            _ => fail(format!("Its \"{k}\" should be plain text of up to 80 characters.")),
        }
    };
    let author = opt("author")?;
    let license = opt("license")?;
    let tags = match meta.get("tags") {
        None => vec![],
        Some(Value::Array(a)) if a.len() <= 8 && a.iter().all(|t| t.as_str().is_some_and(|s| printable(s, 24))) => {
            a.iter().filter_map(|t| t.as_str().map(String::from)).collect()
        }
        _ => return fail("Its \"tags\" should be a short list of words."),
    };
    let cost = match meta.get("cost") {
        None => 2,
        Some(v) => match v.as_u64() {
            Some(n @ 1..=3) => n as u8,
            _ => return fail("Its \"cost\" should be 1, 2 or 3."),
        },
    };
    let motion = match meta.get("motion") {
        None => "lively".to_string(),
        Some(Value::String(s)) if s == "gentle" || s == "lively" => s.clone(),
        _ => return fail("Its \"motion\" should be \"gentle\" or \"lively\"."),
    };
    let feedback = match meta.get("feedback") {
        None => false,
        Some(Value::Bool(b)) => *b,
        _ => return fail("Its \"feedback\" should be true or false."),
    };
    if meta.contains_key("geometry") {
        return fail("Geometry isn't part of the effect format: an effect draws one full-screen picture.");
    }
    let params = parse_params(meta.get("params"))?;
    let source = trimmed.get(end + 2..).unwrap_or("").to_string();
    let budget = if builtin { MODULE_BUDGET } else { OWN_BUDGET };
    check_shader(&source, budget)?;
    Ok(EffectFile { info: EffectInfo { id, name, description, author, license, tags, cost, motion, feedback, params }, source, budget })
}

fn parse_params(v: Option<&Value>) -> Result<Vec<Param>, String> {
    let bad =
        || Err("Its \"params\" should be up to 4 settings, each with id, name, min, max and a default inside that range.".to_string());
    let Some(v) = v else { return Ok(vec![]) };
    let Some(list) = v.as_array() else { return bad() };
    if list.len() > 4 {
        return bad();
    }
    let mut out = Vec::new();
    for p in list {
        let (Some(id), Some(name), Some(min), Some(max), Some(default)) = (
            p.get("id").and_then(Value::as_str),
            p.get("name").and_then(Value::as_str),
            p.get("min").and_then(Value::as_f64),
            p.get("max").and_then(Value::as_f64),
            p.get("default").and_then(Value::as_f64),
        ) else {
            return bad();
        };
        if !id_ok(id) || !printable(name, 40) || name.is_empty() || min >= max || default < min || default > max {
            return bad();
        }
        out.push(Param { id: id.into(), name: name.into(), min, max, default });
    }
    Ok(out)
}

// What a shader someone adds may not contain: directives, the names the host declares,
// texture reads except through the helpers, arrays and structs.
const FORBIDDEN_WORDS: &[&str] = &[
    "while",
    "do",
    "switch",
    "case",
    "goto",
    "struct",
    "uniform",
    "in",
    "out",
    "inout",
    "layout",
    "precision",
    "invariant",
    "centroid",
    "smooth",
    "flat",
    "attribute",
    "varying",
    "buffer",
    "shared",
    "coherent",
    "volatile",
    "restrict",
    "readonly",
    "writeonly",
    "sampler2D",
    "sampler3D",
    "samplerCube",
    "sampler",
    "texture",
    "texture2D",
    "textureLod",
    "textureOffset",
    "textureGrad",
    "texelFetch",
    "textureSize",
    "iAudio",
    "iPrev",
    "iSamp",
    "iA",
    "iB",
    "iGuard",
    "Frame",
    "main",
    "fragColor",
    "vUv",
    "asm",
    "class",
    "template",
];

fn forbidden(w: &str) -> bool {
    FORBIDDEN_WORDS.contains(&w) || w.starts_with("gl_") || w.starts_with("wv_") || w.starts_with("WV_") || w == "vs_main" || w == "fs_main"
}

struct Tok {
    t: String,
    line: usize,
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut line, mut i) = (1usize, 0usize);
    while i < b.len() {
        let c = b[i];
        match c {
            '\n' => {
                line += 1;
                i += 1;
                continue;
            }
            ' ' | '\t' | '\r' => {
                i += 1;
                continue;
            }
            _ => {}
        }
        if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && b.get(i + 1) == Some(&'*') {
            let mut k = i + 2;
            let mut closed = false;
            while k + 1 < b.len() {
                if b[k] == '*' && b[k + 1] == '/' {
                    closed = true;
                    break;
                }
                k += 1;
            }
            if !closed {
                return Err(format!("Line {line}: a comment is never closed."));
            }
            line += b[i..k].iter().filter(|c| **c == '\n').count();
            i = k + 2;
            continue;
        }
        if (c as u32) > 126 || (c as u32) < 32 {
            return Err(format!("Line {line}: only plain ASCII text is allowed."));
        }
        if c == '#' {
            return Err(format!("Line {line}: # directives aren't allowed in an effect you add."));
        }
        if c == '\\' {
            return Err(format!("Line {line}: a backslash isn't allowed."));
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let mut k = i;
            while k < b.len() && k - i < 80 && (b[k].is_ascii_alphanumeric() || b[k] == '_') {
                k += 1;
            }
            out.push(Tok { t: b[i..k].iter().collect(), line });
            i = k;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let mut k = i;
            while k < b.len() && k - i < 40 && b[k].is_ascii_digit() {
                k += 1;
            }
            if k < b.len() && b[k] == '.' {
                k += 1;
                while k < b.len() && k - i < 40 && b[k].is_ascii_digit() {
                    k += 1;
                }
            }
            if k < b.len() && (b[k] == 'e' || b[k] == 'E') {
                let mut m = k + 1;
                if m < b.len() && (b[m] == '+' || b[m] == '-') {
                    m += 1;
                }
                if m < b.len() && b[m].is_ascii_digit() {
                    while m < b.len() && b[m].is_ascii_digit() {
                        m += 1;
                    }
                    k = m;
                }
            }
            if k < b.len() && matches!(b[k], 'u' | 'U' | 'f' | 'F') {
                k += 1;
            }
            out.push(Tok { t: b[i..k].iter().collect(), line });
            i = k;
            continue;
        }
        if i + 1 < b.len() {
            let two: String = b[i..i + 2].iter().collect();
            if ["++", "--", "+=", "-=", "*=", "/=", "==", "!=", "<=", ">=", "&&", "||"].contains(&two.as_str()) {
                out.push(Tok { t: two, line });
                i += 2;
                continue;
            }
        }
        out.push(Tok { t: c.to_string(), line });
        i += 1;
    }
    Ok(out)
}

fn is_word(t: &str) -> bool {
    t.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
}

fn as_number(t: Option<&str>) -> Option<f64> {
    let t = t?;
    if !t.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let end = t.find(['u', 'U', 'f', 'F']).unwrap_or(t.len());
    t[..end].parse().ok()
}

fn tk(tok: &[Tok], i: usize) -> Option<&str> {
    tok.get(i).map(|t| t.t.as_str())
}

/// Whether the counter at `k` is written to there: assigned, or counted up or down. A loop whose
/// body does that may never end.
fn written(tok: &[Tok], k: usize) -> bool {
    // A declaration of the same name is another variable.
    if k > 0 && matches!(tok[k - 1].t.as_str(), "int" | "float") {
        return false;
    }
    let mut before = k;
    while before > 0 && tok[before - 1].t == "(" {
        before -= 1;
    }
    let mut after = k + 1;
    while tk(tok, after) == Some(")") {
        after += 1;
    }
    let (next, then) = (tk(tok, after).unwrap_or(""), tk(tok, after + 1).unwrap_or(""));
    matches!(before.checked_sub(1).and_then(|i| tk(tok, i)), Some("++" | "--"))
        || matches!(next, "=" | "+=" | "-=" | "*=" | "/=" | "++" | "--")
        || (matches!(next, "%" | "&" | "|" | "^") && then == "=")
        || (next == "<" && then == "<=")
        || (next == ">" && then == ">=")
}

// Reads for (int i = 0; i < 8; i++) and its close relatives: how many times it runs, where the body
// starts, and the counter's name.
fn loop_runs(tok: &[Tok], at: usize, most: u64) -> Result<(u64, usize, String), String> {
    let where_ = format!("Line {}:", tok[at].line);
    let needs = format!("{where_} a loop must look like for (int i = 0; i < 8; i++), with plain numbers.");
    let mut i = at + 1;
    if tk(tok, i) != Some("(") {
        return Err(needs);
    }
    i += 1;
    if !matches!(tk(tok, i), Some("int" | "float")) {
        return Err(needs);
    }
    let name = tk(tok, i + 1).map(String::from);
    let Some(name) = name.filter(|n| is_word(n)) else { return Err(needs) };
    if tk(tok, i + 2) != Some("=") {
        return Err(needs);
    }
    i += 3;
    let mut sign = 1.0;
    if tk(tok, i) == Some("-") {
        sign = -1.0;
        i += 1;
    }
    let Some(from) = as_number(tk(tok, i)).map(|v| v * sign) else { return Err(needs) };
    if tk(tok, i + 1) != Some(";") || tk(tok, i + 2) != Some(name.as_str()) {
        return Err(needs);
    }
    let cmp = tk(tok, i + 3).unwrap_or("").to_string();
    i += 4;
    sign = 1.0;
    if tk(tok, i) == Some("-") {
        sign = -1.0;
        i += 1;
    }
    let Some(to) = as_number(tk(tok, i)).map(|v| v * sign) else { return Err(needs) };
    if tk(tok, i + 1) != Some(";") || tk(tok, i + 2) != Some(name.as_str()) {
        return Err(needs);
    }
    let op = tk(tok, i + 3).unwrap_or("").to_string();
    i += 4;
    let mut step = 0.0;
    if op == "++" {
        step = 1.0;
    } else if op == "--" {
        step = -1.0;
    } else if op == "+=" || op == "-=" {
        step = as_number(tk(tok, i)).unwrap_or(f64::NAN) * if op == "+=" { 1.0 } else { -1.0 };
        i += 1;
    }
    if step == 0.0 || step.is_nan() || tk(tok, i) != Some(")") {
        return Err(needs);
    }
    i += 1;
    let up = cmp == "<" || cmp == "<=";
    let span = if up {
        to - from
    } else if cmp == ">" || cmp == ">=" {
        from - to
    } else {
        f64::NAN
    };
    if span.is_nan() || (step > 0.0) != up || span < 0.0 {
        return Err(needs);
    }
    let runs = (span / step.abs()).ceil() as u64 + u64::from(cmp == "<=" || cmp == ">=");
    if runs > most {
        return Err(format!("{where_} a loop can run at most {most} times, and this one runs {runs}."));
    }
    if from.abs() > LOOP_REACH || to.abs() > LOOP_REACH || step.abs() < LOOP_STEP {
        return Err(needs);
    }
    Ok((runs, i, name))
}

/// Returns why a shader someone adds can't be used, or `None` if it's fine.
pub fn validate_user_shader(source: &str) -> Option<String> {
    check_shader(source, OWN_BUDGET).err()
}

/// The same for an effect of the module's own package, with its higher budget.
pub fn validate_module_shader(source: &str) -> Option<String> {
    check_shader(source, MODULE_BUDGET).err()
}

fn check_shader(source: &str, budget: Budget) -> Result<(), String> {
    let tok = tokenize(source)?;
    if tok.len() > 6000 {
        return Err("This shader is too long.".into());
    }
    let (mut braces, mut brackets) = (0usize, 0usize);
    for t in &tok {
        match t.t.as_str() {
            "{" => braces += 1,
            "}" => braces = braces.saturating_sub(1),
            "(" => brackets += 1,
            ")" => brackets = brackets.saturating_sub(1),
            _ => {}
        }
        if braces > MOST_BRACES || brackets > MOST_BRACKETS {
            return Err(format!("Line {}: this is nested too deeply.", t.line));
        }
    }
    let mut costs: HashMap<String, u64> = HashMap::new();
    let mut found = false;
    let mut i = 0;
    let isnt = |line: usize, w: &str| format!("Line {line}: \"{w}\" isn't allowed in an effect you add.");
    while i < tok.len() {
        let t = &tok[i];
        if forbidden(&t.t) {
            return Err(isnt(t.line, &t.t));
        }
        if t.t == "[" || t.t == "]" {
            return Err(format!("Line {}: arrays aren't allowed in an effect you add.", t.line));
        }
        if t.t == "const" {
            while i < tok.len() && tok[i].t != ";" {
                if forbidden(&tok[i].t) {
                    return Err(format!("Line {}: \"{}\" isn't allowed.", tok[i].line, tok[i].t));
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if !is_word(&t.t) || !tk(&tok, i + 1).is_some_and(is_word) || tk(&tok, i + 2) != Some("(") {
            return Err(format!("Line {}: only constants and functions can be at the top level of an effect.", t.line));
        }
        let name = tok[i + 1].t.clone();
        if forbidden(&name) {
            return Err(isnt(t.line, &name));
        }
        if costs.contains_key(&name) {
            return Err(format!("Line {}: \"{name}\" is defined twice.", t.line));
        }
        let (mut j, mut depth) = (i + 3, 1i32);
        while j < tok.len() && depth > 0 {
            let w = tok[j].t.as_str();
            if forbidden(w) {
                return Err(isnt(tok[j].line, w));
            }
            if w == "[" || w == "]" {
                return Err(format!("Line {}: arrays aren't allowed in an effect you add.", tok[j].line));
            }
            if w == "(" {
                depth += 1;
            }
            if w == ")" {
                depth -= 1;
            }
            j += 1;
        }
        if tk(&tok, j) == Some(";") {
            return Err(format!("Line {}: define a function where it's declared, before anything that calls it.", tok[j].line));
        }
        if tk(&tok, j) != Some("{") {
            return Err(format!("Line {}: \"{name}\" has no body.", t.line));
        }
        let mut cost: u64 = 0;
        // (multiplier before the loop, brace depth the loop body opened at, its counter)
        let mut stack: Vec<(u64, i64, String)> = Vec::new();
        let (mut mult, mut braces): (u64, i64) = (1, 0);
        let mut pending: Option<(u64, String)> = None;
        let mut k = j;
        while k < tok.len() {
            let w = tok[k].t.as_str();
            if forbidden(w) {
                return Err(isnt(tok[k].line, w));
            }
            // The four beats are a vector, and may be indexed. There are no arrays.
            if w == "[" && k > 0 && tok[k - 1].t == "iBeats" && tk(&tok, k + 2) == Some("]") {
                cost = cost.saturating_add(mult);
                k += 3;
                continue;
            }
            if w == "[" || w == "]" {
                return Err(format!("Line {}: arrays aren't allowed in an effect you add.", tok[k].line));
            }
            if w == "{" {
                braces += 1;
                if let Some((runs, counter)) = pending.take() {
                    stack.push((mult, braces, counter));
                    mult = mult.saturating_mul(runs);
                }
            } else if w == "}" {
                if stack.last().is_some_and(|s| s.1 == braces) {
                    mult = stack.pop().map_or(1, |s| s.0);
                }
                braces -= 1;
                if braces == 0 {
                    break;
                }
            } else if w == "for" {
                let (runs, body, counter) = loop_runs(&tok, k, budget.iterations)?;
                if tk(&tok, body) != Some("{") {
                    return Err(format!("Line {}: a loop's body must be in {{ }}.", tok[k].line));
                }
                // Going round costs something even where the body does nothing.
                cost = cost.saturating_add(mult.saturating_mul(runs));
                pending = Some((runs, counter));
                k = body - 1;
            } else {
                if stack.iter().any(|s| s.2 == w) && written(&tok, k) {
                    return Err(format!("Line {}: \"{w}\" counts a loop, so the loop's body can't change it.", tok[k].line));
                }
                cost = cost.saturating_add(mult);
                if is_word(w) && tk(&tok, k + 1) == Some("(") {
                    let called = costs.get(w).copied().unwrap_or(0).max(helper_cost(w));
                    cost = cost.saturating_add(mult.saturating_mul(called));
                    if w == name {
                        return Err(format!("Line {}: \"{name}\" calls itself, which GLSL doesn't allow.", tok[k].line));
                    }
                }
            }
            if cost > budget.cost {
                return Err(format!(
                    "This shader could take too long to draw (over {} steps for one pixel). Use fewer or shorter loops.",
                    budget.cost
                ));
            }
            k += 1;
        }
        if braces != 0 || k >= tok.len() {
            return Err(format!("Line {}: \"{name}\" is missing a closing }}.", t.line));
        }
        costs.insert(name.clone(), cost);
        if name == "effect" {
            found = true;
        }
        i = k + 1;
    }
    if !found {
        return Err("An effect needs a function: vec4 effect(vec2 uv) { ... }".into());
    }
    Ok(())
}

impl EffectFile {
    /// What a [`crate::session::Session`] keeps of an effect someone added.
    pub fn meta(&self) -> EffectMeta {
        EffectMeta {
            id: self.info.id.clone(),
            name: self.info.name.clone(),
            description: self.info.description.clone(),
            motion: if self.info.motion == "gentle" { Motion::Gentle } else { Motion::Lively },
            cost: self.info.cost,
            feedback: self.info.feedback,
            own: true,
        }
    }
}
