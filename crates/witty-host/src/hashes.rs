// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The hashes a scan sends with a file (`extends.scan.hashes`): CRC-32, MD5 and SHA-1, in lower case hex.

use md5::Md5;
use sha1::{Digest, Sha1};
use witty_api::module::Hashes;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hashes of a file's bytes that the manifest asks for (`crc32`, `md5`, `sha1`), in lower case hex.
pub fn of(bytes: &[u8], wanted: &[String]) -> Hashes {
    let mut h = Hashing::new(wanted);
    h.update(bytes);
    h.done()
}

/// The hashes of a file on the disk, read a piece at a time: never the whole file in memory.
pub fn of_file(path: &std::path::Path, wanted: &[String]) -> std::io::Result<Hashes> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Hashing::new(wanted);
    let mut buf = vec![0; 256 << 10];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(h.done()),
            n => h.update(&buf[..n]),
        }
    }
}

/// The hashes asked for, made as the bytes come.
struct Hashing {
    crc32: Option<crc32fast::Hasher>,
    md5: Option<Md5>,
    sha1: Option<Sha1>,
}

impl Hashing {
    fn new(wanted: &[String]) -> Self {
        let has = |name: &str| wanted.iter().any(|w| w == name);
        Self {
            crc32: has("crc32").then(crc32fast::Hasher::new),
            md5: has("md5").then(<Md5 as Digest>::new),
            sha1: has("sha1").then(<Sha1 as Digest>::new),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        if let Some(h) = &mut self.crc32 {
            h.update(bytes);
        }
        if let Some(h) = &mut self.md5 {
            h.update(bytes);
        }
        if let Some(h) = &mut self.sha1 {
            h.update(bytes);
        }
    }

    fn done(self) -> Hashes {
        Hashes {
            crc32: self.crc32.map(|h| format!("{:08x}", h.finalize())),
            md5: self.md5.map(|h| hex(&h.finalize())),
            sha1: self.sha1.map(|h| hex(&h.finalize())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(bytes: &[u8]) -> Hashes {
        of(bytes, &["crc32".into(), "md5".into(), "sha1".into()])
    }

    #[test]
    fn known_inputs_have_their_known_hashes() {
        let h = all(b"abc");
        assert_eq!(h.crc32.as_deref(), Some("352441c2"));
        assert_eq!(h.md5.as_deref(), Some("900150983cd24fb0d6963f7d28e17f72"));
        assert_eq!(h.sha1.as_deref(), Some("a9993e364706816aba3e25717850c26c9cd0d89d"));
        let h = all(b"");
        assert_eq!(h.crc32.as_deref(), Some("00000000"));
        assert_eq!(h.md5.as_deref(), Some("d41d8cd98f00b204e9800998ecf8427e"));
        assert_eq!(h.sha1.as_deref(), Some("da39a3ee5e6b4b0d3255bfef95601890afd80709"));
        assert_eq!(all(b"123456789").crc32.as_deref(), Some("cbf43926"));
    }

    #[test]
    fn md5_goes_across_blocks() {
        // 80 bytes: one whole block and a tail of 16.
        let long = b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(hex(&Md5::digest(long)), "57edf4a22be3c955ac49da2e2107b67a");
        assert_eq!(hex(&Md5::digest(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn a_file_is_hashed_a_piece_at_a_time_as_its_bytes_are() {
        let d = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..(600 << 10)).map(|i| (i % 253) as u8).collect();
        std::fs::write(d.path().join("a.bin"), &bytes).unwrap();
        let wanted = ["crc32".into(), "md5".into(), "sha1".into()];
        assert_eq!(of_file(&d.path().join("a.bin"), &wanted).unwrap(), of(&bytes, &wanted));
    }

    #[test]
    fn only_what_is_asked_for_is_made() {
        let h = of(b"abc", &["md5".into()]);
        assert_eq!((h.crc32, h.sha1), (None, None));
        assert!(h.md5.is_some());
    }
}
