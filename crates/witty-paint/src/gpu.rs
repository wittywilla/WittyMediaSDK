use std::collections::HashMap;

use vello_common::TextureId;
use vello_cpu::Pixmap;
use vello_gpu::{
    AtlasConfig, MemorySettings, RenderOptions, RenderSettings, RenderTarget, RenderTargetConfig, Renderer, Resources,
    TextureBindings,
};
use wgpu::{
    CommandEncoder, Device, Extent3d, Queue, TexelCopyBufferLayout, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureUsages, TextureView, TextureViewDescriptor,
};
use witty_scene::{Paint, Scene};

use crate::convert::{Converter, DEEP, FILM, Layout, Source};
use crate::{Marks, Pictures, Pixels, Screen, Text, Video, View, Views, canvas, paint, pixels};

/// Pictures uploaded in one frame. More would make a frame late; the rest follow in the next ones.
const UPLOADS_A_FRAME: usize = 4;

/// What an app needs of the GPU to draw its own textures.
#[derive(Clone)]
pub struct Handles {
    pub device: Device,
    pub queue: Queue,
}

/// Draws scenes with the GPU, onto any wgpu texture.
pub struct Gpu {
    renderer: Renderer,
    resources: Resources,
    context: Option<vello_gpu::Scene>,
    /// What it draws onto.
    format: TextureFormat,
    /// What the screen behind that can show.
    screen: Screen,
    uploaded: HashMap<String, Uploaded>,
    video: Option<Film>,
    /// The subtitles that are pictures on the screen now, by their keys: each one is sent once, and let go when it goes.
    overlays: HashMap<u64, Uploaded>,
    /// Made when the first film that needs it plays: SDR RGBA never does.
    converter: Option<Converter>,
    /// The app's textures by slot: bound again each frame, as the app may have made a new one.
    slots: HashMap<String, (TextureId, u16, u16)>,
    bindings: TextureBindings,
    next: u64,
}

/// The film's picture, which is one texture that each new frame is written into, never a new one.
struct Film {
    id: TextureId,
    texture: Texture,
    width: u32,
    height: u32,
    /// The size of the frames it is made from.
    frame: (u32, u32),
    serial: u64,
    /// How the frames are laid out, when they are turned into colour on the way.
    layout: Option<Layout>,
    /// What those are copied into. A frame the graphics card has already needs none.
    source: Option<Source>,
    /// The two eyes it mixes, if any: a change converts the frame again, even when it is paused.
    anaglyph: Option<crate::Eyes>,
    effects: Option<crate::Effects>,
    /// What the screen could show when it was made.
    screen: Screen,
}

/// A picture the GPU has.
pub struct Uploaded {
    pub id: TextureId,
    pub width: u16,
    pub height: u16,
}

impl Gpu {
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat, width: u32, height: u32) -> Self {
        let (renderer, resources) = Self::renderer(device, queue, format, width, height);
        Self {
            renderer,
            resources,
            context: None,
            format,
            screen: Screen::Plain,
            uploaded: HashMap::new(),
            video: None,
            overlays: HashMap::new(),
            converter: None,
            slots: HashMap::new(),
            bindings: TextureBindings::new(),
            next: 0,
        }
    }

    /// Draws onto textures of another format from now on, for a screen that can show this. A screen that shows more
    /// than [`Screen::Plain`] needs `Rgba16Float`, in which colours are as sRGB writes them and white is 1. The
    /// pictures it has stay.
    pub fn retarget(
        &mut self,
        device: &Device,
        queue: &Queue,
        format: TextureFormat,
        (width, height): (u32, u32),
        screen: Screen,
    ) {
        self.screen = if format == DEEP { screen } else { Screen::Plain };
        if self.format != format {
            (self.renderer, self.resources) = Self::renderer(device, queue, format, width, height);
            (self.context, self.format) = (None, format);
        }
    }

    fn renderer(
        device: &Device,
        queue: &Queue,
        format: TextureFormat,
        width: u32,
        height: u32,
    ) -> (Renderer, Resources) {
        // Only letters go in here. The default takes 64 MB at once; this takes 4 MB, and more only if it fills up.
        let glyphs = AtlasConfig { atlas_size: (1024, 1024), ..AtlasConfig::default() };
        let memory = MemorySettings { glyph_atlas_config: glyphs, ..MemorySettings::default() };
        let settings = RenderSettings::default().with_memory_settings(memory);
        let side = |length: u32| u16::try_from(length).unwrap_or(u16::MAX);
        let target = RenderTargetConfig { format, width: side(width), height: side(height) };
        Renderer::new_with(device, queue, &target, settings)
    }

    /// Draws a scene, with this much seen of what pulses ([`witty_scene::Pulse::seen`]). Returns whether it has to be drawn again, because pictures are still on their way to the GPU.
    #[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the app")]
    pub fn render(
        &mut self,
        scene: &Scene,
        scale: f32,
        marks: Marks,
        text: &mut Text,
        pictures: &mut Pictures,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        view: &TextureView,
        video: Option<Video<'_>>,
        views: &Views,
        seen: f32,
    ) -> Result<bool, String> {
        let more = self.upload(scene, pictures, device, queue);
        self.bind_views(views);
        self.upload_video(video, device, queue, encoder);
        self.upload_overlays(video.map_or(&[][..], |video| video.subtitles), device, queue);
        let (width, height) = pixels(scene.size, scale);
        let context = match &mut self.context {
            Some(context) if (context.width(), context.height()) == (width, height) => {
                context.reset();
                context
            }
            other => other.insert(vello_gpu::Scene::new(width, height)),
        };
        let film = self.video.as_ref().map(|film| (film.id, film.width as u16, film.height as u16));
        let mut canvas = canvas::Hybrid {
            context,
            resources: &mut self.resources,
            uploaded: &self.uploaded,
            video: film,
            views: &self.slots,
            overlays: &self.overlays,
        };
        paint(&mut canvas, scene, scale, marks, text, pictures, video, views, seen);

        let context = self.context.as_ref().expect("made above");
        self.renderer
            .render(
                context,
                &mut self.resources,
                encoder,
                RenderTarget { view, depth_view: None },
                &self.bindings,
                RenderOptions::default(),
            )
            .map_err(|error| format!("The screen couldn't be drawn: {error}"))?;
        Ok(more)
    }

    /// Gives each slot's texture an id the painter can draw, and lets go of slots the app no longer has.
    fn bind_views(&mut self, views: &Views) {
        let stale: Vec<String> =
            self.slots.keys().filter(|slot| !matches!(views.get(slot), Some(View::Texture { .. }))).cloned().collect();
        for slot in stale {
            if let Some((id, ..)) = self.slots.remove(&slot) {
                self.bindings.remove(id);
            }
        }
        for (slot, view) in &views.map {
            let View::Texture { view, width, height } = view else { continue };
            let (Ok(w), Ok(h)) = (u16::try_from(*width), u16::try_from(*height)) else { continue };
            let id = match self.slots.get(slot) {
                Some((id, ..)) => *id,
                None => {
                    self.next += 1;
                    TextureId(self.next)
                }
            };
            self.bindings.insert(id, view.clone());
            self.slots.insert(slot.clone(), (id, w, h));
        }
    }

    /// Writes the film's newest frame into its texture, which is made again only when the size or the layout changes.
    /// Planes and HDR frames are turned into colour by the shader on the way, in one pass over the film's texture.
    fn upload_video(&mut self, video: Option<Video<'_>>, device: &Device, queue: &Queue, encoder: &mut CommandEncoder) {
        let limit = device.limits().max_texture_dimension_2d;
        let usable = |video: &Video| {
            (1..=u32::from(u16::MAX)).contains(&video.width.max(video.height))
                && video.is_whole()
                && Layout::of(video).widest(video.width, video.height) <= limit
        };
        let Some(video) = video.filter(usable) else {
            if let Some(film) = self.video.take() {
                self.bindings.remove(film.id);
            }
            return;
        };
        let effects = video.placement.effects;
        // With effects the picture is made at the size it has on the screen, not at the frame's.
        let (width, height) = effects.map_or((video.width, video.height), |e| {
            (e.out[0].clamp(1, limit.min(4096)), e.out[1].clamp(1, limit.min(4096)))
        });
        let convert = Layout::needs_conversion(&video);
        let layout = Layout::of(&video);
        let screen = self.screen;
        // A film of plain RGBA has eight bits, and is copied as it is.
        let format = if convert && screen != Screen::Plain { DEEP } else { FILM };
        if self.converter.as_ref().is_some_and(|converter| converter.film() != format) {
            self.converter = None;
        }
        let same = |film: &Film| {
            (film.width, film.height) == (width, height)
                && film.frame == (video.width, video.height)
                && film.layout == convert.then_some(layout)
                && film.texture.format() == format
                && film.anaglyph == video.placement.anaglyph
        };
        if self.video.as_ref().is_none_or(|film| !same(film)) {
            if let Some(film) = self.video.take() {
                self.bindings.remove(film.id);
            }
            self.next += 1;
            let id = TextureId(self.next);
            let texture = create(device, width, height, format, convert);
            self.bindings.insert(id, texture.create_view(&TextureViewDescriptor::default()));
            self.video = Some(Film {
                id,
                texture,
                width,
                height,
                frame: (video.width, video.height),
                serial: 0,
                layout: convert.then_some(layout),
                source: None,
                anaglyph: video.placement.anaglyph,
                effects,
                screen,
            });
        }
        // Effects that were changed are drawn again, also while the game stands still.
        if let Some(film) = self.video.as_mut().filter(|film| film.effects != effects) {
            (film.effects, film.serial) = (effects, 0);
        }
        // So is one on a screen that got brighter or darker, also while it is paused.
        if let Some(film) = self.video.as_mut().filter(|film| !alike(film.screen, screen)) {
            (film.screen, film.serial) = (screen, 0);
        }
        // The same serial but another colour description (HDR on or off) is a different picture, so the app changes it
        // with the serial. A frame is only written when the serial moves.
        if let Some(film) = self.video.as_mut().filter(|film| film.serial != video.serial) {
            if convert {
                let converter = self.converter.get_or_insert_with(|| Converter::new(device, format));
                let lent = match video.pixels {
                    Pixels::Held(held) => held.textures(device).map(|planes| converter.lent(device, layout, planes)),
                    _ => None,
                };
                let view = film.texture.create_view(&TextureViewDescriptor::default());
                if let Some(lent) = lent {
                    // Let go of here, the decoder gets it back once the graphics card has drawn from it.
                    film.source = None;
                    converter.convert(&lent, &video, screen, queue, encoder, &view);
                } else {
                    let video = video.in_memory();
                    if !video.is_whole() {
                        return;
                    }
                    let source =
                        film.source.get_or_insert_with(|| converter.source(device, layout, video.width, video.height));
                    converter.convert(source, &video, screen, queue, encoder, &view);
                }
            } else if let Pixels::Rgba(pixels) = video.pixels {
                write(queue, &film.texture, video.width, video.height, pixels);
            }
            film.serial = video.serial;
        }
    }

    /// Sends the picture subtitles on the screen now that the GPU doesn't have yet, and lets go of the rest.
    fn upload_overlays(&mut self, overlays: &[crate::Overlay], device: &Device, queue: &Queue) {
        let bindings = &mut self.bindings;
        self.overlays.retain(|key, picture| {
            let keep = overlays.iter().any(|overlay| overlay.key == *key);
            if !keep {
                bindings.remove(picture.id);
            }
            keep
        });
        let limit = device.limits().max_texture_dimension_2d;
        for overlay in overlays {
            if self.overlays.contains_key(&overlay.key)
                || !overlay.is_whole()
                || overlay.width.max(overlay.height) > limit
            {
                continue;
            }
            let (Ok(width), Ok(height)) = (u16::try_from(overlay.width), u16::try_from(overlay.height)) else {
                continue;
            };
            let texture = create(device, overlay.width, overlay.height, FILM, false);
            write(queue, &texture, overlay.width, overlay.height, &overlay.premultiplied());
            self.next += 1;
            let id = TextureId(self.next);
            self.bindings.insert(id, texture.create_view(&TextureViewDescriptor::default()));
            self.overlays.insert(overlay.key, Uploaded { id, width, height });
        }
    }

    /// Sends pictures that are on the screen to the GPU, and drops those the app no longer keeps.
    fn upload(&mut self, scene: &Scene, pictures: &mut Pictures, device: &Device, queue: &Queue) -> bool {
        let bindings = &mut self.bindings;
        self.uploaded.retain(|url, picture| {
            // One with pixels is a newer picture than the one that's here.
            let keep = pictures.contains(url) && pictures.pixels(url).is_none();
            if !keep {
                bindings.remove(picture.id);
            }
            keep
        });
        let mut sent = 0;
        for node in &scene.nodes {
            let Paint::Image { url, .. } = &node.paint else { continue };
            if pictures.pixels(url).is_none() {
                continue;
            }
            let (rect, clip) = scene.on_screen(node);
            if rect.intersect(&clip).is_empty() {
                continue;
            }
            if sent == UPLOADS_A_FRAME {
                return true;
            }
            let Some(picture) = pictures.ready.get_mut(url).and_then(Option::take) else { continue };
            self.next += 1;
            let id = TextureId(self.next);
            // Dropping the last view frees the texture, so each picture is gone as soon as it's let go.
            self.bindings.insert(id, texture(&picture, device, queue));
            self.uploaded.insert(url.clone(), Uploaded { id, width: picture.width(), height: picture.height() });
            sent += 1;
        }
        false
    }
}

fn texture(picture: &Pixmap, device: &Device, queue: &Queue) -> TextureView {
    let (width, height) = (picture.width().into(), picture.height().into());
    let texture = create(device, width, height, FILM, false);
    write(queue, &texture, width, height, picture.data_as_u8_slice());
    texture.create_view(&TextureViewDescriptor::default())
}

/// Whether a film looks the same on both, as far as anyone sees.
fn alike(one: Screen, other: Screen) -> bool {
    match (one, other) {
        (Screen::Bright { headroom: one }, Screen::Bright { headroom: other }) => (one - other).abs() <= one * 0.02,
        _ => one == other,
    }
}

fn create(device: &Device, width: u32, height: u32, format: TextureFormat, render: bool) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: if render {
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT
        } else {
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST
        },
        view_formats: &[],
    })
}

fn write(queue: &Queue, texture: &Texture, width: u32, height: u32, pixels: &[u8]) {
    let size = Extent3d { width, height, depth_or_array_layers: 1 };
    let rows = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None };
    queue.write_texture(texture.as_image_copy(), pixels, rows, size);
}
