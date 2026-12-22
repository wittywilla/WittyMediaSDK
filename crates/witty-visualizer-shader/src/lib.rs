// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! An effect someone added, as the whole WGSL shader an app draws with wgpu ([`own_effect_wgsl`]).
//! Only the text crosses over, and naga stays out of everything that doesn't ask for it.
//!
//! The library put in front of every effect ([`LIB`]) is this crate's own copy, compiled into the
//! app: nothing is read from the module's package, so no file there can change what an added effect
//! is made of. The module's build keeps the original and its tests say when the two differ.

use naga::{
    AddressSpace, BinaryOperator, Binding, Block, Expression, Function, Handle, Literal, LocalVariable, Module, ShaderStage, Statement,
    TypeInner, UnaryOperator,
};
use std::collections::HashMap;
use witty_visualizer_core::effect_file::{Budget, EffectFile};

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
/// compiler that panics here is an error like any other; try the pipeline of what comes out inside
/// an error scope.
pub fn own_effect_wgsl(effect: &EffectFile) -> Result<String, String> {
    // The compiler follows an expression down by calling itself, so it gets a stack of its own,
    // larger than a thread's usual one.
    std::thread::scope(|threads| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(threads, || translate(effect))
            .map_err(|e| e.to_string())?
            .join()
            .unwrap_or_else(|_| Err("This shader couldn't be translated.".into()))
    })
}

/// The stack the translation runs on.
const STACK: usize = 32 << 20;

fn translate(effect: &EffectFile) -> Result<String, String> {
    use build::{EFFECT, entry_wgsl, join, library_items, parse, program_items_of, vulkan_program};
    let lib = LIB.replace("\r\n", "\n");
    let (module, info) = parse(&vulkan_program(&EFFECT, &[&lib, effect.source()], "effect"))?;
    within_limits(&module, effect.budget())?;
    let items = program_items_of(&module, &info)?;
    let added: usize = build::extra_items(&items, &library_items(&EFFECT, &lib)?).iter().map(String::len).sum();
    if added > effect.source().len() * GROWTH + FRAME {
        return Err("This shader grows too large when it is translated. Use fewer or shallower loops.".into());
    }
    Ok(format!("{}\n{}", join(&items), entry_wgsl("effect")))
}

/// The translated shader has the effect's inputs and its one output, every loop can end, and the
/// work for one pixel is within the budget.
fn within_limits(m: &Module, budget: Budget) -> Result<(), String> {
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
    work(m, budget)
}

/// Counts the work of one pixel again, from what was translated: statements and expressions, every
/// loop as often as it goes round, what is called every time. A loop whose turns can't be told is
/// refused. The count is in smaller units than the text's, so a shader that passed there passes
/// here unless the translation made more of it.
fn work(m: &Module, budget: Budget) -> Result<(), String> {
    // A function is in the list after all it calls.
    let mut done: Vec<u64> = Vec::new();
    for (_, f) in m.functions.iter() {
        let w = Count { m, f, done: &done, budget, known: HashMap::new() }.block(&f.body)?;
        done.push(w);
    }
    for e in &m.entry_points {
        Count { m, f: &e.function, done: &done, budget, known: HashMap::new() }.block(&e.function.body)?;
    }
    Ok(())
}

struct Count<'a> {
    m: &'a Module,
    f: &'a Function,
    done: &'a [u64],
    budget: Budget,
    /// The number last put in each variable, where it was a plain number.
    known: HashMap<Handle<LocalVariable>, f64>,
}

impl Count<'_> {
    fn block(&mut self, block: &Block) -> Result<u64, String> {
        let mut sum = 0u64;
        for s in block.iter() {
            let w = match s {
                Statement::Emit(range) => range.clone().count() as u64,
                Statement::Block(b) => self.block(b)?,
                Statement::If { accept, reject, .. } => 1 + self.block(accept)? + self.block(reject)?,
                Statement::Switch { cases, .. } => {
                    let mut all = 1;
                    for c in cases {
                        all += self.block(&c.body)?;
                    }
                    all
                }
                Statement::Call { function, .. } => 1 + self.done.get(function.index()).copied().ok_or(UNCOUNTED)?,
                Statement::Loop { body, continuing, .. } => {
                    let turns = self.turns(body, continuing).ok_or(UNCOUNTED)?;
                    if turns > self.budget.iterations {
                        return Err(format!("A loop can run at most {} times.", self.budget.iterations));
                    }
                    let round = 1 + self.block(body)? + self.block(continuing)?;
                    turns.saturating_mul(round)
                }
                Statement::Store { pointer, value } => {
                    if let Some(v) = self.variable(*pointer) {
                        match self.number(*value) {
                            Some(n) => self.known.insert(v, n),
                            None => self.known.remove(&v),
                        };
                    }
                    1
                }
                _ => 1,
            };
            sum = sum.saturating_add(w);
            if sum > self.budget.cost {
                return Err("This shader could take too long to draw. Use fewer or shorter loops.".into());
            }
        }
        Ok(sum)
    }

    fn variable(&self, pointer: Handle<Expression>) -> Option<Handle<LocalVariable>> {
        match self.f.expressions[pointer] {
            Expression::LocalVariable(v) => Some(v),
            _ => None,
        }
    }

    fn number(&self, e: Handle<Expression>) -> Option<f64> {
        match self.f.expressions[e] {
            Expression::Literal(l) => literal(l),
            Expression::Unary { op: UnaryOperator::Negate, expr } => self.number(expr).map(|n| -n),
            Expression::As { expr, .. } => self.number(expr),
            Expression::Constant(c) => match self.m.global_expressions[self.m.constants[c].init] {
                Expression::Literal(l) => literal(l),
                _ => None,
            },
            _ => None,
        }
    }

    fn loads(&self, e: Handle<Expression>, v: Handle<LocalVariable>) -> bool {
        matches!(self.f.expressions[e], Expression::Load { pointer } if self.variable(pointer) == Some(v))
    }

    /// How often a `for` loop goes round: from its condition at the head of the body, the one
    /// step of its counter, and where the counter started.
    fn turns(&self, body: &Block, continuing: &Block) -> Option<u64> {
        let condition = body.iter().find_map(|s| match s {
            Statement::If { condition, accept, .. } if accept.iter().any(|s| matches!(s, Statement::Break)) => Some(*condition),
            _ => None,
        })?;
        let Expression::Unary { op: UnaryOperator::LogicalNot, expr } = self.f.expressions[condition] else { return None };
        let Expression::Binary { op, left, right } = self.f.expressions[expr] else { return None };
        let Expression::Load { pointer } = self.f.expressions[left] else { return None };
        let v = self.variable(pointer)?;
        let to = self.number(right)?;
        let from = self.known.get(&v).copied().or_else(|| self.f.local_variables[v].init.and_then(|e| self.number(e)))?;
        let mut steps = Vec::new();
        self.stores(continuing, v, &mut steps);
        let [step] = steps.as_slice() else { return None };
        let mut in_body = Vec::new();
        self.stores(body, v, &mut in_body);
        if !in_body.is_empty() {
            return None;
        }
        let Expression::Binary { op: by, left, right } = self.f.expressions[*step] else { return None };
        if !self.loads(left, v) {
            return None;
        }
        let step = match by {
            BinaryOperator::Add => self.number(right)?,
            BinaryOperator::Subtract => -self.number(right)?,
            _ => return None,
        };
        let (span, ends_on) = match op {
            BinaryOperator::Less if step > 0.0 => (to - from, false),
            BinaryOperator::LessEqual if step > 0.0 => (to - from, true),
            BinaryOperator::Greater if step < 0.0 => (from - to, false),
            BinaryOperator::GreaterEqual if step < 0.0 => (from - to, true),
            _ => return None,
        };
        if span < 0.0 {
            return Some(0);
        }
        Some((span / step.abs()).ceil() as u64 + u64::from(ends_on))
    }

    /// The values stored to the variable anywhere in the block.
    fn stores(&self, block: &Block, v: Handle<LocalVariable>, into: &mut Vec<Handle<Expression>>) {
        for s in block.iter() {
            match s {
                Statement::Store { pointer, value } if self.variable(*pointer) == Some(v) => into.push(*value),
                Statement::Block(b) => self.stores(b, v, into),
                Statement::If { accept, reject, .. } => {
                    self.stores(accept, v, into);
                    self.stores(reject, v, into);
                }
                Statement::Loop { body, continuing, .. } => {
                    self.stores(body, v, into);
                    self.stores(continuing, v, into);
                }
                _ => {}
            }
        }
    }
}

const UNCOUNTED: &str = "This shader has a loop whose turns can't be counted.";

fn literal(l: Literal) -> Option<f64> {
    Some(match l {
        Literal::F32(v) => f64::from(v),
        Literal::F64(v) | Literal::AbstractFloat(v) => v,
        Literal::I32(v) => f64::from(v),
        Literal::U32(v) => f64::from(v),
        Literal::I64(v) | Literal::AbstractInt(v) => v as f64,
        _ => return None,
    })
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
    #[cfg(feature = "glsl-out")]
    use naga::back::glsl as glsl_out;
    use naga::back::wgsl as wgsl_out;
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
    use witty_visualizer_core::effect_file::OWN_BUDGET;

    fn read(body: &str) -> Module {
        let source = format!("#version 450\nlayout(location = 0) out vec4 c;\n{body}");
        build::parse(&source).expect("reads").0
    }

    #[test]
    fn a_loop_needs_a_way_out() {
        assert!(within_limits(&read("void main() { for (;;) {} }"), OWN_BUDGET).unwrap_err().contains("loop"));
        assert!(within_limits(&read("void main() { for (int i = 0; i < 4; i++) {} c = vec4(1.0); }"), OWN_BUDGET).is_ok());
    }

    #[test]
    fn inputs_and_outputs_beyond_an_effects_are_refused() {
        let extra = "layout(set = 0, binding = 9) uniform B { vec4 v; };\nvoid main() { c = v; }";
        assert!(within_limits(&read(extra), OWN_BUDGET).unwrap_err().contains("input"));
        let two = "layout(location = 1) out vec4 d;\nvoid main() { c = vec4(1.0); d = c; }";
        assert!(within_limits(&read(two), OWN_BUDGET).unwrap_err().contains("colour"));
    }

    #[test]
    fn the_work_is_counted_again_from_what_was_translated() {
        let nest = |n: u32| {
            format!(
                "void main() {{ float s = 0.0; for (int i = 0; i < {n}; i++) {{ for (int j = 0; j < {n}; j++) {{ for (int k = 0; k < {n}; k++) {{ s += 1.0; }} }} }} c = vec4(s); }}"
            )
        };
        assert!(within_limits(&read(&nest(8)), OWN_BUDGET).is_ok());
        assert!(within_limits(&read(&nest(64)), OWN_BUDGET).unwrap_err().contains("too long"));
        let down = "void main() { float s = 0.0; for (float i = 8.0; i >= 0.0; i -= 1.0) { s += i; } c = vec4(s); }";
        assert!(within_limits(&read(down), OWN_BUDGET).is_ok());
    }

    #[test]
    fn loops_in_functions_called_from_loops_are_counted_together() {
        let f = "float f(float x) { float s = x; for (int i = 0; i < 64; i++) { s += sin(s); } return s; }";
        let main =
            "void main() { float s = 0.0; for (int i = 0; i < 64; i++) { for (int j = 0; j < 8; j++) { s += f(s); } } c = vec4(s); }";
        assert!(within_limits(&read(&format!("{f}\n{main}")), OWN_BUDGET).unwrap_err().contains("too long"));
    }

    #[test]
    fn many_small_loops_one_after_another_are_added() {
        let many = "for (int i = 0; i < 64; i++) { s += sin(s); } ".repeat(400);
        let source = format!("void main() {{ float s = 0.0; {many} c = vec4(s); }}");
        assert!(within_limits(&read(&source), OWN_BUDGET).unwrap_err().contains("too long"));
    }

    #[test]
    fn turns_that_only_show_after_translation_are_counted_or_refused() {
        // The bound is a name, which the text check turns away and the translation knows.
        let named = "const int N = 1000; void main() { float s = 0.0; for (int i = 0; i < N; i++) { s += 1.0; } c = vec4(s); }";
        assert!(within_limits(&read(named), OWN_BUDGET).unwrap_err().contains("at most 64"));
        // One that no translation can tell.
        let unknown = "layout(set = 0, binding = 0) uniform B { vec4 v; }; void main() { float s = 0.0; for (int i = 0; i < int(v.x); i++) { s += 1.0; } c = vec4(s); }";
        assert!(within_limits(&read(unknown), OWN_BUDGET).unwrap_err().contains("can't be counted"));
    }
}
