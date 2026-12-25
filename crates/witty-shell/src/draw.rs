//! Gets a painted scene onto the window: with the GPU, or without one.

use std::num::NonZeroU32;
use std::sync::Arc;

#[cfg(not(vega))]
use wgpu::{CompositeAlphaMode, CurrentSurfaceTexture, PresentMode, TextureFormat, TextureUsages};
use winit::window::Window;
#[cfg(not(vega))]
use witty_paint::Gpu;
use witty_paint::{Handles, Marks, Pictures, Text, Video, Views};
use witty_scene::Scene;

#[cfg(vega)]
use crate::draw_host::WithGpu;

type Shared = Arc<dyn Window>;

/// What came of drawing a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Done,
    /// It's there, but pictures are still on their way to the GPU.
    More,
    /// The window wasn't ready: draw again at once.
    #[cfg_attr(vega, allow(dead_code))]
    Again,
    /// The window wasn't ready and won't be for a moment. Trying again at once would keep the processor busy.
    #[cfg_attr(vega, allow(dead_code))]
    Later,
    /// Nobody can see the window. The system says when that changes.
    OutOfSight,
}

pub enum Drawing {
    Gpu(Box<WithGpu>),
    Memory(softbuffer::Surface<Shared, Shared>),
}

#[cfg(not(vega))]
pub struct WithGpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    painter: Gpu,
    #[cfg(target_vendor = "apple")]
    bright: Bright,
}

/// What a film with more in it than eight bits is drawn with.
#[cfg(target_vendor = "apple")]
struct Bright {
    adapter: wgpu::Adapter,
    /// Whether the window can be deep, and also bright.
    can: (bool, bool),
    /// The window's own format, for everything else.
    plain: TextureFormat,
    screen: witty_paint::Screen,
}

impl Drawing {
    /// Finds the best way to draw that works here. `WITTY_DRAW=memory` skips the GPU.
    pub fn new(window: &Shared) -> Result<Self, String> {
        if std::env::var("WITTY_DRAW").as_deref() != Ok("memory") {
            match pollster::block_on(WithGpu::new(window)) {
                Ok(gpu) => return Ok(Self::Gpu(Box::new(gpu))),
                Err(error) => log::warn!("Drawing without a GPU: {error}"),
            }
        }
        let context = softbuffer::Context::new(window.clone()).map_err(|error| error.to_string())?;
        softbuffer::Surface::new(&context, window.clone()).map(Self::Memory).map_err(|error| error.to_string())
    }

    /// Whether the GPU draws, and which.
    pub fn describe(&self) -> String {
        match self {
            Self::Gpu(gpu) => gpu.describe(),
            Self::Memory(_) => "memory".into(),
        }
    }

    /// The GPU's device and queue, for an app that draws textures of its own.
    pub fn handles(&self) -> Option<Handles> {
        match self {
            Self::Gpu(gpu) => Some(Handles { device: gpu.device.clone(), queue: gpu.queue.clone() }),
            Self::Memory(_) => None,
        }
    }

    /// Draws a scene, and the film's newest picture where the scene has its video.
    #[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the window")]
    pub fn draw(
        &mut self,
        window: &Shared,
        scene: &Scene,
        scale: f32,
        marks: Marks,
        text: &mut Text,
        pictures: &mut Pictures,
        video: Option<Video<'_>>,
        views: &Views,
        seen: f32,
    ) -> Result<Drawn, String> {
        let size = window.surface_size();
        let (Some(width), Some(height)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(Drawn::OutOfSight);
        };
        match self {
            Self::Gpu(gpu) => {
                gpu.draw(window, (width.get(), height.get()), scene, scale, marks, text, pictures, video, views, seen)
            }
            Self::Memory(surface) => {
                surface.resize(width, height).map_err(|error| error.to_string())?;
                let picture = witty_paint::render_at(scene, scale, marks, text, pictures, video, views, seen);
                let mut buffer = surface.buffer_mut().map_err(|error| error.to_string())?;
                let across = width.get() as usize;
                let rows = picture.data().chunks(usize::from(picture.width()));
                for (to, from) in buffer.chunks_mut(across).zip(rows) {
                    for (to, from) in to.iter_mut().zip(from) {
                        *to = u32::from(from.r) << 16 | u32::from(from.g) << 8 | u32::from(from.b);
                    }
                }
                window.pre_present_notify();
                buffer.present().map_err(|error| error.to_string())?;
                Ok(Drawn::Done)
            }
        }
    }
}

#[cfg(not(vega))]
impl WithGpu {
    fn describe(&self) -> String {
        format!("GPU, {:?}, {:?}", self.config.format, self.config.alpha_mode)
    }

    async fn new(window: &Shared) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|error| error.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                // The weaker of two GPUs is plenty, and saves the battery.
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
                compatible_surface: Some(&surface),
            })
            .await
            .map_err(|error| error.to_string())?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            // A GPU pretended by the processor is slower than drawing with the processor ourselves.
            return Err(format!("{} isn't a real one", info.name));
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|error| error.to_string())?;

        let can = surface.get_capabilities(&adapter);
        // Vello blends in the colours as they're written, so the surface mustn't convert them.
        let format = [TextureFormat::Bgra8Unorm, TextureFormat::Rgba8Unorm]
            .into_iter()
            .find(|format| can.formats.contains(format))
            .ok_or("no colour format that works")?;
        // Video goes under the window's drawing, so it has to let what's below show.
        let alpha_mode =
            [CompositeAlphaMode::PreMultiplied, CompositeAlphaMode::PostMultiplied, CompositeAlphaMode::Inherit]
                .into_iter()
                .find(|mode| can.alpha_modes.contains(mode))
                .unwrap_or(CompositeAlphaMode::Auto);
        let size = window.surface_size();
        let config = wgpu::SurfaceConfiguration {
            usage: TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: PresentMode::AutoVsync,
            desired_maximum_frame_latency: 1,
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        let painter = Gpu::new(&device, &queue, format, config.width, config.height);
        #[cfg(target_vendor = "apple")]
        let bright =
            Bright { can: crate::bright::abilities(&can), adapter, plain: format, screen: witty_paint::Screen::Plain };
        Ok(Self {
            surface,
            device,
            queue,
            config,
            painter,
            #[cfg(target_vendor = "apple")]
            bright,
        })
    }

    /// Makes the window as deep and as bright as its film, and as it was once that is gone.
    #[cfg(target_vendor = "apple")]
    fn suit(&mut self, window: &Shared, video: Option<&Video<'_>>) {
        use witty_paint::Screen;

        let Bright { adapter, can, plain, screen: was } = &mut self.bright;
        let headroom = || crate::bright::headroom(&self.surface, adapter, &**window);
        let screen = crate::bright::screen_for(video, *can, headroom);
        if screen == *was {
            return;
        }
        // More or less light needs no other window.
        if std::mem::discriminant(&screen) != std::mem::discriminant(was) {
            self.config.format = if screen == Screen::Plain { *plain } else { crate::bright::DEEP };
            self.config.color_space = crate::bright::space(screen);
            self.surface.configure(&self.device, &self.config);
            crate::bright::tell(&self.surface, screen);
            log::info!("The window is drawn in {:?} for a film: {screen:?}", self.config.format);
        }
        let size = (self.config.width, self.config.height);
        self.painter.retarget(&self.device, &self.queue, self.config.format, size, screen);
        *was = screen;
    }

    #[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the window")]
    fn draw(
        &mut self,
        window: &Shared,
        (width, height): (u32, u32),
        scene: &Scene,
        scale: f32,
        marks: Marks,
        text: &mut Text,
        pictures: &mut Pictures,
        video: Option<Video<'_>>,
        views: &Views,
        seen: f32,
    ) -> Result<Drawn, String> {
        if (self.config.width, self.config.height) != (width, height) {
            (self.config.width, self.config.height) = (width, height);
            self.surface.configure(&self.device, &self.config);
        }
        #[cfg(target_vendor = "apple")]
        self.suit(window, video.as_ref());
        let frame = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => frame,
            CurrentSurfaceTexture::Suboptimal(frame) => {
                drop(frame);
                self.surface.configure(&self.device, &self.config);
                return Ok(Drawn::Again);
            }
            CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(Drawn::Again);
            }
            // Out of sight: winit says when it's back.
            CurrentSurfaceTexture::Occluded => return Ok(Drawn::OutOfSight),
            CurrentSurfaceTexture::Timeout => return Ok(Drawn::Later),
            CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Validation => {
                return Err("the window's surface was lost".into());
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let more = self.painter.render(
            scene,
            scale,
            marks,
            text,
            pictures,
            &self.device,
            &self.queue,
            &mut encoder,
            &view,
            video,
            views,
            seen,
        )?;
        self.queue.submit([encoder.finish()]);
        window.pre_present_notify();
        self.queue.present(frame);
        Ok(if more { Drawn::More } else { Drawn::Done })
    }
}
