// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app shows on the tvOS home screen. The system gives the extension that draws it
//! little time and memory, and only titled rows of pictures, so it has a small document of its own.

use crate::cards::{first_image, in_progress};
use crate::{Item, Layout, VERSION};

/// The most rows, and the most items of one.
const ROWS: usize = 4;
const ITEMS: usize = 10;

/// How long the system may show the rows before asking again, in seconds.
pub const TOP_SHELF_TTL: i64 = 900;

wire! {
    /// The rows of the tvOS Top Shelf.
    TopShelf {
        /// The version of SDUI.
        version: u32,
        /// The rows.
        sections: Vec<TopShelfSection>,
        /// How long they may be shown before asking again.
        expires_in_sec: i64,
        ;
    }
}

wire! {
    /// One titled row.
    TopShelfSection {
        /// Its title.
        title: String,
        /// Its items.
        items: Vec<TopShelfItem>,
        ;
    }
}

wire! {
    /// One picture that opens the app.
    TopShelfItem {
        /// The item's ID.
        id: String,
        /// Its title.
        title: String,
        /// poster, wide or square.
        shape: String,
        /// The place selecting it opens.
        display_route: String,
        ;
        /// Its picture.
        image: Option<TopShelfImage>,
        /// How far someone is through it, 0 to 1.
        #[serde(serialize_with = "crate::wire::whole")]
        progress: f64,
        /// The place the Play button opens.
        play_route: String,
    }
}

wire! {
    /// A picture and its size in pixels.
    TopShelfImage {
        /// Its address.
        url: String,
        /// Its width.
        width: i64,
        /// Its height.
        height: i64,
        ;
    }
}

/// Makes the Top Shelf of titled rows of items, each picture at the size tvOS shows it: square for
/// music, wide for what is watched in parts, upright for the rest. An item with nowhere to go is
/// left out, and so is a row with nothing in it.
pub fn top_shelf(rows: &[(String, Vec<Item>)], layout: &Layout, ttl: i64) -> TopShelf {
    let scale = if layout.form_factor == "tv" { layout.scale.max(1) } else { 1 };
    let item = |it: &Item| {
        let (shape, kinds, w, h): (_, &[&str], _, _) = match it.kind.as_str() {
            "album" | "track" | "artist" | "podcast" | "audiobook" => ("square", &["square", "poster"], 608, 608),
            "episode" | "video" | "channel" | "recording" => ("wide", &["backdrop", "poster"], 908, 512),
            _ => ("poster", &["poster"], 404, 608),
        };
        let image = first_image(it, kinds).filter(|(_, u)| u.starts_with("/api/")).map(|(_, u)| TopShelfImage {
            url: format!("{u}{}w={}", if u.contains('?') { '&' } else { '?' }, w * scale),
            width: w * scale,
            height: h * scale,
        });
        TopShelfItem {
            id: it.id.clone(),
            title: it.title.clone(),
            shape: shape.into(),
            display_route: it.route.clone(),
            image,
            progress: if in_progress(it.progress) { (it.progress * 1000.0).round() / 1000.0 } else { 0.0 },
            play_route: if it.play_id.is_empty() { String::new() } else { format!("/watch/{}", it.play_id) },
        }
    };
    let row = |(title, items): &(String, Vec<Item>)| TopShelfSection {
        title: title.clone(),
        items: items.iter().filter(|i| i.route.starts_with('/')).take(ITEMS).map(item).collect(),
    };
    let sections = rows.iter().map(row).filter(|s| !s.items.is_empty()).take(ROWS).collect();
    TopShelf { version: VERSION, sections, expires_in_sec: ttl }
}
