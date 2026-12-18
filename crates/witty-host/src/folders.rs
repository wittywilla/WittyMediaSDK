// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which folders a module may be given to write to.

use std::path::{Path, PathBuf};

/// Folders that are never written to, nor anything inside them.
const SYSTEM_TREES: &[&str] = &[
    "/etc",
    "/usr",
    "/bin",
    "/sbin",
    "/lib",
    "/lib32",
    "/lib64",
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/system",
    "/library",
    "/applications",
    "/private/etc",
    "c:/windows",
    "c:/program files",
    "c:/program files (x86)",
    "c:/programdata",
];

/// Folders that hold other people's folders: never written to themselves, though a folder inside
/// them may be.
const SYSTEM_PLACES: &[&str] = &["/home", "/users", "/volumes", "/mnt", "/media", "/var", "/opt", "/root", "/private"];

/// A path in one form to compare: slashes forward, `.` and `..` resolved, no slash at the end and
/// lower case, since the computers that matter most don't tell cases apart.
fn norm(p: &str) -> String {
    let p = p.trim().replace('\\', "/");
    let (drive, rest) = match p.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => (format!("{}:", d.to_ascii_lowercase() as char), &p[2..]),
        _ => (String::new(), &p[..]),
    };
    let mut parts: Vec<&str> = vec![];
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            n => parts.push(n),
        }
    }
    format!("{drive}/{}", parts.join("/")).to_lowercase()
}

fn is_root(n: &str) -> bool {
    n == "/" || (n.len() == 3 && n.ends_with(":/"))
}

fn within(child: &str, parent: &str) -> bool {
    child == parent || (is_root(parent) && child.starts_with(parent)) || child.strip_prefix(parent).is_some_and(|r| r.starts_with('/'))
}

/// The forms of a path to check: as written, and with links followed when it is there.
fn forms(p: &str) -> Vec<String> {
    let mut all = vec![norm(p)];
    if let Ok(c) = Path::new(p).canonicalize() {
        all.push(norm(&c.to_string_lossy()));
    }
    all
}

/// Says why a folder can't be written to, when it can't: it is a system folder, one of the
/// server's own or a library's, or has one inside it.
pub fn refuse(path: &str, own: &[PathBuf], libraries: &[&str]) -> Option<&'static str> {
    let theirs = |list: &[PathBuf]| list.iter().flat_map(|p| forms(&p.to_string_lossy())).collect::<Vec<_>>();
    let (own, libs): (Vec<String>, Vec<String>) = (theirs(own), libraries.iter().flat_map(|l| forms(l)).collect());
    let touches = |f: &str, set: &[String]| set.iter().any(|o| within(f, o) || within(o, f));
    for f in forms(path) {
        if is_root(&f) {
            return Some("the root of a drive");
        }
        if SYSTEM_PLACES.contains(&f.as_str()) || SYSTEM_TREES.iter().any(|s| within(&f, s)) {
            return Some("a system folder");
        }
        if touches(&f, &own) {
            return Some("the server's own folder, or has it inside");
        }
        if touches(&f, &libs) {
            return Some("a library's folder, or has one inside");
        }
    }
    None
}

/// The free and total bytes of the volume a folder is on, as the computer says: the folder, or the
/// nearest one above it that is there (a folder to be made is on the same volume), and the mounted
/// volume whose path is the longest start of it. Nothing if the computer names no such volume.
pub fn space(path: &str) -> Option<(u64, u64)> {
    let real = Path::new(path.trim()).ancestors().find_map(|a| a.canonicalize().ok())?;
    #[cfg(windows)]
    let real = {
        // canonicalize gives \\?\C:\…, and volumes are named C:\.
        let s = real.to_string_lossy();
        s.strip_prefix(r"\\?\").filter(|r| !r.starts_with("UNC")).map_or(real.clone(), PathBuf::from)
    };
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let on = disks.list().iter().filter(|d| real.starts_with(d.mount_point())).max_by_key(|d| d.mount_point().as_os_str().len())?;
    Some((on.available_space(), on.total_space()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_own_and_library_folders_are_refused() {
        let own = [PathBuf::from("/srv/witty/keep"), PathBuf::from("/srv/witty/modules/tv")];
        let libs = ["/media/films"];
        for bad in [
            "/",
            "C:\\",
            "/etc",
            "/etc/cron.d",
            "/usr/local/bin",
            "/System/Library",
            "c:\\WINDOWS\\system32",
            "C:/Program Files/App",
            "/home",
            "/etc/../etc/x",
            "/srv/witty/keep",
            "/srv/witty/keep/data/dvr",
            "/srv/witty",
            "/srv/witty/modules/tv/",
            "/media/films",
            "/media/films/recordings",
            "/media",
        ] {
            assert!(refuse(bad, &own, &libs).is_some(), "{bad}");
        }
        for fine in ["/recordings", "/home/alex/dvr", "D:\\Recordings", "/srv/dvr", "/media/dvr", "/tmp/witty-test/dvr", "/etcetera/x"] {
            assert_eq!(refuse(fine, &own, &libs), None, "{fine}");
        }
    }
}
