// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Everything the `witty` CLI and Studio do. They only show it: neither has logic of its own.

#![allow(clippy::result_large_err, reason = "a diagnostic is made once, when something is already wrong")]

pub mod build;
pub mod bump;
pub mod catalog;
pub mod conformance;
pub mod doctor;
pub mod needs_bump;
pub mod new;
pub mod pack;
pub mod picture;
mod private;
pub mod project;
pub mod reference;
mod views;
mod weight;
pub mod withdraw;

use witty_diag::Code;

macro_rules! codes {
    ($($id:ident $title:literal $explain:literal $fix:literal)*) => {
        $(pub(crate) const $id: Code = Code { code: stringify!($id), title: $title, explain: $explain, fix: $fix };)*
        const OWN: &[Code] = &[$($id),*];
    };
}

codes! {
    WM6001 "The build failed" "A process of the module couldn't be built, so there is nothing to run." "Read the compiler's message above."
    WM6002 "No way to build it" "The module has a process, and neither a build entry for it nor a Cargo.toml to build it from." "Add the process to build in witty.json, with kind rust or command."
    WM6003 "Can't build for that platform here" "This computer has no toolchain for the platform asked for." "Install the target with rustup, and a linker for it, or build there: the witty GitHub Action builds each platform on its own machine."
    WM6004 "The folder isn't empty" "A new module is only made in a new or empty folder, so nothing of yours is overwritten." "Choose another folder."
    WM6007 "The key can't be read" "The file isn't an Ed25519 private key as witty keygen makes it." "Make a key with: witty keygen"
    WM6008 "The file can't be read or written" "The computer refused to read or write a file the tool needs." "Check that the file is there, that you may change it, and that the disk isn't full."
    WM6009 "A heavy dependency" "The module builds in something that takes much memory, disk or time to start. On a small computer that slows down everything else." "Use what the fix names, or ask the host for it: it makes HTTP requests, keeps data and shows pages for modules already."
    WM6016 "The version wasn't raised" "The module's files changed since the tag of its version, and witty.json still says that version. A tag never moves, because people have installed from it, so what changed could never reach anyone." "Raise it with witty bump, and release that."
    WM6017 "The version can't be changed" "The version couldn't be raised: it isn't one, it isn't newer than the current one (a published version never comes back), it is past the upper bound a consumer allows, or a file that must say it can't be changed." "Give a version that is newer, such as patch, minor, major or 0.5.0. A consumer whose range ends below it is changed by hand."
    WM6018 "git can't tell" "The folder isn't in a git repository, or the git program isn't there, so what changed since the last release can't be found." "Install git, and run this in the module's repository, with its tags fetched (in CI, fetch-depth: 0)."
    WM6019 "Not on the list" "The version isn't in the list of withdrawn versions, so there is nothing to restore." "Look at the list: it is the file withdrawals.json, beside the module."
    WM6020 "Can't list that package" "The package can't be added to the catalogue: it is signed with another key than the module's publisher, its manifest lacks the summary or the repository a catalogue entry needs, it has programs for no platform or for several, its icon or a screenshot isn't a picture a store shows, or it would share a version with a package for every platform and one for a single platform." "Sign with the module's own key. Give witty.json a summary and a repo. Add one package for each platform, each as witty pack made it."
    WM6021 "Not for that server" "The server range in witty.json doesn't include the server version that was asked about, so that server would refuse to install the module." "Widen server in witty.json, or release a version of the module that runs on that server."
    WM6022 "The package would be too large" "A host installs a package of at most 20,000 files and 4 GB opened up, so a larger one would be refused wherever it went." "Leave out what the module doesn't need on that platform: files under bundled/ for other systems, debug symbols, test data."
    WM6025 "No version for that build" "A testing or nightly package gets a date for a version, and the line of the release it leads to, which is taken from the number in the module's witty.json. One of these can't be: the channel isn't testing or nightly, the day isn't one, the builds of a day are counted from 1, or witty.json has no numbered version." "Give the module a numbered version such as 0.5.0-alpha, and pack with --channel testing or nightly, a day such as 2026-12-22 and a build from 1."
    WM6030 "Built for size, not speed" "The module's release profile sets opt-level \"s\" or \"z\", which makes a smaller program that runs slower. A small computer needs it fast more than small." "Take opt-level out of [profile.release], or set it to 3. Keep lto = true and codegen-units = 1."
    WM6031 "It says who built it" "A file of the package holds the path of your home folder, which has the name of your account in it. Everyone who gets the package could read it." "Programs that witty builds with cargo have such folders taken out. For a program of a build command, a bundled file or a page's source map, tell its own tool to leave them out: --remap-path-prefix for Rust, -ffile-prefix-map for C and C++, no source maps for pages."
    WM8001 "A conformance test failed" "The module doesn't do something every host counts on." "Read what the test found. Each is described in the SDK's documentation."
    WM8002 "Over the low-end profile" "With nothing to do, a process uses more than next to nothing (an error), or while it works the module uses more than a small computer can spare (a warning, never a failure: a feature that needs more keeps it)." "Idle: stop timers and threads that run for nothing, and start on demand. Busy: stream in place of reading whole files, bound caches and use few threads, or declare what the feature needs."
}

/// The page for an error code: of this crate, and of everything it stands on.
pub fn explain(code: &str) -> Option<&'static Code> {
    codes().find(|c| c.code.eq_ignore_ascii_case(code))
}

/// Every error code there is.
pub fn codes() -> impl Iterator<Item = &'static Code> {
    let all: [&[Code]; 6] = [witty_manifest::CODES, witty_hostkit::CODES, witty_host::CODES, OWN, API, witty_screens_kit::CODES];
    all.into_iter().flatten()
}

/// What the transport can report.
const API: &[Code] = &[
    Code {
        code: "WM3000",
        title: "It failed without saying why",
        explain: "The other side answered with an error that isn't a problem document.",
        fix: "Answer errors with the SDK's Problem, which has a code and says what to do.",
    },
    Code {
        code: "WM3001",
        title: "Nothing answers this",
        explain: "The operation, job, source, event or feature call has no handler.",
        fix: "Add a handler to the Module in main.rs, with the same name as in witty.json.",
    },
    Code {
        code: "WM3002",
        title: "The request doesn't match the contract",
        explain: "A parameter or the body isn't what the API document says.",
        fix: "Compare the call with the document: witty schema host-api",
    },
    Code {
        code: "WM3003",
        title: "The body is too large",
        explain: "JSON bodies are at most 8 MB, so one call can't fill the memory.",
        fix: "Page a long list, and send files as streams.",
    },
    Code {
        code: "WM3004",
        title: "Something went wrong inside",
        explain: "The handler panicked, or its answer couldn't be written.",
        fix: "Read the module's log.",
    },
    Code {
        code: "WM3005",
        title: "No answer",
        explain: "The other side isn't running, or took too long.",
        fix: "Read the log for a crash. Do long work in a job.",
    },
    Code {
        code: "WM3006",
        title: "The answer doesn't match the contract",
        explain: "The answer isn't what the API document says, so it couldn't be read.",
        fix: "Return the type the document names.",
    },
    Code {
        code: "WM3007",
        title: "No such operation",
        explain: "The address or method isn't in the API document.",
        fix: "Check the path and method, or add the operation to the document.",
    },
];

#[cfg(test)]
#[test]
fn every_code_is_sound_and_there_once() {
    witty_diag::check_codes(OWN).unwrap();
    witty_diag::check_codes(API).unwrap();
    let mut all: Vec<_> = codes().map(|c| c.code).collect();
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n);
}
