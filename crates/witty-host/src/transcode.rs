// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `transcode`: checking what a module asks for, and the made-up sessions that answer it. The real
//! server does the media work; this host only checks the request and answers with a playlist of a
//! few tiny fixed segments, enough to try the shape, the limits and the ending of sessions.

use crate::host::State;
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use witty_api::{
    Problem,
    host::{
        DiscMedia, PlayoutEntry, RouteSource, Slate, SlateNext, TranscodeLimits, TranscodeOutputFormat, TranscodeRequest,
        TranscodeRequestHdr, TranscodeRequestProfile as Profile,
    },
};
use witty_doc::Op;
use witty_hostkit::token::Claims;
use witty_manifest::Manifest;

/// How long a session lives when nobody asks for a segment of it.
pub const IDLE: Duration = Duration::from_secs(60);

/// The most entries of a playout list.
pub const MOST_PLAYOUT: usize = 2000;

/// The most byte ranges of a disc stream.
pub const MOST_RANGES: usize = 65_536;

/// The longest window of a live stream, in seconds.
pub const MOST_WINDOW: f64 = 21_600.0;

/// The most characters of a slate's text, and of the title of what comes next.
pub const MOST_TEXT: usize = 200;

/// The longest a slate may be shown, in seconds.
pub const MOST_SLATE: f64 = 3600.0;

/// A session that is running.
#[derive(Debug, Clone)]
pub struct Stream {
    /// When something last asked for its playlist or a segment.
    pub last: Instant,
    /// A live window: the playlist never ends.
    pub live: bool,
    /// The disc titles the session plays, as asked: the request's, then each playout entry's that
    /// has one.
    pub titles: Vec<i64>,
    /// It makes an HLS playlist and segments (and not an audio file to the stream).
    pub hls: bool,
    /// The limits it has: the request's, then what changeTranscode set.
    pub limits: Limits,
    /// The route of a shared feature's provider it reads, when its source is a `feature`. It goes
    /// with the session.
    pub feature: Option<FeatureRead>,
    /// Where it stops, in seconds after its start: the request's `length`. The playlist ends there.
    pub length: Option<f64>,
    /// The video stream is copied: the request asked for it (`copyVideo`), and nothing in it needs
    /// another picture. witty-host encodes nothing, so it only keeps it for a test to see.
    pub copy_video: bool,
    /// The entries of the playout whose credits are squeezed to announce what is next.
    pub squeezes: Vec<Squeezed>,
    /// What was asked for high dynamic range.
    pub hdr: Option<TranscodeRequestHdr>,
    /// Whether it has a second sound, and a second picture.
    pub seconds: (bool, bool),
    /// Its first segment was made at once (`warm`).
    pub warm: bool,
    /// Something asked for its playlist or a segment, so a warm one is played now.
    pub asked: bool,
    /// The route of the module that has the media's bytes, when `media` came with `route`.
    pub source: Option<RouteBytes>,
}

/// A route of the module whose bytes a session reads in ranges, as it was at the first read. It has to
/// stay so.
#[derive(Debug, Clone, PartialEq)]
pub struct RouteBytes {
    /// The route.
    pub route: RouteSource,
    /// How many bytes it has.
    pub length: u64,
    /// Its ETag, a strong one.
    pub etag: String,
}

/// The media a request reads: the first's, and those of a second sound and a second picture.
pub fn medias(b: &TranscodeRequest) -> impl Iterator<Item = (&'static str, &DiscMedia)> {
    let first = b.media.iter().map(|m| ("media", m));
    let sound = b.second_audio.iter().filter_map(|a| a.media.as_ref()).map(|m| ("secondAudio.media", m));
    let picture = b.second_video.iter().filter_map(|v| v.media.as_ref()).map(|m| ("secondVideo.media", m));
    first.chain(sound).chain(picture)
}

/// Checks that the extents of a request lie within the bytes of the route it reads them from.
pub fn within(b: &TranscodeRequest, length: u64) -> Result<(), Problem> {
    for (what, m) in medias(b) {
        for (n, e) in m.extents.iter().enumerate() {
            let past = |&[_, offset, size]: &[i64; 3]| {
                offset >= 0 && offset.checked_add(size).and_then(|end| u64::try_from(end).ok()).is_none_or(|end| end > length)
            };
            if <&[i64; 3]>::try_from(e.as_slice()).is_ok_and(|e| past(e)) {
                return Err(mismatch(format!("{what}.extents[{n}] reaches past the end of the route ({length} bytes)")));
            }
        }
    }
    Ok(())
}

/// The path and query of a route a request reads, with its values filled in. A value is one part of the
/// path, so none leads to another route.
pub fn route_address(op: &Op, r: &RouteSource) -> Result<String, Problem> {
    let mut path = op.path.clone();
    for (k, v) in &r.path {
        if v.is_empty() || v == "." || v == ".." {
            return Err(mismatch(format!("route.path.{k} is one part of a path")));
        }
        path = path.replace(&format!("{{{k}}}"), &witty_api::rt::escape(v));
    }
    for (n, (k, v)) in r.query.iter().enumerate() {
        path += &format!("{}{}={}", if n == 0 { '?' } else { '&' }, witty_api::rt::escape(k), witty_api::rt::escape(v));
    }
    Ok(path)
}

/// An entry of a playout list whose picture shrinks over the credits (`PlayoutEntry.squeeze`).
#[derive(Debug, Clone, PartialEq)]
pub struct Squeezed {
    /// Which entry, from 0.
    pub entry: usize,
    /// Seconds into the item where it begins. It lasts until the entry ends.
    pub from: f64,
    /// What it announces.
    pub next: SlateNext,
}

/// Why the video can't be copied, when the request needs another picture than the source's.
pub fn not_copied(b: &TranscodeRequest) -> Option<&'static str> {
    if b.max_height.is_some() {
        Some("maxHeight may ask for a smaller picture")
    } else if b.deinterlace == Some(true) {
        Some("deinterlacing changes the picture")
    } else if b.subtitle.is_some() {
        Some("the subtitles are burned into the picture")
    } else if b.angle.is_some_and(|a| a > 1) {
        Some("the angle can't be cut out of the stream without making it anew")
    } else if b.hdr == Some(TranscodeRequestHdr::Normal) {
        Some("mapping to the normal range changes the picture")
    } else if b.second_video.is_some() {
        Some("a second picture is drawn over it")
    } else if b.playout.iter().any(|e| e.slate.is_some() || e.squeeze.is_some()) {
        Some("the playout has pictures the host draws")
    } else {
        None
    }
}

/// Where the squeezes of a playout list are: from an entry's credits to its end. An entry whose
/// credits aren't known, or aren't before its end, has none.
fn squeezes(s: &State, list: &[PlayoutEntry]) -> Vec<Squeezed> {
    let one = |(entry, e): (usize, &PlayoutEntry)| {
        let next = e.squeeze.as_ref()?.next.clone();
        let detail = s.detail(s.item(e.item.as_ref()?)?);
        let credits = detail.markers?.credits?.from;
        let from = credits.max(e.from.unwrap_or(0.0));
        let end = e.to.or(detail.runtime);
        end.is_none_or(|end| from < end).then_some(Squeezed { entry, from, next })
    };
    list.iter().enumerate().filter_map(one).collect()
}

/// What a session reads from a feature provider's route: the feature, the route's path and the
/// bytes the route gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureRead {
    /// The feature's name.
    pub feature: String,
    /// The route's path.
    pub route: String,
    /// What the route gives.
    pub bytes: Vec<u8>,
}

/// The most characters of a feature source's route.
pub const MOST_FEATURE_ROUTE: usize = 512;

/// Whether this is a feature name: two to four words of lowercase letters and digits, the first
/// letter first, joined with dots.
fn feature_name(name: &str) -> bool {
    let words: Vec<&str> = name.split('.').collect();
    (2..=4).contains(&words.len())
        && words
            .iter()
            .all(|w| w.starts_with(|c: char| c.is_ascii_lowercase()) && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
}

/// Checks a feature source's route: it starts with `/`, is at most 512 characters, and has no query
/// and no `..` segment (written plainly or percent-encoded).
fn feature_route(route: &str) -> Result<(), Problem> {
    let bad = !route.starts_with('/')
        || route.len() > MOST_FEATURE_ROUTE
        || route.contains(['?', '#', '\\', '\0'])
        || route.chars().any(char::is_control)
        || route
            .split('/')
            .any(|c| c == ".." || c.eq_ignore_ascii_case("%2e%2e") || c.eq_ignore_ascii_case(".%2e") || c.eq_ignore_ascii_case("%2e."));
    if bad {
        return Err(mismatch("feature.route starts with / and is at most 512 characters, with no query and no .. segment"));
    }
    Ok(())
}

/// The limits of a running session, which changeTranscode moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    /// The tallest picture, in pixels.
    pub max_height: Option<i64>,
    /// The most video bitrate, in kilobits a second.
    pub max_kbps: Option<i64>,
}

/// The tallest picture changeTranscode may ask for, and the shortest.
pub const HEIGHTS: std::ops::RangeInclusive<i64> = 144..=4320;

/// The most video bitrate changeTranscode may ask for, and the least, in kilobits a second.
pub const KBPS: std::ops::RangeInclusive<i64> = 100..=200_000;

/// How many segments a session's playlist has.
pub const SEGMENTS: usize = 3;

/// What a request comes to.
#[derive(Debug, PartialEq)]
pub enum Made {
    /// A session, with a playlist.
    Session {
        /// Whether it is live.
        live: bool,
        /// The disc titles it plays.
        titles: Vec<i64>,
        /// Whether it is an HLS playlist.
        hls: bool,
        /// Where it stops, in seconds after its start.
        length: Option<f64>,
        /// Whether the video stream is copied, when the request asked for it.
        copy_video: Option<bool>,
        /// The entries whose credits are squeezed.
        squeezes: Vec<Squeezed>,
        /// Whether a second sound and a second picture were asked for.
        seconds: (bool, bool),
    },
    /// One picture.
    Still,
    /// A file written into the data folder: its relative path.
    Data(String),
    /// A recording of a stream, the codecs copied: what the module asked for (data:… or folder:…),
    /// and the file it goes to.
    Recording {
        to: String,
        file: PathBuf,
        /// It goes on at the end of the file that is there.
        append: bool,
    },
}

fn outside(what: &str) -> Problem {
    Problem::new(400, "WM4010", "A path leaves its folder", format!("{what} must be a relative path that stays inside the folder"))
        .fix("Use a path such as BDMV/PLAYLIST/00001.mpls: no leading slash, no drive, no backslash and no .. in it.")
}

/// Checks a relative path: it names something inside the folder it is relative to.
pub fn relative<'a>(path: &'a str, what: &str) -> Result<&'a str, Problem> {
    let bad = path.is_empty()
        || path.len() > 1024
        || path.starts_with('/')
        || path.contains(['\\', '\0', ':'])
        || path.split('/').any(|c| c.is_empty() || c == "." || c == "..");
    if bad { Err(outside(what)) } else { Ok(path) }
}

fn mismatch(why: impl Into<String>) -> Problem {
    Problem::mismatch(why)
}

fn gone(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

/// Where an address leads, as far as a module's permission goes.
fn reach(url: &str, m: &Manifest, c: &Claims) -> Result<(), Problem> {
    let refuse = |why: String| {
        Problem::new(403, "WM4011", "The host won't take in that stream", why)
            .fix("Ask for network with the stream's host in hosts, or network.listen.lan for one on this network.")
    };
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://"));
    let rest = rest.ok_or_else(|| mismatch("stream.url must be an http or https address"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(refuse("an address with a name and password in it".into()));
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => {
            authority.rsplit_once(':').map_or(authority, |(h, port)| if port.chars().all(|c| c.is_ascii_digit()) { h } else { authority })
        }
    }
    .to_lowercase();
    if host.is_empty() {
        return Err(mismatch("stream.url has no host"));
    }
    let has = |cap: &str| c.capabilities.iter().any(|x| x == cap);
    let network = m.permission("network").filter(|_| has("network"));
    let any = network.is_some_and(|p| p.any);
    let local = host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.parse::<IpAddr>().is_ok_and(|ip| match ip.to_canonical() {
            IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified(),
            IpAddr::V6(a) => a.is_loopback() || a.is_unspecified() || a.is_unique_local() || a.is_unicast_link_local(),
        });
    if local {
        return if has("network.listen.lan") || any { Ok(()) } else { Err(refuse(format!("{host} is on this computer or its network"))) };
    }
    let listed = network.is_some_and(|p| {
        p.hosts.iter().any(|h| match h.strip_prefix("*.") {
            Some(end) => host.strip_suffix(end).is_some_and(|x| x.len() > 1 && x.ends_with('.')),
            None => *h == host,
        })
    });
    // With network.internet any name is fine (it is held to public addresses when it is connected to), and
    // so is a public address.
    let internet = has("network.internet") && host.parse::<IpAddr>().ok().is_none_or(witty_hostkit::egress::is_internet);
    if any || listed || internet { Ok(()) } else { Err(refuse(format!("{host} isn't one of the hosts the module may reach"))) }
}

/// Checks one item file named by its index (a number) or its relative path (text).
fn item_file(s: &State, item: &str, which: &serde_json::Value) -> Result<(), Problem> {
    let i = s.item(item).ok_or_else(|| gone("item", item))?;
    match which {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::Number(n) => {
            let at = n.as_i64().ok_or_else(|| mismatch("file must be a whole number or a path"))?;
            i.files.iter().any(|f| f.index == at).then_some(()).ok_or_else(|| gone("file", &at.to_string()))
        }
        serde_json::Value::String(p) => {
            relative(p, "file")?;
            i.files.iter().any(|f| f.path == *p).then_some(()).ok_or_else(|| gone("file", p))
        }
        _ => Err(mismatch("file must be a whole number or a path")),
    }
}

/// Checks the title of a disc item: it needs disc detail, and the title is the id of one of the
/// disc's (`disc.titles[].id`, the module's stable title id), never a position in the list.
fn disc_title(s: &State, item: &str, title: i64, what: &str) -> Result<(), Problem> {
    if title < 0 {
        return Err(mismatch(format!("{what} is a title id, 0 or more")));
    }
    let i = s.item(item).ok_or_else(|| gone("item", item))?;
    let Some(disc) = s.detail(i).disc else {
        return Err(mismatch(format!("{what}: the item {item:?} has no disc detail, so it has no titles")));
    };
    if disc.titles.iter().any(|t| t.id == title) {
        Ok(())
    } else {
        Err(mismatch(format!("{what}: the disc {item:?} has no title {title}")))
    }
}

/// Checks the ranges of a disc a request reads: the first's, and those of a second sound or picture, which
/// are held to the same item's files in the same way.
fn disc(s: &State, b: &TranscodeRequest) -> Result<(), Problem> {
    let (Some(m), Some(item)) = (&b.media, &b.item) else { return Err(mismatch("media needs item")) };
    // The first is there, so the rest are looked at too.
    let _ = m;
    medias(b).try_for_each(|(what, m)| ranges(s, item, m, what, b.route.is_some()))
}

/// Checks a second sound and a second picture, but for the ranges they read, and whether this host
/// does what is asked of the picture.
fn seconds(s: &State, b: &TranscodeRequest) -> Result<(), Problem> {
    let not_offered = |what: &str| {
        Err(Problem::new(501, "WM4061", "This host doesn't offer that", format!("this host can't do {what}"))
            .fix("Ask again without it, and tell the person what is missing."))
    };
    if b.second_audio.is_some() || b.second_video.is_some() {
        if b.media.is_none() || b.still == Some(true) {
            return Err(mismatch("secondAudio and secondVideo go with media, and not with still"));
        }
        let late = |at: Option<f64>| at.is_some_and(|t| t < 0.0 || !t.is_finite());
        if b.second_audio.as_ref().is_some_and(|a| a.audio < 1 || late(a.at) || a.gain.is_some_and(|g| !(-60.0..=12.0).contains(&g))) {
            return Err(mismatch("secondAudio.audio is 1 or more, at 0 or more, and gain -60 to 12"));
        }
        if let Some(v) = &b.second_video {
            let within = |n: f64| (0.0..=1.0).contains(&n);
            // Three thirds may come to a hair more than 1.
            let fits = |x: f64, y: f64, w: f64| within(x) && within(y) && within(w) && w > 0.0 && x + w <= 1.0 + 1e-9;
            if v.video < 1 || late(v.at) || !fits(v.x, v.y, v.width) {
                return Err(mismatch("secondVideo.video is 1 or more, at 0 or more, and x, y and width lie within the first picture"));
            }
            let moves = &v.moves;
            if moves.len() > 500
                || moves.iter().any(|m| late(Some(m.at)) || !fits(m.x, m.y, m.width))
                || !moves.is_sorted_by(|a, b| a.at < b.at)
            {
                return Err(mismatch("secondVideo.moves are at most 500, each at a later time and within the first picture"));
            }
            if v.see_through.is_some_and(|s| !(0..=255).contains(&s)) {
                return Err(mismatch("secondVideo.seeThrough is 0 to 255"));
            }
            if matches!(b.profile, Profile::AudioHls | Profile::AudioFile) {
                return Err(mismatch("secondVideo needs a profile with a picture"));
            }
        }
    }
    match () {
        () if !s.plain => Ok(()),
        () if b.second_audio.is_some() => not_offered("secondAudio"),
        () if b.second_video.is_some() => not_offered("secondVideo"),
        () if b.hdr == Some(TranscodeRequestHdr::Normal) => not_offered("hdr normal"),
        () => Ok(()),
    }
}

fn ranges(s: &State, item: &str, m: &DiscMedia, what: &str, routed: bool) -> Result<(), Problem> {
    let i = s.item(item).ok_or_else(|| gone("item", item))?;
    if m.extents.len() > MOST_RANGES {
        return Err(mismatch(format!("{what}.extents has more than {MOST_RANGES} ranges")));
    }
    if !m.container.as_deref().is_none_or(|c| ["", "mpeg", "mpegts"].contains(&c))
        || !m.r#type.as_deref().is_none_or(|t| ["", "clip", "none"].contains(&t))
    {
        return Err(mismatch(format!("{what}.container is mpeg or mpegts, and {what}.type clip or none")));
    }
    if !m.aspect.as_deref().is_none_or(|a| ["", "4:3", "16:9"].contains(&a)) {
        return Err(mismatch(format!("{what}.aspect is 4:3 or 16:9")));
    }
    if routed && !m.files.is_empty() {
        return Err(mismatch(format!("{what}.files is empty when the bytes come from a route")));
    }
    for f in &m.files {
        relative(f, &format!("{what}.files"))?;
        if !i.files.iter().any(|x| x.path == *f) {
            return Err(gone("file in the item", f));
        }
    }
    for (n, e) in m.extents.iter().enumerate() {
        let &[file, offset, length] = e.as_slice() else { return Err(mismatch(format!("{what}.extents[{n}] is [file, offset, length]"))) };
        if length < 0 || offset < -1 {
            return Err(mismatch(format!("{what}.extents[{n}] has a negative length or offset (-1 is a range the disc doesn't record)")));
        }
        if routed {
            // How long the route's bytes are is known once it is asked.
            if file != 0 {
                return Err(mismatch(format!("{what}.extents[{n}] is [0, offset, length] when the bytes come from a route")));
            }
            continue;
        }
        let name = usize::try_from(file)
            .ok()
            .and_then(|f| m.files.get(f))
            .ok_or_else(|| mismatch(format!("{what}.extents[{n}] names a file that {what}.files doesn't have")))?;
        let size = i.files.iter().find(|x| x.path == *name).map_or(0, |x| x.size);
        // An offset of -1 is zeros the disc doesn't record: it isn't read from the file.
        if offset >= 0 && offset.checked_add(length).is_none_or(|end| end > size) {
            return Err(mismatch(format!("{what}.extents[{n}] reaches past the end of {name} ({size} bytes)")));
        }
    }
    Ok(())
}

/// Checks a picture of a slate: a file of the data folder.
fn picture(data: &Path, what: &str, image: &str) -> Result<(), Problem> {
    relative(image, what)?;
    if data.join(image).is_file() { Ok(()) } else { Err(gone("picture in the data folder", image)) }
}

/// Checks a picture of a slate by its id: one the host keeps, as getPicture finds it.
fn picture_id(s: &State, id: &str) -> Result<(), Problem> {
    s.picture(id).map(drop).ok_or_else(|| gone("picture", id))
}

/// Checks what a slate shows: text, a picture or both, and what comes next.
fn slate(s: &State, data: &Path, at: &dyn Fn(&str) -> Problem, slate: &Slate) -> Result<(), Problem> {
    let text = slate.text.as_deref().filter(|t| !t.trim().is_empty());
    if text.is_none() && slate.image.is_none() && slate.picture.is_none() {
        return Err(at("has a slate with neither text nor picture"));
    }
    if slate.text.as_deref().is_some_and(|t| t.chars().count() > MOST_TEXT) {
        return Err(at(&format!("has slate text of more than {MOST_TEXT} characters")));
    }
    if let Some(image) = &slate.image {
        picture(data, "slate.image", image)?;
    }
    if let Some(id) = &slate.picture {
        picture_id(s, id)?;
    }
    if let Some(next) = &slate.next {
        whats_next(s, data, at, "slate.next", next)?;
    }
    Ok(())
}

/// Checks what a slate or a squeeze says comes next: its title, and the pictures it has.
fn whats_next(s: &State, data: &Path, at: &dyn Fn(&str) -> Problem, what: &str, next: &SlateNext) -> Result<(), Problem> {
    if next.title.trim().is_empty() || next.title.chars().count() > MOST_TEXT {
        return Err(at(&format!("has {what}.title of 1 to {MOST_TEXT} characters")));
    }
    if let Some(image) = &next.image {
        picture(data, &format!("{what}.image"), image)?;
    }
    if let Some(id) = &next.picture {
        picture_id(s, id)?;
    }
    Ok(())
}

fn playout(s: &State, data: &Path, list: &[PlayoutEntry]) -> Result<(), Problem> {
    if list.len() > MOST_PLAYOUT {
        return Err(mismatch(format!("playout has more than {MOST_PLAYOUT} entries")));
    }
    for (n, e) in list.iter().enumerate() {
        let at = |why: &str| mismatch(format!("playout[{n}] {why}"));
        match (&e.item, &e.slate) {
            (Some(item), None) => {
                if e.seconds.is_some() {
                    return Err(at("is an item, which has no seconds"));
                }
                item_file(s, item, &e.file.map_or(serde_json::Value::Null, Into::into))?;
                if let Some(title) = e.title {
                    disc_title(s, item, title, &format!("playout[{n}].title"))?;
                }
                let (from, to) = (e.from.unwrap_or(0.0), e.to);
                if let Some(q) = &e.squeeze {
                    whats_next(s, data, &at, "squeeze.next", &q.next)?;
                }
                if from < 0.0 || to.is_some_and(|t| t <= from) || !from.is_finite() {
                    return Err(at("needs from of 0 or more, and to after it"));
                }
            }
            (None, Some(slate)) => {
                if e.file.is_some() || e.from.is_some() || e.to.is_some() || e.title.is_some() || e.squeeze.is_some() {
                    return Err(at("is a slate, which has no file, from, to, title or squeeze"));
                }
                let seconds = e.seconds.ok_or_else(|| at("is a slate and needs seconds"))?;
                if !(seconds > 0.0 && seconds <= MOST_SLATE) {
                    return Err(at(&format!("shows a slate for more than 0 and at most {MOST_SLATE} seconds")));
                }
                self::slate(s, data, &at, slate)?;
            }
            _ => return Err(at("is an item or a slate, not both and not neither")),
        }
    }
    Ok(())
}

/// Checks a request for a stream, as far as the host can without reading any media.
pub fn check(s: &State, m: &Manifest, routes: Option<&[Op]>, data: &Path, c: &Claims, b: &TranscodeRequest) -> Result<Made, Problem> {
    // With media, the route has the item's bytes and isn't a source of its own.
    let route_alone = b.route.is_some() && b.media.is_none();
    let sources = [b.item.is_some(), b.input.is_some(), route_alone, !b.playout.is_empty(), b.stream.is_some(), b.feature.is_some()];
    if sources.iter().filter(|x| **x).count() != 1 {
        return Err(mismatch("give exactly one of item, input, route, playout, stream or feature"));
    }
    let file = b.file.clone().unwrap_or(serde_json::Value::Null);
    if !file.is_null() && b.item.is_none() {
        return Err(mismatch("file goes with item"));
    }
    if b.media.is_some() && (b.item.is_none() || !file.is_null()) {
        return Err(mismatch("media goes with item, and not with file"));
    }
    if b.media.is_none() && (b.audio.is_some() || b.subtitle.is_some() || b.aspect.is_some() || b.angle.is_some()) {
        return Err(mismatch("audio, subtitle, aspect and angle choose from a disc's streams, and need media"));
    }
    if b.aspect.as_deref().is_some_and(|a| a != "4:3" && a != "16:9") {
        return Err(mismatch("aspect is 4:3 or 16:9"));
    }
    if b.max_height.is_some_and(|h| h < 1) || b.angle.is_some_and(|a| a < 1) || b.start.is_some_and(|t| t < 0.0 || !t.is_finite()) {
        return Err(mismatch("maxHeight and angle start at 1, and start at 0"));
    }
    if let Some(length) = b.length {
        if !(length > 0.0 && length.is_finite()) {
            return Err(mismatch("length is a number of seconds more than 0"));
        }
        let others = b.live.is_some() || !b.playout.is_empty() || b.stream.is_some() || b.feature.is_some() || route_alone;
        if b.item.is_none() && b.input.is_none() || others || b.still == Some(true) {
            return Err(mismatch("length stops a stream of item, input or media: not with live, playout, stream, feature, route or still"));
        }
    }
    if let Some(item) = &b.item {
        item_file(s, item, &file)?;
    }
    match (&b.item, b.title) {
        (Some(item), Some(title)) => disc_title(s, item, title, "title")?,
        (None, Some(_)) => return Err(mismatch("title is a title of a disc item: it goes with item")),
        _ => {}
    }
    seconds(s, b)?;
    if b.media.is_some() {
        disc(s, b)?;
    }
    if let Some(i) = &b.input {
        relative(i, "input")?;
    }
    if !b.playout.is_empty() {
        playout(s, data, &b.playout)?;
    }
    if let Some(r) = &b.route {
        let all = routes.ok_or_else(|| mismatch("route: the module has no routes"))?;
        let op = all.iter().find(|o| o.id == r.operation_id).ok_or_else(|| gone("route", &r.operation_id))?;
        if op.method != "GET" {
            return Err(mismatch(format!("route {} isn't a GET route", op.id)));
        }
        let want: Vec<&str> = op.path.split('{').skip(1).filter_map(|p| p.split('}').next()).collect();
        if let Some(n) = want.iter().find(|n| !r.path.contains_key(**n)) {
            return Err(mismatch(format!("route.path needs a value for {n}")));
        }
        if let Some(n) = r.path.keys().find(|k| !want.contains(&k.as_str())) {
            return Err(mismatch(format!("route {} has no path parameter {n}", op.id)));
        }
        route_address(op, r)?;
    }
    if let Some(u) = &b.stream {
        reach(&u.url, m, c)?;
    }
    if let Some(f) = &b.feature {
        if !feature_name(&f.name) {
            return Err(mismatch("feature.name is a feature's name, such as example.weather"));
        }
        feature_route(&f.route)?;
        if !m.uses.iter().any(|u| u.name == f.name) || !c.capabilities.iter().any(|x| x == "features.use") {
            return Err(Problem::new(
                403,
                "WM2003",
                "The module may not do this",
                format!("reading a route of {} needs it in uses, and the capability features.use", f.name),
            )
            .fix("List the feature in witty.json's uses, and ask for features.use in permissions."));
        }
    }
    if b.live.as_ref().is_some_and(|l| !(1.0..=MOST_WINDOW).contains(&l.window)) {
        return Err(mismatch("live.window is 1 to 21600 seconds (6 hours)"));
    }
    if b.warm == Some(true) && (b.still == Some(true) || b.output.as_ref().is_some_and(|o| o.format != TranscodeOutputFormat::Hls)) {
        return Err(mismatch("warm makes the first segment of an HLS session: not with still or another output"));
    }
    let still = b.still == Some(true);
    use witty_api::host::TranscodeOutputFormat as F;
    let picture = b.output.as_ref().is_some_and(|o| matches!(o.format, F::Jpeg | F::Png));
    if still && (b.live.is_some() || (b.output.is_some() && !picture) || !b.playout.is_empty() || b.stream.is_some() || b.feature.is_some())
    {
        return Err(mismatch(
            "still is one picture of an item or a disc: not with live, playout, stream, feature or a sound or video output",
        ));
    }
    if picture && !still {
        return Err(mismatch("jpeg and png are one picture: ask with still"));
    }
    let record = b.output.as_ref().is_some_and(|o| o.format == F::Mpegts);
    if record && ((b.stream.is_none() && b.feature.is_none()) || b.live.is_some()) {
        return Err(mismatch("mpegts records a stream or feature source to a file: give stream or feature, and not live"));
    }
    let mut to_data = None;
    let append = b.output.as_ref().is_some_and(|o| o.append == Some(true));
    if append && !(record && b.output.as_ref().and_then(|o| o.to.as_deref()).is_some_and(|t| t.starts_with("folder:"))) {
        return Err(mismatch("append goes on at the end of a recording: mpegts to folder:<setting>/<relative path>"));
    }
    if let Some(o) = &b.output {
        let hls = o.format == F::Hls;
        if (picture || record) && (o.sample_rate.is_some() || o.bits.is_some() || o.channels.is_some()) {
            return Err(mismatch("sampleRate, bits and channels are for the audio formats"));
        }
        if hls && (o.sample_rate.is_some() || o.bits.is_some() || o.channels.is_some()) {
            return Err(mismatch("sampleRate, bits and channels are for the audio formats, not hls"));
        }
        match (o.format, o.bits) {
            (F::Flac, Some(b)) if ![16, 24].contains(&b) => return Err(mismatch("flac has 16 or 24 bits")),
            (F::Wav, Some(b)) if ![16, 24, 32].contains(&b) => return Err(mismatch("wav has 16, 24 or 32 bits")),
            (F::Aac | F::Opus, Some(_)) => return Err(mismatch("aac and opus have no bits")),
            _ => {}
        }
        if o.sample_rate.is_some_and(|r| !(8000..=192_000).contains(&r)) || o.channels.is_some_and(|n| !(1..=8).contains(&n)) {
            return Err(mismatch("sampleRate is 8000 to 192000 and channels 1 to 8"));
        }
        let wants = if hls {
            [Profile::Auto, Profile::VideoHls, Profile::AudioHls]
        } else {
            [Profile::Auto, Profile::AudioFile, Profile::AudioFile]
        };
        if !picture && !record && !wants.contains(&b.profile) {
            return Err(mismatch(if hls {
                "output hls goes with the profile auto, video-hls or audio-hls"
            } else {
                "an audio output goes with the profile auto or audio-file"
            }));
        }
        match o.to.as_deref().unwrap_or("stream") {
            "stream" if record => return Err(mismatch("a recording goes to a file: data:<path> or folder:<setting>/<path>")),
            "stream" => {}
            to if to.starts_with("folder:") => {
                if !record {
                    return Err(mismatch("folder: takes recordings (mpegts); other files go to data:<path>"));
                }
                let (setting, rest) =
                    to["folder:".len()..].split_once('/').ok_or_else(|| mismatch("output.to is folder:<setting>/<relative path>"))?;
                let none = serde_json::Value::Null;
                let p = s.schema.as_ref().map_or(&none, |v| &v["properties"][setting]);
                if p["format"] != "folder" || p.get("x-witty-access").and_then(serde_json::Value::as_str) != Some("write") {
                    return Err(mismatch(format!(
                        "{setting} isn't a folder setting the module writes (format folder, x-witty-access write)"
                    )));
                }
                if !c.capabilities.iter().any(|x| x == "files.write") {
                    return Err(Problem::new(
                        403,
                        "WM2003",
                        "The module may not do this",
                        "writing to a picked folder needs the capability files.write",
                    )
                    .fix("Ask for files.write in witty.json's permissions."));
                }
                relative(rest, "output.to")?;
                let picked = s.settings.get(setting).and_then(serde_json::Value::as_str).unwrap_or("");
                let base = if picked.is_empty() { data.to_path_buf() } else { PathBuf::from(picked) };
                let file = base.join(rest);
                if append && !file.is_file() {
                    return Err(gone("file to append to", rest));
                }
                return Ok(Made::Recording { to: to.to_owned(), file, append });
            }
            to => {
                let p = to.strip_prefix("data:").ok_or_else(|| mismatch("output.to is stream or data:<relative path>"))?;
                if hls {
                    return Err(mismatch("hls is a playlist and its segments, which can only go to stream"));
                }
                if !c.capabilities.iter().any(|x| x == "data") {
                    return Err(Problem::new(
                        403,
                        "WM2003",
                        "The module may not do this",
                        "writing to the data folder needs the capability data",
                    )
                    .fix("Ask for data in witty.json's permissions."));
                }
                relative(p, "output.to")?;
                if b.live.is_some() {
                    return Err(mismatch("live is a stream that doesn't end; it can't be written to a file"));
                }
                to_data = Some(p.to_owned());
            }
        }
    } else if matches!(b.profile, Profile::AudioFile) && b.live.is_some() {
        return Err(mismatch("live needs a playlist, not an audio file"));
    }
    if record {
        let p = to_data.unwrap_or_default();
        return Ok(Made::Recording { to: format!("data:{p}"), file: data.join(p), append: false });
    }
    Ok(match (still, to_data) {
        (true, Some(p)) => Made::Data(p),
        (true, None) => Made::Still,
        (_, Some(p)) => Made::Data(p),
        _ => {
            let hls = b.output.as_ref().map_or(!matches!(b.profile, Profile::AudioFile), |o| o.format == F::Hls);
            Made::Session {
                live: b.live.is_some(),
                titles: b.title.into_iter().chain(b.playout.iter().filter_map(|e| e.title)).collect(),
                hls,
                length: b.length,
                copy_video: b.copy_video.filter(|c| *c).map(|_| not_copied(b).is_none()),
                squeezes: squeezes(s, &b.playout),
                seconds: (b.second_audio.is_some(), b.second_video.is_some()),
            }
        }
    })
}

/// Checks the new limits of a running session: at least one, each in its range.
pub fn check_limits(b: &TranscodeLimits) -> Result<(), Problem> {
    if b.max_height.is_none() && b.max_kbps.is_none() {
        return Err(mismatch("give maxHeight, maxKbps or both"));
    }
    if b.max_height.is_some_and(|h| !HEIGHTS.contains(&h)) {
        return Err(mismatch("maxHeight is 144 to 4320 pixels"));
    }
    if b.max_kbps.is_some_and(|k| !KBPS.contains(&k)) {
        return Err(mismatch("maxKbps is 100 to 200000 kilobits a second"));
    }
    Ok(())
}

/// A playlist of a few tiny fixed segments of a second each. A live one has no end. One with a
/// `length` stops there: the segments up to the cut, the last one as long as what is left, and then
/// the end.
pub fn playlist(session: &str, live: bool, length: Option<f64>) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n");
    for (n, seconds) in segments(length).into_iter().enumerate() {
        out += &format!("#EXTINF:{seconds:.3},\n/api/v2/playbacks/{session}/segment-{n}.ts\n");
    }
    if !live {
        out += "#EXT-X-ENDLIST\n";
    }
    out
}

/// How long each segment of a session is: [`SEGMENTS`] of a second, or fewer when `length` cuts it.
pub fn segments(length: Option<f64>) -> Vec<f64> {
    let mut left = length.unwrap_or(f64::INFINITY);
    let mut out = vec![];
    while out.len() < SEGMENTS && left > 0.0 {
        out.push(left.min(1.0));
        left -= 1.0;
    }
    out
}

/// One tiny segment: a few empty MPEG-TS packets.
pub fn segment() -> Vec<u8> {
    let mut packet = [0xFF; 188];
    packet[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
    packet.repeat(4)
}

/// The most files a scanned item may claim besides the one identified.
pub const MOST_SIBLINGS: usize = 64;

/// Checks the files an `identify` answer claims for one item, with the file that was identified:
/// at most 64, relative to the library's folder and in the same folder as that file, no escapes,
/// none twice and none the file itself. Gives the item's files in order: the file, then these.
pub fn sibling_files(file: &str, claimed: &[String]) -> Result<Vec<String>, Problem> {
    if claimed.len() > MOST_SIBLINGS {
        return Err(Problem::mismatch(format!("files has more than {MOST_SIBLINGS} files")));
    }
    let folder = |p: &str| p.rsplit_once('/').map_or(String::new(), |(f, _)| f.to_owned());
    let here = folder(file);
    let mut all = vec![file.to_owned()];
    for f in claimed {
        relative(f, "a claimed file")?;
        if folder(f) != here {
            return Err(outside("a claimed file")).map_err(|p| Problem { detail: format!("{f} isn't in the same folder as {file}"), ..p });
        }
        if all.contains(f) {
            return Err(Problem::mismatch(format!("{f} is claimed twice, or is the identified file itself")));
        }
        all.push(f.clone());
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn claimed_files_stay_in_the_folder() {
        assert_eq!(sibling_files("cds/a.cue", &all(&["cds/a.bin", "cds/a.wav"])).unwrap(), ["cds/a.cue", "cds/a.bin", "cds/a.wav"]);
        assert_eq!(sibling_files("a.jpg", &all(&["a.mp4"])).unwrap(), ["a.jpg", "a.mp4"]);
        assert_eq!(sibling_files("a.jpg", &[]).unwrap(), ["a.jpg"]);
        let many: Vec<String> = (0..64).map(|n| format!("cds/{n}.wav")).collect();
        assert_eq!(sibling_files("cds/a.cue", &many).unwrap().len(), 65);
        let too_many: Vec<String> = (0..65).map(|n| format!("cds/{n}.wav")).collect();
        assert_eq!(sibling_files("cds/a.cue", &too_many).unwrap_err().status, 400);
        for (what, bad) in [
            ("another folder", "other/a.bin"),
            ("a folder below", "cds/sub/a.bin"),
            ("a folder above", "a.bin"),
            ("an escape", "cds/../a.bin"),
            ("an escape out", "../cds/a.bin"),
            ("an absolute path", "/cds/a.bin"),
            ("a drive", "C:\\cds\\a.bin"),
            ("a backslash", "cds\\a.bin"),
            ("nothing", ""),
            ("the file itself", "cds/a.cue"),
        ] {
            assert!(sibling_files("cds/a.cue", &all(&[bad])).is_err(), "{what}");
        }
        assert_eq!(sibling_files("cds/a.cue", &all(&["../x"])).unwrap_err().code, "WM4010");
        assert_eq!(sibling_files("cds/a.cue", &all(&["other/a.bin"])).unwrap_err().code, "WM4010");
        assert!(sibling_files("cds/a.cue", &all(&["cds/a.bin", "cds/a.bin"])).is_err(), "twice");
    }
}
