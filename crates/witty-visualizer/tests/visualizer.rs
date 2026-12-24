//! The visualizer slot with a made-up pack of two effects. Nothing here makes a sound: the sound is numbers.

use std::path::PathBuf;
use std::sync::Arc;

use witty_visualizer::core::guard::GuardFault;
use witty_visualizer::core::session::{Phase, Playback, Session, Source, Start};
use witty_visualizer::core::settings::Settings;
use witty_visualizer::core::tap::SampleTap;
use witty_visualizer::{Pack, Renderer};

fn pack_in(dir: PathBuf) -> Pack {
    Pack::load(|name| std::fs::read_to_string(dir.join(name)).map_err(|error| format!("{name}: {error}"))).unwrap()
}

fn pack() -> Arc<Pack> {
    Arc::new(pack_in(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack")))
}

/// A session that is playing, with the note about flashing read and no proof yet.
fn session(pack: &Pack, settings: Settings) -> Session {
    let settings = Settings { notice: true, on: true, ..settings };
    let mut session = Session::new(pack.catalogue.clone(), settings, &Start { seed: 5, ..Start::default() });
    session.set_playback(Playback::Playing);
    session
}

#[test]
fn an_effect_that_does_not_compile_is_left_out() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack");
    let pack = pack_in(dir.clone());
    assert_eq!(pack.shaders().len(), pack.catalogue.effects.len());
    let bad = Pack::load(|name| {
        if name == "effects/trail.wgsl" {
            return Ok("not a program".to_owned());
        }
        std::fs::read_to_string(dir.join(name)).map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(bad.shaders().len(), 1);
    assert_eq!(bad.catalogue.effects[0].id, "pulse");
}

/// The safeguard: with no proof, or a proof that failed, there is never anything to draw.
#[test]
fn nothing_is_handed_out_to_draw_without_the_guards_proof() {
    let pack = pack();
    let mut session = session(&pack, Settings::default());
    assert_eq!(session.phase(), Phase::Checking);
    assert!(session.tick(0.0).is_none());
    session.set_guard(Err(GuardFault("no graphics card".into())));
    assert_eq!(session.phase(), Phase::NoGuard);
    for step in 1..30 {
        assert!(session.tick(f64::from(step) / 30.0).is_none());
    }
    assert!(session.latest().is_none());
    assert!(session.next_frame_in().is_none());
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    for fallback in [false, true] {
        let got =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: fallback,
                ..Default::default()
            }));
        if let Ok(adapter) = got {
            let info = adapter.get_info();
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
            return Some((device, queue, format!("{} ({:?})", info.name, info.backend)));
        }
    }
    assert!(std::env::var("WITTY_REQUIRE_GPU").is_err(), "no graphics adapter and WITTY_REQUIRE_GPU is set");
    eprintln!("SKIPPED: no graphics adapter on this machine");
    None
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, w: u32, h: u32) -> Vec<u8> {
    let row = (w * 4).next_multiple_of(256);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped");
    let mut out = Vec::new();
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * row as usize..y * row as usize + (w * 4) as usize]);
    }
    out
}

fn light(px: &[u8]) -> f64 {
    px.chunks(4)
        .map(|p| (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])) / 255.0)
        .sum::<f64>()
        / (px.len() / 4) as f64
}

/// A renderer that proved itself, and a session that was told so.
fn proven(device: &wgpu::Device, queue: &wgpu::Queue, pack: &Arc<Pack>, settings: Settings) -> (Renderer, Session) {
    let renderer = Renderer::new(device, queue, pack.clone()).expect("the guard's passes are made");
    let mut session = session(pack, settings);
    session.set_guard(Ok(renderer.prove().expect("the guard holds back the proof's strobe")));
    (renderer, session)
}

#[test]
fn the_effects_draw_and_a_transition_runs_on_the_gpu() {
    let Some((device, queue, name)) = gpu() else { return };
    eprintln!("drawing with {name}");
    let pack = pack();
    let (mut renderer, mut session) = proven(&device, &queue, &pack, Settings::default());
    let mut shown = Vec::new();
    let mut t = 0.0;
    let mut saw_fade = false;
    for frame in 0..150 {
        t += 1.0 / 60.0;
        if frame == 60 {
            session.next();
        }
        let size = session.picture_size(160, 90);
        let Some(plan) = session.tick(t) else { continue };
        saw_fade |= plan.fading.is_some();
        renderer.draw(&plan, size).unwrap();
        if frame % 15 == 14 {
            let (w, h) = renderer.size().unwrap();
            shown.push(light(&read(&device, &queue, renderer.picture().unwrap(), w, h)));
        }
    }
    assert!(saw_fade);
    assert!(shown.iter().any(|l| *l > 0.002), "something was drawn: {shown:?}");
}

#[test]
fn the_flash_guard_holds_back_a_strobe_on_the_gpu() {
    let Some((device, queue, _)) = gpu() else { return };
    let pack = pack();
    let settings = Settings { effect: Some("pulse".into()), ..Settings::default() };
    let (mut renderer, mut session) = proven(&device, &queue, &pack, settings);
    let tap = Arc::new(SampleTap::new());
    session.listen(Source::Tap(tap.clone()));
    tap.set_rate(48_000);
    let mut values = Vec::new();
    let mut t = 0.0;
    // Sound that jumps from silent to loud on every frame: the picture may not swing by 0.1 of the light in a third of
    // a second.
    for frame in 0..240usize {
        t += 1.0 / 60.0;
        let loud = frame % 2 == 0;
        let samples: Vec<i16> = (0..3200)
            .flat_map(|i| {
                let v = if loud { (((i * 7) % 200) as i16 - 100) * 300 } else { 0 };
                [v, v]
            })
            .collect();
        tap.write(&samples);
        // A new size half way must not be a way past the guard.
        let size = if frame < 120 { (64, 36) } else { (80, 45) };
        let Some(plan) = session.tick(t) else { continue };
        renderer.draw(&plan, size).unwrap();
        let (w, h) = renderer.size().unwrap();
        values.push(light(&read(&device, &queue, renderer.picture().unwrap(), w, h)).powf(2.2));
    }
    let mut worst: f64 = 0.0;
    for start in 30..values.len().saturating_sub(20) {
        let window = &values[start..start + 20];
        let hi = window.iter().copied().fold(f64::MIN, f64::max);
        let lo = window.iter().copied().fold(f64::MAX, f64::min);
        worst = worst.max(hi - lo);
    }
    assert!(worst < 0.1, "swung {worst}");
}

/// An effect that draws only once and then lives from its last picture: the right half blue, and in the alpha of a corner
/// numbers that mean something only pixel for pixel. It is red where they are no longer what they were, and has some green
/// if its very first last picture was zeros.
const KEEPER: &str = "
fn number(at: vec2<f32>) -> f32 {
    return (floor(at.x) * 37.0 + floor(at.y) * 91.0) % 251.0 / 255.0;
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let size = global.iView.xy;
    let at = uv * size;
    let corner = at.x < 12.0 && at.y < 10.0;
    let last = prev(uv);
    let first = max(last.g, step(last.a + last.b, 0.0) * 0.2);
    if (global.iTimes.x < 0.1) {
        return vec4<f32>(0.0, first, step(0.5, uv.x) * 0.5, select(1.0, number(at), corner));
    }
    var wrong = 0.0;
    for (var i = 0; i < 120; i++) {
        let place = vec2<f32>(f32(i % 12) + 0.5, f32(i / 12) + 0.5);
        wrong = max(wrong, abs(prev(place / size).a - number(place)));
    }
    return vec4<f32>(step(0.002, wrong), last.g, last.b, last.a);
}
";

#[test]
fn a_new_size_keeps_what_an_effect_remembers() {
    let Some((device, queue, _)) = gpu() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack");
    let pack = Pack::load(|name| {
        if name == "effects/trail.wgsl" {
            return Ok(KEEPER.to_owned());
        }
        std::fs::read_to_string(dir.join(name)).map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(pack.shaders().len(), 2, "the test's effect compiles");
    let pack = Arc::new(pack);
    let settings = Settings { effect: Some("trail".into()), random: false, ..Settings::default() };
    let (mut renderer, mut session) = proven(&device, &queue, &pack, settings);
    let mut t = 0.0;
    for size in [(160, 90), (112, 63), (57, 33), (64, 37), (160, 90), (201, 120)] {
        for _ in 0..20 {
            t += 1.0 / 60.0;
            let Some(plan) = session.tick(t) else { continue };
            renderer.draw(&plan, size).unwrap();
        }
        assert_eq!(renderer.size(), Some(size));
        let px = read(&device, &queue, renderer.picture().unwrap(), size.0, size.1);
        let mean = |channel: usize, right: bool| {
            let of: Vec<f64> = px
                .chunks(4)
                .enumerate()
                .filter(|(i, _)| {
                    let x = (*i as u32 % size.0) as f32 / size.0 as f32;
                    if right { x > 0.6 } else { x < 0.4 }
                })
                .map(|(_, p)| f64::from(p[channel]))
                .collect();
            of.iter().sum::<f64>() / of.len() as f64
        };
        assert!(mean(0, false) < 1.0 && mean(0, true) < 1.0, "{size:?}: the numbers in the alpha changed");
        assert!(mean(1, false) > 20.0, "{size:?}: the first last picture was not zeros, {}", mean(1, false));
        assert!(mean(2, true) > 20.0, "{size:?}: the picture was lost, {}", mean(2, true));
        assert!(mean(2, false) < 1.0, "{size:?}: the picture is at another place, {}", mean(2, false));
    }
}

/// An effect of pure red and black, whose shape and light are filled in.
fn red_effect(shape: &str, light: &str) -> String {
    format!(
        "fn effect(uv: vec2<f32>) -> vec4<f32> {{
    let t = global.iTimes.x;
    let on = select(0.0, 1.0, {shape});
    return vec4<f32>(pow(on * ({light}), 1.0 / 2.2), 0.0, 0.0, 1.0);
}}"
    )
}

/// How many red flashes a quarter of the picture has within a second, each part counted by itself: pairs of opposing
/// changes of R - G - B by a sixteenth or more, one side of each a saturated red. One picture after another, 60 a second,
/// as the light of each part.
fn red_flashes(film: &[Vec<[f64; 3]>]) -> usize {
    let parts = film[0].len();
    let mut had = vec![[0usize; 31]; film.len()];
    for part in 0..parts {
        let red = |i: usize| (film[i][part][0] - film[i][part][1] - film[i][part][2]).max(0.0);
        let pure = |i: usize| film[i][part][0] > 0.0 && film[i][part][0] >= 0.8 * film[i][part].iter().sum::<f64>();
        let (mut low, mut high, mut up) = (0, 0, None);
        let mut turns = vec![];
        for i in 0..film.len() {
            if up != Some(false) && red(i) > red(high) {
                high = i;
            }
            if up != Some(true) && red(i) < red(low) {
                low = i;
            }
            if up != Some(false) && red(high) - red(i) >= 0.0625 && (pure(high) || pure(i)) {
                turns.push(i);
                (up, low) = (Some(false), i);
            } else if up != Some(true) && red(i) - red(low) >= 0.0625 && (pure(low) || pure(i)) {
                turns.push(i);
                (up, high) = (Some(true), i);
            }
        }
        for (second, had) in had.iter_mut().enumerate() {
            let n = turns.iter().filter(|t| (second..second + 60).contains(t)).count() / 2;
            (1..=n.min(30)).for_each(|n| had[n] += 1);
        }
    }
    (1..31).rev().find(|n| had.iter().any(|h| h[*n] * 4 >= parts)).unwrap_or(0)
}

#[test]
fn no_effect_can_make_a_red_flash_slow_or_fast_large_or_in_small_moving_shapes() {
    let Some((device, queue, _)) = gpu() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack");
    let (quarter, all) = ("uv.x < 0.55 && uv.y < 0.55", "true");
    // Three stripes to a tile of the guard, going sideways: the light of a tile hardly changes, that of a place does.
    let stripes = |speed: f32| format!("fract(uv.x * 24.0 + t * {speed:?}) < 0.4");
    let wave = |hz: f32| format!("0.5 - 0.5 * cos(t * {hz:?} * 6.2831853)");
    let blink = |hz: f32| format!("step(0.5, fract(t * {hz:?}))");
    let mut cases = vec![(stripes(1.0), "1.0".to_owned()), (stripes(3.0), "1.0".to_owned()), (stripes(1.0), wave(0.5))];
    for shape in [quarter, all] {
        for light in [wave(0.3), wave(1.0), blink(0.5), blink(1.0), blink(3.0), blink(10.0)] {
            cases.push((shape.to_owned(), light));
        }
    }
    let one = (0..256).map(|v| (f64::from(v) / 255.0).powf(2.2)).collect::<Vec<_>>();
    let (w, h) = (256, 144);
    let mut over = vec![];
    for (shape, light) in cases {
        let effect = red_effect(&shape, &light);
        let pack = Pack::load(|name| {
            if name == "effects/trail.wgsl" {
                return Ok(effect.clone());
            }
            std::fs::read_to_string(dir.join(name)).map_err(|error| error.to_string())
        })
        .unwrap();
        assert_eq!(pack.shaders().len(), 2, "the test's effect compiles");
        let settings = Settings { effect: Some("trail".into()), random: false, ..Settings::default() };
        let (mut renderer, mut session) = proven(&device, &queue, &Arc::new(pack), settings);
        let mut film = vec![];
        for n in 0..300 {
            let Some(plan) = session.tick(1.0 + f64::from(n) / 60.0) else { continue };
            renderer.draw(&plan, (w, h)).unwrap();
            let px = read(&device, &queue, renderer.picture().unwrap(), w, h);
            let mut parts = vec![[0.0; 3]; (w / 4 * (h / 4)) as usize];
            for (i, p) in px.chunks_exact(4).enumerate() {
                let part = &mut parts[i / w as usize / 4 * (w / 4) as usize + i % w as usize / 4];
                (0..3).for_each(|c| part[c] += one[usize::from(p[c])] / 16.0);
            }
            film.push(parts);
        }
        assert!(film.len() > 240, "it drew {} pictures", film.len());
        // It is still seen, and red.
        let brightest = film.iter().flatten().copied().fold([0.0f64; 3], |a, b| if b[0] > a[0] { b } else { a });
        assert!(
            brightest[0] > 0.02 && brightest[0] > 3.0 * brightest[1].max(brightest[2]),
            "{shape}, {light}: {brightest:?}"
        );
        let flashes = red_flashes(&film);
        eprintln!("{shape}, light {light}: {flashes} red flashes a second");
        if flashes > 0 {
            over.push(format!("{shape}, light {light}: {flashes}"));
        }
    }
    assert!(over.is_empty(), "red flashes: {over:#?}");
}

/// With `WITTY_VISUALIZER_DIST` set to the module's `dist/` folder, the module's own effects load, compile and draw.
#[test]
fn the_modules_own_files_draw_when_they_are_there() {
    let Ok(dir) = std::env::var("WITTY_VISUALIZER_DIST") else { return };
    let Some((device, queue, name)) = gpu() else { return };
    let pack = Arc::new(pack_in(PathBuf::from(dir)));
    eprintln!("{} effects, drawing with {name}", pack.shaders().len());
    assert_eq!(pack.shaders().len(), 18, "every effect compiles");
    assert_eq!(pack.transitions().len(), 4);
    for effect in &pack.catalogue.effects {
        let settings = Settings { effect: Some(effect.id.clone()), random: false, ..Settings::default() };
        let (mut renderer, mut session) = proven(&device, &queue, &pack, settings);
        let mut t = 0.0;
        let mut seen = 0.0f64;
        for _ in 0..40 {
            t += 1.0 / 60.0;
            if let Some(plan) = session.tick(t) {
                renderer.draw(&plan, (128, 72)).unwrap();
                let (w, h) = renderer.size().unwrap();
                seen = seen.max(light(&read(&device, &queue, renderer.picture().unwrap(), w, h)));
            }
        }
        assert!(seen > 0.001, "{} drew nothing", effect.id);
    }
}
