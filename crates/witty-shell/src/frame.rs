//! A window whose title bar the app draws: the system's frame is taken away (a Mac keeps its three buttons), and the
//! edges still size the window.

use winit::cursor::CursorIcon;
use winit::window::{ResizeDirection, WindowAttributes};

/// How far from an edge a press still pulls it, in points.
const EDGE: f64 = 5.0;

/// The window as it is asked for when the app draws the title bar.
pub(crate) fn framed(attributes: WindowAttributes) -> WindowAttributes {
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::WindowAttributesMacOS;
        let mac = WindowAttributesMacOS::default()
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
        attributes.with_platform_attributes(Box::new(mac))
    }
    #[cfg(not(target_os = "macos"))]
    attributes.with_decorations(false)
}

/// The edge or corner a place of a window pulls, `at` and `size` in points. A Mac's own frame does this itself.
pub(crate) fn edge(at: (f64, f64), size: (f64, f64)) -> Option<ResizeDirection> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let (west, east) = (at.0 < EDGE, at.0 > size.0 - EDGE);
    let (north, south) = (at.1 < EDGE, at.1 > size.1 - EDGE);
    Some(match (north, south, west, east) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (true, _, _, true) => ResizeDirection::NorthEast,
        (_, true, true, _) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::North,
        (_, true, ..) => ResizeDirection::South,
        (_, _, true, _) => ResizeDirection::West,
        (_, _, _, true) => ResizeDirection::East,
        _ => return None,
    })
}

/// The pointer's shape over an edge.
pub(crate) fn pointer(edge: Option<ResizeDirection>) -> CursorIcon {
    match edge {
        Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
        Some(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
        Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::NeswResize,
        Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
        None => CursorIcon::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_pulls_two_edges_and_the_middle_none() {
        if cfg!(target_os = "macos") {
            return;
        }
        assert_eq!(edge((1.0, 1.0), (800.0, 600.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(edge((799.0, 300.0), (800.0, 600.0)), Some(ResizeDirection::East));
        assert_eq!(edge((400.0, 300.0), (800.0, 600.0)), None);
    }
}
