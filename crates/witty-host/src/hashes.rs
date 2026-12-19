// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The hashes a scan sends with a file (`extends.scan.hashes`): CRC-32, MD5 and SHA-1, in lower case hex.

use sha1::{Digest, Sha1};
use witty_api::module::Hashes;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// MD5 of some bytes (RFC 1321). Kept here because the tree has no crate for it and a hash that is
/// only compared with a file's catalogued one needs no more than this.
fn md5(data: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let sines: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    let mut state: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut block = |chunk: &[u8]| {
        let words: [u32; 16] =
            std::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(sines[i]).wrapping_add(words[g]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(f.rotate_left(SHIFTS[i]));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    };
    let whole = data.chunks_exact(64);
    let rest = whole.remainder();
    whole.for_each(&mut block);
    // The rest, a 1 bit, zeros up to 8 bytes short of a block, and the length in bits.
    let mut tail = rest.to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(data.len() as u64).wrapping_mul(8).to_le_bytes());
    tail.chunks_exact(64).for_each(block);
    let mut out = [0; 16];
    for (o, s) in out.chunks_exact_mut(4).zip(state) {
        o.copy_from_slice(&s.to_le_bytes());
    }
    out
}

/// The hashes of a file's bytes that the manifest asks for (`crc32`, `md5`, `sha1`), in lower case hex.
pub fn of(bytes: &[u8], wanted: &[String]) -> Hashes {
    let has = |name: &str| wanted.iter().any(|w| w == name);
    Hashes {
        crc32: has("crc32").then(|| format!("{:08x}", crc32fast::hash(bytes))),
        md5: has("md5").then(|| hex(&md5(bytes))),
        sha1: has("sha1").then(|| hex(&Sha1::digest(bytes))),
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
        assert_eq!(hex(&md5(long)), "57edf4a22be3c955ac49da2e2107b67a");
        assert_eq!(hex(&md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn only_what_is_asked_for_is_made() {
        let h = of(b"abc", &["md5".into()]);
        assert_eq!((h.crc32, h.sha1), (None, None));
        assert!(h.md5.is_some());
    }
}
