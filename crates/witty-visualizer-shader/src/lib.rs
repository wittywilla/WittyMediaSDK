// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An effect someone added, as the whole WGSL shader an app draws with wgpu ([`own_effect_wgsl`]).
//! Only the text crosses over, and naga stays out of everything that doesn't ask for it.
//!
//! The library put in front of every effect ([`LIB`]) is this crate's own copy, compiled into the
//! app: nothing is read from the module's package, so no file there can change what an added effect
//! is made of. The module's build keeps the original and its tests say when the two differ.

use naga::{AddressSpace, Binding, Block, Module, ShaderStage, Statement, TypeInner};
use witty_visualizer_core::effect_file::EffectFile;

/// The shared library in front of every effect, without a header.
pub const LIB: &str = include_str!("lib.glsl");

/// The most WGSL an effect may become beyond the library: so many bytes for each byte of source,
/// and a little for the frame around it. The built-in effects stay under four.
const GROWTH: usize = 8;
const FRAME: usize = 8192;

/// The whole WGSL shader of an effect someone added, with a vertex entry `vs_main` and a fragment
/// entry `fs_main`: the same translation the module's own effects go through. An [`EffectFile`]
/// only comes from [`parse_effect`](witty_visualizer_core::effect_file::parse_effect), which has
/// checked its source; what the translation makes of it is held to the same limits here. A shader
/// compiler can still panic on a hostile text, so call it inside `catch_unwind`, and try the
/// pipeline inside an error scope.
pub fn own_effect_wgsl(effect: &EffectFile) -> Result<String, String> {
    use build::{EFFECT, entry_wgsl, join, library_items, parse, program_items_of, vulkan_program};
    let lib = LIB.replace("\r\n", "\n");
    let (module, info) = parse(&vulkan_program(&EFFECT, &[&lib, effect.source()], "effect"))?;
    within_limits(&module)?;
    let items = program_items_of(&module, &info)?;
    let added: usize = build::extra_items(&items, &library_items(&EFFECT, &lib)?).iter().map(String::len).sum();
    if added > effect.source().len() * GROWTH + FRAME {
        return Err("This shader grows too large when it is translated. Use fewer or shallower loops.".into());
    }
    Ok(format!("{}\n{}", join(&items), entry_wgsl("effect")))
}

/// The translated shader has the effect's inputs and its one output, and every loop can end.
fn within_limits(m: &Module) -> Result<(), String> {
    for (_, v) in m.global_variables.iter() {
        let fits = match (&v.binding, v.space) {
            (None, AddressSpace::Private) => true,
            (Some(b), AddressSpace::Uniform) => b.group == 0 && b.binding == 0,
            (Some(b), AddressSpace::Handle) => {
                b.group == 0
                    && match m.types[v.ty].inner {
                        TypeInner::Image { .. } => matches!(b.binding, 1 | 2),
                        TypeInner::Sampler { comparison: false } => b.binding == 3,
                        _ => false,
                    }
            }
            _ => false,
        };
        if !fits {
            return Err("This shader asks for an input an effect doesn't have.".into());
        }
    }
    let [entry] = m.entry_points.as_slice() else { return Err("This shader has more than one way in.".into()) };
    let colour = |b: &Option<Binding>| matches!(b, Some(Binding::Location { location: 0, .. }));
    let one_colour = entry.stage == ShaderStage::Fragment
        && entry.function.result.as_ref().is_some_and(|r| match &m.types[r.ty].inner {
            TypeInner::Struct { members, .. } => members.len() == 1 && colour(&members[0].binding),
            _ => colour(&r.binding),
        });
    if !one_colour {
        return Err("This shader writes something other than one colour.".into());
    }
    let bodies = m.functions.iter().map(|(_, f)| &f.body).chain([&entry.function.body]);
    if !bodies.into_iter().all(loops_end) {
        return Err("This shader has a loop without an end.".into());
    }
    Ok(())
}

/// Whether every loop in the block, however deep, has a way out.
fn loops_end(block: &Block) -> bool {
    block.iter().all(|s| match s {
        Statement::Block(b) => loops_end(b),
        Statement::If { accept, reject, .. } => loops_end(accept) && loops_end(reject),
        Statement::Switch { cases, .. } => cases.iter().all(|c| loops_end(&c.body)),
        Statement::Loop { body, continuing, break_if } => {
            (break_if.is_some() || leaves(body) || leaves(continuing)) && loops_end(body) && loops_end(continuing)
        }
        _ => true,
    })
}

/// Whether the block can leave the loop it is in: a `break` of its own, or out of the function.
fn leaves(block: &Block) -> bool {
    block.iter().any(|s| match s {
        Statement::Break | Statement::Return { .. } | Statement::Kill => true,
        Statement::Block(b) => leaves(b),
        Statement::If { accept, reject, .. } => leaves(accept) || leaves(reject),
        _ => false,
    })
}

/// The translation itself, for the module's build, which writes its own effects, transitions and
/// guard passes with it. Nothing here checks a source: a file someone added goes through
/// [`own_effect_wgsl`] only.
pub mod build {
    use naga::back::wgsl as wgsl_out;
    #[cfg(feature = "glsl-out")]
    use naga::back::glsl as glsl_out;
    use naga::front::glsl::{Frontend, Options};
    use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
    use naga::{Module, ShaderStage};

    /// The members of the uniform block every effect gets: thirteen vec4, 208 bytes, std140.
    pub const FRAME_BLOCK: &str = "  vec4 iTimes;\n  vec4 iBands;\n  vec4 iStyle;\n  vec4 iView;\n  vec4 iPalA;\n  vec4 iPalB;\n  vec4 iPalC;\n  vec4 iPalD;\n  vec4 iBeats;\n  vec4 iParams[4];\n";

    /// What a program's header declares: a block, textures, and samplers.
    pub struct Inputs {
        /// Name of the uniform block.
        pub block: &'static str,
        /// Its members, one per line.
        pub members: &'static str,
        /// Textures with their binding numbers (the block is binding 0).
        pub textures: &'static [(&'static str, u32)],
        /// Samplers with their binding numbers: a linear one, and for the guard a nearest one.
        pub samplers: &'static [(&'static str, u32)],
    }

    /// The inputs of an effect.
    pub const EFFECT: Inputs =
        Inputs { block: "Frame", members: FRAME_BLOCK, textures: &[("iAudio", 1), ("iPrev", 2)], samplers: &[("iSamp", 3)] };
    /// The inputs of a transition.
    pub const TRANSITION: Inputs =
        Inputs { block: "Mix", members: "  vec4 iMix;\n  vec4 iView;\n", textures: &[("iA", 1), ("iB", 2)], samplers: &[("iSamp", 3)] };
    /// The inputs of the flash guard's passes.
    pub const GUARD: Inputs = Inputs {
        block: "Guard",
        members: "  vec4 iGuardP;\n  vec4 iView;\n",
        textures: &[("iPicture", 1), ("iGuard", 2)],
        samplers: &[("iSamp", 3), ("iSampN", 4)],
    };

    /// The header for naga.
    pub fn header_vulkan(i: &Inputs) -> String {
        let mut s = String::from("#version 450\n");
        s += &format!("layout(std140, set = 0, binding = 0) uniform {} {{\n{}}};\n", i.block, i.members);
        for (n, b) in i.textures {
            s += &format!("layout(set = 0, binding = {b}) uniform texture2D {n};\n");
        }
        for (n, b) in i.samplers {
            s += &format!("layout(set = 0, binding = {b}) uniform sampler {n};\n");
        }
        s += "#define WV_TEX_LOD(t, uv) textureLod(sampler2D(t, iSamp), uv, 0.0)\n";
        if i.samplers.len() > 1 {
            s += "#define WV_TEX_NEAR(t, uv) textureLod(sampler2D(t, iSampN), uv, 0.0)\n";
        }
        s += "#define WV_RT(uv) vec2((uv).x, 1.0 - (uv).y)\n";
        s
    }

    /// The header for WebGL 2 (GLSL ES 3.0). Bindings are by name there.
    pub fn header_es(i: &Inputs) -> String {
        let mut s = String::from("#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n");
        s += &format!("layout(std140) uniform {} {{\n{}}};\n", i.block, i.members);
        for (n, _) in i.textures {
            s += &format!("uniform sampler2D {n};\n");
        }
        s += "#define WV_TEX_LOD(t, uv) textureLod(t, uv, 0.0)\n";
        if i.samplers.len() > 1 {
            s += "#define WV_TEX_NEAR(t, uv) textureLod(t, uv, 0.0)\n";
        }
        s += "#define WV_RT(uv) (uv)\n";
        s
    }

    /// What follows the effect in GLSL: the fragment shader's `main`.
    pub const MAIN_CALLING: &str = "in vec2 vUv;\nout vec4 fragColor;\nvoid main() { fragColor = CALL(vUv); }\n";
    const MAIN_VULKAN: &str =
        "layout(location = 0) in vec2 vUv;\nlayout(location = 0) out vec4 fragColor;\nvoid main() { fragColor = CALL(vUv); }\n";

    /// The fragment `main` of a program that calls `call(uv)`, in GLSL ES.
    pub fn main_es(call: &str) -> String {
        MAIN_CALLING.replace("CALL", call)
    }

    /// The vertex shader every program shares, in GLSL ES: one triangle over the whole target.
    pub const VERTEX_ES: &str = "#version 300 es\nprecision highp float;\nout vec2 vUv;\nvoid main() {\n  vec2 p = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);\n  vUv = p * 0.5 + 0.5;\n  gl_Position = vec4(p, 0.0, 1.0);\n}\n";

    /// The entry points every program shares, in WGSL: a vertex shader making one triangle over
    /// the whole target (uv.y = 0 at the bottom) and a fragment shader calling `CALL`.
    pub fn entry_wgsl(call: &str) -> String {
        format!(
            "struct VsOut {{\n    @builtin(position) pos: vec4<f32>,\n    @location(0) uv: vec2<f32>,\n}}\n\n@vertex\nfn vs_main(@builtin(vertex_index) i: u32) -> VsOut {{\n    let p = vec2<f32>(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u));\n    var o: VsOut;\n    o.pos = vec4<f32>(p, 0.0, 1.0);\n    o.uv = p * 0.5 + vec2<f32>(0.5);\n    return o;\n}}\n\n@fragment\nfn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {{\n    return {call}(uv);\n}}\n"
        )
    }

    /// Reads a full GLSL (Vulkan style) fragment shader and validates it.
    pub fn parse(src: &str) -> Result<(Module, ModuleInfo), String> {
        let module = Frontend::default().parse(&Options::from(ShaderStage::Fragment), src).map_err(|e| format!("{e:?}"))?;
        let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module).map_err(|e| format!("{e:?}"))?;
        Ok((module, info))
    }

    /// The module as WGSL text.
    pub fn to_wgsl(module: &Module, info: &ModuleInfo) -> Result<String, String> {
        wgsl_out::write_string(module, info, wgsl_out::WriterFlags::empty()).map_err(|e| e.to_string())
    }

    #[cfg(feature = "glsl-out")]
    /// The module's `main` as GLSL ES 3.0 (as naga writes it): the round trip the tests use to
    /// show that every shader can be written for WebGL 2.
    pub fn to_glsl_es(module: &Module, info: &ModuleInfo) -> Result<String, String> {
        let options = glsl_out::Options { version: glsl_out::Version::Embedded { version: 300, is_webgl: true }, ..Default::default() };
        let pipeline = glsl_out::PipelineOptions { shader_stage: ShaderStage::Fragment, entry_point: "main".into(), multiview: None };
        let mut out = String::new();
        glsl_out::Writer::new(&mut out, module, info, &options, &pipeline, naga::proc::BoundsCheckPolicies::default())
            .map_err(|e| e.to_string())?
            .write()
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    /// Cuts naga's WGSL into its top-level items.
    pub fn items(wgsl: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut depth: i32 = 0;
        for line in wgsl.lines() {
            if cur.is_empty() && line.trim().is_empty() {
                continue;
            }
            cur += line;
            cur.push('\n');
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
            let t = line.trim_end();
            if depth == 0 && (t.ends_with(';') || t.ends_with('}')) {
                out.push(std::mem::take(&mut cur).trim_end().to_string());
            }
        }
        if !cur.trim().is_empty() {
            out.push(cur.trim_end().to_string());
        }
        out
    }

    // Items that are only naga's glue around the GLSL `main`.
    fn is_glue(item: &str) -> bool {
        let first = item.lines().find(|l| !l.starts_with('@')).unwrap_or("");
        item.starts_with("struct FragmentOutput")
            || first.starts_with("var<private> vUv")
            || first.starts_with("var<private> fragColor")
            || first.starts_with("fn main_1")
            || item.starts_with("@fragment")
            || first.starts_with("fn main(")
    }

    /// The WGSL of a GLSL program, as items without naga's glue.
    pub fn program_items(full_glsl: &str) -> Result<Vec<String>, String> {
        let (m, i) = parse(full_glsl)?;
        Ok(items(&to_wgsl(&m, &i)?).into_iter().filter(|it| !is_glue(it)).collect())
    }

    /// Builds a program's text for naga: header, library, effect, and a `main` calling `call`.
    pub fn vulkan_program(i: &Inputs, parts: &[&str], call: &str) -> String {
        let mut s = header_vulkan(i);
        for p in parts {
            s += p;
            s.push('\n');
        }
        s + &MAIN_VULKAN.replace("CALL", call)
    }

    /// A program with no use of its own: just the library, so that its items can be told apart.
    pub fn library_items(i: &Inputs, lib: &str) -> Result<Vec<String>, String> {
        let mut s = header_vulkan(i);
        s += lib;
        s += "\nvoid main() {}\n";
        let (m, info) = parse(&s)?;
        Ok(items(&to_wgsl(&m, &info)?).into_iter().filter(|it| !is_glue(it)).collect())
    }

    /// The items of `full` that are not in `lib`: the part an effect adds.
    pub fn extra_items(full: &[String], lib: &[String]) -> Vec<String> {
        full.iter().filter(|it| !lib.contains(it)).cloned().collect()
    }

    /// Joins items with blank lines.
    pub fn join(items: &[String]) -> String {
        let mut s = items.join("\n\n");
        s.push('\n');
        s
    }

    /// The items of a module already read, without naga's glue.
    pub fn program_items_of(module: &Module, info: &ModuleInfo) -> Result<Vec<String>, String> {
        Ok(items(&to_wgsl(module, info)?).into_iter().filter(|it| !is_glue(it)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(body: &str) -> Module {
        let source = format!("#version 450\nlayout(location = 0) out vec4 c;\n{body}");
        build::parse(&source).expect("reads").0
    }

    #[test]
    fn a_loop_needs_a_way_out() {
        assert!(within_limits(&read("void main() { for (;;) {} }")).unwrap_err().contains("loop"));
        assert!(within_limits(&read("void main() { for (int i = 0; i < 4; i++) {} c = vec4(1.0); }")).is_ok());
    }

    #[test]
    fn inputs_and_outputs_beyond_an_effects_are_refused() {
        let extra = "layout(set = 0, binding = 9) uniform B { vec4 v; };\nvoid main() { c = v; }";
        assert!(within_limits(&read(extra)).unwrap_err().contains("input"));
        let two = "layout(location = 1) out vec4 d;\nvoid main() { c = vec4(1.0); d = c; }";
        assert!(within_limits(&read(two)).unwrap_err().contains("colour"));
    }
}
