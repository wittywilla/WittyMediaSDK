//! Draws a [`Scene`]. [`Gpu`] is what the apps use, on Metal, Vulkan, Direct3D 12 and OpenGL ES 3. [`render`] draws the
//! same thing in memory with no GPU, for tests, previews and machines that have none. Both go through one function, so
//! they can't drift apart.

mod canvas;
mod convert;
mod gpu;
mod video;

use std::collections::HashMap;
use std::sync::Arc;

use canvas::Canvas;
use qrcodegen::{QrCode, QrCodeEcc};
use vello_cpu::color::AlphaColor;
use vello_cpu::kurbo::{Affine, BezPath, Circle, RoundedRect, Shape, Stroke};
use vello_cpu::peniko::{Gradient, ImageAlphaType};
use witty_scene::{Fill, NodeId, Paint, Rect, Rgba, Scene, Shadow, When};

pub use gpu::{Gpu, Handles};
pub use vello_cpu::Pixmap;
pub use video::{
    Effects, Eyes, Fit, Hdr, Matrix, Overlay, Pixels, Placement, Planes, Primaries, Transfer, Under, Video,
};
pub use wgpu::TextureView;
pub use witty_text::{Face, Text, Typefaces, flow};

/// What an app draws into a slot of the scene (see [`Paint::View`]).
#[derive(Clone)]
pub enum View {
    /// A texture the app drew with the GPU, of this size in pixels, as it is shown. Where there's no GPU nothing is
    /// drawn for it, so an app gives [`View::Bars`] there.
    Texture { view: TextureView, width: u32, height: u32 },
    /// Plain rectangles with no GPU at all: each is x, y, width and height as shares of the slot, and all are one colour.
    Bars { rects: Vec<[f32; 4]>, color: Rgba },
}

/// The slots the app has something for, by name. The window asks for them again on every frame.
#[derive(Default)]
pub struct Views {
    map: HashMap<String, View>,
}

impl Views {
    pub fn set(&mut self, slot: impl Into<String>, view: View) {
        self.map.insert(slot.into(), view);
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn get(&self, slot: &str) -> Option<&View> {
        self.map.get(slot)
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Straight lines per curve: a tenth of a pixel is past what anyone sees.
const TOLERANCE: f64 = 0.1;
/// The web's `--focus-width`.
const RING: f32 = 2.0;
/// How far it is from what it is around.
const RING_GAP: f32 = 2.0;
/// The same two on a screen across the room.
const RING_FAR: (f32, f32) = (4.0, 4.0);

/// What has focus and what the pointer is on, as far as it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub focused: Option<NodeId>,
    pub hovered: Option<NodeId>,
    pub pressed: Option<NodeId>,
}

/// The shadow under a box, as rings of black that add up to it: softer the further out.
fn shade(canvas: &mut impl Canvas, rect: Rect, radius: f32, shadow: Shadow) {
    const RINGS: u8 = 6;
    let each = 1.0 - (1.0 - shadow.alpha.clamp(0.0, 1.0)).powf(1.0 / f32::from(RINGS));
    canvas.solid(color(Rgba([0, 0, 0, (each * 255.0).round() as u8])));
    for ring in 0..RINGS {
        // From half its softness inside the box to half outside.
        let out = shadow.blur * (f32::from(ring) / f32::from(RINGS - 1) - 0.5);
        let around = Rect::new(rect.x - out, rect.y - out + shadow.down, rect.w + out * 2.0, rect.h + out * 2.0);
        if !around.is_empty() {
            canvas.fill(&rounded(around, (radius + out).max(0.0)));
        }
    }
}

impl Marks {
    fn shows(&self, when: When) -> bool {
        match when {
            When::Always => true,
            When::Focused(id) => self.focused == Some(id),
            When::Hovered(id) => self.hovered == Some(id) && self.pressed != Some(id),
            When::Pressed(id) => self.pressed == Some(id),
        }
    }
}

/// Pictures by address. The app puts them in as they arrive.
///
/// Once [`Gpu`] has one, its pixels leave the app's memory: there's never a second copy.
#[derive(Default)]
pub struct Pictures {
    ready: HashMap<String, Option<Arc<Pixmap>>>,
}

impl Pictures {
    pub fn insert(&mut self, url: impl Into<String>, picture: Arc<Pixmap>) {
        self.ready.insert(url.into(), Some(picture));
    }

    pub fn contains(&self, url: &str) -> bool {
        self.ready.contains_key(url)
    }

    fn pixels(&self, url: &str) -> Option<&Arc<Pixmap>> {
        self.ready.get(url)?.as_ref()
    }

    /// Forgets those only the GPU had, after it was lost. The app fetches them again.
    pub fn gpu_lost(&mut self) {
        self.ready.retain(|_, pixels| pixels.is_some());
    }

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.ready.retain(|url, _| keep(url));
    }

    /// Makes a picture from 8-bit RGBA that isn't premultiplied. `None` when the sizes don't agree.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<Arc<Pixmap>> {
        let (w, h) = (u16::try_from(width).ok()?, u16::try_from(height).ok()?);
        if w == 0 || h == 0 || rgba.len() != usize::from(w) * usize::from(h) * 4 {
            return None;
        }
        let straight = vello_cpu::PixelMetadata::new(ImageAlphaType::Alpha, true);
        Some(Arc::new(Pixmap::from_parts(rgba.to_vec(), w, h, straight)))
    }
}

/// Draws a scene in memory. `scale` is pixels per point.
pub fn render(
    scene: &Scene,
    scale: f32,
    marks: Marks,
    text: &mut Text,
    pictures: &Pictures,
    video: Option<Video<'_>>,
    views: &Views,
) -> Pixmap {
    render_at(scene, scale, marks, text, pictures, video, views, 1.0)
}

/// The same, with this much seen of what pulses ([`witty_scene::Pulse::seen`]).
#[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the app")]
pub fn render_at(
    scene: &Scene,
    scale: f32,
    marks: Marks,
    text: &mut Text,
    pictures: &Pictures,
    video: Option<Video<'_>>,
    views: &Views,
    seen: f32,
) -> Pixmap {
    let (width, height) = pixels(scene.size, scale);
    let mut resources = vello_cpu::Resources::new();
    let mut context = vello_cpu::RenderContext::new(width, height);
    let mut canvas = canvas::Cpu { context: &mut context, resources: &mut resources };
    paint(&mut canvas, scene, scale, marks, text, pictures, video, views, seen);
    context.flush();
    let mut target = Pixmap::new(width, height);
    context.render(&mut target, &mut resources);
    target
}

fn pixels((width, height): (f32, f32), scale: f32) -> (u16, u16) {
    let pixel = |points: f32| (points * scale).round().clamp(1.0, f32::from(u16::MAX)) as u16;
    (pixel(width), pixel(height))
}

fn color(Rgba([r, g, b, a]): Rgba) -> AlphaColor<vello_cpu::color::Srgb> {
    AlphaColor::from_rgba8(r, g, b, a)
}

fn kurbo(rect: Rect) -> vello_cpu::kurbo::Rect {
    vello_cpu::kurbo::Rect::new(rect.x.into(), rect.y.into(), rect.right().into(), rect.bottom().into())
}

/// The gradient a piece of text is filled with, when its colour is that of one of the scene's washes. It runs across
/// the whole run of text the piece belongs to, at the wash's angle.
fn wash(scene: &Scene, node: &witty_scene::Node, ink: Rgba) -> Option<Gradient> {
    let wash = scene.washes.iter().find(|wash| wash.marker == ink.0[..3] && wash.stops.len() > 1)?;
    let at = node.rect;
    let (_, area) = scene.washed(wash.marker).into_iter().find(|(scroller, area)| {
        *scroller == node.scroller
            && at.x >= area.x
            && at.y >= area.y
            && at.x <= area.x + area.w
            && at.y <= area.y + area.h
    })?;
    // The painter's coordinates are the window's: as far as the node has been scrolled, so has its area.
    let (shown, _) = scene.on_screen(node);
    let (x, y) = (area.x + shown.x - at.x, area.y + shown.y - at.y);
    let (sin, cos) = wash.angle.to_radians().sin_cos();
    let long = ((area.w * sin).abs() + (area.h * cos).abs()) / 2.0;
    let (mx, my) = (x + area.w / 2.0, y + area.h / 2.0);
    let line = (
        (f64::from(mx - sin * long), f64::from(my + cos * long)),
        (f64::from(mx + sin * long), f64::from(my - cos * long)),
    );
    let last = (wash.stops.len() - 1) as f32;
    let stops: Vec<_> = wash
        .stops
        .iter()
        .enumerate()
        .map(|(at, stop)| {
            // Its opacity is the text's: what is dimmed stays dimmed.
            let [r, g, b, _] = stop.0;
            (at as f32 / last, color(Rgba([r, g, b, ink.0[3]]))).into()
        })
        .collect::<Vec<vello_cpu::peniko::ColorStop>>();
    Some(Gradient::new_linear(line.0, line.1).with_stops(stops.as_slice()))
}

fn rounded(rect: Rect, radius: f32) -> BezPath {
    let shape = kurbo(rect);
    if radius <= 0.0 {
        shape.to_path(TOLERANCE)
    } else if radius * 2.0 >= rect.w.max(rect.h) {
        Circle::new(shape.center(), shape.width().min(shape.height()) / 2.0).to_path(TOLERANCE)
    } else {
        RoundedRect::from_rect(shape, f64::from(radius)).to_path(TOLERANCE)
    }
}

/// What may be drawn on for something that grows by `out` to every side: where it was whole before it grew, it isn't cut
/// for having grown.
fn opened(clip: Rect, rect: Rect, out: (f32, f32)) -> Rect {
    let more = |inside: bool, out: f32| if inside { out } else { 0.0 };
    let (left, top) = (more(rect.x >= clip.x - 1.0, out.0), more(rect.y >= clip.y - 1.0, out.1));
    let right = more(rect.right() <= clip.right() + 1.0, out.0);
    let bottom = more(rect.bottom() <= clip.bottom() + 1.0, out.1);
    Rect::new(clip.x - left, clip.y - top, clip.w + left + right, clip.h + top + bottom)
}

#[expect(clippy::too_many_arguments, reason = "each is owned by a different part of the app")]
fn paint(
    canvas: &mut impl Canvas,
    scene: &Scene,
    scale: f32,
    marks: Marks,
    text: &mut Text,
    pictures: &Pictures,
    video: Option<Video<'_>>,
    views: &Views,
    seen: f32,
) {
    let window = Rect::new(0.0, 0.0, scene.size.0, scene.size.1);
    let base = Affine::scale(f64::from(scale));
    canvas.transform(base);
    if scene.background.0[3] > 0 {
        canvas.solid(color(scene.background));
        canvas.fill(&rounded(window, 0.0));
    }

    // What has focus grows about its middle, and what is on it with it. Something as wide as the screen would leave it.
    let lifted = scene
        .nodes
        .iter()
        .find(|node| marks.focused == Some(node.id))
        .filter(|node| scene.lift > 1.0 && node.rect.w < scene.size.0 * 0.6 && node.rect.h < scene.size.1 * 0.8);
    let lifts = |node: &witty_scene::Node| {
        lifted.is_some_and(|lifted| {
            let (on, under) = (&node.rect, &lifted.rect);
            node.scroller == lifted.scroller
                && on.x >= under.x - 1.0
                && on.y >= under.y - 1.0
                && on.right() <= under.right() + 1.0
                && on.bottom() <= under.bottom() + 1.0
        })
    };
    let raised = lifted.map(|node| {
        let rect = scene.on_screen(node).0;
        let middle = (f64::from(rect.x + rect.w / 2.0), f64::from(rect.y + rect.h / 2.0));
        base * Affine::translate(middle)
            * Affine::scale(f64::from(scene.lift))
            * Affine::translate((-middle.0, -middle.1))
    });
    let (wide, gap) = if scene.far { RING_FAR } else { (RING, RING_GAP) };
    // A scene can have nodes of its own that show focus, such as the ring around a card of a page: they grow with what
    // has it, and stand outside it as the ring here does.
    let holder = scene.nodes.iter().find(|node| marks.focused == Some(node.id));
    let shows_focus = |node: &witty_scene::Node| {
        holder.is_some_and(|holder| node.when == When::Focused(holder.id) && node.scroller == holder.scroller)
    };
    // How far what has focus, with its ring, reaches out of a node that size.
    let out = holder.map_or(0.0, |holder| {
        let (of, least) = (&holder.rect, if scene.ring.is_some() { wide + gap } else { 0.0 });
        let past =
            |on: &Rect| (of.x - on.x).max(of.y - on.y).max(on.right() - of.right()).max(on.bottom() - of.bottom());
        scene.nodes.iter().filter(|node| shows_focus(node)).map(|node| past(&node.rect)).fold(least, f32::max)
    });
    let reach = |rect: &Rect| {
        let (grown, out) = if lifted.is_some() { ((scene.lift - 1.0) / 2.0, out * scene.lift) } else { (0.0, out) };
        (rect.w * grown + out, rect.h * grown + out)
    };
    let around = holder.map(|node| {
        let (rect, clip) = scene.on_screen(node);
        opened(clip, rect, reach(&rect))
    });
    let mut ring = None;
    // The shadow under what is lifted, laid before the first thing that is on it. What casts it is a surface as wide as
    // that: a card's picture, not the words under it, and nothing of an entry that has no ground.
    let mut shadow = lifted.and_then(|lifted| {
        let solid = |node: &&witty_scene::Node| match &node.paint {
            Paint::Box { fill: Fill::Solid(fill), .. } => fill.0[3] == 255,
            Paint::Box { .. } | Paint::Image { .. } => true,
            _ => false,
        };
        let cast = |node: &&witty_scene::Node| {
            node.when == When::Always && lifts(node) && node.rect.w >= lifted.rect.w - 2.0 && solid(node)
        };
        scene.nodes.iter().find(cast).map(|node| scene.on_screen(node).0)
    });
    for node in &scene.nodes {
        if !marks.shows(node.when) {
            continue;
        }
        let (rect, clip) = scene.on_screen(node);
        // The ring is outside the node, so a node at the very edge can be out of sight while its ring isn't.
        if rect.intersect(&clip).is_empty() {
            continue;
        }
        // Edges between pixels would let what's behind show through where two things meet.
        let snap = |points: f32| (points * scale).round() / scale;
        let rect = match &node.paint {
            Paint::Box { .. } | Paint::Image { .. } if rect.w * scale >= 2.0 && rect.h * scale >= 2.0 => {
                let (x, y) = (snap(rect.x), snap(rect.y));
                Rect::new(x, y, snap(rect.right()) - x, snap(rect.bottom()) - y)
            }
            _ => rect,
        };
        let up = raised.filter(|_| lifts(node) || shows_focus(node));
        let clip = around.filter(|_| up.is_some() || shows_focus(node)).unwrap_or(clip);
        let clipped = clip != window;
        if clipped {
            canvas.push_clip(&rounded(clip, 0.0));
        }
        if let Some(raised) = up {
            canvas.transform(raised);
            if let Some(under) = shadow.take() {
                canvas.solid(color(Rgba([0, 0, 0, 22])));
                for step in 1..=4u8 {
                    let out = f32::from(step) * 3.0;
                    let around =
                        Rect::new(under.x - out, under.y - out + 10.0, under.w + out * 2.0, under.h + out * 2.0);
                    canvas.fill(&rounded(around, 10.0 + out));
                }
            }
        }
        if let (Some(under), Paint::Box { radius, .. } | Paint::Image { radius, .. }) = (node.look.shadow, &node.paint)
        {
            shade(canvas, rect, *radius, under);
        }
        // What stands for something still coming is only partly seen, as its pulse goes.
        let color = |rgba: Rgba| color(if node.look.pulses { rgba.with_opacity(seen) } else { rgba });
        let mut radius = 0.0;
        match &node.paint {
            Paint::None => {}
            Paint::Video => {
                // Under the scene's controls, which come later. Without a picture, what's behind shows.
                // Placed as it asks, and cut to its place.
                if let Some(video) = &video {
                    let (w, h) = (video.width as f32, video.height as f32);
                    let [part_x, part_y, part_w, part_h] = video.placement.source.map(|part| part.clamp(0.0, 1.0));
                    let [x, y, out_w, out_h] =
                        video.placement.place([rect.x, rect.y, rect.w, rect.h], video.width, video.height);
                    let shown = Rect::new(x, y, out_w, out_h).intersect(&rect);
                    if part_w > 0.0 && part_h > 0.0 && !shown.is_empty() {
                        let place = Affine::translate((f64::from(x), f64::from(y)))
                            * Affine::scale_non_uniform(
                                f64::from(out_w / (w * part_w)),
                                f64::from(out_h / (h * part_h)),
                            )
                            * Affine::translate((f64::from(-part_x * w), f64::from(-part_y * h)));
                        let path = rounded(shown, 0.0);
                        if let Pixels::Under(under) = video.pixels {
                            let whole =
                                place.transform_rect_bbox(vello_cpu::kurbo::Rect::new(0.0, 0.0, w.into(), h.into()));
                            let pixel = |points: f64| (points * f64::from(scale)) as f32;
                            under.at([whole.x0, whole.y0, whole.width(), whole.height()].map(pixel));
                            // All of the window: nothing drawn so far is seen, and starting over costs nothing.
                            if shown == window {
                                canvas.start_over(base);
                            } else {
                                canvas.punch(&path);
                            }
                        } else {
                            canvas.video(video, &path, place);
                        }
                        // Picture subtitles sit on the whole frame, so they move with it: the same placing, then
                        // where each says it goes in the frame.
                        for overlay in video.subtitles.iter().filter(|overlay| overlay.is_whole()) {
                            let [ox, oy, ow, oh] = overlay.rect;
                            let at = place
                                * Affine::translate((f64::from(ox * w), f64::from(oy * h)))
                                * Affine::scale_non_uniform(
                                    f64::from(ow * w / overlay.width as f32),
                                    f64::from(oh * h / overlay.height as f32),
                                );
                            let rect = at.transform_rect_bbox(vello_cpu::kurbo::Rect::new(
                                0.0,
                                0.0,
                                f64::from(overlay.width),
                                f64::from(overlay.height),
                            ));
                            let inside = kurbo(shown).intersect(rect);
                            if inside.area() > 0.0 {
                                canvas.overlay(overlay, &inside.to_path(TOLERANCE), at);
                            }
                        }
                    }
                }
            }
            Paint::View { slot } => match views.get(slot) {
                Some(View::Bars { rects, color: ink }) => {
                    canvas.solid(color(*ink));
                    let mut bars = BezPath::new();
                    for [x, y, w, h] in rects {
                        bars.extend(rounded(
                            Rect::new(rect.x + x * rect.w, rect.y + y * rect.h, w * rect.w, h * rect.h),
                            0.0,
                        ));
                    }
                    canvas.fill(&bars);
                }
                Some(View::Texture { width, height, .. }) => {
                    let place = Affine::translate((f64::from(rect.x), f64::from(rect.y)))
                        * Affine::scale_non_uniform(
                            f64::from(rect.w / *width as f32),
                            f64::from(rect.h / *height as f32),
                        );
                    canvas.view(slot, &rounded(rect, 0.0), place);
                }
                None => {}
            },
            Paint::Box { fill, radius: corner, border } => {
                radius = *corner;
                match fill {
                    Fill::Solid(solid) => canvas.solid(color(*solid)),
                    Fill::Vertical(from, to) => {
                        let line = ((0.0, f64::from(rect.y)), (0.0, f64::from(rect.bottom())));
                        canvas.gradient(Gradient::new_linear(line.0, line.1).with_stops([color(*from), color(*to)]));
                    }
                    Fill::Glow(middle) => {
                        // Softer than a straight fade: no ring shows where it begins or ends.
                        let part = |share: f32| {
                            let [r, g, b, a] = middle.0;
                            color(Rgba([r, g, b, (f32::from(a) * share).round() as u8]))
                        };
                        let stops = witty_scene::GLOW_STOPS.map(|(at, share)| (at, part(share)));
                        let place =
                            Affine::translate((f64::from(rect.x + rect.w / 2.0), f64::from(rect.y + rect.h / 2.0)))
                                * Affine::scale_non_uniform(f64::from(rect.w / 2.0), f64::from(rect.h / 2.0));
                        canvas.placed_gradient(Gradient::new_radial((0.0, 0.0), 1.0).with_stops(stops), place);
                    }
                    Fill::Horizontal(from, to) => {
                        let line = ((f64::from(rect.x), 0.0), (f64::from(rect.right()), 0.0));
                        canvas.gradient(Gradient::new_linear(line.0, line.1).with_stops([color(*from), color(*to)]));
                    }
                }
                if *fill != Fill::Solid(Rgba::TRANSPARENT) {
                    canvas.fill(&rounded(rect, *corner));
                }
                if let Some((width, line)) = border {
                    canvas.solid(color(*line));
                    let half = width / 2.0;
                    let inside = Rect::new(rect.x + half, rect.y + half, rect.w - width, rect.h - width);
                    canvas.stroke(&rounded(inside, corner - half), Stroke::new(f64::from(*width)));
                }
            }
            Paint::Image { url, fill, radius: corner, placeholder } => {
                radius = *corner;
                let path = rounded(rect, *corner);
                if placeholder.0[3] > 0 {
                    canvas.solid(color(*placeholder));
                    canvas.fill(&path);
                }
                canvas.picture(url, pictures, &path, node.look.tint.map(color), &|w, h| {
                    if !fill {
                        let fit = (rect.w / w).min(rect.h / h);
                        let middle = (rect.x + (rect.w - w * fit) / 2.0, rect.y + (rect.h - h * fit) / 2.0);
                        return Affine::translate((f64::from(middle.0), f64::from(middle.1)))
                            * Affine::scale(f64::from(fit));
                    }
                    let fit = (rect.w / w).max(rect.h / h);
                    let x = rect.x + (rect.w - w * fit) / 2.0;
                    // Faces and titles are near the top of artwork, so when it's too tall, more comes off the bottom.
                    let y = rect.y + (rect.h - h * fit) / 3.0;
                    Affine::translate((f64::from(x), f64::from(y))) * Affine::scale(f64::from(fit))
                });
            }
            Paint::Icon { name, color: ink } => {
                // A name can also be an outline of the app's own, on the same grid: a profile's picture.
                let path = match name.strip_prefix("outline:") {
                    Some(path) => Some(path),
                    None => witty_screens::catalogue::icon(name).map(|icon| icon.path.as_str()),
                };
                if let Some(outline) = path.and_then(|path| BezPath::from_svg(path).ok()) {
                    let side = rect.w.min(rect.h);
                    let corner = (rect.x + (rect.w - side) / 2.0, rect.y + (rect.h - side) / 2.0);
                    let place = Affine::translate((f64::from(corner.0), f64::from(corner.1)))
                        * Affine::scale(f64::from(side) / 24.0);
                    canvas.solid(color(*ink));
                    canvas.fill(&(place * outline));
                }
            }
            Paint::Code { text: words } => {
                // The quiet edge around a code is part of it: cameras need four blocks.
                if let Ok(code) = QrCode::encode_text(words, QrCodeEcc::Medium) {
                    canvas.solid(color(Rgba([255; 4])));
                    canvas.fill(&rounded(rect, 0.0));
                    let block = rect.w.min(rect.h) / (code.size() + 8) as f32;
                    let mut blocks = BezPath::new();
                    for (x, y) in (0..code.size()).flat_map(|y| (0..code.size()).map(move |x| (x, y))) {
                        if code.get_module(x, y) {
                            let at = |cell: i32| (cell + 4) as f32 * block;
                            blocks.extend(rounded(Rect::new(rect.x + at(x), rect.y + at(y), block, block), 0.0));
                        }
                    }
                    canvas.solid(color(Rgba([0, 0, 0, 255])));
                    canvas.fill(&blocks);
                }
            }
            Paint::Text { text: words, style } => {
                let layout = text.layout(words, style, rect.w);
                match wash(scene, node, style.color) {
                    Some(gradient) => canvas.gradient(gradient),
                    None => canvas.solid(color(style.color)),
                }
                for line in layout.lines() {
                    for item in line.items() {
                        if let parley::PositionedLayoutItem::GlyphRun(run) = item {
                            canvas.glyphs(&run, (rect.x, rect.y));
                        }
                    }
                }
            }
        }
        if up.is_some() {
            canvas.transform(base);
        }
        if clipped {
            canvas.pop_clip();
        }
        if scene.ring.is_some() && marks.focused == Some(node.id) {
            ring = Some((rect, opened(scene.on_screen(node).1, rect, reach(&rect)), radius));
        }
    }

    // Last, so nothing covers it.
    if let (Some((rect, clip, radius)), Some(line)) = (ring, scene.ring) {
        // Around it as large as it is drawn.
        let grown = if lifted.is_some() { (scene.lift - 1.0) / 2.0 } else { 0.0 };
        let (dx, dy) = (rect.w * grown, rect.h * grown);
        let rect = Rect::new(rect.x - dx, rect.y - dy, rect.w + dx * 2.0, rect.h + dy * 2.0);
        let out = wide / 2.0 + gap;
        let around = Rect::new(rect.x - out, rect.y - out, rect.w + out * 2.0, rect.h + out * 2.0);
        canvas.push_clip(&rounded(clip, 0.0));
        canvas.solid(color(line));
        canvas.stroke(&rounded(around, radius + out), Stroke::new(f64::from(wide)));
        canvas.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_focus_is_cut_only_where_it_was_before() {
        let clip = Rect::new(100.0, 100.0, 400.0, 200.0);
        let whole = opened(clip, Rect::new(100.0, 100.0, 80.0, 200.0), (6.0, 9.0));
        assert_eq!((whole.x, whole.y, whole.right(), whole.bottom()), (94.0, 91.0, 506.0, 309.0));
        let half = opened(clip, Rect::new(450.0, 60.0, 80.0, 100.0), (6.0, 9.0));
        assert_eq!((half.x, half.y, half.right(), half.bottom()), (94.0, 100.0, 500.0, 309.0));
    }

    #[test]
    fn every_icon_can_be_drawn() {
        for icon in &witty_screens::catalogue::catalogue().icons.icons {
            assert!(!BezPath::from_svg(&icon.path).unwrap().is_empty(), "{}", icon.name);
        }
    }
}
