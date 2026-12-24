// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What draws and what doesn't, and what the controls do.

use witty_visualizer_core::budget::Place;
use witty_visualizer_core::cycle::Motion;
use witty_visualizer_core::effect_file::parse_effect;
use witty_visualizer_core::guard::{GuardFault, PROOF_SIZE, Proof, Proved};
use witty_visualizer_core::look::{Area, Frame, Role, View, estimate};
use witty_visualizer_core::safety::{FlashGuard, GUARD, flash_metric_of_light, shown_without_pure_red};
use witty_visualizer_core::session::{Catalogue, EffectMeta, MOST_OWN, Phase, Playback, STOP_AFTER, Session, Source, Start};
use witty_visualizer_core::settings::{Calm, Settings};
use witty_visualizer_core::stage::{Ask, CONTROLS_FOR, Can, Command, Key, Setting, Sheet, Stage};

fn proved() -> Proved {
    // The left and the right half of a picture are each the same all over.
    let half = PROOF_SIZE.0 as usize * 2;
    let mut sums = [FlashGuard::new(GUARD), FlashGuard::new(GUARD)];
    let mut proof = Proof::new();
    while let Some(mut p) = proof.picture() {
        for (side, sums) in sums.iter_mut().enumerate() {
            let mut light = [0.0; 3];
            for px in p.chunks_exact(half).skip(side).step_by(2).flat_map(|row| row.chunks_exact(4)) {
                for c in 0..3 {
                    light[c] += (f64::from(px[c]) / 255.0).powf(2.2);
                }
            }
            let pixels = (p.len() / 8) as f64;
            let by = sums.step(flash_metric_of_light(light.map(|v| v / pixels)), 1.0 / 30.0).powf(1.0 / 2.2);
            for px in p.chunks_exact_mut(half).skip(side).step_by(2).flat_map(|row| row.chunks_exact_mut(4)) {
                let held = [px[0], px[1], px[2]].map(|v| (f64::from(v) * by).round() as u8);
                px[..3].copy_from_slice(&shown_without_pure_red(held));
            }
        }
        proof.shown(&p).unwrap();
    }
    proof.finish().unwrap()
}

fn effect(id: &str, motion: Motion) -> EffectMeta {
    EffectMeta { id: id.into(), name: id.to_uppercase(), description: "It moves.".into(), motion, cost: 1, feedback: false, own: false }
}

fn read() -> Settings {
    Settings { notice: true, on: true, random: false, effect: Some("a".into()), ..Settings::default() }
}

fn stage(settings: Settings, place: Place) -> Stage {
    let catalogue = Catalogue {
        effects: vec![effect("a", Motion::Gentle), effect("b", Motion::Lively), effect("c", Motion::Gentle)],
        transitions: 2,
        calm_transition: 1,
        palettes: vec![],
    };
    let session = Session::new(catalogue, settings, &Start { place, seed: 7, ..Start::default() });
    let mut s = Stage::new(session, Can { own_effects: true, ..Can::default() });
    s.session_mut().set_playback(Playback::Playing);
    s
}

fn drawing(place: Place) -> Stage {
    let mut s = stage(read(), place);
    s.session_mut().set_guard(Ok(proved()));
    s
}

fn view(s: &Stage) -> View {
    s.view(&estimate)
}

#[test]
fn nothing_is_drawn_without_the_guards_proof() {
    let mut s = stage(read(), Place::Panel);
    assert_eq!(s.session().phase(), Phase::Checking);
    assert!(s.draw(1.0).is_none());
    s.session_mut().set_guard(Err(GuardFault("no".into())));
    assert_eq!(s.session().phase(), Phase::NoGuard);
    assert!(s.draw(2.0).is_none());
    assert!(view(&s).node("previous").is_none(), "the card stands alone");
    s.session_mut().set_guard(Ok(proved()));
    assert!(s.draw(3.0).is_some());
    s.session_mut().lose_guard();
    assert!(s.draw(4.0).is_none());
    assert!(s.session().next_frame_in().is_none());
}

#[test]
fn nothing_is_drawn_before_the_notice_was_read_while_off_hidden_or_stopped() {
    let mut s = stage(Settings { notice: false, ..read() }, Place::Panel);
    s.session_mut().set_guard(Ok(proved()));
    assert_eq!(s.session().phase(), Phase::Notice);
    assert!(s.draw(1.0).is_none());
    s.act(&Command::Accept { calm: true }, 1.0);
    assert_eq!(s.session().settings().calm, Calm::On);
    assert!(s.draw(2.0).is_some());
    assert!(matches!(s.take_asks().as_slice(), [Ask::Save { settings }] if settings.notice));

    s.session_mut().set_visible(false);
    assert!(s.draw(3.0).is_none());
    s.session_mut().set_visible(true);
    assert!(s.draw(4.0).is_some());
    s.session_mut().set_playback(Playback::Stopped);
    assert!(s.draw(5.0).is_none());
    s.session_mut().set_playback(Playback::Playing);
    s.act(&Command::Off, 6.0);
    assert!(s.draw(6.0).is_none());
    assert!(s.take_asks().contains(&Ask::Closed));
}

#[test]
fn a_paused_song_settles_and_stops() {
    let mut s = drawing(Place::Panel);
    let mut t = 0.0;
    while t < 1.0 {
        s.draw(t);
        t += 1.0 / 60.0;
    }
    s.session_mut().set_playback(Playback::Paused);
    let end = t + STOP_AFTER + 1.0;
    let mut frames = 0;
    while t < end {
        frames += u32::from(s.draw(t).is_some());
        t += 1.0 / 60.0;
    }
    assert!(frames > 30 && frames < 260, "{frames}");
    assert_eq!(s.session().phase(), Phase::Still);
}

#[test]
fn calm_mode_leaves_out_the_lively() {
    let mut s = drawing(Place::Panel);
    s.act(&Command::Set { setting: Setting::Calm, value: 1.0 }, 0.0);
    s.act(&Command::Select { id: "b".into() }, 0.0);
    assert_eq!(s.session().effect().id, "a");
    s.act(&Command::Next, 0.0);
    assert_eq!(s.session().effect().id, "c");
    s.act(&Command::Effects, 0.0);
    assert!(view(&s).node("effect/b").unwrap().disabled);
}

#[test]
fn keys_are_the_players_until_the_visualizer_has_the_focus() {
    let mut s = drawing(Place::Panel);
    for k in [Key::Left, Key::Right, Key::Space, Key::Back, Key::Char('s'), Key::Char('f')] {
        assert!(!s.key(k, false, 0.0, &estimate), "{k:?}");
    }
    assert!(s.key(Key::Char('n'), true, 0.0, &estimate));
    assert_eq!(s.session().effect().id, "b");
    assert!(!s.key(Key::Space, true, 0.0, &estimate), "space plays and pauses");
    assert!(s.key(Key::Char('v'), false, 0.0, &estimate));
    assert_eq!(s.session().phase(), Phase::Off);
    assert!(!s.key(Key::Char('v'), false, 0.0, &estimate));
}

#[test]
fn a_remote_reaches_every_control_and_gets_back() {
    let mut s = drawing(Place::Full);
    s.key(Key::Right, false, 0.0, &estimate);
    assert_eq!(s.session().effect().id, "b", "with no control focused the arrows change the effect");
    s.key(Key::Down, false, 0.0, &estimate);
    assert_eq!(s.focus(), Some("effects"));
    let mut seen = vec![];
    for _ in 0..12 {
        s.key(Key::Right, false, 0.0, &estimate);
        seen.push(s.focus().unwrap().to_owned());
    }
    assert_eq!(seen.last().unwrap(), "off");
    for k in ["next", "random", "favourite", "settings", "full"] {
        assert!(seen.iter().any(|s| s == k), "{k} in {seen:?}");
    }
    s.key(Key::Up, false, 0.0, &estimate);
    assert_eq!(s.focus(), None);

    s.act(&Command::Settings, 1.0);
    // Down goes through all of the sheet, and what it reaches is in sight.
    let mut last = String::new();
    for _ in 0..80 {
        s.key(Key::Down, false, 1.0, &estimate);
        let now = s.focus().unwrap().to_owned();
        let v = view(&s);
        let n = v.node(&now).unwrap();
        assert!(v.on_screen(n, s.scroll()).is_some(), "{now} is out of sight");
        last = now;
    }
    assert_eq!(last, "addEffect");
    s.key(Key::Back, false, 1.0, &estimate);
    assert_eq!((s.sheet(), s.focus()), (None, Some("settings")));
    s.key(Key::Back, false, 1.0, &estimate);
    assert!(s.take_asks().contains(&Ask::Place { place: Place::Panel }));
}

#[test]
fn arrows_move_a_slider_and_stop_at_its_ends() {
    let mut s = drawing(Place::Full);
    s.act(&Command::Settings, 0.0);
    s.focused(Some("intensity"), 0.0);
    for _ in 0..40 {
        s.key(Key::Right, true, 0.0, &estimate);
    }
    assert_eq!(s.session().settings().intensity, 1.5);
    assert_eq!(view(&s).node("intensity").unwrap().range.unwrap().now, 150.0);
}

#[test]
fn the_controls_go_away_and_come_back() {
    let mut s = drawing(Place::Panel);
    s.tick(0.0);
    s.pointer(0.0);
    s.tick(CONTROLS_FOR - 0.1);
    assert!(s.controls());
    s.tick(CONTROLS_FOR + 0.1);
    assert!(!s.controls());
    assert!(view(&s).node("next").is_some(), "a screen reader still finds them");
    s.pointer(CONTROLS_FOR + 0.2);
    assert!(s.controls());
    s.act(&Command::Effects, 5.0);
    s.tick(500.0);
    assert!(s.controls(), "not while a sheet is open");
}

#[test]
fn every_control_has_a_name_a_size_and_a_place_of_its_own() {
    for (width, height) in [(320.0, 480.0), (390.0, 700.0), (640.0, 360.0), (1280.0, 720.0), (3840.0, 2160.0)] {
        for (rtl, sheet) in [(false, None), (false, Some(Sheet::Effects)), (true, Some(Sheet::Settings)), (true, Some(Sheet::Effects))] {
            let mut s = drawing(Place::Panel);
            s.set_frame(Frame { width, height, rtl, ..Frame::default() });
            match sheet {
                Some(Sheet::Effects) => s.act(&Command::Effects, 0.0),
                Some(Sheet::Settings) => s.act(&Command::Settings, 0.0),
                None => {}
            }
            let v = view(&s);
            let mut keys: Vec<&str> = v.nodes.iter().map(|n| n.key.as_str()).collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), v.nodes.len());
            for n in v.nodes.iter().filter(|n| n.command.is_some()) {
                assert!(!n.label.is_empty() && n.role != Role::None, "{}", n.key);
                assert!(n.rect.w >= 44.0 && n.rect.h >= 44.0, "{} is {:?} at {width}", n.key, n.rect);
                let (w, h) = match (n.area, &v.sheet) {
                    (Area::Body, Some(s)) => (s.body.w, s.content),
                    _ => (width, height),
                };
                let r = n.rect;
                assert!(r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= w + 0.5 && r.y + r.h <= h + 0.5, "{} at {r:?} in {w} x {h}", n.key);
            }
        }
    }
}

#[test]
fn a_press_finds_what_is_drawn_on_top() {
    let mut s = drawing(Place::Panel);
    let v = view(&s);
    let r = v.node("next").unwrap().rect;
    assert_eq!(v.at(r.x + 5.0, r.y + 5.0, 0.0).unwrap().key, "next");
    s.act(&Command::Effects, 0.0);
    let v = view(&s);
    let (heart, body) = (v.node("favourite/a").unwrap().rect, v.sheet.as_ref().unwrap().body);
    assert_eq!(v.at(heart.x + body.x + 9.0, heart.y + body.y + 9.0, 0.0).unwrap().key, "favourite/a");
}

const OWN: &str = "/*wittyvisualizer\n{\"format\": 1, \"id\": \"mine\", \"name\": \"Mine\", \"motion\": \"gentle\", \"cost\": 1}\n*/\nvec3 effect(vec2 uv) { return vec3(uv, bass()); }\n";

#[test]
fn what_happens_to_a_pure_red_is_said_where_an_effect_is_added() {
    let mut s = drawing(Place::Full);
    s.act(&Command::Effects, 0.0);
    let v = view(&s);
    let (add, red) = (v.node("addEffect").unwrap(), v.node("aboutRed").unwrap());
    assert!(red.label.text().contains("raspberry red"), "{}", red.label.text());
    assert!(red.rect.y >= add.rect.y + add.rect.h, "it stands under the button");
}

#[test]
fn an_own_effect_joins_is_kept_apart_and_takes_two_presses_to_remove() {
    let mut s = drawing(Place::Full);
    let meta = parse_effect(OWN, false).unwrap().meta();
    assert!(meta.own);
    assert_eq!(s.effect_added(meta.clone(), true, 0.0), Ok(3));
    assert_eq!(s.session().effect().id, "mine");
    assert_eq!(s.effect_added(meta.clone(), false, 0.0), Ok(3), "the same id again replaces it");
    // It can't take the place of one of the module's.
    assert!(s.effect_added(EffectMeta { id: "a".into(), ..meta.clone() }, true, 0.0).is_err());
    assert!(s.refused().is_some());

    s.act(&Command::Favourite { id: None }, 0.0);
    s.take_asks();
    let remove = Command::RemoveEffect { id: "mine".into() };
    s.act(&remove, 0.0);
    assert!(s.take_asks().is_empty(), "one press removes nothing");
    s.act(&Command::Next, 0.0);
    s.act(&remove, 0.0);
    assert!(!s.take_asks().iter().any(|a| matches!(a, Ask::ForgetEffect { .. })), "something else in between starts over");
    s.act(&remove, 0.0);
    let asks = s.take_asks();
    assert!(asks.contains(&Ask::ForgetEffect { id: "mine".into(), index: 3 }));
    assert!(asks.iter().any(|a| matches!(a, Ask::Save { settings } if settings.favourites.is_empty())));
    // Nobody removes the module's own.
    let module = Command::RemoveEffect { id: "a".into() };
    s.act(&module, 0.0);
    s.act(&module, 0.0);
    assert_eq!(s.session().effects().len(), 3);

    for i in 0..MOST_OWN {
        assert!(s.effect_added(EffectMeta { id: format!("own-{i}"), ..meta.clone() }, false, 0.0).is_ok());
    }
    assert!(s.effect_added(EffectMeta { id: "more".into(), ..meta }, false, 0.0).is_err());
}

#[test]
fn it_says_when_a_press_is_needed_and_why_a_pattern_moves() {
    let mut s = drawing(Place::Panel);
    s.session_mut().listen(Source::NeedsPress);
    assert_eq!(view(&s).node("hearing").unwrap().command, Some(Command::AllowSound));
    s.act(&Command::AllowSound, 0.0);
    assert_eq!(s.take_asks(), vec![Ask::AllowSound]);
    s.session_mut().listen(Source::Pattern("It is somewhere else.".into()));
    assert!(view(&s).node("hearing").unwrap().label.text().contains("somewhere else"));
    s.session_mut().listen(Source::Given);
    assert!(view(&s).node("hearing").is_none());
}

#[test]
fn a_thumbnail_is_one_button() {
    let s = drawing(Place::Mini);
    let v = view(&s);
    assert_eq!(v.nodes.iter().filter(|n| n.command.is_some()).count(), 1);
}

fn own(id: &str) -> EffectMeta {
    EffectMeta { own: true, ..effect(id, Motion::Gentle) }
}

#[test]
fn an_effect_of_ones_own_is_kept_where_the_settings_page_can_take_it() {
    let mut s = drawing(Place::Panel);
    s.effect_added(own("mine"), true, 1.0).unwrap();
    let kept = s.session().settings().clone();
    assert_eq!(kept.module_setting_values().effect, "own");
    assert_eq!(kept.player_values().own_effect.as_deref(), Some("mine"));
    // And read back from the two parts an app keeps.
    let mut both = serde_json::to_value(kept.module_setting_values()).unwrap();
    for (k, v) in serde_json::to_value(kept.player_values()).unwrap().as_object().unwrap() {
        both[k] = v.clone();
    }
    let read: Settings = serde_json::from_value(both.clone()).unwrap();
    assert_eq!((read.effect.as_deref(), read.own, read.notice), (Some("mine"), true, true));
    // One chosen on the settings page wins over the old one of their own.
    both["effect"] = "c".into();
    let read: Settings = serde_json::from_value(both).unwrap();
    assert_eq!((read.effect.as_deref(), read.own), (Some("c"), false));
    s.act(&Command::Select { id: "a".into() }, 2.0);
    assert_eq!(s.session().settings().player_values().own_effect, None);
    assert!(s.effect_added(own("own"), true, 3.0).is_err());
}

#[test]
fn a_frame_drawn_again_gives_the_guard_no_time() {
    let mut s = drawing(Place::Panel);
    assert!(s.draw(1.0).unwrap().dt > 0.0);
    assert_eq!(s.session().latest().unwrap().dt, 0.0);
}

#[test]
fn calm_mode_only_fades_and_stops_a_change_that_is_under_way() {
    let mut s = drawing(Place::Panel);
    s.draw(1.0);
    s.act(&Command::Next, 1.1);
    assert_eq!(s.session().fading().unwrap().transition, 0);
    s.act(&Command::Set { setting: Setting::Calm, value: 1.0 }, 1.2);
    assert!(s.session().fading().is_none());
    s.act(&Command::Next, 1.3);
    assert_eq!(s.session().fading().unwrap().transition, 1);
}

#[test]
fn one_of_ones_own_that_draws_far_too_slowly_is_left_out_and_not_forgotten() {
    let mut s = drawing(Place::Panel);
    s.effect_added(own("mine"), true, 0.5).unwrap();
    s.take_asks();
    let mut now = 1.0;
    for _ in 0..40 {
        s.tick(now);
        s.draw(now);
        now += 0.25;
    }
    let asks = s.take_asks();
    assert!(asks.iter().any(|a| matches!(a, Ask::DropEffect { id, index: 3 } if id == "mine")), "{asks:?}");
    assert!(!asks.iter().any(|a| matches!(a, Ask::ForgetEffect { .. })));
    assert_eq!(s.session().effects().len(), 3);
    assert_eq!(s.session().settings().effect.as_deref(), Some("mine"));
}

#[test]
fn the_notice_starts_on_not_now() {
    let s = stage(Settings::default(), Place::Panel);
    assert_eq!(view(&s).first(), Some("decline"));
}
