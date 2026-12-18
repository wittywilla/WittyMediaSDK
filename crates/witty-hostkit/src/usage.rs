// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module uses of the computer.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// What a program uses, with everything it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Memory it holds, in bytes: what it would take to run it without any swapped out or
    /// compressed, as a busy computer does with the memory of idle programs.
    pub memory: u64,
    /// The most it held since it started. Windows has only what was seen when it was measured.
    pub peak: u64,
    /// CPU time it has used since it started.
    pub cpu: Duration,
}

struct Looked {
    at: Instant,
    all: HashMap<Pid, (Option<Pid>, Usage)>,
}

/// The memory a program holds now and the most it held, where the system says more than sysinfo:
/// what is resident leaves out what was swapped out or compressed.
#[cfg(target_os = "macos")]
fn memory(pid: Pid) -> Option<(u64, u64)> {
    use libproc::libproc::pid_rusage::{RUsageInfoV4, pidrusage};
    let u = pidrusage::<RUsageInfoV4>(pid.as_u32().try_into().ok()?).ok()?;
    Some((u.ri_phys_footprint, u.ri_lifetime_max_phys_footprint))
}

#[cfg(target_os = "linux")]
fn memory(pid: Pid) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let of = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    };
    let now = of("VmRSS")? + of("VmSwap").unwrap_or(0);
    Some((now, of("VmHWM").unwrap_or(0).max(now)))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn memory(_: Pid) -> Option<(u64, u64)> {
    None
}

/// One look serves every module for this long.
const FRESH: Duration = Duration::from_millis(250);

/// Measures a program and everything it started. It scans every process, so async code runs it
/// through `spawn_blocking`.
pub fn of(pid: u32) -> Usage {
    static LAST: Mutex<Option<Arc<Looked>>> = Mutex::new(None);
    static SCANNING: Mutex<()> = Mutex::new(());
    // The lock is only held to take or store the look, never while the system is scanned.
    let last = LAST.lock().expect("never held over a panic").clone();
    let looked = match last {
        Some(l) if l.at.elapsed() <= FRESH => l,
        // One scan at a time: a slow one is not waited for by everything else, which takes the
        // look before it, or nothing the first time.
        stale => match SCANNING.try_lock() {
            Err(_) => stale.unwrap_or_else(|| Arc::new(Looked { at: Instant::now(), all: HashMap::new() })),
            Ok(_scanning) => {
                let mut s = System::new();
                s.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    ProcessRefreshKind::nothing().with_memory().with_cpu().without_tasks(),
                );
                // On Windows this is the memory committed to it. Elsewhere it is the address space, which says nothing.
                let seen = |p: &sysinfo::Process| if cfg!(windows) { p.virtual_memory() } else { p.memory() };
                let read = |p: &sysinfo::Process| {
                    (p.parent(), Usage { memory: seen(p), peak: seen(p), cpu: Duration::from_millis(p.accumulated_cpu_time()) })
                };
                let looked = Arc::new(Looked { at: Instant::now(), all: s.processes().iter().map(|(id, p)| (*id, read(p))).collect() });
                *LAST.lock().expect("never held over a panic") = Some(looked.clone());
                looked
            }
        },
    };
    let all = &looked.all;
    let mut sum = Usage::default();
    let mut tree = vec![Pid::from_u32(pid)];
    let mut i = 0;
    while let Some(p) = tree.get(i).copied() {
        if let Some((_, u)) = all.get(&p) {
            let (now, peak) = memory(p).unwrap_or((u.memory, u.peak));
            sum.memory += now;
            sum.peak += peak;
            sum.cpu += u.cpu;
        }
        tree.extend(all.iter().filter(|(id, (parent, _))| *parent == Some(p) && !tree.contains(id)).map(|(id, _)| *id).collect::<Vec<_>>());
        i += 1;
    }
    sum
}
