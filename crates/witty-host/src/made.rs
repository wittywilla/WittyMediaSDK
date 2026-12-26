// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The made-up library, people and limits every WittyHost has.

use jiff::Timestamp;
use std::collections::BTreeMap;
use witty_api::host::{
    DiscTitle, Item, ItemCollection, ItemDetail, ItemDetailSource, ItemDisc, ItemDiscFormat, ItemExtraKind, ItemFile, ItemMarkers,
    ItemShow, ItemWatched, Library, MarkerFrom, MarkerSpan,
};
use witty_api::module::{Person, PersonKindsOff};

/// The size of each made-up file, in bytes.
pub const FILE_SIZE: i64 = 64 << 10;

/// The libraries: films, songs, pictures and a shelf, a folder of discs and a library of
/// commercials.
pub fn libraries() -> Vec<Library> {
    let one = |id: &str, name: &str, kind: &str| Library {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        created_at: "2026-01-01T00:00:00Z".parse().unwrap_or_default(),
        ..Default::default()
    };
    [
        ("101", "Movies", "movies"),
        ("102", "Songs", "music"),
        ("103", "Pictures", "photos"),
        ("104", "Shelf", "books"),
        ("105", "Discs", "discs"),
        ("106", "Breaks", "commercials"),
        ("107", "Shows", "shows"),
    ]
    .map(|(id, name, kind)| one(id, name, kind))
    .into()
}

fn file(i: i64, name: &str, path: &str) -> ItemFile {
    let mime = Some("application/octet-stream".into());
    ItemFile {
        index: i,
        name: name.into(),
        path: path.into(),
        size: FILE_SIZE,
        mime,
        modified: Some(modified()),
        folder: Some(String::new()),
    }
}

/// When every made-up file was last changed: the same each time, as files that stay as they are.
pub fn modified() -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_767_225_600).expect("the first of January 2026")
}

/// The folder each made-up library reads from. The host never lets a write folder be one of
/// these, or inside or around one.
pub const LIBRARY_FOLDERS: [(&str, &str); 7] = [
    ("101", "/media/films"),
    ("102", "/media/songs"),
    ("103", "/media/pictures"),
    ("104", "/media/shelf"),
    ("105", "/media/discs"),
    ("106", "/media/breaks"),
    ("107", "/media/shows"),
];

/// The id of the made-up show the episode (item 12) is of.
pub const SHOW: &str = "show-1";

/// The items: three films, a song, a picture, a book, a disc that is a folder (item 7), a
/// commercial (item 8), the readers' comic, paper and novel (items 9 to 11) and a double
/// episode of a show (item 12).
pub fn items() -> Vec<Item> {
    let one = |n: usize, library: &str, kind: &str, title: &str| {
        let name = format!("sample-{n}.bin");
        Item {
            id: n.to_string(),
            library: library.into(),
            kind: kind.into(),
            title: title.into(),
            year: Some(2000 + n as i64),
            files: vec![file(0, &name, &name)],
            updated_at: "2026-12-02T10:00:00Z".parse::<Timestamp>().ok(),
            ..Default::default()
        }
    };
    let mut disc = one(7, "105", "disc", "Sample disc");
    disc.files = vec![
        file(0, "00001.mpls", "BDMV/PLAYLIST/00001.mpls"),
        file(1, "00001.m2ts", "BDMV/STREAM/00001.m2ts"),
        file(2, "index.bdmv", "BDMV/index.bdmv"),
    ];
    vec![
        one(1, "101", "movie", "Sample film one"),
        one(2, "101", "movie", "Sample film two"),
        one(3, "101", "movie", "A much longer sample title, to see how a page copes with one that doesn't fit"),
        one(4, "102", "track", "Sample song"),
        one(5, "103", "photo", "Sample picture"),
        one(6, "104", "book", "Sample book"),
        disc,
        one(8, "106", "commercial", "Sample break"),
    ]
    .into_iter()
    // The readers' books: a comic, a paper and a novel (items 9 to 11).
    .chain(crate::BOOKS.iter().map(|b| {
        let n = b.item.parse().unwrap_or_default();
        let mut i = one(n, "104", "book", b.title);
        let mut f = file(0, b.file, b.file);
        f.size = crate::reader::made_file(b.file).map_or(FILE_SIZE, |d| d.len() as i64);
        i.files = vec![f];
        i
    }))
    .chain([one(12, "107", "episode", "Sample episode")])
    .collect()
}

/// The age ceiling of a made-up person's profile, when it has one: Sam is under 13, Robin under 16.
pub fn ceiling(person: &str) -> Option<i64> {
    match person {
        "2" => Some(12),
        "3" => Some(15),
        _ => None,
    }
}

/// The screen time a person has in a day, in seconds, when it is limited: Robin an hour.
pub fn screen_time(person: &str) -> Option<f64> {
    (person == "3").then_some(3600.0)
}

/// The kinds of play that are turned off for a made-up person's profile: Robin plays no games.
pub fn kinds_off(person: &str) -> Vec<PersonKindsOff> {
    if person == "3" { vec![PersonKindsOff::Game] } else { vec![] }
}

/// Whether a kind of play (game, video, music or read) is turned off for a person's profile.
pub fn kind_off(person: &Person, kind: &str) -> bool {
    person.kinds_off.iter().any(|k| format!("{k:?}").eq_ignore_ascii_case(kind))
}

/// The extras of the made-up items: film one has a trailer (item 8) and a featurette for an older age than its own
/// (item 2). No other title has any.
pub fn extras() -> Vec<(String, String, ItemExtraKind)> {
    [("8", ItemExtraKind::Trailer), ("2", ItemExtraKind::Featurette)].map(|(id, kind)| ("1".into(), id.into(), kind)).into()
}

/// What is known about a made-up item: the youngest age is raised for item 2 and item 3.
pub fn detail(item: &Item) -> ItemDetail {
    let n: i64 = item.id.parse().unwrap_or(0);
    let mut d = ItemDetail { year: item.year, ..Default::default() };
    if n == 0 {
        return d;
    }
    d.sort_title = Some(item.title.trim_start_matches("A ").to_lowercase());
    d.genres = vec![["Drama", "Comedy", "Documentary"][(n % 3) as usize].into()];
    d.collections = vec![collection(n % 2)];
    d.providers = BTreeMap::from([("sample-db".to_owned(), format!("{n}"))]);
    d.source = Some(if item.kind == "disc" { ItemDetailSource::DiscFolder } else { ItemDetailSource::File });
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
            d.overview = Some("Two people share a boat for a summer.".into());
            d.studio = Some("Sample Studio".into());
            d.brand = Some("Sample Brand".into());
            d.aired = Some(format!("{}-01-0{n}", item.year.unwrap_or(2000)));
            d.markers = Some(ItemMarkers {
                intro: Some(MarkerSpan { from: 30.0, to: 75.0 }),
                credits: Some(MarkerFrom { from: d.runtime.unwrap_or(0.0) - 300.0 }),
            });
            d.missing = Some(n == 3);
        }
        "track" => d.runtime = Some(215.0),
        "episode" => d.runtime = Some(2700.0),
        "disc" => {
            d.disc = Some(ItemDisc {
                format: ItemDiscFormat::Bluray,
                main_title: Some(1),
                chapters: Some(12),
                encrypted: false,
                titles: vec![DiscTitle { id: 1, duration: 6000.0 }, DiscTitle { id: 2, duration: 540.0 }],
            });
            d.runtime = Some(6000.0);
        }
        "commercial" => {
            d.runtime = Some(30.0);
            d.network = Some("Sample Network".into());
        }
        _ => {}
    }
    if item.kind == "episode" {
        (d.season, d.episode, d.episode_end, d.special) = (Some(1), Some(3), Some(4), Some(false));
        d.show = Some(ItemShow {
            id: SHOW.into(),
            title: "Sample show".into(),
            sort_title: Some("sample show".into()),
            network: Some("Sample Network".into()),
            genres: vec!["Drama".into()],
            rating: Some("TV-14".into()),
            collections: vec![collection(1)],
            providers: BTreeMap::from([("sample-db".to_owned(), "show-1".to_owned())]),
        });
    }
    d
}

fn collection(n: i64) -> ItemCollection {
    ItemCollection { id: format!("collection-{n}"), name: format!("Sample collection {n}") }
}

/// Whether a person's profile is limited: it has an age ceiling, or a kind of media or channel switched off. A
/// module's parental features that are off count too, which the host adds.
pub fn limited(person: &Person) -> bool {
    person.max_age.is_some() || !person.kinds_off.is_empty() || !person.channels_off.is_empty()
}

/// Whether a module's parental feature is off for a person: Sam has the first one the module
/// declares off, Robin and the kid of `witty test` (1003) have all of them off, and the administrator none.
pub fn parental_off(person: &str, position: usize) -> bool {
    match person {
        "2" => position == 0,
        "3" | "1003" => true,
        _ => false,
    }
}

/// What a made-up person has watched: Sam finished item 1 and is partway into item 2.
pub fn watched(person: &str, item: &str) -> ItemWatched {
    let one = |done, position, at| ItemWatched { person: person.to_owned(), done, position, at };
    let at = "2026-12-01T20:00:00Z".parse::<Timestamp>().ok();
    match (person, item) {
        ("2", "1") => one(true, None, at),
        ("2", "2") => one(false, Some(1200.0), at),
        _ => one(false, None, None),
    }
}

/// The youngest age a rating is for, in the systems the host knows: us-tv (TV-Y 0, TV-Y7 7, TV-G 0,
/// TV-PG 10, TV-14 14, TV-MA 17), mpaa (G 0, PG 10, PG-13 13, R 17, NC-17 18) and age (a number of
/// years). Case doesn't matter. Nothing for a system or value it doesn't know.
pub fn rating_age(system: &str, value: &str) -> Option<i64> {
    let value = value.trim().to_ascii_uppercase();
    let table: &[(&str, i64)] = match system.trim().to_ascii_lowercase().as_str() {
        "us-tv" => &[("TV-Y", 0), ("TV-Y7", 7), ("TV-G", 0), ("TV-PG", 10), ("TV-14", 14), ("TV-MA", 17)],
        "mpaa" => &[("G", 0), ("PG", 10), ("PG-13", 13), ("R", 17), ("NC-17", 18)],
        "age" => return value.parse::<u16>().ok().filter(|_| value.bytes().all(|b| b.is_ascii_digit())).map(i64::from),
        _ => return None,
    };
    table.iter().find(|(v, _)| *v == value).map(|(_, age)| *age)
}
