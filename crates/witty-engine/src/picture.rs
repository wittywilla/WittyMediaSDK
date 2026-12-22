// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pictures of a module a store shows: its icon and its screenshots.

use imagesize::ImageType;
use std::path::Path;
use witty_diag::{Diagnostic, pointer};
use witty_hostkit::catalog::SVG;
use witty_manifest::{FILE, Manifest};

/// The most an icon may be, in bytes.
pub const LARGEST_ICON: usize = 1 << 20;
/// The most a screenshot may be, in bytes.
pub const LARGEST_SCREENSHOT: usize = 4 << 20;
/// The most pixels of a side.
const LONGEST_SIDE: u32 = 8192;

/// What a picture is, by what is in its file and not by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Look {
    /// Its media type.
    pub media: &'static str,
    /// The ending its file gets.
    pub ending: &'static str,
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
}

/// Reads what an icon or a screenshot is, or why a store can't show it.
pub(crate) fn look(bytes: &[u8], icon: bool) -> Result<Look, String> {
    let most = if icon { LARGEST_ICON } else { LARGEST_SCREENSHOT };
    if bytes.len() > most {
        return Err(format!("it is {} bytes, and may be {most}", bytes.len()));
    }
    let (media, ending) = match imagesize::image_type(bytes) {
        Ok(ImageType::Png) => ("image/png", "png"),
        Ok(ImageType::Jpeg) if !icon => ("image/jpeg", "jpg"),
        Ok(ImageType::Webp) if !icon => ("image/webp", "webp"),
        _ if icon => (SVG, "svg"),
        _ => return Err("it isn't a PNG, JPEG or WebP".into()),
    };
    let (width, height) = if media == SVG {
        svg(bytes)?
    } else {
        let s = imagesize::blob_size(bytes).map_err(|e| format!("its size can't be read: {e}"))?;
        (s.width as f64, s.height as f64)
    };
    let side = |n: f64| (n.is_finite() && n > 0.0 && n.ceil() <= f64::from(LONGEST_SIDE)).then_some(n.ceil() as u32);
    match (side(width), side(height)) {
        (Some(width), Some(height)) => Ok(Look { media, ending, width, height }),
        _ => Err(format!("it is {width} by {height}, and each side may be 1 to {LONGEST_SIDE} pixels")),
    }
}

/// The size an SVG says it has: its width and height, else those of its viewBox.
fn svg(bytes: &[u8]) -> Result<(f64, f64), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it isn't an SVG or a PNG")?;
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("it isn't a PNG, and not an SVG that can be read: {e}"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("it isn't an SVG or a PNG".into());
    }
    let side = |name| root.attribute(name).and_then(|v| v.trim().trim_end_matches("px").parse::<f64>().ok());
    let seen = root.attribute("viewBox").map(|v| v.split([' ', ',', '\n', '\t']).filter(|p| !p.is_empty()).map(str::parse).collect());
    match (side("width").zip(side("height")), seen) {
        (Some(size), _) => Ok(size),
        (None, Some(Ok::<Vec<f64>, _>(b))) if b.len() == 4 => Ok((b[2], b[3])),
        _ => Err("it says no width and height, and has no viewBox".into()),
    }
}

/// The icon and the screenshots of a module that no store could show (WM1086).
pub(crate) fn check(dir: &Path, m: &Manifest) -> Vec<Diagnostic> {
    let page = crate::explain("WM1086").expect("witty-manifest has it");
    let icon = Some((&m.icon, "/icon".to_owned(), true)).filter(|i| !i.0.is_empty());
    let shots = m.screenshots.iter().enumerate().map(|(i, s)| (s, pointer!["screenshots", i], false));
    let wrong = |(name, at, icon): (&String, String, bool)| {
        // A file that isn't there is said by the check of the manifest.
        let why = look(&std::fs::read(dir.join(name)).ok()?, icon).err()?;
        Some(Diagnostic::new(page, format!("{name}: {why}")).at(FILE, at))
    };
    icon.into_iter().chain(shots).filter_map(wrong).collect()
}

/// The start of a PNG of a size: enough to say what it is.
#[cfg(test)]
pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend(width.to_be_bytes());
    b.extend(height.to_be_bytes());
    b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_known_by_what_is_in_it() {
        let size = |b: &[u8], icon| look(b, icon).map(|l| (l.media, l.width, l.height));
        assert_eq!(size(&png(1280, 720), false), Ok(("image/png", 1280, 720)));
        assert_eq!(size(&png(64, 64), true), Ok(("image/png", 64, 64)));
        let jpeg =
            b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\xff\xc0\0\x11\x08\0\x1e\0\x28\x03\x01\x22\0\x02\x11\x01\x03\x11\x01";
        assert_eq!(size(jpeg, false), Ok(("image/jpeg", 40, 30)));
        // A lossless WebP: 14 bits of width less one, then of height less one.
        let mut webp = b"RIFF\x20\0\0\0WEBPVP8L\x14\0\0\0\x2f".to_vec();
        webp.extend((39u32 | 29 << 14).to_le_bytes());
        webp.extend([0; 16]);
        assert_eq!(size(&webp, false), Ok(("image/webp", 40, 30)));
        for (svg, want) in [
            (r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="32.5px"/>"#, (24, 33)),
            (r#"<?xml version="1.0"?><!-- hi --><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48, 40"/>"#, (48, 40)),
            (r#"<svg xmlns="http://www.w3.org/2000/svg" width="100%" height="100%" viewBox="0 0 16 16"/>"#, (16, 16)),
        ] {
            assert_eq!(size(svg.as_bytes(), true), Ok((SVG, want.0, want.1)), "{svg}");
            assert!(size(svg.as_bytes(), false).is_err(), "a screenshot is no SVG");
        }
        assert!(size(jpeg, true).is_err() && size(&webp, true).is_err(), "an icon is an SVG or PNG");
        for bad in
            [&b""[..], b"GIF89a\x01\0\x01\0", b"<html/>", b"<svg/>", b"<svg viewBox='0 0 1'/>", b"<svg width='0' height='4'/>", b"\xff\xfe"]
        {
            assert!(size(bad, true).is_err() && size(bad, false).is_err(), "{bad:?}");
        }
        assert!(size(&png(0, 10), false).is_err() && size(&png(9000, 10), false).is_err() && size(&png(4, 4)[..18], false).is_err());
        let mut big = png(4, 4);
        big.resize(LARGEST_ICON + 1, 0);
        assert!(size(&big, true).is_err() && size(&big, false).is_ok());
        big.resize(LARGEST_SCREENSHOT + 1, 0);
        assert!(size(&big, false).is_err());
    }
}
