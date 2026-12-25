//! The GPU has to draw what [`render`] draws. Set `WITTY_SNAPSHOTS` to a folder to look at both.

use std::sync::OnceLock;

use wgpu::{
    BufferDescriptor, BufferUsages, Extent3d, TexelCopyBufferInfo, TexelCopyBufferLayout, TextureDescriptor,
    TextureDimension, TextureFormat, TextureUsages,
};
use witty_page::{Space, parse, still};
use witty_paint::{
    Fit, Gpu, Hdr, Marks, Matrix, Overlay, Pictures, Pixels, Pixmap, Placement, Planes, Primaries, Screen, Text,
    Transfer, Video, View, Views, render,
};
use witty_scene::{Paint, Rect, Scene, Theme as Colours};
use witty_screens::scene::Theme;

// 1280 pixels of 4 bytes is a multiple of 256, which copying from a texture needs.
const SIZE: (f32, f32) = (1280.0, 800.0);
/// Out of 255, on average. The two renderers smooth edges a little differently.
const CLOSE: f64 = 1.0;

fn marks(scene: &Scene) -> Marks {
    Marks { focused: scene.default_focus, ..Marks::default() }
}

/// A diagonal of two colours for each picture on the page, so one that is turned, stretched or missing shows.
fn pictures(scene: &Scene) -> Pictures {
    let mut pictures = Pictures::default();
    for (at, node) in scene.nodes.iter().enumerate() {
        let Paint::Image { url, .. } = &node.paint else { continue };
        let (width, height) = (200, 120);
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let shade = if x * height > y * width { 230 } else { 60 };
                pixels.extend_from_slice(&[shade, (at * 37 % 256) as u8, 120, 255]);
            }
        }
        pictures.insert(url.as_str(), Pictures::from_rgba(width, height, &pixels).unwrap());
    }
    pictures
}

type MakeViews<'a> = &'a dyn Fn(&wgpu::Device, &wgpu::Queue) -> Views;

fn gpu() -> Option<&'static (wgpu::Device, wgpu::Queue)> {
    // One device for the whole run: some drivers (software Vulkan) hang when a process makes several.
    static DEVICE: OnceLock<Option<(wgpu::Device, wgpu::Queue)>> = OnceLock::new();
    DEVICE
        .get_or_init(|| {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
            let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
            // Say which kind of device this is, so a log shows whether the comparison ran on real hardware.
            let info = adapter.get_info();
            eprintln!("GPU: {} ({:?}, {:?})", info.name, info.device_type, info.backend);
            let wants = wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            };
            Some(pollster::block_on(adapter.request_device(&wants)).unwrap())
        })
        .as_ref()
}

fn with_gpu(
    scene: &Scene,
    text: &mut Text,
    pictures: &mut Pictures,
    video: Option<Video<'_>>,
    make_views: MakeViews<'_>,
) -> Option<Pixmap> {
    let (device, queue) = gpu()?;
    let (width, height) = (SIZE.0 as u32, SIZE.1 as u32);
    let size = Extent3d { width, height, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba8Unorm;
    let target = device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let views = make_views(device, queue);
    let mut gpu = Gpu::new(device, queue, format, width, height);
    // A few pictures go up in each frame, so it takes a few frames.
    for frame in 0.. {
        assert!(frame < 50, "the pictures never all arrive");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let more = gpu
            .render(scene, 1.0, marks(scene), text, pictures, device, queue, &mut encoder, &view, video, &views, 1.0)
            .unwrap();
        queue.submit([encoder.finish()]);
        if !more {
            break;
        }
    }
    let copy = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(width * height * 4),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let rows = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: None };
    encoder.copy_texture_to_buffer(target.as_image_copy(), TexelCopyBufferInfo { buffer: &copy, layout: rows }, size);
    queue.submit([encoder.finish()]);
    copy.slice(..).map_async(wgpu::MapMode::Read, |done| done.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = copy.slice(..).get_mapped_range().unwrap().to_vec();
    Some(Pixmap::from_parts(bytes, width as u16, height as u16, Default::default()))
}

#[test]
fn the_gpu_draws_what_memory_draws() {
    let page = parse(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    let mut text = Text::default();
    let space = Space { size: SIZE, ..Space::default() };
    let scene = still(page, space, &Theme::sample(), &mut text);
    let memory = render(&scene, 1.0, marks(&scene), &mut text, &pictures(&scene), None, &Views::default());
    let Some(gpu) = with_gpu(&scene, &mut text, &mut pictures(&scene), None, &|_, _| Views::default()) else {
        assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
        eprintln!("No GPU here, so there's nothing to compare");
        return;
    };
    let apart: u64 = memory
        .data_as_u8_slice()
        .iter()
        .zip(gpu.data_as_u8_slice())
        .map(|(one, other)| u64::from(one.abs_diff(*other)))
        .sum();
    let apart = apart as f64 / memory.data_as_u8_slice().len() as f64;
    if let Some(folder) = std::env::var_os("WITTY_SNAPSHOTS") {
        let folder = std::path::Path::new(&folder);
        std::fs::write(folder.join("gpu.png"), gpu.into_png().unwrap()).unwrap();
        std::fs::write(folder.join("memory.png"), memory.into_png().unwrap()).unwrap();
    }
    assert!(apart < CLOSE, "they are {apart:.2} apart");
}

/// A frame sits in its place as it is asked: all of it with bars, one eye of a side by side picture, filled, zoomed.
#[test]
fn the_film_sits_as_it_is_asked() {
    // Left half red, right half blue: a side by side picture of 200 by 100.
    let (width, height) = (200usize, 100usize);
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| if at % width < width / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })
        .collect();
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    // A square place: a wide picture has bars above and below.
    scene.push("video", Rect::new(0.0, 0.0, 400.0, 400.0), None, Paint::Video);
    let mut text = Text::default();
    let draw = |placement: Placement, text: &mut Text| {
        let video = Video {
            width: width as u32,
            height: height as u32,
            pixels: Pixels::Rgba(&pixels),
            hdr: None,
            full_range: false,
            matrix: Matrix::Bt709,
            serial: 1,
            placement,
            subtitles: &[],
        };
        render(&scene, 1.0, Marks::default(), text, &Pictures::default(), Some(video), &Views::default())
    };
    let at = |memory: &Pixmap, x: usize, y: usize| {
        let pixel = memory.data()[y * usize::from(memory.width()) + x];
        (pixel.r, pixel.b, pixel.a)
    };
    // All of it: 400 by 200 in the middle, nothing above.
    let whole = draw(Placement::default(), &mut text);
    assert_eq!(at(&whole, 200, 50).2, 0);
    assert_eq!(at(&whole, 50, 200), (255, 0, 255));
    assert_eq!(at(&whole, 350, 200), (0, 255, 255));
    // One eye, in the shape of the whole frame: red only, the same size.
    let eye = Placement { source: [0.0, 0.0, 0.5, 1.0], shape: Some(2.0), ..Placement::default() };
    let eye = draw(eye, &mut text);
    assert_eq!(at(&eye, 350, 200), (255, 0, 255));
    assert_eq!(at(&eye, 200, 50).2, 0);
    // Filling the place: no bars.
    let fill = draw(Placement { fit: Fit::Cover, ..Placement::default() }, &mut text);
    assert_eq!(at(&fill, 200, 10).2, 255);
    // Zoomed twice: the middle of the picture fills the width, cut to the place.
    let zoom = draw(Placement { zoom: 2.0, ..Placement::default() }, &mut text);
    assert_eq!(at(&zoom, 10, 200), (255, 0, 255));
    assert_eq!(at(&zoom, 200, 5).2, 255);
    // Beside the place, nothing: the picture is cut to it.
    let wider = 400 + 20;
    assert_eq!(at(&zoom, wider, 200).2, 0);
}

/// Was: nothing before: subtitles that are pictures were burned in by the server. They sit on the frame where they say,
/// and move with it as it is placed.
#[test]
fn a_picture_subtitle_sits_on_the_frame() {
    let (width, height) = (200usize, 100usize);
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| if at % width < width / 2 { [255, 0, 0, 255] } else { [0, 0, 255, 255] })
        .collect();
    let green = [0, 255, 0, 255].repeat(8);
    let subtitle = Overlay { width: 4, height: 2, rgba: green.into(), rect: [0.25, 0.5, 0.5, 0.25], key: 7 };
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(0.0, 0.0, 400.0, 400.0), None, Paint::Video);
    let mut text = Text::default();
    let draw = |placement: Placement, text: &mut Text| {
        let subtitles = [subtitle.clone()];
        let video = Video {
            width: width as u32,
            height: height as u32,
            pixels: Pixels::Rgba(&pixels),
            hdr: None,
            full_range: false,
            matrix: Matrix::Bt709,
            serial: 1,
            placement,
            subtitles: &subtitles,
        };
        render(&scene, 1.0, Marks::default(), text, &Pictures::default(), Some(video), &Views::default())
    };
    let at = |memory: &Pixmap, x: usize, y: usize| {
        let pixel = memory.data()[y * usize::from(memory.width()) + x];
        (pixel.r, pixel.g, pixel.b)
    };
    // The whole frame is 400 by 200, from y 100: the subtitle is x 100 to 300, y 200 to 250.
    let whole = draw(Placement::default(), &mut text);
    assert_eq!(at(&whole, 200, 225), (0, 255, 0));
    assert_eq!(at(&whole, 200, 275), (0, 0, 255));
    assert_eq!(at(&whole, 50, 225), (255, 0, 0));
    // One eye of the pair, twice as wide: the subtitle starts at x 200 and is cut where the picture ends.
    let eye = draw(Placement { source: [0.0, 0.0, 0.5, 1.0], shape: Some(2.0), ..Placement::default() }, &mut text);
    assert_eq!(at(&eye, 300, 225), (0, 255, 0));
    assert_eq!(at(&eye, 150, 225), (255, 0, 0));
}

/// A television's own player shows the film under the window: the window is clear there, told where, and the subtitles and
/// what comes later are still on it.
#[test]
fn a_film_under_the_window_shows_through_it() {
    #[derive(Debug, Default)]
    struct Place(std::cell::Cell<[f32; 4]>);
    impl witty_paint::Under for Place {
        fn at(&self, frame: [f32; 4]) {
            self.0.set(frame);
        }
    }
    let subtitle =
        Overlay { width: 4, height: 2, rgba: [0, 255, 0, 255].repeat(8).into(), rect: [0.25, 0.5, 0.5, 0.25], key: 7 };
    let subtitles = [subtitle];
    let mut text = Text::default();
    for (rect, frame, inside) in [
        // Part of the window, which is as wide as the frame is.
        (Rect::new(0.0, 0.0, 400.0, 400.0), [0.0, 100.0, 400.0, 200.0], (50, 225)),
        // All of it, cut off at both sides.
        (Rect::new(0.0, 0.0, SIZE.0, SIZE.1), [0.0; 4], (5, 5)),
    ] {
        let mut scene = Scene::new("Film", SIZE, &Colours::default());
        scene.background = witty_scene::Rgba([9, 9, 9, 255]);
        scene.push("video", rect, None, Paint::Video);
        let under = Place::default();
        let fill = frame == [0.0; 4];
        let video = Video {
            width: 200,
            height: 100,
            pixels: Pixels::Under(&under),
            hdr: None,
            full_range: false,
            matrix: Matrix::Bt709,
            serial: 1,
            placement: Placement { fit: if fill { Fit::Cover } else { Fit::Contain }, ..Placement::default() },
            subtitles: &subtitles,
        };
        let drawn =
            render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), Some(video), &Views::default());
        let alpha = |(x, y): (usize, usize)| drawn.data()[y * usize::from(drawn.width()) + x].a;
        assert_eq!(alpha(inside), 0);
        if !fill {
            assert_eq!(under.0.get(), frame);
            assert_eq!((alpha((200, 225)), alpha((50, 50))), (255, 255));
        }
    }
}

/// Was: "Both eyes, red and cyan" was refused. Without a GPU the eyes are mixed in memory, red from the left.
#[test]
fn red_and_cyan_mix_the_eyes() {
    let (width, height) = (200usize, 100usize);
    let pixels: Vec<u8> = (0..width * height)
        .flat_map(|at| if at % width < width / 2 { [250, 20, 30, 255] } else { [40, 200, 210, 255] })
        .collect();
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(0.0, 0.0, 400.0, 400.0), None, Paint::Video);
    let placement = Placement {
        source: [0.0, 0.0, 0.5, 1.0],
        shape: Some(2.0),
        anaglyph: Some(witty_paint::Eyes::SideBySide),
        ..Placement::default()
    };
    let video = Video {
        width: width as u32,
        height: height as u32,
        pixels: Pixels::Rgba(&pixels),
        hdr: None,
        full_range: false,
        matrix: Matrix::Bt709,
        serial: 1,
        placement,
        subtitles: &[],
    };
    let mut text = Text::default();
    let memory = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), Some(video), &Views::default());
    let pixel = memory.data()[200 * usize::from(memory.width()) + 200];
    assert_eq!((pixel.r, pixel.g, pixel.b), (250, 200, 210));
}

/// A frame from a film goes where the scene has its video, the same with the GPU as without, and again when it changes.
#[test]
fn the_film_is_drawn_where_the_scene_says() {
    let (width, height) = (640, 400);
    let frame = |shift: usize| -> Vec<u8> {
        (0..width * height)
            .flat_map(|at| [((at % width + shift) % 256) as u8, (at / width % 256) as u8, 90, 255])
            .collect()
    };
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(100.0, 100.0, 640.0, 400.0), None, Paint::Video);
    let mut text = Text::default();
    let one = frame(0);
    let video = Video {
        width: width as u32,
        height: height as u32,
        pixels: Pixels::Rgba(&one),
        hdr: None,
        full_range: false,
        matrix: Matrix::Bt709,
        serial: 1,
        placement: Placement::default(),
        subtitles: &[],
    };
    let memory = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), Some(video), &Views::default());
    let at = |x: usize, y: usize| memory.data()[y * usize::from(memory.width()) + x];
    // Inside, the picture's own colours. Outside, nothing.
    assert_eq!((at(100 + 10, 100 + 20).r, at(100 + 10, 100 + 20).g, at(100 + 10, 100 + 20).b), (10, 20, 90));
    assert_eq!(at(50, 50).a, 0);
    let without = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &Views::default());
    assert_eq!(without.data()[(100 + 20) * 1280 + 110].a, 0);

    let Some(gpu) = with_gpu(&scene, &mut text, &mut Pictures::default(), Some(video), &|_, _| Views::default()) else {
        assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
        eprintln!("No GPU here, so there's nothing to compare");
        return;
    };
    let apart: u64 = memory
        .data_as_u8_slice()
        .iter()
        .zip(gpu.data_as_u8_slice())
        .map(|(one, other)| u64::from(one.abs_diff(*other)))
        .sum();
    let apart = apart as f64 / memory.data_as_u8_slice().len() as f64;
    assert!(apart < CLOSE, "they are {apart:.2} apart");
}

/// Planes and HDR go through the GPU's shader, and in memory through the CPU's conversion. They have to agree.
#[test]
fn planes_and_hdr_look_the_same_on_the_gpu_and_in_memory() {
    let (width, height) = (64_usize, 48_usize);
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(100.0, 100.0, width as f32, height as f32), None, Paint::Video);
    let mut text = Text::default();

    // Made-up frames: a ramp of brightness across, and chroma that changes down the picture.
    let luma8: Vec<u8> = (0..width * height).map(|at| (16 + (at % width) * 219 / width) as u8).collect();
    let chroma8: Vec<u8> = (0..width * height / 4)
        .flat_map(|at| [(64 + (at / (width / 2)) * 4) as u8, (200 - at % (width / 2)) as u8])
        .collect();
    let ten = |codes: Vec<u16>| -> Vec<u8> { codes.into_iter().flat_map(|code| (code << 6).to_le_bytes()).collect() };
    let luma10 = ten((0..width * height).map(|at| (64 + (at % width) * 876 / width) as u16).collect());
    let chroma10 = ten((0..width * height / 4)
        .flat_map(|at| [(256 + (at / (width / 2)) * 16) as u16, (800 - (at % (width / 2)) * 4) as u16])
        .collect());
    let hlg = Some(Hdr { transfer: Transfer::Hlg, primaries: Primaries::Bt2020, peak_nits: Some(800.0) });
    let pq = Some(Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: None });
    let nv12 = Planes { y: &luma8, y_stride: width, uv: &chroma8, uv_stride: width };
    let p010 = Planes { y: &luma10, y_stride: width * 2, uv: &chroma10, uv_stride: width * 2 };
    let rgba: Vec<u8> =
        (0..width * height).flat_map(|at| [(at % width * 4) as u8, 90, (at / width * 5) as u8, 255]).collect();
    let cases = [
        ("nv12 sdr", Pixels::Nv12(nv12), None, false),
        ("nv12 full range", Pixels::Nv12(nv12), None, true),
        ("nv12 pq", Pixels::Nv12(nv12), pq, false),
        ("p010 pq", Pixels::P010(p010), pq, false),
        ("p010 hlg", Pixels::P010(p010), hlg, false),
        ("rgba pq", Pixels::Rgba(&rgba), pq, false),
    ];
    for (name, pixels, hdr, full_range) in cases {
        let video = Video {
            width: width as u32,
            height: height as u32,
            pixels,
            hdr,
            full_range,
            matrix: if hdr.is_some() { Matrix::Bt2020 } else { Matrix::Bt709 },
            serial: 1,
            placement: Placement::default(),
            subtitles: &[],
        };
        let memory =
            render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), Some(video), &Views::default());
        // Not a flat colour, or the comparison says nothing.
        let at = |x: usize, y: usize| memory.data()[(100 + y) * usize::from(memory.width()) + 100 + x];
        assert_ne!((at(2, 2).r, at(2, 2).b), (at(60, 44).r, at(60, 44).b), "{name}");
        let Some(gpu) = with_gpu(&scene, &mut text, &mut Pictures::default(), Some(video), &|_, _| Views::default())
        else {
            assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
            eprintln!("No GPU here, so there's nothing to compare");
            return;
        };
        let apart: u64 = memory
            .data_as_u8_slice()
            .iter()
            .zip(gpu.data_as_u8_slice())
            .map(|(one, other)| u64::from(one.abs_diff(*other)))
            .sum();
        // Out of just the film's pixels, not the whole window, and a code or two for the GPU's rounding.
        let apart = apart as f64 / (width * height * 4) as f64;
        assert!(apart < 1.5, "{name}: they are {apart:.2} apart");
    }
}

/// The shader turns each matrix and range into the same known colours as memory does (the codes are those of the
/// processor's test in `video.rs`, in 8 bits).
#[test]
fn the_gpu_gives_each_matrix_and_range_its_known_colours() {
    let (width, height) = (64_usize, 48_usize);
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(100.0, 100.0, width as f32, height as f32), None, Paint::Video);
    let mut text = Text::default();
    let colours = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 128, 128_u8]];
    #[rustfmt::skip]
    let codes: [(Matrix, bool, [[u8; 3]; 6]); 6] = [
        (Matrix::Bt601, false, [[16, 128, 128], [235, 128, 128], [81, 90, 240], [145, 54, 34], [41, 240, 110], [126, 128, 128]]),
        (Matrix::Bt601, true, [[0, 128, 128], [255, 128, 128], [76, 85, 255], [150, 44, 21], [29, 255, 107], [128, 128, 128]]),
        (Matrix::Bt709, false, [[16, 128, 128], [235, 128, 128], [63, 102, 240], [173, 42, 26], [32, 240, 118], [126, 128, 128]]),
        (Matrix::Bt709, true, [[0, 128, 128], [255, 128, 128], [54, 99, 255], [182, 30, 12], [18, 255, 116], [128, 128, 128]]),
        (Matrix::Bt2020, false, [[16, 128, 128], [235, 128, 128], [74, 97, 240], [164, 47, 25], [29, 240, 119], [126, 128, 128]]),
        (Matrix::Bt2020, true, [[0, 128, 128], [255, 128, 128], [67, 92, 255], [173, 36, 11], [15, 255, 118], [128, 128, 128]]),
    ];
    let mut serial = 0;
    for (matrix, full_range, codes) in codes {
        for ([y, u, v], colour) in codes.into_iter().zip(colours) {
            let luma = vec![y; width * height];
            let chroma = [u, v].repeat(width * height / 4);
            serial += 1;
            let video = Video {
                width: width as u32,
                height: height as u32,
                pixels: Pixels::Nv12(Planes { y: &luma, y_stride: width, uv: &chroma, uv_stride: width }),
                hdr: None,
                full_range,
                matrix,
                serial,
                placement: Placement::default(),
                subtitles: &[],
            };
            let Some(gpu) =
                with_gpu(&scene, &mut text, &mut Pictures::default(), Some(video), &|_, _| Views::default())
            else {
                assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
                eprintln!("No GPU here, so there's nothing to compare");
                return;
            };
            let pixel = gpu.data()[124 * usize::from(gpu.width()) + 132];
            let got = [pixel.r, pixel.g, pixel.b];
            assert!(
                got.iter().zip(colour).all(|(got, want)| got.abs_diff(want) <= 1),
                "{matrix:?}, full {full_range}: {got:?} for {colour:?}"
            );
        }
    }
}

/// Red and cyan are mixed by the GPU's shader, and in memory by the CPU: the same picture from either, for both ways a
/// pair is stored and every way a frame's pixels are.
#[test]
fn red_and_cyan_look_the_same_on_the_gpu_and_in_memory() {
    use witty_paint::Eyes;
    let (width, height) = (64_usize, 48_usize);
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    let place = Rect::new(100.0, 100.0, width as f32, height as f32);
    scene.push("video", place, None, Paint::Video);
    let mut text = Text::default();
    // Brightness that climbs across the whole frame and colour that changes down it, so no two parts are alike and the
    // eyes differ whichever way they are stored.
    let luma8: Vec<u8> = (0..width * height).map(|at| (40 + (at % width) * 2 + at / width) as u8).collect();
    let chroma8: Vec<u8> = (0..width * height / 4)
        .flat_map(|at| [(90 + (at / (width / 2)) * 3) as u8, (170 - at % (width / 2)) as u8])
        .collect();
    let ten =
        |codes: &[u8]| -> Vec<u8> { codes.iter().flat_map(|&c| ((u16::from(c) * 4) << 6).to_le_bytes()).collect() };
    let (luma10, chroma10) = (ten(&luma8), ten(&chroma8));
    let nv12 = Planes { y: &luma8, y_stride: width, uv: &chroma8, uv_stride: width };
    let p010 = Planes { y: &luma10, y_stride: width * 2, uv: &chroma10, uv_stride: width * 2 };
    let rgba: Vec<u8> = (0..width * height)
        .flat_map(|at| [(at % width * 4) as u8, (at / width * 5) as u8, (250 - at % width * 3) as u8, 255])
        .collect();
    let pq = Some(Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: None });
    let frames =
        [("rgba", Pixels::Rgba(&rgba), None), ("nv12", Pixels::Nv12(nv12), None), ("p010 pq", Pixels::P010(p010), pq)];
    let pairs = [(Eyes::SideBySide, [0.0, 0.0, 0.5, 1.0]), (Eyes::OverUnder, [0.0, 0.0, 1.0, 0.5])];
    for (name, pixels, hdr) in frames {
        for (eyes, source) in pairs {
            let video = |anaglyph| Video {
                width: width as u32,
                height: height as u32,
                pixels,
                hdr,
                full_range: false,
                matrix: if hdr.is_some() { Matrix::Bt2020 } else { Matrix::Bt709 },
                serial: 1,
                // The eye as large as it is stored, so each of its pixels is one on the screen.
                placement: Placement { source, anaglyph, ..Placement::default() },
                subtitles: &[],
            };
            let mut memory = |anaglyph| {
                let (marks, none) = (Marks::default(), Pictures::default());
                render(&scene, 1.0, marks, &mut text, &none, Some(video(anaglyph)), &Views::default())
            };
            let (left, mixed) = (memory(None), memory(Some(eyes)));
            let apart = |one: &Pixmap, other: &Pixmap| {
                let (one, other) = (one.data_as_u8_slice(), other.data_as_u8_slice());
                let sum: u64 = one.iter().zip(other).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
                sum as f64 / (width * height * 4) as f64
            };
            assert!(apart(&left, &mixed) > 5.0, "{name}, {eyes:?}: the mixed picture is just the left eye");
            let Some(gpu) = with_gpu(&scene, &mut text, &mut Pictures::default(), Some(video(Some(eyes))), &|_, _| {
                Views::default()
            }) else {
                assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
                eprintln!("No GPU here, so there's nothing to compare");
                return;
            };
            let apart = apart(&mixed, &gpu);
            assert!(apart < 1.5, "{name}, {eyes:?}: they are {apart:.2} apart");
        }
    }
}

/// What an app draws into a slot goes where the scene has it: a GPU texture on the GPU, plain bars with none.
#[test]
fn a_slot_shows_what_the_app_drew() {
    let mut scene = Scene::new("Slot", SIZE, &Colours::default());
    scene.push("viz", Rect::new(100.0, 100.0, 400.0, 200.0), None, Paint::View { slot: "visualizer.test".into() });
    let mut text = Text::default();

    // Without a GPU: four bars of one colour, each a plain rectangle.
    let mut bars = Views::default();
    let rects = (0..4).map(|i| [i as f32 * 0.25 + 0.05, 0.5, 0.15, 0.5]).collect();
    bars.set("visualizer.test", View::Bars { rects, color: witty_scene::Rgba([200, 40, 40, 255]) });
    let memory = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &bars);
    let at = |x: usize, y: usize| memory.data()[y * usize::from(memory.width()) + x];
    // The bottom half of the slot: inside the second bar, in the gap after it, and above the bars.
    assert_eq!((at(100 + 120, 100 + 150).r, at(100 + 120, 100 + 150).a), (200, 255));
    assert_eq!(at(100 + 90, 100 + 150).a, 0);
    assert_eq!(at(100 + 120, 100 + 50).a, 0);
    let silent = render(&scene, 1.0, Marks::default(), &mut text, &Pictures::default(), None, &Views::default());
    assert_eq!(
        silent.data()[(100 + 150) * usize::from(silent.width()) + 220].a,
        0,
        "nothing where the app has nothing"
    );

    // With a GPU: a texture of the app's own, here one flat colour.
    let make = |device: &wgpu::Device, queue: &wgpu::Queue| {
        let size = Extent3d { width: 8, height: 8, depth_or_array_layers: 1 };
        let texture = device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let pixels: Vec<u8> = (0..64).flat_map(|_| [10u8, 200, 30, 255]).collect();
        queue.write_texture(
            texture.as_image_copy(),
            &pixels,
            TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(32), rows_per_image: None },
            size,
        );
        let mut views = Views::default();
        views.set(
            "visualizer.test",
            View::Texture { view: texture.create_view(&wgpu::TextureViewDescriptor::default()), width: 8, height: 8 },
        );
        views
    };
    let Some(gpu) = with_gpu(&scene, &mut text, &mut Pictures::default(), None, &make) else {
        assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
        return;
    };
    let at = |x: usize, y: usize| gpu.data()[y * usize::from(gpu.width()) + x];
    let inside = at(100 + 200, 100 + 100);
    assert!(inside.g > 150 && inside.r < 60 && inside.a == 255, "{inside:?}");
    assert_eq!(at(50, 50).a, 0);
}

/// A picture the graphics card has already, as a test's own textures; or one whose textures can't be had.
#[derive(Debug)]
struct Lent {
    ten: bool,
    size: (u32, u32),
    luma: Vec<u8>,
    chroma: Vec<u8>,
    refuses: bool,
}

impl witty_paint::Held for Lent {
    fn ten_bit(&self) -> bool {
        self.ten
    }

    fn textures(&self, device: &wgpu::Device) -> Option<[wgpu::Texture; 2]> {
        if self.refuses {
            return None;
        }
        let (w, h) = self.size;
        let formats = if self.ten {
            [TextureFormat::Rg8Unorm, TextureFormat::Rgba8Unorm]
        } else {
            [TextureFormat::R8Unorm, TextureFormat::Rg8Unorm]
        };
        let make = |format: TextureFormat, width: u32, height: u32, bytes: &[u8]| {
            let texture = device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let rows = TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes.len() as u32 / height),
                rows_per_image: None,
            };
            let (_, queue) = gpu().expect("it is being drawn with");
            queue.write_texture(texture.as_image_copy(), bytes, rows, texture.size());
            texture
        };
        Some([make(formats[0], w, h, &self.luma), make(formats[1], w / 2, h / 2, &self.chroma)])
    }

    fn planes(&self) -> Planes<'_> {
        let stride = self.size.0 as usize * if self.ten { 2 } else { 1 };
        Planes { y: &self.luma, y_stride: stride, uv: &self.chroma, uv_stride: stride }
    }
}

/// Was: every picture was copied into textures of the painter's own.
#[test]
fn a_picture_the_graphics_card_has_looks_the_same_as_its_copy() {
    let (width, height) = (64_usize, 48_usize);
    let mut scene = Scene::new("Film", SIZE, &Colours::default());
    scene.push("video", Rect::new(100.0, 100.0, width as f32, height as f32), None, Paint::Video);
    let mut text = Text::default();
    let pq = Some(Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: None });
    for (ten, hdr, anaglyph) in
        [(false, None, None), (true, pq, None), (true, None, Some(witty_paint::Eyes::SideBySide))]
    {
        let bytes = |codes: Vec<u16>| -> Vec<u8> {
            codes
                .into_iter()
                .flat_map(|c| if ten { (c << 6).to_le_bytes().to_vec() } else { vec![(c >> 2) as u8] })
                .collect()
        };
        let luma = bytes((0..width * height).map(|at| (64 + (at % width) * 13) as u16).collect());
        let chroma = bytes((0..width * height / 2).map(|at| (300 + at / width * 9 + at % 2 * 150) as u16).collect());
        let held = |refuses| Lent {
            ten,
            size: (width as u32, height as u32),
            luma: luma.clone(),
            chroma: chroma.clone(),
            refuses,
        };
        let (lent, refused) = (held(false), held(true));
        let planes = witty_paint::Held::planes(&lent);
        let copied = if ten { Pixels::P010(planes) } else { Pixels::Nv12(planes) };
        let mut draw = |pixels| {
            let video = Video {
                width: width as u32,
                height: height as u32,
                pixels,
                hdr,
                full_range: false,
                matrix: Matrix::Bt709,
                serial: 1,
                placement: Placement { anaglyph, ..Placement::default() },
                subtitles: &[],
            };
            with_gpu(&scene, &mut text, &mut Pictures::default(), Some(video), &|_, _| Views::default())
        };
        let Some(want) = draw(copied) else {
            assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
            return;
        };
        let at = |x: usize| want.data()[110 * usize::from(want.width()) + 100 + x];
        assert_ne!(at(2), at(28), "a flat colour says nothing");
        for held in [&lent, &refused] {
            let got = draw(Pixels::Held(held)).unwrap();
            assert!(got.data() == want.data(), "ten bits {ten}, {hdr:?}, refused {}", held.refuses);
        }
    }
}

/// The film alone, `size` large, on a window in `Rgba16Float`: what is written there, colour by colour.
fn on_a_screen(gpu: &mut Gpu, video: Video<'_>, screen: Screen) -> Vec<[f32; 4]> {
    let (device, queue) = self::gpu().unwrap();
    let (width, height) = (video.width, video.height);
    let mut scene = Scene::new("Film", (width as f32, height as f32), &Colours::default());
    scene.push("video", Rect::new(0.0, 0.0, width as f32, height as f32), None, Paint::Video);
    let size = Extent3d { width, height, depth_or_array_layers: 1 };
    let format = TextureFormat::Rgba16Float;
    gpu.retarget(device, queue, format, (width, height), screen);
    let target = device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let (mut text, mut pictures) = (Text::default(), Pictures::default());
    let views = Views::default();
    let marks = marks(&scene);
    gpu.render(
        &scene,
        1.0,
        marks,
        &mut text,
        &mut pictures,
        device,
        queue,
        &mut encoder,
        &view,
        Some(video),
        &views,
        1.0,
    )
    .unwrap();
    let across = (width * 8).next_multiple_of(256);
    let copy = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(across * height),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let rows = TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(across), rows_per_image: None };
    encoder.copy_texture_to_buffer(target.as_image_copy(), TexelCopyBufferInfo { buffer: &copy, layout: rows }, size);
    queue.submit([encoder.finish()]);
    copy.slice(..).map_async(wgpu::MapMode::Read, |done| done.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = copy.slice(..).get_mapped_range().unwrap().to_vec();
    let half = |two: &[u8]| {
        let bits = u16::from_le_bytes([two[0], two[1]]);
        let (sign, exponent, rest) = (bits >> 15, i32::from(bits >> 10 & 31), f32::from(bits & 1023));
        let size =
            if exponent == 0 { rest * 2_f32.powi(-24) } else { (1.0 + rest / 1024.0) * 2_f32.powi(exponent - 15) };
        if sign == 1 { -size } else { size }
    };
    let rows = bytes.chunks(across as usize).flat_map(|row| row[..width as usize * 8].chunks(8));
    rows.map(|p| [half(&p[..2]), half(&p[2..4]), half(&p[4..6]), half(&p[6..])]).collect()
}

/// Greys of ten bits, one code to a pair of columns.
fn greys(codes: &[u16], height: usize) -> (Vec<u8>, Vec<u8>) {
    let row: Vec<u8> = codes.iter().flat_map(|code| [code << 6, code << 6]).flat_map(u16::to_le_bytes).collect();
    let grey: Vec<u8> = (0..codes.len() * 2).flat_map(|_| (512_u16 << 6).to_le_bytes()).collect();
    (row.repeat(height), grey.repeat(height / 2))
}

fn ten_bits<'a>(luma: &'a [u8], chroma: &'a [u8], width: usize, height: usize, hdr: Option<Hdr>) -> Video<'a> {
    let planes = Planes { y: luma, y_stride: width * 2, uv: chroma, uv_stride: width * 2 };
    Video {
        width: width as u32,
        height: height as u32,
        pixels: Pixels::P010(planes),
        hdr,
        full_range: false,
        matrix: if hdr.is_some() { Matrix::Bt2020 } else { Matrix::Bt709 },
        serial: 1,
        placement: Placement::default(),
        subtitles: &[],
    }
}

fn plain_gpu() -> Option<Gpu> {
    let Some((device, queue)) = gpu() else {
        assert!(std::env::var_os("WITTY_NEEDS_GPU").is_none(), "no GPU here");
        return None;
    };
    Some(Gpu::new(device, queue, TextureFormat::Rgba8Unorm, 64, 64))
}

/// Was: the film went through a texture of eight bits, so four codes in a row became one.
#[test]
fn ten_bits_stay_ten_bits() {
    let Some(mut gpu) = plain_gpu() else { return };
    let codes: Vec<u16> = (400..528).collect();
    let (luma, chroma) = greys(&codes, 4);
    let drawn = on_a_screen(&mut gpu, ten_bits(&luma, &chroma, 256, 4, None), Screen::Deep);
    for (at, code) in codes.iter().enumerate() {
        let want = f32::from(code - 64) / 876.0;
        assert!((drawn[at * 2][1] - want).abs() < 0.0006, "{code}: {} is not {want}", drawn[at * 2][1]);
    }
    let greens: std::collections::BTreeSet<u32> = drawn[..256].iter().map(|c| c[1].to_bits()).collect();
    assert_eq!(greens.len(), codes.len(), "each code is a grey of its own");
}

/// The light a value of extended sRGB stands for, in nits.
fn nits(value: f32) -> f32 {
    203.0 * if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

/// The ten-bit PQ code of a brightness (SMPTE ST 2084).
fn pq_code(nits: f32) -> u16 {
    let p = (f64::from(nits) / 10_000.0).powf(2610.0 / 16384.0);
    let v = ((3424.0 / 4096.0 + 2413.0 / 128.0 * p) / (1.0 + 2392.0 / 128.0 * p)).powf(2523.0 / 32.0);
    (64.0 + v * 876.0).round() as u16
}

#[test]
fn a_bright_screen_shows_the_light_the_film_has() {
    let Some(mut gpu) = plain_gpu() else { return };
    let light = [0.0, 1.0, 10.0, 50.0, 100.0, 203.0, 400.0, 600.0, 800.0, 1000.0, 2000.0, 4000.0];
    let codes: Vec<u16> = light.iter().map(|&nits| pq_code(nits)).collect();
    let (luma, chroma) = greys(&codes, 4);
    let film = |peak| {
        let hdr = Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: Some(peak) };
        ten_bits(&luma, &chroma, light.len() * 2, 4, Some(hdr))
    };
    let mut shown = |peak, headroom| -> Vec<f32> {
        // The same picture again: only the screen changes.
        let drawn = on_a_screen(&mut gpu, film(peak), Screen::Bright { headroom });
        (0..light.len()).map(|at| nits(drawn[at * 2][1])).collect()
    };
    // A screen that gets brighter than the film changes nothing. A code of ten bits is about 1% apart from the next.
    let same = shown(1000.0, 8.0);
    for (at, want) in light.iter().enumerate().take(10) {
        assert!((same[at] - want).abs() <= want * 0.02 + 0.05, "{want} nits became {}", same[at]);
    }
    // One that doesn't: dark and middle light stays, the brightest light is the screen's, and all stays in order.
    for headroom in [1.0, 2.0, 4.0] {
        let top = 203.0 * headroom;
        let bent = shown(4000.0, headroom);
        assert!((bent[11] - top).abs() < top * 0.02, "{headroom}: the brightest is {}", bent[11]);
        assert!(bent.iter().all(|nits| *nits <= top * 1.01), "{headroom}: {bent:?}");
        assert!(bent.windows(2).all(|two| two[0] < two[1]), "{headroom}: {bent:?}");
        assert!((bent[2] - 10.0).abs() < 0.3, "{headroom}: 10 nits became {}", bent[2]);
    }
}

#[test]
fn hlg_is_as_bright_as_it_is_meant() {
    let Some(mut gpu) = plain_gpu() else { return };
    // BT.2408: HLG's reference white, a signal of 75%, is 203 nits on a screen of 1000, and a full signal is 1000.
    let (luma, chroma) = greys(&[64, 721, 940], 4);
    let hdr = Hdr { transfer: Transfer::Hlg, primaries: Primaries::Bt2020, peak_nits: None };
    let drawn = on_a_screen(&mut gpu, ten_bits(&luma, &chroma, 6, 4, Some(hdr)), Screen::Bright { headroom: 8.0 });
    let got = [0, 2, 4].map(|at| nits(drawn[at][1]));
    assert!(got[0] < 0.1 && (got[1] - 203.0).abs() < 6.0 && (got[2] - 1000.0).abs() < 20.0, "{got:?}");
}

/// What has eight bits, as everything else in the window has, is written as before.
#[test]
fn ordinary_colours_are_the_same_on_a_bright_screen() {
    let Some(mut painter) = plain_gpu() else { return };
    let rgba: Vec<u8> = (0..64 * 64_u32).flat_map(|at| [(at % 64 * 4) as u8, (at / 64 * 4) as u8, 90, 255]).collect();
    let video = Video { width: 64, height: 64, pixels: Pixels::Rgba(&rgba), ..ten_bits(&[], &[], 64, 64, None) };
    let drawn = on_a_screen(&mut painter, video, Screen::Bright { headroom: 4.0 });
    for (got, want) in drawn.iter().zip(rgba.chunks(4)) {
        assert!((0..4).all(|c| (got[c] - f32::from(want[c]) / 255.0).abs() < 0.002), "{got:?} is not {want:?}");
    }
}
