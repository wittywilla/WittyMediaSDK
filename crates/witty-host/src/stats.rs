// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Statistics for the capability `stats.read`: made-up numbers that look like a small server's, so a
//! page that draws them can be tried in Studio and in `witty test`. They come from a fixed seed and
//! change a little with every call of `getStatsNow`, and a person gets what the server's owner would
//! let that person see (`statsViewers`).

use std::time::{SystemTime, UNIX_EPOCH};
use witty_api::{Problem, host::*, module::Person};

/// Who may see statistics besides administrators, as the owner's setting `statsViewers` says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Viewers {
    /// Only administrators.
    Admins,
    /// Administrators and adults: people with none of their features limited.
    Adults,
    /// Everybody signed in. What WittyHost starts with, so a page can be tried as any of its people.
    #[default]
    Everyone,
}

impl Viewers {
    /// Reads the setting's value: `admins`, `adults` or `everyone`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "admins" => Some(Self::Admins),
            "adults" => Some(Self::Adults),
            "everyone" => Some(Self::Everyone),
            _ => None,
        }
    }
}

/// What the host keeps for statistics.
#[derive(Debug, Default)]
pub struct Stats {
    /// Who may look.
    pub viewers: Viewers,
    /// How many readings have been given, which is what makes the numbers move.
    pub readings: u64,
}

/// Every range the history can be asked for, with its length in seconds and the seconds between times.
pub const RANGES: [(&str, i64, i64); 7] = [
    ("15m", 900, 15),
    ("1h", 3600, 60),
    ("6h", 21_600, 300),
    ("24h", 86_400, 900),
    ("7d", 604_800, 3600),
    ("30d", 2_592_000, 14_400),
    ("90d", 7_776_000, 43_200),
];

/// Every series, in the order a server lists them.
pub const SERIES: [&str; 14] = [
    "cpu",
    "memory",
    "swap",
    "netRx",
    "netTx",
    "diskRead",
    "diskWrite",
    "processCpu",
    "rss",
    "heap",
    "goroutines",
    "streams",
    "transcodes",
    "games",
];

/// Every section, with whether it is only for the whole machine.
const SECTIONS: [(&str, &str, bool); 14] = [
    ("server", "Server", false),
    ("cpu", "Processor", true),
    ("temperature", "Temperature", true),
    ("memory", "Memory and swap", true),
    ("gpu", "Graphics", true),
    ("disks", "Disks", true),
    ("diskio", "Disk speed", true),
    ("network", "Network", true),
    ("process", "This server", true),
    ("modules", "Modules", true),
    ("streams", "Streams", false),
    ("games", "Game sessions", false),
    ("libraries", "Libraries", false),
    ("logs", "Log", true),
];

/// The sections a person without the whole machine can have.
fn own(id: &str) -> bool {
    SECTIONS.iter().any(|(s, _, full)| *s == id && !full)
}

fn not_allowed(detail: &str) -> Problem {
    Problem::new(403, "WM4007", "Statistics aren't for this call", detail)
        .fix("Call it from a route a person called, and let that person see statistics (the server's setting statsViewers).")
}

/// What a person may see.
pub fn access(viewers: Viewers, p: &Person) -> StatsAccess {
    let visible = p.admin
        || match viewers {
            Viewers::Admins => false,
            Viewers::Adults => p.limits.is_empty(),
            Viewers::Everyone => true,
        };
    StatsAccess { visible, full: p.admin }
}

/// The person a call acts for, if they may see statistics.
pub fn viewer(viewers: Viewers, person: Option<&Person>) -> Result<(&Person, StatsAccess), Problem> {
    let Some(p) = person else { return Err(not_allowed("this call acts for nobody, and statistics are for a person")) };
    let a = access(viewers, p);
    if !a.visible {
        return Err(not_allowed("the server's owner doesn't let this person see statistics"));
    }
    Ok((p, a))
}

/// What a person who doesn't have the whole machine gets of what is only for it.
fn machine_only() -> Problem {
    Problem::new(403, "WM4004", "Only for administrators", "this is for a person with the whole machine, an administrator")
        .fix("Call it for an administrator, from a route marked x-witty-auth admin.")
}

fn unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A steady wobble between -1 and 1, different for each `k`, that moves with `n`.
fn wobble(n: f64, k: f64) -> f64 {
    ((n * 0.9 + k * 2.7).sin() + (n * 0.37 + k).sin()) / 2.0
}

fn section(id: &str, title: &str, full: bool) -> StatsSection {
    let (available, why) = match id {
        "gpu" => (false, Some("No graphics card here reports its use. NVIDIA needs nvidia-smi, and AMD needs Linux.".to_owned())),
        _ => (true, None),
    };
    StatsSection { id: id.into(), title: title.into(), available, why, full: full.then_some(true) }
}

/// `getStatsCatalog`.
pub fn catalog(viewers: Viewers, person: Option<&Person>) -> Result<StatsCatalog, Problem> {
    let Some(p) = person else { return Err(not_allowed("this call acts for nobody, and statistics are for a person")) };
    let a = access(viewers, p);
    if !a.visible {
        return Ok(StatsCatalog { access: a, sections: vec![], series: vec![], ranges: vec![], every_sec: 2 });
    }
    let (series, sections): (Vec<String>, Vec<StatsSection>) = if a.full {
        (SERIES.map(Into::into).into(), SECTIONS.iter().map(|(i, t, f)| section(i, t, *f)).collect())
    } else {
        (vec![], SECTIONS.iter().filter(|(_, _, f)| !f).map(|(i, t, f)| section(i, t, *f)).collect())
    };
    Ok(StatsCatalog { access: a, sections, series, ranges: RANGES.iter().map(|r| r.0.to_owned()).collect(), every_sec: 2 })
}

fn wanted(asked: Option<&str>, full: bool) -> impl Fn(&str) -> bool {
    let set: Vec<String> = asked.unwrap_or_default().split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    move |id| (full || own(id)) && (set.is_empty() || set.iter().any(|s| s == id))
}

/// `getStatsNow`: one reading, the `n`th the host has made.
pub fn now(viewers: Viewers, person: Option<&Person>, q: &GetStatsNowParams, n: u64) -> Result<StatsNow, Problem> {
    let (p, a) = viewer(viewers, person)?;
    let want = wanted(q.sections.as_deref(), a.full);
    let w = |k: f64| wobble(n as f64, k);
    let gb = 1i64 << 30;
    let mut out = StatsNow { time: unix(), ..Default::default() };
    if want("server") {
        out.server = Some(StatsServer {
            name: a.full.then(|| "Test server".to_owned()),
            version: "0.10.0-alpha".into(),
            os: "linux".into(),
            arch: "amd64".into(),
            uptime_sec: 3 * 86_400 + 4_000 + n as i64 * 2,
            update_available: None,
        });
    }
    if want("streams") {
        out.streams = [
            ("s-1", "1", "Alex (admin)", "Living room TV", "direct", vec![], 8200.0, "Sample film one"),
            ("s-2", "2", "Sam", "Phone", "transcode", vec!["The phone can't play this container.".to_owned()], 3100.0, "Sample film two"),
        ]
        .into_iter()
        .filter(|s| a.full || s.1 == p.id)
        .map(|(id, user_id, user, device, decision, reasons, kbps, title)| StatsStream {
            id: id.into(),
            user_id: user_id.into(),
            user: user.into(),
            device: Some(device.into()),
            r#where: Some("Home network".into()),
            item_id: user_id.parse().ok(),
            title: Some(title.into()),
            decision: decision.into(),
            reasons: reasons.into_iter().map(|r: String| r).collect(),
            width: Some(1920),
            height: Some(1080),
            file_kbps: Some(8200.0),
            sending_kbps: kbps + w(user_id.parse().unwrap_or(0.0)) * 200.0,
            bytes: 1_200_000_000 + n as i64 * (kbps as i64 * 125 * 2),
            started_at: unix() - 1800,
        })
        .collect();
    }
    if want("games") {
        out.games = [("g-1", "3", "Robin", "Sample game")]
            .into_iter()
            .filter(|g| a.full || g.1 == p.id)
            .map(|(id, user_id, user, title)| StatsGame {
                id: id.into(),
                user_id: user_id.into(),
                user: user.into(),
                title: title.into(),
                core: Some("sample-core".into()),
                encoder: Some("h264".into()),
                game_fps: 60.0,
                sent_fps: 59.0 + w(5.0).abs(),
                encode_ms: 4.0 + w(6.0).abs() * 3.0,
                kbps: 12_000.0 + w(7.0) * 500.0,
                dropped_frames: n as i64 / 20,
                width: Some(1280),
                height: Some(720),
                paused: None,
                started_at: unix() - 600,
            })
            .collect();
    }
    if !a.full {
        return Ok(out);
    }
    if want("cpu") || want("temperature") {
        let cores: Vec<f64> = (0..8).map(|c| (30.0 + 25.0 * w(c as f64 + 10.0)).clamp(1.0, 100.0)).collect();
        out.cpu = Some(StatsCpu {
            percent: cores.iter().sum::<f64>() / 8.0,
            cores,
            temps: vec![
                StatsTemperature { name: "Package".into(), celsius: 52.0 + w(20.0) * 6.0 },
                StatsTemperature { name: "Core 0".into(), celsius: 49.0 + w(21.0) * 5.0 },
            ],
        });
    }
    if want("memory") {
        out.memory = Some(StatsMemory {
            total: 16 * gb,
            used: 6 * gb + (w(30.0) * 0.5 * gb as f64) as i64,
            available: 9 * gb,
            swap_total: 2 * gb,
            swap_used: gb / 8,
        });
    }
    if want("disks") || want("diskio") {
        out.disks = vec![
            StatsDisk {
                name: "sda".into(),
                read_rate: (40e6 + w(40.0) * 20e6).max(0.0),
                write_rate: (8e6 + w(41.0) * 4e6).max(0.0),
                busy_percent: Some((22.0 + w(42.0) * 15.0).clamp(0.0, 100.0)),
            },
            StatsDisk {
                name: "sdb".into(),
                read_rate: (120e6 + w(43.0) * 60e6).max(0.0),
                write_rate: 1e6,
                busy_percent: Some((55.0 + w(44.0) * 20.0).clamp(0.0, 100.0)),
            },
        ];
        out.volumes = vec![
            StatsVolume {
                mount: "/".into(),
                device: Some("/dev/sda1".into()),
                r#type: Some("ext4".into()),
                kind: "fixed".into(),
                total: 500 * gb,
                free: 210 * gb,
            },
            StatsVolume {
                mount: "/media".into(),
                device: Some("/dev/sdb1".into()),
                r#type: Some("ext4".into()),
                kind: "fixed".into(),
                total: 8192 * gb,
                free: 600 * gb,
            },
        ];
    }
    if want("network") {
        out.net = vec![StatsNetwork {
            name: "eth0".into(),
            up: true,
            speed_mbps: Some(1000.0),
            rx_rate: (2e6 + w(50.0) * 1e6).max(0.0),
            tx_rate: (11e6 + w(51.0) * 3e6).max(0.0),
            rx_bytes: 90 * gb + n as i64 * 4_000_000,
            tx_bytes: 410 * gb + n as i64 * 22_000_000,
            rx_errs: 0,
            tx_errs: 0,
        }];
    }
    if want("process") {
        out.process = Some(StatsProcess {
            cpu_percent: (3.0 + w(60.0) * 2.0).max(0.1),
            rss: 180_000_000 + (w(61.0) * 8e6) as i64,
            heap_alloc: 70_000_000 + (w(62.0) * 4e6) as i64,
            heap_sys: 120_000_000,
            goroutines: 90 + (w(63.0) * 6.0) as i64,
            threads: Some(24),
            handles: None,
            gc_pause_ms: 0.4 + w(64.0).abs() * 0.3,
            num_gc: 1200 + n as i64 / 5,
            uptime_sec: 3 * 86_400 + 4_000 + n as i64 * 2,
        });
    }
    if want("modules") {
        out.modules = vec![
            StatsModule {
                id: "wittystats".into(),
                name: "WittyStats".into(),
                version: "1.0.0".into(),
                latest: None,
                phase: Some("running".into()),
                error: None,
                installed: true,
            },
            StatsModule {
                id: "wittyphotos".into(),
                name: "WittyPhotos".into(),
                version: "0.8.0".into(),
                latest: Some("0.9.0".into()),
                phase: Some("running".into()),
                error: None,
                installed: true,
            },
        ];
    }
    if want("streams") {
        out.transcodes = Some(StatsTranscodes { active: 1, max: 4 });
        out.tasks = Some(StatsTasks { active: 1, queued: 2, paused: 0, percent: (40.0 + n as f64).min(99.0) });
    }
    Ok(out)
}

/// `getStatsHistory`. The numbers are the same on every call; only the times move with the clock.
pub fn history(viewers: Viewers, person: Option<&Person>, q: &GetStatsHistoryParams) -> Result<StatsHistory, Problem> {
    let (_, a) = viewer(viewers, person)?;
    if !a.full {
        return Err(machine_only());
    }
    let Some(&(_, span, step)) = RANGES.iter().find(|r| r.0 == q.range) else {
        return Err(Problem::mismatch(format!("range must be one of {}", RANGES.map(|r| r.0).join(", "))));
    };
    let asked: Vec<&str> = q.series.as_deref().unwrap_or_default().split(',').filter(|s| !s.is_empty()).collect();
    if let Some(bad) = asked.iter().find(|s| !SERIES.contains(s)) {
        return Err(Problem::mismatch(format!("unknown series {bad:?}: getStatsCatalog lists them")));
    }
    let names: Vec<&str> = if asked.is_empty() { SERIES.to_vec() } else { asked };
    let to = unix() / step * step;
    let from = to - span;
    let times: Vec<i64> = (0..=span / step).map(|i| from + i * step).collect();
    let mut series = std::collections::BTreeMap::new();
    let mut peak = std::collections::BTreeMap::new();
    for name in names {
        let k = SERIES.iter().position(|s| *s == name).unwrap_or(0) as f64;
        let (base, swing) = match name {
            "cpu" | "processCpu" => (35.0, 20.0),
            "memory" => (45.0, 5.0),
            "swap" => (5.0, 1.0),
            "netRx" | "netTx" => (5e6, 3e6),
            "diskRead" | "diskWrite" => (30e6, 20e6),
            "rss" | "heap" => (1.5e8, 2e7),
            "goroutines" => (90.0, 10.0),
            _ => (2.0, 1.5),
        };
        let values: Vec<f64> = (0..times.len()).map(|i| (base + swing * wobble(i as f64 * 0.4, k)).max(0.0)).collect();
        if matches!(name, "cpu" | "netRx" | "netTx" | "diskRead" | "diskWrite") {
            peak.insert(name.to_owned(), values.iter().map(|v| v * 1.3).collect());
        }
        series.insert(name.to_owned(), values);
    }
    Ok(StatsHistory { from, to, step_sec: step, times, series, peak })
}

/// `getStatsDrives`.
pub fn drives(viewers: Viewers, person: Option<&Person>) -> Result<StatsDrives, Problem> {
    let (_, a) = viewer(viewers, person)?;
    if !a.full {
        return Err(machine_only());
    }
    Ok(StatsDrives {
        drives: vec![
            StatsDriveHealth {
                mount: "/".into(),
                checked: true,
                bad: Some(false),
                lines: vec!["SMART overall-health: PASSED".into()],
                note: None,
            },
            StatsDriveHealth {
                mount: "/media".into(),
                checked: false,
                bad: None,
                lines: vec![],
                note: Some("smartctl isn't installed.".into()),
            },
        ],
    })
}

/// `getStatsReport`, for the libraries `libraries` lists (id, name, kind).
pub fn report(viewers: Viewers, person: Option<&Person>, libraries: &[(String, String, String)]) -> Result<StatsReport, Problem> {
    let (_, a) = viewer(viewers, person)?;
    let gb = 1i64 << 30;
    let now = unix();
    let mut out = StatsReport {
        generated_at: now,
        libraries: libraries
            .iter()
            .enumerate()
            .map(|(i, (_, name, kind))| StatsReportLibrary {
                id: i as i64 + 1,
                name: name.clone(),
                r#type: kind.clone(),
                items: 120 * (i as i64 + 1),
                bytes: 40 * gb * (i as i64 + 1),
                missing: i64::from(i == 0),
                last_scan_at: Some(now - 3600),
            })
            .collect(),
        by_type: vec![
            StatsReportCount { name: "movie".into(), items: 120, bytes: 1500 * gb },
            StatsReportCount { name: "track".into(), items: 240, bytes: 12 * gb },
        ],
        codecs: vec![
            StatsReportCount { name: "h264".into(), items: 90, bytes: 900 * gb },
            StatsReportCount { name: "hevc".into(), items: 30, bytes: 600 * gb },
        ],
        resolutions: vec![
            StatsReportCount { name: "1080p".into(), items: 70, bytes: 800 * gb },
            StatsReportCount { name: "4K".into(), items: 20, bytes: 500 * gb },
            StatsReportCount { name: "720p".into(), items: 30, bytes: 200 * gb },
        ],
        most_watched: vec![
            StatsReportWatched { item_id: 1, title: "Sample film one".into(), seconds: 36_000, people: 3 },
            StatsReportWatched { item_id: 2, title: "Sample film two".into(), seconds: 18_000, people: 2 },
        ],
        ..Default::default()
    };
    if a.full {
        out.duplicates = Some(StatsReportDuplicates {
            groups: 2,
            wasted_bytes: 25 * gb,
            top: vec![StatsReportDupe { title: "Sample film three".into(), year: Some(2003), copies: 2, bytes: 30 * gb, wasted: 15 * gb }],
        });
        out.savings = Some(StatsReportSavings { items: 12, bytes: 200 * gb, estimated_saved: 70 * gb });
        out.scans =
            vec![StatsReportScan { library: "Movies".into(), state: "done".into(), files: 120, took_sec: 42, finished_at: now - 3600 }];
        out.database = Some(StatsReportDatabase { bytes: 90_000_000, wal_bytes: 4_000_000 });
        out.caches = vec![StatsReportCache { name: "Pictures".into(), bytes: 2 * gb, files: 5000, partial: None }];
        out.logs = (0..24)
            .map(|h| StatsReportLogHour { hour: now / 3600 * 3600 - h * 3600, warnings: h % 5, errors: i64::from(h == 3) })
            .collect();
        out.bandwidth = vec![
            StatsReportBandwidth { user_id: "1".into(), user: "Alex (admin)".into(), bytes: 80 * gb },
            StatsReportBandwidth { user_id: "2".into(), user: "Sam".into(), bytes: 20 * gb },
        ];
        out.peak = Some(StatsReportPeak { streams: 3, at: Some(now - 7200) });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, admin: bool, limits: &[&str]) -> Person {
        Person {
            id: id.into(),
            name: format!("p{id}"),
            admin,
            limits: limits.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn adults_are_people_with_nothing_limited() {
        let (adult, child, admin) = (person("2", false, &[]), person("3", false, &["explicit"]), person("1", true, &[]));
        for (v, who, visible, full) in [
            (Viewers::Admins, &adult, false, false),
            (Viewers::Adults, &adult, true, false),
            (Viewers::Adults, &child, false, false),
            (Viewers::Everyone, &child, true, false),
            (Viewers::Admins, &admin, true, true),
            (Viewers::Adults, &admin, true, true),
        ] {
            assert_eq!(access(v, who), StatsAccess { visible, full }, "{v:?} {}", who.name);
        }
        assert_eq!(Viewers::parse("adults"), Some(Viewers::Adults));
        assert_eq!(Viewers::parse("all"), None);
        let told = catalog(Viewers::Adults, Some(&child)).unwrap();
        assert_eq!((told.access.visible, told.sections.len(), told.ranges.len()), (false, 0, 0), "told so, nothing more");
        assert_eq!(catalog(Viewers::Adults, Some(&adult)).unwrap().sections.len(), 4);
        assert_eq!(catalog(Viewers::Adults, None).unwrap_err().code, "WM4007", "nobody");
    }

    #[test]
    fn readings_are_the_same_for_the_same_count_and_move_between() {
        let admin = person("1", true, &[]);
        let q = GetStatsNowParams { sections: Some("cpu".into()) };
        let at = |n| now(Viewers::Everyone, Some(&admin), &q, n).unwrap().cpu.unwrap().percent;
        assert_eq!(at(4), at(4));
        assert_ne!(at(4), at(5));
        assert!((0.0..=100.0).contains(&at(1_000_000)));
    }
}
