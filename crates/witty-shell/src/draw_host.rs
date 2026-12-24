//! Draws on a [`Host`](crate::host::Host)'s window. The host has made the OpenGL ES context, so wgpu can't have a surface
//! of its own: it draws a picture as big as the window, which is then copied to the window.

use std::sync::Arc;

use glow::HasContext;
use wgpu::hal::api::Gles;
use wgpu::hal::gles::TextureInner;
use wgpu::{TextureFormat, TextureUsages};
use winit::window::Window;
use witty_paint::{Gpu, Marks, Pictures, Text, Video, Views};
use witty_scene::Scene;

use crate::draw::Drawn;
use crate::host::{self, Host};

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

pub struct WithGpu {
    // The painter, and all else of wgpu's, goes before the context's own functions do.
    painter: Gpu,
    picture: Picture,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    from: glow::Framebuffer,
    gl: glow::Context,
    host: &'static dyn Host,
    name: String,
}

struct Picture {
    texture: wgpu::Texture,
    raw: glow::Texture,
    size: (u32, u32),
}

impl Picture {
    fn new(device: &wgpu::Device, (width, height): (u32, u32)) -> Result<Self, String> {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("window"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            // A picture that can be read is a texture; one that is only drawn in could be something GL can't copy from.
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        // SAFETY: it is only asked for its name, and wgpu keeps it for as long as `texture` lives.
        let raw = match unsafe { texture.as_hal::<Gles>() }.map(|texture| texture.inner.clone()) {
            Some(TextureInner::Texture { raw, .. }) => raw,
            _ => return Err("the window's picture isn't a texture".into()),
        };
        Ok(Self { texture, raw, size: (width, height) })
    }
}

impl WithGpu {
    pub async fn new(window: &Arc<dyn Window>) -> Result<Self, String> {
        let host = host::current().ok_or("there is no system to draw on")?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        // SAFETY: the host's context is current on this thread, the only one that draws, from before this to after all of
        // it is dropped (`Host`).
        let exposed = unsafe { wgpu::hal::gles::Adapter::new_external(|name| host.gl(name), Default::default()) }
            .ok_or("its OpenGL ES can't be used")?;
        // SAFETY: as above.
        let adapter = unsafe { instance.create_adapter_from_hal::<Gles>(exposed) };
        let name = adapter.get_info().name;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|error| error.to_string())?;
        // SAFETY: as above.
        let gl = unsafe { glow::Context::from_loader_function(|name| host.gl(name)) };
        // SAFETY: as above.
        let from = unsafe { gl.create_framebuffer() }?;
        let size = window.surface_size();
        let size = (size.width.max(1), size.height.max(1));
        let picture = Picture::new(&device, size)?;
        let painter = Gpu::new(&device, &queue, FORMAT, size.0, size.1);
        Ok(Self { painter, picture, device, queue, from, gl, host, name })
    }

    pub fn describe(&self) -> String {
        format!("GPU, {}, {FORMAT:?}", self.name)
    }

    #[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the window")]
    pub fn draw(
        &mut self,
        window: &Arc<dyn Window>,
        size: (u32, u32),
        scene: &Scene,
        scale: f32,
        marks: Marks,
        text: &mut Text,
        pictures: &mut Pictures,
        video: Option<Video<'_>>,
        views: &Views,
        seen: f32,
    ) -> Result<Drawn, String> {
        if self.picture.size != size {
            self.picture = Picture::new(&self.device, size)?;
        }
        let view = self.picture.texture.create_view(&wgpu::TextureViewDescriptor::default());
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
        self.copy(size)?;
        window.pre_present_notify();
        let shown = self.host.present();
        // Frees what the last frames used.
        let _ = self.device.poll(wgpu::PollType::Poll);
        Ok(match (shown, more) {
            (false, _) => Drawn::OutOfSight,
            (true, true) => Drawn::More,
            (true, false) => Drawn::Done,
        })
    }

    /// Copies the picture to the window. wgpu's pictures begin at the top, and a window at the bottom.
    fn copy(&self, (width, height): (u32, u32)) -> Result<(), String> {
        let (across, down) = (width as i32, height as i32);
        let to = std::num::NonZeroU32::new(self.host.framebuffer()).map(glow::NativeFramebuffer);
        let gl = &self.gl;
        // SAFETY: the context is current, the texture and the framebuffer are its own and alive, and wgpu sets what it
        // needs anew each time it draws.
        unsafe {
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.from));
            gl.framebuffer_texture_2d(
                glow::READ_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.picture.raw),
                0,
            );
            let state = gl.check_framebuffer_status(glow::READ_FRAMEBUFFER);
            if state != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("the picture can't be copied to the window ({state:#x})"));
            }
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, to);
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(true, true, true, true);
            gl.blit_framebuffer(
                0,
                0,
                across,
                down,
                0,
                down,
                across,
                0,
                glow::COLOR_BUFFER_BIT,
                glow::NEAREST,
            );
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, None);
        }
        Ok(())
    }
}

impl Drop for WithGpu {
    fn drop(&mut self) {
        // SAFETY: the context is current on this thread for as long as anything is drawn (`Host`).
        unsafe { self.gl.delete_framebuffer(self.from) };
    }
}
