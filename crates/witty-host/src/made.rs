// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The made-up library, people and limits every WittyHost has.

use jiff::Timestamp;
use witty_api::host::{Item, ItemDetail, ItemDisc, ItemDiscFormat, ItemFile, ItemMarkers, ItemWatched, Library, MarkerFrom, MarkerSpan};

/// The size of each made-up file, in bytes.
pub const FILE_SIZE: i64 = 64 << 10;

/// The libraries: films, songs, pictures and a shelf, a folder of discs and a library of
/// commercials.
pub fn libraries() -> Vec<Library> {
    let one = |id: &str, name: &str, kind: &str| Library { id: id.into(), name: name.into(), kind: kind.into() };
    [
        ("films", "Films", "movies"),
        ("songs", "Songs", "music"),
        ("pictures", "Pictures", "photos"),
        ("shelf", "Shelf", "books"),
        ("discs", "Discs", "discs"),
        ("breaks", "Breaks", "commercials"),
    ]
    .map(|(id, name, kind)| one(id, name, kind))
    .into()
}

fn file(i: i64, name: &str, path: &str) -> ItemFile {
    ItemFile { index: i, name: name.into(), path: path.into(), size: FILE_SIZE, mime: Some("application/octet-stream".into()) }
}

/// The items: three films, a song, a picture, a book, a disc that is a folder (item-7), a
/// commercial (item-8), and the readers' comic, paper and novel (item-9 to item-11).
pub fn items() -> Vec<Item> {
    let one = |n: usize, library: &str, kind: &str, title: &str| {
        let name = format!("sample-{n}.bin");
        Item {
            id: format!("item-{n}"),
            library: library.into(),
            kind: kind.into(),
            title: title.into(),
            year: Some(2000 + n as i64),
            files: vec![file(0, &name, &name)],
            ..Default::default()
        }
    };
    let mut disc = one(7, "discs", "disc", "Sample disc");
    disc.files = vec![
        file(0, "00001.mpls", "BDMV/PLAYLIST/00001.mpls"),
        file(1, "00001.m2ts", "BDMV/STREAM/00001.m2ts"),
        file(2, "index.bdmv", "BDMV/index.bdmv"),
    ];
    vec![
        one(1, "films", "movie", "Sample film one"),
        one(2, "films", "movie", "Sample film two"),
        one(3, "films", "movie", "A much longer sample title, to see how a page copes with one that doesn't fit"),
        one(4, "songs", "track", "Sample song"),
        one(5, "pictures", "photo", "Sample picture"),
        one(6, "shelf", "book", "Sample book"),
        disc,
        one(8, "breaks", "commercial", "Sample break"),
    ]
    .into_iter()
    // The readers' books: a comic, a paper and a novel (item-9 to item-11).
    .chain(crate::BOOKS.iter().map(|b| {
        let n = b.item.trim_start_matches("item-").parse().unwrap_or_default();
        let mut i = one(n, "shelf", "book", b.title);
        i.files = vec![file(0, b.file, b.file)];
        i
    }))
    .collect()
}

/// The age ceiling of a person's profile, when it has one: Sam is under 13, Robin under 16.
pub fn ceiling(person: i64) -> Option<i64> {
    match person {
        2 => Some(12),
        3 => Some(15),
        _ => None,
    }
}

/// The screen time a person has in a day, in seconds, when it is limited: Robin an hour.
pub fn screen_time(person: i64) -> Option<f64> {
    (person == 3).then_some(3600.0)
}

/// The kinds of play that are turned off for a person's profile: Robin plays no games.
pub fn kind_off(person: i64, kind: &str) -> bool {
    person == 3 && kind == "game"
}

/// What is known about a made-up item: the youngest age is raised for item-2 and item-3.
pub fn detail(item: &Item) -> ItemDetail {
    let n: i64 = item.id.strip_prefix("item-").and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut d = ItemDetail { year: item.year, ..Default::default() };
    if n == 0 {
        return d;
    }
    d.sort_title = Some(item.title.trim_start_matches("A ").to_lowercase());
    d.genres = vec![["Drama", "Comedy", "Documentary"][(n % 3) as usize].into()];
    d.collections = vec![format!("collection-{}", n % 2)];
    d.min_age = Some(match n {
        2 => 12,
        3 => 16,
        _ => 0,
    });
    d.certificate = Some(
        match n {
            2 => "PG-13",
            3 => "R",
            _ => "G",
        }
        .to_owned(),
    );
    d.score = Some(5.0 + n as f64 / 2.0);
    match item.kind.as_str() {
        "movie" => {
            d.runtime = Some(5400.0 + n as f64 * 60.0);
            d.studio = Some("Sample Studio".into());
            d.aired = Some(format!("{}-01-0{n}", item.year.unwrap_or(2000)));
            d.markers = Some(ItemMarkers {
                intro: Some(MarkerSpan { from: 30.0, to: 75.0 }),
                credits: Some(MarkerFrom { from: d.runtime.unwrap_or(0.0) - 300.0 }),
            });
            d.missing = Some(n == 3);
        }
        "track" => d.runtime = Some(215.0),
        "disc" => {
            d.disc = Some(ItemDisc { format: ItemDiscFormat::Bluray, main_title: Some(1), chapters: Some(12) });
            d.runtime = Some(6000.0);
        }
        "commercial" => {
            d.runtime = Some(30.0);
            d.network = Some("Sample Network".into());
        }
        _ => {}
    }
    if n == 2 {
        (d.show, d.season, d.episode, d.special) = (Some("item-show".into()), Some(1), Some(2), Some(false));
    }
    d
}

/// What a made-up person has watched: Sam finished item-1 and is partway into item-2.
pub fn watched(person: i64, item: &str) -> ItemWatched {
    let at = "2026-12-01T20:00:00Z".parse::<Timestamp>().ok();
    match (person, item) {
        (2, "item-1") => ItemWatched { done: true, position: None, at },
        (2, "item-2") => ItemWatched { done: false, position: Some(1200.0), at },
        _ => ItemWatched { done: false, position: None, at: None },
    }
}
