//! The visualizer slot with a made-up pack of two effects. Nothing here makes a sound: the sound is numbers.

use std::path::PathBuf;
use std::sync::Arc;

use witty_visualizer::core::analysis::{AUDIO_ROWS, AudioFrame, SPECTRUM_BINS};
use witty_visualizer::core::settings::Settings;
use witty_visualizer::core::uniforms::{UNIFORM_BYTES, Uniforms, offset};
use witty_visualizer::{Pack, Renderer, Session, skyline};

fn pack_in(dir: PathBuf) -> Pack {
    Pack::load(|name| std::fs::read_to_string(dir.join(name)).map_err(|error| format!("{name}: {error}"))).unwrap()
}

fn pack() -> Arc<Pack> {
    Arc::new(pack_in(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack")))
}

#[test]
fn the_uniform_block_is_208_bytes_in_the_cores_order() {
    assert_eq!(UNIFORM_BYTES, 208);
    let u = Uniforms { time: 1.5, bass: 0.25, width: 640.0, height: 360.0, params: [7.0; 16], ..Uniforms::default() };
    let bytes = u.to_std140_bytes();
    assert_eq!(bytes.len(), 208);
    let at = |from: usize| f32::from_le_bytes(bytes[from..from + 4].try_into().unwrap());
    assert_eq!(at(offset::TIMES), 1.5);
    assert_eq!(at(offset::BANDS), 0.25);
    assert_eq!(at(offset::VIEW), 640.0);
    assert_eq!(at(offset::VIEW + 8), 640.0 / 360.0);
    assert_eq!(at(offset::PARAMS + 60), 7.0);
}

#[test]
fn every_effect_compiles_with_the_library_in_front() {
    let pack = pack();
    assert_eq!(pack.effects.len(), 2);
    for effect in &pack.effects {
        let source = pack.source(&effect.id).unwrap();
        assert!(source.contains("fn effect("), "{}", effect.id);
        let module = naga::front::wgsl::parse_str(&source).unwrap();
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|error| panic!("{}: {error}", effect.id));
    }
}

#[test]
fn an_effect_that_does_not_compile_is_left_out() {
    let dir = std::env::temp_dir().join(format!("witty-vis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/pack");
    std::fs::create_dir_all(dir.join("effects")).unwrap();
    for name in [
        "effects.json",
        "lib.wgsl",
        "entry.wgsl",
        "guard.json",
        "transitions.json",
        "palettes.json",
        "effects/pulse.wgsl",
    ] {
        std::fs::copy(from.join(name), dir.join(name)).unwrap();
    }
    std::fs::write(dir.join("effects/trail.wgsl"), "fn effect(uv: vec2<f32>) -> vec4<f32> { return nothing; }")
        .unwrap();
    let pack = pack_in(dir.clone());
    assert_eq!(pack.effects.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["pulse"]);
    let _ = std::fs::remove_dir_all(dir);
}

fn frame_with_spectrum(f: impl Fn(usize) -> u8) -> AudioFrame {
    let mut frame = AudioFrame::new();
    for (bin, value) in frame.texture.iter_mut().enumerate().take(SPECTRUM_BINS) {
        *value = f(bin);
    }
    assert_eq!(frame.texture.len(), SPECTRUM_BINS * AUDIO_ROWS);
    frame
}

#[test]
fn the_skyline_fallback_draws_one_bar_per_share_of_the_spectrum() {
    // Loud only in the second quarter.
    let frame = frame_with_spectrum(|bin| if (128..256).contains(&bin) { 200 } else { 10 });
    let bars = skyline::heights(&frame, 4);
    assert_eq!(bars.len(), 4);
    assert!(bars[1] > 0.75 && bars[0] < 0.1 && bars[2] < 0.1 && bars[3] < 0.1, "{bars:?}");
    let rects = skyline::rects(&frame, 4);
    // Each bar stands on the bottom, inside its quarter, and a silent frame is still a row of slivers.
    for (i, [x, y, w, h]) in rects.iter().enumerate() {
        assert!((y + h - 1.0).abs() < 1e-5);
        assert!(*x >= i as f32 * 0.25 && x + w <= (i + 1) as f32 * 0.25);
        assert!(*h > 0.0);
    }
    assert!(rects[1][3] > rects[0][3] * 5.0);
    let quiet = skyline::heights(&AudioFrame::new(), 64);
    assert_eq!(quiet.len(), 64);
    assert!(quiet.iter().all(|h| *h == 0.0));
}

#[test]
fn nothing_ticks_when_not_playing() {
    let mut session = Session::new(pack(), Settings::default(), false, false, 1);
    assert!(!session.tap().enabled());
    assert!(session.next_frame_in().is_none());
    for step in 0..100 {
        assert!(session.tick(f64::from(step) / 60.0).is_none());
    }
    session.set_playing(true);
    assert!(session.tap().enabled());
    assert!(session.next_frame_in().is_some());
    assert!(session.tick(10.0).is_some());
    session.set_playing(false);
    assert!(!session.tap().enabled());
    assert!(session.next_frame_in().is_none());
    assert!(session.tick(11.0).is_none());
}

#[test]
fn a_player_that_cannot_share_its_sound_gets_a_pattern_with_the_reason() {
    let mut session = Session::new(pack(), Settings::default(), false, false, 2);
    session.set_fed(false, "This player can't share its sound.");
    session.set_playing(true);
    let mut level = 0.0;
    for step in 0..120 {
        if let Some(plan) = session.tick(f64::from(step) / 60.0) {
            level = plan.uniforms.level.max(level);
        }
    }
    assert!(level > 0.0, "the pattern moves");
    assert!(matches!(session.hearing(), witty_visualizer::Hearing::Pattern(why) if why.contains("can't share")));
}

#[test]
fn the_sound_in_the_tap_is_what_is_heard() {
    let mut session = Session::new(pack(), Settings::default(), false, false, 3);
    session.set_fed(true, "");
    session.set_playing(true);
    let tap = session.tap();
    tap.set_rate(48_000);
    let mut peak = 0.0f32;
    for step in 0..90 {
        // A loud low note, as numbers, written the way a player's audio thread writes.
        let at = step * 800;
        let samples: Vec<i16> = (0..800)
            .flat_map(|i| {
                let v = (((at + i) as f32 * 2.0 * std::f32::consts::PI * 80.0 / 48_000.0).sin() * 20_000.0) as i16;
                [v, v]
            })
            .collect();
        tap.write(&samples);
        std::thread::sleep(std::time::Duration::from_millis(2));
        if let Some(plan) = session.tick(f64::from(step) / 60.0) {
            peak = peak.max(plan.uniforms.bass);
        }
    }
    assert!(peak > 0.1, "bass {peak}");
}

#[test]
fn changing_the_effect_blends_from_the_old_one() {
    let mut session = Session::new(pack(), Settings::default(), false, false, 4);
    session.set_playing(true);
    let first = session.effect().to_owned();
    assert!(session.tick(0.0).is_some_and(|plan| plan.fading.is_none()));
    session.next();
    assert_ne!(session.effect(), first);
    let plan = session.tick(0.05).unwrap();
    let fading = plan.fading.expect("a transition is running");
    assert!(fading.progress < 1.0);
    // It ends.
    let mut t = 0.05;
    while t < 3.0 {
        t += 1.0 / 60.0;
        session.tick(t);
    }
    assert!(session.fading().is_none());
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
    let data = slice.get_mapped_range();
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

#[test]
fn the_effects_draw_and_a_transition_runs_on_the_gpu() {
    let Some((device, queue, name)) = gpu() else { return };
    eprintln!("drawing with {name}");
    let pack = pack();
    let mut session = Session::new(pack.clone(), Settings::default(), false, false, 5);
    session.set_fed(false, "A pattern, for the test.");
    session.set_playing(true);
    let mut renderer = Renderer::new(&device, &queue, pack);
    let (w, h) = (160, 90);
    let mut shown = Vec::new();
    let mut t = 0.0;
    let mut saw_fade = false;
    for frame in 0..150 {
        t += 1.0 / 60.0;
        if frame == 60 {
            session.next();
        }
        let Some(plan) = session.tick(t) else { continue };
        saw_fade |= plan.fading.is_some();
        renderer.draw(&plan, w, h);
        let (dw, dh) = renderer.size().unwrap();
        assert_eq!((dw, dh), (w, h));
        if frame % 15 == 14 {
            shown.push(light(&read(&device, &queue, renderer.picture().unwrap(), dw, dh)));
        }
    }
    assert!(saw_fade);
    assert!(shown.iter().any(|l| *l > 0.002), "something was drawn: {shown:?}");
}

#[test]
fn the_flash_guard_holds_back_a_strobe_on_the_gpu() {
    let Some((device, queue, _)) = gpu() else { return };
    let pack = pack();
    // An effect can't be made to strobe from the outside, so the guard's own passes are run through the renderer with
    // sound that jumps from silent to loud on every frame: the picture may not swing by 0.1 of the light in a third of
    // a second.
    let mut session =
        Session::new(pack.clone(), Settings { effect: Some("pulse".into()), ..Settings::default() }, false, false, 6);
    session.set_fed(true, "");
    session.set_playing(true);
    let tap = session.tap();
    tap.set_rate(48_000);
    let mut renderer = Renderer::new(&device, &queue, pack);
    let mut values = Vec::new();
    let mut t = 0.0;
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
        let Some(plan) = session.tick(t) else { continue };
        renderer.draw(&plan, 64, 36);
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

/// With `WITTY_VISUALIZER_DIST` set to the module's `dist/` folder, the module's own 18 effects load, compile and draw.
#[test]
fn the_modules_own_files_draw_when_they_are_there() {
    let Ok(dir) = std::env::var("WITTY_VISUALIZER_DIST") else { return };
    let Some((device, queue, name)) = gpu() else { return };
    let pack = Arc::new(pack_in(PathBuf::from(dir)));
    eprintln!("{} effects, {} transitions, drawing with {name}", pack.effects.len(), pack.transitions.len());
    assert_eq!(pack.effects.len(), 18, "every effect compiles");
    assert_eq!(pack.transitions.len(), 4);
    let mut renderer = Renderer::new(&device, &queue, pack.clone());
    for effect in &pack.effects {
        let mut session = Session::new(
            pack.clone(),
            Settings { effect: Some(effect.id.clone()), ..Settings::default() },
            false,
            false,
            9,
        );
        session.set_fed(false, "A pattern, for the test.");
        session.set_playing(true);
        let mut t = 0.0;
        let mut seen = 0.0f64;
        for _ in 0..40 {
            t += 1.0 / 60.0;
            if let Some(plan) = session.tick(t) {
                renderer.draw(&plan, 128, 72);
                let (w, h) = renderer.size().unwrap();
                seen = seen.max(light(&read(&device, &queue, renderer.picture().unwrap(), w, h)));
            }
        }
        assert!(seen > 0.001, "{} drew nothing", effect.id);
    }
}
