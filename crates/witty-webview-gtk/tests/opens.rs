//! The app's side opens the library, and only when a view does.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use raw_window_handle::{RawWindowHandle, XlibWindowHandle};
use witty_webview::{Host, Library};

fn webkit_is_here() -> bool {
    std::fs::read_to_string("/proc/self/maps").unwrap().contains("libwebkit2gtk")
}

/// The library, which cargo doesn't build for a test, and says where it put.
fn library() -> PathBuf {
    let built = Command::new(env!("CARGO"))
        .args(["build", "--locked", "-p", "witty-webview-gtk", "--message-format", "json", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let said = String::from_utf8(built.stdout).unwrap();
    said.lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["reason"] == "compiler-artifact")
        .flat_map(|line| line["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|file| file.as_str().map(PathBuf::from))
        .find(|file| file.ends_with("libwitty_webview_gtk.so"))
        .expect("cargo names the library")
}

#[test]
fn webkit_comes_with_the_first_view_and_not_before() {
    let library = library();
    // With no display GTK can't start, which it says from inside the library.
    // SAFETY: this is the only test of the program, and no other thread runs yet.
    unsafe {
        std::env::set_var("DISPLAY", "");
        std::env::set_var("WAYLAND_DISPLAY", "");
        std::env::set_var("GDK_BACKEND", "x11");
    }
    let mut host = Library::at(library, "Sample", Arc::new(|| {}));
    assert!(!host.available(), "there is no window yet");
    host.attach(RawWindowHandle::Xlib(XlibWindowHandle::new(1)));
    assert!(host.available());
    assert!(host.pump(std::time::Instant::now()).is_empty());
    assert!(!webkit_is_here());
    let failed = host.open_page("page", "http://127.0.0.1:1", "/", "made-up", (0, 0, 0, 255), None);
    assert!(webkit_is_here(), "{failed:?}");
    assert!(failed.is_err_and(|words| words.starts_with("The system's web view can't start")));
}
