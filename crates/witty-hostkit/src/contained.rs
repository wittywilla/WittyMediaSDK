// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sandbox a process is started in, where the system has one that is put round a program from
//! outside: Windows, for now. A host gives it as [`Config::sandbox`](crate::process::Config), and
//! the supervisor starts the process in it; the calls, the log and the limits are the same.
//!
//! A program in it reaches three things of the host's:
//!
//! - its own socket, which it makes in the sandbox and the host opens;
//! - the Host API, at a pipe made with [`listen`], which only that sandbox may open;
//! - its way out ([`Egress`](crate::egress::Egress)), at a pipe made the same way. Programs know a
//!   proxy by its port, and the sandbox has none of this computer's; so a [`Bridge`] is started
//!   beside the process, whose port leads to the pipe.

use std::ffi::OsString;
#[cfg(windows)]
use std::io;
#[cfg(windows)]
pub use witty_sandbox::starting;
pub use witty_sandbox::{Layers, Network, Sandbox, layers};

/// A sandbox for one process, made ready with `Sandbox::prepare`.
#[derive(Debug, Clone)]
pub struct Contained {
    /// The folders, the network and the programs it may use. Give it no memory limit: the
    /// supervisor's budgets hold each program to its own.
    pub sandbox: Sandbox,
    /// How it reaches its way out. `None` when it has none, or has the network itself.
    pub bridge: Option<Bridge>,
}

/// What leads a process to its way out.
#[derive(Debug, Clone)]
pub struct Bridge {
    /// The program that is the bridge, and its arguments: the host's own, which calls
    /// [`bridge_if_asked`] first. The sandbox must be let read it.
    pub command: Vec<String>,
    /// The address of the pipe the way out also serves.
    pub pipe: String,
    /// The port the way out has on this computer ([`Egress::port`](crate::egress::Egress::port)).
    /// In the environment of the process the bridge's stands in its place.
    pub port: u16,
}

/// The variable that makes a host's program a bridge, and says to which pipe.
#[cfg(windows)]
const BRIDGE: &str = "WITTY_BRIDGE";

/// Makes this process a bridge when the supervisor started it as one, and then never returns. A
/// host that uses [`Bridge`] calls it first in its `main`.
pub fn bridge_if_asked() {
    #[cfg(windows)]
    if let Ok(pipe) = std::env::var(BRIDGE) {
        let r = witty_sandbox::bridge(&pipe);
        if let Err(e) = r {
            eprintln!("the bridge to {pipe}: {e}");
        }
        std::process::exit(1);
    }
}

/// Listens at a local socket that only this sandbox may open, besides this account.
#[cfg(windows)]
pub fn listen(sandbox: &Sandbox, address: &str) -> io::Result<witty_api::socket::Listener> {
    let security = sandbox.pipe_security()?;
    witty_api::socket::Listener::bind_with(address, move |o, a| security.create(o, a))
}

/// The environment of a process. A value may hold a path, which needn't be UTF-8.
pub(crate) type Vars = Vec<(String, OsString)>;

/// Puts the bridge's port where the way out's stands in the variables that name a proxy.
#[cfg_attr(not(windows), allow(dead_code))]
fn lead(env: &mut [(String, OsString)], from: u16, to: u16) {
    let (from, to) = (format!("@127.0.0.1:{from}"), format!("@127.0.0.1:{to}"));
    for (k, v) in env {
        if k.to_ascii_lowercase().ends_with("_proxy")
            && let Some(s) = v.to_str()
        {
            *v = s.replace(&from, &to).into();
        }
    }
}

#[cfg(windows)]
pub(crate) use windows::start;

#[cfg(windows)]
mod windows {
    use super::{BRIDGE, Contained, Vars, lead};
    use std::{
        fs::File,
        io::{self, PipeReader, PipeWriter},
        os::windows::io::OwnedHandle,
        path::Path,
        time::Duration,
    };
    use tokio::io::{AsyncBufReadExt, BufReader};
    use witty_sandbox::{Launch, Room, Sandboxed, Stdio, bridge_port};

    /// A process that was started.
    pub(crate) struct Begun {
        pub(crate) process: Sandboxed,
        pub(crate) room: Room,
        /// Its bridge, which isn't the module's own and runs as long as this is kept.
        pub(crate) bridge: Option<Sandboxed>,
        pub(crate) stdin: tokio::fs::File,
        /// What it says, and what its bridge does.
        pub(crate) says: Vec<tokio::fs::File>,
    }

    /// The host's end of a pipe, for async use.
    fn ours(end: impl Into<OwnedHandle>) -> tokio::fs::File {
        tokio::fs::File::from_std(File::from(end.into()))
    }

    fn pipe() -> Result<(PipeReader, PipeWriter), String> {
        io::pipe().map_err(|e| format!("a pipe for it: {e}"))
    }

    /// Starts a process, and its bridge first when it has one. `env` is its whole environment. `alone`
    /// is called when the bridge has ended, just before the process is ended for it.
    pub(crate) async fn start(
        c: &Contained,
        command: &[String],
        dir: &Path,
        mut env: Vars,
        within: Duration,
        alone: impl FnOnce() + Send + 'static,
    ) -> Result<Begun, String> {
        let room = c.sandbox.room(1 + u32::from(c.bridge.is_some())).map_err(|e| e.to_string())?;
        let (mut bridge, mut says) = (None, Vec::new());
        if let Some(b) = &c.bridge {
            let ((out, stdout), (errors, stderr)) = (pipe()?, pipe()?);
            let mut vars = vec![(BRIDGE.to_owned(), b.pipe.clone().into())];
            vars.extend(std::env::var_os("SystemRoot").map(|v| ("SystemRoot".to_owned(), v))); // its sockets need it
            let io = Stdio { stdin: None, stdout: Some(stdout.into()), stderr: Some(stderr.into()) };
            let mut p = spawn(&room, &b.command, None, vars, io).await?;
            // The process is no use without its way out, and starts again with a new one.
            let all = room.clone();
            p.when_ended(move || {
                alone();
                drop(all.kill());
            })
            .map_err(|e| e.to_string())?;
            let mut lines = BufReader::new(ours(out)).lines();
            let port = async {
                while let Ok(Some(l)) = lines.next_line().await {
                    if let Some(p) = bridge_port(&l) {
                        return Some(p);
                    }
                }
                None
            };
            let port = tokio::time::timeout(within, port).await.ok().flatten().ok_or("the bridge to its way out didn't start")?;
            lead(&mut env, b.port, port);
            bridge = Some(p);
            says.push(ours(errors));
        }
        let ((from, stdin), (out, stdout), (errors, stderr)) = (pipe()?, pipe()?, pipe()?);
        let io = Stdio { stdin: Some(from.into()), stdout: Some(stdout.into()), stderr: Some(stderr.into()) };
        let process = spawn(&room, command, Some(dir), env, io).await?;
        says.extend([ours(out), ours(errors)]);
        Ok(Begun { process, room, bridge, stdin: ours(stdin), says })
    }

    /// Starting a program can take a while on a busy computer, so it doesn't hold up the runtime.
    async fn spawn(room: &Room, command: &[String], dir: Option<&Path>, env: Vars, io: Stdio) -> Result<Sandboxed, String> {
        let (program, args) = command.split_first().ok_or("there is no program to run")?;
        let launch = Launch {
            program: program.into(),
            args: args.iter().map(Into::into).collect(),
            env: env.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            dir: dir.map(Into::into),
        };
        let (room, program) = (room.clone(), program.clone());
        let started = tokio::task::spawn_blocking(move || room.spawn(&launch, io));
        started.await.map_err(|e| e.to_string())?.map_err(|e| format!("{program}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_proxys_port_is_led_elsewhere() {
        let e = |k: &str, v: &str| (k.to_owned(), std::ffi::OsString::from(v));
        let mut env = vec![
            e("HTTPS_PROXY", "http://module:s@127.0.0.1:4000"),
            e("http_proxy", "http://m:s@127.0.0.1:4000"),
            e("A", "@127.0.0.1:4000"),
        ];
        super::lead(&mut env, 4000, 5000);
        assert_eq!(env[0].1, "http://module:s@127.0.0.1:5000");
        assert_eq!(env[1].1, "http://m:s@127.0.0.1:5000");
        assert_eq!(env[2].1, "@127.0.0.1:4000");
    }
}
