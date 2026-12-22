//! What the visualizer decides, with no window and no graphics card in it: listening, which effect, the colours, the
//! frame budget. Nothing here does anything until [`Session::set_playing`] says there is sound, and a session that isn't
//! playing is only a few numbers: its tap is off, its timer is none and it has nothing to draw.

use std::sync::Arc;

use witty_visualizer_core::analysis::{Analyzer, AudioFrame, MIN_BEAT_GAP, MIN_BEAT_GAP_CALM};
use witty_visualizer_core::budget::{Budget, Place};
use witty_visualizer_core::cycle::{Cycle, CycleItem, eligible};
use witty_visualizer_core::palettes::{Palettes, accent_palette};
use witty_visualizer_core::safety::GuardLimits;
use witty_visualizer_core::settings::{Colour, Settings};
use witty_visualizer_core::tap::{PatternTap, SampleTap, TapState, fill_mono_sides};
use witty_visualizer_core::uniforms::Uniforms;

use crate::data::Pack;

/// How long one effect takes to give way to the next.
pub const TRANSITION_SECONDS: f64 = 1.5;

/// Where the sound comes from, as far as the person needs to be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hearing {
    /// The player hands the sound over.
    Live,
    /// It can't be read here, so a made-up pattern moves instead. This is why.
    Pattern(String),
}

/// An effect on its way out.
#[derive(Clone, Debug, PartialEq)]
pub struct Fading {
    pub effect: usize,
    pub transition: usize,
    /// 0 is all of the old one, 1 all of the new.
    pub progress: f32,
    pub seed: f32,
}

/// What to draw for one frame.
pub struct Plan<'a> {
    /// For the effect shown now.
    pub uniforms: Uniforms,
    /// Which effect (an index into [`Pack::effects`]).
    pub effect: usize,
    /// Another effect still drawn and blended in, while the shown one takes over.
    pub fading: Option<Fading>,
    /// The `iAudio` texture: 512 wide, 68 rows, one byte each.
    pub audio: &'a [u8],
    /// The share of full size to draw at.
    pub scale: f64,
    /// The flash guard's limits. The guard is always on.
    pub guard: GuardLimits,
    pub dt: f32,
}

/// One showing of the visualizer.
pub struct Session {
    pack: Arc<Pack>,
    items: Vec<CycleItem>,
    settings: Settings,
    device_calm: bool,
    software: bool,
    accent: Option<String>,
    analyzer: Analyzer,
    palettes: Palettes,
    cycle: Cycle,
    budget: Budget,
    tap: Arc<SampleTap>,
    /// Whether the player writes into the tap at all.
    fed: bool,
    pattern: PatternTap,
    left: Vec<f32>,
    right: Vec<f32>,
    uniforms: Uniforms,
    seed: u64,
    playing: bool,
    last: Option<f64>,
    time: f64,
    flow: f64,
    shown_for: f64,
    effect: usize,
    fading: Option<Fading>,
    transitions_used: usize,
    silent: AudioFrame,
    last_dt: f32,
    ticked: bool,
}

impl Session {
    /// `software` is for a machine that draws with the processor, or one too weak for the effects' cost 3.
    pub fn new(pack: Arc<Pack>, settings: Settings, device_calm: bool, software: bool, seed: u64) -> Self {
        let items = pack.items();
        let (left, right) = SampleTap::buffers();
        let mut session = Self {
            palettes: Palettes::seeded(pack.palettes.clone(), seed),
            cycle: Cycle::seeded(seed),
            budget: Budget::for_place(settings.scale, software, Place::Panel),
            tap: Arc::new(SampleTap::new()),
            fed: false,
            pattern: PatternTap::new("The player can't share its sound, so this is a pattern."),
            analyzer: Analyzer::new(),
            pack,
            items,
            settings,
            device_calm,
            software,
            accent: None,
            left,
            right,
            uniforms: Uniforms::default(),
            seed,
            playing: false,
            last: None,
            time: 0.0,
            flow: 0.0,
            shown_for: 0.0,
            effect: 0,
            fading: None,
            transitions_used: 0,
            silent: AudioFrame::new(),
            last_dt: 0.0,
            ticked: false,
        };
        session.effect = session.first();
        session
    }

    fn calm(&self) -> bool {
        self.settings.calm.resolve(self.device_calm)
    }

    fn eligible_ids(&self) -> Vec<String> {
        eligible(&self.items, &self.settings, self.calm(), self.budget.is_weak()).iter().map(|i| i.id.clone()).collect()
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.pack.effects.iter().position(|effect| effect.id == id)
    }

    /// The effect to start on: the one set, if there is one that is known, else the first in the running.
    fn first(&mut self) -> usize {
        let pinned = self.settings.effect.as_deref().and_then(|id| self.index_of(id));
        let chosen = pinned.unwrap_or_else(|| {
            let ids = self.eligible_ids();
            let id = self.cycle.next(&ids, self.settings.random);
            self.index_of(&id).unwrap_or(0)
        });
        self.cycle.select(&self.pack.effects[chosen].id);
        chosen
    }

    /// The tap the player writes the sound into. It costs the player one atomic read while the session isn't playing.
    pub fn tap(&self) -> Arc<SampleTap> {
        self.tap.clone()
    }

    /// Says whether the player writes into [`Session::tap`]. A player that can't never will, so a pattern moves
    /// instead and says so.
    pub fn set_fed(&mut self, fed: bool, why_not: &str) {
        self.fed = fed;
        if !fed {
            self.pattern = PatternTap::new(why_not);
        }
    }

    pub fn hearing(&self) -> Hearing {
        if self.fed { Hearing::Live } else { Hearing::Pattern(self.pattern.why().to_owned()) }
    }

    /// The tap's own state, for what the screen says.
    pub fn tap_state(&self) -> TapState {
        if !self.playing {
            TapState::Closed
        } else if self.fed {
            TapState::Live
        } else {
            self.pattern.state()
        }
    }

    /// Starts and stops all work. Stopping turns the tap off, forgets the clock, and leaves nothing to wake for.
    pub fn set_playing(&mut self, playing: bool) {
        if self.playing == playing {
            return;
        }
        self.playing = playing;
        self.tap.set_enabled(playing);
        self.last = None;
        self.ticked = false;
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// New settings, as the person changed them. A pinned effect is shown at once.
    pub fn set_settings(&mut self, settings: Settings) {
        let pinned = settings.effect.clone().filter(|_| settings.cycle_sec == 0);
        self.budget = Budget::for_place(settings.scale, self.software, Place::Panel);
        self.settings = settings;
        if let Some(index) = pinned.and_then(|id| self.index_of(&id)).filter(|index| *index != self.effect) {
            self.change_to(index);
        }
        self.recolour();
    }

    /// The theme's accent, as `#rrggbb`, for the colour choice "theme".
    pub fn set_accent(&mut self, accent: Option<String>) {
        self.accent = accent;
        self.recolour();
    }

    fn recolour(&mut self) {
        let theme = match (self.settings.colour, &self.accent) {
            (Colour::Theme, Some(hex)) => accent_palette(hex),
            _ => None,
        };
        let list = theme.map_or_else(|| self.pack.palettes.clone(), |one| vec![one]);
        self.palettes = Palettes::seeded(list, self.seed);
    }

    /// Whether the machine is struggling so much that costly effects are left out.
    pub fn weak(&self) -> bool {
        self.budget.is_weak()
    }

    pub fn fps(&self) -> f64 {
        self.budget.fps
    }

    pub fn effect(&self) -> &str {
        &self.pack.effects[self.effect].id
    }

    pub fn fading(&self) -> Option<&Fading> {
        self.fading.as_ref()
    }

    /// Moves to another effect, blending from the one shown.
    fn change_to(&mut self, index: usize) {
        if index == self.effect {
            return;
        }
        self.cycle.select(&self.pack.effects[index].id);
        if let Some(transition) =
            (!self.pack.transitions.is_empty()).then(|| self.transitions_used % self.pack.transitions.len())
        {
            self.transitions_used += 1;
            self.fading = Some(Fading { effect: self.effect, transition, progress: 0.0, seed: self.uniforms.seed });
        }
        self.effect = index;
        self.shown_for = 0.0;
        self.seed += 1;
    }

    /// The next effect in the running, in the order or at random as set.
    pub fn next(&mut self) {
        let ids = self.eligible_ids();
        let id = self.cycle.next(&ids, self.settings.random);
        if let Some(index) = self.index_of(&id) {
            self.change_to(index);
        }
    }

    /// The one before.
    pub fn previous(&mut self) {
        let ids = self.eligible_ids();
        let id = self.cycle.previous(&ids, self.settings.random);
        if let Some(index) = self.index_of(&id) {
            self.change_to(index);
        }
    }

    /// When to draw next, in seconds after the last frame; `None` when nothing needs drawing (not playing).
    pub fn next_frame_in(&self) -> Option<f64> {
        self.playing.then(|| self.budget.frame_gap.max(1.0 / 120.0))
    }

    /// Takes the time (seconds, from any clock that only goes forward) and, if a frame is due, listens and says what to
    /// draw. `None` when it isn't playing or when the frame rate is being held down: it does no work then.
    pub fn tick(&mut self, now: f64) -> Option<Plan<'_>> {
        if !self.playing {
            return None;
        }
        let since = self.last.map_or(f64::INFINITY, |last| now - last);
        if self.last.is_some() && !self.budget.frame_due(since, 0.0) {
            return None;
        }
        let dt = if since.is_finite() { since.clamp(0.001, 0.25) } else { 1.0 / 60.0 };
        self.last = Some(now);
        self.budget.frame(dt);
        let calm = self.calm();

        // Listen.
        self.analyzer.sensitivity = self.settings.sensitivity;
        self.analyzer.min_beat_gap = if calm { MIN_BEAT_GAP_CALM } else { MIN_BEAT_GAP };
        self.analyzer.history_rate = self.budget.history_rate();
        let rate = if self.fed {
            self.tap.read(&mut self.left, &mut self.right);
            fill_mono_sides(&mut self.left, &mut self.right);
            self.tap.rate()
        } else {
            self.pattern.read(&mut self.left, &mut self.right);
            self.pattern.rate()
        };
        self.analyzer.process(&self.left, &self.right, rate, dt);
        let heard = self.analyzer.frame();

        // Move on.
        let speed = self.settings.speed * if calm { 0.5 } else { 1.0 };
        self.time += dt * speed;
        self.flow += dt * speed * (0.5 + 1.5 * heard.level);
        self.shown_for += dt;
        self.palettes.step(dt, heard.beat_count, calm);
        if self.settings.cycle_sec > 0 && self.shown_for >= f64::from(self.settings.cycle_sec) {
            self.next();
        }
        if let Some(fading) = &mut self.fading {
            fading.progress += (dt / TRANSITION_SECONDS) as f32;
            if fading.progress >= 1.0 {
                self.fading = None;
            }
        }

        let heard = self.analyzer.frame();
        let mut uniforms = Uniforms {
            time: self.time as f32,
            flow: self.flow as f32,
            dt: dt as f32,
            intensity: (self.settings.intensity * if calm { 0.7 } else { 1.0 }) as f32,
            calm,
            seed: (self.seed % 1000) as f32 / 1000.0,
            ..Uniforms::default()
        };
        uniforms.set_audio(heard);
        uniforms.set_palette(&self.palettes.out);
        self.uniforms = uniforms;
        self.last_dt = dt as f32;
        self.ticked = true;
        self.latest()
    }

    /// What to draw for the frame the last [`Session::tick`] made, again: the window may draw more than once for a
    /// frame that was heard once. `None` before the first frame, and after the session stops playing.
    pub fn latest(&self) -> Option<Plan<'_>> {
        (self.ticked && self.playing).then(|| Plan {
            uniforms: self.uniforms,
            effect: self.effect,
            fading: self.fading.clone(),
            audio: &self.analyzer.frame().texture,
            scale: self.budget.scale,
            guard: GuardLimits::for_calm(self.calm()),
            dt: self.last_dt,
        })
    }

    /// The module's files this session runs.
    pub fn pack(&self) -> Arc<Pack> {
        self.pack.clone()
    }

    /// The last thing heard, for drawing the plain bars.
    pub fn heard(&self) -> &AudioFrame {
        if self.last.is_some() { self.analyzer.frame() } else { &self.silent }
    }
}
