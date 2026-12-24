// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The host's side of the module system: the [`token`]s modules carry, and the supervisor that
//! runs their [`process`]es. WittyHost is built on it, and WittyMediaServer is meant to be, so
//! both start, limit and check a module in the same way.

pub mod catalog;
pub mod contained;
pub mod containers;
pub mod egress;
pub mod guess;
pub mod outbox;
pub mod package;
pub mod process;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub mod rooms;
pub mod routes;
pub mod socket;
pub mod token;
pub mod usage;
pub mod withdrawals;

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
        code: "WM2009",
        title: "This address doesn't open that socket",
        explain: "A view connected to a socket with an address that has run out (it works for a minute), was changed, was made for another route, module or person, or isn't one the host made.",
        fix: "Ask the bridge for a new address with socket(), and connect at once.",
    },
    Code {
        code: "WM2011",
        title: "That password isn't right",
        explain: "A route that says x-witty-confirm asks for the person's password with the request, and the one given is wrong. The module isn't called.",
        fix: "Give the password of the account that is signed in.",
    },
    Code {
        code: "WM2013",
        title: "Too many tries",
        explain: "The password that confirms something was wrong too often. Each further try has to wait longer, and until then a right one is refused too. The module isn't called.",
        fix: "Wait for as long as Retry-After says.",
    },
    Code {
        code: "WM4066",
        title: "This system can't close a room",
        explain: "startRoom starts a program only in a closed room, and this system lacks something a room needs, or can't give it what the start asks for, such as shared memory of its own. The detail says what. Nothing was started, and no setting starts it without.",
        fix: "Do without what the detail names, or run the server on a system that has it.",
    },
    Code {
        code: "WM4067",
        title: "A room can't have that file",
        explain: "startRoom named a file or folder the module may not reach itself, one that isn't there, one that is a link or lies behind one, or a native file whose bytes aren't those native.json lists.",
        fix: "Name a file in the module's data or package, a file of an item it may read, or a native file verifyNative accepted, by its own path and not a link's.",
    },
    Code {
        code: "WM4068",
        title: "More than the manifest says",
        explain: "startRoom asked for more memory, more time or something else than rooms.<name> of witty.json lists, or as many of these rooms run already as atOnce says.",
        fix: "Ask for no more than the manifest says, or stop a room first.",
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
        code: "WM5007",
        title: "Too many open sockets",
        explain: "The module already has as many WebSockets open as a host allows (64), so another can't be opened.",
        fix: "Close the sockets a view no longer uses, and open one socket for many things in place of one for each.",
    },
    Code {
        code: "WM5008",
        title: "A socket message is too large",
        explain: "A message over a socket was more than 1 MB. The host closed the socket (code 1009) and says this code in the reason.",
        fix: "Send large things in pieces, or by an address the view fetches, not in one message.",
    },
    Code {
        code: "WM5009",
        title: "A socket went quiet",
        explain: "Nothing came over the socket for 30 seconds, not even an answer to the host's pings, so the host closed it (code 1001).",
        fix: "A view in a browser answers pings by itself. Check that the connection to the person is still there, and open the socket again.",
    },
    Code {
        code: "WM5011",
        title: "A request body is more than the route takes",
        explain: "A route says how much it takes in a request body: x-witty-max-body, in bytes, at most 4 GB, and 1 MB when it says none. The request said it is longer, or it sent more than that, so the host stopped it before the module read it all.",
        fix: "Send less, or in pieces. A module that needs bigger bodies raises x-witty-max-body on the route.",
    },
    Code {
        code: "WM5012",
        title: "A program is over its memory budget",
        explain: "A run of a program the module starts, with everything it started, held more memory than its programLimits in witty.json allow. The host ended that run alone: the process that started it goes on, and sees the program end.",
        fix: "Raise the program's memory in programLimits with a reason, or start it with less to do. The process that started it should say what happened, and offer to try again.",
    },
    Code {
        code: "WM5013",
        title: "A route took longer than it may",
        explain: "The route says x-witty-timeout, and the module didn't answer, or didn't finish its answer, within it.",
        fix: "Do long work in a job and answer at once, or raise x-witty-timeout on the route.",
    },
    Code {
        code: "WM5014",
        title: "A route answered more than it may",
        explain: "The route says x-witty-max-answer, and the answer is larger.",
        fix: "Page the answer, or raise x-witty-max-answer on the route.",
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
        explain: "The package, the list of withdrawn versions or the catalogue isn't signed, or its signature doesn't match its bytes, or it isn't signed with the key it must be signed with.",
        fix: "Sign a package with witty sign, a list with witty withdraw or witty restore, and a catalogue with witty catalog sign. Check with the publisher that the key is theirs.",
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
        explain: "The same version with other contents is already installed, or the channel the module follows already gave a newer one. On one channel a module only goes forward.",
        fix: "Install a newer version, or choose another channel. While making a module, raise its version, or use witty dev.",
    },
    Code {
        code: "WM6012",
        title: "Withdrawn for security",
        explain: "The module's publisher withdrew this version for security, in the signed list of withdrawn versions, so it isn't installed, and a host stops using it where it is.",
        fix: "Install a newer version. The reason is in the list.",
    },
    Code {
        code: "WM6013",
        title: "The list of withdrawn versions isn't sound",
        explain: "The list isn't what schemas/7/withdrawals.json says, is another module's, is a format this tool doesn't read, or an entry to add isn't right: a version that isn't one, or a reason that is empty, longer than 500 characters or on more lines than one.",
        fix: "Change the list only with witty withdraw and witty restore, which write it as it must be, and sign it again.",
    },
    Code {
        code: "WM6014",
        title: "The catalogue isn't sound",
        explain: "The catalogue isn't what schemas/7/catalog.json says, is larger than 8 MB, isn't sorted (modules by id, and versions by kind, newest first), lists something twice, or has an entry whose channel or line isn't its version's, so a server can't trust what it offers.",
        fix: "Make it with witty catalog add, which keeps it sorted, and look for what is wrong with witty catalog check.",
    },
    Code {
        code: "WM6015",
        title: "The catalogue is newer than this reads",
        explain: "The catalogue's format is newer than the one this server or tool reads, so it can't know what the fields mean. Nothing of it is used.",
        fix: "Update the server or the SDK.",
    },
    Code {
        code: "WM6023",
        title: "It can't open the data",
        explain: "The module's data was kept by a later build than this one, or it is older than this one can bring up to date. Installing it could lose what people have saved.",
        fix: "Stay on the version there is. The change of channel can be made once the channel has a build that opens the data.",
    },
    Code {
        code: "WM6024",
        title: "Not on that channel",
        explain: "The package is on another channel than the module follows, and that channel doesn't offer it. Nightly and testing have only their own builds. Alpha, beta and stable have theirs and what is steadier.",
        fix: "Choose the package's channel for the module, or get a package of the channel it follows.",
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
