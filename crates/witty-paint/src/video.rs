//! A film's frame as an app hands it over: 8-bit RGBA, or YUV planes (NV12 and P010) that the GPU turns into colour,
//! with or without HDR. [`Video::to_rgba`] does the same on the CPU, for drawing in memory: it is the reference the
//! GPU's shader (`video.wgsl`) is tested against.

/// The newest picture of a film, for where the scene has its video.
#[derive(Clone, Copy, Debug)]
pub struct Video<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels<'a>,
    /// `None` is SDR, as before. With HDR the GPU tone-maps the frame to what the screen can show.
    pub hdr: Option<Hdr>,
    /// Y'CbCr that uses all the codes rather than 16 to 235 (64 to 940 in 10 bits). Only for the planes.
    pub full_range: bool,
    /// Which weights of red, green and blue the planes were made with; [`Matrix::usual_for`] when the film doesn't
    /// say, and BT.2020 for HDR. Not for RGBA.
    pub matrix: Matrix,
    /// Changes whenever the picture does. The GPU only takes the pixels again when it has.
    pub serial: u64,
    /// How it sits where the scene has its video.
    pub placement: Placement,
    /// Subtitles that are pictures (PGS, DVB, DVD), drawn over the frame where they say, placed with it.
    pub subtitles: &'a [Overlay],
}

/// What a screen can show of a film, for [`crate::Gpu::retarget`]. Everything else in the window looks the same on each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Screen {
    /// Eight bits, and nothing brighter than white.
    #[default]
    Plain,
    /// Nothing brighter than white, in more than eight bits: a film of ten keeps them.
    Deep,
    /// `headroom` times as bright as white, now. It changes with the screen's brightness and the light around it.
    Bright { headroom: f32 },
}

/// The Y'CbCr of a film's planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    /// Non-constant luminance.
    Bt2020,
}

impl Matrix {
    /// What a picture of this many lines has when nothing is said: BT.601 up to 576 (standard definition), BT.709
    /// above.
    pub fn usual_for(height: u32) -> Self {
        if height <= 576 { Self::Bt601 } else { Self::Bt709 }
    }

    /// The weights of red and blue in the brightness, which the whole matrix follows from.
    fn weights(self) -> (f64, f64) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }
}

/// A subtitle that is a picture, over a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    pub width: u32,
    pub height: u32,
    /// 8-bit RGBA with straight (not premultiplied) alpha, rows with no gaps.
    pub rgba: std::sync::Arc<Vec<u8>>,
    /// Where it goes, in parts of the whole frame's width and height: x, y, width and height.
    pub rect: [f32; 4],
    /// The same for the same picture, and different for any other: the GPU keeps each one while it shows.
    pub key: u64,
}

impl Overlay {
    pub fn is_whole(&self) -> bool {
        self.width > 0 && self.height > 0 && self.rgba.len() == self.width as usize * self.height as usize * 4
    }

    /// Its pixels with the colour multiplied by alpha, as the drawing takes them.
    pub fn premultiplied(&self) -> Vec<u8> {
        let mut out = self.rgba.as_ref().clone();
        for pixel in out.as_chunks_mut::<4>().0 {
            let a = u16::from(pixel[3]);
            for c in &mut pixel[..3] {
                *c = ((u16::from(*c) * a + 127) / 255) as u8;
            }
        }
        out
    }
}

/// How the two eyes of a stored 3D picture sit in its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eyes {
    /// The left eye in the left half, the right eye in the right half.
    SideBySide,
    /// The left eye on top.
    OverUnder,
}

/// How a frame sits in the place the scene gives its video: which part of it, in what shape, how big.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The part of the frame that is shown, in parts of its width and height: x, y, width and height. One eye of a 3D
    /// picture is half of it.
    pub source: [f32; 4],
    /// The shape it is shown in, width over height. `None` is the shape of the pixels shown.
    pub shape: Option<f32>,
    pub fit: Fit,
    /// How much bigger than the fit makes it: 1 is none.
    pub zoom: f32,
    /// Both eyes in one picture, for red and cyan glasses: the left eye's red with the right eye's green and blue,
    /// mixed where each picture is turned into colour (the GPU's shader, or [`Video::to_rgba`]). The result is in the
    /// left eye's half of the frame, which `source` then shows.
    pub anaglyph: Option<Eyes>,
    /// A screen's effects on the picture, drawn by the shader. Without a GPU the picture is shown without them.
    pub effects: Option<Effects>,
}

/// What a game's picture is given on its way to the screen: the frame is then drawn at the screen's size, `out`.
/// A value that changes nothing is 0 for the effects and 1 for the colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effects {
    pub out: [u32; 2],
    /// The part cut off each side, across and down.
    pub crop: [f32; 2],
    /// 0 takes the nearest pixel, 1 blends across the seams only, 2 blends.
    pub sample: u8,
    pub curve: f32,
    pub glow: f32,
    pub scanlines: f32,
    pub grid: f32,
    pub mask: f32,
    pub vignette: f32,
    pub contrast: f32,
    pub brightness: f32,
    pub saturation: f32,
    pub gamma: f32,
}

impl Default for Placement {
    fn default() -> Self {
        Self { source: [0.0, 0.0, 1.0, 1.0], shape: None, fit: Fit::Contain, zoom: 1.0, anaglyph: None, effects: None }
    }
}

/// How the shape of the picture meets the shape of its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// All of it, with bars where it doesn't reach.
    #[default]
    Contain,
    /// All of the place, and the edges of the picture cut off.
    Cover,
    /// All of the place, and the picture pulled to its shape.
    Stretch,
}

impl Placement {
    /// Where the part shown goes in `area` (`x`, `y`, width and height, in points), for a frame of this many pixels.
    pub fn place(&self, area: [f32; 4], width: u32, height: u32) -> [f32; 4] {
        let [x, y, w, h] = area;
        let [_, _, part_w, part_h] = self.source.map(|part| part.clamp(0.0, 1.0));
        let pixels = (width as f32 * part_w, height as f32 * part_h);
        let shape = self.shape.filter(|shape| shape.is_finite() && *shape > 0.0).unwrap_or(if pixels.1 > 0.0 {
            pixels.0 / pixels.1
        } else {
            1.0
        });
        let (mut out_w, mut out_h) = match self.fit {
            Fit::Stretch => (w, h),
            Fit::Contain if w / h > shape => (h * shape, h),
            Fit::Contain => (w, w / shape),
            Fit::Cover if w / h > shape => (w, w / shape),
            Fit::Cover => (h * shape, h),
        };
        let zoom = if self.zoom.is_finite() && self.zoom > 0.0 { self.zoom } else { 1.0 };
        (out_w, out_h) = (out_w * zoom, out_h * zoom);
        [x + (w - out_w) / 2.0, y + (h - out_h) / 2.0, out_w, out_h]
    }
}

/// How a frame's bytes are laid out.
#[derive(Clone, Copy, Debug)]
pub enum Pixels<'a> {
    /// 8 bits per channel, rows one after the other with no gaps, and opaque. Plain SDR costs nothing more than a copy.
    Rgba(&'a [u8]),
    /// 8-bit 4:2:0: a plane of Y, then a plane of U and V pairs at half the width and height.
    Nv12(Planes<'a>),
    /// 10-bit 4:2:0 as decoders hand it over: like NV12, but each sample is a little-endian `u16` with its ten bits at
    /// the top (`code << 6`). Strides are in bytes.
    P010(Planes<'a>),
    /// The system shows the film itself, on a layer of its own under the window, as a television's player does. The
    /// painter leaves the window clear there and says where it is.
    Under(&'a dyn Under),
    /// NV12 or P010 that is in the graphics card's memory already, where the system's decoder put it.
    Held(&'a dyn Held),
}

/// A picture the graphics card can draw from without a copy.
pub trait Held: std::fmt::Debug + std::any::Any {
    /// P010 rather than NV12.
    fn ten_bit(&self) -> bool;
    /// Its two planes as textures of `device`, of the picture's own size: Y in `R8Unorm` and the pairs in `Rg8Unorm`,
    /// or for ten bits, a sample's two bytes in two channels, `Rg8Unorm` and `Rgba8Unorm`. They are only read, and
    /// their memory has to last until the last of them is dropped. `None` when it can't be done: the planes are copied
    /// then.
    fn textures(&self, device: &wgpu::Device) -> Option<[wgpu::Texture; 2]>;
    /// Its planes in ordinary memory, for that and for drawing without a GPU.
    fn planes(&self) -> Planes<'_>;
}

/// A film that is shown under the window by the system.
pub trait Under: std::fmt::Debug {
    /// Where the whole frame goes, in pixels of the window: x, y, width and height. It may reach past where it is seen.
    fn at(&self, frame: [f32; 4]);
}

/// The two planes of NV12 or P010. The strides are in bytes, and can be more than a row needs.
#[derive(Clone, Copy, Debug)]
pub struct Planes<'a> {
    pub y: &'a [u8],
    pub y_stride: usize,
    pub uv: &'a [u8],
    pub uv_stride: usize,
}

/// What HDR video says about itself. The primaries are BT.2020.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hdr {
    pub transfer: Transfer,
    pub primaries: Primaries,
    /// The brightest the picture gets, if it says. HLG uses it for how bright its screen is meant to be (1000 when
    /// unknown). PQ doesn't need it.
    pub peak_nits: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// SMPTE ST 2084, HDR10 and Dolby Vision's base layer.
    Pq,
    /// ARIB STD-B67 (BT.2100).
    Hlg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primaries {
    Bt2020,
}

impl<'a> Video<'a> {
    /// The same frame from ordinary memory, where it was only held by the graphics card.
    #[must_use]
    pub fn in_memory(mut self) -> Video<'a> {
        if let Pixels::Held(held) = self.pixels {
            self.pixels = if held.ten_bit() { Pixels::P010(held.planes()) } else { Pixels::Nv12(held.planes()) };
        }
        self
    }

    /// Whether its samples have ten bits.
    pub fn ten_bit(&self) -> bool {
        match self.pixels {
            Pixels::P010(_) => true,
            Pixels::Held(held) => held.ten_bit(),
            _ => false,
        }
    }

    /// Whether the bytes are as long as the size says. A frame that isn't is left undrawn.
    pub fn is_whole(&self) -> bool {
        let (w, h) = (self.width as usize, self.height as usize);
        if w == 0 || h == 0 {
            return false;
        }
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let plane = |data: &[u8], stride: usize, row: usize, rows: usize| {
            stride >= row && data.len() >= stride * (rows - 1) + row
        };
        match self.pixels {
            Pixels::Rgba(bytes) => bytes.len() == w * h * 4,
            Pixels::Nv12(p) => plane(p.y, p.y_stride, w, h) && plane(p.uv, p.uv_stride, cw * 2, ch),
            Pixels::P010(p) => plane(p.y, p.y_stride, w * 2, h) && plane(p.uv, p.uv_stride, cw * 4, ch),
            // There is nothing to draw it from.
            Pixels::Under(_) => false,
            // Looking would read it back from the graphics card. What is read is looked at then.
            Pixels::Held(_) => true,
        }
    }

    /// Y'CbCr to RGB, row by row.
    pub(crate) fn coefficients(&self) -> [[f32; 4]; 4] {
        let bits = if self.ten_bit() { 10 } else { 8 };
        yuv_matrix(self.matrix, bits, self.full_range)
    }

    /// The frame as the screen shows it: 8-bit opaque RGBA, converted and tone-mapped like the shader does. For drawing
    /// without a GPU, where the copy is a small part of what it costs; the GPU never goes through here.
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        if let Pixels::Held(_) = self.pixels {
            return self.in_memory().to_rgba();
        }
        if !self.is_whole() {
            return None;
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let rgb = |c: [f32; 3]| {
            let c = c.map(|c| c.clamp(0.0, 1.0));
            let c = match self.hdr {
                None => c,
                Some(Hdr { transfer: Transfer::Pq, .. }) => map_down(c),
                Some(Hdr { transfer: Transfer::Hlg, peak_nits, .. }) => {
                    map_light(hlg_to_light(c, peak_nits.filter(|peak| *peak > 0.0).unwrap_or(1000.0)))
                }
            };
            c.map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        };
        let mut out = Vec::with_capacity(w * h * 4);
        match self.pixels {
            Pixels::Rgba(bytes) if self.hdr.is_none() => out.extend_from_slice(bytes),
            Pixels::Rgba(bytes) => {
                for pixel in bytes.as_chunks::<4>().0 {
                    let [r, g, b] = rgb([pixel[0], pixel[1], pixel[2]].map(|c| f32::from(c) / 255.0));
                    out.extend([r, g, b, 255]);
                }
            }
            Pixels::Under(_) | Pixels::Held(_) => return None,
            Pixels::Nv12(p) | Pixels::P010(p) => {
                let ten = matches!(self.pixels, Pixels::P010(_));
                let matrix = self.coefficients();
                let sample = |plane: &[u8], stride: usize, x: usize, y: usize, at: usize| -> f32 {
                    // `at` counts samples across the row, whatever their size.
                    if ten {
                        let i = y * stride + (x + at) * 2;
                        f32::from(u16::from_le_bytes([plane[i], plane[i + 1]])) / 65472.0
                    } else {
                        f32::from(plane[y * stride + x + at]) / 255.0
                    }
                };
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
                let chroma_at = |x: i64, y: i64| -> [f32; 2] {
                    let x = x.clamp(0, cw as i64 - 1) as usize;
                    let y = y.clamp(0, ch as i64 - 1) as usize;
                    [sample(p.uv, p.uv_stride, 0, y, x * 2), sample(p.uv, p.uv_stride, 0, y, x * 2 + 1)]
                };
                for y in 0..h {
                    for x in 0..w {
                        let luma = sample(p.y, p.y_stride, 0, y, x);
                        // Between the four nearest chroma samples, as the shader does.
                        let (fx, fy) = ((x as f32 + 0.5) * 0.5 - 0.5, (y as f32 + 0.5) * 0.5 - 0.5);
                        let (bx, by) = (fx.floor(), fy.floor());
                        let (tx, ty) = (fx - bx, fy - by);
                        let (ix, iy) = (bx as i64, by as i64);
                        let mix =
                            |a: [f32; 2], b: [f32; 2], t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                        let top = mix(chroma_at(ix, iy), chroma_at(ix + 1, iy), tx);
                        let bottom = mix(chroma_at(ix, iy + 1), chroma_at(ix + 1, iy + 1), tx);
                        let [u, v] = mix(top, bottom, ty);
                        let yuv = [luma, u, v, 1.0];
                        let row = |r: usize| (0..4).map(|c| matrix[r][c] * yuv[c]).sum::<f32>();
                        let [r, g, b] = rgb([row(0), row(1), row(2)]);
                        out.extend([r, g, b, 255]);
                    }
                }
            }
        }
        if let Some(eyes) = self.placement.anaglyph {
            anaglyph(&mut out, w, h, eyes);
        }
        Some(out)
    }
}

/// Red from the left eye, green and blue from the right, into the left eye's half, as the shader does.
fn anaglyph(rgba: &mut [u8], w: usize, h: usize, eyes: Eyes) {
    let (ew, eh, offset) = match eyes {
        Eyes::SideBySide => (w / 2, h, w / 2),
        Eyes::OverUnder => (w, h / 2, h / 2 * w),
    };
    for y in 0..eh {
        for x in 0..ew {
            let left = (y * w + x) * 4;
            let right = left + offset * 4;
            rgba[left + 1] = rgba[right + 1];
            rgba[left + 2] = rgba[right + 2];
        }
    }
}

/// Y'CbCr to RGB as a matrix to multiply `[Y, Cb, Cr, 1]` by, row by row. `bits` is 8 or 10, the codes' size.
/// Limited range is 16 to 235 (luma) and 16 to 240 (chroma), scaled up from 8 bits.
pub(crate) fn yuv_matrix(matrix: Matrix, bits: u32, full_range: bool) -> [[f32; 4]; 4] {
    let (kr, kb) = matrix.weights();
    let kg = 1.0 - kr - kb;
    let top = f64::from((1_u32 << bits) - 1);
    let shift = f64::from(1_u32 << (bits - 8));
    let (y_scale, c_scale, y_off) =
        if full_range { (1.0, 1.0, 0.0) } else { (top / (219.0 * shift), top / (224.0 * shift), 16.0 * shift / top) };
    let c_off = 128.0 * shift / top;
    let rv = c_scale * 2.0 * (1.0 - kr);
    let bu = c_scale * 2.0 * (1.0 - kb);
    let gu = -c_scale * 2.0 * (1.0 - kb) * kb / kg;
    let gv = -c_scale * 2.0 * (1.0 - kr) * kr / kg;
    let f = |x: f64| x as f32;
    [
        [f(y_scale), 0.0, f(rv), f(-y_scale * y_off - rv * c_off)],
        [f(y_scale), f(gu), f(gv), f(-y_scale * y_off - (gu + gv) * c_off)],
        [f(y_scale), f(bu), 0.0, f(-y_scale * y_off - bu * c_off)],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// PQ (ST 2084) to light, with 1.0 for 10 000 nits.
pub(crate) fn pq_to_light(v: f32) -> f32 {
    let (m1, m2, c1, c2, c3) = (0.159_301_76, 78.84375, 0.8359375, 18.851_562, 18.6875);
    let p = v.max(0.0).powf(1.0 / m2);
    ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

/// HLG to light with 1.0 for 100 nits, on a screen of `peak` nits.
pub(crate) fn hlg_to_light(v: [f32; 3], peak: f32) -> [f32; 3] {
    let (a, b, c) = (0.178_832_77_f32, 0.284_668_92_f32, 0.559_910_7_f32);
    let scene = v.map(|v| if v <= 0.5 { v * v / 3.0 } else { (((v - c) / a).exp() + b) / 12.0 });
    let luma = (scene[0] * 0.2627 + scene[1] * 0.6780 + scene[2] * 0.0593).max(0.000_001);
    let gamma = 1.2 + 0.42 * (peak / 1000.0).log10();
    scene.map(|e| e * luma.powf(gamma - 1.0) * peak / 100.0)
}

/// The player's roll-off and BT.2020 to BT.709, from light with 1.0 for 100 nits, to what an sRGB screen takes.
pub(crate) fn map_light(light: [f32; 3]) -> [f32; 3] {
    // Columns, as the shader writes them.
    let columns = [[1.6605, -0.1246, -0.0182], [-0.5876, 1.1329, -0.1006], [-0.0728, -0.0083, 1.1187]];
    let mut out = [0.0_f32; 3];
    for (row, out) in out.iter_mut().enumerate() {
        let c = (0..3).map(|col| columns[col][row] * light[col]).sum::<f32>().max(0.0);
        *out = (c / (1.0 + c / 4.0)).powf(1.0 / 2.2);
    }
    out
}

pub(crate) fn map_down(pq: [f32; 3]) -> [f32; 3] {
    map_light(pq.map(|v| pq_to_light(v) * 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WGSL: &str = include_str!("video.wgsl");

    fn near(a: f32, b: f32, within: f32) {
        assert!((a - b).abs() <= within, "{a} is not within {within} of {b}");
    }

    fn planes<'a>(y: &'a [u8], y_stride: usize, uv: &'a [u8], uv_stride: usize) -> Planes<'a> {
        Planes { y, y_stride, uv, uv_stride }
    }

    fn video<'a>(pixels: Pixels<'a>, hdr: Option<Hdr>, full_range: bool) -> Video<'a> {
        Video {
            width: 2,
            height: 2,
            pixels,
            hdr,
            full_range,
            matrix: if hdr.is_some() { Matrix::Bt2020 } else { Matrix::Bt709 },
            serial: 1,
            placement: Placement::default(),
            subtitles: &[],
        }
    }

    const PQ: Option<Hdr> = Some(Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: None });

    #[test]
    fn the_shader_is_valid() {
        let module =
            naga::front::wgsl::parse_str(WGSL).unwrap_or_else(|error| panic!("{}", error.emit_to_string(WGSL)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn pq_has_its_known_points() {
        // 0 is dark, 1 is 10 000 nits, and 0.5081 is about 100 nits (SDR white), by the standard.
        near(pq_to_light(0.0), 0.0, 1e-7);
        near(pq_to_light(1.0), 1.0, 1e-4);
        near(pq_to_light(0.508_078) * 10_000.0, 100.0, 0.5);
        // 0.7518 is about 1000 nits.
        near(pq_to_light(0.751_827) * 10_000.0, 1000.0, 5.0);
    }

    #[test]
    fn hlg_reference_white_is_a_screens_white() {
        // 0.75 is the signal for the nominal white of an HLG picture: 203 nits on a 1000-nit screen.
        let nits = hlg_to_light([0.75; 3], 1000.0).map(|light| light * 100.0);
        near(nits[0], 203.0, 3.0);
        near(nits[1], nits[0], 1e-3);
        let full = hlg_to_light([1.0; 3], 1000.0).map(|light| light * 100.0);
        near(full[0], 1000.0, 1.0);
    }

    #[test]
    fn the_roll_off_keeps_highlights_and_black_stays_black() {
        assert_eq!(map_down([0.0; 3]), [0.0; 3]);
        let white = map_down([0.508_078; 3]);
        // 100 nits of grey: 1 / (1 + 1/4), then the screen's curve.
        near(white[0], (1.0_f32 / 1.25).powf(1.0 / 2.2), 0.01);
        // 1000 nits is brighter, and clips: the roll-off's white is 400 nits, as the player has it.
        let bright = map_down([0.75; 3]);
        assert!(bright[0] > white[0] && bright[0] > 1.0, "{bright:?}");
        near(bright[0], bright[2], 0.01);
    }

    #[test]
    fn matrices_are_the_standards() {
        // BT.709 limited range: Y 16 is black, 235 is white, no colour.
        let m = yuv_matrix(Matrix::Bt709, 8, false);
        let apply = |m: [[f32; 4]; 4], y: f32, u: f32, v: f32| {
            let c = [y / 255.0, u / 255.0, v / 255.0, 1.0];
            [0, 1, 2].map(|r| (0..4).map(|k| m[r][k] * c[k]).sum::<f32>())
        };
        let black = apply(m, 16.0, 128.0, 128.0);
        let white = apply(m, 235.0, 128.0, 128.0);
        for c in 0..3 {
            near(black[c], 0.0, 1e-4);
            near(white[c], 1.0, 1e-4);
        }
        // Full range: 0 and 255, and 709's red is Cr 255 of the middle grey: R = Y + 1.5748 (Cr - 0.5).
        let m = yuv_matrix(Matrix::Bt709, 8, true);
        let red = apply(m, 128.0, 128.0, 255.0);
        near(red[0], 128.0 / 255.0 + 1.5748 * (127.0 / 255.0), 1e-3);
        // 2020's is 1.4746.
        let m = yuv_matrix(Matrix::Bt2020, 8, true);
        let red = apply(m, 128.0, 128.0, 255.0);
        near(red[0], 128.0 / 255.0 + 1.4746 * (127.0 / 255.0), 1e-3);
        // 10 bits, limited range: 64 and 940 are black and white.
        let m = yuv_matrix(Matrix::Bt2020, 10, false);
        let ten = |code: f32| code / 1023.0;
        let at = |y: f32| {
            let c = [ten(y), ten(512.0), ten(512.0), 1.0];
            (0..4).map(|k| m[0][k] * c[k]).sum::<f32>()
        };
        near(at(64.0), 0.0, 1e-4);
        near(at(940.0), 1.0, 1e-4);
    }

    /// The codes of black, white, red, green, blue and mid grey for each matrix and range, worked out from the
    /// standards' weights: 8 bits, then 10.
    #[rustfmt::skip]
    const CODES: [(Matrix, bool, [[u16; 3]; 6], [[u16; 3]; 6]); 6] = [
        (Matrix::Bt601, false,
         [[16, 128, 128], [235, 128, 128], [81, 90, 240], [145, 54, 34], [41, 240, 110], [126, 128, 128]],
         [[64, 512, 512], [940, 512, 512], [326, 361, 960], [578, 215, 137], [164, 960, 439], [504, 512, 512]]),
        (Matrix::Bt601, true,
         [[0, 128, 128], [255, 128, 128], [76, 85, 255], [150, 44, 21], [29, 255, 107], [128, 128, 128]],
         [[0, 512, 512], [1023, 512, 512], [306, 339, 1023], [601, 173, 84], [117, 1023, 429], [514, 512, 512]]),
        (Matrix::Bt709, false,
         [[16, 128, 128], [235, 128, 128], [63, 102, 240], [173, 42, 26], [32, 240, 118], [126, 128, 128]],
         [[64, 512, 512], [940, 512, 512], [250, 409, 960], [691, 167, 105], [127, 960, 471], [504, 512, 512]]),
        (Matrix::Bt709, true,
         [[0, 128, 128], [255, 128, 128], [54, 99, 255], [182, 30, 12], [18, 255, 116], [128, 128, 128]],
         [[0, 512, 512], [1023, 512, 512], [217, 395, 1023], [732, 118, 47], [74, 1023, 465], [514, 512, 512]]),
        (Matrix::Bt2020, false,
         [[16, 128, 128], [235, 128, 128], [74, 97, 240], [164, 47, 25], [29, 240, 119], [126, 128, 128]],
         [[64, 512, 512], [940, 512, 512], [294, 387, 960], [658, 189, 100], [116, 960, 476], [504, 512, 512]]),
        (Matrix::Bt2020, true,
         [[0, 128, 128], [255, 128, 128], [67, 92, 255], [173, 36, 11], [15, 255, 118], [128, 128, 128]],
         [[0, 512, 512], [1023, 512, 512], [269, 369, 1023], [694, 143, 42], [61, 1023, 471], [514, 512, 512]]),
    ];
    const COLOURS: [[u8; 3]; 6] = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 128, 128]];

    #[test]
    fn each_matrix_and_range_gives_its_known_colours() {
        for (matrix, full_range, eight, ten) in CODES {
            for (at, colour) in COLOURS.into_iter().enumerate() {
                let check = |pixels: Pixels<'_>| {
                    let mut frame = video(pixels, None, full_range);
                    frame.matrix = matrix;
                    let rgba = frame.to_rgba().unwrap();
                    assert!(
                        rgba[..3].iter().zip(colour).all(|(got, want)| got.abs_diff(want) <= 1),
                        "{matrix:?}, full {full_range}: {:?} for {colour:?}",
                        &rgba[..3]
                    );
                };
                let [y, u, v] = eight[at].map(|code| code as u8);
                check(Pixels::Nv12(planes(&[y; 4], 2, &[u, v], 2)));
                let [y, u, v] = ten[at];
                check(Pixels::P010(planes(&p010(&[y; 4]), 4, &p010(&[u, v]), 4)));
            }
        }
    }

    #[test]
    fn what_holds_when_nothing_is_said_goes_by_the_height() {
        for (height, matrix) in
            [(480, Matrix::Bt601), (576, Matrix::Bt601), (577, Matrix::Bt709), (2160, Matrix::Bt709)]
        {
            assert_eq!(Matrix::usual_for(height), matrix, "{height} lines");
        }
    }

    #[test]
    fn nv12_becomes_the_colours_it_has() {
        // Four pixels of grey with one chroma sample: Y 16, 82, 145, 235 over neutral chroma, limited range.
        let y = [16, 82, 145, 235];
        let uv = [128, 128];
        let frame = video(Pixels::Nv12(planes(&y, 2, &uv, 2)), None, false);
        let rgba = frame.to_rgba().unwrap();
        let grey = |code: f32| ((code - 16.0) * 255.0 / 219.0 + 0.5) as u8;
        for (at, code) in [16.0, 82.0, 145.0, 235.0].into_iter().enumerate() {
            assert_eq!(rgba[at * 4], grey(code));
            assert_eq!(&rgba[at * 4 + 1..at * 4 + 4], &[grey(code), grey(code), 255][..]);
        }
        // A pure red in BT.709 limited range: Y 63, Cb 102, Cr 240.
        let y = [63; 4];
        let uv = [102, 240];
        let rgba = video(Pixels::Nv12(planes(&y, 2, &uv, 2)), None, false).to_rgba().unwrap();
        assert!(rgba[0] >= 253 && rgba[1] <= 2 && rgba[2] <= 2, "{:?}", &rgba[..4]);
    }

    #[test]
    fn strides_can_be_wider_than_the_rows() {
        // Each row has two bytes of padding, which must never show.
        let y = [16, 235, 99, 99, 235, 16, 99, 99];
        let uv = [128, 128, 99, 99];
        let wide = video(Pixels::Nv12(planes(&y, 4, &uv, 4)), None, false).to_rgba().unwrap();
        let tight = [16, 235, 235, 16];
        let same = video(Pixels::Nv12(planes(&tight, 2, &uv[..2], 2)), None, false).to_rgba().unwrap();
        assert_eq!(wide, same);
    }

    #[test]
    fn full_range_uses_every_code() {
        let y = [0, 255, 0, 255];
        let uv = [128, 128];
        let rgba = video(Pixels::Nv12(planes(&y, 2, &uv, 2)), None, true).to_rgba().unwrap();
        assert_eq!((rgba[0], rgba[4]), (0, 255));
        let limited = video(Pixels::Nv12(planes(&y, 2, &uv, 2)), None, false).to_rgba().unwrap();
        assert_eq!((limited[0], limited[4]), (0, 255), "limited range clips what is past its black and white");
    }

    fn p010(codes: &[u16]) -> Vec<u8> {
        codes.iter().flat_map(|code| (code << 6).to_le_bytes()).collect()
    }

    #[test]
    fn p010_is_ten_bits_in_the_top() {
        // HDR10 limited range: Y 64 is black. Y 508 over neutral chroma 512 is PQ ~0.5 and 100 nits of grey.
        let y = p010(&[64, 508, 940, 508]);
        let uv = p010(&[512, 512]);
        let frame = video(Pixels::P010(planes(&y, 4, &uv, 4)), PQ, false);
        let rgba = frame.to_rgba().unwrap();
        assert_eq!(&rgba[..3], &[0, 0, 0]);
        // Grey in, grey out. 100 nits sits just under the roll-off's white: 0.8 to the power of 1/2.2.
        near(f32::from(rgba[4]), 255.0 * (1.0_f32 / 1.25).powf(1.0 / 2.2), 3.0);
        near(f32::from(rgba[4]), f32::from(rgba[5]), 2.0);
        assert!(rgba[8] > rgba[4], "{} {}", rgba[8], rgba[4]);
        assert_eq!(rgba[7], 255);
        // The same code in 8-bit planes is a different, darker thing: P010's top bits are not 8-bit codes.
        let eight = video(Pixels::Nv12(planes(&[64, 127, 235, 127], 2, &[128, 128], 2)), PQ, false);
        let eight = eight.to_rgba().unwrap();
        near(f32::from(eight[4]), f32::from(rgba[4]), 3.0);
    }

    #[test]
    fn rgba_with_hdr_is_tone_mapped_and_without_it_is_untouched() {
        let rgba = [0, 0, 0, 255, 130, 130, 130, 255, 255, 255, 255, 255, 10, 20, 30, 255];
        let sdr = video(Pixels::Rgba(&rgba), None, false);
        assert_eq!(sdr.to_rgba().unwrap(), rgba);
        let hdr = video(Pixels::Rgba(&rgba), PQ, false).to_rgba().unwrap();
        assert_eq!(&hdr[..4], &[0, 0, 0, 255]);
        assert!(hdr[4] > 100 && hdr[8] > hdr[4]);
    }

    #[test]
    fn a_frame_with_too_few_bytes_is_not_drawn() {
        assert!(video(Pixels::Rgba(&[0; 15]), None, false).to_rgba().is_none());
        let y = [0; 3];
        assert!(video(Pixels::Nv12(planes(&y, 2, &[128, 128], 2)), None, false).to_rgba().is_none());
        assert!(
            video(Pixels::Nv12(planes(&[0; 4], 1, &[128, 128], 2)), None, false).to_rgba().is_none(),
            "stride < row"
        );
    }

    // Was: nothing before: red and cyan 3D was refused and the picture shown as stored.
    #[test]
    fn red_and_cyan_take_red_from_the_left_eye_and_the_rest_from_the_right() {
        // Side by side: left eye pure red-ish, right eye pure cyan-ish.
        let rgba = [200, 10, 20, 255, 30, 140, 150, 255, 200, 10, 20, 255, 30, 140, 150, 255];
        let mut frame = video(Pixels::Rgba(&rgba), None, false);
        frame.placement.anaglyph = Some(Eyes::SideBySide);
        let out = frame.to_rgba().unwrap();
        assert_eq!(&out[..4], &[200, 140, 150, 255], "top row, left half");
        assert_eq!(&out[8..12], &[200, 140, 150, 255], "bottom row, left half");
        // Over-under: the top row is the left eye.
        frame.placement.anaglyph = Some(Eyes::OverUnder);
        let out = frame.to_rgba().unwrap();
        assert_eq!(&out[..8], &[200, 10, 20, 255, 30, 140, 150, 255], "the pair is the same picture twice");
        let top_bottom = [9, 1, 2, 255, 9, 1, 2, 255, 7, 50, 60, 255, 7, 50, 60, 255];
        let mut frame = video(Pixels::Rgba(&top_bottom), None, false);
        frame.placement.anaglyph = Some(Eyes::OverUnder);
        assert_eq!(&frame.to_rgba().unwrap()[..8], &[9, 50, 60, 255, 9, 50, 60, 255]);
    }

    #[test]
    fn a_picture_subtitle_is_premultiplied_for_drawing() {
        let rgba = [255, 255, 255, 128, 10, 20, 30, 0, 100, 50, 0, 255];
        let overlay = Overlay { width: 3, height: 1, rgba: rgba.to_vec().into(), rect: [0.1, 0.8, 0.8, 0.1], key: 1 };
        assert!(overlay.is_whole());
        assert_eq!(overlay.premultiplied(), [128, 128, 128, 128, 0, 0, 0, 0, 100, 50, 0, 255]);
        assert!(!Overlay { width: 2, ..overlay }.is_whole());
    }
}
