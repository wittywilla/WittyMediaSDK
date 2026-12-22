// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Versions and the channels they are published on, for a server, an app and a module alike.
//!
//! Alpha, beta and stable builds have a number, such as `0.5.0-beta.2`. Testing and nightly builds
//! have a date, such as `2026.12.22-testing.1`, and say beside it which release they lead to: their
//! line, such as `0.5`. A date is never compared with a number.

use semver::{Prerelease, Version};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, fmt, str::FromStr};

/// Where builds are published, the least steady first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Made every night, from whatever is there.
    Nightly,
    /// Made to be tried, before there is a release.
    Testing,
    /// Early releases.
    Alpha,
    /// Nearly finished releases.
    Beta,
    /// Finished releases.
    Stable,
}

impl Channel {
    /// Every channel, the least steady first.
    pub const ALL: [Self; 5] = [Self::Nightly, Self::Testing, Self::Alpha, Self::Beta, Self::Stable];

    /// Its word in files and commands.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nightly => "nightly",
            Self::Testing => "testing",
            Self::Alpha => "alpha",
            Self::Beta => "beta",
            Self::Stable => "stable",
        }
    }

    /// Its name, as people read it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Nightly => "Nightly",
            Self::Testing => "Testing",
            Self::Alpha => "Alpha",
            Self::Beta => "Beta",
            Self::Stable => "Stable",
        }
    }

    /// Whether its builds have a date and no number, and are work in progress.
    pub fn in_progress(self) -> bool {
        matches!(self, Self::Nightly | Self::Testing)
    }

    /// Whether someone on this channel is offered a release. Nightly and testing have only their
    /// own; the others also have what is steadier.
    pub fn offers(self, release: &Release) -> bool {
        let of = release.channel();
        if self.in_progress() { of == self } else { of >= self }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Channel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|c| c.as_str() == s)
            .ok_or_else(|| format!("{s:?} isn't a channel: nightly, testing, alpha, beta or stable"))
    }
}

/// A version that was read. Only versions of one kind can be compared, so there is no `<` for it:
/// see [`Release::newer_than`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Release(Kind);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Kind {
    /// The channel is nightly or testing. The date is a year, a month and a day.
    Dated {
        channel: Channel,
        date: (u16, u8, u8),
        build: u32,
    },
    Numbered {
        channel: Channel,
        version: Version,
    },
}

/// A number without a sign or leading zeros.
fn number<T: FromStr>(s: &str) -> Option<T> {
    let plain = s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    plain.then(|| s.parse().ok()).flatten()
}

fn days(year: u16, month: u8) -> u8 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    }
}

impl Release {
    /// A testing or nightly build: its date in UTC, and which build of that day it is, from 1.
    pub fn dated(channel: Channel, (year, month, day): (u16, u8, u8), build: u32) -> Result<Self, String> {
        if !channel.in_progress() {
            return Err(format!("a build of {channel} has a number, and not a date"));
        }
        if !(1000..=9999).contains(&year) || day == 0 || day > days(year, month) {
            return Err(format!("{year}.{month}.{day} isn't a date"));
        }
        if build == 0 {
            return Err("the builds of a day are counted from 1".into());
        }
        Ok(Self(Kind::Dated { channel, date: (year, month, day), build }))
    }

    /// The channel it is published on.
    pub fn channel(&self) -> Channel {
        match self.0 {
            Kind::Dated { channel, .. } | Kind::Numbered { channel, .. } => channel,
        }
    }

    /// Whether it is a testing or nightly build: work in progress, and no release.
    pub fn in_progress(&self) -> bool {
        self.channel().in_progress()
    }

    /// Its number, unless it has a date.
    pub fn numbered(&self) -> Option<&Version> {
        match &self.0 {
            Kind::Numbered { version, .. } => Some(version),
            Kind::Dated { .. } => None,
        }
    }

    /// As people read it: `Testing 2026.12.22.1`, or the number.
    pub fn shown(&self) -> String {
        match &self.0 {
            Kind::Dated { channel, date: (y, m, d), build } => format!("{} {y}.{m}.{d}.{build}", channel.name()),
            Kind::Numbered { version, .. } => version.to_string(),
        }
    }

    /// How it compares with another of its kind: both nightly, both testing, or both numbered.
    /// `None` when they are of two kinds, which can't be compared.
    pub fn compare(&self, other: &Self) -> Option<Ordering> {
        match (&self.0, &other.0) {
            (Kind::Dated { channel: a, date, build }, Kind::Dated { channel: b, date: d, build: n }) if a == b => {
                Some((date, build).cmp(&(d, n)))
            }
            (Kind::Numbered { version: a, .. }, Kind::Numbered { version: b, .. }) => Some(a.cmp(b)),
            _ => None,
        }
    }

    /// Whether it is newer than another. `None` when they can't be compared, which isn't a no.
    pub fn newer_than(&self, other: &Self) -> Option<bool> {
        self.compare(other).map(Ordering::is_gt)
    }

    /// The order of a list, such as a catalogue's: numbered versions, then testing, then nightly
    /// builds, each newest first. It says nothing about which is newer across kinds.
    pub fn listed(&self, other: &Self) -> Ordering {
        let place = |r: &Self| match r.channel() {
            Channel::Nightly => 2,
            Channel::Testing => 1,
            _ => 0,
        };
        self.compare(other).map_or_else(|| place(self).cmp(&place(other)), Ordering::reverse)
    }

    /// The release line it is on, given the `line` said beside it: a dated build has to say one,
    /// and a numbered one never does.
    pub fn line(&self, said: Option<&str>) -> Result<Line, String> {
        match (&self.0, said) {
            (Kind::Numbered { version, .. }, None) => Ok(Line { major: version.major, minor: version.minor }),
            (Kind::Numbered { version, .. }, Some(l)) => {
                Err(format!("{version} says itself which release it is, so it has no line, and this says {l:?}"))
            }
            (Kind::Dated { .. }, None) => Err(format!("{self} has a date, so it needs the line of the release it leads to, such as 0.5")),
            (Kind::Dated { .. }, Some(l)) => l.parse(),
        }
    }
}

impl FromStr for Release {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let known =
            || format!("{s:?} isn't a version: 1.2.3, 1.2.3-alpha or 1.2.3-beta.2, or a build such as 2026.12.22-testing.1 or -nightly.1");
        let (date, suffix) = s.split_once('-').unwrap_or((s, ""));
        let (word, n) = suffix.split_once('.').map_or((suffix, None), |(w, n)| (w, Some(n)));
        if let Some(channel) = [Channel::Testing, Channel::Nightly].into_iter().find(|c| c.as_str() == word) {
            let mut parts = date.split('.');
            let date = (parts.next().and_then(number), parts.next().and_then(number), parts.next().and_then(number), parts.next());
            let (Some(year), Some(month), Some(day), None) = date else { return Err(known()) };
            let build = n.and_then(number).ok_or_else(known)?;
            return Self::dated(channel, (year, month, day), build).map_err(|why| format!("{s:?} isn't a version: {why}"));
        }
        let version = Version::parse(s).map_err(|_| known())?;
        let channel = match (word, n) {
            ("", None) if !s.contains('-') => Channel::Stable,
            ("alpha", _) => Channel::Alpha,
            ("beta", _) => Channel::Beta,
            _ => return Err(known()),
        };
        if !version.build.is_empty() || n.is_some_and(|n| number::<u64>(n).is_none()) {
            return Err(known());
        }
        Ok(Self(Kind::Numbered { channel, version }))
    }
}

impl TryFrom<String> for Release {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        s.parse()
    }
}

impl From<Release> for String {
    fn from(r: Release) -> Self {
        r.to_string()
    }
}

/// As it is written in files.
impl fmt::Display for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Dated { channel, date: (y, m, d), build } => write!(f, "{y}.{m}.{d}-{channel}.{build}"),
            Kind::Numbered { version, .. } => version.fmt(f),
        }
    }
}

/// A release line: every version `X.Y.*`, with its pre-releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Line {
    /// The first number.
    pub major: u64,
    /// The second.
    pub minor: u64,
}

impl FromStr for Line {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let read = s.split_once('.').and_then(|(a, b)| Some(Self { major: number(a)?, minor: number(b)? }));
        read.ok_or_else(|| format!("{s:?} isn't a release line, such as 0.5"))
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// Whether a version is in a range of the manifest's kind, such as `^1.2.0` or `>=0.10.0-alpha`.
/// Pre-releases count as versions like any other, and those of a range's excluded end are out too:
/// `<0.11.0` leaves out `0.11.0-alpha`.
///
/// A dated build is in the range when some version of its line is. The line of a numbered version
/// isn't looked at. `None` when something can't be read, or a dated build comes without its line.
pub fn fits(range: &str, version: &str, line: Option<&str>) -> Option<bool> {
    let release: Release = version.parse().ok()?;
    if let Some(v) = release.numbered() {
        return within(range, v);
    }
    let line = release.line(line).ok()?;
    // What satisfies a range is an unbroken run of versions, so if any of the line does, then the
    // first of the line does, or the first one from an end of the range.
    let at = |patch, pre: &str| Version { pre: Prerelease::new(pre).expect("it is one"), ..Version::new(line.major, line.minor, patch) };
    let mut some = vec![at(0, "alpha")];
    for end in range.split(' ').filter_map(|p| Version::parse(p.trim_start_matches(['^', '~', '<', '>', '='])).ok()) {
        if (end.major, end.minor) != (line.major, line.minor) {
            continue;
        }
        let p = end.patch;
        some.extend([at(p, "alpha"), at(p, "beta"), at(p, ""), at(p.checked_add(1)?, "alpha")]);
        let next = match end.pre.split_once('.') {
            Some((word, n)) => number::<u64>(n).and_then(|n| n.checked_add(1)).map(|n| format!("{word}.{n}")),
            None => Some(format!("{}.0", end.pre)),
        };
        some.extend(next.filter(|_| !end.pre.is_empty()).map(|pre| at(p, &pre)));
        some.push(end);
    }
    some.retain(|v| v.to_string().parse::<Release>().is_ok());
    some.iter().try_fold(false, |any, v| Some(within(range, v)? || any))
}

fn within(range: &str, v: &Version) -> Option<bool> {
    let before = |major, minor, patch| Version { pre: Prerelease::new("0").expect("it is one"), ..Version::new(major, minor, patch) };
    let up = |n: u64| n.checked_add(1);
    if let Some(r) = range.strip_prefix('^') {
        let from = Version::parse(r).ok()?;
        let to = match (from.major, from.minor, from.patch) {
            (0, 0, p) => before(0, 0, up(p)?),
            (0, m, _) => before(0, up(m)?, 0),
            (m, _, _) => before(up(m)?, 0, 0),
        };
        return Some(*v >= from && *v < to);
    }
    if let Some(r) = range.strip_prefix('~') {
        let from = Version::parse(r).ok()?;
        return Some(*v >= from && *v < before(from.major, up(from.minor)?, 0));
    }
    let mut ok = true;
    for part in range.split(' ') {
        let sign = part.trim_end_matches(|c: char| !['<', '>', '='].contains(&c));
        let sign = &sign[..sign.len().min(2)];
        let end = Version::parse(&part[sign.len()..]).ok()?;
        ok &= match sign {
            ">=" => *v >= end,
            ">" => *v > end,
            "<=" => *v <= end,
            "<" if end.pre.is_empty() => *v < before(end.major, end.minor, end.patch),
            "<" => *v < end,
            "" => *v == end,
            _ => return None,
        };
    }
    Some(ok)
}

/// Whether a server with module API `has` (as `7.2`) can run what needs `needs`.
pub fn has_api(has: &str, needs: &str) -> bool {
    let read = |s: &str| -> Option<(u64, u64)> {
        let (a, b) = s.split_once('.').unwrap_or((s, "0"));
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    read(has).zip(read(needs)).is_some_and(|(h, n)| h.0 == n.0 && h.1 >= n.1)
}

/// The data a build keeps, as formats that only go up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    /// The format it keeps its data in.
    pub format: u32,
    /// The oldest format it can bring up to its own.
    pub migrates_from: u32,
}

/// The server a build is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Server<'a> {
    /// Its version.
    pub version: &'a str,
    /// Its line, when its version is a date.
    pub line: Option<&'a str>,
    /// The module API it has, as `7.0`.
    pub api: &'a str,
}

/// A build someone may be offered, as a catalogue says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer<'a> {
    /// Its version.
    pub release: Release,
    /// The module API it needs.
    pub api: &'a str,
    /// The range of servers it runs on.
    pub server: &'a str,
    /// The data it keeps. `None` when it keeps none.
    pub data: Option<Data>,
    /// Its publisher withdrew it, for whatever reason.
    pub withdrawn: bool,
}

/// Why a module stays on the build it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum Stays {
    /// The channel offers nothing at all.
    NothingPublished {
        /// The channel.
        channel: Channel,
    },
    /// Its publisher withdrew everything the channel offers.
    Withdrawn {
        /// The newest.
        release: Release,
    },
    /// Every build needs another module API than the server has.
    NeedsApi {
        /// The newest.
        release: Release,
        /// What it needs.
        needs: String,
        /// What the server has.
        has: String,
    },
    /// No build runs on a server of this version.
    NeedsServer {
        /// The newest.
        release: Release,
        /// The servers it runs on.
        needs: String,
        /// The server's version.
        has: String,
    },
    /// The data was kept by a later build, and this one can't open it.
    DataTooNew {
        /// The newest that fits the server.
        release: Release,
        /// The format the data has.
        has: u32,
        /// The newest format the build opens. `None` when it keeps no data.
        opens: Option<u32>,
    },
    /// The data is older than the build can bring up to date.
    DataTooOld {
        /// The newest that fits the server.
        release: Release,
        /// The format the data has.
        has: u32,
        /// The oldest format the build opens.
        from: u32,
    },
}

impl fmt::Display for Stays {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NothingPublished { channel } => write!(f, "nothing is published on {channel} yet"),
            Self::Withdrawn { release } => write!(f, "{} was withdrawn by its publisher, and there is nothing else", release.shown()),
            Self::NeedsApi { release, needs, has } => {
                write!(f, "{} needs module API {needs}, and this server has {has}", release.shown())
            }
            Self::NeedsServer { release, needs, has } => {
                write!(f, "{} runs on servers {needs}, and this one is {has}", release.shown())
            }
            Self::DataTooNew { release, has, opens: Some(opens) } => {
                write!(f, "the data is newer than {} can open: it has format {has}, and that build opens up to {opens}", release.shown())
            }
            Self::DataTooNew { release, has, opens: None } => {
                write!(f, "the data is newer than {} can open: it has format {has}, and that build keeps no data", release.shown())
            }
            Self::DataTooOld { release, has, from } => {
                write!(f, "the data is too old for {}: it has format {has}, and that build opens {from} and later", release.shown())
            }
        }
    }
}

impl Offer<'_> {
    /// Whether it runs on a server, or why not.
    pub fn runs_on(&self, server: &Server<'_>) -> Result<(), Stays> {
        let release = || self.release.clone();
        if !has_api(server.api, self.api) {
            return Err(Stays::NeedsApi { release: release(), needs: self.api.into(), has: server.api.into() });
        }
        if fits(self.server, server.version, server.line) != Some(true) {
            return Err(Stays::NeedsServer { release: release(), needs: self.server.into(), has: server.version.into() });
        }
        Ok(())
    }

    /// Whether it can open data of a format, or why not. `None` is no data, which any build opens.
    pub fn opens(&self, format: Option<u32>) -> Result<(), Stays> {
        let release = || self.release.clone();
        match (format, self.data) {
            (None, _) => Ok(()),
            (Some(has), None) => Err(Stays::DataTooNew { release: release(), has, opens: None }),
            (Some(has), Some(d)) if has > d.format => Err(Stays::DataTooNew { release: release(), has, opens: Some(d.format) }),
            (Some(has), Some(d)) if has < d.migrates_from => Err(Stays::DataTooOld { release: release(), has, from: d.migrates_from }),
            _ => Ok(()),
        }
    }
}

/// What a module should be updated to on the channel it is on: the newest build the channel offers
/// that is newer than the installed one, isn't withdrawn, runs on the server and opens the data.
/// `format` is the format the data has now, and `None` when there is none.
///
/// A module that stayed behind when its channel was changed has a build its channel doesn't offer.
/// It is moved as soon as [`change`] can.
pub fn update<'o, 'a>(
    installed: &Release,
    format: Option<u32>,
    channel: Channel,
    offers: &'o [Offer<'a>],
    server: &Server<'_>,
) -> Option<&'o Offer<'a>> {
    if !channel.offers(installed) {
        return change(format, channel, offers, server).ok();
    }
    offers
        .iter()
        .filter(|o| channel.offers(&o.release) && o.release.newer_than(installed) == Some(true))
        .filter(|o| !o.withdrawn && o.runs_on(server).is_ok() && o.opens(format).is_ok())
        .min_by(|a, b| a.release.listed(&b.release))
}

/// What to install when someone chooses another channel: the newest build it offers that isn't
/// withdrawn and runs on the server, whichever number it has, if it can open the data. Otherwise
/// the module stays on what it has, and this says why. It may be the build that is installed
/// already. `format` is the format the data has now, and `None` when there is none.
pub fn change<'o, 'a>(format: Option<u32>, target: Channel, offers: &'o [Offer<'a>], server: &Server<'_>) -> Result<&'o Offer<'a>, Stays> {
    let mut all: Vec<_> = offers.iter().filter(|o| target.offers(&o.release)).collect();
    all.sort_by(|a, b| a.release.listed(&b.release));
    let newest = all.first().ok_or(Stays::NothingPublished { channel: target })?;
    let mut left = all.iter().filter(|o| !o.withdrawn);
    let first = left.clone().next().ok_or_else(|| Stays::Withdrawn { release: newest.release.clone() })?;
    let Some(found) = left.find(|o| o.runs_on(server).is_ok()) else {
        return Err(first.runs_on(server).expect_err("none does"));
    };
    found.opens(format)?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(s: &str) -> Release {
        s.parse().unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn a_version_says_its_channel_and_is_written_as_it_was_read() {
        for (text, channel, shown) in [
            ("2026.12.22-testing.1", Channel::Testing, "Testing 2026.12.22.1"),
            ("2026.1.2-nightly.12", Channel::Nightly, "Nightly 2026.1.2.12"),
            ("2028.2.29-nightly.1", Channel::Nightly, "Nightly 2028.2.29.1"),
            ("2000.2.29-testing.1", Channel::Testing, "Testing 2000.2.29.1"),
            ("0.5.0", Channel::Stable, "0.5.0"),
            ("0.5.0-alpha", Channel::Alpha, "0.5.0-alpha"),
            ("0.5.0-alpha.0", Channel::Alpha, "0.5.0-alpha.0"),
            ("10.0.3-beta.12", Channel::Beta, "10.0.3-beta.12"),
            // A date without a suffix is a number like any other.
            ("2026.12.22", Channel::Stable, "2026.12.22"),
        ] {
            let v = r(text);
            assert_eq!((v.channel(), v.shown().as_str(), v.to_string().as_str()), (channel, shown, text));
            assert_eq!(v.in_progress(), v.numbered().is_none(), "{text}");
            assert_eq!(serde_json::to_string(&v).unwrap(), format!("{text:?}"));
            assert_eq!(serde_json::from_str::<Release>(&format!("{text:?}")).unwrap(), v);
        }
        assert!(serde_json::from_str::<Release>("\"1.0\"").is_err());
    }

    #[test]
    fn what_is_no_version_is_refused() {
        for bad in [
            "",
            "1",
            "1.0",
            "1.0.0.0",
            "v1.0.0",
            " 1.0.0",
            "01.0.0",
            "1.0.0-",
            "1.0.0-rc.1",
            "1.0.0-Alpha",
            "1.0.0-alpha.",
            "1.0.0-alpha.01",
            "1.0.0-alpha.x",
            "1.0.0-alpha.1.2",
            "1.0.0-alpha1",
            "1.0.0-beta+5",
            "1.0.0+5",
            "1.0.0-stable",
            "1.0.0-dev",
            // Dates that aren't, and builds without a number.
            "2026.2.29-testing.1",
            "1900.2.29-testing.1",
            "2026.4.31-nightly.1",
            "2026.13.1-nightly.1",
            "2026.0.1-nightly.1",
            "2026.1.0-nightly.1",
            "2026.1.32-nightly.1",
            "2026.01.02-testing.1",
            "2026.1.02-testing.1",
            "02026.1.2-testing.1",
            "26.1.2-testing.1",
            "0.5.0-testing.1",
            "20260.1.2-testing.1",
            "2026.1.2-testing",
            "2026.1.2-testing.",
            "2026.1.2-testing.0",
            "2026.1.2-testing.01",
            "2026.1.2-testing.+1",
            "2026.1.2-testing.1.1",
            "2026.1.2-testing.1+5",
            "2026.1.2-testing.99999999999",
            "2026.1-testing.1",
            "2026.1.2.3-testing.1",
            "2026-1-2-testing.1",
            "2026.1.2-Testing.1",
        ] {
            assert!(bad.parse::<Release>().is_err(), "{bad:?}");
        }
        assert!("2026.2.30-testing.1".parse::<Release>().unwrap_err().contains("isn't a date"));
        assert!(Release::dated(Channel::Beta, (2026, 1, 1), 1).is_err());
        assert_eq!(Release::dated(Channel::Testing, (2026, 12, 2), 3).unwrap().to_string(), "2026.12.2-testing.3");
    }

    #[test]
    fn a_channel_is_a_word_in_order_of_steadiness() {
        assert!(Channel::ALL.is_sorted());
        for c in Channel::ALL {
            assert_eq!(c.as_str().parse(), Ok(c));
            assert_eq!(serde_json::to_string(&c).unwrap(), format!("\"{c}\""));
            assert_eq!(c.name().to_lowercase(), c.as_str());
        }
        assert!("Stable".parse::<Channel>().is_err() && "".parse::<Channel>().is_err());
    }

    #[test]
    fn a_channel_offers_its_own_or_what_is_steadier() {
        let all = ["2026.1.1-nightly.1", "2026.1.1-testing.1", "1.0.0-alpha", "1.0.0-beta", "1.0.0"].map(r);
        for (channel, want) in [
            (Channel::Nightly, [true, false, false, false, false]),
            (Channel::Testing, [false, true, false, false, false]),
            (Channel::Alpha, [false, false, true, true, true]),
            (Channel::Beta, [false, false, false, true, true]),
            (Channel::Stable, [false, false, false, false, true]),
        ] {
            assert_eq!(all.each_ref().map(|v| channel.offers(v)), want, "{channel}");
        }
    }

    #[test]
    fn only_versions_of_one_kind_are_compared() {
        for (a, b, want) in [
            ("2026.12.22-testing.2", "2026.12.22-testing.1", Some(true)),
            ("2026.12.22-testing.10", "2026.12.22-testing.9", Some(true)),
            ("2027.1.1-nightly.1", "2026.12.31-nightly.9", Some(true)),
            ("2026.2.1-nightly.1", "2026.10.1-nightly.1", Some(false)),
            ("2026.12.22-testing.1", "2026.12.22-testing.1", Some(false)),
            ("0.10.0", "0.9.0", Some(true)),
            ("0.10.0-alpha", "0.10.0", Some(false)),
            ("0.10.0-beta", "0.10.0-alpha.9", Some(true)),
            // Never a no: they can't be compared.
            ("2026.12.22-nightly.1", "2026.12.21-testing.1", None),
            ("2026.12.21-testing.1", "2026.12.22-nightly.1", None),
            ("2026.12.22-testing.1", "0.5.0", None),
            ("0.5.0", "2026.12.22-testing.1", None),
        ] {
            assert_eq!(r(a).newer_than(&r(b)), want, "{a} {b}");
        }
    }

    #[test]
    fn a_list_has_one_order_whatever_it_was_in() {
        let want = [
            "2026.1.1",
            "1.0.0",
            "1.0.0-beta.2",
            "1.0.0-beta",
            "1.0.0-alpha.1",
            "0.9.0",
            "2026.12.22-testing.2",
            "2026.12.22-testing.1",
            "2025.12.31-testing.1",
            "2026.12.23-nightly.1",
            "2026.12.22-nightly.4",
        ]
        .map(r);
        // Every pair agrees with the list, so the order is total and nothing depends on the start.
        for (i, a) in want.iter().enumerate() {
            for (j, b) in want.iter().enumerate() {
                assert_eq!(a.listed(b), i.cmp(&j), "{a} {b}");
            }
        }
        for turn in 0..want.len() {
            let mut all = want.to_vec();
            all.rotate_left(turn);
            all.swap(0, 5);
            all.sort_by(Release::listed);
            assert_eq!(all, want);
        }
    }

    #[test]
    fn a_dated_build_says_its_line_and_a_numbered_one_never_does() {
        let dated = r("2026.12.22-testing.1");
        assert_eq!(dated.line(Some("0.10")).unwrap(), Line { major: 0, minor: 10 });
        assert!(dated.line(None).unwrap_err().contains("needs the line"));
        for bad in ["", "0", "0.", ".5", "0.05", "00.5", "0.5.0", "0.5-alpha", "x.y", "+0.5", "0.-5"] {
            assert!(dated.line(Some(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(r("1.20.3-beta").line(None).unwrap().to_string(), "1.20");
        assert!(r("1.20.3").line(Some("1.20")).unwrap_err().contains("no line"));
    }

    #[test]
    fn versions_fit_ranges() {
        for (range, version, want) in [
            (">=0.10.0-alpha", "0.10.1-alpha", Some(true)),
            (">=0.10.0-alpha <0.11.0", "0.11.0-alpha", Some(false)),
            (">=0.10.0 <=0.11.0", "0.11.0", Some(true)),
            (">=0.10.0", "0.10.0-alpha", Some(false)),
            (">1.0.0", "1.0.0", Some(false)),
            ("^1.2.0", "1.9.0-beta", Some(true)),
            ("^1.2.0", "2.0.0-alpha", Some(false)),
            ("^0.2.0", "0.3.0", Some(false)),
            ("^0.0.3", "0.0.4", Some(false)),
            ("~1.2.0", "1.3.0-alpha", Some(false)),
            ("1.2.3", "1.2.3", Some(true)),
            ("1.2.3", "1.2.4", Some(false)),
            ("", "1.0.0", None),
            (">=1.0.0", "x", None),
            ("^18446744073709551615.0.0", "1.0.0", None),
        ] {
            assert_eq!(fits(range, version, None), want, "{range} {version}");
        }
    }

    #[test]
    fn a_dated_build_fits_a_range_when_a_version_of_its_line_does() {
        for (range, line, want) in [
            (">=0.10.3", "0.10", true),
            (">0.10.0", "0.10", true),
            ("<0.10.3", "0.10", true),
            (">=0.11.0", "0.10", false),
            ("<0.10.0-alpha", "0.10", false),
            (">=0.10.5 <0.10.3", "0.10", false),
            (">=0.10.0-alpha <0.11.0", "0.10", true),
            (">=0.10.0-alpha <0.11.0", "0.11", false),
            (">=0.10.0-alpha <0.11.0-alpha", "0.11", false),
            (">=0.10.0-alpha <0.11.0-beta", "0.11", true),
            (">=0.10.0-alpha", "0.9", false),
            (">=0.10.0-alpha", "1.0", true),
            ("<0.10.0", "0.10", false),
            ("<=0.10.0", "0.10", true),
            (">0.10.3 <0.10.4", "0.10", false),
            (">0.10.3 <=0.10.4", "0.10", true),
            (">0.10.3-alpha <0.10.3-beta", "0.10", true),
            (">0.10.3-alpha.1 <0.10.3-alpha.2", "0.10", false),
            (">=0.10.3-rc.1 <0.10.4", "0.10", true),
            ("0.10.7", "0.10", true),
            ("0.10.7", "0.11", false),
            ("^0.10.7", "0.10", true),
            ("^0.10.7", "0.11", false),
            ("^1.2.0", "1.9", true),
            ("^1.2.0", "1.1", false),
            ("^1.2.0", "2.0", false),
            ("^0.0.3", "0.0", true),
            ("~1.2.5", "1.2", true),
            ("~1.2.5", "1.3", false),
        ] {
            assert_eq!(fits(range, "2026.12.22-testing.1", Some(line)), Some(want), "{range} {line}");
        }
        assert_eq!(fits(">=0.10.0", "2026.12.22-testing.1", None), None, "its line is needed");
        assert_eq!(fits(">=0.10.0", "2026.12.22-testing.1", Some("0.10.0")), None);
        assert_eq!(fits("nonsense", "2026.12.22-testing.1", Some("0.10")), None);
        // Of a numbered version, the number counts.
        assert_eq!(fits(">=0.10.3", "0.10.2", Some("0.10")), Some(false));
    }

    #[test]
    fn a_server_has_an_api_or_a_later_minor_of_it() {
        assert!(has_api("7.2", "7") && has_api("7.2", "7.2"));
        assert!(!has_api("7.2", "7.3") && !has_api("8.0", "7") && !has_api("7", "x"));
    }

    const SERVER: Server<'_> = Server { version: "0.10.3-alpha", line: None, api: "7.2" };

    /// A build that keeps data of a format, and opens every earlier one.
    fn offer(version: &str, format: u32) -> Offer<'static> {
        Offer { release: r(version), api: "7", server: ">=0.10.0-alpha", data: Some(Data { format, migrates_from: 1 }), withdrawn: false }
    }

    fn version<'a>(o: Option<&'a Offer<'_>>) -> Option<String> {
        o.map(|o| o.release.to_string())
    }

    #[test]
    fn an_update_is_the_newest_build_of_the_channel_that_can_be_used() {
        let offers = [
            offer("1.0.0", 1),
            offer("1.1.0-beta", 1),
            offer("1.2.0-alpha", 1),
            Offer { withdrawn: true, ..offer("1.2.0-alpha.1", 1) },
            Offer { api: "7.3", ..offer("1.3.0-alpha", 1) },
            Offer { server: ">=0.11.0", ..offer("1.4.0-alpha", 1) },
            Offer { data: Some(Data { format: 3, migrates_from: 3 }), ..offer("1.5.0-alpha", 1) },
            offer("2026.12.22-testing.1", 1),
            offer("2026.12.23-nightly.1", 1),
        ];
        let to = |from: &str, c| version(update(&r(from), Some(1), c, &offers, &SERVER));
        assert_eq!(to("0.9.0", Channel::Stable).as_deref(), Some("1.0.0"));
        assert_eq!(to("0.9.0", Channel::Beta).as_deref(), Some("1.1.0-beta"));
        assert_eq!(to("0.9.0", Channel::Alpha).as_deref(), Some("1.2.0-alpha"));
        assert_eq!(to("1.0.0", Channel::Stable), None);
        assert_eq!(to("1.0.1", Channel::Stable), None, "never an older one");
        assert_eq!(to("2026.12.21-testing.9", Channel::Testing).as_deref(), Some("2026.12.22-testing.1"));
        assert_eq!(to("2026.12.22-testing.1", Channel::Testing), None);
        // Data that isn't there can be opened by all.
        assert_eq!(version(update(&r("1.0.0"), None, Channel::Alpha, &offers, &SERVER)).as_deref(), Some("1.5.0-alpha"));
        // The channel was changed before, and the module stayed: it moves now that it can.
        assert_eq!(to("1.2.0-alpha", Channel::Stable).as_deref(), Some("1.0.0"));
        assert_eq!(to("1.0.0", Channel::Nightly).as_deref(), Some("2026.12.23-nightly.1"));
        assert_eq!(version(update(&r("1.2.0-alpha"), Some(2), Channel::Stable, &offers, &SERVER)), None, "it still can't");
    }

    #[test]
    fn a_changed_channel_gives_its_newest_build_whichever_number_it_has() {
        let offers = [offer("0.4.0", 2), offer("0.5.0", 2), offer("0.6.0-alpha", 2), offer("2026.12.22-testing.1", 2)];
        let to = |c| version(change(Some(2), c, &offers, &SERVER).ok());
        assert_eq!(to(Channel::Stable).as_deref(), Some("0.5.0"));
        // Nothing is on beta itself, and beta also has what is steadier.
        assert_eq!(to(Channel::Beta).as_deref(), Some("0.5.0"));
        assert_eq!(to(Channel::Alpha).as_deref(), Some("0.6.0-alpha"));
        assert_eq!(to(Channel::Testing).as_deref(), Some("2026.12.22-testing.1"));
        // One that can't be used makes way for the next.
        let mut some = offers.clone();
        some[1].withdrawn = true;
        assert_eq!(version(change(Some(2), Channel::Stable, &some, &SERVER).ok()).as_deref(), Some("0.4.0"));
        some[1] = Offer { api: "7.9", ..offer("0.5.0", 2) };
        assert_eq!(version(change(Some(2), Channel::Stable, &some, &SERVER).ok()).as_deref(), Some("0.4.0"));
        // A dated server goes by its line.
        let dated = Server { version: "2026.12.22-nightly.1", line: Some("0.10"), api: "7.2" };
        assert!(change(None, Channel::Stable, &offers, &dated).is_ok());
        assert!(change(None, Channel::Stable, &offers, &Server { line: Some("0.9"), ..dated }).is_err());
    }

    #[test]
    fn a_channel_that_cant_be_changed_to_says_why() {
        let why = |format, target, offers: &[Offer<'_>]| {
            let e = change(format, target, offers, &SERVER).unwrap_err();
            (serde_json::to_value(&e).unwrap()["why"].as_str().unwrap().to_owned(), e.to_string())
        };
        let stable = offer("0.5.0", 2);
        for (format, target, offers, name, words) in [
            (Some(1), Channel::Nightly, vec![stable.clone()], "nothingPublished", "nothing is published on nightly yet"),
            (None, Channel::Stable, vec![], "nothingPublished", "nothing is published on stable yet"),
            (
                None,
                Channel::Beta,
                vec![Offer { withdrawn: true, ..stable.clone() }],
                "withdrawn",
                "0.5.0 was withdrawn by its publisher, and there is nothing else",
            ),
            (
                None,
                Channel::Stable,
                vec![Offer { api: "7.3", ..stable.clone() }],
                "needsApi",
                "0.5.0 needs module API 7.3, and this server has 7.2",
            ),
            (
                None,
                Channel::Stable,
                vec![Offer { server: ">=0.10.9", ..stable.clone() }],
                "needsServer",
                "0.5.0 runs on servers >=0.10.9, and this one is 0.10.3-alpha",
            ),
            (
                Some(3),
                Channel::Testing,
                vec![offer("2026.12.22-testing.1", 2)],
                "dataTooNew",
                "the data is newer than Testing 2026.12.22.1 can open: it has format 3, and that build opens up to 2",
            ),
            (
                Some(1),
                Channel::Stable,
                vec![Offer { data: None, ..stable.clone() }],
                "dataTooNew",
                "the data is newer than 0.5.0 can open: it has format 1, and that build keeps no data",
            ),
            (
                Some(1),
                Channel::Stable,
                vec![Offer { data: Some(Data { format: 4, migrates_from: 2 }), ..stable.clone() }],
                "dataTooOld",
                "the data is too old for 0.5.0: it has format 1, and that build opens 2 and later",
            ),
        ] {
            assert_eq!(why(format, target, &offers), (name.to_owned(), words.to_owned()));
        }
        // The reason is that of the newest, and data is asked of the build that would be installed.
        let two = [Offer { api: "7.3", ..offer("0.6.0", 1) }, Offer { server: ">=0.11.0", ..offer("0.5.0", 1) }];
        assert_eq!(why(None, Channel::Stable, &two).0, "needsApi");
        let older = [offer("0.6.0", 1), offer("0.5.0", 3)];
        assert_eq!(why(Some(3), Channel::Stable, &older).0, "dataTooNew");
    }
}
