// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! [`witty_visualizer_core`] for a browser. WittyVisualizer's `web` package draws with it: this
//! says what to draw, and which controls, exactly as it says it to the native client.
//!
//! What a frame needs goes over as bytes; everything else is JSON text, in the forms the core's
//! types serialise to. Times are seconds, from any clock that only goes forward.

use js_sys::{Float32Array, Function, Uint8Array};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use witty_visualizer_core::budget::Place;
use witty_visualizer_core::effect_file::{parse_effect, validate_module_shader};
use witty_visualizer_core::guard::{self, GuardFault, Language, Programs, Proof};
use witty_visualizer_core::look::estimate;
use witty_visualizer_core::session::{Catalogue, EffectMeta, Playback, Session, Source, Start};
use witty_visualizer_core::settings::{Settings, module_setting_values};
use witty_visualizer_core::stage::{Command, Key, Stage};
use witty_visualizer_core::uniforms::Uniforms;
use witty_visualizer_core::words::Words;

fn error(what: &str, e: impl std::fmt::Display) -> JsError {
    JsError::new(&format!("{what}: {e}"))
}

fn read<T: for<'de> Deserialize<'de>>(what: &str, text: &str) -> Result<T, JsError> {
    serde_json::from_str(text).map_err(|e| error(what, e))
}

fn json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Reads and checks an effect file someone chose: `{info, source, meta}`, or an error that says
/// what is wrong with it. It still has to be tried before it is added.
#[wasm_bindgen(js_name = checkEffect)]
pub fn check_effect(text: &str) -> Result<String, JsError> {
    let file = parse_effect(text, false).map_err(|e| JsError::new(&e))?;
    Ok(json(&serde_json::json!({"info": file.info(), "source": file.source(), "meta": file.meta()})))
}

/// Why an effect of the module's own package isn't one an app will give its graphics card, or
/// nothing: the same small subset as an added effect's, with the module's higher budget. An added
/// one goes through `checkEffect`, never this.
#[wasm_bindgen(js_name = checkShader)]
pub fn check_shader(source: &str) -> Option<String> {
    validate_module_shader(source)
}

/// Settings from anywhere, made safe, as the whole settings object.
#[wasm_bindgen(js_name = safeSettings)]
pub fn safe_settings(text: &str) -> Result<String, JsError> {
    Ok(json(&read::<Settings>("the settings", text)?))
}

/// What to keep of the settings and where: `{module, player}`. `module` are the values of the
/// module's settings page, `player` the ones the player keeps itself.
#[wasm_bindgen(js_name = settingValues)]
pub fn setting_values(text: &str) -> Result<String, JsError> {
    let s: Settings = read("the settings", text)?;
    Ok(json(&serde_json::json!({"module": module_setting_values(&s), "player": s.player_values()})))
}

/// The visualizer, with its controls.
#[wasm_bindgen]
pub struct Visualizer {
    stage: Stage,
    guard: Programs,
    proof: Option<Proof>,
    measure: Option<Function>,
    frame: Option<Drawing>,
}

// What the last tick said to draw, kept as the page asks for its parts one by one.
struct Drawing {
    uniforms: Uniforms,
    effect: usize,
    fading: Option<(usize, usize, f32, f32)>,
    limits: witty_visualizer_core::safety::GuardLimits,
    dt: f32,
}

#[wasm_bindgen]
impl Visualizer {
    /// `effects`, `transitions` and `palettes` are the texts of the module's files;
    /// `settings` anything [`safeSettings`](safe_settings) reads; `start` is
    /// `{deviceCalm, software, place, seed}`; `can` is `{fullScreen, ownEffects, keys}`.
    #[wasm_bindgen(constructor)]
    pub fn new(
        effects: &str,
        transitions: &str,
        palettes: &str,
        settings: &str,
        start: &str,
        can: &str,
    ) -> Result<Visualizer, JsError> {
        let catalogue = Catalogue::read(effects, transitions, palettes).map_err(|e| JsError::new(&e))?;
        let guard = Programs::new(Language::Glsl);
        let start: Start = read("the start", start)?;
        let session = Session::new(catalogue, read("the settings", settings)?, &start);
        Ok(Self {
            stage: Stage::new(session, read("what the app can do", can)?),
            guard,
            proof: Some(Proof::new()),
            measure: None,
            frame: None,
        })
    }

    /// Measures words with a function of the page's: `(key, args, size, bold) => width`, `args`
    /// being JSON or empty. Without one a good guess is made.
    #[wasm_bindgen(js_name = setMeasure)]
    pub fn set_measure(&mut self, measure: Option<Function>) {
        self.measure = measure;
    }

    // ---- the flash guard

    /// The GLSL ES program of a pass: `reduce`, `guard` or `present`, or their `vertex` shader.
    #[wasm_bindgen(js_name = guardPass)]
    pub fn guard_pass(&self, id: &str) -> Option<String> {
        let text = match id {
            "vertex" => self.guard.vertex,
            "reduce" => self.guard.reduce,
            "guard" => self.guard.guard,
            "present" => self.guard.present,
            _ => return None,
        };
        Some(text.into())
    }

    /// The sizes the passes work with: the proof's picture, the reduced picture, the tiles, the
    /// largest picture; width then height of each.
    #[wasm_bindgen(js_name = guardSizes)]
    pub fn guard_sizes() -> Vec<u32> {
        [guard::PROOF_SIZE, guard::REDUCED, guard::TILES, guard::LARGEST].into_iter().flat_map(|(w, h)| [w, h]).collect()
    }

    /// The next picture of the proof, as rgba; none when it is time for [`Visualizer::prove`].
    #[wasm_bindgen(js_name = proofPicture)]
    pub fn proof_picture(&self) -> Option<Vec<u8>> {
        self.proof.as_ref().and_then(Proof::picture)
    }

    /// The uniform block to draw the proof's pictures with.
    #[wasm_bindgen(js_name = proofBlock)]
    pub fn proof_block(&self) -> Vec<u8> {
        self.proof.as_ref().map(|p| p.block().to_vec()).unwrap_or_default()
    }

    /// Takes what came out of the three passes for the last picture, as rgba.
    #[wasm_bindgen(js_name = proofShown)]
    pub fn proof_shown(&mut self, rgba: &[u8]) {
        if let Some(p) = &mut self.proof {
            // A failure is kept in the proof, and said by `prove`.
            let _ = p.shown(rgba);
        }
    }

    /// Ends the proof. Only when every picture went well does anything draw from now on; otherwise
    /// this gives the reason and nothing will.
    pub fn prove(&mut self) -> Option<String> {
        let end = self.proof.take().map_or_else(|| Err(GuardFault("the flash guard has no proof".into())), Proof::finish);
        let why = end.as_ref().err().map(|f| f.0.clone());
        self.stage.session_mut().set_guard(end);
        why
    }

    /// The passes couldn't be made or run: nothing draws.
    #[wasm_bindgen(js_name = guardFailed)]
    pub fn guard_failed(&mut self, why: &str) {
        self.proof = None;
        self.stage.session_mut().set_guard(Err(GuardFault(why.into())));
    }

    /// The graphics context went away: nothing draws until a new proof.
    #[wasm_bindgen(js_name = loseGuard)]
    pub fn lose_guard(&mut self) {
        self.proof = Some(Proof::new());
        self.frame = None;
        self.stage.session_mut().lose_guard();
    }

    // ---- what goes on around it

    /// `{width, height, unit, insets: [top, right, bottom, left], rtl}`.
    #[wasm_bindgen(js_name = setFrame)]
    pub fn set_frame(&mut self, frame: &str) -> Result<(), JsError> {
        self.stage.set_frame(read("the frame", frame)?);
        Ok(())
    }

    /// `panel`, `full` or `mini`.
    #[wasm_bindgen(js_name = setPlace)]
    pub fn set_place(&mut self, place: &str, now: f64) -> Result<(), JsError> {
        let place: Place = read("the place", &json(&place))?;
        self.stage.set_place(place, now);
        Ok(())
    }

    /// `{width, height, renderer}` of the last picture, for the readout.
    #[wasm_bindgen(js_name = setDrawn)]
    pub fn set_drawn(&mut self, drawn: &str) -> Result<(), JsError> {
        self.stage.set_drawn(read("what was drawn", drawn)?);
        Ok(())
    }

    /// Turns it on again after it was turned off.
    #[wasm_bindgen(js_name = turnOn)]
    pub fn turn_on(&mut self) {
        self.stage.session_mut().set_on(true);
    }

    /// Whether it can be seen.
    #[wasm_bindgen(js_name = setVisible)]
    pub fn set_visible(&mut self, visible: bool) {
        self.stage.session_mut().set_visible(visible);
    }

    /// `playing`, `paused` or `stopped`.
    #[wasm_bindgen(js_name = setPlayback)]
    pub fn set_playback(&mut self, playback: &str) -> Result<(), JsError> {
        let playback: Playback = read("the playback", &json(&playback))?;
        if playback != self.stage.session().playback() {
            self.stage.session_mut().set_playback(playback);
        }
        Ok(())
    }

    /// Whether the device asks for less motion.
    #[wasm_bindgen(js_name = setDeviceCalm)]
    pub fn set_device_calm(&mut self, calm: bool) {
        self.stage.session_mut().set_device_calm(calm);
    }

    /// The theme's accent, `#rrggbb`.
    #[wasm_bindgen(js_name = setAccent)]
    pub fn set_accent(&mut self, accent: Option<String>) {
        self.stage.session_mut().set_accent(accent.as_deref());
    }

    /// Settings that were changed somewhere else.
    #[wasm_bindgen(js_name = setSettings)]
    pub fn set_settings(&mut self, settings: &str) -> Result<(), JsError> {
        self.stage.set_settings(read("the settings", settings)?);
        Ok(())
    }

    /// The settings now.
    pub fn settings(&self) -> String {
        json(self.stage.session().settings())
    }

    /// Every effect: `[{id, name, description, motion, cost, feedback, own}]`.
    pub fn effects(&self) -> String {
        json(&self.stage.session().effects())
    }

    /// The id of the effect shown now.
    pub fn effect(&self) -> String {
        self.stage.session().effect().id.clone()
    }

    /// Why nothing is drawn, or `drawing`.
    pub fn phase(&self) -> String {
        serde_json::to_value(self.stage.session().phase()).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
    }

    /// Why the flash guard doesn't work here.
    #[wasm_bindgen(js_name = guardFault)]
    pub fn guard_fault(&self) -> Option<String> {
        self.stage.session().guard_fault().map(|f| f.0.clone())
    }

    /// Whether calm mode applies.
    pub fn calm(&self) -> bool {
        self.stage.session().calm()
    }

    // ---- listening

    /// Where the sound comes from: `given` (through [`Visualizer::give`]), `waiting`, `press`, or
    /// `pattern` with the reason.
    pub fn listen(&mut self, to: &str, why: Option<String>) {
        let source = match to {
            "given" => Source::Given,
            "press" => Source::NeedsPress,
            "pattern" => Source::Pattern(why.unwrap_or_default()),
            _ => Source::Waiting,
        };
        self.stage.session_mut().listen(source);
    }

    /// Whether samples are wanted for the next frame.
    #[wasm_bindgen(js_name = wantsSamples)]
    pub fn wants_samples(&self) -> bool {
        self.stage.session().wants_samples()
    }

    /// The newest samples of each side, and their rate.
    pub fn give(&mut self, left: &Float32Array, right: &Float32Array, rate: u32) {
        // Not a change of the controls, so their revision stays.
        self.stage.give(&left.to_vec(), &right.to_vec(), rate);
    }

    // ---- a frame

    /// Moves on; [`Visualizer::asks`] may have something afterwards. True when there is a new frame to draw, which the calls below then describe.
    pub fn tick(&mut self, now: f64) -> bool {
        self.stage.tick(now);
        self.frame = self.stage.draw(now).map(|p| Drawing {
            uniforms: p.uniforms,
            effect: p.effect,
            fading: p.fading.map(|f| (f.effect, f.transition, f.progress, f.seed)),
            limits: p.guard,
            dt: p.dt,
        });
        self.frame.is_some()
    }

    /// Seconds after the last frame until the next; none when nothing has to wake up.
    #[wasm_bindgen(js_name = nextFrameIn)]
    pub fn next_frame_in(&self) -> Option<f64> {
        self.stage.session().next_frame_in()
    }

    /// The size to draw at in a place of this many pixels.
    #[wasm_bindgen(js_name = pictureSize)]
    pub fn picture_size(&self, width: u32, height: u32) -> Vec<u32> {
        let (w, h) = self.stage.session().picture_size(width, height);
        vec![w, h]
    }

    /// `[effect]`, or while one gives way to the next `[effect, old effect, transition, progress]`.
    /// Effects are places in [`Visualizer::effects`].
    pub fn plan(&self) -> Vec<f32> {
        match &self.frame {
            None => vec![],
            Some(d) => match d.fading {
                None => vec![d.effect as f32],
                Some((old, transition, progress, _)) => vec![d.effect as f32, old as f32, transition as f32, progress],
            },
        }
    }

    /// The `Frame` block for the effect shown, or for the one on its way out.
    pub fn uniforms(&self, width: u32, height: u32, old: bool) -> Vec<u8> {
        let Some(d) = &self.frame else { return vec![] };
        let mut u = d.uniforms;
        (u.width, u.height) = (width as f32, height as f32);
        if let (true, Some((.., seed))) = (old, d.fading) {
            u.seed = seed;
        }
        u.to_std140_bytes().to_vec()
    }

    /// Writes the 512 x 68 `iAudio` texture into the page's own bytes.
    pub fn audio(&self, into: &Uint8Array) {
        let texture = &self.stage.session().heard().texture;
        if into.length() as usize == texture.len() {
            into.copy_from(texture);
        }
    }

    /// The `Guard` block for the last frame, for a picture of this size.
    #[wasm_bindgen(js_name = guardBlock)]
    pub fn guard_block(&self, width: u32, height: u32) -> Vec<u8> {
        self.frame.as_ref().map(|d| guard::block(d.limits, d.dt, width, height).to_vec()).unwrap_or_default()
    }

    // ---- the controls

    /// Goes up whenever [`Visualizer::view`] may have changed.
    pub fn revision(&self) -> f64 {
        self.stage.revision() as f64
    }

    /// The controls to draw (the core's `look::View`).
    pub fn view(&self) -> String {
        json(&self.stage.view(&|w, size, bold| measured(self.measure.as_ref(), w, size, bold)))
    }

    /// A key by the browser's name for it. `within` is whether the visualizer has the focus.
    /// False if it is the player's.
    pub fn key(&mut self, name: &str, within: bool, now: f64) -> bool {
        Key::named(name).is_some_and(|k| self.press(k, within, now))
    }

    /// A game controller's button, by its number in the standard layout.
    pub fn pad(&mut self, button: u32, within: bool, now: f64) -> bool {
        Key::pad(button).is_some_and(|k| self.press(k, within, now))
    }

    fn press(&mut self, key: Key, within: bool, now: f64) -> bool {
        let measure = self.measure.clone();
        self.stage.key(key, within, now, &|w, size, bold| measured(measure.as_ref(), w, size, bold))
    }

    /// Does what a control says: a node's `command`.
    pub fn act(&mut self, command: &str, now: f64) -> Result<(), JsError> {
        self.stage.act(&read::<Command>("the command", command)?, now);
        Ok(())
    }

    /// The pointer moved over the picture, or a finger touched it.
    pub fn pointer(&mut self, now: f64) {
        self.stage.pointer(now);
    }

    /// A control got the focus, or none did.
    pub fn focused(&mut self, key: Option<String>, now: f64) {
        self.stage.focused(key.as_deref(), now);
    }

    /// What only the page can do, since the last time: a list of the core's `stage::Ask`.
    pub fn asks(&mut self) -> String {
        json(&self.stage.take_asks())
    }

    /// What a screen reader should say, since the last time: a list of words.
    pub fn said(&mut self) -> String {
        json(&self.stage.take_said())
    }

    /// An effect that passed its check and its try joins the others; `meta` is
    /// [`checkEffect`](check_effect)'s. Gives its place in [`Visualizer::effects`].
    #[wasm_bindgen(js_name = effectAdded)]
    pub fn effect_added(&mut self, meta: &str, show: bool, now: f64) -> Result<usize, JsError> {
        let meta: EffectMeta = read("the effect", meta)?;
        self.stage.effect_added(meta, show, now).map_err(|w| JsError::new(&w.text()))
    }

    /// The file someone chose can't be used, and why.
    #[wasm_bindgen(js_name = effectRefused)]
    pub fn effect_refused(&mut self, why: String, now: f64) {
        self.stage.effect_refused(Words::new(why), now);
    }
}

fn measured(measure: Option<&Function>, words: &Words, size: f32, bold: bool) -> f32 {
    let args = if words.args.is_empty() { String::new() } else { json(&words.args) };
    let call = js_sys::Array::of4(&words.key.as_ref().into(), &args.into(), &size.into(), &bold.into());
    measure
        .and_then(|f| f.apply(&JsValue::NULL, &call).ok())
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map_or_else(|| estimate(words, size, bold), |v| v as f32)
}
