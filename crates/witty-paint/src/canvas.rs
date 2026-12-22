//! The few drawing operations the painter needs, for both Vello renderers.

use std::collections::HashMap;
use std::sync::Arc;

use parley::GlyphRun;
use vello_common::TextureId;
use vello_common::geometry::RectU16;
use vello_cpu::color::{AlphaColor, PremulRgba8, Srgb};
use vello_cpu::kurbo::{Affine, BezPath, Stroke};
use vello_cpu::peniko::{Gradient, ImageQuality, ImageSampler};
use vello_cpu::{Glyph, Image, ImageSource, PaintType, Pixmap};
use vello_hybrid::SampleRect;

use crate::gpu::Uploaded;
use crate::{Overlay, Pictures, Video};

/// Puts a picture of a width and height, in its own pixels, on the screen's points.
pub type Place<'a> = &'a dyn Fn(f32, f32) -> Affine;

pub trait Canvas {
    fn transform(&mut self, transform: Affine);
    fn solid(&mut self, color: AlphaColor<Srgb>);
    fn gradient(&mut self, gradient: Gradient);
    /// Fills a path with a picture, if it's there.
    fn picture(&mut self, url: &str, pictures: &Pictures, path: &BezPath, place: Place);
    /// Fills a path with the film's picture, which `place` puts on the screen's points.
    fn video(&mut self, video: &Video, path: &BezPath, place: Affine);
    /// Fills a path with a subtitle that is a picture, which `place` puts on the screen's points.
    fn overlay(&mut self, overlay: &Overlay, path: &BezPath, place: Affine);
    /// Fills a path with the app's texture for a slot, which `place` puts on the screen's points. Only the GPU has these.
    fn view(&mut self, slot: &str, path: &BezPath, place: Affine);
    fn fill(&mut self, path: &BezPath);
    fn stroke(&mut self, path: &BezPath, stroke: Stroke);
    fn push_clip(&mut self, path: &BezPath);
    fn pop_clip(&mut self);
    fn glyphs(&mut self, run: &GlyphRun<'_, ()>, origin: (f32, f32));
}

/// The two renderers have the same methods but no trait in common.
macro_rules! canvas {
    ($name:ident, $picture:expr, $video:expr, $overlay:expr, $view:expr) => {
        impl Canvas for $name<'_> {
            fn transform(&mut self, transform: Affine) {
                self.context.set_transform(transform);
            }

            fn solid(&mut self, color: AlphaColor<Srgb>) {
                self.context.reset_paint_transform();
                self.context.set_paint(color);
            }

            fn gradient(&mut self, gradient: Gradient) {
                self.context.reset_paint_transform();
                self.context.set_paint(gradient);
            }

            fn picture(&mut self, url: &str, pictures: &Pictures, path: &BezPath, place: Place) {
                let draw: fn(&mut Self, &str, &Pictures, &BezPath, Place) = $picture;
                draw(self, url, pictures, path, place);
            }

            fn video(&mut self, video: &Video, path: &BezPath, place: Affine) {
                let draw: fn(&mut Self, &Video, &BezPath, Affine) = $video;
                draw(self, video, path, place);
            }

            fn overlay(&mut self, overlay: &Overlay, path: &BezPath, place: Affine) {
                let draw: fn(&mut Self, &Overlay, &BezPath, Affine) = $overlay;
                draw(self, overlay, path, place);
            }

            fn view(&mut self, slot: &str, path: &BezPath, place: Affine) {
                let draw: fn(&mut Self, &str, &BezPath, Affine) = $view;
                draw(self, slot, path, place);
            }

            fn fill(&mut self, path: &BezPath) {
                self.context.fill_path(path);
            }

            fn stroke(&mut self, path: &BezPath, stroke: Stroke) {
                self.context.set_stroke(stroke);
                self.context.stroke_path(path);
            }

            fn push_clip(&mut self, path: &BezPath) {
                self.context.push_clip_path(path);
            }

            fn pop_clip(&mut self) {
                self.context.pop_clip_path();
            }

            fn glyphs(&mut self, run: &GlyphRun<'_, ()>, (x, y): (f32, f32)) {
                let font = run.run();
                let glyphs =
                    run.positioned_glyphs().map(|glyph| Glyph { id: glyph.id, x: x + glyph.x, y: y + glyph.y });
                let coords: Vec<i16> = font.normalized_coords().iter().map(|coord| coord.to_bits()).collect();
                let mut letters = self
                    .context
                    .glyph_run(self.resources, font.font())
                    .font_size(font.font_size())
                    .normalized_coords(&coords)
                    .hint(false);
                // The typeface has no leaning letters of its own, so they are leaned here (down is positive).
                if let Some(angle) = font.synthesis().skew() {
                    letters = letters.glyph_transform(Affine::skew(-f64::from(angle).to_radians().tan(), 0.0));
                }
                letters.fill_glyphs(glyphs);
            }
        }
    };
}

pub struct Cpu<'a> {
    pub context: &'a mut vello_cpu::RenderContext,
    pub resources: &'a mut vello_cpu::Resources,
}

canvas!(
    Cpu,
    |this, url, pictures, path, place| {
        let Some(picture) = pictures.pixels(url) else { return };
        this.context.set_paint_transform(place(picture.width().into(), picture.height().into()));
        let sampler = ImageSampler::new().with_quality(ImageQuality::Medium);
        this.context.set_paint(PaintType::Image(Image { image: ImageSource::Pixmap(picture.clone()), sampler }));
        this.context.fill_path(path);
    },
    |this, video, path, place| {
        // Only drawing without a GPU gets here, where the copy is a small part of what it costs.
        // YUV and HDR frames are converted here, on the CPU: correct, and slower than the GPU's shader.
        let Some(rgba) = video.to_rgba() else { return };
        let opaque = |pixel: &[u8; 4]| PremulRgba8 { r: pixel[0], g: pixel[1], b: pixel[2], a: 255 };
        let pixels = rgba.as_chunks::<4>().0.iter().map(opaque).collect();
        let (Ok(width), Ok(height)) = (u16::try_from(video.width), u16::try_from(video.height)) else { return };
        let picture = Arc::new(Pixmap::from_parts(pixels, width, height));
        this.context.set_paint_transform(place);
        let sampler = ImageSampler::new().with_quality(ImageQuality::Low);
        this.context.set_paint(PaintType::Image(Image { image: ImageSource::Pixmap(picture), sampler }));
        this.context.fill_path(path);
    },
    |this, overlay, path, place| {
        let (Ok(width), Ok(height)) = (u16::try_from(overlay.width), u16::try_from(overlay.height)) else { return };
        if !overlay.is_whole() {
            return;
        }
        let pixels = overlay
            .premultiplied()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|[r, g, b, a]| PremulRgba8 { r: *r, g: *g, b: *b, a: *a })
            .collect();
        let picture = Arc::new(Pixmap::from_parts(pixels, width, height));
        this.context.set_paint_transform(place);
        let sampler = ImageSampler::new().with_quality(ImageQuality::Medium);
        this.context.set_paint(PaintType::Image(Image { image: ImageSource::Pixmap(picture), sampler }));
        this.context.fill_path(path);
    },
    // A texture only exists on the GPU: the app gives plain rectangles where there is none.
    |_, _, _, _| {}
);

pub struct Hybrid<'a> {
    /// The film's texture, and its size.
    pub video: Option<(TextureId, u16, u16)>,
    /// The textures the app made for its slots, and their sizes.
    pub views: &'a HashMap<String, (TextureId, u16, u16)>,
    /// The subtitles that are pictures, by their keys.
    pub overlays: &'a HashMap<u64, Uploaded>,
    pub context: &'a mut vello_hybrid::Scene,
    pub resources: &'a mut vello_hybrid::Resources,
    pub uploaded: &'a HashMap<String, Uploaded>,
}

canvas!(
    Hybrid,
    |this, url, _, path, place| {
        let Some(picture) = this.uploaded.get(url) else { return };
        let whole = SampleRect {
            source_region: RectU16::new(0, 0, picture.width, picture.height),
            transform: place(picture.width.into(), picture.height.into()),
        };
        this.context.push_clip_path(path);
        this.context.draw_texture_rects(picture.id, ImageQuality::Medium, [whole]);
        this.context.pop_clip_path();
    },
    |this, video, path, place| {
        let Some((id, width, height)) = this.video else { return };
        // `place` puts the frame's pixels; the texture has more where effects are drawn at the screen's size.
        let by = (f64::from(video.width) / f64::from(width.max(1)), f64::from(video.height) / f64::from(height.max(1)));
        let place = place * Affine::scale_non_uniform(by.0, by.1);
        let whole = SampleRect { source_region: RectU16::new(0, 0, width, height), transform: place };
        this.context.push_clip_path(path);
        this.context.draw_texture_rects(id, ImageQuality::Low, [whole]);
        this.context.pop_clip_path();
    },
    |this, overlay, path, place| {
        let Some(picture) = this.overlays.get(&overlay.key) else { return };
        let whole = SampleRect { source_region: RectU16::new(0, 0, picture.width, picture.height), transform: place };
        this.context.push_clip_path(path);
        this.context.draw_texture_rects(picture.id, ImageQuality::Medium, [whole]);
        this.context.pop_clip_path();
    },
    |this, slot, path, place| {
        let Some((id, width, height)) = this.views.get(slot).copied() else { return };
        let whole = SampleRect { source_region: RectU16::new(0, 0, width, height), transform: place };
        this.context.push_clip_path(path);
        this.context.draw_texture_rects(id, ImageQuality::Low, [whole]);
        this.context.pop_clip_path();
    }
);
