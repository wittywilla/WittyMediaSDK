// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The conformance suite: the golden cases, and whether this build, or another renderer, makes
//! of each what it should. A case pins down three things: the document a server makes, the
//! layout in words ([`witty_screens::normalise`]) that a renderer in another language is held to,
//! and the scene, whose every place, text and colour is in a digest in `scenes.json`.

use crate::{codes, draw::frame};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, io, path::Path, time::Instant};
use witty_diag::{Code, Diagnostic};
use witty_screens::{
    Document, Stage,
    canned::Case,
    diff, normalise,
    scene::{RoughMeasure, Theme, View, Window},
    to_readable,
};

/// What a case's scenes are, in short.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Digest {
    /// The page's height.
    pub height: i64,
    /// How many things are painted in the first window.
    pub pieces: usize,
    /// How many can be selected there.
    pub stops: usize,
    /// Of every piece, stop and label of the whole page, window by window.
    pub digest: String,
}

/// A page's time and size on this computer.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Cost {
    /// The document, in bytes.
    pub bytes: usize,
    /// Rendering it, in microseconds.
    pub render: u128,
    /// Reading it from JSON.
    pub read: u128,
    /// Measuring the page and drawing its first window.
    pub scene: u128,
}

/// One case's result.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    /// The case.
    pub id: String,
    /// What it pins down.
    pub title: String,
    /// What is wrong; nothing when it passes.
    pub problems: Vec<Diagnostic>,
    /// What it cost.
    pub cost: Cost,
}

/// Every case in `<dir>/cases`, by name.
pub fn cases(dir: &Path) -> io::Result<Vec<Case>> {
    let mut paths: Vec<_> = std::fs::read_dir(dir.join("cases"))?.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.retain(|p| p.extension().is_some_and(|e| e == "json"));
    paths.sort();
    let read = |p: &std::path::PathBuf| {
        let wrong = |e: serde_json::Error| io::Error::other(format!("{}: {e}", p.display()));
        serde_json::from_str(&std::fs::read_to_string(p)?).map_err(wrong)
    };
    paths.iter().map(read).collect()
}

/// Runs the cases in a folder. With `bless`, what comes out is written as what is right.
pub fn run(dir: &Path, bless: bool) -> io::Result<Vec<Outcome>> {
    let at = dir.join("scenes.json");
    let mut scenes: BTreeMap<String, Digest> = match std::fs::read_to_string(&at) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(_) => BTreeMap::new(),
    };
    let (mut out, mut made) = (Vec::new(), BTreeMap::new());
    for mut case in cases(dir)? {
        let (mut problems, mut cost) = (Vec::new(), Cost::default());
        let name = format!("cases/{}.json", case.id);
        match case.input.run() {
            Err(e) => problems.push(Diagnostic::new(&codes::RENDER, format!("It can't be rendered: {e}.")).at(&name, "/input")),
            Ok(mut got) => {
                got.more.clone_from(&case.expected.more); // answered by tests/cases.rs of the library
                if let Some(doc) = &got.document {
                    let (digest, c) = scene(&case, doc);
                    cost = c;
                    if !bless && scenes.get(&case.id) != Some(&digest) {
                        problems.push(moved(&case.id, scenes.get(&case.id), &digest));
                    }
                    made.insert(case.id.clone(), digest);
                }
                let (want, have) = (value(&case.expected), value(&got));
                if bless && want != have {
                    case.expected = got;
                    std::fs::write(dir.join(&name), to_readable(&value(&case)))?;
                } else if let Some((pointer, want, have)) = differs(&want, &have, "/expected") {
                    let why = format!("{} should be {}, and is {}.", case.title, short(&want), short(&have));
                    problems.push(Diagnostic::new(&codes::CONFORM, why).at(&name, pointer));
                }
            }
        }
        out.push(Outcome { id: case.id, title: case.title, problems, cost });
    }
    if bless {
        scenes = made;
        std::fs::write(at, to_readable(&value(&scenes)))?;
    }
    out.extend(frames(dir, bless)?);
    Ok(out)
}

/// What a golden frame is, in short.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameDigest {
    /// The page's insets in it: top, right, bottom, left.
    pub insets: [i64; 4],
    /// How many things the frame paints.
    pub pieces: usize,
    /// How many can be selected in it.
    pub stops: usize,
    /// Of every piece, stop and label of the frame, and the page's window.
    pub digest: String,
    /// The frame as another renderer must lay it out, measured with the apps' own letters.
    #[serde(default)]
    pub layout: witty_screens::NormalisedFrame,
}

/// A frame laid out with the letters every app draws, so what fits in a bar is what fits in theirs.
fn frame_layout(case: &witty_screens::canned::FrameCase, dir: &Path) -> io::Result<witty_screens::NormalisedFrame> {
    let doc = case.document(dir)?;
    let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
    let mut text = crate::Measure::default();
    let frame = witty_screens::Frame::new(&menu, &shell, &window, &theme, &case.server, &mut text);
    let scene = frame.scene(&case.state, doc.as_ref(), &mut text);
    Ok(frame.normalise(&scene, doc.as_ref()))
}

/// Runs the golden frames in `<dir>/frames`, against `frames.json`.
fn frames(dir: &Path, bless: bool) -> io::Result<Vec<Outcome>> {
    let at = dir.join("frames.json");
    let known: BTreeMap<String, FrameDigest> = match std::fs::read_to_string(&at) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(_) => BTreeMap::new(),
    };
    let (mut out, mut made) = (Vec::new(), BTreeMap::new());
    for case in crate::frames::frame_cases(dir)? {
        let doc = case.document(dir)?;
        let (menu, shell, window, theme) = (case.menu(), case.shell(), case.window(), Theme::sample());
        let start = Instant::now();
        let frame = witty_screens::Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
        let scene = frame.scene(&case.state, doc.as_ref(), &mut RoughMeasure);
        let micros = start.elapsed().as_micros();
        let page = frame.page(doc.as_ref());
        let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
        digest(&value(&scene), &mut hash);
        digest(&value(&page.insets), &mut hash);
        let now = FrameDigest {
            insets: page.insets.map(|v| v.round() as i64),
            pieces: scene.pieces.len(),
            stops: scene.stops.len(),
            digest: format!("{:016x}", hash.0),
            layout: frame_layout(&case, dir)?,
        };
        let mut problems = Vec::new();
        if !bless && known.get(&case.id) != Some(&now) {
            let why = match known.get(&case.id) {
                None => format!("The frame {:?} isn't in frames.json yet.", case.id),
                Some(was) if was.insets != now.insets => {
                    format!("The page inside the frame {:?} was inset by {:?}, and is by {:?}.", case.id, was.insets, now.insets)
                }
                Some(was) if was.layout != now.layout => {
                    format!("The layout of the frame {:?} changed: what other apps must match.", case.id)
                }
                Some(was) if (was.pieces, was.stops) != (now.pieces, now.stops) => format!(
                    "The frame {:?} had {} pieces and {} stops, and has {} and {}.",
                    case.id, was.pieces, was.stops, now.pieces, now.stops
                ),
                Some(_) => format!("Something in the frame {:?} is in another place, or looks different.", case.id),
            };
            let fix = format!(
                "Look at it with `witty screens frame schemas/sdui/9/frames/{}.json`. If it is meant, run the test with --bless.",
                case.id
            );
            problems.push(Diagnostic::new(&codes::CONFORM, why).at("frames.json", format!("/{}", case.id)).fix(fix));
        }
        made.insert(case.id.clone(), now);
        out.push(Outcome {
            id: format!("frame {}", case.id),
            title: case.title,
            problems,
            cost: Cost { scene: micros, ..Cost::default() },
        });
    }
    if bless && !made.is_empty() {
        std::fs::write(at, to_readable(&value(&made)))?;
    }
    Ok(out)
}

/// Compares what another renderer drew with what each case says: it writes the layout of each
/// case's document as `<case>.json` in a folder, in the form of `expected.layout`.
pub fn compare(dir: &Path, layouts: &Path) -> io::Result<Vec<Outcome>> {
    let one = |case: Case| {
        let want = case.expected.layout.as_ref().map(value)?;
        let name = format!("{}.json", case.id);
        let wrong = |code: &Code, why: String, at: &str| vec![Diagnostic::new(code, why).at(&name, at)];
        let problems = match std::fs::read_to_string(layouts.join(&name)).map(|t| serde_json::from_str::<Value>(&t)) {
            Err(_) => wrong(&codes::READ, format!("The renderer wrote no layout for {:?}.", case.id), ""),
            Ok(Err(e)) => wrong(&codes::JSON, format!("This isn't JSON: {e}."), ""),
            Ok(Ok(have)) => differs(&want, &have, "").map_or_else(Vec::new, |(at, want, have)| {
                wrong(&codes::CONFORM, format!("{} should be {}, and is {}.", case.title, short(&want), short(&have)), &at)
            }),
        };
        Some(Outcome { id: case.id, title: case.title, problems, cost: Cost::default() })
    };
    let mut out: Vec<Outcome> = cases(dir)?.into_iter().filter_map(one).collect();
    // Golden frames, where the folder has them.
    let known: BTreeMap<String, FrameDigest> = match std::fs::read_to_string(dir.join("frames.json")) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(_) => BTreeMap::new(),
    };
    for case in crate::frames::frame_cases(dir)?.into_iter().filter(|c| known.contains_key(&c.id)) {
        let Some(want) = known.get(&case.id).map(|k| value(&k.layout)) else { continue };
        let name = format!("{}.frame.json", case.id);
        let wrong = |code: &Code, why: String, at: &str| vec![Diagnostic::new(code, why).at(&name, at)];
        let problems = match std::fs::read_to_string(layouts.join(&name)).map(|t| serde_json::from_str::<Value>(&t)) {
            Err(_) => wrong(&codes::READ, format!("The renderer wrote no frame layout for {:?}.", case.id), ""),
            Ok(Err(e)) => wrong(&codes::JSON, format!("This isn't JSON: {e}."), ""),
            Ok(Ok(have)) => differs(&want, &have, "").map_or_else(Vec::new, |(at, want, have)| {
                wrong(&codes::CONFORM, format!("{} should be {}, and is {}.", case.title, short(&want), short(&have)), &at)
            }),
        };
        out.push(Outcome { id: format!("frame {}", case.id), title: case.title, problems, cost: Cost::default() });
    }
    Ok(out)
}

fn value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("it is written as JSON")
}

fn window(case: &Case) -> Window {
    let form = case.input.request.form_factor.as_str();
    frame(if form == "web" { "desktop" } else { form }).or_else(|| frame("desktop")).expect("there is a desktop").window()
}

/// Lays a whole page out, window by window, and says what it cost.
fn scene(case: &Case, doc: &Document) -> (Digest, Cost) {
    let (window, theme) = (window(case), Theme::sample());
    let json = serde_json::to_vec(doc).unwrap_or_default();
    let modules = case.input.modules();
    let ctx = case.input.context(&modules);
    let cost = Cost {
        bytes: json.len(),
        render: least(|| drop(witty_screens::render(&case.input.page, &ctx))),
        read: least(|| drop(serde_json::from_slice::<Document>(&json))),
        scene: least(|| drop(Stage::new(doc, &window, &theme, &mut RoughMeasure).scene(&View::default(), &mut RoughMeasure))),
    };
    debug_assert!(serde_json::from_slice::<Document>(&json).is_ok_and(|d| diff(doc, &d).is_empty() && normalise(&d) == normalise(doc)));
    let stage = Stage::new(doc, &window, &theme, &mut RoughMeasure);
    let first = stage.scene(&View::default(), &mut RoughMeasure);
    let (pieces, stops) = (first.pieces.len(), first.stops.len());
    let mut hash = Fnv(0xcbf2_9ce4_8422_2325);
    let mut page = 0.0;
    while page <= stage.height {
        let view = View { page, ..View::default() };
        digest(&value(&stage.scene(&view, &mut RoughMeasure)), &mut hash);
        page += window.height;
    }
    if let Some(d) = stage.dock(&View::default(), &mut RoughMeasure) {
        digest(&value(&d), &mut hash);
    }
    (Digest { height: stage.height.round() as i64, pieces, stops, digest: format!("{:016x}", hash.0) }, cost)
}

fn least(mut f: impl FnMut()) -> u128 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_micros()
        })
        .min()
        .unwrap_or(0)
}

/// A hash that is the same on every computer and in every build.
struct Fnv(u64);

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// Adds a value, its numbers to a tenth of a point: less than that nobody sees.
fn digest(v: &Value, h: &mut Fnv) {
    match v {
        Value::Object(m) => m.iter().for_each(|(k, v)| {
            h.add(k.as_bytes());
            digest(v, h);
        }),
        Value::Array(l) => {
            h.add(b"[");
            l.iter().for_each(|v| digest(v, h));
        }
        Value::Number(n) => h.add(&((n.as_f64().unwrap_or(0.0) * 10.0).round() as i64).to_le_bytes()),
        v => h.add(v.to_string().as_bytes()),
    }
}

fn moved(id: &str, was: Option<&Digest>, now: &Digest) -> Diagnostic {
    let why = match was {
        None => format!("The scene of {id:?} isn't in scenes.json yet."),
        Some(w) if w.height != now.height => format!("The page {id:?} was {} points high, and is {}.", w.height, now.height),
        Some(w) if (w.pieces, w.stops) != (now.pieces, now.stops) => {
            format!("The first window of {id:?} had {} pieces and {} stops, and has {} and {}.", w.pieces, w.stops, now.pieces, now.stops)
        }
        Some(_) => format!("Something in the scene of {id:?} is in another place, or looks different."),
    };
    let fix = format!("Look at it with `witty screens draw schemas/sdui/9/cases/{id}.json`. If it is meant, run the test with --bless.");
    Diagnostic::new(&codes::CONFORM, why).at("scenes.json", format!("/{id}")).fix(fix)
}

/// The first place two values differ, and both values there.
fn differs(want: &Value, have: &Value, at: &str) -> Option<(String, Value, Value)> {
    match (want, have) {
        (Value::Object(a), Value::Object(b)) => {
            let keys = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)));
            let part = |m: &serde_json::Map<String, Value>, k: &str| m.get(k).cloned().unwrap_or(Value::Null);
            keys.into_iter().find_map(|k| differs(&part(a, k), &part(b, k), &format!("{at}/{}", witty_diag::escape(k))))
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().find_map(|(i, (a, b))| differs(a, b, &format!("{at}/{i}")))
        }
        // 1 and 1.0 are the same number.
        (Value::Number(a), Value::Number(b)) if a.as_f64() == b.as_f64() => None,
        (a, b) if a == b => None,
        _ => Some((at.to_owned(), want.clone(), have.clone())),
    }
}

fn short(v: &Value) -> String {
    match v {
        Value::Null => "nothing".into(),
        Value::Array(l) if l.len() > 4 => format!("a list of {}", l.len()),
        v => {
            let s = v.to_string();
            if s.chars().count() > 80 { s.chars().take(77).collect::<String>() + "..." } else { s }
        }
    }
}
