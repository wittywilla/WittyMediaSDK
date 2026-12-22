// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sandbox modules and FFmpeg run in. The same policy holds for every child process: the
//! folders it may read, the folders it may write, no network but the way out it is handed, no
//! programs of its own, and a memory limit.
//!
//! Each system enforces it its own way (see WittyMediaServer's `docs/plans/RUST-SERVER.md`, "The
//! sandbox on each system"). [`layers`] says which parts this system enforces, so Settings never
//! claims more than is done.
//!
//! - **Windows:** an AppContainer with no capabilities (no network, nothing of the person's), folder
//!   permissions for the AppContainer's SID, and a Job object that holds one process and its
//!   memory. The way out is a named pipe that only the AppContainer may open
//!   ([`Sandbox::pipe_security`]), and a bridge beside the program leads there from a port of this
//!   computer ([`bridge`]), as programs know proxies by their port.
//! - **Elsewhere:** not built yet.

use std::path::{Path, PathBuf};

#[cfg(windows)]
mod bridge;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use bridge::{bridge, bridge_port};
#[cfg(windows)]
pub use windows::{Pipe, PipeSecurity, Room, Sandboxed, Stdio, remove, starting, withdraw};

/// Which parts of the policy this system enforces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layers {
    /// Only the folders it is given.
    pub files: bool,
    /// No network but the way out it is handed.
    pub network: bool,
    /// It can't start programs.
    pub programs: bool,
    /// Its memory is limited.
    pub memory: bool,
}

/// What this system enforces.
pub fn layers() -> Layers {
    let on = cfg!(windows);
    Layers { files: on, network: on, programs: on, memory: on }
}

/// The network a sandboxed program has of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    /// None, not even this computer's own ports, but for those of its own sandbox.
    #[default]
    None,
    /// The internet and the home network, both ways. Still not this computer's own ports.
    Open,
}

/// One sandbox: a name, which stays the same for a module from run to run, and its policy.
#[derive(Debug, Clone)]
pub struct Sandbox {
    name: String,
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    memory: Option<u64>,
    network: Network,
    programs: bool,
}

impl Sandbox {
    /// A sandbox that may read and write nothing, with no network, no programs of its own and no
    /// memory limit. `name` says whose it is, such as a module's id: the same name is the same
    /// sandbox, and has what it was given before.
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), read: Vec::new(), write: Vec::new(), memory: None, network: Network::None, programs: false }
    }

    /// It may read this folder or file, and run what is in it.
    pub fn read(mut self, path: impl AsRef<Path>) -> Self {
        self.read.push(path.as_ref().to_owned());
        self
    }

    /// It may read, write and remove in this folder or file.
    pub fn write(mut self, path: impl AsRef<Path>) -> Self {
        self.write.push(path.as_ref().to_owned());
        self
    }

    /// The most memory it may commit, in bytes.
    pub fn memory(mut self, bytes: u64) -> Self {
        self.memory = Some(bytes);
        self
    }

    /// The network it has of its own.
    pub fn network(mut self, network: Network) -> Self {
        self.network = network;
        self
    }

    /// Whether it may start programs. They are in the same sandbox, and end with it.
    pub fn programs(mut self, may: bool) -> Self {
        self.programs = may;
        self
    }

    /// Its name, as given.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// A program to start in a sandbox.
#[derive(Debug, Clone, Default)]
pub struct Launch {
    /// The program, a full path.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<std::ffi::OsString>,
    /// Its whole environment: nothing else is passed on.
    pub env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    /// Its working folder. `None` is the program's own.
    pub dir: Option<PathBuf>,
}
