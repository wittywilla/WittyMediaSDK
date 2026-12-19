// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module uses of the computer.

use std::time::Duration;

/// What a program uses, with everything it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Memory it holds, in bytes: what it would take to run it without any swapped out or
    /// compressed, as a busy computer does with the memory of idle programs.
    pub memory: u64,
    /// The most it held since it started. Outside Windows that is only what was seen when it was measured.
    pub peak: u64,
    /// CPU time it has used since it started.
    pub cpu: Duration,
}

/// The memory a program holds now and the most it held, where the system says more than sysinfo:
/// what is resident leaves out what was swapped out or compressed.
#[cfg(target_os = "macos")]
fn memory(pid: u32) -> Option<(u64, u64)> {
    use libproc::libproc::pid_rusage::{RUsageInfoV4, pidrusage};
    let u = pidrusage::<RUsageInfoV4>(pid.try_into().ok()?).ok()?;
    Some((u.ri_phys_footprint, u.ri_lifetime_max_phys_footprint))
}

#[cfg(target_os = "linux")]
fn memory(pid: u32) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let of = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
        Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    };
    let now = of("VmRSS")? + of("VmSwap").unwrap_or(0);
    Some((now, of("VmHWM").unwrap_or(0).max(now)))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn memory(_: u32) -> Option<(u64, u64)> {
    None
}

/// Measures a program and everything it started, looking only at those and never at the CPU and
/// memory of the other processes of the computer.
pub fn of(pid: u32) -> Usage {
    of_these(&tree(pid))
}

/// Measures these processes together: a program and what it started, as the caller knows them
/// (on Windows, the processes of its job).
pub fn of_these(tree: &[u32]) -> Usage {
    let mut sum = Usage::default();
    for (p, (cpu, held)) in tree.iter().zip(read(tree)) {
        let Some((now, peak)) = memory(*p).or(held) else { continue };
        sum.memory += now;
        sum.peak += peak;
        sum.cpu += cpu;
    }
    sum
}

/// A program and everything it started, down to the last.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn tree(pid: u32) -> Vec<u32> {
    let mut tree = vec![pid];
    let mut i = 0;
    while let Some(p) = tree.get(i).copied() {
        i += 1;
        for child in children(p) {
            if !tree.contains(&child) {
                tree.push(child);
            }
        }
    }
    tree
}

/// Windows has no list of what a process started, only each one's parent, and that is a number
/// kept from when it started: Windows gives a number out again soon after its process ends, so a
/// process whose parent ended long ago can name ours. A child counts only when it started after
/// its parent did. The host measures a module by its job instead ([`of_these`]); this is for a
/// program outside one.
#[cfg(windows)]
pub(crate) fn tree(pid: u32) -> Vec<u32> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    let mut s = System::new();
    s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks());
    let mut tree = vec![pid];
    let mut i = 0;
    while let Some(p) = tree.get(i).copied() {
        i += 1;
        let of = sysinfo::Pid::from_u32(p);
        let Some(born) = s.process(of).map(sysinfo::Process::start_time) else { continue };
        tree.extend(
            s.processes()
                .iter()
                .filter(|(id, q)| q.parent() == Some(of) && q.start_time() >= born && !tree.contains(&id.as_u32()))
                .map(|(id, _)| id.as_u32())
                .collect::<Vec<_>>(),
        );
    }
    tree
}

/// What a process started, found without looking at any other.
#[cfg(target_os = "linux")]
fn children(pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
    let mut found = Vec::new();
    for t in tasks.flatten() {
        if let Ok(text) = std::fs::read_to_string(t.path().join("children")) {
            found.extend(text.split_whitespace().filter_map(|c| c.parse::<u32>().ok()));
        }
    }
    found
}

/// The CPU time of each of these processes, in order. Linux has no other memory to give.
#[cfg(target_os = "linux")]
fn read(pids: &[u32]) -> Vec<(Duration, Option<(u64, u64)>)> {
    pids.iter().map(|p| (cpu_time(*p), None)).collect()
}

/// The CPU time one process has used, from its `stat` line: user and system time in clock ticks,
/// the 14th and 15th fields, counted after the name, which may hold spaces and brackets.
#[cfg(target_os = "linux")]
fn cpu_time(pid: u32) -> Duration {
    let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else { return Duration::ZERO };
    let Some((_, rest)) = text.rsplit_once(')') else { return Duration::ZERO };
    let mut f = rest.split_whitespace().skip(11).map(|v| v.parse::<u64>().unwrap_or(0));
    let ticks = f.next().unwrap_or(0) + f.next().unwrap_or(0);
    Duration::from_secs_f64(ticks as f64 / rustix::param::clock_ticks_per_second() as f64)
}

/// What a process started. macOS lists them for the one process.
#[cfg(target_os = "macos")]
fn children(pid: u32) -> Vec<u32> {
    use libproc::processes::{ProcFilter, pids_by_type};
    pids_by_type(ProcFilter::ByParentProcess { ppid: pid }).unwrap_or_default()
}

/// The CPU time of each of these processes, in order, and on Windows what each has committed
/// too. Only these are refreshed, which is where sysinfo knows the units the system counts in.
#[cfg(any(target_os = "macos", windows))]
fn read(pids: &[u32]) -> Vec<(Duration, Option<(u64, u64)>)> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let ids: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    let mut s = System::new();
    let kind = ProcessRefreshKind::nothing().with_cpu().without_tasks();
    // On Windows this is the memory committed to it. Elsewhere sysinfo has only the address space.
    let kind = if cfg!(windows) { kind.with_memory() } else { kind };
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&ids), true, kind);
    ids.iter()
        .map(|id| {
            let p = s.process(*id);
            let held = p.filter(|_| cfg!(windows)).map(|p| (p.virtual_memory(), p.virtual_memory()));
            (p.map_or(Duration::ZERO, |p| Duration::from_millis(p.accumulated_cpu_time())), held)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    /// A parent that does nothing but wait, with a child that burns CPU: the parent's measure
    /// must hold the child's time.
    #[test]
    fn a_parents_cpu_includes_its_childs() {
        #[cfg(unix)]
        let mut command = Command::new("sh");
        #[cfg(unix)]
        command.args(["-c", "sh -c 'while :; do :; done' & wait"]);
        #[cfg(windows)]
        let mut command = Command::new("cmd");
        #[cfg(windows)]
        command.args(["/c", "powershell -NoProfile -Command \"while($true){}\""]);
        let mut parent = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let id = parent.id();
        let mut cpu = Duration::ZERO;
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(50));
            cpu = of(id).cpu;
            if cpu >= Duration::from_millis(300) {
                break;
            }
        }
        let tree = tree(id);
        assert!(tree.len() > 1, "{tree:?}");
        for p in tree.iter().rev() {
            #[cfg(unix)]
            let _ = Command::new("kill").args(["-9", &p.to_string()]).status();
            #[cfg(windows)]
            let _ = Command::new("taskkill").args(["/F", "/PID", &p.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        parent.wait().unwrap();
        assert!(cpu >= Duration::from_millis(300), "{cpu:?}");
    }
}
