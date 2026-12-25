//! The few drawing operations the painter needs, for both Vello renderers.

use std::collections::HashMap;
use std::sync::Arc;

use parley::GlyphRun;
use vello_common::TextureId;
use vello_common::paint::{TextureRegion, Tint, TintMode};
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{Affine, BezPath, Rect, Shape, Stroke};
use vello_cpu::peniko::{BlendMode, Compose, Gradient, ImageAlphaType, ImageQuality, ImageSampler, Mix};
use vello_cpu::{Glyph, Image, ImageSource, PaintType, PixelMetadata, Pixmap};

use crate::gpu::Uploaded;
use crate::{Overlay, Pictures, Video};

/// Puts a picture of a width and height, in its own pixels, on the screen's points.
pub type Place<'a> = &'a dyn Fn(f32, f32) -> Affine;
/// The one colour a picture is drawn in, when it isn't its own.
pub type Ink = Option<AlphaColor<Srgb>>;

fn tint(ink: Ink) -> Option<Tint> {
    ink.map(|color| Tint { color, mode: TintMode::AlphaMask })
}

pub trait Canvas {
    fn transform(&mut self, transform: Affine);
    fn solid(&mut self, color: AlphaColor<Srgb>);
    fn gradient(&mut self, gradient: Gradient);
    /// A gradient of its own points, which `place` puts on the screen's.
    fn placed_gradient(&mut self, gradient: Gradient, place: Affine);
    /// Fills a path with a picture, if it's there: as it is, or in one colour where it has any.
    fn picture(&mut self, url: &str, pictures: &Pictures, path: &BezPath, tint: Ink, place: Place);
    /// Fills a path with the film's picture, which `place` puts on the screen's points.
    fn video(&mut self, video: &Video, path: &BezPath, place: Affine);
    /// Fills a path with a subtitle that is a picture, which `place` puts on the screen's points.
    fn overlay(&mut self, overlay: &Overlay, path: &BezPath, place: Affine);
    /// Fills a path with the app's texture for a slot, which `place` puts on the screen's points. Only the GPU has these.
    fn view(&mut self, slot: &str, path: &BezPath, place: Affine);
    fn fill(&mut self, path: &BezPath);
    /// Takes away everything drawn in a path so far, so that what is under the window shows there.
    fn punch(&mut self, path: &BezPath);
    /// Takes away everything drawn so far.
    fn start_over(&mut self, transform: Affine);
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

            fn placed_gradient(&mut self, gradient: Gradient, place: Affine) {
                self.context.set_paint_transform(place);
                self.context.set_paint(gradient);
            }

            fn picture(&mut self, url: &str, pictures: &Pictures, path: &BezPath, ink: Ink, place: Place) {
                let draw: fn(&mut Self, &str, &Pictures, &BezPath, Place) = $picture;
                self.context.set_tint(tint(ink));
                draw(self, url, pictures, path, place);
                self.context.reset_tint();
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

            fn punch(&mut self, path: &BezPath) {
                self.context.push_layer(None, Some(BlendMode::new(Mix::Normal, Compose::DestOut)), None, None, None);
                self.context.reset_paint_transform();
                self.context.set_paint(AlphaColor::<Srgb>::BLACK);
                self.context.fill_path(path);
                self.context.pop_layer();
            }

            fn start_over(&mut self, transform: Affine) {
                self.context.reset();
                self.context.set_transform(transform);
            }

            fn stroke(&mut self, path: &BezPath, stroke: Stroke) {
                self.context.set_stroke(stroke);
                self.context.stroke_path(path);
            }

            fn push_clip(&mut self, path: &BezPath) {
                self.context.push_clip_path(path);
            }

            fn pop_clip(&mut self) {
                self.context.pop_clip();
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
                if let Err(why) = letters.fill_glyphs(glyphs) {
                    log::debug!("Some letters couldn't be drawn: {why:?}");
                }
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
        let place = place(picture.width().into(), picture.height().into());
        this.context.set_paint_transform(place);
        let sampler = ImageSampler::new().with_quality(ImageQuality::Medium);
        this.context.set_paint(PaintType::Image(Image { image: ImageSource::Pixmap(picture.clone()), sampler }));
        // A picture that doesn't fill the path ends at its own edge, and isn't smeared past it.
        let own = Rect::new(0.0, 0.0, picture.width().into(), picture.height().into());
        let (seen, whole) = (place.transform_rect_bbox(own), path.bounding_box());
        if seen.x0 <= whole.x0 + 0.5
            && seen.y0 <= whole.y0 + 0.5
            && seen.x1 >= whole.x1 - 0.5
            && seen.y1 >= whole.y1 - 0.5
        {
            this.context.fill_path(path);
        } else {
            let mut area = own.to_path(0.1);
            area.apply_affine(place);
            this.context.push_clip_path(path);
            this.context.fill_path(&area);
            this.context.pop_clip();
        }
    },
    |this, video, path, place| {
        // Only drawing without a GPU gets here, where the copy is a small part of what it costs.
        // YUV and HDR frames are converted here, on the CPU: correct, and slower than the GPU's shader.
        let Some(rgba) = video.to_rgba() else { return };
        let mut pixels = Vec::from(rgba);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        let (Ok(width), Ok(height)) = (u16::try_from(video.width), u16::try_from(video.height)) else { return };
        let opaque = PixelMetadata::new(ImageAlphaType::AlphaPremultiplied, false);
        let picture = Arc::new(Pixmap::from_parts(pixels, width, height, opaque));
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
        let pixels = Vec::from(overlay.premultiplied());
        let picture = Arc::new(Pixmap::from_parts(pixels, width, height, PixelMetadata::default()));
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
    pub context: &'a mut vello_gpu::Scene,
    pub resources: &'a mut vello_gpu::Resources,
    pub uploaded: &'a HashMap<String, Uploaded>,
}

canvas!(
    Hybrid,
    |this, url, _, path, place| {
        let Some(picture) = this.uploaded.get(url) else { return };
        let size = (picture.width, picture.height);
        let place = place(size.0.into(), size.1.into());
        texture(this.context, path, picture.id, size, ImageQuality::Medium, place);
    },
    |this, video, path, place| {
        let Some((id, width, height)) = this.video else { return };
        // `place` puts the frame's pixels; the texture has more where effects are drawn at the screen's size.
        let by = (f64::from(video.width) / f64::from(width.max(1)), f64::from(video.height) / f64::from(height.max(1)));
        let place = place * Affine::scale_non_uniform(by.0, by.1);
        texture(this.context, path, id, (width, height), ImageQuality::Low, place);
    },
    |this, overlay, path, place| {
        let Some(picture) = this.overlays.get(&overlay.key) else { return };
        texture(this.context, path, picture.id, (picture.width, picture.height), ImageQuality::Medium, place);
    },
    |this, slot, path, place| {
        let Some((id, width, height)) = this.views.get(slot).copied() else { return };
        texture(this.context, path, id, (width, height), ImageQuality::Low, place);
    }
);

/// Fills where the path and a texture's picture meet: a paint alone would smear the picture's edges past them.
fn texture(
    context: &mut vello_gpu::Scene,
    path: &BezPath,
    id: TextureId,
    (width, height): (u16, u16),
    quality: ImageQuality,
    place: Affine,
) {
    let mut area = Rect::new(0.0, 0.0, width.into(), height.into()).to_path(0.1);
    area.apply_affine(place);
    let image = ImageSource::external_texture(id, TextureRegion::Full, true);
    context.push_clip_path(path);
    context.set_paint_transform(place);
    context.set_paint(PaintType::Image(Image { image, sampler: ImageSampler::new().with_quality(quality) }));
    context.fill_path(&area);
    context.pop_clip();
}
