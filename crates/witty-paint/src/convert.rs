//! Turns YUV planes, and HDR pictures, into the film's RGBA texture on the GPU, with `video.wgsl`. It is only made when a
//! film needs it: plain SDR RGBA is copied straight into the film's texture, as it always was.

use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState,
    ColorWrites, CommandEncoder, Device, Extent3d, FragmentState, LoadOp, Operations, PipelineLayoutDescriptor,
    PrimitiveState, Queue, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderModuleDescriptor, ShaderSource, ShaderStages, StoreOp, TexelCopyBufferLayout, Texture, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, VertexState,
};

use crate::video::{Eyes, Hdr, Pixels, Screen, Transfer, Video};

/// The film's texture, which this draws into and the scene then draws like a picture.
pub const FILM: TextureFormat = TextureFormat::Rgba8Unorm;
/// The same where the window is drawn in more than eight bits: colour as sRGB writes it, going on past 1 for what is
/// brighter than white and below 0 for colours past sRGB's.
pub const DEEP: TextureFormat = TextureFormat::Rgba16Float;

/// The light a screen's white stands for in a film, in nits (ITU-R BT.2408's reference white).
const WHITE: f32 = 203.0;
/// How bright a film gets that doesn't say.
const USUAL_PEAK: f32 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Rgba,
    Nv12,
    P010,
}

impl Layout {
    pub fn of(video: &Video) -> Self {
        match video.pixels {
            // One under the window never gets here.
            Pixels::Rgba(_) | Pixels::Under(_) => Self::Rgba,
            Pixels::Nv12(_) => Self::Nv12,
            Pixels::P010(_) => Self::P010,
            Pixels::Held(held) => {
                if held.ten_bit() {
                    Self::P010
                } else {
                    Self::Nv12
                }
            }
        }
    }

    /// Whether the frame can go into the film's texture as it is.
    pub fn needs_conversion(video: &Video) -> bool {
        Self::of(video) != Self::Rgba
            || video.hdr.is_some()
            || video.placement.anaglyph.is_some()
            || video.placement.effects.is_some()
    }

    /// The textures' formats and their sizes in texels for a frame of this size: Y (or the picture), then chroma.
    fn textures(self, width: u32, height: u32) -> [(TextureFormat, u32, u32); 2] {
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        match self {
            Self::Rgba => [(TextureFormat::Rgba8Unorm, width, height), (TextureFormat::Rgba8Unorm, 1, 1)],
            Self::Nv12 => [(TextureFormat::R8Unorm, width, height), (TextureFormat::Rg8Unorm, cw, ch)],
            Self::P010 => [(TextureFormat::R8Unorm, width * 2, height), (TextureFormat::Rgba8Unorm, cw, ch)],
        }
    }

    /// The widest texture a frame of this size needs.
    pub fn widest(self, width: u32, height: u32) -> u32 {
        self.textures(width, height).iter().map(|(_, w, h)| *w.max(h)).max().unwrap_or(0)
    }
}

pub struct Converter {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    uniforms: Buffer,
    film: TextureFormat,
}

/// A frame's planes on the GPU.
pub struct Source {
    layout: Layout,
    a: Texture,
    b: Option<Texture>,
    group: BindGroup,
    /// The textures are the decoder's own picture: nothing is written in them, and the next picture has others.
    lent: bool,
}

impl Converter {
    /// `film` is the format of the textures it draws into: [`FILM`] or [`DEEP`].
    pub fn new(device: &Device, film: TextureFormat) -> Self {
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("video"),
            source: ShaderSource::Wgsl(include_str!("video.wgsl").into()),
        });
        let texture = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                texture(2),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("video"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState { format: film, blend: None, write_mask: ColorWrites::ALL })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 160,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, uniforms, film }
    }

    pub fn film(&self) -> TextureFormat {
        self.film
    }

    /// Textures for frames of this layout and size.
    pub fn source(&self, device: &Device, layout: Layout, width: u32, height: u32) -> Source {
        let [a, b] = layout.textures(width, height).map(|(format, width, height)| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        self.bound(device, layout, a, b, false)
    }

    /// The decoder's own picture, as [`crate::Held::textures`] gives it.
    pub fn lent(&self, device: &Device, layout: Layout, [a, b]: [Texture; 2]) -> Source {
        self.bound(device, layout, a, b, true)
    }

    fn bound(&self, device: &Device, layout: Layout, a: Texture, b: Texture, lent: bool) -> Source {
        let view = |texture: &Texture| texture.create_view(&TextureViewDescriptor::default());
        let (a_view, b_view) = (view(&a), view(&b));
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                BindGroupEntry { binding: 0, resource: self.uniforms.as_entire_binding() },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&a_view) },
                // The picture itself is all an RGBA frame has, so its second slot is never read.
                BindGroupEntry { binding: 2, resource: BindingResource::TextureView(&b_view) },
            ],
        });
        Source { layout, a, b: (layout != Layout::Rgba).then_some(b), group, lent }
    }

    /// Writes the frame's bytes into `source`, and draws the converted frame into `film`.
    pub fn convert(
        &self,
        source: &Source,
        video: &Video,
        screen: Screen,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        film: &TextureView,
    ) {
        let (w, h) = (video.width, video.height);
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let write = |texture: &Texture, bytes: &[u8], stride: usize, width: u32, height: u32| {
            let size = Extent3d { width, height, depth_or_array_layers: 1 };
            let rows = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride as u32), rows_per_image: None };
            queue.write_texture(texture.as_image_copy(), bytes, rows, size);
        };
        let (hdr, peak) = match video.hdr {
            None => (0.0, 0.0),
            Some(Hdr { transfer: Transfer::Pq, .. }) => (1.0, 0.0),
            Some(Hdr { transfer: Transfer::Hlg, peak_nits, .. }) => (2.0, peak_nits.unwrap_or(0.0)),
        };
        match (video.pixels, &source.b) {
            (Pixels::Rgba(bytes), _) => write(&source.a, bytes, w as usize * 4, w, h),
            (Pixels::Nv12(p), Some(b)) => {
                write(&source.a, p.y, p.y_stride, w, h);
                write(b, p.uv, p.uv_stride, cw, ch);
            }
            (Pixels::P010(p), Some(b)) => {
                write(&source.a, p.y, p.y_stride, w * 2, h);
                write(b, p.uv, p.uv_stride, cw, ch);
            }
            (Pixels::Held(_), Some(_)) if source.lent => {}
            // It is shown under the window, or its textures are missing.
            (Pixels::Under(_) | Pixels::Held(_), _) | (_, None) => return,
        }
        let layout = match source.layout {
            Layout::Rgba => 0.0,
            Layout::Nv12 => 1.0,
            Layout::P010 if source.lent => 3.0,
            Layout::P010 => 2.0,
        };
        let matrix = video.coefficients();
        let mut block = [0.0_f32; 40];
        for (column, out) in block[..16].chunks_mut(4).enumerate() {
            for (row, out) in out.iter_mut().enumerate() {
                *out = matrix[row][column];
            }
        }
        let eyes = match video.placement.anaglyph {
            None => 0.0,
            Some(Eyes::SideBySide) => 1.0,
            Some(Eyes::OverUnder) => 2.0,
        };
        block[16..20].copy_from_slice(&[layout, hdr, peak, eyes]);
        if let Some(e) = video.placement.effects {
            block[20..36].copy_from_slice(&[
                e.out[0] as f32,
                e.out[1] as f32,
                e.crop[0],
                e.crop[1],
                1.0,
                f32::from(e.sample),
                e.curve,
                e.glow,
                e.scanlines,
                e.grid,
                e.mask,
                e.vignette,
                e.contrast,
                e.brightness,
                e.saturation,
                e.gamma,
            ]);
        }
        if let (Some(hdr), Screen::Bright { headroom }, true) = (video.hdr, screen, self.film == DEEP) {
            let peak = hdr.peak_nits.filter(|peak| *peak > 0.0).unwrap_or(USUAL_PEAK).clamp(WHITE, 10_000.0);
            let headroom = if headroom.is_finite() { headroom.max(1.0) } else { 1.0 };
            block[36..].copy_from_slice(&[WHITE, headroom * WHITE, peak, 0.0]);
        }
        queue.write_buffer(&self.uniforms, 0, &block.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("video"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: film,
                depth_slice: None,
                resolve_target: None,
                ops: Operations { load: LoadOp::Clear(wgpu::Color::BLACK), store: StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &source.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
