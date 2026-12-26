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
//! - **Linux:** namespaces of its own (user, mount, process, network, IPC), with a file system that
//!   holds only what it was given; Landlock; seccomp; no way to gain rights; rlimits, and a cgroup
//!   where the system hands one over. Where namespaces are refused, as in most containers, the rest
//!   still holds and [`Sandbox::layers`] says what is missing.
//! - **macOS:** a Seatbelt profile made for each program, put on by the system's `sandbox-exec`
//!   before the program starts, and rlimits.
//! - **Elsewhere:** none, and nothing is started.
//!
//! On Linux and macOS the policy is put on at each start and leaves nothing behind, so
//! [`Sandbox::prepare`] only checks it.
//!
//! A program is never started with less than its policy asks: [`Room::spawn`] refuses when the
//! system lacks a layer, unless the host has said [`Sandbox::without`] that layer.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod bridge;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod uses;
#[cfg(windows)]
mod windows;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use bridge::{bridge, bridge_port};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use unix::{Room, Sandboxed, Stdio, remove, starting, withdraw, withdraw_exactly};
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use uses::Over;
#[cfg(windows)]
pub use windows::{Pipe, PipeSecurity, Room, Sandboxed, Stdio, remove, starting, withdraw, withdraw_exactly};

/// One part of the policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Layer {
    /// Only the folders and files it is given.
    Files,
    /// No network but the way out it is handed.
    Network,
    /// No local socket of another program but those it is given.
    Sockets,
    /// It can't start programs.
    Programs,
    /// It can't see into, end or change a process outside its sandbox.
    Processes,
    /// Its memory is limited.
    Memory,
    /// It can't gain rights, nor use the system calls that only a system's own programs need.
    Rights,
}

impl Layer {
    /// Each of them.
    pub const ALL: [Self; 7] = [Self::Files, Self::Network, Self::Sockets, Self::Programs, Self::Processes, Self::Memory, Self::Rights];

    /// What a system without it doesn't stop, for an administrator to read.
    pub fn missing(self) -> &'static str {
        match self {
            Self::Files => "it can open files it wasn't given",
            Self::Network => "it can reach the network, or ports of this computer, that it wasn't given",
            Self::Sockets => "it can connect to other programs' local sockets",
            Self::Programs => "it can start programs",
            Self::Processes => "it can look into or end other processes of the server's account",
            Self::Memory => "its memory isn't limited",
            Self::Rights => "it isn't kept from gaining rights",
        }
    }
}

/// Which parts of the policy are enforced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Layers {
    /// [`Layer::Files`].
    pub files: bool,
    /// [`Layer::Network`].
    pub network: bool,
    /// [`Layer::Sockets`].
    pub sockets: bool,
    /// [`Layer::Programs`].
    pub programs: bool,
    /// [`Layer::Processes`].
    pub processes: bool,
    /// [`Layer::Memory`].
    pub memory: bool,
    /// [`Layer::Rights`].
    pub rights: bool,
}

impl Layers {
    #[cfg_attr(not(windows), allow(dead_code))]
    const fn every(on: bool) -> Self {
        Self { files: on, network: on, sockets: on, programs: on, processes: on, memory: on, rights: on }
    }

    /// Whether this one is enforced.
    pub fn has(&self, layer: Layer) -> bool {
        match layer {
            Layer::Files => self.files,
            Layer::Network => self.network,
            Layer::Sockets => self.sockets,
            Layer::Programs => self.programs,
            Layer::Processes => self.processes,
            Layer::Memory => self.memory,
            Layer::Rights => self.rights,
        }
    }

    /// Those that aren't enforced.
    pub fn missing(&self) -> Vec<Layer> {
        Layer::ALL.into_iter().filter(|l| !self.has(*l)).collect()
    }
}

/// What this system enforces for a sandbox with no network, no way out and no programs. What it
/// does for another is [`Sandbox::layers`].
pub fn layers() -> Layers {
    Sandbox::new("any").layers()
}

/// How a sandbox is held to its memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryHeld {
    /// The system refuses what goes over, or ends the sandbox that asks for it.
    Enforced,
    /// The host looks ten times a second and ends a sandbox that is over, so it can be over for a
    /// moment. On Linux each of its programs also has the whole as a hard limit of its own.
    Measured,
}

/// How this system holds a sandbox to its memory, for an administrator to see.
pub fn memory_held() -> MemoryHeld {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if system::measured() {
        return MemoryHeld::Measured;
    }
    MemoryHeld::Enforced
}

/// The network a sandboxed program has of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    /// None, not even this computer's own ports, but for those of its own sandbox.
    #[default]
    None,
    /// The internet and the home network, both ways. Still not this computer's own ports, but on
    /// Linux, which can't keep them out: there [`Layers::network`] is false.
    Open,
}

/// One sandbox: a name, which stays the same for a module from run to run, and its policy.
#[derive(Debug, Clone)]
// Windows needs no word on sockets, ports or the graphics card.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub struct Sandbox {
    name: String,
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
    memory: Option<u64>,
    threads: Option<u32>,
    /// So many cores, kept busy for so long.
    processor: Option<(f64, Duration)>,
    processor_time: Option<Duration>,
    network: Network,
    programs: bool,
    sockets: Vec<PathBuf>,
    port: Option<u16>,
    devices: Vec<PathBuf>,
    gpu: bool,
    /// It may also have the system encode and decode video with the graphics card.
    coders: bool,
    without: Vec<Layer>,
    /// The open files behind some of `read` and `write`: only what they are is given.
    exact: Vec<(PathBuf, Arc<File>)>,
    home: Option<PathBuf>,
    makes_code: bool,
    reads_settings: bool,
    alone: bool,
}

impl Sandbox {
    /// A sandbox that may read and write nothing, with no network, no programs of its own and no
    /// memory limit. `name` says whose it is, such as a module's id: the same name is the same
    /// sandbox, and has what it was given before.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            read: Vec::new(),
            write: Vec::new(),
            memory: None,
            threads: None,
            processor: None,
            processor_time: None,
            network: Network::None,
            programs: false,
            sockets: Vec::new(),
            port: None,
            devices: Vec::new(),
            gpu: false,
            coders: false,
            without: Vec::new(),
            exact: Vec::new(),
            home: None,
            makes_code: true,
            reads_settings: true,
            alone: false,
        }
    }

    /// It may read this folder or file, and run what is in it.
    pub fn read(mut self, path: impl AsRef<Path>) -> Self {
        self.read.push(path.as_ref().to_owned());
        self
    }

    /// It may read, write and remove in this folder or file. On Linux and macOS nothing in it can be
    /// run or loaded as code.
    pub fn write(mut self, path: impl AsRef<Path>) -> Self {
        self.write.push(path.as_ref().to_owned());
        self
    }

    /// As [`read`](Self::read), for a path somebody else could change in the meantime: it is given
    /// only while it is the very file or folder `open` is, and no part of it a link. `path` must be
    /// the one it really has ([`Path::canonicalize`]). On Windows open it so that nobody can move it
    /// (shared to read and write, and not to delete), until [`prepare`](Self::prepare) is done.
    pub fn read_exactly(mut self, path: impl AsRef<Path>, open: Arc<File>) -> Self {
        self.exact.push((path.as_ref().to_owned(), open));
        self.read(path)
    }

    /// As [`write`](Self::write), and as exactly as [`read_exactly`](Self::read_exactly).
    pub fn write_exactly(mut self, path: impl AsRef<Path>, open: Arc<File>) -> Self {
        self.exact.push((path.as_ref().to_owned(), open));
        self.write(path)
    }

    /// Its home folder, one it may [write](Self::write), in place of one that goes with the room.
    /// Windows has no home of a room's own: there the launch's variables say it.
    pub fn home(mut self, path: impl AsRef<Path>) -> Self {
        self.home = Some(path.as_ref().to_owned());
        self
    }

    /// Whether one that is [`alone`](Self::alone) may read the settings Windows keeps for every program. It may, unless
    /// this says no: they say whose computer it is, by its name, its number and who signs in. Without them Windows' own
    /// sockets and graphics don't start, and no library with a manifest of its own is loaded. One that
    /// [draws](Self::draws) needs them. Linux and macOS have no such settings, and this changes nothing there.
    pub fn reads_settings(mut self, may: bool) -> Self {
        self.reads_settings = may;
        self
    }

    /// Whether it may make code and run it, as a program that translates another's does. It may,
    /// unless this says no.
    pub fn makes_code(mut self, may: bool) -> Self {
        self.makes_code = may;
        self
    }

    /// Whether it is shut in with nothing but its standard input and output. It then has no local
    /// socket at all, not even in its own folders, and is the only program it can ever be: it can't
    /// become another file it may [read](Self::read) either. This holds over
    /// [`programs`](Self::programs), [`network`](Self::network), [`socket`](Self::socket) and
    /// [`port`](Self::port), whatever they say. On Windows it can't make any socket, except that one
    /// that [draws](Self::draws) can open a port of its own, which no other program reaches. On Linux
    /// it can also be the system's program loader, which only loads what it could load itself.
    pub fn alone(mut self, only: bool) -> Self {
        self.alone = only;
        self
    }

    /// What it is held to: one that is [`alone`](Self::alone) has none of what that rules out.
    fn settled(&self) -> Self {
        let mut s = self.clone();
        if s.alone {
            (s.programs, s.network, s.port, s.coders) = (false, Network::None, None, false);
            s.sockets.clear();
        }
        s
    }

    /// On Windows: whether it has less than any AppContainer. The drivers of graphics cards for OpenGL don't
    /// work there, so one that draws hasn't.
    #[cfg(windows)]
    fn has_fewer_rights(&self) -> bool {
        self.alone && !self.gpu
    }

    /// Whether named shared memory of its own can be given here, which no other program can open.
    pub fn own_shared_memory(&self) -> bool {
        #[cfg(target_os = "linux")]
        return system::own_shared_memory();
        #[cfg(not(target_os = "linux"))]
        return cfg!(windows);
    }

    /// The most memory it may commit, in bytes. Without a cgroup, Linux holds each of its programs
    /// to it alone; macOS ends it soon after it goes over.
    pub fn memory(mut self, bytes: u64) -> Self {
        self.memory = Some(bytes);
        self
    }

    /// The most threads all its programs may have together. The host looks four times a second and ends
    /// the room when it has more, on every system.
    pub fn threads(mut self, most: u32) -> Self {
        self.threads = Some(most);
        self
    }

    /// How many cores all its programs together may keep busy for as long as `span`. The host looks
    /// four times a second and ends the room once it has had more processor time than that in any such
    /// span: sooner the more it takes, and never for a short burst.
    pub fn processor(mut self, cores: f64, span: Duration) -> Self {
        self.processor = Some((cores, span));
        self
    }

    /// The most processor time it may have in all its life, which the system itself holds: each program
    /// to it alone on Linux and macOS, and all of them together on Windows. It is there for when
    /// nobody watches [`processor`](Self::processor) any more.
    pub fn processor_time(mut self, most: Duration) -> Self {
        self.processor_time = Some(most);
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

    /// It may connect to this local socket of the host's. Windows needs none of this: there the pipe
    /// says who may open it.
    pub fn socket(mut self, path: impl AsRef<Path>) -> Self {
        self.sockets.push(path.as_ref().to_owned());
        self
    }

    /// It may connect to this port of this computer: its way out, where it needs no bridge
    /// ([`own_ports`](Self::own_ports)). Where the ports are its own this changes nothing.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// It may read and write this device (`/dev/...`). Not on Windows, where [`prepare`](Self::prepare)
    /// refuses it.
    pub fn device(mut self, path: impl AsRef<Path>) -> Self {
        self.devices.push(path.as_ref().to_owned());
        self
    }

    /// It may use the graphics card, to encode and decode video. On Linux that takes the card's
    /// drivers, so it may then read and load every library in the system's library folders. An
    /// AppContainer always may.
    ///
    /// On macOS the system's coders come with its service for certificates, which fetches what a
    /// certificate names. So with no [`network`](Self::network) of its own [`Layers::network`] is false
    /// there. A program that only draws asks for [`draws`](Self::draws) instead.
    pub fn gpu(mut self, may: bool) -> Self {
        self.gpu = may;
        self.coders = may;
        self
    }

    /// It may draw with the graphics card, and no more: everything of [`gpu`](Self::gpu) but the
    /// system's video coders where those are a service apart, as on macOS. It opens no way to the
    /// network on any system.
    pub fn draws(mut self, may: bool) -> Self {
        self.gpu = may;
        self.coders = false;
        self
    }

    /// An administrator has agreed that it runs on a system that doesn't enforce this layer. Without
    /// this it isn't started there.
    pub fn without(mut self, layer: Layer) -> Self {
        self.without.push(layer);
        self
    }

    /// Which layers this system enforces for this very sandbox. [`Layers::programs`] is also true
    /// where it may start programs: there is nothing left to enforce.
    pub fn layers(&self) -> Layers {
        #[cfg(windows)]
        return Layers { network: self.has_fewer_rights() || windows::network_is_kept(), ..Layers::every(true) };
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return system::layers(&self.settled());
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        return Layers::every(false);
    }

    /// The layers it needs that this system lacks and nobody agreed to do [`without`](Self::without):
    /// it isn't started while there are any.
    pub fn refused(&self) -> Vec<Layer> {
        let mut all = self.layers().missing();
        all.retain(|l| !self.without.contains(l) && (*l != Layer::Memory || self.memory.is_some()));
        all
    }

    /// The layers this system lacks that it is started without, as somebody [agreed](Self::without):
    /// for a warning wherever it is shown.
    pub fn waived(&self) -> Vec<Layer> {
        let mut all = self.layers().missing();
        all.retain(|l| self.without.contains(l) && (*l != Layer::Memory || self.memory.is_some()));
        all
    }

    /// Whether this computer's ports aren't there for it, only those of its own sandbox. Then it needs
    /// a [`bridge`] to its way out; elsewhere it is let through to the way out's own [`port`](Self::port).
    pub fn own_ports(&self) -> bool {
        #[cfg(target_os = "linux")]
        return system::own_ports(self);
        #[cfg(not(target_os = "linux"))]
        return cfg!(windows);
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
