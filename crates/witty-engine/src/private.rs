// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who built a package stays out of it: a compiler writes the folders it worked with into programs, and the name of a
//! home folder is a person's.

use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

/// Accounts of build machines, whose names say nothing about anybody.
const NOBODY: [&str; 5] = ["root", "runner", "runneradmin", "build", "builder"];

/// The most of one archived file that is opened to look inside.
const INSIDE: u64 = 256 << 20;

fn var(name: &str) -> Option<PathBuf> {
    std::env::var(name).ok().filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The home folder of whoever runs this.
pub(crate) fn home() -> Option<PathBuf> {
    var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// The folders of this computer that a compiler writes into a program, and what stands there instead. The compiler
/// takes the last that fits, so the home folder comes first.
pub(crate) fn folders(dir: &Path) -> Vec<(String, &'static str)> {
    let cargo = var("CARGO_HOME").or_else(|| home().map(|h| h.join(".cargo")));
    let whole = std::path::absolute(dir).ok();
    [(home(), "/home"), (whole, "/module"), (var("CARGO_TARGET_DIR"), "/target"), (cargo, "/cargo")]
        .into_iter()
        // The root or a relative folder would fit far too much.
        .filter_map(|(p, says)| Some((p.filter(|p| p.is_absolute() && p.parent().is_some())?.to_str()?.to_owned(), says)))
        .collect()
}

/// The same for the C and C++ compilers that crates run. A folder with a space can't be told to them.
pub(crate) fn c_flags(folders: &[(String, &str)], msvc: bool) -> String {
    let flag = |(is, says): &(String, &str)| if msvc { format!("-d1trimfile:{is}") } else { format!("-ffile-prefix-map={is}={says}") };
    folders.iter().filter(|(is, _)| !is.contains(char::is_whitespace)).map(flag).collect::<Vec<_>>().join(" ")
}

/// The end of the home folder's path in lower case, such as `users/someone`; none when it names nobody.
fn wanted(home: &Path) -> Option<String> {
    let parts: Vec<String> = home.iter().map(|n| n.to_string_lossy().to_lowercase()).collect();
    let [.., above, name] = parts.as_slice() else { return None };
    (!NOBODY.contains(&name.as_str()) && above.len() > 1).then(|| format!("{above}/{name}"))
}

/// Whether `wanted` starts here: in any case, with either slash, single or doubled, and one or two bytes a letter.
fn starts(bytes: &[u8], wanted: &str) -> bool {
    let mut at = bytes.iter().copied().filter(|b| *b != 0).peekable();
    for want in wanted.bytes() {
        match at.next() {
            Some(b'/' | b'\\') if want == b'/' => while at.next_if(|b| matches!(b, b'/' | b'\\')).is_some() {},
            Some(got) if want != b'/' && got.to_ascii_lowercase() == want => {}
            _ => return false,
        }
    }
    // A longer name is somebody else's.
    !at.next().is_some_and(|b| b.is_ascii_alphanumeric())
}

fn stands(content: &[u8], wanted: &str) -> bool {
    let first = wanted.as_bytes()[0];
    content.iter().enumerate().any(|(n, b)| {
        b.to_ascii_lowercase() == first
            && content[..n].iter().rev().take(2).find(|b| **b != 0).is_some_and(|b| matches!(b, b'/' | b'\\'))
            && starts(&content[n..content.len().min(n + 512)], wanted)
    })
}

/// Whether a file names this home folder, itself or in a file of the zip or jar it is.
pub(crate) fn names(content: &[u8], home: &Path) -> bool {
    let Some(wanted) = wanted(home) else { return false };
    if stands(content, &wanted) {
        return true;
    }
    let Some(mut z) = content.starts_with(b"PK").then(|| zip::ZipArchive::new(Cursor::new(content)).ok()).flatten() else { return false };
    (0..z.len()).any(|i| {
        let mut inside = Vec::new();
        // What can't be opened was looked through as it is.
        z.by_index(i).is_ok_and(|f| f.take(INSIDE).read_to_end(&mut inside).is_ok()) && stands(&inside, &wanted)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_home_folder_is_found_however_it_is_written() {
        let home = Path::new("/Users/someone");
        let wide: Vec<u8> = r"C:\Users\Someone\.cargo".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut jar = zip::ZipWriter::new(Cursor::new(Vec::new()));
        jar.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut jar, &b"/Users/someone/x ".repeat(50)).unwrap();
        let jar = jar.finish().unwrap().into_inner();
        for content in
            [b"\x7fELF at /Users/someone/.cargo/x.rs".as_slice(), br"C:\Users\SomeOne\x", br#""C:\\Users\\someone""#, &wide, &jar]
        {
            assert!(names(content, home), "{}", String::from_utf8_lossy(content));
        }
        for content in ["/Users/someoneelse/x", "/home/.cargo/registry", "users/someone", "", "/Users/", "PK no archive"] {
            assert!(!names(content.as_bytes(), home), "{content}");
        }
        assert!(!names(b"/home/runner/work", Path::new("/home/runner")), "a build machine's is nobody's");
    }

    #[test]
    fn compilers_are_told_of_every_folder() {
        let named = folders(Path::new("some/module"));
        assert!(named.iter().all(|(p, _)| Path::new(p).is_absolute()), "{named:?}");
        assert!(named.iter().any(|(_, says)| *says == "/module") && named.iter().any(|(_, says)| *says == "/home"), "{named:?}");
        let some = [("/Users/a".to_owned(), "/home"), ("/a b".to_owned(), "/module"), ("/t".to_owned(), "/target")];
        assert_eq!(c_flags(&some, false), "-ffile-prefix-map=/Users/a=/home -ffile-prefix-map=/t=/target");
        assert_eq!(c_flags(&some, true), "-d1trimfile:/Users/a -d1trimfile:/t");
    }
}
