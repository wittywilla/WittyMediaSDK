// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Folders of the computer WittyHost runs on, for the capability `files.browse`. It lists names and
//! sizes, and never opens a file.

use std::path::{Path, PathBuf};
use witty_api::{Problem, host::*};

/// A network path: two slashes or backslashes at the start (spaces before them don't matter, as the
/// folder is read without them), which `\\?\UNC\` and `\\.\UNC\` start with too. The one exception
/// is Windows' own long form of a drive's path, `\\?\C:\…` or `\\.\C:\…`, which is this computer's:
/// Windows gives temporary and canonical paths that way.
pub fn is_network(path: &str) -> bool {
    let p: String = path.trim().chars().map(|c| if c == '/' { '\\' } else { c }).collect();
    if !p.starts_with("\\\\") {
        return false;
    }
    let rest = p.strip_prefix("\\\\?\\").or_else(|| p.strip_prefix("\\\\.\\"));
    !rest.is_some_and(|r| {
        let b = r.as_bytes();
        b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || b[2] == b'\\')
    })
}

/// Names nobody keeps media in, on any system: dot-files, `$` folders and what Windows keeps for itself.
pub fn hidden_name(name: &str) -> bool {
    if name.starts_with('.') || name.starts_with('$') {
        return true;
    }
    matches!(
        name.to_lowercase().as_str(),
        "system volume information" | "recovery" | "config.msi" | "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "dumpstack.log.tmp"
    )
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
    let disks = sysinfo::Disks::new_with_refreshed_list().ok();
    let mut drives: Vec<Drive> = disks
        .iter()
        .flat_map(|d| d.iter())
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
        meta.file_attributes() & 0x2 != 0 || hidden_name(name)
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        hidden_name(name)
    }
}

/// What the host knows about the computer it runs on, which the checks of a folder that can't be read
/// are made against. Tests give their own.
#[derive(Debug, Clone)]
pub struct Env {
    /// The server runs in a container (Docker, Podman and the like), where a folder it can't read is
    /// most often a user and group mapping that doesn't match the folder's owner.
    pub container: bool,
    /// Linux's list of this process's mounts; other systems have none to read, and the device check is all there is.
    pub mounts: PathBuf,
    /// The user, the group and the other groups the server runs as, when they can be found.
    pub me: Option<(u32, u32, Vec<u32>)>,
}

impl Env {
    /// This computer.
    pub fn real() -> Env {
        Env { container: in_container(), mounts: "/proc/self/mountinfo".into(), me: me() }
    }
}

/// Whether this runs in a container. The host may say so (`WITTYMODULE_CONTAINER`, or `WMS_DOCKER=1` from
/// WittyMediaServer's image); the files container engines leave at the root tell it otherwise.
pub fn in_container() -> bool {
    let files = Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists();
    container_by(std::env::var_os("WITTYMODULE_CONTAINER").as_deref(), std::env::var_os("WMS_DOCKER").as_deref(), files)
}

fn container_by(wittymodule: Option<&std::ffi::OsStr>, wms_docker: Option<&std::ffi::OsStr>, files: bool) -> bool {
    wittymodule.is_some_and(|v| !v.is_empty()) || wms_docker.is_some_and(|v| v == "1") || files
}

/// The effective user and group this process runs as, and its other groups, from `/proc` (Linux only).
fn me() -> Option<(u32, u32, Vec<u32>)> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        text.lines().find_map(|l| l.strip_prefix(name)).map(|v| v.split_whitespace().map(|n| n.parse::<u32>().ok()).collect::<Vec<_>>())
    };
    let uid = *field("Uid:")?.get(1)?;
    let gid = *field("Gid:")?.get(1)?;
    let groups = field("Groups:").unwrap_or_default().into_iter().flatten().filter(|g| Some(*g) != gid).collect();
    Some((uid?, gid?, groups))
}

/// File systems that hold no one's media: an empty one of these is empty by design.
const SYSTEM_FS: &[&str] = &[
    "tmpfs",
    "ramfs",
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "mqueue",
    "cgroup",
    "cgroup2",
    "securityfs",
    "debugfs",
    "tracefs",
    "pstore",
    "bpf",
    "configfs",
    "fusectl",
    "hugetlbfs",
];

/// Undoes the mount table's octal escapes (`\040` for a space).
pub fn unescape_mount(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 4]).ok().and_then(|o| u8::from_str_radix(o, 8).ok())
        {
            out.push(v);
            i += 4;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `p` is a mount point in the table, and what file system is mounted there. The table names
/// folders with links resolved. The last line for a folder is what is mounted on top, and is what shows.
fn in_mount_table(table: &Path, p: &Path) -> (bool, String) {
    let p = p.canonicalize().unwrap_or_else(|_| p.to_owned());
    let Ok(text) = std::fs::read_to_string(table) else { return (false, String::new()) };
    let (mut found, mut fstype) = (false, String::new());
    for line in text.lines() {
        // id parent major:minor root mount-point options [optional...] - fstype source options
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 5 || Path::new(&unescape_mount(f[4])) != p {
            continue;
        }
        found = true;
        fstype = f.iter().position(|x| *x == "-").and_then(|i| f.get(i + 1)).map(|t| (*t).to_owned()).unwrap_or_default();
    }
    (found, fstype)
}

/// Whether a folder is where something is mounted that could hold media: named in the mount table, or
/// on another device than its parent. Memory and system file systems don't count.
fn is_mount(env: &Env, path: &Path) -> bool {
    let (found, fstype) = in_mount_table(&env.mounts, path);
    if found {
        return !SYSTEM_FS.contains(&fstype.as_str());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let here = std::fs::metadata(path).ok().map(|m| m.dev());
        let above = path.parent().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.dev());
        here.is_some() && above.is_some() && here != above
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// The numbers to compare, for a folder in the way. Only in a container, and where the system has them.
fn access(env: &Env, in_the_way: &Path) -> Option<FolderAccess> {
    if !env.container {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (uid, gid, groups) = env.me.clone()?;
        let owner = std::fs::metadata(in_the_way).ok()?;
        Some(FolderAccess {
            folder: in_the_way.to_string_lossy().into_owned(),
            uid: uid.into(),
            gid: gid.into(),
            groups: groups.into_iter().map(i64::from).collect(),
            owner_uid: owner.uid().into(),
            owner_gid: owner.gid().into(),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (&env.me, in_the_way);
        None
    }
}

fn not_a_folder(path: &str) -> Problem {
    Problem::new(400, "WM4006", "Not a folder", format!("{path:?} isn't a folder"))
        .fix("List the folder that holds it: the path without its last name.")
}

/// A bare drive letter is the drive's root on Windows: `D:` is that drive's current folder to the system.
fn whole(path: &str) -> String {
    let p = path.trim();
    if !cfg!(windows) {
        return p.to_owned();
    }
    // Windows takes either slash, except in its long `\\?\` form, which takes only a backslash.
    let p = p.replace('/', "\\");
    if p.len() == 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic() {
        return format!("{p}\\");
    }
    p
}

/// A page of a folder, as this computer is.
pub fn folder(q: &ListFolderParams) -> Result<Folder, Problem> {
    folder_in(q, &Env::real())
}

/// A page of a folder.
pub fn folder_in(q: &ListFolderParams, env: &Env) -> Result<Folder, Problem> {
    if is_network(&q.path) {
        return Err(refuse_network(&q.path));
    }
    let given = whole(&q.path);
    let path = Path::new(&given);
    if given.contains('\0') || !path.is_absolute() {
        return Err(Problem::mismatch("path must be a whole path on this computer"));
    }
    let (limit, offset) = (q.limit.unwrap_or(100).clamp(1, 500) as usize, q.offset.unwrap_or(0).max(0) as usize);
    let none = |note: &str, way: Option<&Path>| Folder {
        path: given.clone(),
        note: Some(note.into()),
        access: way.and_then(|w| access(env, w)),
        ..Default::default()
    };
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            // A folder above it can't be gone through: the nearest one that can be seen is in the way.
            let above = path.ancestors().skip(1).find(|a| std::fs::metadata(a).is_ok());
            return Ok(none("denied", above));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no folder {given:?}")));
        }
        Err(e) => return Err(Problem::mismatch(format!("{given:?}: {e}"))),
    };
    if !meta.is_dir() {
        return Err(not_a_folder(&given));
    }
    let read = match std::fs::read_dir(path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(none("denied", Some(path))),
        Err(e) => return Err(Problem::mismatch(format!("{given:?}: {e}"))),
    };
    let show = q.show_hidden.unwrap_or(false);
    let mut all = Vec::new();
    let mut any = false;
    for e in read {
        let Ok(e) = e else { continue };
        any = true;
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
    // Only a folder with nothing at all in it, hidden or not, and only where a container leaves a drive unmounted.
    if !any && env.container && is_mount(env, path) {
        return Ok(none("empty-mount", Some(path)));
    }
    all.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())).then_with(|| a.name.cmp(&b.name)));
    let total = all.len();
    let entries: Vec<_> = all.into_iter().skip(offset).take(limit).collect();
    Ok(Folder { path: given, more: offset + entries.len() < total, total: total as i64, entries, note: None, access: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(path: &str) -> ListFolderParams {
        ListFolderParams { path: path.into(), ..Default::default() }
    }

    fn quiet() -> Env {
        Env { container: false, mounts: "/nowhere/mountinfo".into(), me: None }
    }

    /// A folder asked for in a container, as the user who owns the temporary folders.
    #[cfg(unix)]
    fn container(table: &Path, owner: &Path) -> Env {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(owner).unwrap();
        Env { container: true, mounts: table.into(), me: Some((m.uid(), m.gid(), vec![])) }
    }

    /// A folder asked for another machine's folder, however it is written: the server would sign in
    /// there. Mixed slashes are the same network path to Windows.
    #[test]
    fn network_paths_are_refused_however_written() {
        for p in [
            r"\\nas\share",
            "//nas/share",
            " //nas/share",
            r" \\nas\share",
            r"\/127.0.0.1/C$",
            r"/\127.0.0.1\C$",
            r"\\?\UNC\nas\share",
            "//?/UNC/nas/share",
            r"\\.\UNC\nas\share",
        ] {
            assert!(is_network(p), "{p:?} wasn't seen as another machine's");
            assert_eq!(folder_in(&q(p), &quiet()).unwrap_err().code, "WM4005", "{p:?}");
        }
        for p in [r"\\?\GLOBALROOT\Device\Mup\nas", r"\\?\Volume{0}\", r"\\?\C", r"\\?\C:x"] {
            assert!(is_network(p), "{p:?} wasn't refused");
        }
        for p in [r"C:\Music", "/srv/media", "D:", "/", "", "/a//b", r"\\?\C:\Users\a", r"\\.\D:\", "//?/E:/m", r"\\?\C:"] {
            assert!(!is_network(p), "{p:?} was taken for another machine's");
        }
    }

    #[test]
    fn hidden_names_on_every_system() {
        for n in [
            ".git",
            ".hidden",
            "$RECYCLE.BIN",
            "$Recycle.Bin",
            "System Volume Information",
            "RECOVERY",
            "Config.Msi",
            "pagefile.sys",
            "HIBERFIL.SYS",
            "swapfile.sys",
            "DumpStack.log.tmp",
        ] {
            assert!(hidden_name(n), "{n}");
        }
        for n in ["Movies", "film.mkv", "recovery plan", "dollar$", "my.system", ""] {
            assert!(!hidden_name(n), "{n}");
        }
    }

    #[test]
    fn hidden_entries_are_left_out_unless_asked_for() {
        let t = tempfile::tempdir().unwrap();
        for d in ["Movies", ".cache", "$RECYCLE.BIN", "System Volume Information"] {
            std::fs::create_dir(t.path().join(d)).unwrap();
        }
        for f in ["film.mkv", ".hidden", "pagefile.sys"] {
            std::fs::write(t.path().join(f), "x").unwrap();
        }
        let at = t.path().to_str().unwrap();
        let names = |show: bool| {
            let f = folder_in(&ListFolderParams { path: at.into(), show_hidden: Some(show), ..Default::default() }, &quiet()).unwrap();
            f.entries.iter().map(|e| (e.name.clone(), e.hidden)).collect::<Vec<_>>()
        };
        assert_eq!(names(false), [("Movies".to_owned(), false), ("film.mkv".to_owned(), false)]);
        assert_eq!(names(true).len(), 7);
        assert!(names(true).iter().filter(|(_, h)| *h).count() >= 5);
    }

    #[test]
    fn a_file_is_not_a_folder_and_leading_spaces_are_ignored() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("film.mkv"), "x").unwrap();
        let at = t.path().to_str().unwrap();
        assert_eq!(folder_in(&q(&format!("{at}/film.mkv")), &quiet()).unwrap_err().code, "WM4006");
        assert_eq!(folder_in(&q(&format!("  {at}")), &quiet()).unwrap().total, 1);
        assert_eq!(folder_in(&q(&format!("{at}/gone")), &quiet()).unwrap_err().code, "WM4001");
    }

    /// A folder that holds only hidden entries isn't empty.
    #[cfg(unix)]
    #[test]
    fn a_folder_of_hidden_entries_is_not_an_empty_mount() {
        let t = tempfile::tempdir().unwrap();
        let m = t.path().join("media");
        std::fs::create_dir(&m).unwrap();
        std::fs::write(m.join(".keep"), "").unwrap();
        let table = t.path().join("mountinfo");
        std::fs::write(&table, format!("40 22 8:1 /srv/media {} rw - ext4 /dev/sda1 rw\n", m.canonicalize().unwrap().display())).unwrap();
        let f = folder_in(&q(m.to_str().unwrap()), &container(&table, t.path())).unwrap();
        assert_eq!((f.note, f.total), (None, 0));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_opened_names_the_user_and_group_in_a_container() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().canonicalize().unwrap().join("locked");
        let inner = dir.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let reads = std::fs::read_dir(&dir).is_ok();
        let (outside, inside) =
            (folder_in(&q(dir.to_str().unwrap()), &quiet()), folder_in(&q(dir.to_str().unwrap()), &container(Path::new("/x"), t.path())));
        let under = folder_in(&q(inner.to_str().unwrap()), &container(Path::new("/x"), t.path()));
        let owner = std::fs::metadata(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if reads {
            return; // the superuser opens any folder; the Docker check runs as another user
        }
        let (outside, inside, under) = (outside.unwrap(), inside.unwrap(), under.unwrap());
        // Outside a container the folder says it is denied, and nothing more.
        assert_eq!((outside.note.as_deref(), outside.access), (Some("denied"), None));
        let a = inside.access.expect("in a container the numbers come with it");
        assert_eq!(inside.note.as_deref(), Some("denied"));
        assert_eq!((a.folder.as_str(), a.owner_uid, a.owner_gid), (dir.to_str().unwrap(), i64::from(owner.uid()), i64::from(owner.gid())));
        assert_eq!(a.uid, i64::from(owner.uid()));
        // One inside it can't even be seen: the folder in the way is the one above.
        assert_eq!(under.note.as_deref(), Some("denied"));
        assert_eq!(under.access.expect("numbers").folder, dir.to_str().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn an_empty_mount_point_in_a_container() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let (mount, full, plain, scratch) = (root.join("nas media"), root.join("full"), root.join("plain"), root.join("scratch"));
        for d in [&mount, &full, &plain, &scratch] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(full.join("film.mkv"), "").unwrap();
        // As the table writes them: spaces escaped.
        let esc = |p: &Path| p.to_str().unwrap().replace(' ', r"\040");
        let table = root.join("mountinfo");
        std::fs::write(
            &table,
            format!(
                "22 1 0:21 / / rw - overlay overlay rw\n40 22 8:1 /srv/media {} rw,relatime - ext4 /dev/sda1 rw\n41 22 8:1 /srv/full {} rw,relatime - ext4 /dev/sda1 rw\n42 22 0:50 / {} rw,nosuid shared:7 - tmpfs tmpfs rw\n",
                esc(&mount),
                esc(&full),
                esc(&scratch)
            ),
        )
        .unwrap();
        let env = container(&table, &root);
        let ask = |p: &Path, env: &Env| folder_in(&q(p.to_str().unwrap()), env).unwrap();
        let f = ask(&mount, &env);
        assert_eq!(f.note.as_deref(), Some("empty-mount"));
        let a = f.access.expect("the numbers");
        assert_eq!(
            (a.folder.as_str(), a.owner_uid),
            (mount.to_str().unwrap(), i64::from(std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&mount).unwrap())))
        );
        assert_eq!(ask(&mount, &Env { container: false, ..env.clone() }).note, None, "outside a container, nothing is said");
        assert_eq!(ask(&full, &env).note, None, "a mount point with something in it");
        assert_eq!(ask(&scratch, &env).note, None, "an empty tmpfs is empty by design");
        assert_eq!(ask(&plain, &env).note, None, "an empty folder that isn't a mount point");
        assert_eq!(folder_in(&q(root.join("missing").to_str().unwrap()), &env).unwrap_err().code, "WM4001");
        assert_eq!(folder_in(&q("relative"), &env).unwrap_err().status, 400);
    }

    #[test]
    fn the_mount_table_escapes_are_undone() {
        for (from, want) in [
            ("/mnt/a", "/mnt/a"),
            (r"/mnt/my\040films", "/mnt/my films"),
            (r"/mnt/tab\011x", "/mnt/tab\tx"),
            (r"/mnt/x\04", r"/mnt/x\04"),
            (r"/mnt/back\134slash", r"/mnt/back\slash"),
        ] {
            assert_eq!(unescape_mount(from), want, "{from}");
        }
    }

    #[test]
    fn a_container_is_found_by_what_the_host_says() {
        use std::ffi::OsStr;
        let by = |a: Option<&str>, b: Option<&str>, file: bool| container_by(a.map(OsStr::new), b.map(OsStr::new), file);
        assert!(by(Some("1"), None, false), "WITTYMODULE_CONTAINER, any value");
        assert!(by(Some("yes"), None, false));
        assert!(by(None, Some("1"), false), "WMS_DOCKER=1");
        assert!(by(None, None, true), "/.dockerenv or /run/.containerenv");
        assert!(!by(None, Some("0"), false));
        assert!(!by(Some(""), None, false));
        assert!(!by(None, None, false));
    }
}
