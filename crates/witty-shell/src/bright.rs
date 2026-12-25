//! Apple's screens that can show more than white: a film that has more than eight bits, or HDR, is drawn in a deeper
//! window while it is on. Everything here says nothing where the system can't, and the window stays as it is.

use wgpu::{Surface, SurfaceCapabilities, SurfaceColorSpace, SurfaceColorSpaces, TextureFormat};
use witty_paint::{Screen, Video};

/// What the window's colours are written as.
pub const DEEP: TextureFormat = TextureFormat::Rgba16Float;

/// How many times as bright as white a screen can be: right now, and at most.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headroom {
    pub now: f32,
    pub most: f32,
}

/// How the window should be for this film. `can`: whether it can be deep, and also bright.
pub fn screen_for(video: Option<&Video<'_>>, can: (bool, bool), headroom: impl FnOnce() -> Option<Headroom>) -> Screen {
    let (deep, bright) = can;
    // Eight bits have no more in them than the window has.
    let Some(video) = video.filter(|video| video.ten_bit()) else { return Screen::Plain };
    if bright
        && video.hdr.is_some()
        && let Some(Headroom { now, .. }) = headroom().filter(|headroom| headroom.most > 1.0)
    {
        // The system gives a window its light over a second or so, and takes from it when the room gets brighter.
        return Screen::Bright { headroom: if now.is_finite() { now.max(1.0) } else { 1.0 } };
    }
    if deep { Screen::Deep } else { Screen::Plain }
}

/// Whether the window's surface can be deep, and also bright.
pub fn abilities(can: &SurfaceCapabilities) -> (bool, bool) {
    let spaces = can.color_spaces(DEEP);
    (spaces.contains(SurfaceColorSpaces::SRGB), spaces.contains(SurfaceColorSpaces::EXTENDED_SRGB))
}

/// How the surface's colours are to be read.
pub fn space(screen: Screen) -> SurfaceColorSpace {
    match screen {
        Screen::Plain => SurfaceColorSpace::Auto,
        Screen::Deep => SurfaceColorSpace::Srgb,
        Screen::Bright { .. } => SurfaceColorSpace::ExtendedSrgb,
    }
}

/// What the screen the window is on can do now.
#[cfg(target_os = "macos")]
pub fn headroom(
    surface: &Surface<'static>,
    adapter: &wgpu::Adapter,
    _: &dyn winit::window::Window,
) -> Option<Headroom> {
    let is = surface.display_hdr_info(adapter).headroom?;
    let now = is.current?;
    Some(Headroom { now, most: is.potential.unwrap_or(now) })
}

/// What the screen the window is on can do now.
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub fn headroom(_: &Surface<'static>, _: &wgpu::Adapter, window: &dyn winit::window::Window) -> Option<Headroom> {
    use objc2::{msg_send, runtime::NSObjectProtocol, sel};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    objc2::MainThreadMarker::new()?;
    let RawWindowHandle::UiKit(handle) = window.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: the view is the window's own, which is alive, and this is the main thread.
    let view: &objc2_ui_kit::UIView = unsafe { handle.ui_view.cast().as_ref() };
    let screen = view.window()?.windowScene()?.screen();
    if !screen.respondsToSelector(sel!(potentialEDRHeadroom)) {
        return None;
    }
    // SAFETY: two numbers of a screen's, from iOS and tvOS 16 on.
    let (now, most): (f64, f64) =
        unsafe { (msg_send![&*screen, currentEDRHeadroom], msg_send![&*screen, potentialEDRHeadroom]) };
    Some(Headroom { now: now as f32, most: most as f32 })
}

/// A headset has no screen to ask.
#[cfg(target_os = "visionos")]
pub fn headroom(_: &Surface<'static>, _: &wgpu::Adapter, _: &dyn winit::window::Window) -> Option<Headroom> {
    None
}

/// Apple TV has its own way to say that a layer is brighter than white (tvOS 26). wgpu says it the way of the others.
#[cfg(target_os = "tvos")]
pub fn tell(surface: &Surface<'static>, screen: Screen) {
    use objc2::{msg_send, runtime::NSObjectProtocol, sel};
    use objc2_foundation::NSString;

    // SAFETY: the layer is only told how bright it is.
    let Some(surface) = (unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }) else { return };
    let layer = surface.render_layer().lock();
    if !layer.respondsToSelector(sel!(setPreferredDynamicRange:)) {
        return;
    }
    let name = match screen {
        Screen::Bright { .. } => c"CADynamicRangeHigh",
        _ => c"CADynamicRangeStandard",
    };
    // SAFETY: a constant string of the system's, looked up by name as older systems don't have it.
    unsafe {
        let at = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()).cast::<*const NSString>();
        if let Some(range) = at.as_ref().and_then(|range| range.as_ref()) {
            let () = msg_send![&**layer, setPreferredDynamicRange: range];
        }
    }
}

#[cfg(not(target_os = "tvos"))]
pub fn tell(_: &Surface<'static>, _: Screen) {}

#[cfg(test)]
mod tests {
    use witty_paint::{Hdr, Matrix, Pixels, Placement, Planes, Primaries, Transfer};

    use super::*;

    fn film(ten: bool, hdr: bool) -> Video<'static> {
        let planes = Planes { y: &[], y_stride: 0, uv: &[], uv_stride: 0 };
        Video {
            width: 2,
            height: 2,
            pixels: if ten { Pixels::P010(planes) } else { Pixels::Nv12(planes) },
            hdr: hdr.then_some(Hdr { transfer: Transfer::Pq, primaries: Primaries::Bt2020, peak_nits: None }),
            full_range: false,
            matrix: Matrix::Bt709,
            serial: 1,
            placement: Placement::default(),
            subtitles: &[],
        }
    }

    #[test]
    fn a_window_is_only_as_deep_as_its_film_and_its_screen() {
        let both = (true, true);
        let of = |now, most| move || Some(Headroom { now, most });
        let (plain, deep, hdr) = (film(false, false), film(true, false), film(true, true));
        assert_eq!(screen_for(None, both, of(4.0, 4.0)), Screen::Plain);
        assert_eq!(screen_for(Some(&plain), both, of(4.0, 4.0)), Screen::Plain);
        assert_eq!(screen_for(Some(&deep), both, of(4.0, 4.0)), Screen::Deep);
        assert_eq!(screen_for(Some(&hdr), both, of(3.0, 4.0)), Screen::Bright { headroom: 3.0 });
        // The light comes once the window has asked for it.
        assert_eq!(screen_for(Some(&hdr), both, of(1.0, 4.0)), Screen::Bright { headroom: 1.0 });
        // A screen without HDR: tone-mapped, in its ten bits.
        assert_eq!(screen_for(Some(&hdr), both, of(1.0, 1.0)), Screen::Deep);
        assert_eq!(screen_for(Some(&hdr), both, || None), Screen::Deep);
        assert_eq!(screen_for(Some(&hdr), (true, false), of(4.0, 4.0)), Screen::Deep);
        assert_eq!(screen_for(Some(&hdr), (false, false), of(4.0, 4.0)), Screen::Plain);
    }

    /// A layer that is on no screen: what the system lets a window's surface be, and what the layer is told.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_macs_layer_goes_bright_and_back() {
        use objc2::msg_send;
        use objc2::rc::Retained;
        use objc2::runtime::{AnyClass, AnyObject, Bool};

        // SAFETY: a new layer, which outlives the surface made of it.
        let layer: Retained<AnyObject> =
            unsafe { msg_send![AnyClass::get(c"CAMetalLayer").expect("QuartzCore is linked"), layer] };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let target = wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(Retained::as_ptr(&layer).cast_mut().cast());
        // SAFETY: as above.
        let surface = unsafe { instance.create_surface_unsafe(target) }.unwrap();
        let options = wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() };
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
            return eprintln!("no GPU here");
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(abilities(&surface.get_capabilities(&adapter)), (true, true));
        let mut painter = witty_paint::Gpu::new(&device, &queue, TextureFormat::Bgra8Unorm, 64, 64);
        let bright = Screen::Bright { headroom: 2.0 };
        for (screen, format) in [
            (Screen::Plain, TextureFormat::Bgra8Unorm),
            (Screen::Deep, DEEP),
            (bright, DEEP),
            (Screen::Plain, TextureFormat::Bgra8Unorm),
        ] {
            surface.configure(
                &device,
                &wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format,
                    color_space: space(screen),
                    width: 64,
                    height: 64,
                    present_mode: wgpu::PresentMode::AutoVsync,
                    desired_maximum_frame_latency: 1,
                    alpha_mode: wgpu::CompositeAlphaMode::Auto,
                    view_formats: vec![],
                },
            );
            painter.retarget(&device, &queue, format, (64, 64), screen);
            // SAFETY: a property that says yes or no.
            let wants: Bool = unsafe { msg_send![&*layer, wantsExtendedDynamicRangeContent] };
            assert_eq!(wants.as_bool(), screen == bright, "{screen:?}");
        }
    }
}
