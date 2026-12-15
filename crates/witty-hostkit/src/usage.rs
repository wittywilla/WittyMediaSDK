// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module uses of the computer.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// What a program uses, with everything it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Memory it holds, in bytes.
    pub memory: u64,
    /// CPU time it has used since it started.
    pub cpu: Duration,
}

struct Looked {
    at: Instant,
    all: HashMap<Pid, (Option<Pid>, Usage)>,
}

/// One look serves every module for this long.
const FRESH: Duration = Duration::from_millis(250);

/// Measures a program and everything it started.
pub fn of(pid: u32) -> Usage {
    static LAST: Mutex<Option<Looked>> = Mutex::new(None);
    let mut last = LAST.lock().expect("never held over a panic");
    if last.as_ref().is_none_or(|l| l.at.elapsed() > FRESH) {
        let mut s = System::new();
        s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_memory().with_cpu().without_tasks());
        let read = |p: &sysinfo::Process| (p.parent(), Usage { memory: p.memory(), cpu: Duration::from_millis(p.accumulated_cpu_time()) });
        *last = Some(Looked { at: Instant::now(), all: s.processes().iter().map(|(id, p)| (*id, read(p))).collect() });
    }
    let all = &last.as_ref().expect("looked above").all;
    let mut sum = Usage::default();
    let mut tree = vec![Pid::from_u32(pid)];
    let mut i = 0;
    while let Some(p) = tree.get(i).copied() {
        if let Some((_, u)) = all.get(&p) {
            sum.memory += u.memory;
            sum.cpu += u.cpu;
        }
        tree.extend(all.iter().filter(|(id, (parent, _))| *parent == Some(p) && !tree.contains(id)).map(|(id, _)| *id).collect::<Vec<_>>());
        i += 1;
    }
    sum
}
