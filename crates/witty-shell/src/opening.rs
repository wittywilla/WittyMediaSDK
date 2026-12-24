//! Links and files the system opens the app with: from its file manager, its browser or a command line, as the app starts
//! or while it runs. Files come to the app as [`Event::FilesOpened`](crate::Event), and links to whoever [`on_open`] names.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(unix)]
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};

use crate::Waker;
use crate::drops::path_of;

/// Files that were opened together, until the window's thread takes them.
pub(crate) struct Files {
    pub paths: Vec<PathBuf>,
    /// As they came, for whoever hears of links when the app doesn't take files.
    links: Vec<String>,
    /// They were on the program's own command line, which the app can read for itself.
    pub at_start: bool,
}

struct Opened {
    hears: Option<fn(String)>,
    /// Links that came before anyone heard of them.
    waiting: Vec<String>,
    files: Vec<Files>,
    /// The app was opened again with nothing, and nobody hears of that.
    front: bool,
    waker: Option<Waker>,
}

static OPENED: Mutex<Opened> =
    Mutex::new(Opened { hears: None, waiting: Vec::new(), files: Vec::new(), front: false, waker: None });

fn state() -> MutexGuard<'static, Opened> {
    OPENED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The path in what the app was opened with, when that is a file: its `file:` address, or its whole path.
fn file(link: &str) -> Option<PathBuf> {
    path_of(link).or_else(|| Some(PathBuf::from(link)).filter(|path| path.is_absolute()))
}

/// Says who hears of the links the system opens the app with, and of an empty one when it was opened again with nothing.
/// Files come here too when the app doesn't take [`Event::FilesOpened`](crate::Event), as they came. Links on the
/// program's command line don't: the app reads those itself.
pub fn on_open(hears: fn(String)) {
    let waiting = {
        let mut opened = state();
        opened.hears = Some(hears);
        std::mem::take(&mut opened.waiting)
    };
    waiting.into_iter().for_each(hears);
}

/// Gives the app what it was opened with, all at once, from any thread. The shell does this itself on Apple's systems.
/// Elsewhere it is for what hears of it: another start of the app (see `handed_over`), or an Android activity's intent.
/// An address of a file or a whole path is a file, and anything else is a link; none at
/// all is the app opened again.
pub fn opened(mut links: Vec<String>) {
    if links.is_empty() {
        links.push(String::new());
    }
    let (files, links): (Vec<_>, Vec<_>) = links.into_iter().partition(|link| file(link).is_some());
    if !files.is_empty() {
        let paths = files.iter().filter_map(|link| file(link)).collect();
        state().files.push(Files { paths, links: files, at_start: false });
    }
    pass(links);
    let waker = state().waker.clone();
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn pass(links: Vec<String>) {
    let hears = {
        let mut opened = state();
        if opened.hears.is_none() {
            opened.front |= links.iter().any(String::is_empty);
            opened.waiting.extend(links.iter().filter(|link| !link.is_empty()).cloned());
        }
        opened.hears
    };
    if let Some(hears) = hears {
        links.into_iter().for_each(hears);
    }
}

/// Gives files the app didn't take to whoever hears of links.
pub(crate) fn untaken(files: Files) {
    if !files.at_start {
        pass(files.links);
    }
}

/// Takes the files on the command line, and wakes the window's thread for those that come later.
pub(crate) fn start(waker: Waker) {
    let paths = arguments();
    let mut opened = state();
    if !paths.is_empty() {
        opened.files.insert(0, Files { paths, links: Vec::new(), at_start: true });
    }
    opened.waker = Some(waker);
}

/// The files that came since the last time, and whether the window should come to the front for nothing else.
pub(crate) fn take() -> (Vec<Files>, bool) {
    let mut opened = state();
    (std::mem::take(&mut opened.files), std::mem::take(&mut opened.front))
}

/// A path as text that [`opened`] reads back, whatever its name holds.
pub fn address(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;

        const PLAIN: &AsciiSet = &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.').remove(b'~');
        format!("file://{}", percent_encode(path.as_os_str().as_bytes(), PLAIN))
    }
    #[cfg(not(unix))]
    path.to_string_lossy().into_owned()
}

/// The files and folders on the program's command line, whole: what isn't there is left out, and so are options, up to a
/// `--`. An app that hands them to the one that runs already wants them before it opens a window.
pub fn arguments() -> Vec<PathBuf> {
    if cfg!(any(target_os = "android", target_os = "ios", target_os = "tvos", target_os = "visionos")) {
        return Vec::new();
    }
    let mut options = true;
    let mut paths = Vec::new();
    for argument in std::env::args_os().skip(1) {
        if options && argument.as_encoded_bytes().starts_with(b"-") {
            options = argument != "--";
            continue;
        }
        let path = argument.to_str().and_then(path_of).or_else(|| std::path::absolute(&argument).ok());
        paths.extend(path.filter(|path| path.exists()));
    }
    paths
}
