// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a guide keeps to in every one of its looks: where its first channel is, how many there are, where the clock
//! is, and that everything in it is whole.

use serde_json::{Value, json};
use witty_screens::TV_LOOKS as LOOKS;
use witty_screens::canned::{Data, FrameCase};
use witty_screens::guide::{page_look, tv_theme};
use witty_screens::scene::{Colour, Paint, Piece, Rect, RoughMeasure, Scene, Theme, View, When, Window};
use witty_screens::{Document, Frame, FrameState, Page, RenderContext, Stage, Viewport, profile_for, render};

const NOW: i64 = 1_794_426_240;

#[derive(Clone, Copy)]
struct Screen {
    form: &'static str,
    size: (u32, u32),
    scale: f32,
    rtl: bool,
}

const DESK: Screen = Screen { form: "web", size: (1440, 900), scale: 1.0, rtl: false };
const TV: Screen = Screen { form: "tv", size: (1920, 1080), ..DESK };
const PHONE: Screen = Screen { form: "phone", size: (390, 844), ..DESK };
const WIDE: Screen = Screen { size: (3440, 1440), ..DESK };

fn document(props: Value, s: &Screen) -> Document {
    let channels: Vec<Value> = (0..20)
        .map(|c| {
            let slots: Vec<Value> = (0..12)
                .map(|i| {
                    let at = 1_794_416_400 + c * 900 + i * 2700;
                    // One later on is over in four minutes.
                    let end = at + if i == 5 { 240 } else { 2700 };
                    json!({"id": format!("p{c}-{i}"), "title": format!("Programme {i}"), "subtitle": "Part two", "start": at, "end": end,
                        "description": "What it is about.", "rating": "PG",
                        "action": {"type": "navigate", "to": format!("/m/madeuptv/programme/{c}-{i}")}})
                })
                .collect();
            json!({"id": format!("c{c}"), "kind": "channel", "title": format!("Channel {c}"), "number": (c + 1).to_string(),
                "images": {"backdrop": "/api/v2/modules/madeuptv/files/b.jpg"}, "live": format!("/m/madeuptv/watch/{c}"), "schedule": slots})
        })
        .collect();
    let mut given = json!({"title": "Guide", "shift": {"type": "navigate", "to": "/page/tv"}});
    given.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
    let page: Page = serde_json::from_value(json!({"id": "tv", "kind": "custom", "title": "Live TV", "sections": [
        {"id": "guide", "component": "TimeGrid", "props": given, "source": {"type": "browse"}}]}))
    .unwrap();
    let data: Data = serde_json::from_value(json!({"sources": [
        {"match": {"type": "browse"}, "items": channels, "options": {"preview": "highlight"}}]}))
    .unwrap();
    let ctx = RenderContext {
        now: jiff::Timestamp::from_second(NOW).unwrap().to_zoned_datetime(jiff::tz::TimeZone::UTC),
        locale: "en-GB".into(),
        profile: profile_for(if s.form == "web" { "desktop" } else { s.form }, ""),
        viewport: Viewport { width: s.size.0.into(), height: s.size.1.into() },
        resolver: Some(&data),
        modules: vec!["madeuptv".into()],
        ..RenderContext::default()
    };
    render(&page, &ctx).unwrap()
}

/// Draws a guide in the app's frame, and gives its scene and the window the page has.
fn drawn(props: Value, s: &Screen, see: impl FnOnce(&Scene<'_>, &Window, &Document)) {
    staged(document(props, s), s, |stage, _, inner, doc| see(&stage.scene(&View::default(), &mut RoughMeasure), inner, doc));
}

/// Lays a page out in the app's frame, and gives the page, what the frame paints over it and the window the page has.
fn staged(mut doc: Document, s: &Screen, see: impl FnOnce(&Stage<'_>, &Frame<'_>, &Window, &Document)) {
    let case: FrameCase = serde_json::from_value(json!({"id": "guide", "title": "guide", "look": "lumen", "formFactor": s.form,
        "width": s.size.0, "height": s.size.1, "insets": if s.form == "phone" { [47, 0, 34, 0] } else { [0; 4] }, "textScale": s.scale,
        "rightToLeft": s.rtl, "server": {"name": "Made Up", "parts": [{"text": "Made Up"}]}, "libraries": [],
        "state": {"current": "live-tv", "clock": "19:44"}, "page": ""}))
    .unwrap();
    doc.layout.as_mut().unwrap().shell = Some(case.shell());
    let theme = Theme::sample();
    let (menu, shell, window) = (case.menu(), case.shell(), case.window());
    let frame = Frame::new(&menu, &shell, &window, &theme, &case.server, &mut RoughMeasure);
    let inner = frame.page(Some(&doc));
    let stage = Stage::new(&doc, &inner, &theme, &mut RoughMeasure);
    see(&stage, &frame, &inner, &doc);
}

fn rows(scene: &Scene<'_>) -> Vec<Rect> {
    scene.access.iter().filter(|a| a.role == "row").map(|a| a.rect).collect()
}

/// How many channels are whole on the screen, above the keys at its foot.
fn whole(scene: &Scene<'_>, w: &Window) -> usize {
    rows(scene).iter().filter(|r| r.bottom() <= w.height - w.insets[2].max(scene.foot) + 0.5).count()
}

fn text_at(scene: &Scene<'_>, said: &str, size: f32) -> Option<Rect> {
    let is = |p: &&Piece<'_>| matches!(&p.paint, Paint::Text { text, style, .. } if text.eq_ignore_ascii_case(said) && style.size >= size);
    scene.pieces.iter().find(is).map(|p| p.rect)
}

fn named(look: &str) -> Value {
    json!({"look": look})
}

#[test]
fn the_channels_start_high_and_there_are_enough_of_them() {
    for look in LOOKS {
        for (screen, top, least) in [(DESK, 300.0, 8), (TV, f32::MAX, 6), (PHONE, f32::MAX, 6)] {
            drawn(named(look), &screen, |scene, w, _| {
                let (first, n) = (rows(scene)[0].y, whole(scene, w));
                assert!(first <= top, "{look} {}: the first channel is at {first}", screen.form);
                assert!(n >= least, "{look} {}: {n} channels", screen.form);
            });
        }
    }
}

#[test]
fn the_tools_are_in_the_line_of_times_right_under_the_picture() {
    for look in LOOKS {
        drawn(named(look), &DESK, |scene, _, doc| {
            let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid").unwrap();
            let tool = scene.stops.iter().find(|s| s.node == grid.id && !s.part.is_empty() && s.rect.y > 64.0).unwrap().rect;
            let time = text_at(scene, "20:30", 0.0).unwrap();
            assert!((time.y + time.h / 2.0 - tool.y - tool.h / 2.0).abs() <= 2.0, "{look}: {tool:?} {time:?}");
            let picture = scene.live[0].rect;
            let first = rows(scene)[0];
            assert!(first.y - tool.bottom() <= 6.0, "{look}: a band under the tools");
            // Beside the grid, the picture is as high as the grid is.
            assert!(look == "bigpicture" || (0.0..=12.0).contains(&(tool.y - picture.bottom())), "{look}: {tool:?} {picture:?}");
        });
    }
}

#[test]
fn the_clock_is_on_the_side_its_look_has_it() {
    for look in ["classic", "newspaper"] {
        for rtl in [false, true] {
            for (side, start) in [("start", true), ("end", false)] {
                let props = json!({"look": look, "clockSide": side});
                drawn(props, &Screen { rtl, ..DESK }, |scene, _, _| {
                    let (clock, picture) = (text_at(scene, "19:44", 40.0).unwrap(), scene.live[0].rect);
                    assert_eq!(clock.x < picture.x, start != rtl, "{look} {side} {rtl}: {clock:?} {picture:?}");
                });
            }
        }
        drawn(named(look), &DESK, |scene, _, _| {
            let clock = text_at(scene, "19:44", 40.0).unwrap();
            assert!(clock.right() <= scene.live[0].rect.x, "{look}: before the picture unless someone moves it");
        });
        drawn(named(look), &PHONE, |scene, _, _| assert!(text_at(scene, "19:44", 40.0).is_none(), "{look}: none on a phone"));
        drawn(json!({"look": look, "clock": "none"}), &DESK, |scene, _, _| assert!(text_at(scene, "19:44", 40.0).is_none()));
    }
    drawn(named("modern"), &DESK, |scene, _, _| assert!(text_at(scene, "19:44", 40.0).is_none(), "modern has none"));
    drawn(json!({"look": "modern", "clock": "big"}), &DESK, |scene, _, _| assert!(text_at(scene, "19:44", 40.0).is_some()));
}

#[test]
fn a_very_wide_window_has_its_top_in_the_middle_and_more_hours() {
    let hours = |doc: &Document| {
        let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid").unwrap();
        (grid.props["start"].as_i64().unwrap(), grid.props["end"].as_i64().unwrap())
    };
    let usual = hours(&document(named("modern"), &DESK));
    for look in LOOKS {
        drawn(named(look), &WIDE, |scene, w, doc| {
            let (start, end) = hours(doc);
            assert!(end - start > usual.1 - usual.0 && end - start <= 6 * 3600, "{look}: {start} to {end}");
            let row = rows(scene)[0];
            let share = (NOW - start) as f32 / (end - start) as f32;
            assert!((0.3..=0.6).contains(&share), "{look}: now is at {share}");
            // What has focus at first is on now.
            let slot = doc.root.children.iter().flat_map(|n| &n.children).flat_map(|r| &r.children);
            let first = slot.into_iter().find(|s| s.focus.as_ref().is_some_and(|f| f.default)).unwrap();
            assert!(first.props["start"].as_i64().unwrap() <= NOW && first.props["end"].as_i64().unwrap() > NOW, "{look}");
            if look == "bigpicture" {
                return;
            }
            assert!(row.w > w.width * 0.9, "{look}: the grid is as wide as the window");
            let (picture, title) = (scene.live[0].rect, text_at(scene, first.props["title"].as_str().unwrap(), 0.0).unwrap());
            let (from, to) = (title.x.min(picture.x), title.right().max(picture.right()));
            assert!(to - from <= 1720.5 && ((from + to) / 2.0 - w.width / 2.0).abs() < 12.0, "{look}: {from} to {to}");
        });
    }
}

#[test]
fn nothing_is_clipped_whatever_the_size_of_the_text() {
    for look in LOOKS {
        for screen in [DESK, TV, PHONE] {
            for scale in [1.0, 1.5, 2.0] {
                drawn(named(look), &Screen { scale, ..screen }, |scene, w, _| {
                    let rows = rows(scene);
                    for p in scene.pieces.iter().filter(|p| p.when == When::Always) {
                        let Paint::Text { text, .. } = &p.paint else { continue };
                        assert!(p.rect.x >= -0.5 && p.rect.right() <= w.width + 0.5, "{look} {} {scale}: {p:?}", screen.form);
                        let middle = p.rect.y + p.rect.h / 2.0;
                        if let Some(row) =
                            rows.iter().find(|r| (r.y..r.bottom()).contains(&middle) && p.rect.x < r.right() && r.x < p.rect.right())
                        {
                            let inside = p.rect.y >= row.y - 0.5 && p.rect.bottom() <= row.bottom() + 0.5;
                            assert!(inside, "{look} {} {scale}: {text:?} at {:?} in {row:?}", screen.form, p.rect);
                        }
                    }
                });
            }
        }
    }
}

#[test]
fn a_look_and_what_someone_changed_make_one_set_of_values() {
    let theme = Theme::sample();
    let set = |look: Value| serde_json::to_value(tv_theme(look.as_object().unwrap(), &theme)).unwrap();
    let modern = set(json!({}));
    assert_eq!(modern["name"], "modern");
    assert_eq!(set(json!({"look": "made-up"})), modern, "no look of that name");
    assert_eq!(set(json!({"look": "listings"})), modern);
    for look in LOOKS {
        assert_eq!(set(named(look))["name"], look);
    }
    let own =
        set(json!({"look": "satellite", "clockSide": "end", "focusStyle": "fill", "banner": "strip", "panelOpacity": 100, "motionMs": 0}));
    assert_eq!((&own["shape"]["clockSide"], &own["shape"]["focus"]), (&json!("end"), &json!("fill")));
    assert_eq!((&own["shape"]["banner"], &own["shape"]["motionMs"]), (&json!("strip"), &json!(0)));
    assert_eq!(own["panel"]["opacity"], 1.0);
}

/// The boxes of a guide's cells, with the node each is of.
fn cells<'s>(scene: &'s Scene<'_>) -> Vec<(&'s str, Rect)> {
    scene.access.iter().filter(|a| a.role == "gridcell").map(|a| (a.node, a.rect)).collect()
}

#[test]
fn a_cell_too_narrow_for_words_has_none_and_is_still_there() {
    for look in LOOKS {
        drawn(named(look), &DESK, |scene, _, _| {
            let mut narrow = 0;
            for (node, at) in cells(scene).into_iter().filter(|(_, at)| at.w < 42.0) {
                narrow += 1;
                assert!(scene.stops.iter().any(|s| s.node == node), "{look}: {node} can be reached");
                assert!(scene.access.iter().any(|a| a.node == node && !a.label.is_empty()), "{look}: {node} is read out");
                let words = scene.pieces.iter().filter(|p| p.node == node && matches!(p.paint, Paint::Text { .. })).count();
                assert_eq!(words, 0, "{look}: {node} at {at:?}");
            }
            assert!(narrow > 0, "{look}: there are such cells");
        });
    }
}

#[test]
fn the_line_at_now_is_behind_the_words_and_what_has_gone_by_ends_at_it() {
    for look in LOOKS {
        for screen in [DESK, TV, PHONE] {
            drawn(named(look), &screen, |scene, _, _| {
                let tones = tv_theme(named(look).as_object().unwrap(), &Theme::sample()).tones;
                let line = |p: &Piece<'_>| matches!(p.paint, Paint::Box { fill, .. } if fill.0 == tones.accent.0 & !255 | 0x61);
                let lines: Vec<usize> = (0..scene.pieces.len()).filter(|i| line(&scene.pieces[*i])).collect();
                assert_eq!(lines.len(), rows(scene).len(), "{look} {}: one through each row", screen.form);
                let x = scene.pieces[lines[0]].rect.x + 1.0;
                for at in lines {
                    let node = scene.pieces[at].node;
                    // A channel with nothing on at now has the line on its row.
                    let Some((_, cell)) = cells(scene).into_iter().find(|c| c.0 == node) else { continue };
                    let words = |p: &Piece<'_>| p.node == node && matches!(p.paint, Paint::Text { .. });
                    assert!(!scene.pieces[..at].iter().any(words), "{look} {}: over the words of {node}", screen.form);
                    let foot = |p: &&Piece<'_>| {
                        p.node == node
                            && p.when == When::Always
                            && p.rect.y >= cell.bottom() - 5.5
                            && p.rect.h <= 5.0
                            && p.rect.x < x
                            && matches!(p.paint, Paint::Box { fill, .. } if fill == tones.progress || fill == tones.accent)
                    };
                    let gone = scene.pieces.iter().filter(foot).map(|p| p.rect.right()).fold(0.0, f32::max);
                    let gap = if matches!(look, "satellite" | "teletext") { 3.5 } else { 0.5 };
                    // Under a round corner there is no foot to stand on.
                    let ends = x.min(cell.right() - 14.0);
                    assert!(gone <= x + 0.5 && gone >= ends - gap, "{look} {}: {node} to {gone}, now at {x}", screen.form);
                }
            });
        }
    }
}

/// A television's page that is no guide: more of its own than the screen holds.
fn plain() -> Document {
    let mut doc = document(named("modern"), &TV);
    let texts = (0..40).map(|i| {
        serde_json::from_value(json!({"type": "Button", "id": format!("b{i}"), "props": {"label": format!("Button {i}")},
            "action": {"type": "navigate", "to": "/page/home"}, "focus": {"order": i, "group": "page"}}))
        .unwrap()
    });
    let dock = doc.root.children.iter().find(|n| n.component == "Dock").cloned();
    doc.root.children = texts.chain(dock).collect();
    doc
}

#[test]
fn a_page_with_a_ground_of_its_own_starts_at_the_menu_without_a_fade() {
    let fades = |doc: Document| {
        let mut found = None;
        staged(doc, &TV, |_, frame, _, doc| {
            let scene = frame.scene(&FrameState::default(), Some(doc), &mut RoughMeasure);
            let fade = scene.pieces.iter().any(|p| p.node == "frame.nav" && matches!(p.paint, Paint::Fade { .. }));
            found = Some((fade, page_look(doc, &Theme::sample()).is_some()));
        });
        found.unwrap()
    };
    assert_eq!(fades(plain()), (true, false));
    let mut grounds = 0;
    for look in LOOKS {
        let (fade, own) = fades(document(named(look), &TV));
        grounds += usize::from(own);
        assert_eq!(fade, !own, "{look}");
    }
    assert!(grounds >= 6, "{grounds}");
}

#[test]
fn a_televisions_keys_stand_on_the_pages_own_ground_with_no_bar() {
    let theme = Theme::sample();
    for (name, doc) in LOOKS.iter().map(|look| (*look, document(named(look), &TV))).chain([("plain", plain())]) {
        staged(doc, &TV, |stage, frame, w, doc| {
            let dock = stage.dock(&View::default(), &mut RoughMeasure).expect("it has keys");
            let at = frame.dock_at(Some(doc), dock.width, dock.scene.height).unwrap();
            let own = page_look(doc, &theme).unwrap_or_else(|| theme.clone());
            let ground = own.colour("bg");
            let mut top = f32::MAX;
            for p in &dock.scene.pieces {
                match &p.paint {
                    Paint::Box { fill, line, .. } if p.rect.w >= w.width => {
                        assert_eq!((*fill, line.0 & 255), (ground, 0), "{name}: a bar or a rule at {:?}", p.rect);
                        top = top.min(at.y + p.rect.y);
                    }
                    Paint::Fade { from, to, .. } => {
                        assert_eq!((from.0, *to), (ground.0 & !255, ground), "{name}: the page goes out into another ground");
                        top = top.min(at.y + p.rect.y);
                    }
                    Paint::Text { style, colour, .. } => {
                        let middle = at.y + p.rect.y + style.line / 2.0;
                        assert!((middle - (w.height * 0.95 - 25.5)).abs() <= 1.0, "{name}: the keys are at {middle}");
                        assert!(colour.contrast(ground) >= 4.5, "{name}: {colour} on {ground}");
                    }
                    _ => {}
                }
            }
            let scene = stage.scene(&View::default(), &mut RoughMeasure);
            assert!((top - (w.height - scene.foot)).abs() <= 0.5, "{name}: what fades is counted as covered: {top} {}", scene.foot);
            // The frame, painted over it, puts nothing there.
            let over = frame.scene(&FrameState::default(), Some(doc), &mut RoughMeasure);
            assert!(over.pieces.iter().all(|p| p.node != "frame.legend"), "{name}");
            assert_ne!(ground, Colour::default());
        });
    }
}

#[test]
fn what_has_focus_is_clear_of_the_keys_and_no_channel_is_cut_there() {
    for (name, doc) in LOOKS.iter().map(|look| (*look, document(named(look), &TV))).chain([("plain", plain())]) {
        staged(doc, &TV, |stage, _, w, _| {
            let mut view = View::default();
            for way in [1.0, -1.0] {
                // The nearest stop further on, down the page and up again.
                let mut from = f32::MIN;
                loop {
                    let scene = stage.scene(&view, &mut RoughMeasure);
                    let on = scene.stops.iter().enumerate().map(|(i, s)| (s.rect.y * way, i)).filter(|(y, _)| *y > from + 1.0);
                    let Some((y, stop)) = on.min_by(|a, b| a.0.total_cmp(&b.0)) else { break };
                    from = y;
                    view.page = scene.reveal(stop, &view, w);
                    let foot = view.page + w.height - scene.foot;
                    let at = scene.stops[stop].rect;
                    assert!(
                        at.bottom() <= foot + 0.5 && at.y >= view.page + w.insets[0] - 0.5 || view.page == 0.0,
                        "{name}: {at:?} over {foot}"
                    );
                    let cut = rows(&scene).into_iter().find(|r| r.y < foot - 0.5 && r.bottom() > foot + 0.5);
                    assert!(cut.is_none() || view.page + w.height >= stage.height - 0.5, "{name}: {cut:?} is cut at {foot}");
                }
            }
        });
    }
}

#[test]
fn the_day_under_the_clock_is_on_one_line_where_there_is_room() {
    let mut seen = 0;
    for look in LOOKS {
        drawn(named(look), &TV, |scene, _, doc| {
            let grid = doc.root.children.iter().find(|n| n.component == "TimeGrid").unwrap();
            let day = grid.props["day"].as_str().unwrap();
            if scene.access.iter().all(|a| a.part != "clock") {
                return;
            }
            let at = text_at(scene, day, 0.0).unwrap();
            let line = scene.pieces.iter().find_map(|p| match &p.paint {
                Paint::Text { style, .. } if p.rect == at => Some(style.line),
                _ => None,
            });
            assert_eq!(Some(at.h), line, "{look}");
            seen += 1;
        });
    }
    assert!(seen >= 5, "{seen}");
}

/// Every look says the same in its cells: the episode, what it is about only where that was asked for, never the time.
#[test]
fn every_look_has_the_same_words_and_descriptions_are_asked_for() {
    for look in LOOKS {
        let count = |more: Value, said: &str| {
            let mut props = json!({"look": look, "density": "large"});
            props.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let mut n = 0;
            drawn(props, &DESK, |s, _, _| {
                let is = |p: &&Piece<'_>| matches!(&p.paint, Paint::Text { text, .. } if text.to_lowercase().contains(said));
                n = s.pieces.iter().filter(is).count();
            });
            n
        };
        // The preview says each once.
        assert!(count(json!({}), "part two") > 3, "{look}: no episode names in the cells");
        assert_eq!(count(json!({}), "part two ·") + count(json!({}), "· part two"), 0, "{look}: more than the episode");
        assert_eq!(count(json!({}), "what it is about."), 1, "{look}: a description nobody asked for, or none in the preview");
        assert_eq!(count(json!({"previewDetails": "short"}), "what it is about."), 0, "{look}: short still says what it is about");
        assert!(
            count(json!({"descriptions": true, "episodeNames": false}), "what it is about.") > 3,
            "{look}: no descriptions in the cells"
        );
    }
}

/// How high a row is and how wide the channels' column is come from the size that was chosen, never from the look.
#[test]
fn rows_and_the_channel_column_are_the_same_in_every_look() {
    for (density, high) in [("compact", 48.0), ("normal", 60.0), ("large", 72.0)] {
        for look in LOOKS {
            let theme = tv_theme(json!({"name": look, "density": density}).as_object().unwrap(), &Theme::default());
            assert_eq!((theme.shape.rows[1], theme.shape.column[1]), (high, 232.0), "{look} {density}");
            for screen in [DESK, TV] {
                drawn(json!({"look": look, "density": density}), &screen, |scene, _, _| {
                    let (all, high) = (rows(scene), theme.shape.rows[usize::from(screen.form == "tv") + 1]);
                    // On a television whole rows share the room there is, and are never lower for it.
                    let (is, most) = (all[1].y - all[0].y, if screen.form == "tv" { high * 1.25 } else { high + 2.0 });
                    assert!((high - 2.0..=most).contains(&is), "{look} {density} {}: a row of {is}, not {high}", screen.form);
                    let is = |p: &&Piece<'_>| matches!(&p.paint, Paint::Text { text, .. } if text.eq_ignore_ascii_case("part two"));
                    let two = scene.pieces.iter().filter(is).count() > 2;
                    assert_eq!(two, density != "compact", "{look} {density} {}: only a compact row is one line", screen.form);
                });
            }
        }
    }
}
