//! Where the window is, and where a remembered place may put it.

/// The window's place, in logical units: points, and desktop coordinates in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The size of what the app draws in, not counting the title bar.
    pub size: (f32, f32),
    /// The top left corner of the window. `None` where the system doesn't say, such as Wayland.
    pub position: Option<(i32, i32)>,
    /// Whether the window was fullscreen. `size` and `position` are then those it had before.
    pub fullscreen: bool,
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// A screen, in logical units, in the same coordinates as a window's position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: f32,
    pub h: f32,
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// The smallest a window is made, in points.
const SMALLEST: (f32, f32) = (320.0, 200.0);
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// How much of a window must be on a screen for a person to find it and drag it.
const GRAB: (f32, f32) = (100.0, 50.0);

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
impl Screen {
    fn right(&self) -> f32 {
        self.x as f32 + self.w
    }

    fn bottom(&self) -> f32 {
        self.y as f32 + self.h
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// A size and a position, either of which may be left to the system.
pub(crate) type Placed = (Option<(f32, f32)>, Option<(i32, i32)>);

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
/// A remembered size and position, made to fit the screens there are now. The size is kept between the smallest and the
/// biggest screen; the position is kept when enough of the window is on a screen to be found, and otherwise the window
/// is moved the shortest way onto the first screen. With no screen known, the position is dropped for the system to
/// choose.
pub(crate) fn place(size: Option<(f32, f32)>, position: Option<(i32, i32)>, screens: &[Screen]) -> Placed {
    let biggest = screens.iter().fold((0.0_f32, 0.0_f32), |at, screen| (at.0.max(screen.w), at.1.max(screen.h)));
    let size = size.map(|(w, h)| {
        let most = (biggest.0.max(SMALLEST.0), biggest.1.max(SMALLEST.1));
        let fit = |value: f32, least: f32, most: f32| if value.is_finite() { value.clamp(least, most) } else { least };
        let most = if screens.is_empty() { (f32::MAX, f32::MAX) } else { most };
        (fit(w, SMALLEST.0, most.0), fit(h, SMALLEST.1, most.1))
    });
    let Some((x, y)) = position else { return (size, None) };
    let (w, h) = size.unwrap_or((1280.0, 800.0));
    let found = |screen: &Screen| {
        let across = (x as f32 + w).min(screen.right()) - (x as f32).max(screen.x as f32);
        let down = (y as f32 + h).min(screen.bottom()) - (y as f32).max(screen.y as f32);
        across >= GRAB.0.min(w) && down >= GRAB.1.min(h)
    };
    if screens.iter().any(found) {
        return (size, Some((x, y)));
    }
    let Some(first) = screens.first() else { return (size, None) };
    let within = |value: i32, start: i32, room: f32, own: f32| {
        let end = (start as f32 + (room - own).max(0.0)) as i32;
        value.clamp(start, end.max(start))
    };
    (size, Some((within(x, first.x, first.w, w), within(y, first.y, first.h, h))))
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")))]
#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Screen = Screen { x: 0, y: 0, w: 1920.0, h: 1080.0 };
    const SIDE: Screen = Screen { x: 1920, y: 0, w: 1280.0, h: 1024.0 };

    #[test]
    fn a_window_on_a_screen_stays() {
        assert_eq!(place(Some((800.0, 600.0)), Some((100, 80)), &[MAIN]), (Some((800.0, 600.0)), Some((100, 80))));
        assert_eq!(place(None, Some((2000, 10)), &[MAIN, SIDE]).1, Some((2000, 10)));
    }

    #[test]
    fn a_window_on_a_screen_that_went_comes_back() {
        let (_, at) = place(Some((800.0, 600.0)), Some((2500, 300)), &[MAIN]);
        assert_eq!(at, Some((1120, 300)));
        let (_, at) = place(Some((800.0, 600.0)), Some((-5000, -900)), &[MAIN]);
        assert_eq!(at, Some((0, 0)));
    }

    #[test]
    fn a_window_with_only_a_corner_in_sight_is_pulled_in() {
        assert_eq!(place(Some((800.0, 600.0)), Some((1900, 1070)), &[MAIN]).1, Some((1120, 480)));
    }

    #[test]
    fn a_negative_screen_counts() {
        let left = Screen { x: -1280, y: 0, w: 1280.0, h: 1024.0 };
        assert_eq!(place(Some((800.0, 600.0)), Some((-1000, 100)), &[left, MAIN]).1, Some((-1000, 100)));
    }

    #[test]
    fn sizes_stay_between_the_smallest_and_the_screen() {
        assert_eq!(place(Some((10.0, 10.0)), None, &[MAIN]).0, Some((320.0, 200.0)));
        assert_eq!(place(Some((9000.0, 9000.0)), None, &[MAIN, SIDE]).0, Some((1920.0, 1080.0)));
        assert_eq!(place(Some((9000.0, 9000.0)), None, &[]).0, Some((9000.0, 9000.0)));
        assert_eq!(place(Some((f32::NAN, 500.0)), None, &[MAIN]).0, Some((320.0, 500.0)));
    }

    #[test]
    fn without_screens_the_system_chooses_the_position() {
        assert_eq!(place(Some((800.0, 600.0)), Some((10, 10)), &[]).1, None);
    }
}
