// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The parsers of what comes from strangers, given many damaged versions of good input: each must
//! answer, with a result or a refusal, and never panic. The changes are the same on every run.

use witty_hostkit::{
    catalog::{parse_catalog, read_catalog},
    withdrawals::{parse_withdrawals, read_withdrawals},
};

const CATALOG: &str = r#"{"format":7,"modules":[{"id":"hello","name":"H","summary":"Greets.","publisher":"ed25519:AAAA","repo":"a/b",
"categories":["tools"],"versions":[{"version":"1.0.0","channel":"stable","api":"7","server":">=0.10.0-alpha","status":"stable","capabilities":[],
"published":"2026-01-01T00:00:00Z","packages":[{"platform":"any","url":"https://example.com/a.wmod","size":5,"sha256":"00"}]}]}]}"#;
const WITHDRAWALS: &str = r#"{"format":1,"module":"hello","withdrawn":[{"version":"1.0.0","severity":"broken","reason":"It loses data.",
"at":"2026-12-01T10:00:00Z"}]}"#;
const MANIFEST: &str = r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7",
"server":">=0.10.0-alpha","permissions":[{"capability":"notify","why":"Tells people."}],"processes":{"main":{"limits":{"memory":"8MB","cpu":0.1}}},
"extends":{"jobs":[{"id":"tidy","label":"Tidy","process":"main","every":"24h"}]}}"#;
const ROUTES: &str = r##"{"openapi":"3.1.0","info":{"title":"T","version":"1"},"paths":{"/a/{id}":{"get":{"operationId":"a","x-witty-auth":"user",
"parameters":[{"name":"id","in":"path","required":true,"schema":{"$ref":"#/components/schemas/Id"}}],"responses":{"204":{"description":"ok"}}}}},
"components":{"schemas":{"Id":{"type":"string"}}}}"##;

/// A small generator of numbers that are the same every time (xorshift).
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// A damaged copy: bytes changed, cut out, repeated and put in.
fn damaged(seed: &str, dice: &mut Dice) -> Vec<u8> {
    const PIECES: [&str; 12] = ["{", "}", "[", "]", "\"", ",", ":", "null", "-1e999", "\\u0000", "true", "18446744073709551616"];
    let mut b = seed.as_bytes().to_vec();
    for _ in 0..=dice.below(6) {
        let at = dice.below(b.len());
        match dice.below(5) {
            0 if !b.is_empty() => b[at] = dice.below(256) as u8,
            1 => b.truncate(at),
            2 => drop(b.drain(at..(at + dice.below(40)).min(b.len()))),
            3 => {
                let piece = b[at..(at + dice.below(200)).min(b.len())].to_vec();
                b.splice(at..at, piece);
            }
            _ => drop(b.splice(at..at, PIECES[dice.below(PIECES.len())].bytes())),
        }
    }
    b
}

fn each(seed: &str, mut f: impl FnMut(&[u8])) {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    f(seed.as_bytes());
    for _ in 0..3000 {
        f(&damaged(seed, &mut dice));
    }
    f(b"");
    f("[".repeat(100_000).as_bytes());
}

#[test]
fn a_damaged_catalogue_or_list_of_withdrawals_is_refused_and_never_breaks_the_reader() {
    each(CATALOG, |b| {
        let _ = parse_catalog(b);
        // Nothing is signed, so nothing is ever read as signed.
        assert!(read_catalog(b, b, &["ed25519:AAAA"]).is_err());
    });
    each(WITHDRAWALS, |b| {
        let _ = parse_withdrawals(b);
        assert!(read_withdrawals(b, b, Some("ed25519:AAAA")).is_err());
    });
}

#[test]
fn a_damaged_manifest_or_routes_file_never_breaks_the_reader() {
    each(MANIFEST, |b| drop(witty_manifest::parse(&String::from_utf8_lossy(b))));
    each(ROUTES, |b| drop(witty_doc::Doc::load(&String::from_utf8_lossy(b))));
}
