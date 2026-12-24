//! Draws an effect into a texture with wgpu: the effect, then (while one gives way to the next) the transition over two
//! pictures, then the flash guard's three passes. The guard is always on; there is no setting that skips it, and a
//! [`Renderer`] that can't make or prove it is never used.
//!
//! The layout follows the module's own files: one uniform block at binding 0 (208 bytes, std140), `iAudio` at 1, `iPrev`
//! at 2 and a linear clamped sampler at 3 for an effect; for a transition `iA`, `iB` and the sampler; for the guard's
//! passes a picture, the memory of the last frame, and a linear and a nearest sampler.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};

use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, CommandEncoder, Device,
    Extent3d, FilterMode, Queue, RenderPipeline, Sampler, SamplerBindingType, ShaderStages, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDimension,
};
use witty_visualizer_core::analysis::{AUDIO_ROWS, SPECTRUM_BINS};
use witty_visualizer_core::guard::{self, GuardFault, Language, Programs, Proof, Proved};
use witty_visualizer_core::session::Plan;
use witty_visualizer_core::uniforms::{UNIFORM_BYTES, Uniforms};

use crate::data::Pack;

/// The pictures are 8 bits a colour, as the module's guard and transitions are made for.
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Brings an effect's last picture to another size, as the web's player does: the colours scaled, and the alpha, where an
/// effect may keep numbers (Horizon Run's ground), pixel for pixel. Those are counted from the bottom left, where the
/// effects' own coordinates start; `size` is the new size.
const CARRY: &str = "
@group(0) @binding(0) var<uniform> size: vec4<f32>;
@group(0) @binding(1) var last: texture_2d<f32>;
@group(0) @binding(3) var smooth_: sampler;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u), 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let most = vec2<i32>(textureDimensions(last)) - 1;
    let from_left = min(i32(at.x), most.x);
    let from_bottom = min(i32(size.y - at.y), most.y);
    let kept = textureLoad(last, vec2<i32>(from_left, most.y - from_bottom), 0).a;
    return vec4<f32>(textureSampleLevel(last, smooth_, at.xy / size.xy, 0.0).rgb, kept);
}
";

struct Target {
    texture: Texture,
    view: TextureView,
}

impl Target {
    fn new(device: &Device, width: u32, height: u32) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("visualizer"),
            size: Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { texture, view }
    }
}

/// One effect's picture, and the one before it for an effect that reads its own last frame.
struct Layer {
    ping: [Target; 2],
    flip: usize,
    effect: Option<usize>,
}

/// The pictures that follow the slot's size.
struct Targets {
    size: (u32, u32),
    layers: [Layer; 2],
    current: usize,
    mixed: Target,
    out: Target,
}

/// What the flash guard remembers. It is kept apart from [`Targets`]: a new size must not empty it, or a resize would
/// be a way past the guard.
struct Guarding {
    reduced: Target,
    memory: [Target; 2],
    flip: usize,
}

fn clear(encoder: &mut CommandEncoder, view: &TextureView) {
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    }));
}

/// The guard's memory starts as zeros, all four channels of it.
fn zero(encoder: &mut CommandEncoder, view: &TextureView) {
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    }));
}

impl Guarding {
    fn new(device: &Device, queue: &Queue) -> Self {
        let tiles = || Target::new(device, guard::TILES.0, guard::TILES.1);
        let guarding = Self {
            reduced: Target::new(device, guard::REDUCED.0, guard::REDUCED.1),
            memory: [tiles(), tiles()],
            flip: 0,
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for target in &guarding.memory {
            zero(&mut encoder, &target.view);
        }
        queue.submit([encoder.finish()]);
        guarding
    }
}

impl Targets {
    fn new(device: &Device, queue: &Queue, (width, height): (u32, u32)) -> Self {
        let layer = || Layer {
            ping: [Target::new(device, width, height), Target::new(device, width, height)],
            flip: 0,
            effect: None,
        };
        let targets = Self {
            size: (width, height),
            layers: [layer(), layer()],
            current: 0,
            mixed: Target::new(device, width, height),
            out: Target::new(device, width, height),
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for target in targets.layers.iter().flat_map(|layer| &layer.ping) {
            clear(&mut encoder, &target.view);
        }
        queue.submit([encoder.finish()]);
        targets
    }
}

/// Runs `make`, and says what the graphics card refused in it instead of letting it take the app down.
fn scoped<T>(device: &Device, make: impl FnOnce() -> T) -> Result<T, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make();
    match pollster::block_on(scope.pop()) {
        Some(error) => Err(error.to_string()),
        None => Ok(made),
    }
}

fn entry(binding: u32, ty: BindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry { binding, visibility: ShaderStages::FRAGMENT | ShaderStages::VERTEX, ty, count: None }
}

fn texture_entry(binding: u32) -> BindGroupLayoutEntry {
    entry(
        binding,
        BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
    )
}

fn uniform_entry(binding: u32) -> BindGroupLayoutEntry {
    entry(
        binding,
        BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
    )
}

fn sampler_entry(binding: u32) -> BindGroupLayoutEntry {
    entry(binding, BindingType::Sampler(SamplerBindingType::Filtering))
}

/// One effect's program, made the first time it is shown.
struct Slot {
    source: String,
    pipeline: Option<RenderPipeline>,
}

/// Draws the visualizer's pictures on one device.
pub struct Renderer {
    device: Device,
    queue: Queue,
    pack: Arc<Pack>,
    effect_layout: BindGroupLayout,
    mix_layout: BindGroupLayout,
    guard_layout: BindGroupLayout,
    linear: Sampler,
    nearest: Sampler,
    audio: Texture,
    audio_view: TextureView,
    frame_buffers: [Buffer; 2],
    mix_buffer: Buffer,
    guard_buffer: Buffer,
    /// In the order of the session's effects, as a plan names them by their place.
    effects: Vec<Slot>,
    transitions: HashMap<usize, RenderPipeline>,
    /// [`CARRY`], made the first time the size changes.
    carry: Option<RenderPipeline>,
    reduce_pass: RenderPipeline,
    guard_pass: RenderPipeline,
    present_pass: RenderPipeline,
    guarding: Option<Guarding>,
    targets: Option<Targets>,
}

impl Renderer {
    /// Fails when the flash guard's passes can't be made here. Call [`Renderer::prove`] before anything is drawn.
    pub fn new(device: &Device, queue: &Queue, pack: Arc<Pack>) -> Result<Self, GuardFault> {
        let layout = |entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries })
        };
        let effect_layout = layout(&[uniform_entry(0), texture_entry(1), texture_entry(2), sampler_entry(3)]);
        let mix_layout = layout(&[uniform_entry(0), texture_entry(1), texture_entry(2), sampler_entry(3)]);
        let guard_layout =
            layout(&[uniform_entry(0), texture_entry(1), texture_entry(2), sampler_entry(3), sampler_entry(4)]);
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let audio = device.create_texture(&TextureDescriptor {
            label: Some("iAudio"),
            size: Extent3d { width: SPECTRUM_BINS as u32, height: AUDIO_ROWS as u32, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let buffer = |size: usize| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size: size as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let programs = Programs::new(Language::Wgsl);
        let [reduce_pass, guard_pass, present_pass] = scoped(device, || {
            [programs.reduce, programs.guard, programs.present].map(|source| pipeline(device, source, &guard_layout))
        })
        .map_err(|why| GuardFault(format!("the flash guard can't be made on this device: {why}")))?;
        let effects = pack.shaders().iter().map(|source| Slot { source: source.clone(), pipeline: None }).collect();
        Ok(Self {
            queue: queue.clone(),
            audio_view: audio.create_view(&wgpu::TextureViewDescriptor::default()),
            audio,
            linear: sampler(FilterMode::Linear),
            nearest: sampler(FilterMode::Nearest),
            frame_buffers: [buffer(UNIFORM_BYTES), buffer(UNIFORM_BYTES)],
            mix_buffer: buffer(32),
            guard_buffer: buffer(32),
            effects,
            transitions: HashMap::new(),
            carry: None,
            reduce_pass,
            guard_pass,
            present_pass,
            guarding: Some(Guarding::new(device, queue)),
            targets: None,
            effect_layout,
            mix_layout,
            guard_layout,
            device: device.clone(),
            pack,
        })
    }

    /// The device it draws with: after a lost one there is another, and all of this is made and proved again.
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Runs the core's proof through the three passes, with a memory of its own, and reads back what comes out.
    pub fn prove(&self) -> Result<Proved, GuardFault> {
        scoped(&self.device, || self.proof())
            .map_err(|why| GuardFault(format!("the flash guard can't run on this device: {why}")))?
    }

    fn proof(&self) -> Result<Proved, GuardFault> {
        let (width, height) = guard::PROOF_SIZE;
        let picture = Target::new(&self.device, width, height);
        let shown = Target::new(&self.device, width, height);
        let mut guarding = Guarding::new(&self.device, &self.queue);
        // 256 bytes a row is what a copy to a buffer asks for, which 64 pixels are.
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("visualizer proof"),
            size: u64::from(row * height),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let extent = Extent3d { width, height, depth_or_array_layers: 1 };
        let mut proof = Proof::new();
        while let Some(pixels) = proof.picture() {
            self.queue.write_texture(
                picture.texture.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
                extent,
            );
            self.queue.write_buffer(&self.guard_buffer, 0, &proof.block());
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            self.guarded(&mut encoder, &picture.view, &mut guarding, &shown.view);
            encoder.copy_texture_to_buffer(
                shown.texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(height),
                    },
                },
                extent,
            );
            self.queue.submit([encoder.finish()]);
            proof.shown(&self.read_back(&buffer, row, width, height)?)?;
        }
        proof.finish()
    }

    fn read_back(&self, buffer: &Buffer, row: u32, width: u32, height: u32) -> Result<Vec<u8>, GuardFault> {
        let fault = || GuardFault("the flash guard's picture couldn't be read back".into());
        let (done, mapped) = mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(done.send(result)));
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|_| fault())?;
        mapped.recv().map_err(|_| fault())?.map_err(|_| fault())?;
        let rgba = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|_| fault())?
            .chunks(row as usize)
            .take(height as usize)
            .flat_map(|line| line.iter().take(width as usize * 4).copied())
            .collect();
        buffer.unmap();
        Ok(rgba)
    }

    /// The three passes: the picture averaged, each tile's gain worked out with what is remembered, and the picture
    /// held back by it into `out`.
    fn guarded(&self, encoder: &mut CommandEncoder, picture: &TextureView, guarding: &mut Guarding, out: &TextureView) {
        let (before, after) = (guarding.flip, 1 - guarding.flip);
        let bind = |picture: &TextureView, memory: &TextureView| {
            self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.guard_layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: self.guard_buffer.as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(picture) },
                    BindGroupEntry { binding: 2, resource: BindingResource::TextureView(memory) },
                    BindGroupEntry { binding: 3, resource: BindingResource::Sampler(&self.linear) },
                    BindGroupEntry { binding: 4, resource: BindingResource::Sampler(&self.nearest) },
                ],
            })
        };
        let memory = [&guarding.memory[before].view, &guarding.memory[after].view];
        run(encoder, &self.reduce_pass, &bind(picture, memory[0]), &guarding.reduced.view);
        run(encoder, &self.guard_pass, &bind(&guarding.reduced.view, memory[0]), memory[1]);
        run(encoder, &self.present_pass, &bind(picture, memory[1]), out);
        guarding.flip = after;
    }

    /// The finished picture, once something has been drawn.
    pub fn picture(&self) -> Option<&Texture> {
        self.targets.as_ref().map(|targets| &targets.out.texture)
    }

    /// The finished picture's view, to give to the painter.
    pub fn view(&self) -> Option<&TextureView> {
        self.targets.as_ref().map(|targets| &targets.out.view)
    }

    /// Its size in pixels.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.targets.as_ref().map(|targets| targets.size)
    }

    /// Lets go of the program of an effect that was taken out; those after it move down by one, as in the session.
    pub fn forget(&mut self, index: usize) {
        if index < self.effects.len() {
            self.effects.remove(index);
        }
        if let Some(targets) = &mut self.targets {
            for layer in &mut targets.layers {
                layer.effect = None;
            }
        }
    }

    /// Draws one frame at `size` pixels (the session's `picture_size`, which the guard sees all of) and gives the
    /// picture. On a failure nothing new is shown, and the caller turns the visualizer off.
    pub fn draw(&mut self, plan: &Plan<'_>, size: (u32, u32)) -> Result<&TextureView, String> {
        let size = (size.0.clamp(1, guard::LARGEST.0), size.1.clamp(1, guard::LARGEST.1));
        let device = self.device.clone();
        scoped(&device, || self.frame(plan, size))??;
        self.targets.as_ref().map(|targets| &targets.out.view).ok_or_else(|| "nothing was drawn".to_owned())
    }

    /// What the effects remember of their last pictures goes on at the new size. The flash guard's own memory is not here:
    /// see [`Guarding`].
    fn carry_over(&mut self, last: &Targets, fresh: &mut Targets) {
        let program = self.carry.get_or_insert_with(|| pipeline(&self.device, CARRY, &self.mix_layout));
        let mut block = [0u8; 32];
        for (at, value) in [fresh.size.0 as f32, fresh.size.1 as f32].iter().enumerate() {
            block[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        self.queue.write_buffer(&self.mix_buffer, 0, &block);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for (from, to) in last.layers.iter().zip(&mut fresh.layers) {
            to.effect = from.effect;
            if from.effect.is_none() {
                continue;
            }
            let picture = BindingResource::TextureView(&from.ping[from.flip].view);
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.mix_layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: self.mix_buffer.as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: picture.clone() },
                    BindGroupEntry { binding: 2, resource: picture },
                    BindGroupEntry { binding: 3, resource: BindingResource::Sampler(&self.linear) },
                ],
            });
            run(&mut encoder, program, &bind, &to.ping[to.flip].view);
        }
        fresh.current = last.current;
        self.queue.submit([encoder.finish()]);
    }

    fn frame(&mut self, plan: &Plan<'_>, size: (u32, u32)) -> Result<(), String> {
        if self.targets.as_ref().is_none_or(|targets| targets.size != size) {
            let mut fresh = Targets::new(&self.device, &self.queue, size);
            if let Some(last) = self.targets.take() {
                self.carry_over(&last, &mut fresh);
            }
            self.targets = Some(fresh);
        }
        // Programs are made the first time an effect is shown.
        let mut wanted = vec![plan.effect];
        wanted.extend(plan.fading.iter().map(|fading| fading.effect));
        for index in wanted {
            let slot = self.effects.get_mut(index).ok_or("an effect that isn't here was asked for")?;
            if slot.pipeline.is_none() {
                slot.pipeline = Some(pipeline(&self.device, &slot.source, &self.effect_layout));
            }
        }
        if let Some(fading) = &plan.fading
            && !self.transitions.contains_key(&fading.transition)
        {
            let source = self.pack.transitions().get(fading.transition).ok_or("a transition that isn't here")?;
            let made = pipeline(&self.device, source, &self.mix_layout);
            self.transitions.insert(fading.transition, made);
        }

        self.queue.write_texture(
            self.audio.as_image_copy(),
            plan.audio,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SPECTRUM_BINS as u32),
                rows_per_image: Some(AUDIO_ROWS as u32),
            },
            Extent3d { width: SPECTRUM_BINS as u32, height: AUDIO_ROWS as u32, depth_or_array_layers: 1 },
        );
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let targets = self.targets.as_mut().ok_or("nothing to draw on")?;
        let (w, h) = (size.0 as f32, size.1 as f32);

        // A new effect gets a clean layer; the one it replaces stays to fade out.
        if targets.layers[targets.current].effect != Some(plan.effect) {
            targets.current = 1 - targets.current;
            let layer = &mut targets.layers[targets.current];
            layer.effect = Some(plan.effect);
            layer.flip = 0;
            for target in &layer.ping {
                clear(&mut encoder, &target.view);
            }
        }
        let other = 1 - targets.current;
        let fading = plan.fading.as_ref().filter(|fading| targets.layers[other].effect == Some(fading.effect));
        if fading.is_none() {
            targets.layers[other].effect = None;
        }

        let uniforms_for = |seed: Option<f32>| {
            let mut uniforms: Uniforms = plan.uniforms;
            uniforms.width = w;
            uniforms.height = h;
            if let Some(seed) = seed {
                uniforms.seed = seed;
            }
            uniforms.to_std140_bytes()
        };
        let mut order = vec![(targets.current, plan.effect, uniforms_for(None))];
        if let Some(fading) = fading {
            order.push((other, fading.effect, uniforms_for(Some(fading.seed))));
        }
        for (slot, (layer_at, effect, bytes)) in order.iter().enumerate() {
            self.queue.write_buffer(&self.frame_buffers[slot], 0, bytes);
            let layer = &mut targets.layers[*layer_at];
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.effect_layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: self.frame_buffers[slot].as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&self.audio_view) },
                    BindGroupEntry { binding: 2, resource: BindingResource::TextureView(&layer.ping[layer.flip].view) },
                    BindGroupEntry { binding: 3, resource: BindingResource::Sampler(&self.linear) },
                ],
            });
            let next = 1 - layer.flip;
            let program = self.effects[*effect].pipeline.as_ref().ok_or("an effect with no program")?;
            run(&mut encoder, program, &bind, &layer.ping[next].view);
            layer.flip = next;
        }

        // The picture to guard: the effect, or the effect and the one leaving, blended.
        let shown = &targets.layers[targets.current];
        let mut picture = &shown.ping[shown.flip].view;
        if let Some(fading) = fading {
            let old = &targets.layers[other];
            let mut block = [0u8; 32];
            let values = [fading.progress.clamp(0.0, 1.0), 0.0, 0.0, 0.0, w, h, w / h, 0.0];
            for (at, value) in values.iter().enumerate() {
                block[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            self.queue.write_buffer(&self.mix_buffer, 0, &block);
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &self.mix_layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: self.mix_buffer.as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&old.ping[old.flip].view) },
                    BindGroupEntry { binding: 2, resource: BindingResource::TextureView(picture) },
                    BindGroupEntry { binding: 3, resource: BindingResource::Sampler(&self.linear) },
                ],
            });
            run(&mut encoder, &self.transitions[&fading.transition], &bind, &targets.mixed.view);
            picture = &targets.mixed.view;
        }

        // The flash guard, over whatever was made.
        self.queue.write_buffer(&self.guard_buffer, 0, &guard::block(plan.guard, plan.dt, size.0, size.1));
        let picture = picture.clone();
        let out = targets.out.view.clone();
        // The memory is taken out for the passes, which borrow the rest of the renderer, and put back.
        let Some(mut guarding) = self.guarding.take() else { return Err("the flash guard is gone".to_owned()) };
        self.guarded(&mut encoder, &picture, &mut guarding, &out);
        self.guarding = Some(guarding);
        self.queue.submit([encoder.finish()]);
        Ok(())
    }
}

fn run(encoder: &mut CommandEncoder, pipeline: &RenderPipeline, bind: &BindGroup, target: &TextureView) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind, &[]);
    pass.draw(0..3, 0..1);
}

fn pipeline(device: &Device, source: &str, layout: &BindGroupLayout) -> RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
