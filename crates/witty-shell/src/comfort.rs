//! What a person has asked of their system to make the screen easier on them: larger text, calmer motion, stronger
//! contrast and heavier letters. Read when the app starts and again whenever it comes back into front, which is when
//! someone has just been in Settings.
//!
//! Each system has its own way to ask, so each has its own part below. What they read is turned into numbers and
//! switches by plain functions, which the tests cover.

use winit::event_loop::ActiveEventLoop;
use witty_scene::Forced;

/// The most text is made larger, whatever the system allows: pages stay usable at twice the size and not much past it.
pub const MOST_TEXT: f32 = 2.0;
const LEAST_TEXT: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comfort {
    /// How much larger text is wanted. 1 is usual.
    pub text_scale: f32,
    /// The least a thing that is pressed measures either way, in points. No system asks for it: a headset's app sets 44.
    pub min_target: f32,
    /// Nothing moves that doesn't have to: no animated scrolls, no fades.
    pub reduce_motion: bool,
    /// Stronger borders, plain text colours and a heavier focus ring.
    pub high_contrast: bool,
    /// Heavier letters.
    pub bold_text: bool,
    /// The system is set to light colours, not dark ones. For a theme that follows it.
    pub light: bool,
    /// Panels are solid and the finer effects are left out; a device saving its battery asks for the same.
    pub reduce_transparency: bool,
    /// Captions are wanted whenever something has them.
    pub captions: bool,
    /// Sound that describes the picture is wanted when something has it.
    pub described: bool,
    /// How much larger the system's caption style makes captions. 1 is usual.
    pub caption_scale: f32,
    /// The colour the system's caption style gives the words.
    pub caption_color: Option<[u8; 3]>,
    /// What it sets behind or around them: 0 nothing, 1 an outline, 2 a shadow, 3 a box.
    pub caption_edge: Option<u8>,
    /// Colours the system insists on, such as a Windows contrast theme.
    pub forced: Option<Forced>,
}

impl Default for Comfort {
    fn default() -> Self {
        Self::USUAL
    }
}

impl Comfort {
    /// Nothing asked for.
    pub const USUAL: Self = Self {
        text_scale: 1.0,
        min_target: 0.0,
        reduce_motion: false,
        high_contrast: false,
        bold_text: false,
        light: false,
        reduce_transparency: false,
        captions: false,
        described: false,
        caption_scale: 1.0,
        caption_color: None,
        caption_edge: None,
        forced: None,
    };

    /// What the system says now.
    pub fn read(event_loop: &dyn ActiveEventLoop) -> Self {
        let comfort = system::read(event_loop);
        // The window library knows it on macOS and Windows; the other systems are asked in their own part.
        let light = comfort.light || event_loop.system_theme() == Some(winit::window::Theme::Light);
        let caption_scale = text_scale(comfort.caption_scale);
        Self { text_scale: text_scale(comfort.text_scale), caption_scale, light, ..comfort }
    }
}

/// A usable text size from whatever the system said.
pub fn text_scale(asked: f32) -> f32 {
    if asked.is_finite() && asked > 0.0 { asked.clamp(LEAST_TEXT, MOST_TEXT) } else { 1.0 }
}

/// Apple's text size names, such as `UICTContentSizeCategoryXL`, as how much larger than the usual one they are. Sizes
/// are those of body text at each setting.
#[cfg_attr(not(any(target_os = "ios", target_os = "tvos", target_os = "visionos", test)), allow(dead_code))]
fn apple_size(category: &str) -> f32 {
    let name = category.rsplit("ContentSizeCategory").next().unwrap_or(category);
    match name {
        "XS" => 0.82,
        "S" => 0.88,
        "M" => 0.95,
        "L" => 1.0,
        "XL" => 1.12,
        "XXL" => 1.23,
        "XXXL" => 1.35,
        "AccessibilityM" => 1.64,
        "AccessibilityL" => 1.95,
        "AccessibilityXL" => 2.35,
        "AccessibilityXXL" => 2.76,
        "AccessibilityXXXL" => 3.12,
        _ => 1.0,
    }
}

/// What Settings' caption style asks, on Apple's systems. Each is taken only where it isn't the system's own, so that
/// an untouched device keeps the app's look.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos", test)),
    allow(dead_code)
)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Style {
    colour: Option<[f64; 3]>,
    /// MediaAccessibility's edge: 1 none, 2 raised, 3 depressed, 4 uniform, 5 drop shadow.
    edge: isize,
    /// How solid the box behind the words is, from 0 to 1.
    behind: f64,
    size: f64,
}

#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos", test)),
    allow(dead_code)
)]
fn captioned(mine: Style, usual: Style, comfort: Comfort) -> Comfort {
    let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let edge = (mine.edge != usual.edge).then_some(mine.edge).and_then(|edge| match edge {
        1 => Some(0),
        4 => Some(1),
        2 | 3 | 5 => Some(2),
        _ => None,
    });
    let boxed = mine.behind != usual.behind && mine.behind > 0.0;
    Comfort {
        caption_color: mine.colour.filter(|_| mine.colour != usual.colour).map(|colour| colour.map(byte)),
        caption_edge: if boxed { Some(3) } else { edge },
        caption_scale: if usual.size > 0.0 && mine.size > 0.0 { (mine.size / usual.size) as f32 } else { 1.0 },
        ..comfort
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod media {
    use std::ffi::c_void;

    use super::{Comfort, Style, captioned};

    /// MACaptionAppearanceDomain.
    const DEFAULT: isize = 0;
    const USER: isize = 1;
    /// MACaptionAppearanceDisplayType's "always on".
    const ALWAYS_ON: isize = 2;

    #[link(name = "MediaAccessibility", kind = "framework")]
    unsafe extern "C" {
        fn MACaptionAppearanceGetDisplayType(domain: isize) -> isize;
        fn MACaptionAppearanceCopyForegroundColor(domain: isize, behavior: *mut isize) -> *const c_void;
        fn MACaptionAppearanceGetTextEdgeStyle(domain: isize, behavior: *mut isize) -> isize;
        fn MACaptionAppearanceGetBackgroundOpacity(domain: isize, behavior: *mut isize) -> f64;
        fn MACaptionAppearanceGetRelativeCharacterSize(domain: isize, behavior: *mut isize) -> f64;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorGetNumberOfComponents(colour: *const c_void) -> usize;
        fn CGColorGetComponents(colour: *const c_void) -> *const f64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }

    fn style(domain: isize) -> Style {
        let mut behaviour = 0;
        // SAFETY: each only reads a preference; the colour is a copy of ours, read within its length and released.
        unsafe {
            let ink = MACaptionAppearanceCopyForegroundColor(domain, &mut behaviour);
            let mut colour = None;
            if !ink.is_null() {
                let count = CGColorGetNumberOfComponents(ink);
                let parts = CGColorGetComponents(ink);
                if !parts.is_null() {
                    colour = match std::slice::from_raw_parts(parts, count) {
                        [grey, _] => Some([*grey; 3]),
                        [r, g, b, _] => Some([*r, *g, *b]),
                        _ => None,
                    };
                }
                CFRelease(ink);
            }
            Style {
                colour,
                edge: MACaptionAppearanceGetTextEdgeStyle(domain, &mut behaviour),
                behind: MACaptionAppearanceGetBackgroundOpacity(domain, &mut behaviour),
                size: MACaptionAppearanceGetRelativeCharacterSize(domain, &mut behaviour),
            }
        }
    }

    pub fn read(comfort: Comfort) -> Comfort {
        // SAFETY: only reads a preference.
        let always = unsafe { MACaptionAppearanceGetDisplayType(USER) } == ALWAYS_ON;
        let comfort = Comfort { captions: comfort.captions || always, ..comfort };
        captioned(style(USER), style(DEFAULT), comfort)
    }
}

/// Reads a GNOME setting's text, as `gsettings get` prints it: `true`, `1.25`, or `uint32 3`.
#[cfg_attr(any(not(any(target_os = "linux", target_os = "freebsd", test)), vega), allow(dead_code))]
fn gnome(get: impl Fn(&str, &str) -> Option<String>) -> Comfort {
    let number = |schema, key| get(schema, key)?.split_whitespace().last()?.parse::<f32>().ok();
    let on = |schema, key| get(schema, key).is_some_and(|text| text.trim() == "true");
    Comfort {
        text_scale: number("org.gnome.desktop.interface", "text-scaling-factor").unwrap_or(1.0),
        // Only an explicit false: when it can't be asked, there is no reason to hold still.
        reduce_motion: get("org.gnome.desktop.interface", "enable-animations")
            .is_some_and(|text| text.trim() == "false"),
        high_contrast: on("org.gnome.desktop.a11y.interface", "high-contrast"),
        bold_text: false,
        light: get("org.gnome.desktop.interface", "color-scheme")
            .is_some_and(|text| text.trim().trim_matches('\'') == "prefer-light"),
        ..Comfort::USUAL
    }
}

/// The value of a key in a group of the `.ini` files KDE keeps its settings in.
#[cfg_attr(any(not(any(target_os = "linux", target_os = "freebsd", test)), vega), allow(dead_code))]
fn ini<'a>(file: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in file.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            inside = name == group;
        } else if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim());
        }
    }
    None
}

/// KDE keeps its text size as a dots-per-inch that the fonts are laid out for, 96 being usual.
#[cfg_attr(any(not(any(target_os = "linux", target_os = "freebsd", test)), vega), allow(dead_code))]
fn kde(globals: &str, fonts: &str) -> Comfort {
    let dpi = ini(fonts, "General", "forceFontDPI").and_then(|dpi| dpi.parse::<f32>().ok()).filter(|dpi| *dpi > 0.0);
    // 0 is "no animations at all".
    let factor = ini(globals, "KDE", "AnimationDurationFactor").and_then(|factor| factor.parse::<f32>().ok());
    Comfort {
        text_scale: dpi.map_or(1.0, |dpi| dpi / 96.0),
        reduce_motion: factor.is_some_and(|factor| factor <= 0.0),
        high_contrast: false,
        bold_text: false,
        light: ini(globals, "General", "ColorScheme").is_some_and(|name| name.ends_with("Light")),
        ..Comfort::USUAL
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::{msg_send, sel};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSProcessInfo;
    use winit::event_loop::ActiveEventLoop;

    use super::Comfort;

    pub fn read(_: &dyn ActiveEventLoop) -> Comfort {
        let workspace = NSWorkspace::sharedWorkspace();
        // macOS has no text size for every app, and no heavier letters: only these two.
        super::media::read(Comfort {
            reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
            high_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            // Low Power Mode asks for the lighter screen too.
            reduce_transparency: workspace.accessibilityDisplayShouldReduceTransparency() || low_power(),
            ..Comfort::default()
        })
    }

    /// Low Power Mode. A Mac older than 12 has none.
    fn low_power() -> bool {
        let info = NSProcessInfo::processInfo();
        // SAFETY: every object answers this.
        let answers: bool = unsafe { msg_send![&*info, respondsToSelector: sel!(isLowPowerModeEnabled)] };
        answers && info.isLowPowerModeEnabled()
    }
}

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod system {
    use objc2::MainThreadMarker;
    use objc2_foundation::NSProcessInfo;
    use objc2_ui_kit::{
        UIAccessibilityDarkerSystemColorsEnabled, UIAccessibilityIsBoldTextEnabled,
        UIAccessibilityIsClosedCaptioningEnabled, UIAccessibilityIsReduceMotionEnabled,
        UIAccessibilityIsReduceTransparencyEnabled, UIApplication, UITraitCollection, UIUserInterfaceStyle,
    };
    use winit::event_loop::ActiveEventLoop;

    use super::{Comfort, apple_size};

    pub fn read(_: &dyn ActiveEventLoop) -> Comfort {
        let text_scale = MainThreadMarker::new().map_or(1.0, |main| {
            let category = UIApplication::sharedApplication(main).preferredContentSizeCategory();
            apple_size(&category.to_string())
        });
        super::media::read(Comfort {
            text_scale,
            reduce_motion: UIAccessibilityIsReduceMotionEnabled(),
            high_contrast: UIAccessibilityDarkerSystemColorsEnabled(),
            bold_text: UIAccessibilityIsBoldTextEnabled(),
            // SAFETY: only read, and only on the main thread.
            light: MainThreadMarker::new().is_some()
                && unsafe { UITraitCollection::currentTraitCollection().userInterfaceStyle() }
                    == UIUserInterfaceStyle::Light,
            // Low Power Mode asks for the lighter screen too.
            reduce_transparency: UIAccessibilityIsReduceTransparencyEnabled()
                || NSProcessInfo::processInfo().isLowPowerModeEnabled(),
            captions: UIAccessibilityIsClosedCaptioningEnabled(),
            ..Comfort::default()
        })
    }
}

#[cfg(target_os = "android")]
mod system {
    use accesskit_android::jni::{
        self, Env, jni_sig, jni_str,
        objects::{JClass, JObject},
    };
    use winit::event_loop::ActiveEventLoop;
    use winit::platform::android::ActiveEventLoopExtAndroid;
    use winit::platform::android::activity::ndk::configuration::UiModeNight;

    use super::Comfort;
    use crate::activity::with_java;

    type Jni<T> = accesskit_android::jni::errors::Result<T>;

    fn float(env: &mut Env, resolver: &JObject, class: &JClass, name: &str, usual: f32) -> Jni<f32> {
        let name = env.new_string(name)?;
        let sig = jni_sig!(jni = jni, "(Landroid/content/ContentResolver;Ljava/lang/String;F)F");
        let asked = [resolver.into(), (&name).into(), usual.into()];
        let got = env.call_static_method(class, jni_str!(jni = jni, "getFloat"), sig, &asked).and_then(|got| got.f());
        Ok(said(env, got, usual))
    }

    fn int(env: &mut Env, resolver: &JObject, class: &JClass, name: &str) -> Jni<i32> {
        let name = env.new_string(name)?;
        let sig = jni_sig!(jni = jni, "(Landroid/content/ContentResolver;Ljava/lang/String;I)I");
        let asked = [resolver.into(), (&name).into(), 0_i32.into()];
        let got = env.call_static_method(class, jni_str!(jni = jni, "getInt"), sig, &asked).and_then(|got| got.i());
        Ok(said(env, got, 0))
    }

    /// What one setting said, or `usual`: Android refuses some to apps (a `SecurityException`), and one refusal must not
    /// lose the rest, such as the size of text.
    fn said<T>(env: &mut Env, got: Jni<T>, usual: T) -> T {
        got.unwrap_or_else(|_| {
            env.exception_clear();
            usual
        })
    }

    /// Whether the battery is being saved, or the device is one with little memory: both ask for the lighter screen.
    fn sparing(env: &mut Env, activity: &JObject) -> Jni<bool> {
        let mut asked = |service: &str, question: &jni::strings::JNIStr| -> Jni<bool> {
            let service = env.new_string(service)?;
            let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Object;");
            let manager =
                env.call_method(activity, jni_str!(jni = jni, "getSystemService"), sig, &[(&service).into()])?.l()?;
            if manager.is_null() {
                return Ok(false);
            }
            env.call_method(&manager, question, jni_sig!(jni = jni, "()Z"), &[])?.z()
        };
        Ok(asked("power", jni_str!(jni = jni, "isPowerSaveMode"))?
            || asked("activity", jni_str!(jni = jni, "isLowRamDevice"))?)
    }

    pub fn read(event_loop: &dyn ActiveEventLoop) -> Comfort {
        let light = event_loop.android_app().config().ui_mode_night() == UiModeNight::No;
        let read = with_java(event_loop.android_app(), |env, activity| {
            let sig = jni_sig!(jni = jni, "()Landroid/content/ContentResolver;");
            let resolver = env.call_method(activity, jni_str!(jni = jni, "getContentResolver"), sig, &[])?.l()?;
            let system = env.find_class(jni_str!(jni = jni, "android/provider/Settings$System"))?;
            let secure = env.find_class(jni_str!(jni = jni, "android/provider/Settings$Secure"))?;
            let global = env.find_class(jni_str!(jni = jni, "android/provider/Settings$Global"))?;
            // The caption style counts only while captions are on; a colour with no alpha is one that wasn't set.
            let captioned = int(env, &resolver, &secure, "accessibility_captioning_enabled")? != 0;
            let mut argb = |name: &str| -> Jni<[u8; 4]> {
                Ok(if captioned { int(env, &resolver, &secure, name)?.to_be_bytes() } else { [0; 4] })
            };
            let [ink_alpha, r, g, b] = argb("accessibility_captioning_foreground_color")?;
            let [behind, ..] = argb("accessibility_captioning_background_color")?;
            // Android's 1 is an outline and 2 a drop shadow.
            let edge = if captioned { int(env, &resolver, &secure, "accessibility_captioning_edge_type")? } else { 0 };
            let sparing = sparing(env, activity);
            Ok(Comfort {
                reduce_transparency: said(env, sparing, false),
                caption_color: (ink_alpha > 0).then_some([r, g, b]),
                caption_edge: match edge {
                    _ if behind > 0 => Some(3),
                    1 => Some(1),
                    2 => Some(2),
                    _ => None,
                },
                text_scale: float(env, &resolver, &system, "font_scale", 1.0)?,
                // Developer options and Remove animations both set this to nothing.
                reduce_motion: float(env, &resolver, &global, "animator_duration_scale", 1.0)? == 0.0,
                high_contrast: int(env, &resolver, &secure, "high_text_contrast_enabled")? != 0,
                // Android 12 and up: how much heavier, in weight, letters are made.
                bold_text: int(env, &resolver, &secure, "font_weight_adjustment")? > 0,
                light,
                captions: int(env, &resolver, &secure, "accessibility_captioning_enabled")? != 0,
                caption_scale: float(env, &resolver, &secure, "accessibility_captioning_font_scale", 1.0)?,
                // Android 13 and up.
                described: int(env, &resolver, &secure, "enabled_accessibility_audio_description_by_default")? != 0,
                ..Comfort::default()
            })
        });
        read.unwrap_or_else(|error| {
            log::warn!("Android didn't say what the person asked for: {error}");
            Comfort { light, ..Comfort::default() }
        })
    }
}

#[cfg(windows)]
mod system {
    use winit::event_loop::ActiveEventLoop;
    use witty_scene::{Forced, Rgba};

    use super::Comfort;

    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }

    const SPI_GETHIGHCONTRAST: u32 = 0x0042;
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    const HCF_HIGHCONTRASTON: u32 = 1;
    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x10;

    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)] // the system's own shape; only `saver` is read
    struct PowerStatus {
        line: u8,
        battery: u8,
        percent: u8,
        /// 1 while battery saver is on.
        saver: u8,
        life: u32,
        full_life: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
    }

    fn battery_saver() -> bool {
        let mut status = PowerStatus::default();
        // SAFETY: the structure is the one this fills.
        (unsafe { GetSystemPowerStatus(&mut status) }) != 0 && status.saver == 1
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut core::ffi::c_void, win_ini: u32) -> i32;
        fn GetSysColor(index: i32) -> u32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut core::ffi::c_void,
            size: *mut u32,
        ) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// The colours of the contrast theme that is on.
    fn colours() -> Forced {
        // COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HIGHLIGHT and COLOR_HIGHLIGHTTEXT, each as 0x00BBGGRR.
        let colour = |index| {
            // SAFETY: only reads a number.
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            Rgba([r, g, b, 255])
        };
        Forced { background: colour(5), text: colour(8), highlight: colour(13), highlight_text: colour(14) }
    }

    /// A choice of Settings > Accessibility > Captions.
    fn captioning(value: &str) -> Option<u32> {
        registry("Software\\Microsoft\\Windows\\CurrentVersion\\ClosedCaptioning", value)
    }

    /// Settings > Accessibility > Text size, as a percent.
    fn text_percent() -> Option<f32> {
        registry("Software\\Microsoft\\Accessibility", "TextScaleFactor").map(|percent| percent as f32 / 100.0)
    }

    /// A number the person's own part of the registry holds.
    fn registry(sub_key: &str, value: &str) -> Option<u32> {
        let (sub_key, value) = (wide(sub_key), wide(value));
        let (mut number, mut size) = (0_u32, size_of::<u32>() as u32);
        // SAFETY: the names end in zero, and the answer has room for the size it's told.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                sub_key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_DWORD,
                core::ptr::null_mut(),
                (&raw mut number).cast(),
                &mut size,
            )
        };
        (status == 0).then_some(number)
    }

    pub fn read(_: &dyn ActiveEventLoop) -> Comfort {
        let mut animated = 1_i32;
        // SAFETY: a BOOL's room is what this action writes.
        let asked = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animated).cast(), 0) };
        let mut contrast =
            HighContrast { size: size_of::<HighContrast>() as u32, flags: 0, scheme: core::ptr::null_mut() };
        // SAFETY: the structure is the one this action fills, and says how big it is.
        let high = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.size, (&raw mut contrast).cast(), 0) };
        Comfort {
            text_scale: text_percent().unwrap_or(1.0),
            reduce_motion: asked != 0 && animated == 0,
            high_contrast: high != 0 && contrast.flags & HCF_HIGHCONTRASTON != 0,
            bold_text: false,
            light: false,
            reduce_transparency: registry(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
                "EnableTransparency",
            ) == Some(0)
                || battery_saver(),
            forced: (high != 0 && contrast.flags & HCF_HIGHCONTRASTON != 0).then(colours),
            caption_color: captioning("CaptionColor").and_then(|at| {
                // White, black, red, green, blue, yellow, magenta, cyan; 0 is "as the app has it".
                const COLOURS: [[u8; 3]; 8] = [
                    [255, 255, 255],
                    [0, 0, 0],
                    [255, 0, 0],
                    [0, 255, 0],
                    [0, 0, 255],
                    [255, 255, 0],
                    [255, 0, 255],
                    [0, 255, 255],
                ];
                COLOURS.get((at as usize).checked_sub(1)?).copied()
            }),
            // None, raised, depressed, uniform, drop shadow.
            caption_edge: captioning("CaptionEdgeEffect").and_then(|at| match at {
                1 => Some(0),
                4 => Some(1),
                2 | 3 | 5 => Some(2),
                _ => None,
            }),
            ..Comfort::default()
        }
    }
}

/// Vega's own settings for text and contrast aren't told to an app.
#[cfg(vega)]
mod system {
    pub fn read(_: &dyn winit::event_loop::ActiveEventLoop) -> super::Comfort {
        super::Comfort::default()
    }
}

#[cfg(any(all(target_os = "linux", not(vega)), target_os = "freebsd"))]
mod system {
    use std::process::{Command, Stdio};

    use winit::event_loop::ActiveEventLoop;

    use super::{Comfort, gnome, kde};

    fn gsettings(schema: &str, key: &str) -> Option<String> {
        let out = Command::new("gsettings").args(["get", schema, key]).stderr(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn config(name: &str) -> String {
        let home = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".config")));
        home.and_then(|home| std::fs::read_to_string(home.join(name)).ok()).unwrap_or_default()
    }

    pub fn read(_: &dyn ActiveEventLoop) -> Comfort {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        if desktop.split(':').any(|name| name.eq_ignore_ascii_case("KDE")) {
            kde(&config("kdeglobals"), &config("kcmfonts"))
        } else {
            gnome(gsettings)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_system_says_is_kept_in_bounds() {
        assert_eq!(text_scale(1.0), 1.0);
        assert_eq!(text_scale(1.3), 1.3);
        assert_eq!(text_scale(3.12), MOST_TEXT);
        assert_eq!(text_scale(0.1), LEAST_TEXT);
        for strange in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(text_scale(strange), 1.0, "{strange}");
        }
    }

    #[test]
    fn apples_text_sizes_grow_in_order() {
        let names = ["XS", "S", "M", "L", "XL", "XXL", "XXXL", "AccessibilityM", "AccessibilityL", "AccessibilityXL"];
        let sizes: Vec<f32> = names.iter().map(|name| apple_size(&format!("UICTContentSizeCategory{name}"))).collect();
        assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]), "{sizes:?}");
        assert_eq!(apple_size("UICTContentSizeCategoryL"), 1.0);
        assert_eq!(apple_size("something new"), 1.0);
        // The biggest the system offers still ends up at what pages take.
        assert_eq!(text_scale(apple_size("UICTContentSizeCategoryAccessibilityXXXL")), MOST_TEXT);
    }

    #[test]
    fn an_apple_caption_style_is_taken_only_where_it_was_changed() {
        let usual = Style { colour: Some([1.0; 3]), edge: 1, behind: 0.5, size: 1.0 };
        assert_eq!(captioned(usual, usual, Comfort::USUAL), Comfort::USUAL);
        let mine = Style { colour: Some([1.0, 1.0, 0.0]), edge: 4, behind: 0.5, size: 1.5 };
        let asked = captioned(mine, usual, Comfort::USUAL);
        assert_eq!((asked.caption_color, asked.caption_edge, asked.caption_scale), (Some([255, 255, 0]), Some(1), 1.5));
        assert_eq!(captioned(Style { behind: 1.0, ..mine }, usual, Comfort::USUAL).caption_edge, Some(3));
    }

    #[test]
    fn gnome_settings_are_read_as_gsettings_prints_them() {
        let asked = |text_scale: &'static str, animations, contrast| {
            gnome(move |schema, key| {
                Some(match (schema, key) {
                    ("org.gnome.desktop.interface", "text-scaling-factor") => text_scale,
                    ("org.gnome.desktop.interface", "enable-animations") => animations,
                    ("org.gnome.desktop.a11y.interface", "high-contrast") => contrast,
                    _ => return None,
                })
                .map(|text| format!("{text}\n"))
            })
        };
        assert_eq!(asked("1.0", "true", "false"), Comfort::default());
        let wanted = asked("1.5", "false", "true");
        assert_eq!((wanted.text_scale, wanted.reduce_motion, wanted.high_contrast), (1.5, true, true));
        let light = gnome(|_, key| (key == "color-scheme").then(|| "'prefer-light'\n".to_owned()));
        assert!(light.light && !asked("1.0", "true", "false").light);
        // Without gsettings, nothing changes.
        assert_eq!(gnome(|_, _| None), Comfort::default());
    }

    #[test]
    fn kde_settings_are_read_from_its_files() {
        let globals = "[General]\nfoo=1\n\n[KDE]\nAnimationDurationFactor = 0\n";
        let fonts = "[General]\nforceFontDPI=120\n";
        let wanted = kde(globals, fonts);
        assert_eq!((wanted.text_scale, wanted.reduce_motion), (1.25, true));
        assert_eq!(kde("", ""), Comfort::default());
        assert_eq!(kde("[KDE]\nAnimationDurationFactor=1.0\n", "[Other]\nforceFontDPI=200\n"), Comfort::default());
    }
}
