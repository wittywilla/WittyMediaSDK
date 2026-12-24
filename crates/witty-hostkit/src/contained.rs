// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sandbox a process is started in: on Windows, Linux and macOS. A host gives it as [`Config::sandbox`](crate::process::Config), and
//! the supervisor starts the process in it; the calls, the log and the limits are the same.
//!
//! A program in it reaches three things of the host's:
//!
//! - its own socket, which it makes in the sandbox and the host opens;
//! - the Host API, at a pipe or socket made with [`listen`]. On Windows only that sandbox may open
//!   it; elsewhere a sandbox reaches no socket but those it is given, and the supervisor gives it
//!   this one;
//! - its way out ([`Egress`](crate::egress::Egress)), at a pipe or socket made the same way. Programs
//!   know a proxy by its port, and on Windows and Linux the sandbox has none of this computer's; so a
//!   [`Bridge`] is started beside the process, whose port leads there. On macOS, and on a Linux
//!   without namespaces, there is no bridge: it is let through to the way out's own port.
//!
//! A system may lack a part of the sandbox: [`Sandbox::layers`] says which, and
//! [`Sandbox::refused`] which of them keep this one from being started. The host decides, by
//! [`Sandbox::without`], whether it runs all the same.

use std::ffi::OsString;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use std::io;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub use witty_sandbox::starting;
pub use witty_sandbox::{Layer, Layers, Network, Sandbox, layers};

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
    /// The address of the pipe or socket the way out also serves.
    pub pipe: String,
    /// The port the way out has on this computer ([`Egress::port`](crate::egress::Egress::port)).
    /// In the environment of the process the bridge's stands in its place, where there is a bridge.
    pub port: u16,
}

/// The variable that makes a host's program a bridge, and says to which pipe or socket.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
const BRIDGE: &str = "WITTY_BRIDGE";

/// Makes this process a bridge when the supervisor started it as one, and then never returns. A
/// host that uses [`Bridge`] calls it first in its `main`.
pub fn bridge_if_asked() {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    if let Ok(pipe) = std::env::var(BRIDGE) {
        let r = witty_sandbox::bridge(&pipe);
        if let Err(e) = r {
            eprintln!("the bridge to {pipe}: {e}");
        }
        std::process::exit(1);
    }
}

/// Listens at a local socket that only this sandbox may open, besides this account. The folder it is
/// in should be one only this account can open, as [`witty_api::socket::address`] asks.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn listen(_: &Sandbox, address: &str) -> io::Result<witty_api::socket::Listener> {
    use std::os::unix::fs::PermissionsExt;
    let l = witty_api::socket::Listener::bind(address)?;
    std::fs::set_permissions(address, PermissionsExt::from_mode(0o600))?;
    Ok(l)
}

/// Listens at a local socket that only this sandbox may open, besides this account.
#[cfg(windows)]
pub fn listen(sandbox: &Sandbox, address: &str) -> io::Result<witty_api::socket::Listener> {
    let security = sandbox.pipe_security()?;
    witty_api::socket::Listener::bind_with(address, move |o, a| security.create(o, a))
}

/// Listens at a local socket for a process of this account that is in no sandbox. Its folder keeps the others out.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn listen_own(address: &str) -> io::Result<witty_api::socket::Listener> {
    witty_api::socket::Listener::bind(address)
}

/// Listens at a local socket that only this account may open: a pipe that says nothing can be read by all of them.
#[cfg(windows)]
pub(crate) fn listen_own(address: &str) -> io::Result<witty_api::socket::Listener> {
    let security = witty_sandbox::PipeSecurity::own_account()?;
    witty_api::socket::Listener::bind_with(address, move |o, a| security.create(o, a))
}

/// What a sandboxed process's own socket is called, in its room's folder.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) const SOCKET: &str = "m.sock";

/// The environment of a process. A value may hold a path, which needn't be UTF-8.
pub(crate) type Vars = Vec<(String, OsString)>;

/// Puts the bridge's port where the way out's stands in the variables that name a proxy.
#[cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]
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

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub(crate) use system::{In, Out, begin, start};

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod system {
    use super::{BRIDGE, Contained, Vars, lead};
    use std::{
        io::{self, PipeReader, PipeWriter},
        path::Path,
        time::Duration,
    };
    use tokio::io::{AsyncBufReadExt, BufReader};
    use witty_sandbox::{Launch, Room, Sandboxed, Stdio, bridge_port};

    #[cfg(windows)]
    mod end {
        use std::{fs::File, io, os::windows::io::OwnedHandle};
        pub(crate) type In = tokio::fs::File;
        pub(crate) type Out = tokio::fs::File;

        pub(super) fn reads(end: io::PipeReader) -> io::Result<Out> {
            Ok(tokio::fs::File::from_std(File::from(OwnedHandle::from(end))))
        }

        pub(super) fn writes(end: io::PipeWriter) -> io::Result<In> {
            Ok(tokio::fs::File::from_std(File::from(OwnedHandle::from(end))))
        }
    }

    /// Here a pipe can be waited for, so none takes a thread.
    #[cfg(unix)]
    mod end {
        use std::io;
        pub(crate) type In = tokio::net::unix::pipe::Sender;
        pub(crate) type Out = tokio::net::unix::pipe::Receiver;

        pub(super) fn reads(end: io::PipeReader) -> io::Result<Out> {
            Out::from_owned_fd(end.into())
        }

        pub(super) fn writes(end: io::PipeWriter) -> io::Result<In> {
            In::from_owned_fd(end.into())
        }
    }

    pub(crate) use end::{In, Out};

    /// A process that was started.
    pub(crate) struct Begun {
        pub(crate) process: Sandboxed,
        pub(crate) room: Room,
        /// Its bridge, which isn't the module's own and runs as long as this is kept.
        pub(crate) bridge: Option<Sandboxed>,
        pub(crate) stdin: end::In,
        /// What it says, and what its bridge does.
        pub(crate) says: Vec<end::Out>,
    }

    /// The host's end of a pipe, for async use.
    fn ours(end: PipeReader) -> Result<end::Out, String> {
        end::reads(end).map_err(|e| format!("a pipe from it: {e}"))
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
        let own_ports = c.sandbox.own_ports();
        let sandbox = match &c.bridge {
            // It goes to the way out itself.
            Some(b) if !own_ports => c.sandbox.clone().port(b.port),
            Some(b) => c.sandbox.clone().socket(&b.pipe),
            None => c.sandbox.clone(),
        };
        let bridged = c.bridge.as_ref().filter(|_| own_ports);
        let most = 1 + u32::from(bridged.is_some());
        let room = tokio::task::spawn_blocking(move || sandbox.room(most));
        let room = room.await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        #[cfg(unix)]
        env.push((witty_api::wire::env::MODULE_SOCKET.to_owned(), room.socket(super::SOCKET).into()));
        let (mut bridge, mut says) = (None, Vec::new());
        if let Some(b) = bridged {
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
            let mut lines = BufReader::new(ours(out)?).lines();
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
            says.push(ours(errors)?);
        }
        let (process, stdin, out, errors) = begin(&room, command, Some(dir), env).await?;
        says.extend([out, errors]);
        Ok(Begun { process, room, bridge, stdin, says })
    }

    /// Starts a program in a room, with the host at the other end of its standard input, output and error.
    pub(crate) async fn begin(
        room: &Room,
        command: &[String],
        dir: Option<&Path>,
        env: Vars,
    ) -> Result<(Sandboxed, end::In, end::Out, end::Out), String> {
        let ((from, stdin), (out, stdout), (errors, stderr)) = (pipe()?, pipe()?, pipe()?);
        let io = Stdio { stdin: Some(from.into()), stdout: Some(stdout.into()), stderr: Some(stderr.into()) };
        let process = spawn(room, command, dir, env, io).await?;
        let stdin = end::writes(stdin).map_err(|e| format!("a pipe to it: {e}"))?;
        Ok((process, stdin, ours(out)?, ours(errors)?))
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
