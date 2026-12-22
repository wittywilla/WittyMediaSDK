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

/// A run of a program that has limits of its own: the program and everything it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    /// Which of the names it is.
    pub program: usize,
    /// Its process.
    pub pid: u32,
    /// All its processes, itself included.
    pub members: Vec<u32>,
}

/// Splits a module's processes into its own and the runs of the named programs. `root` is the
/// module's own process, and never one of them. A run inside another counts by itself.
pub(crate) fn split(root: u32, members: &[u32], names: &[&str]) -> (Vec<u32>, Vec<Run>) {
    if names.is_empty() {
        return (members.to_vec(), Vec::new());
    }
    share(root, &who(members), names)
}

/// A process: its number, its parent's, and its program's name with no folder and no `.exe`.
type Who = (u32, Option<u32>, String);

fn share(root: u32, all: &[Who], names: &[&str]) -> (Vec<u32>, Vec<Run>) {
    let program = |w: &Who| if w.0 == root { None } else { names.iter().position(|n| *n == w.2) };
    let mut runs: Vec<Run> = all.iter().filter_map(|w| Some(Run { program: program(w)?, pid: w.0, members: Vec::new() })).collect();
    let mut own = Vec::new();
    for w in all {
        // Up to the nearest program with limits. The count ends a walk round a reused number.
        let (mut at, mut left) = (Some(w), all.len());
        while let Some(x) = at.filter(|x| program(x).is_none() && left > 0) {
            left -= 1;
            at = x.1.filter(|p| *p != x.0).and_then(|p| all.iter().find(|y| y.0 == p));
        }
        match at.filter(|x| program(x).is_some()).and_then(|x| runs.iter_mut().find(|r| r.pid == x.0)) {
            Some(r) => r.members.push(w.0),
            None => own.push(w.0),
        }
    }
    (own, runs)
}

/// The name of a program's file, with no folder and no `.exe`.
fn stem(path: &std::path::Path) -> String {
    // Linux says so of a file that was replaced while it runs.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.strip_suffix(" (deleted)").unwrap_or(&name);
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

#[cfg(target_os = "linux")]
fn who(pids: &[u32]) -> Vec<Who> {
    pids.iter()
        .map(|p| {
            let stat = std::fs::read_to_string(format!("/proc/{p}/stat")).unwrap_or_default();
            // After the name, which may hold brackets: the state, then the parent.
            let parent = stat.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().nth(1)?.parse().ok());
            (*p, parent, std::fs::read_link(format!("/proc/{p}/exe")).map(|e| stem(&e)).unwrap_or_default())
        })
        .collect()
}

#[cfg(any(target_os = "macos", windows))]
fn who(pids: &[u32]) -> Vec<Who> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let ids: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    // With no names, all of them count as the module's own, against its budget: none goes unmeasured.
    let Ok(mut s) = System::new() else { return pids.iter().map(|p| (*p, None, String::new())).collect() };
    let kind = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always).without_tasks();
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&ids), true, kind);
    pids.iter()
        .zip(&ids)
        .filter_map(|(p, id)| {
            let q = s.process(*id)?;
            // Windows lists each process with its file's whole name, also one that is ending, whose
            // path can't be read any more. macOS cuts the name short.
            let exe = q.exe().filter(|_| !cfg!(windows));
            let name = exe.map_or_else(|| stem(q.name().as_ref()), stem);
            Some((*p, q.parent().map(Pid::as_u32), name))
        })
        .collect()
}

/// Ends one process at once.
#[cfg(unix)]
pub(crate) fn end(pid: u32) {
    if let Some(p) = i32::try_from(pid).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
    }
}

/// Gives one process the lowest priority.
#[cfg(unix)]
pub(crate) fn lower(pid: u32) {
    if let Some(p) = i32::try_from(pid).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::setpriority_process(Some(p), 19);
    }
}

#[cfg(windows)]
pub(crate) fn end(pid: u32) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let id = Pid::from_u32(pid);
    let Ok(mut s) = System::new() else { return };
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&[id]), true, ProcessRefreshKind::nothing());
    if let Some(p) = s.process(id) {
        p.kill();
    }
}

#[cfg(windows)]
pub(crate) fn lower(_: u32) {}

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
    let Ok(mut s) = System::new() else { return vec![pid] };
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
    let Ok(mut s) = System::new() else { return vec![(Duration::ZERO, None); ids.len()] };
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

    #[test]
    fn a_programs_run_is_taken_out_of_the_modules_own_with_what_it_started() {
        let w = |p: u32, of: u32, n: &str| (p, Some(of), n.to_owned());
        // main(1) starts ffmpeg(2), a runner(3) that starts a core(4) and an ffmpeg(5), a shell(6) with a runner(7).
        let all = [
            w(1, 0, "runner"),
            w(2, 1, "ffmpeg"),
            w(3, 1, "runner"),
            w(4, 3, "core"),
            w(5, 3, "ffmpeg"),
            w(6, 1, "sh"),
            w(7, 6, "runner"),
            w(8, 8, "loop"),
        ];
        let (own, runs) = share(1, &all, &["runner"]);
        assert_eq!(own, [1, 2, 6, 8], "main itself never counts as a program, whatever its name");
        let run = |pid, members: &[u32]| Run { program: 0, pid, members: members.to_vec() };
        assert_eq!(runs, [run(3, &[3, 4, 5]), run(7, &[7])]);
        let (own, runs) = share(1, &all, &["runner", "ffmpeg"]);
        assert_eq!(own, [1, 6, 8]);
        assert_eq!(
            runs.iter().map(|r| (r.program, r.pid, r.members.len())).collect::<Vec<_>>(),
            [(1, 2, 1), (0, 3, 2), (1, 5, 1), (0, 7, 1)]
        );
        assert_eq!(split(1, &[1, 2], &[]), (vec![1, 2], vec![]));
        assert_eq!(stem("/a/b/game-runner (deleted)".as_ref()), "game-runner");
        assert_eq!(stem("runner.exe".as_ref()), "runner");
    }

    /// The process and all that name it as their parent, with when each started: why one was or
    /// wasn't counted as its child.
    fn named_as_parent(pid: u32) -> Vec<(u32, u64, String)> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let mut s = System::new().expect("this system lists its processes");
        s.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().without_tasks());
        let of = Pid::from_u32(pid);
        let near = s.processes().iter().filter(|(id, q)| **id == of || q.parent() == Some(of));
        near.map(|(id, q)| (id.as_u32(), q.start_time(), q.name().to_string_lossy().into_owned())).collect()
    }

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
        assert!(tree.len() > 1, "{tree:?}, {cpu:?}, ended {:?}, {:?}", parent.try_wait(), named_as_parent(id));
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
