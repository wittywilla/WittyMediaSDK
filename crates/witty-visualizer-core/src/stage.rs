// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The visualizer with its controls: what an app mounts in its player.
//!
//! An app hands over what happens ([`Stage::key`], [`Stage::act`], [`Stage::pointer`], the
//! player's state through [`Stage::session`]), draws what [`Stage::view`] says whenever
//! [`Stage::revision`] has changed, does what [`Stage::take_asks`] asks of it, and has its screen
//! reader say [`Stage::take_said`]. Which key does what, what is on the bar and where, when the
//! controls go away: all of that is decided here, once for every app.
//!
//! | key | does |
//! |---|---|
//! | left, right | the effect before and after; on the controls, moves between them |
//! | up, down, OK | reach the controls |
//! | Back, Escape | closes a sheet, else leaves the whole screen |
//! | P, N | the effect before and after |
//! | R, S, F | random order, favourite, whole screen |
//! | + and - | how strongly it reacts |
//! | V | off |
//!
//! While it is only a part of the player ([`Place::Panel`]) the arrows and letters stay the
//! player's own until the visualizer has the focus.

use crate::budget::{Place, SCALE_CHOICES};
use crate::cycle::CYCLE_CHOICES;
use crate::look::{self, Direction, Frame, Measure, View};
use crate::session::{EffectMeta, Phase, Plan, Session, Source};
use crate::settings::{Calm, Colour, MAX_FAVOURITES, Settings};
use crate::words::Words;
use serde::{Deserialize, Serialize};

/// How long the controls stay after the last press or movement.
pub const CONTROLS_FOR: f64 = 4.0;
/// How long they stay while one of them has the focus: someone with a remote may be reading.
pub const FOCUSED_CONTROLS_FOR: f64 = 12.0;

/// A setting someone can change in the settings sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Setting {
    /// Seconds between effects, one of [`CYCLE_CHOICES`].
    CycleSec,
    /// 1 or 0.
    Random,
    /// 1 or 0.
    FavouritesOnly,
    /// Percent, 30 to 150.
    Intensity,
    /// Percent, 50 to 200.
    Speed,
    /// Percent, 25 to 200.
    Sensitivity,
    /// 0 the effect's own, 1 the theme's accent.
    Colour,
    /// -1 as the device says, 0 off, 1 on.
    Calm,
    /// One of [`SCALE_CHOICES`].
    Scale,
    /// Shows with the full player, 1 or 0.
    On,
    /// The frame rate readout, 1 or 0.
    Stats,
}

impl Setting {
    /// The least, the most and one step, for those that slide.
    pub fn range(self) -> Option<(f64, f64, f64)> {
        match self {
            Self::Intensity => Some((30.0, 150.0, 5.0)),
            Self::Speed => Some((50.0, 200.0, 5.0)),
            Self::Sensitivity => Some((25.0, 200.0, 5.0)),
            _ => None,
        }
    }

    /// Its value in these settings.
    pub fn get(self, s: &Settings) -> f64 {
        let yes = |b: bool| f64::from(u8::from(b));
        match self {
            Self::CycleSec => f64::from(s.cycle_sec),
            Self::Random => yes(s.random),
            Self::FavouritesOnly => yes(s.favourites_only),
            Self::Intensity => (s.intensity * 100.0).round(),
            Self::Speed => (s.speed * 100.0).round(),
            Self::Sensitivity => (s.sensitivity * 100.0).round(),
            Self::Colour => yes(s.colour == Colour::Theme),
            Self::Calm => f64::from(s.calm.as_int()),
            Self::Scale => s.scale,
            Self::On => yes(s.on),
            Self::Stats => yes(s.stats),
        }
    }

    /// Puts a value in, made safe. One that isn't a choice changes nothing.
    pub fn set(self, s: &mut Settings, value: f64) {
        if !value.is_finite() {
            return;
        }
        let share = |v: f64| self.range().map_or(v, |(lo, hi, _)| v.clamp(lo, hi)) / 100.0;
        let yes = value != 0.0;
        match self {
            Self::CycleSec => {
                if let Some(c) = CYCLE_CHOICES.iter().find(|c| f64::from(**c) == value) {
                    s.cycle_sec = *c;
                }
            }
            Self::Random => s.random = yes,
            Self::FavouritesOnly => s.favourites_only = yes,
            Self::Intensity => s.intensity = share(value),
            Self::Speed => s.speed = share(value),
            Self::Sensitivity => s.sensitivity = share(value),
            Self::Colour => s.colour = if yes { Colour::Theme } else { Colour::Effect },
            Self::Calm => s.calm = Calm::from_int(value.round() as i64),
            Self::Scale => {
                if let Some(c) = SCALE_CHOICES.iter().find(|c| **c == value) {
                    s.scale = *c;
                }
            }
            Self::On => s.on = yes,
            Self::Stats => s.stats = yes,
        }
    }
}

/// What a control does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Command {
    /// The effect before.
    Previous,
    /// The effect after.
    Next,
    /// This effect.
    Select {
        /// Its id.
        id: String,
    },
    /// Marks an effect as a favourite, or no longer.
    Favourite {
        /// Its id; the one shown when there is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Changes a setting.
    Set {
        /// Which.
        setting: Setting,
        /// To what.
        value: f64,
    },
    /// A little stronger or weaker: percent to add.
    Strength {
        /// How much.
        by: f64,
    },
    /// Opens or closes the list of effects.
    Effects,
    /// Opens or closes the settings.
    Settings,
    /// Closes the sheet that is open.
    Close,
    /// To the whole screen, or back out of it.
    FullScreen,
    /// Turns the visualizer off.
    Off,
    /// The notice was read: show it.
    Accept {
        /// In calm mode.
        calm: bool,
    },
    /// A press that lets the sound be read.
    AllowSound,
    /// Chooses an effect file to add.
    AddEffect,
    /// Takes away an effect of someone's own; it takes two presses.
    RemoveEffect {
        /// Its id.
        id: String,
    },
    /// Shows the controls.
    Controls,
}

/// What only the app can do.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
pub enum Ask {
    /// Keep these settings.
    Save {
        /// All of them.
        settings: Settings,
    },
    /// Move the picture to another place, then call [`Stage::set_place`].
    Place {
        /// Where.
        place: Place,
    },
    /// It was turned off: take it away.
    Closed,
    /// Start whatever needs a press before the sound can be read, then [`Session::listen`] again.
    AllowSound,
    /// Let someone choose a file, check and try it, then [`Stage::effect_added`] or
    /// [`Stage::effect_refused`].
    PickEffect,
    /// Throw away this effect's program but keep its file: it couldn't be drawn this time.
    DropEffect {
        /// Its id.
        id: String,
        /// The place it had in [`Session::effects`]; those after it have moved down by one.
        index: usize,
    },
    /// Forget this effect's file and program.
    ForgetEffect {
        /// Its id.
        id: String,
        /// The place it had in [`Session::effects`]; those after it have moved down by one.
        index: usize,
    },
}

/// A key press, whatever it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Key {
    /// An arrow.
    Left,
    /// An arrow.
    Right,
    /// An arrow.
    Up,
    /// An arrow.
    Down,
    /// Enter, OK or Select.
    Ok,
    /// The space bar: presses what has the focus, and is the player's otherwise.
    Space,
    /// Back or Escape.
    Back,
    /// A letter or a sign.
    Char(char),
}

impl Key {
    /// A key by the name browsers (and most toolkits) give it: `ArrowLeft`, `Enter`, `Escape`,
    /// `GoBack`, `v`.
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "ArrowLeft" | "Left" => Self::Left,
            "ArrowRight" | "Right" => Self::Right,
            "ArrowUp" | "Up" => Self::Up,
            "ArrowDown" | "Down" => Self::Down,
            "Enter" | "Select" | "Accept" => Self::Ok,
            " " | "Space" | "Spacebar" => Self::Space,
            "Escape" | "GoBack" | "BrowserBack" | "XF86Back" => Self::Back,
            _ => {
                let mut c = name.chars();
                match (c.next(), c.next()) {
                    (Some(one), None) => Self::Char(one.to_ascii_lowercase()),
                    _ => return None,
                }
            }
        })
    }

    /// A game controller's button, by its number in the standard layout.
    pub fn pad(button: u32) -> Option<Self> {
        Some(match button {
            0 => Self::Ok,        // A, cross
            1 => Self::Back,      // B, circle
            2 => Self::Char('s'), // X, square: favourite
            3 => Self::Char('r'), // Y, triangle: random order
            4 => Self::Char('p'), // the left shoulder
            5 => Self::Char('n'), // the right shoulder
            9 => Self::Char('f'), // Start, Options: whole screen
            12 => Self::Up,
            13 => Self::Down,
            14 => Self::Left,
            15 => Self::Right,
            _ => return None,
        })
    }
}

/// The sheet over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sheet {
    /// The list of effects.
    Effects,
    /// The settings.
    Settings,
}

/// What this app can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Can {
    /// Show it on the whole screen.
    pub full_screen: bool,
    /// Add effects of someone's own.
    pub own_effects: bool,
    /// List the keyboard's keys under the settings: not on a television or a phone.
    pub keys: bool,
}

impl Default for Can {
    fn default() -> Self {
        Self { full_screen: true, own_effects: false, keys: true }
    }
}

/// What the renderer says of the last picture, for the readout.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Drawn {
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// What draws: `WebGL 2`, `Metal`, `Vulkan`.
    pub renderer: String,
}

/// The visualizer and its controls.
#[derive(Debug)]
pub struct Stage {
    session: Session,
    frame: Frame,
    can: Can,
    drawn: Drawn,
    sheet: Option<Sheet>,
    scroll: f32,
    focus: Option<String>,
    now: f64,
    shown_at: f64,
    showing: bool,
    removing: Option<String>,
    refused: Option<Words>,
    save: bool,
    asks: Vec<Ask>,
    said: Vec<Words>,
    revision: u64,
    seen: (Phase, usize, i64),
}

impl Stage {
    /// The controls over a session.
    pub fn new(session: Session, can: Can) -> Self {
        let seen = (session.phase(), session.effect_index(), 0);
        Self {
            session,
            frame: Frame::default(),
            can,
            drawn: Drawn::default(),
            sheet: None,
            scroll: 0.0,
            focus: None,
            now: 0.0,
            shown_at: 0.0,
            showing: true,
            removing: None,
            refused: None,
            save: false,
            asks: vec![],
            said: vec![],
            revision: 1,
            seen,
        }
    }

    /// What is showing.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// What is showing, to change: the player's state, the sound, the guard. Counts as a change of
    /// the controls.
    pub fn session_mut(&mut self) -> &mut Session {
        self.revision += 1;
        &mut self.session
    }

    /// Goes up whenever [`Stage::view`] may have changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What this app can do.
    pub fn can(&self) -> Can {
        self.can
    }

    /// The sheet that is open.
    pub fn sheet(&self) -> Option<Sheet> {
        self.sheet
    }

    /// The key of the control with the focus, if one has it; the picture has it otherwise.
    pub fn focus(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    /// What was said of the last file someone tried to add.
    pub fn refused(&self) -> Option<&Words> {
        self.refused.as_ref()
    }

    /// The effect that is one press from being taken away.
    pub fn removing(&self) -> Option<&str> {
        self.removing.as_deref()
    }

    /// What the renderer said last.
    pub fn drawn(&self) -> &Drawn {
        &self.drawn
    }

    /// Whether the controls show.
    pub fn controls(&self) -> bool {
        self.showing
    }

    /// How far the open sheet is scrolled, for an app that scrolls it by this.
    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    /// The place it is drawn in changed.
    pub fn set_frame(&mut self, frame: Frame) {
        if frame != self.frame {
            self.frame = frame;
            self.revision += 1;
        }
    }

    /// The place it is drawn in.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The app moved the picture to another place.
    pub fn set_place(&mut self, place: Place, now: f64) {
        if place != self.session.place() {
            self.session.set_place(place);
            self.sheet = None;
            self.focus = None;
            self.show(now);
        }
    }

    /// What the renderer drew.
    pub fn set_drawn(&mut self, drawn: Drawn) {
        if drawn != self.drawn {
            self.drawn = drawn;
            if self.session.settings().stats {
                self.revision += 1;
            }
        }
    }

    /// Settings that were changed somewhere else, such as on the settings page.
    pub fn set_settings(&mut self, settings: Settings) {
        self.session.set_settings(settings);
        self.revision += 1;
    }

    /// Hides the controls when it is time, and sees what changed by itself. Call it on every frame
    /// (before [`Stage::draw`]) with the same clock.
    pub fn tick(&mut self, now: f64) {
        self.now = now;
        self.leave_out(now);
        let keep = self.sheet.is_some() || self.session.phase() != Phase::Drawing;
        let stay = if self.focus.is_some() { FOCUSED_CONTROLS_FOR } else { CONTROLS_FOR };
        let showing = keep || now - self.shown_at < stay;
        if showing != self.showing {
            self.showing = showing;
            self.revision += 1;
            if !showing {
                self.focus = None;
            }
        }
        let fps = if self.session.settings().stats { self.session.fps().round() as i64 } else { 0 };
        let seen = (self.session.phase(), self.session.effect_index(), fps);
        if seen != self.seen {
            if seen.0 != self.seen.0 {
                self.shown_at = now;
                self.showing = true;
            }
            self.seen = seen;
            self.revision += 1;
        }
    }

    // An effect of someone's own that can't be drawn here.
    fn leave_out(&mut self, now: f64) {
        let Some(id) = self.session.take_failing() else { return };
        let Some(name) = self.session.effects().iter().find(|e| e.id == id).map(|e| e.name.clone()) else { return };
        let Some(index) = self.session.drop_effect(&id) else { return };
        self.asks.push(Ask::DropEffect { id, index });
        self.effect_refused(Words::new("{name} couldn't be drawn on this device, so it was left out.").with("name", name), now);
    }

    /// [`Session::give`], which changes nothing about the controls.
    pub fn give(&mut self, left: &[f32], right: &[f32], rate: u32) {
        self.session.give(left, right, rate);
    }

    /// [`Session::tick`], which changes nothing about the controls that [`Stage::tick`] doesn't see.
    pub fn draw(&mut self, now: f64) -> Option<Plan<'_>> {
        self.session.tick(now)
    }

    fn show(&mut self, now: f64) {
        self.now = now;
        self.shown_at = now;
        self.showing = true;
        self.revision += 1;
    }

    /// The pointer moved or a finger touched the picture. Shows the controls.
    pub fn pointer(&mut self, now: f64) {
        self.shown_at = now;
        self.now = now;
        if !self.showing {
            self.show(now);
        }
    }

    /// A control got the focus (`None`: the picture did), by a click, a Tab or a screen reader.
    pub fn focused(&mut self, key: Option<&str>, now: f64) {
        if self.focus.as_deref() != key {
            self.focus = key.map(str::to_owned);
            self.show(now);
        }
    }

    /// Scrolls the open sheet by this much, for an app that has no scrolling of its own.
    pub fn scroll_by(&mut self, by: f32, measure: &Measure<'_>) {
        if let Some(sheet) = self.view(measure).sheet {
            self.scroll = (self.scroll + by).clamp(0.0, (sheet.content - sheet.body.h).max(0.0));
            self.revision += 1;
        }
    }

    /// The controls, to draw. `measure` says how wide words are ([`look::estimate`] will do).
    pub fn view(&self, measure: &Measure<'_>) -> View {
        look::view(self, measure)
    }

    /// Takes a key. `within` is whether the visualizer (or one of its controls) has the focus.
    /// False if it isn't the visualizer's, and then it is the player's.
    pub fn key(&mut self, key: Key, within: bool, now: f64, measure: &Measure<'_>) -> bool {
        let phase = self.session.phase();
        if phase == Phase::Off {
            return false;
        }
        let modal = self.sheet.is_some() || matches!(phase, Phase::Notice | Phase::NoGuard);
        let full = self.session.place() == Place::Full;
        if !(modal || full || within) {
            if key == Key::Char('v') {
                self.act(&Command::Off, now);
                return true;
            }
            return false;
        }
        match key {
            Key::Back if self.sheet.is_some() => self.act(&Command::Close, now),
            Key::Back if modal => self.act(&Command::Off, now),
            Key::Back if full => self.act(&Command::FullScreen, now),
            Key::Back if self.focus.is_some() => self.focused(None, now),
            Key::Back => return false,
            Key::Char('v') => self.act(&Command::Off, now),
            Key::Char(_) if modal => return false,
            Key::Char(c) => {
                let command = match c {
                    'p' => Command::Previous,
                    'n' => Command::Next,
                    'r' => Command::Set { setting: Setting::Random, value: f64::from(u8::from(!self.session.settings().random)) },
                    's' => Command::Favourite { id: None },
                    'f' if self.can.full_screen => Command::FullScreen,
                    '+' | '=' => Command::Strength { by: 10.0 },
                    '-' | '_' => Command::Strength { by: -10.0 },
                    _ => return false,
                };
                self.act(&command, now);
            }
            Key::Ok | Key::Space => {
                let view = self.view(measure);
                match self.focus.as_deref().and_then(|k| view.node(k)).filter(|n| !n.disabled).and_then(|n| n.command.clone()) {
                    Some(command) => self.act(&command, now),
                    None if key == Key::Space && !modal => return false,
                    None => self.reach(&view, now),
                }
            }
            Key::Left | Key::Right | Key::Up | Key::Down => self.arrow(key, modal, now, measure),
        }
        true
    }

    fn reach(&mut self, view: &View, now: f64) {
        self.focus = view.first().map(str::to_owned);
        self.show(now);
    }

    fn arrow(&mut self, key: Key, modal: bool, now: f64, measure: &Measure<'_>) {
        // Shown first, so that there are controls to go to.
        self.show(now);
        let view = self.view(measure);
        let to = match key {
            Key::Left => Direction::Left,
            Key::Right => Direction::Right,
            Key::Up => Direction::Up,
            _ => Direction::Down,
        };
        let sideways = matches!(to, Direction::Left | Direction::Right);
        let Some(node) = self.focus.as_deref().and_then(|k| view.node(k)) else {
            match to {
                Direction::Left if !modal => self.act(&Command::Previous, now),
                Direction::Right if !modal => self.act(&Command::Next, now),
                _ => self.reach(&view, now),
            }
            return;
        };
        if let (true, Some(range), Some(Command::Set { setting, .. })) = (sideways, &node.range, &node.command) {
            let more = (to == Direction::Right) != self.frame.rtl;
            let value = range.now + if more { range.step } else { -range.step };
            let setting = *setting;
            self.act(&Command::Set { setting, value }, now);
            return;
        }
        match view.toward(&node.key, to) {
            Some(next) => {
                self.scroll = view.scroll_to(next, self.scroll);
                self.focus = Some(next.to_owned());
            }
            // Up from the bar gives the arrows back to the effects.
            None if to == Direction::Up && !modal => self.focus = None,
            None => {}
        }
    }

    fn say(&mut self, words: Words) {
        self.said.push(words);
    }

    fn change(&mut self, change: impl FnOnce(&mut Settings)) {
        let mut s = self.session.settings().clone();
        change(&mut s);
        self.session.set_settings(s);
        self.save = true;
    }

    fn remember_effect(&mut self) {
        let id = self.session.effect().id.clone();
        self.change(|s| s.effect = Some(id));
        let name = Words::new("Effect: {name}").with("name", &self.session.effect().name);
        self.say(name);
    }

    /// Does what a control says.
    pub fn act(&mut self, command: &Command, now: f64) {
        self.show(now);
        if !matches!(command, Command::RemoveEffect { .. }) {
            self.removing = None;
        }
        match command {
            Command::Previous | Command::Next => {
                let moved = if *command == Command::Next { self.session.next() } else { self.session.previous() };
                if moved {
                    self.remember_effect();
                }
            }
            Command::Select { id } => {
                if self.session.select(id) {
                    self.remember_effect();
                }
            }
            Command::Favourite { id } => self.favourite(id.clone()),
            Command::Set { setting, value } => {
                self.change(|s| setting.set(s, *value));
                if *setting == Setting::Random {
                    self.say(if *value != 0.0 { "Random order on" } else { "Random order off" }.into());
                }
            }
            Command::Strength { by } => {
                self.change(|s| Setting::Intensity.set(s, Setting::Intensity.get(s) + by));
                let n = Setting::Intensity.get(self.session.settings());
                self.say(Words::new("Strength {percent}%").with("percent", n));
            }
            Command::Effects => self.open(Sheet::Effects),
            Command::Settings => self.open(Sheet::Settings),
            Command::Close => {
                if let Some(sheet) = self.sheet.take() {
                    self.focus = Some(look::opener(sheet).into());
                }
                self.refused = None;
            }
            Command::FullScreen => {
                let place = if self.session.place() == Place::Full { Place::Panel } else { Place::Full };
                if place == Place::Panel || self.can.full_screen {
                    self.asks.push(Ask::Place { place });
                }
            }
            Command::Off => {
                self.sheet = None;
                self.focus = None;
                self.session.set_on(false);
                self.asks.push(Ask::Closed);
                self.say("Visualizer off".into());
            }
            Command::Accept { calm } => {
                self.change(|s| {
                    s.notice = true;
                    if *calm {
                        s.calm = Calm::On;
                    }
                });
                self.focus = None;
            }
            Command::AllowSound => {
                if matches!(self.session.source(), Source::NeedsPress) {
                    self.asks.push(Ask::AllowSound);
                }
            }
            Command::AddEffect => {
                self.refused = None;
                if self.can.own_effects {
                    self.asks.push(Ask::PickEffect);
                }
            }
            Command::RemoveEffect { id } => self.remove(id),
            Command::Controls => {}
        }
    }

    fn open(&mut self, sheet: Sheet) {
        self.refused = None;
        self.scroll = 0.0;
        if self.sheet == Some(sheet) {
            self.sheet = None;
            self.focus = Some(look::opener(sheet).into());
        } else {
            self.sheet = Some(sheet);
            self.focus = Some(match sheet {
                Sheet::Effects => look::effect_key(&self.session.effect().id),
                Sheet::Settings => look::CLOSE.into(),
            });
        }
    }

    fn favourite(&mut self, id: Option<String>) {
        let id = id.unwrap_or_else(|| self.session.effect().id.clone());
        let Some(name) = self.session.effects().iter().find(|e| e.id == id).map(|e| e.name.clone()) else { return };
        let had = self.session.settings().favourites.contains(&id);
        if !had && self.session.settings().favourites.len() >= MAX_FAVOURITES {
            self.say(Words::new("There can be {count} favourites at most").with("count", MAX_FAVOURITES));
            return;
        }
        self.change(|s| {
            s.favourites.retain(|f| *f != id);
            if !had {
                s.favourites.push(id);
            }
        });
        let words = if had { "{name} is no longer a favourite" } else { "{name} is a favourite" };
        self.say(Words::new(words).with("name", name));
    }

    fn remove(&mut self, id: &str) {
        let Some(index) = self.session.effects().iter().position(|e| e.id == id && e.own) else { return };
        if self.removing.as_deref() != Some(id) {
            self.removing = Some(id.to_owned());
            self.say("Press again to remove it".into());
            return;
        }
        self.removing = None;
        if self.session.remove_effect(id) {
            self.save = true;
            self.focus = Some(look::effect_key(&self.session.effect().id));
            self.asks.push(Ask::ForgetEffect { id: id.to_owned(), index });
            self.say("Removed".into());
        }
    }

    /// An effect of someone's own passed its checks and its try: it joins the others. With `show`
    /// it is shown at once; without, it was one kept from before.
    pub fn effect_added(&mut self, effect: EffectMeta, show: bool, now: f64) -> Result<usize, Words> {
        let (id, name) = (effect.id.clone(), effect.name.clone());
        match self.session.add_effect(effect) {
            Ok(at) => {
                self.revision += 1;
                if show {
                    self.refused = None;
                    self.say(Words::new("{name} was added").with("name", name));
                    self.act(&Command::Select { id }, now);
                }
                Ok(at)
            }
            Err(why) => {
                let why = Words::new(why);
                self.effect_refused(why.clone(), now);
                Err(why)
            }
        }
    }

    /// The file someone chose can't be used. This is why.
    pub fn effect_refused(&mut self, why: Words, now: f64) {
        self.say(why.clone());
        self.refused = Some(why);
        self.show(now);
    }

    /// What the app has to do, since the last time.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        let mut asks = std::mem::take(&mut self.asks);
        if std::mem::take(&mut self.save) {
            asks.push(Ask::Save { settings: self.session.settings().clone() });
        }
        asks
    }

    /// What a screen reader should say, politely, since the last time.
    pub fn take_said(&mut self) -> Vec<Words> {
        std::mem::take(&mut self.said)
    }
}
