//! The module's files, as the client reads them. Effects, transitions, colours and the flash guard are data that the
//! server hands over as module assets: nothing the module ships is linked into the app.

use serde::Deserialize;
use witty_visualizer_core::cycle::{CycleItem, Motion};
use witty_visualizer_core::palettes::PaletteDef;

/// The most an effect's source may be, so a bad file can't fill memory.
const MOST_SOURCE: usize = 64 * 1024;

#[derive(Deserialize)]
struct EffectsFile {
    format: u32,
    lib: Source,
    entry: Source,
    effects: Vec<EffectEntry>,
}

#[derive(Deserialize)]
struct Source {
    wgsl: String,
}

#[derive(Deserialize)]
struct EffectEntry {
    id: String,
    name: String,
    cost: u8,
    motion: String,
    feedback: bool,
    wgsl: String,
}

/// One effect: its name, how it behaves and the part of its program that it adds to the library.
#[derive(Clone, Debug)]
pub struct Effect {
    pub id: String,
    pub name: String,
    pub cost: u8,
    pub motion: Motion,
    /// Reads its own last picture (`iPrev`).
    pub feedback: bool,
    body: String,
}

/// A pass over two pictures, one fading into the next.
#[derive(Clone, Debug, Deserialize)]
pub struct Transition {
    pub id: String,
    pub name: String,
    pub wgsl: String,
}

#[derive(Deserialize)]
struct TransitionsFile {
    transitions: Vec<Transition>,
}

/// The flash guard's two passes and its limits.
#[derive(Clone, Debug)]
pub struct Guard {
    /// Reads the picture and the memory, writes the memory.
    pub guard: String,
    /// Puts the picture on the screen, held back where it flashes.
    pub present: String,
    /// The size of the memory: tiles across and down.
    pub tiles: (u32, u32),
}

#[derive(Deserialize)]
struct GuardFile {
    target: Tiles,
    passes: Vec<GuardPass>,
}

#[derive(Deserialize)]
struct Tiles {
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
struct GuardPass {
    id: String,
    wgsl: String,
}

#[derive(Deserialize)]
struct PalettesFile {
    palettes: Vec<PaletteDef>,
}

/// Everything the module ships for the apps.
#[derive(Clone, Debug)]
pub struct Pack {
    lib: String,
    entry: String,
    pub effects: Vec<Effect>,
    pub transitions: Vec<Transition>,
    pub guard: Guard,
    pub palettes: Vec<PaletteDef>,
}

impl Pack {
    /// Reads the files by name. `read` gives a file's text, as the server serves it.
    pub fn load(mut read: impl FnMut(&str) -> Result<String, String>) -> Result<Self, String> {
        let mut json = |name: &str| read(name).map(|text| text.replace("\r\n", "\n"));
        let list: EffectsFile =
            serde_json::from_str(&json("effects.json")?).map_err(|error| format!("effects.json: {error}"))?;
        if list.format != 1 {
            return Err(format!("effects.json is format {}, and only 1 is known", list.format));
        }
        let lib = json(&list.lib.wgsl)?;
        let entry = json(&list.entry.wgsl)?;
        let mut effects = Vec::new();
        for effect in list.effects {
            let body = json(&effect.wgsl)?;
            if body.len() > MOST_SOURCE {
                return Err(format!("{} is too long", effect.id));
            }
            let motion = match effect.motion.as_str() {
                "gentle" => Motion::Gentle,
                "lively" => Motion::Lively,
                other => return Err(format!("{} moves in a way ({other}) that isn't known", effect.id)),
            };
            effects.push(Effect {
                id: effect.id,
                name: effect.name,
                cost: effect.cost.clamp(1, 3),
                motion,
                feedback: effect.feedback,
                body,
            });
        }
        let mut pack = Self {
            lib,
            entry,
            effects,
            transitions: Vec::new(),
            guard: Guard { guard: String::new(), present: String::new(), tiles: (0, 0) },
            palettes: Vec::new(),
        };
        // An effect that doesn't compile is left out, with a line in the log, and the others still show.
        let ids: Vec<String> = pack.effects.iter().map(|effect| effect.id.clone()).collect();
        for id in ids {
            let source = pack.source(&id).unwrap_or_default();
            if let Err(error) = check(&source) {
                log::warn!("The visualizer effect {id} is left out: {error}");
                pack.effects.retain(|effect| effect.id != id);
            }
        }
        if pack.effects.is_empty() {
            return Err("effects.json has no effects that can be drawn".into());
        }
        let transitions: TransitionsFile =
            serde_json::from_str(&json("transitions.json")?).map_err(|error| format!("transitions.json: {error}"))?;
        let guard: GuardFile =
            serde_json::from_str(&json("guard.json")?).map_err(|error| format!("guard.json: {error}"))?;
        let pass = |id: &str| {
            guard.passes.iter().find(|pass| pass.id == id).map(|pass| pass.wgsl.clone()).ok_or(format!("no {id} pass"))
        };
        // The colours are optional: without them the core's rainbow is used.
        let palettes = json("palettes.json")
            .ok()
            .and_then(|text| serde_json::from_str::<PalettesFile>(&text).ok())
            .map(|file| file.palettes)
            .unwrap_or_default();
        let (guard_pass, present_pass) = (pass("guard")?, pass("present")?);
        for (what, source) in [("guard", &guard_pass), ("present", &present_pass)] {
            check(source).map_err(|error| format!("the flash guard's {what} pass: {error}"))?;
        }
        pack.transitions = transitions.transitions;
        pack.transitions.retain(|transition| match check(&transition.wgsl) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("The visualizer transition {} is left out: {error}", transition.id);
                false
            }
        });
        pack.guard = Guard {
            guard: guard_pass,
            present: present_pass,
            tiles: (guard.target.width.max(1), guard.target.height.max(1)),
        };
        pack.palettes = palettes;
        Ok(pack)
    }

    /// The program for one effect: the library, the effect, and the entry points that call it.
    pub fn source(&self, id: &str) -> Option<String> {
        let effect = self.effects.iter().find(|effect| effect.id == id)?;
        Some(format!("{}\n{}\n{}", self.lib, effect.body, self.entry))
    }

    pub fn effect(&self, id: &str) -> Option<&Effect> {
        self.effects.iter().find(|effect| effect.id == id)
    }

    /// What the effect cycle needs to know of each.
    pub fn items(&self) -> Vec<CycleItem> {
        self.effects.iter().map(|e| CycleItem { id: e.id.clone(), motion: e.motion, cost: e.cost }).collect()
    }
}

/// Whether a program parses and validates, so a bad file is found here and not by the graphics driver.
pub fn check(source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| error.emit_to_string(source))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map(drop)
        .map_err(|error| error.to_string())
}
