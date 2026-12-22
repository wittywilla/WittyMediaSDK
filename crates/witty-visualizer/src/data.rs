//! The module's files, as the client reads them. Effects, transitions and colours are data that the server hands over as
//! module assets: nothing the module ships is linked into the app, and the flash guard is not among them.

use serde::Deserialize;
use witty_visualizer_core::session::Catalogue;

/// The most an effect's source may be, so a bad file can't fill memory.
const MOST_SOURCE: usize = 64 * 1024;

#[derive(Deserialize)]
struct EffectsFile {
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
    wgsl: String,
}

#[derive(Deserialize)]
struct TransitionsFile {
    transitions: Vec<Transition>,
}

#[derive(Deserialize)]
struct Transition {
    id: String,
    wgsl: String,
}

/// Everything the module ships for the apps.
#[derive(Clone, Debug)]
pub struct Pack {
    /// What the core decides with: its effects are in the same order as [`Pack::shaders`], as a plan names them by
    /// their place.
    pub catalogue: Catalogue,
    shaders: Vec<String>,
    transitions: Vec<String>,
}

impl Pack {
    /// Reads the files by name. `read` gives a file's text, as the server serves it.
    pub fn load(mut read: impl FnMut(&str) -> Result<String, String>) -> Result<Self, String> {
        let mut file = |name: &str| read(name).map(|text| text.replace("\r\n", "\n"));
        let effects_text = file("effects.json")?;
        let transitions_text = file("transitions.json")?;
        // The colours are optional: without them the core's rainbow is used.
        let palettes_text = file("palettes.json").unwrap_or_else(|_| r#"{"format":1,"palettes":[]}"#.to_owned());
        // Refuses a format that isn't known before anything in the files is used.
        let mut catalogue = Catalogue::read(&effects_text, &transitions_text, &palettes_text)?;
        let list: EffectsFile =
            serde_json::from_str(&effects_text).map_err(|error| format!("effects.json: {error}"))?;
        let lib = file(&list.lib.wgsl)?;
        let entry = file(&list.entry.wgsl)?;
        // An effect that doesn't compile is left out of both lists, and the others still show.
        let mut shaders = Vec::new();
        let mut metas = Vec::new();
        for meta in std::mem::take(&mut catalogue.effects) {
            let Some(effect) = list.effects.iter().find(|effect| effect.id == meta.id) else { continue };
            let body = file(&effect.wgsl)?;
            let source = format!("{lib}\n{body}\n{entry}");
            let checked = if body.len() > MOST_SOURCE { Err("it is too long".to_owned()) } else { check(&source) };
            match checked {
                Ok(()) => {
                    metas.push(meta);
                    shaders.push(source);
                }
                Err(error) => log::warn!("The visualizer effect {} is left out: {error}", meta.id),
            }
        }
        if shaders.is_empty() {
            return Err("effects.json has no effects that can be drawn".into());
        }
        catalogue.effects = metas;
        let moves: TransitionsFile =
            serde_json::from_str(&transitions_text).map_err(|error| format!("transitions.json: {error}"))?;
        let (ids, transitions): (Vec<String>, Vec<String>) = moves
            .transitions
            .into_iter()
            .filter(|transition| match check(&transition.wgsl) {
                Ok(()) => true,
                Err(error) => {
                    log::warn!("The visualizer transition {} is left out: {error}", transition.id);
                    false
                }
            })
            .map(|transition| (transition.id, transition.wgsl))
            .unzip();
        catalogue.transitions = transitions.len();
        catalogue.calm_transition = ids.iter().position(|id| id == "fade").unwrap_or(0);
        Ok(Self { catalogue, shaders, transitions })
    }

    /// The effects' programs: the library, the effect, and the entry points that call it.
    pub fn shaders(&self) -> &[String] {
        &self.shaders
    }

    /// The transitions' programs.
    pub fn transitions(&self) -> &[String] {
        &self.transitions
    }
}

/// Whether a program parses and validates, so a bad file is found here and not by the graphics driver.
fn check(source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| error.emit_to_string(source))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map(drop)
        .map_err(|error| error.to_string())
}
