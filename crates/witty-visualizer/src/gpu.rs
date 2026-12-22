//! Draws an effect into a texture with wgpu: the effect, then (while one gives way to the next) the transition over two
//! pictures, then the flash guard and its present pass. The guard is always on; there is no setting that skips it.
//!
//! The layout follows the module's own files: one uniform block at binding 0 (208 bytes, std140), `iAudio` at 1, `iPrev`
//! at 2 and a linear clamped sampler at 3 for an effect; for a transition `iA`, `iB` and the sampler; for the guard the
//! picture, the memory of the last frame, and a linear and a nearest sampler.

use std::collections::HashMap;
use std::sync::Arc;

use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, CommandEncoder, Device,
    Extent3d, FilterMode, Queue, RenderPipeline, Sampler, SamplerBindingType, ShaderStages, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDimension,
};
use witty_visualizer_core::analysis::{AUDIO_ROWS, SPECTRUM_BINS};
use witty_visualizer_core::uniforms::{UNIFORM_BYTES, Uniforms};

use crate::data::Pack;
use crate::session::Plan;

/// The smallest picture drawn, so a tiny slot or a low share never makes a texture of nothing.
const SMALLEST: u32 = 16;
/// The pictures are 8 bits a colour, as the module's guard and transitions are made for.
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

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

struct Targets {
    size: (u32, u32),
    layers: [Layer; 2],
    current: usize,
    mixed: Target,
    memory: [Target; 2],
    memory_flip: usize,
    out: Target,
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

impl Targets {
    fn new(device: &Device, queue: &Queue, pack: &Pack, (width, height): (u32, u32)) -> Self {
        let layer = || Layer {
            ping: [Target::new(device, width, height), Target::new(device, width, height)],
            flip: 0,
            effect: None,
        };
        let (tiles_w, tiles_h) = pack.guard.tiles;
        let targets = Self {
            size: (width, height),
            layers: [layer(), layer()],
            current: 0,
            mixed: Target::new(device, width, height),
            memory: [Target::new(device, tiles_w, tiles_h), Target::new(device, tiles_w, tiles_h)],
            memory_flip: 0,
            out: Target::new(device, width, height),
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        for target in targets.layers.iter().flat_map(|layer| &layer.ping).chain(&targets.memory) {
            clear(&mut encoder, &target.view);
        }
        queue.submit([encoder.finish()]);
        targets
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
    effects: HashMap<usize, RenderPipeline>,
    transitions: HashMap<usize, RenderPipeline>,
    guard_pass: RenderPipeline,
    present_pass: RenderPipeline,
    targets: Option<Targets>,
}

impl Renderer {
    pub fn new(device: &Device, queue: &Queue, pack: Arc<Pack>) -> Self {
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
        let pipeline = |source: &str, layout: &BindGroupLayout| pipeline(device, source, layout);
        let guard_pass = pipeline(&pack.guard.guard, &guard_layout);
        let present_pass = pipeline(&pack.guard.present, &guard_layout);
        Self {
            queue: queue.clone(),
            audio_view: audio.create_view(&wgpu::TextureViewDescriptor::default()),
            audio,
            linear: sampler(FilterMode::Linear),
            nearest: sampler(FilterMode::Nearest),
            frame_buffers: [buffer(UNIFORM_BYTES), buffer(UNIFORM_BYTES)],
            mix_buffer: buffer(32),
            guard_buffer: buffer(32),
            effects: HashMap::new(),
            transitions: HashMap::new(),
            guard_pass,
            present_pass,
            targets: None,
            effect_layout,
            mix_layout,
            guard_layout,
            device: device.clone(),
            pack,
        }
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

    /// Lets go of every texture, for when nothing is showing. The programs stay, as they cost nothing while idle.
    pub fn release(&mut self) {
        self.targets = None;
    }

    /// Draws one frame, `width` by `height` pixels before the plan's share is taken, and gives the picture.
    pub fn draw(&mut self, plan: &Plan<'_>, width: u32, height: u32) -> &TextureView {
        let size = (
            ((f64::from(width) * plan.scale).round() as u32).max(SMALLEST),
            ((f64::from(height) * plan.scale).round() as u32).max(SMALLEST),
        );
        if self.targets.as_ref().is_none_or(|targets| targets.size != size) {
            self.targets = Some(Targets::new(&self.device, &self.queue, &self.pack, size));
        }
        // Programs are made the first time an effect is shown.
        let mut wanted = vec![plan.effect];
        wanted.extend(plan.fading.iter().map(|fading| fading.effect));
        for index in wanted {
            if !self.effects.contains_key(&index) {
                let source = self.pack.source(&self.pack.effects[index].id).unwrap_or_default();
                let made = pipeline(&self.device, &source, &self.effect_layout);
                self.effects.insert(index, made);
            }
        }
        if let Some(fading) = &plan.fading
            && !self.transitions.contains_key(&fading.transition)
        {
            let made = pipeline(&self.device, &self.pack.transitions[fading.transition].wgsl, &self.mix_layout);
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
        let targets = self.targets.as_mut().expect("made above");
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
            run(&mut encoder, &self.effects[effect], &bind, &layer.ping[next].view);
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

        // The flash guard: look, remember, then show with what flashes held back.
        let mut block = [0u8; 32];
        let values = [plan.dt, plan.guard.dead_band as f32, plan.guard.rise as f32, 0.0, w, h, w / h, 0.0];
        for (at, value) in values.iter().enumerate() {
            block[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        self.queue.write_buffer(&self.guard_buffer, 0, &block);
        let (before, after) = (targets.memory_flip, 1 - targets.memory_flip);
        let guard_bind = |memory: &TextureView| {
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
        run(&mut encoder, &self.guard_pass, &guard_bind(&targets.memory[before].view), &targets.memory[after].view);
        run(&mut encoder, &self.present_pass, &guard_bind(&targets.memory[after].view), &targets.out.view);
        targets.memory_flip = after;
        self.queue.submit([encoder.finish()]);
        &self.targets.as_ref().expect("made above").out.view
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
