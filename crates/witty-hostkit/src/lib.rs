// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The host's side of the module system: the [`token`]s modules carry, and the supervisor that
//! runs their [`process`]es. WittyHost is built on it, and WittyMediaServer is meant to be, so
//! both start, limit and check a module in the same way.

pub mod egress;
pub mod outbox;
pub mod package;
pub mod process;
pub mod routes;
pub mod token;
pub mod usage;

use witty_diag::Code;

/// What a host can report.
pub const CODES: &[Code] = &[
    Code {
        code: "WM2001",
        title: "Not signed in to the host",
        explain: "A call came without a token this host made, or with one that has run out or was taken back. Nothing is answered without one.",
        fix: "Use the SDK's host client, which carries and renews the token.",
    },
    Code {
        code: "WM2003",
        title: "Capability not granted",
        explain: "The call needs a capability this process doesn't have: the manifest doesn't ask for it, the process leaves it out, or an administrator refused it.",
        fix: "Ask for it in witty.json, or check GET /v1/grants and do without.",
    },
    Code {
        code: "WM2006",
        title: "Nobody is signed in",
        explain: "The route is for people with an account, and the request came from nobody.",
        fix: "Sign in. A route that must work without an account, such as a file a player fetches, uses a ticket.",
    },
    Code {
        code: "WM2007",
        title: "Not for this account",
        explain: "The route's x-witty-auth asks for more than this person has.",
        fix: "Use an administrator's account, or change who the route is for.",
    },
    Code {
        code: "WM5001",
        title: "The process didn't start",
        explain: "The program ended, or didn't answer that it was ready, before its time was up.",
        fix: "Read the module's log, where what it printed is kept. Raise startTimeout if it needs longer.",
    },
    Code {
        code: "WM5002",
        title: "The process stopped by itself",
        explain: "The program ended while the host wanted it running. The host starts it again after a pause that grows each time.",
        fix: "Read the module's log for what it printed last.",
    },
    Code {
        code: "WM5003",
        title: "Turned off after crashing",
        explain: "The process crashed five times in ten minutes, so the host stopped starting it.",
        fix: "Fix the crash, then turn the module on again.",
    },
    Code {
        code: "WM5004",
        title: "The module is off",
        explain: "Someone turned the module off, or it is being stopped, so nothing in it runs.",
        fix: "Turn the module on.",
    },
    Code {
        code: "WM5005",
        title: "Over its memory budget",
        explain: "The process, with everything it started, held more memory than witty.json says it needs. The host ended it, so the rest of the computer keeps working.",
        fix: "Stream large files in place of reading them whole, and bound every cache. witty test shows what the module uses. Raise limits.memory only for what it truly needs.",
    },
    Code {
        code: "WM5006",
        title: "Over its CPU budget",
        explain: "The process used more than its share of a core for a minute. The host lets it go on, with only what nothing else wants.",
        fix: "Do long work in a job, and less of it at once. Raise limits.cpu only for what it truly needs.",
    },
    Code {
        code: "WM6005",
        title: "The package isn't sound",
        explain: "A file in the package doesn't match its digest, isn't listed, or has a name that can't be used, so the package was changed or badly made.",
        fix: "Make the package again with witty pack, or get it again from its publisher.",
    },
    Code {
        code: "WM6006",
        title: "The signature isn't good",
        explain: "The package isn't signed, or not with the key it must be signed with.",
        fix: "Sign it with witty sign. Check with the publisher that the key is theirs.",
    },
    Code {
        code: "WM6010",
        title: "Not for this server",
        explain: "The package needs another module API or server version, or has no program for this computer.",
        fix: "Get the package for this platform, or update the server.",
    },
    Code {
        code: "WM6011",
        title: "Not newer than what is installed",
        explain: "The same version with other contents, or a newer version, is already installed. A module only goes forward, because its data may not fit older code.",
        fix: "Install a newer version. While making a module, raise its version, or use witty dev.",
    },
];

/// A new secret, which nobody can guess.
pub fn secret() -> String {
    use base64::prelude::{BASE64_URL_SAFE_NO_PAD, Engine};
    let mut b = [0; 32];
    getrandom::fill(&mut b).expect("the system gives random numbers");
    BASE64_URL_SAFE_NO_PAD.encode(b)
}

#[cfg(test)]
#[test]
fn the_table_is_sound() {
    witty_diag::check_codes(CODES).unwrap();
}
