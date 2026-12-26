// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One showing of the visualizer, with no window and no graphics card in it: which effect, the
//! colours, the clock, listening, when to draw and when to stop.
//!
//! [`Session::tick`] gives a [`Plan`] when a frame is due and `None` otherwise. There is nothing to
//! draw until every one of these holds ([`Phase`] says which doesn't):
//!
//! - it is on, and the notice about flashing has been read;
//! - the flash guard gave its proof ([`Session::set_guard`]): with no guard, no effect draws;
//! - it can be seen, and something plays. A pause lets the picture settle, slowly after
//!   [`QUIET_AFTER`] seconds, and stops it after [`STOP_AFTER`]. A stop stops it at once.

use crate::analysis::{Analyzer, AudioFrame, MIN_BEAT_GAP, MIN_BEAT_GAP_CALM};
use crate::budget::{Budget, Place, QUIET_AFTER, QUIET_FPS};
use crate::cycle::{Cycle, CycleItem, Motion, eligible};
use crate::guard::{GuardFault, LARGEST, Proved};
use crate::palettes::{PaletteDef, Palettes, accent_palette};
use crate::safety::GuardLimits;
use crate::settings::{Colour, OWN_EFFECT, Settings};
use crate::tap::{PatternTap, SampleTap, TapState, fill_mono_sides};
use crate::uniforms::Uniforms;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// How long one effect takes to give way to the next.
pub const TRANSITION_SECONDS: f64 = 1.5;
/// How long after a pause the picture is still drawn. Then the last one stays and nothing runs.
pub const STOP_AFTER: f64 = 10.0;
/// The most pixels along the longer side of a picture. Effects are soft, so a larger screen gets
/// this stretched.
pub const LONGEST: u32 = 1920;
/// The smallest side of a picture, so a tiny place never makes a texture of nothing.
pub const SMALLEST: u32 = 16;
/// The most effects someone can add.
pub const MOST_OWN: usize = 32;
/// Frames that come this far apart are too slow to watch, in seconds.
pub const TOO_SLOW: f64 = 0.2;
/// After this many of them in a row, an effect of someone's own is left out.
pub const TOO_SLOW_FRAMES: u32 = 20;

/// What there is to know of an effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectMeta {
    /// Its id.
    pub id: String,
    /// What a person reads.
    pub name: String,
    /// What it looks like.
    #[serde(default)]
    pub description: String,
    /// Gentle or lively.
    pub motion: Motion,
    /// How hard it works the graphics card, 1 to 3.
    pub cost: u8,
    /// It reads its own last picture.
    pub feedback: bool,
    /// Someone added it on this device.
    #[serde(default)]
    pub own: bool,
}

/// The module's data that a session needs. The shaders are the app's to keep.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Catalogue {
    /// The effects, in the order they are listed.
    pub effects: Vec<EffectMeta>,
    /// How many transitions there are.
    pub transitions: usize,
    /// The one that moves least, a plain fade: the only one calm mode uses.
    pub calm_transition: usize,
    /// The colour families; with none, a rainbow.
    pub palettes: Vec<PaletteDef>,
}

impl Catalogue {
    /// Reads `effects.json`, `transitions.json` and `palettes.json`.
    pub fn read(effects: &str, transitions: &str, palettes: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        struct Effects {
            format: u32,
            effects: Vec<EffectMeta>,
        }
        #[derive(Deserialize)]
        struct Transitions {
            format: u32,
            transitions: Vec<Transition>,
        }
        #[derive(Deserialize)]
        struct Transition {
            #[serde(default)]
            id: String,
        }
        #[derive(Deserialize)]
        struct Colours {
            format: u32,
            palettes: Vec<PaletteDef>,
        }
        let known = |file: &str, format: u32| match format {
            1 => Ok(()),
            n => Err(format!("{file} is format {n}, and only 1 is known")),
        };
        let mut list: Effects = serde_json::from_str(effects).map_err(|e| format!("effects.json: {e}"))?;
        known("effects.json", list.format)?;
        if list.effects.is_empty() {
            return Err("effects.json has no effects".into());
        }
        for e in &mut list.effects {
            e.own = false;
            e.cost = e.cost.clamp(1, 3);
        }
        let moves: Transitions = serde_json::from_str(transitions).map_err(|e| format!("transitions.json: {e}"))?;
        let colours: Colours = serde_json::from_str(palettes).map_err(|e| format!("palettes.json: {e}"))?;
        known("transitions.json", moves.format)?;
        known("palettes.json", colours.format)?;
        let calm_transition = moves.transitions.iter().position(|t| t.id == "fade").unwrap_or(0);
        Ok(Self { effects: list.effects, transitions: moves.transitions.len(), calm_transition, palettes: colours.palettes })
    }
}

/// Where the sound comes from.
#[derive(Debug, Clone, Default)]
pub enum Source {
    /// There is no player to listen to yet. A pattern moves.
    #[default]
    Waiting,
    /// The player writes into this tap.
    Tap(Arc<SampleTap>),
    /// The app hands the samples over with [`Session::give`] before each tick.
    Given,
    /// The sound can't be read here, so a pattern moves. This is why, for the screen.
    Pattern(String),
    /// A press is needed before the sound may be read. A pattern moves until then.
    NeedsPress,
}

/// Whether anything plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Playback {
    /// Nothing: the picture stops at once.
    #[default]
    Stopped,
    /// Paused: the picture settles, then stops.
    Paused,
    /// Playing.
    Playing,
}

/// Why nothing is drawn, or that something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// It is turned off.
    Off,
    /// The notice about flashing is waiting to be read.
    Notice,
    /// The flash guard hasn't given its proof yet.
    Checking,
    /// The flash guard doesn't work here, so nothing will be drawn.
    NoGuard,
    /// It can't be seen: another tab, a covered window, scrolled away.
    Hidden,
    /// Nothing plays.
    Still,
    /// It draws.
    Drawing,
}

#[derive(Debug)]
enum GuardState {
    Unproved,
    Proved,
    Failed(GuardFault),
}

/// An effect on its way out.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fading {
    /// Which effect (an index into the session's effects).
    pub effect: usize,
    /// Which transition.
    pub transition: usize,
    /// 0 is all of the old one, 1 all of the new.
    pub progress: f32,
    /// The seed it was shown with.
    pub seed: f32,
}

/// What to draw for one frame. Every picture made from it goes through the flash guard.
#[derive(Debug, Clone)]
pub struct Plan<'a> {
    /// For the effect shown now. The width and height are the app's to fill in.
    pub uniforms: Uniforms,
    /// Which effect (an index into the session's effects).
    pub effect: usize,
    /// Another effect still drawn and blended in, while the shown one takes over.
    pub fading: Option<Fading>,
    /// The `iAudio` texture: 512 wide, 68 rows, one byte each.
    pub audio: &'a [u8],
    /// The share of full size to draw at; see [`Session::picture_size`].
    pub scale: f64,
    /// The flash guard's limits.
    pub guard: GuardLimits,
    /// Seconds since the last frame, for the flash guard; 0 for a frame drawn again.
    pub dt: f32,
}

/// How a session starts.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Start {
    /// The device asks for less motion.
    pub device_calm: bool,
    /// The processor draws, or the machine is known to be too weak for effects of cost 3.
    pub software: bool,
    /// Where it shows.
    pub place: Place,
    /// Any number; it picks the order and the colours.
    pub seed: u64,
}

/// One showing of the visualizer.
#[derive(Debug)]
pub struct Session {
    effects: Vec<EffectMeta>,
    transitions: usize,
    calm_transition: usize,
    families: Vec<PaletteDef>,
    settings: Settings,
    device_calm: bool,
    software: bool,
    place: Place,
    accent: Option<String>,
    analyzer: Analyzer,
    palettes: Palettes,
    cycle: Cycle,
    budget: Budget,
    source: Source,
    pattern: PatternTap,
    left: Vec<f32>,
    right: Vec<f32>,
    rate: u32,
    guard: GuardState,
    on: bool,
    visible: bool,
    playback: Playback,
    paused_for: f64,
    uniforms: Uniforms,
    seed: u64,
    last: Option<f64>,
    time: f64,
    flow: f64,
    shown_for: f64,
    effect: usize,
    fading: Option<Fading>,
    transitions_used: usize,
    slow_frames: u32,
    failing: Option<String>,
    last_dt: f32,
    ticked: bool,
}

impl Session {
    /// A session over the module's effects. It draws nothing before [`Session::set_guard`].
    ///
    /// # Panics
    /// With a catalogue of no effects, which [`Catalogue::read`] never gives.
    pub fn new(catalogue: Catalogue, settings: Settings, start: &Start) -> Self {
        assert!(!catalogue.effects.is_empty(), "a visualizer needs an effect");
        let (left, right) = SampleTap::buffers();
        let mut s = Self {
            palettes: Palettes::seeded(catalogue.palettes.clone(), start.seed),
            cycle: Cycle::seeded(start.seed),
            budget: Budget::for_place(settings.scale, start.software, start.place),
            effects: catalogue.effects,
            transitions: catalogue.transitions,
            calm_transition: catalogue.calm_transition,
            families: catalogue.palettes,
            settings,
            device_calm: start.device_calm,
            software: start.software,
            place: start.place,
            accent: None,
            analyzer: Analyzer::new(),
            source: Source::Waiting,
            pattern: PatternTap::waiting_for_player(),
            left,
            right,
            rate: 48000,
            guard: GuardState::Unproved,
            on: true,
            visible: true,
            playback: Playback::Stopped,
            paused_for: 0.0,
            uniforms: Uniforms::default(),
            seed: start.seed,
            last: None,
            time: 0.0,
            flow: 0.0,
            shown_for: 0.0,
            effect: 0,
            fading: None,
            transitions_used: 0,
            slow_frames: 0,
            failing: None,
            last_dt: 0.0,
            ticked: false,
        };
        s.effect = s.first();
        s
    }

    // ---- what may draw

    /// Takes the flash guard's proof, or why there is none. A guard that failed can be proved again
    /// (a graphics card that came back), and one that worked can fail.
    pub fn set_guard(&mut self, proof: Result<Proved, GuardFault>) {
        self.guard = match proof {
            Ok(_) => GuardState::Proved,
            Err(why) => GuardState::Failed(why),
        };
        self.rest();
    }

    /// The graphics card went away: nothing draws until [`Session::set_guard`] again.
    pub fn lose_guard(&mut self) {
        // An effect of someone's own may be what upset the card: it isn't tried again this time.
        if self.ticked && self.effects[self.effect].own {
            self.failing = Some(self.effects[self.effect].id.clone());
        }
        self.guard = GuardState::Unproved;
        self.rest();
    }

    /// Why the flash guard doesn't work here.
    pub fn guard_fault(&self) -> Option<&GuardFault> {
        match &self.guard {
            GuardState::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Why nothing is drawn, or that something is.
    pub fn phase(&self) -> Phase {
        if !self.on {
            return Phase::Off;
        }
        if !self.settings.notice {
            return Phase::Notice;
        }
        match self.guard {
            GuardState::Failed(_) => return Phase::NoGuard,
            GuardState::Unproved => return Phase::Checking,
            GuardState::Proved => {}
        }
        if !self.visible {
            return Phase::Hidden;
        }
        match self.playback {
            Playback::Stopped => Phase::Still,
            Playback::Paused if self.paused_for >= STOP_AFTER || !self.ticked => Phase::Still,
            _ => Phase::Drawing,
        }
    }

    // Nothing was drawn for a while: the next frame starts the clock anew, and the tap costs nothing.
    fn rest(&mut self) {
        let drawing = self.phase() == Phase::Drawing;
        if !drawing {
            self.last = None;
        }
        if let Source::Tap(tap) = &self.source {
            tap.set_enabled(drawing);
        }
    }

    /// Turns it on or off.
    pub fn set_on(&mut self, on: bool) {
        self.on = on;
        self.rest();
    }

    /// Whether it is on.
    pub fn on(&self) -> bool {
        self.on
    }

    /// Whether it can be seen: false for a tab in the background, a minimised or covered window,
    /// a picture scrolled out of view.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.rest();
    }

    /// Follows the player.
    pub fn set_playback(&mut self, playback: Playback) {
        if self.playback == playback {
            return;
        }
        self.playback = playback;
        self.paused_for = 0.0;
        self.rest();
    }

    /// Whether anything plays.
    pub fn playback(&self) -> Playback {
        self.playback
    }

    // ---- listening

    /// Where the sound comes from now.
    pub fn listen(&mut self, source: Source) {
        if let Source::Tap(tap) = &self.source {
            tap.set_enabled(false);
        }
        self.pattern = match &source {
            Source::Pattern(why) => PatternTap::new(why.clone()),
            Source::NeedsPress => PatternTap::new("A press is needed before the sound can be followed."),
            _ => PatternTap::waiting_for_player(),
        };
        self.source = source;
        self.rest();
    }

    /// The newest samples, for [`Source::Given`]: the last [`crate::analysis::FFT_SIZE`] of each side.
    pub fn give(&mut self, left: &[f32], right: &[f32], rate: u32) {
        let keep = |to: &mut Vec<f32>, from: &[f32]| {
            to.clear();
            to.extend_from_slice(from);
        };
        keep(&mut self.left, left);
        keep(&mut self.right, right);
        self.rate = rate;
    }

    /// Whether the samples of [`Session::give`] are wanted for the next frame.
    pub fn wants_samples(&self) -> bool {
        matches!(self.source, Source::Given) && self.phase() == Phase::Drawing
    }

    /// The tap's state, for what the screen says.
    pub fn tap_state(&self) -> TapState {
        match self.source {
            _ if self.phase() != Phase::Drawing => TapState::Closed,
            Source::Tap(_) | Source::Given => TapState::Live,
            Source::NeedsPress => TapState::NeedsGesture,
            Source::Waiting | Source::Pattern(_) => TapState::Pattern,
        }
    }

    /// Where the sound comes from.
    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The last thing heard.
    pub fn heard(&self) -> &AudioFrame {
        self.analyzer.frame()
    }

    // ---- effects

    /// Every effect, the module's and someone's own.
    pub fn effects(&self) -> &[EffectMeta] {
        &self.effects
    }

    /// The effect shown now.
    pub fn effect(&self) -> &EffectMeta {
        &self.effects[self.effect]
    }

    /// Its place in [`Session::effects`].
    pub fn effect_index(&self) -> usize {
        self.effect
    }

    /// The effect on its way out, while there is one.
    pub fn fading(&self) -> Option<&Fading> {
        self.fading.as_ref()
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.effects.iter().position(|e| e.id == id)
    }

    fn running(&self) -> Vec<String> {
        let items: Vec<CycleItem> = self.effects.iter().map(|e| CycleItem { id: e.id.clone(), motion: e.motion, cost: e.cost }).collect();
        eligible(&items, &self.settings, self.calm(), self.budget.is_weak()).iter().map(|i| i.id.clone()).collect()
    }

    /// Whether someone may choose this one now: calm mode leaves out the lively ones.
    pub fn allowed(&self, effect: &EffectMeta) -> bool {
        !self.calm() || effect.motion == Motion::Gentle
    }

    // The effect to start on: the one set, if it is known and allowed, else the first in the running.
    fn first(&mut self) -> usize {
        let set = self.settings.effect.as_deref().and_then(|id| self.index_of(id)).filter(|i| self.allowed(&self.effects[*i]));
        let at = set.unwrap_or_else(|| {
            let ids = self.running();
            let id = self.cycle.next(&ids, self.settings.random);
            self.index_of(&id).unwrap_or(0)
        });
        self.cycle.select(&self.effects[at].id);
        at
    }

    fn change_to(&mut self, index: usize) -> bool {
        if index == self.effect || index >= self.effects.len() {
            return false;
        }
        self.cycle.select(&self.effects[index].id);
        // Nothing to fade from if nothing was drawn.
        self.fading = (self.transitions > 0 && self.ticked).then(|| Fading {
            effect: self.effect,
            transition: if self.calm() { self.calm_transition.min(self.transitions - 1) } else { self.transitions_used % self.transitions },
            progress: 0.0,
            seed: self.uniforms.seed,
        });
        self.transitions_used += 1;
        self.effect = index;
        self.slow_frames = 0;
        self.shown_for = 0.0;
        self.seed = self.seed.wrapping_add(1);
        true
    }

    /// Shows this effect. False if there is no such effect or it isn't [`Session::allowed`].
    pub fn select(&mut self, id: &str) -> bool {
        let Some(at) = self.index_of(id).filter(|i| self.allowed(&self.effects[*i])) else { return false };
        self.change_to(at);
        self.settings.effect = Some(id.to_owned());
        self.settings.own = self.effects[at].own;
        true
    }

    /// The next effect in the running, in order or at random as set. False if there is no other.
    #[allow(clippy::should_implement_trait)] // The next effect, not an iterator's.
    pub fn next(&mut self) -> bool {
        let ids = self.running();
        let id = self.cycle.next(&ids, self.settings.random);
        self.index_of(&id).is_some_and(|at| self.change_to(at))
    }

    /// The one before. False if there is no other.
    pub fn previous(&mut self) -> bool {
        let ids = self.running();
        let id = self.cycle.previous(&ids, self.settings.random);
        self.index_of(&id).is_some_and(|at| self.change_to(at))
    }

    /// Adds an effect of someone's own, once it has been checked
    /// ([`crate::effect_file::parse_effect`]) and tried. One of theirs with the same id is replaced;
    /// its place in [`Session::effects`] is given back.
    pub fn add_effect(&mut self, mut effect: EffectMeta) -> Result<usize, String> {
        effect.own = true;
        effect.cost = effect.cost.clamp(1, 3);
        if effect.id == OWN_EFFECT {
            return Err(format!("\"{OWN_EFFECT}\" can't be an effect's id. Give yours another."));
        }
        match self.index_of(&effect.id) {
            Some(at) if !self.effects[at].own => {
                Err(format!("There is already an effect called \"{}\". Give yours another id.", effect.id))
            }
            Some(at) => {
                self.effects[at] = effect;
                Ok(at)
            }
            None if self.effects.iter().filter(|e| e.own).count() >= MOST_OWN => {
                Err(format!("There are already {MOST_OWN} effects of your own. Take one away first."))
            }
            None => {
                self.effects.push(effect);
                Ok(self.effects.len() - 1)
            }
        }
    }

    /// Takes away an effect of someone's own, and what was kept of it. The places of those after
    /// it move down by one.
    pub fn remove_effect(&mut self, id: &str) -> bool {
        if self.drop_effect(id).is_none() {
            return false;
        }
        self.settings.favourites.retain(|f| f != id);
        if self.settings.effect.as_deref() == Some(id) {
            self.settings.effect = None;
            self.settings.own = false;
        }
        true
    }

    /// Leaves an effect of someone's own out of this showing; their file and their choices stay.
    /// The place it had, or `None` when there is no such effect.
    pub fn drop_effect(&mut self, id: &str) -> Option<usize> {
        let at = self.index_of(id).filter(|i| self.effects[*i].own)?;
        if self.effect == at {
            // Something else first, with no fade from what is going.
            if !self.next() || self.effect == at {
                let other = usize::from(at == 0);
                self.change_to(other);
            }
        }
        self.fading = None;
        self.effects.remove(at);
        if self.effect > at {
            self.effect -= 1;
        }
        Some(at)
    }

    /// The effect of someone's own that has to be left out: it drew far too slowly, or was
    /// showing when the graphics card went away. Said once.
    pub fn take_failing(&mut self) -> Option<String> {
        self.failing.take()
    }

    // ---- settings

    /// The settings now.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// New settings. With another effect set, that one is shown.
    pub fn set_settings(&mut self, settings: Settings) {
        let chosen = settings.effect.clone().filter(|e| Some(e) != self.settings.effect.as_ref());
        let rescale = settings.scale != self.settings.scale;
        let recolour = settings.colour != self.settings.colour;
        self.settings = settings;
        if rescale {
            self.rebudget();
        }
        if recolour {
            self.recolour();
        }
        if let Some(id) = chosen {
            self.select(&id);
        }
        self.keep_calm();
        self.rest();
    }

    /// Where it shows now.
    pub fn place(&self) -> Place {
        self.place
    }

    /// Moves it to another place.
    pub fn set_place(&mut self, place: Place) {
        if place != self.place {
            self.place = place;
            self.rebudget();
        }
    }

    fn rebudget(&mut self) {
        self.budget = Budget::for_place(self.settings.scale, self.software, self.place);
    }

    /// Whether calm mode applies.
    pub fn calm(&self) -> bool {
        self.settings.calm.resolve(self.device_calm)
    }

    /// The device's own wish for less motion changed.
    pub fn set_device_calm(&mut self, calm: bool) {
        self.device_calm = calm;
        self.keep_calm();
    }

    // Calm mode came on while a lively effect shows.
    fn keep_calm(&mut self) {
        if !self.allowed(&self.effects[self.effect]) {
            self.next();
        }
        // Nor does a lively one, or a moving transition, go on fading out. A plain fade calm mode
        // started itself goes on: this is asked at every change of the settings.
        let plain = self.calm_transition.min(self.transitions.saturating_sub(1));
        let moving = |f: &Fading| f.transition != plain || self.effects[f.effect].motion == Motion::Lively;
        if self.calm() && self.fading.as_ref().is_some_and(moving) {
            self.fading = None;
        }
    }

    /// The theme's accent as `#rrggbb`, for the colour choice "theme".
    pub fn set_accent(&mut self, accent: Option<&str>) {
        if self.accent.as_deref() != accent {
            self.accent = accent.map(str::to_owned);
            self.recolour();
        }
    }

    fn recolour(&mut self) {
        let theme = match (self.settings.colour, &self.accent) {
            (Colour::Theme, Some(hex)) => accent_palette(hex),
            _ => None,
        };
        self.palettes = Palettes::seeded(theme.map_or_else(|| self.families.clone(), |one| vec![one]), self.seed);
    }

    // ---- drawing

    /// Frames a second, measured.
    pub fn fps(&self) -> f64 {
        self.budget.fps
    }

    /// The share of full size it is drawn at now.
    pub fn scale(&self) -> f64 {
        self.budget.scale
    }

    /// The machine is struggling so much that costly effects are left out.
    pub fn weak(&self) -> bool {
        self.budget.is_weak()
    }

    /// The size to draw at in a place of this many pixels: at most [`LONGEST`] along the longer
    /// side, then the share the frame budget (or the Resolution setting) says.
    pub fn picture_size(&self, width: u32, height: u32) -> (u32, u32) {
        let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let k = (f64::from(LONGEST) / w.max(h)).min(1.0) * self.budget.scale;
        let side = |v: f64, most: u32| ((v * k).round() as u32).clamp(SMALLEST, most);
        (side(w, LARGEST.0), side(h, LARGEST.1))
    }

    /// When to come back for a frame, in seconds after the last; `None` when nothing needs drawing,
    /// so that nothing has to wake up.
    pub fn next_frame_in(&self) -> Option<f64> {
        (self.phase() == Phase::Drawing).then(|| {
            let gap = self.budget.frame_gap.max(1.0 / 120.0);
            if self.paused_for > QUIET_AFTER { gap.max(1.0 / QUIET_FPS) } else { gap }
        })
    }

    /// Takes the time (seconds, from any clock that only goes forward) and, if a frame is due,
    /// listens and says what to draw.
    pub fn tick(&mut self, now: f64) -> Option<Plan<'_>> {
        if self.phase() != Phase::Drawing {
            return None;
        }
        let since = self.last.map_or(f64::INFINITY, |last| now - last);
        if self.last.is_some() && !self.budget.frame_due(since, self.paused_for) {
            return None;
        }
        let dt = if since.is_finite() { since.clamp(0.001, 0.25) } else { 1.0 / 60.0 };
        self.last = Some(now);
        if self.playback == Playback::Paused {
            self.paused_for += if since.is_finite() { since.max(0.0) } else { dt };
            if self.paused_for >= STOP_AFTER {
                self.rest();
                return None;
            }
        }
        // Five frames a second on purpose says nothing about the machine.
        if self.paused_for <= QUIET_AFTER && since.is_finite() {
            self.budget.frame(dt);
        }
        let calm = self.calm();

        // Listen.
        self.analyzer.sensitivity = self.settings.sensitivity;
        self.analyzer.min_beat_gap = if calm { MIN_BEAT_GAP_CALM } else { MIN_BEAT_GAP };
        self.analyzer.history_rate = self.budget.history_rate();
        if self.playback == Playback::Paused {
            self.left.fill(0.0);
            self.right.fill(0.0);
        } else {
            match &self.source {
                Source::Tap(tap) => {
                    self.left.resize(crate::analysis::FFT_SIZE, 0.0);
                    self.right.resize(crate::analysis::FFT_SIZE, 0.0);
                    tap.read(&mut self.left, &mut self.right);
                    fill_mono_sides(&mut self.left, &mut self.right);
                    self.rate = tap.rate();
                }
                Source::Given => fill_mono_sides(&mut self.left, &mut self.right),
                Source::Waiting | Source::Pattern(_) | Source::NeedsPress => {
                    self.left.resize(crate::analysis::FFT_SIZE, 0.0);
                    self.right.resize(crate::analysis::FFT_SIZE, 0.0);
                    self.pattern.read(&mut self.left, &mut self.right);
                    self.rate = self.pattern.rate();
                }
            }
        }
        self.analyzer.process(&self.left, &self.right, self.rate, dt);
        let (level, beats) = (self.analyzer.frame().level, self.analyzer.frame().beat_count);

        // One of someone's own that this machine can't draw is left out. A quiet song is drawn
        // slowly on purpose, so only playing counts.
        if self.effects[self.effect].own && self.playback == Playback::Playing && since.is_finite() && since >= TOO_SLOW {
            self.slow_frames += 1;
            if self.slow_frames > TOO_SLOW_FRAMES {
                self.slow_frames = 0;
                self.failing = Some(self.effects[self.effect].id.clone());
            }
        } else {
            self.slow_frames = 0;
        }

        // Move on. Speed is how fast everything moves, never how fast the light may change.
        let speed = self.settings.speed * if calm { 0.5 } else { 1.0 };
        self.time += dt * speed;
        self.flow += dt * speed * (0.5 + 1.5 * level);
        self.palettes.step(dt, beats, calm);
        if self.playback == Playback::Playing {
            self.shown_for += dt;
            if self.settings.cycle_sec > 0 && self.shown_for >= f64::from(self.settings.cycle_sec) {
                self.next();
                self.shown_for = 0.0;
            }
        }
        if let Some(fading) = &mut self.fading {
            fading.progress += (dt / TRANSITION_SECONDS) as f32;
            if fading.progress >= 1.0 {
                self.fading = None;
            }
        }

        let mut uniforms = Uniforms {
            time: self.time as f32,
            flow: self.flow as f32,
            dt: dt as f32,
            intensity: (self.settings.intensity * if calm { 0.7 } else { 1.0 }) as f32,
            calm,
            seed: (self.seed % 1000) as f32 / 1000.0,
            ..Uniforms::default()
        };
        uniforms.set_audio(self.analyzer.frame());
        uniforms.set_palette(&self.palettes.out);
        self.uniforms = uniforms;
        self.last_dt = dt as f32;
        self.ticked = true;
        self.plan(self.last_dt)
    }

    /// The frame the last [`Session::tick`] made, again: a window may draw more often than it
    /// hears. No time has passed for it, so the flash guard lets nothing more through than it
    /// did: drawing a frame twice can't make it brighter. `None` when nothing may be drawn.
    pub fn latest(&self) -> Option<Plan<'_>> {
        self.plan(0.0)
    }

    fn plan(&self, dt: f32) -> Option<Plan<'_>> {
        (self.ticked && self.phase() == Phase::Drawing).then(|| Plan {
            uniforms: self.uniforms,
            effect: self.effect,
            fading: self.fading.clone(),
            audio: &self.analyzer.frame().texture,
            scale: self.budget.scale,
            guard: GuardLimits::for_calm(self.calm()),
            dt,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Source::Tap(tap) = &self.source {
            tap.set_enabled(false);
        }
    }
}
