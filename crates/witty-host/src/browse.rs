// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Folders of the computer WittyHost runs on, for the capability `files.browse`. It lists names and
//! sizes, and never opens a file.

use std::path::{Path, PathBuf};
use witty_api::{Problem, host::*};

/// A network path: two slashes or backslashes at the start, or `\\?\UNC\`, which starts so too.
pub fn is_network(path: &str) -> bool {
    let mut c = path.chars();
    matches!((c.next(), c.next()), (Some('/' | '\\'), Some('/' | '\\')))
}

/// What a person who isn't an administrator gets.
pub fn admins_only() -> Problem {
    Problem::new(403, "WM4004", "Only for administrators", "browsing the server's folders is for an administrator")
        .fix("Call it for an administrator, from a route marked x-witty-auth admin.")
}

fn refuse_network(path: &str) -> Problem {
    Problem::new(400, "WM4005", "A network path", format!("{path:?} is on the network, and only this computer's own folders are listed"))
        .fix("Mount the share on this computer and give the path it has here.")
}

/// The drives, and the usual folders.
pub fn places() -> Places {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut drives: Vec<Drive> = disks
        .list()
        .iter()
        .filter(|d| !d.is_removable() || d.total_space() > 0)
        .map(|d| Drive {
            path: d.mount_point().to_string_lossy().into_owned(),
            label: d.name().to_string_lossy().into_owned(),
            free: d.available_space().min(i64::MAX as u64) as i64,
            total: d.total_space().min(i64::MAX as u64) as i64,
        })
        .collect();
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives.dedup_by(|a, b| a.path == b.path);
    let mut folders = Vec::new();
    if let Some(home) = std::env::home_dir() {
        let mut add = |kind: &str, name: &str, p: PathBuf| {
            if p.is_dir() {
                folders.push(Place { kind: kind.into(), name: name.into(), path: p.to_string_lossy().into_owned() });
            }
        };
        add("home", "Home", home.clone());
        for (kind, names) in
            [("media", &["Music", "Pictures", "Videos", "Movies"][..]), ("folder", &["Desktop", "Documents", "Downloads"][..])]
        {
            for n in names {
                add(kind, n, home.join(n));
            }
        }
    }
    Places { drives, folders }
}

fn hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x2 != 0 || name.starts_with('.')
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        name.starts_with('.')
    }
}

/// A folder with nothing in it that is a mount point: where a drive should be, as in a container.
fn empty_mount(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let here = std::fs::metadata(path).ok().map(|m| m.dev());
        let above = path.parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.dev());
        here.is_some() && above.is_some() && here != above
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// A page of a folder.
pub fn folder(q: &ListFolderParams) -> Result<Folder, Problem> {
    if is_network(&q.path) {
        return Err(refuse_network(&q.path));
    }
    let path = Path::new(&q.path);
    if q.path.contains('\0') || !path.is_absolute() {
        return Err(Problem::mismatch("path must be a whole path on this computer"));
    }
    let (limit, offset) = (q.limit.unwrap_or(100).clamp(1, 500) as usize, q.offset.unwrap_or(0).max(0) as usize);
    let none = |note: &str| Folder { path: q.path.clone(), note: Some(note.into()), ..Default::default() };
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Problem::new(404, "WM4001", "It isn't there", format!("there is no folder {:?}", q.path)),
        _ => Problem::mismatch(format!("{:?}: {e}", q.path)),
    })?;
    if !meta.is_dir() {
        return Err(Problem::mismatch(format!("{:?} isn't a folder", q.path)));
    }
    let read = match std::fs::read_dir(path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(none("denied")),
        Err(e) => return Err(Problem::mismatch(format!("{:?}: {e}", q.path))),
    };
    let show = q.show_hidden.unwrap_or(false);
    let mut all = Vec::new();
    for e in read.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(own) = e.path().symlink_metadata() else { continue };
        if !show && hidden(&name, &own) {
            continue;
        }
        let link = own.is_symlink().then(|| match e.path().metadata() {
            Ok(m) if m.is_dir() => "dir",
            Ok(_) => "file",
            Err(_) => "missing",
        });
        let target = if own.is_symlink() { e.path().metadata().unwrap_or(own.clone()) } else { own.clone() };
        let dir = target.is_dir();
        all.push(FolderEntry {
            path: e.path().to_string_lossy().into_owned(),
            dir,
            size: (!dir).then(|| target.len().min(i64::MAX as u64) as i64),
            modified: target.modified().ok().and_then(|t| jiff::Timestamp::try_from(t).ok()),
            hidden: hidden(&name, &own),
            link: link.map(Into::into),
            name,
        });
    }
    if all.is_empty() && empty_mount(path) {
        return Ok(none("empty-mount"));
    }
    all.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.name.cmp(&b.name)));
    let total = all.len();
    let entries: Vec<_> = all.into_iter().skip(offset).take(limit).collect();
    Ok(Folder { path: q.path.clone(), more: offset + entries.len() < total, total: total as i64, entries, note: None })
}
