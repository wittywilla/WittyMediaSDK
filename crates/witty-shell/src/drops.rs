//! Files and folders dragged over the window from a file manager.
//!
//! Every system hands them over as addresses (`file:///…`), and only when asked. They are asked for as soon as the drag
//! comes in, because a link dragged from a browser looks the same until then.

use std::path::PathBuf;

use percent_encoding::percent_decode_str;
use winit::data_transfer::{DataTransferId, TypeHint, TypedData};
use winit::event_loop::{ActiveEventLoop, AsyncRequestSerial, DndAction};

/// A drag that is over the window, or was dropped before its files were known.
pub(crate) struct Drag {
    pub id: DataTransferId,
    /// The question its files are the answer to.
    pub asked: AsyncRequestSerial,
    /// What it holds, once that is known and the app wants it.
    pub files: Option<Vec<PathBuf>>,
    pub dropped: bool,
}

impl Drag {
    /// Takes a drag that may hold files, and asks for them. The system refuses any other by itself.
    pub fn entered(id: DataTransferId, event_loop: &dyn ActiveEventLoop) -> Option<Self> {
        if !event_loop.data_transfer(id).ok()?.has_type(&TypeHint::UriList) {
            return None;
        }
        // Never a move: the file manager would delete what was dropped.
        event_loop.set_valid_dnd_actions(id, &[DndAction::Copy, DndAction::Link]).ok()?;
        match event_loop.fetch_data_transfer(id, &TypeHint::UriList) {
            Ok(asked) => Some(Self { id, asked, files: None, dropped: false }),
            Err(error) => {
                log::warn!("Can't ask what is being dragged: {error}");
                refuse(id, event_loop);
                None
            }
        }
    }
}

/// Shows that a drag can't be dropped here.
pub(crate) fn refuse(id: DataTransferId, event_loop: &dyn ActiveEventLoop) {
    // One that has gone needs no answer.
    let _ = event_loop.set_valid_dnd_actions(id, &[]);
}

/// The files and folders a drag holds, without the addresses of anything else.
pub(crate) fn files(value: &dyn TypedData) -> Vec<PathBuf> {
    match value.try_as_uris() {
        Ok(uris) => uris.iter().filter_map(|uri| path_of(uri)).collect(),
        Err(error) => {
            log::warn!("Can't read what is being dragged: {error}");
            Vec::new()
        }
    }
}

/// The path in a `file:` address. The computer it may name is this one: file managers on Linux may say so.
#[cfg(not(windows))]
pub(crate) fn path_of(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let rest = after_scheme(uri.trim_matches(['\0', ' ', '\r', '\n']))?;
    let path = match rest.strip_prefix("//") {
        Some(named) => &named[named.find('/')?..],
        None => rest,
    };
    // A name on a Unix disk is bytes, which needn't be UTF-8.
    let mut path: Vec<u8> = percent_decode_str(path).collect();
    if path.first() != Some(&b'/') || path.contains(&0) {
        return None;
    }
    // A folder's address may end in a slash.
    while path.len() > 1 && path.last() == Some(&b'/') {
        path.pop();
    }
    Some(std::ffi::OsString::from_vec(path).into())
}

/// The path in a `file:` address: `file:///C:/folder/file`, or `file://server/share/file`. What can't be written as an
/// address comes as the path itself.
#[cfg(windows)]
pub(crate) fn path_of(uri: &str) -> Option<PathBuf> {
    let Some(rest) = after_scheme(uri) else {
        return Some(PathBuf::from(uri)).filter(|path| path.is_absolute());
    };
    let path = percent_decode_str(rest).decode_utf8().ok()?.replace('/', "\\");
    // Three slashes come before a drive, and two before a server.
    let mut path = path.strip_prefix(r"\\\").map(str::to_owned).unwrap_or(path);
    if path.ends_with(':') {
        path.push('\\');
    }
    Some(PathBuf::from(path)).filter(|path| path.is_absolute())
}

fn after_scheme(uri: &str) -> Option<&str> {
    let (scheme, rest) = uri.split_once(':')?;
    scheme.eq_ignore_ascii_case("file").then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn addresses_of_files_are_paths_and_others_are_not() {
        let path = |uri| path_of(uri).map(|path| path.to_string_lossy().into_owned());
        assert_eq!(path("file:///home/sam/a%20b%23%25.mkv").as_deref(), Some("/home/sam/a b#%.mkv"));
        assert_eq!(path("file:///home/sam/%C3%A9t%C3%A9/").as_deref(), Some("/home/sam/été"));
        assert_eq!(path("file://my-computer/home/sam").as_deref(), Some("/home/sam"));
        assert_eq!(path("file:/home/sam").as_deref(), Some("/home/sam"));
        assert_eq!(path("file:///").as_deref(), Some("/"));
        for other in ["https://example.com/a.mkv", "file://", "file:a", "file:///a%00b", "# a note", ""] {
            assert_eq!(path(other), None, "{other}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn addresses_of_files_are_paths_and_others_are_not() {
        let path = |uri| path_of(uri).map(|path| path.to_string_lossy().into_owned());
        assert_eq!(path("file:///C:/Users/sam/a%20b%23%25.mkv").as_deref(), Some(r"C:\Users\sam\a b#%.mkv"));
        assert_eq!(path("file:///D:").as_deref(), Some(r"D:\"));
        assert_eq!(path("file://server/share/a").as_deref(), Some(r"\\server\share\a"));
        assert_eq!(path(r"\\?\C:\a").as_deref(), Some(r"\\?\C:\a"));
        for other in ["https://example.com/a.mkv", "file:a", ""] {
            assert_eq!(path(other), None, "{other}");
        }
    }
}
