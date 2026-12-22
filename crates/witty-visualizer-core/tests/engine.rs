//! tests/engine.test.mjs and qt cycleAndBudget / settingsSurviveBadValues, plus the new
//! history-rate request on the budget.
#![allow(missing_docs)]
mod common;
use common::lcg;
use serde_json::json;
use witty_visualizer_core::budget::*;
use witty_visualizer_core::cycle::*;
use witty_visualizer_core::palettes::*;
use witty_visualizer_core::rng::XorShift64;
use witty_visualizer_core::settings::*;

const IDS: [&str; 5] = ["a", "b", "c", "d", "e"];

#[test]
fn random_order_plays_everything_before_anything_comes_round_again_and_never_twice_running() {
    for rng_kind in 0..2 {
        let mut c = if rng_kind == 0 { Cycle::seeded(1) } else { Cycle::seeded(99) };
        let mut last: Option<String> = None;
        for _ in 0..40 {
            let mut seen = std::collections::HashSet::new();
            for _ in 0..IDS.len() - 1 {
                let n = c.next(&IDS, true);
                assert_ne!(Some(&n), last.as_ref());
                assert!(seen.insert(n.clone()));
                last = Some(n);
            }
        }
    }
    // A closure is a source too, as in the TypeScript test.
    let mut c = Cycle::new(lcg(1));
    let mut last = String::new();
    for _ in 0..50 {
        let n = c.next(&IDS, true);
        assert_ne!(n, last);
        last = n;
    }
}

#[test]
fn in_order_it_goes_round_and_previous_really_goes_back() {
    let mut c = Cycle::seeded(1);
    assert_eq!([c.next(&IDS, false), c.next(&IDS, false), c.next(&IDS, false)], ["a", "b", "c"]);
    assert_eq!(c.previous(&IDS, false), "b");
    let mut r = Cycle::seeded(1);
    let first = r.next(&IDS, true);
    let second = r.next(&IDS, true);
    assert_ne!(first, second);
    assert_eq!(r.previous(&IDS, true), first);
    assert_eq!(r.next(&IDS, true), second, "and forward again returns");
}

#[test]
fn a_list_that_shrinks_or_has_one_thing_in_it_is_fine() {
    let mut c = Cycle::seeded(1);
    assert_eq!(c.next(&["only"], true), "only");
    assert_eq!(c.next(&["only"], true), "only");
    assert_eq!(c.previous(&["only"], true), "only");
    assert_eq!(c.next(&[] as &[&str], true), "only");
}

#[test]
fn select_makes_previous_go_back_to_the_one_before() {
    let mut c = Cycle::seeded(3);
    c.next(&IDS, true);
    let was = c.current.clone().unwrap();
    let other = if was == "d" { "e" } else { "d" };
    c.select(other);
    assert_eq!(c.current.as_deref(), Some(other));
    assert_eq!(c.previous(&IDS, true), was);
}

// The desktop's cycleAndBudget: seed 5, three ids.
#[test]
fn the_desktop_cycle_check() {
    let mut c = Cycle::seeded(5);
    let ids = ["a", "b", "c"];
    let mut last = String::new();
    for _ in 0..30 {
        let n = c.next(&ids, true);
        assert_ne!(n, last);
        last = n;
    }
    let was = c.current.clone().unwrap();
    let n = c.next(&ids, true);
    assert_eq!(c.previous(&ids, true), was);
    assert_ne!(n, was);
}

fn items() -> Vec<CycleItem> {
    let item = |id: &str, motion, cost| CycleItem { id: id.into(), motion, cost };
    vec![
        item("gentle1", Motion::Gentle, 1),
        item("gentle2", Motion::Gentle, 3),
        item("lively1", Motion::Lively, 1),
        item("lively2", Motion::Lively, 2),
    ]
}

#[test]
fn calm_mode_favourites_and_a_weak_machine_each_narrow_the_running() {
    let items = items();
    let names = |l: Vec<&CycleItem>| l.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    let none: &[String] = &[];
    let lively2 = ["lively2".to_owned()];
    assert_eq!(names(eligible_by(&items, none, false, false, false)), ["gentle1", "gentle2", "lively1", "lively2"]);
    assert_eq!(names(eligible_by(&items, none, false, true, false)), ["gentle1", "gentle2"]);
    assert_eq!(names(eligible_by(&items, none, false, false, true)), ["gentle1", "lively1", "lively2"]);
    assert_eq!(names(eligible_by(&items, &lively2, true, false, false)), ["lively2"]);
    // A choice that leaves nothing isn't taken literally.
    assert_eq!(names(eligible_by(&items, &lively2, true, true, false)), ["gentle1", "gentle2"]);
    assert_eq!(eligible_by(&items, none, true, false, false).len(), 4);
    let s = Settings { favourites: lively2.to_vec(), favourites_only: true, ..Settings::default() };
    assert_eq!(names(eligible(&items, &s, false, false)), ["lively2"]);
}

#[test]
fn resolution_falls_under_load_frames_fall_only_when_that_is_not_enough_and_it_recovers() {
    let mut b = Budget::new(1.0, 0.25, 1.0);
    let mut changed = 0;
    for _ in 0..400 {
        if b.frame(1.0 / 15.0) {
            changed += 1;
        }
    }
    assert!(changed > 0);
    assert_eq!(b.scale, 0.25, "all the way down");
    assert_eq!(b.frame_gap, 1.0 / 30.0, "then fewer frames");
    assert!(b.is_weak());

    let mut up = Budget::new(0.5, 0.25, 1.0);
    for _ in 0..60 * 60 {
        up.frame(1.0 / 60.0);
    }
    assert_eq!(up.scale, 1.0, "back up on a fast machine");
    let mut fine = Budget::new(1.0, 0.25, 1.0);
    for _ in 0..60 * 30 {
        assert!(!fine.frame(1.0 / 60.0), "and left alone at full speed");
    }
}

#[test]
fn aiming_at_thirty_frames_a_second_on_purpose_is_not_taken_for_being_slow() {
    let mut b = Budget::new(0.33, 0.2, 1.0);
    b.frame_gap = 1.0 / 30.0;
    for _ in 0..30 * 90 {
        b.frame(1.0 / 30.0);
    }
    assert_eq!(b.scale, 1.0, "it can use more pixels when there is time");
    let mut held = Budget::new(0.33, 0.2, 1.0);
    held.frame_gap = 1.0 / 30.0;
    for _ in 0..400 {
        held.frame(1.0 / 20.0);
    }
    assert_eq!(held.scale, 0.2, "and fewer when there is not");
}

#[test]
fn it_stops_trying_for_more_pixels_when_they_keep_failing() {
    let mut b = Budget::new(0.5, 0.25, 1.0);
    let mut changes = 0;
    // A machine that manages 60 at this resolution and 40 at any more.
    let limit = b.scale;
    for _ in 0..60 * 300 {
        let dt = if b.scale > limit + 1e-6 { 1.0 / 40.0 } else { 1.0 / 60.0 };
        if b.frame(dt) {
            changes += 1;
        }
    }
    assert!(changes < 16, "changed resolution {changes} times in five minutes");
}

#[test]
fn a_chosen_resolution_stays_and_a_long_pause_is_not_taken_for_slowness() {
    let mut b = Budget::new(0.5, 0.5, 0.5);
    for _ in 0..200 {
        b.frame(1.0 / 15.0);
    }
    assert_eq!(b.scale, 0.5);
    let mut p = Budget::new(1.0, 0.25, 1.0);
    for _ in 0..100 {
        p.frame(1.0 / 60.0);
    }
    assert!(!p.frame(5.0));
    assert_eq!(p.scale, 1.0);
}

#[test]
fn places_software_and_a_chosen_scale_start_where_the_session_starts_them() {
    let b = Budget::for_place(0.0, false, Place::Panel);
    assert_eq!((b.scale, b.floor(), b.ceiling(), b.frame_gap), (1.0, 0.25, 1.0, 0.0));
    let b = Budget::for_place(0.0, true, Place::Panel);
    assert_eq!((b.scale, b.floor(), b.ceiling(), b.frame_gap), (0.33, 0.2, 1.0, 1.0 / 30.0));
    let b = Budget::for_place(0.0, false, Place::Mini);
    assert_eq!((b.scale, b.floor(), b.ceiling(), b.frame_gap), (1.0, 1.0, 1.0, 1.0 / 20.0));
    let b = Budget::for_place(0.5, true, Place::Mini);
    assert_eq!((b.scale, b.frame_gap), (1.0, 1.0 / 20.0));
    let b = Budget::for_place(0.75, false, Place::Panel);
    assert_eq!((b.scale, b.floor(), b.ceiling()), (0.75, 0.75, 0.75));
    for c in SCALE_CHOICES {
        assert!(Budget::for_place(c, false, Place::Panel).scale > 0.0);
    }
}

#[test]
fn a_still_song_is_drawn_at_five_frames_a_second() {
    let mut b = Budget::new(1.0, 0.25, 1.0);
    assert!(b.frame_due(1.0 / 60.0, 0.0));
    assert!(!b.frame_due(1.0 / 60.0, QUIET_AFTER + 1.0));
    assert!(b.frame_due(1.0 / QUIET_FPS, QUIET_AFTER + 1.0));
    b.frame_gap = 1.0 / 20.0;
    assert!(!b.frame_due(0.02, 0.0));
    assert!(b.frame_due(0.05, 0.0));
}

#[test]
fn a_weak_gpu_can_ask_for_the_history_to_update_less_often_before_dropping_frames() {
    let mut b = Budget::new(1.0, 0.25, 1.0);
    assert_eq!((b.history_divisor(), b.history_rate()), (1, 64.0));
    assert!(b.reduce_history());
    assert_eq!(b.history_rate(), 32.0);
    assert!(b.reduce_history());
    assert_eq!(b.history_rate(), 16.0);
    assert!(!b.reduce_history(), "there is a floor");
    assert_eq!(b.history_divisor(), MAX_HISTORY_DIVISOR);
    assert!(b.restore_history());
    assert!(!b.restore_history());
    assert_eq!(b.history_rate(), 64.0);
    // The request changes nothing about the resolution and frame rate.
    b.reduce_history();
    for _ in 0..60 * 30 {
        assert!(!b.frame(1.0 / 60.0));
    }
}

#[test]
fn settings_from_anywhere_are_made_safe() {
    let d = Settings::default();
    assert_eq!(serde_json::from_value::<Settings>(json!(null)).unwrap(), d);
    assert_eq!(serde_json::from_value::<Settings>(json!("x")).unwrap(), d);
    let s: Settings = serde_json::from_value(json!({
        "notice": "yes", "on": 1, "effect": "x".repeat(99), "random": "no", "cycleSec": 7,
        "favourites": ["a", 3, {}, "b"], "intensity": 90, "sensitivity": -4, "calm": "maybe", "scale": 0.2, "stats": true
    }))
    .unwrap();
    assert!(!s.notice, "only true counts as having read the notice");
    assert!(!s.on);
    assert_eq!(s.effect, None);
    assert!(s.random);
    assert_eq!(s.cycle_sec, 0);
    assert_eq!(s.favourites, ["a", "b"]);
    assert_eq!(s.intensity, 1.5);
    assert_eq!(s.sensitivity, 0.25);
    assert_eq!(s.calm, Calm::Device);
    assert_eq!(s.scale, 0.0);
    assert!(s.stats);
    let one = |v| serde_json::from_value::<Settings>(v).unwrap();
    assert_eq!(one(json!({ "favourites": vec!["a"; 500] })).favourites.len(), 64);
    assert_eq!(one(json!({ "favourites": ["x".repeat(41), "y".repeat(40)] })).favourites.len(), 1);
    assert!(!d.on, "off until someone turns it on");
    assert!(!d.notice, "and the notice comes first");
    assert_eq!(
        one(json!({ "intensity": 0.1, "speed": 0.1, "sensitivity": 9 })),
        Settings { intensity: 0.3, speed: 0.5, sensitivity: 2.0, ..d.clone() }
    );
    assert_eq!(one(json!({ "effect": "x".repeat(40) })).effect.as_deref(), Some(&*"x".repeat(40)));
    for c in CYCLE_CHOICES {
        assert_eq!(one(json!({ "cycleSec": c })).cycle_sec, c);
    }
    for c in SCALE_CHOICES {
        assert_eq!(one(json!({ "scale": c })).scale, c);
    }
}

// The desktop stores calm as -1, 0 or 1 and clamps any other number.
#[test]
fn the_desktop_stores_calm_as_a_number_and_clamps_it() {
    assert_eq!(
        [Calm::from_int(-1), Calm::from_int(0), Calm::from_int(1), Calm::from_int(9), Calm::from_int(-9)],
        [Calm::Device, Calm::Off, Calm::On, Calm::On, Calm::Device]
    );
    assert_eq!([Calm::Device.as_int(), Calm::Off.as_int(), Calm::On.as_int()], [-1, 0, 1]);
    let one = |v| serde_json::from_value::<Settings>(v).unwrap();
    assert_eq!(one(json!({ "calm": 1 })).calm, Calm::On);
    assert_eq!(one(json!({ "calm": 0 })).calm, Calm::Off);
    assert_eq!(one(json!({ "calm": 9 })).calm, Calm::On);
    assert!(Calm::Device.resolve(true) && !Calm::Device.resolve(false) && Calm::On.resolve(false) && !Calm::Off.resolve(true));
}

// settingsSurviveBadValues (desktop): bad values reset or clamp, and what is saved comes back.
#[test]
fn settings_survive_bad_values_and_a_round_trip() {
    let v: Settings = serde_json::from_value(
        json!({ "cycleSec": 7, "intensity": 90, "sensitivity": -4, "calm": 9, "scale": 0.2, "effect": "x".repeat(99) }),
    )
    .unwrap();
    assert!(!v.notice && !v.on);
    assert_eq!((v.cycle_sec, v.intensity, v.sensitivity, v.calm, v.scale), (0, 1.5, 0.25, Calm::On, 0.0));
    let saved = Settings {
        favourites: vec!["a".into()],
        effect: Some("rings".into()),
        calm: Calm::Off,
        cycle_sec: 30,
        scale: 0.75,
        colour: Colour::Theme,
        notice: true,
        ..Settings::default()
    };
    let text = serde_json::to_string(&saved).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(back, saved);
    assert_eq!(back.favourites, saved.favourites);
    assert_eq!(serde_json::to_value(Settings::default()).unwrap()["calm"], json!(null));
}

#[test]
fn the_module_settings_form_is_read_and_written_back_in_that_form() {
    let one = |v| serde_json::from_value::<Settings>(v).unwrap();
    let s = one(json!({
        "effect": "rings", "random": false, "cycleSec": "30", "calm": "on", "intensityPct": 120, "sensitivityPct": 50,
        "scale": "0.5", "stats": true, "favourites": ["rings"], "speedPct": 150, "colour": "theme"
    }));
    assert_eq!(
        (s.effect.as_deref(), s.random, s.cycle_sec, s.calm, s.intensity, s.sensitivity, s.scale, s.stats),
        (Some("rings"), false, 30, Calm::On, 1.2, 0.5, 0.5, true)
    );
    assert_eq!(one(json!({ "calm": "system" })).calm, Calm::Device);
    assert_eq!((s.speed, s.colour), (1.5, Colour::Theme));
    let values = serde_json::to_value(s.module_setting_values()).unwrap();
    assert_eq!(
        values,
        json!({ "effect": "rings", "random": false, "cycleSec": "30", "favouritesOnly": false, "calm": "on", "intensityPct": 120,
                "sensitivityPct": 50, "scale": "0.5", "stats": true, "speedPct": 150, "colour": "theme" })
    );
    assert_eq!((one(json!({ "speed": 9 })).speed, one(json!({ "colour": "album" })).colour), (2.0, Colour::Effect));
    // Merged back over the settings, the form gives the same settings.
    let mut merged = serde_json::to_value(&s).unwrap();
    merged.as_object_mut().unwrap().extend(values.as_object().unwrap().clone());
    assert_eq!(one(merged), s);
    assert_eq!(Settings::default().module_setting_values().effect, "skyline");
    assert_eq!(Settings::default().module_setting_values().calm, "system");
    assert_eq!(Settings::default().module_setting_values().scale, "0");
    // NaN-like and absurd values fall back.
    assert_eq!(one(json!({ "intensity": "high" })).intensity, 1.0);
}

#[test]
fn colours_move_with_the_beats_slowly_and_stay_in_range() {
    let list = vec![
        PaletteDef { id: "x".into(), a: [0.0; 3], b: [1.0; 3], c: [1.0; 3], d: [0.0; 3] },
        PaletteDef { id: "y".into(), a: [1.0; 3], b: [0.0; 3], c: [1.0; 3], d: [1.0; 3] },
    ];
    let mut p = Palettes::new(list.clone(), lcg(5));
    let start = p.out.a[0];
    p.step(1.0 / 60.0, 24, false);
    let first = p.out.a[0];
    assert!((first - start).abs() < 0.01, "a change begins gently");
    for _ in 0..300 {
        p.step(1.0 / 60.0, 24, false);
    }
    assert_ne!(p.out.a[0], start);
    // Calm waits longer: 24 beats is not enough, and the blend takes 6 seconds.
    let mut c = Palettes::seeded(list, 2);
    let start = c.out;
    c.step(1.0 / 60.0, 24, true);
    for _ in 0..300 {
        c.step(1.0 / 60.0, 24, true);
    }
    assert_eq!(c.out, start);
    // An empty list is a rainbow, not a panic.
    assert_eq!(Palettes::seeded(vec![], 1).out.a, [0.5; 3]);
}

#[test]
fn the_theme_accent_makes_a_colour_family_of_its_own() {
    let p = accent_palette("#7955ff").unwrap();
    assert!(p.a.iter().zip(&p.b).all(|(a, b)| *a > 0.0 && *a < 1.0 && a + b <= 1.01), "stays within the screen's colours");
    assert!(p.a[2] > p.a[1], "keeps the accent's hue");
    assert!(accent_palette("not a colour").is_none());
    assert!(accent_palette("  7955FF ").is_some());
    assert!(accent_palette("#7955f").is_none());
    assert!(accent_palette("#7955fg").is_none());
}

#[test]
fn the_seeded_source_gives_the_same_shuffle_every_time() {
    let run = |seed| {
        let mut c = Cycle::new(XorShift64::new(seed));
        (0..8).map(|_| c.next(&IDS, true)).collect::<Vec<_>>()
    };
    assert_eq!(run(4), run(4));
}
