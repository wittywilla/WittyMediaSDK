// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tries one way out of the sandbox, for the tests. `probe <what> [argument]`; it ends with 0 if
//! it got through, 3 if it was stopped (saying how on standard error), and 2 if it was asked wrongly.
//!
//! - `read PATH`, `write PATH`: reads or writes a file.
//! - `connect HOST:PORT`: opens a TCP connection.
//! - `spawn`: starts a program of its own.
//! - `alloc MB`: commits that much memory.
//! - `pipe NAME`: opens the named pipe `\\.\pipe\NAME` to read and write.
//! - `loop`: opens a TCP connection to a port of its own.
//! - `serve NAME`: makes the named pipe `\\.\pipe\LOCAL\NAME` and waits for the host to open it.
//! - `bridge ADDRESS`: is the bridge to the pipe at that address.
//! - `ask PORT`: connects to that port of this computer, says `hello`, and reads what comes back.
//! - `again ...`: starts itself with the rest, and ends as that did.
//! - `env NAME`: says the variable's value.
//! - `take PID`: opens that process to write to its memory and run code in it.
//! - `sleep SECONDS`: waits, to be ended from outside.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::ExitCode,
    time::Duration,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.get(1).cloned().unwrap_or_default();
    let tried: Result<(), String> = match args.first().map(String::as_str) {
        Some("read") => std::fs::read(&arg).map(drop).map_err(|e| e.to_string()),
        Some("write") => std::fs::write(&arg, b"out").map_err(|e| e.to_string()),
        Some("connect") => match arg.parse() {
            Ok(a) => TcpStream::connect_timeout(&a, Duration::from_secs(3)).map(drop).map_err(|e| e.to_string()),
            Err(e) => return wrong(&e.to_string()),
        },
        Some("spawn") => {
            let cmd = std::env::var("SystemRoot")
                .map(|r| format!(r"{r}\System32\cmd.exe"))
                .unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into());
            match std::process::Command::new(cmd).args(["/c", "exit 7"]).status() {
                // A program that started and ran is out, whatever it ended with.
                Ok(s) => {
                    let _ = writeln!(std::io::stderr(), "it ran, and ended with {s}");
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            }
        }
        Some("alloc") => match arg.parse::<usize>() {
            Ok(mb) => alloc(mb << 20),
            Err(e) => return wrong(&e.to_string()),
        },
        Some("env") => {
            let _ = writeln!(std::io::stderr(), "{}", std::env::var(&arg).unwrap_or_default());
            Ok(())
        }
        Some("sleep") => {
            std::thread::sleep(Duration::from_secs(arg.parse().unwrap_or(60)));
            Ok(())
        }
        Some("pipe") => {
            std::fs::OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\{arg}")).map(drop).map_err(|e| e.to_string())
        }
        Some("loop") => TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string()).and_then(|l| {
            let at = l.local_addr().map_err(|e| e.to_string())?;
            TcpStream::connect_timeout(&at, Duration::from_secs(3)).map(drop).map_err(|e| e.to_string())
        }),
        Some("ask") => ask(&arg).map_err(|e| e.to_string()),
        Some("again") => {
            let run = || std::process::Command::new(std::env::current_exe()?).args(&args[1..]).status();
            match run() {
                Ok(s) => return ExitCode::from(s.code().and_then(|c| c.try_into().ok()).unwrap_or(1)),
                Err(e) => return wrong(&format!("it didn't start: {e}")),
            }
        }
        #[cfg(windows)]
        Some("bridge") => witty_sandbox::bridge(&arg).map_err(|e| e.to_string()),
        #[cfg(windows)]
        Some("take") => match arg.parse() {
            Ok(pid) => take(pid).map_err(|e| e.to_string()),
            Err(e) => return wrong(&format!("{e}")),
        },
        #[cfg(windows)]
        Some("serve") => serve(&arg).map_err(|e| e.to_string()),
        _ => return wrong("read, write, connect, spawn, alloc or pipe"),
    };
    match tried {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            ExitCode::from(3)
        }
    }
}

fn wrong(why: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "{why}");
    ExitCode::from(2)
}

/// Commits `bytes` and touches each page, so it is really held.
fn alloc(bytes: usize) -> Result<(), String> {
    let mut v: Vec<u8> = Vec::new();
    v.try_reserve_exact(bytes).map_err(|e| e.to_string())?;
    v.resize(bytes, 1);
    std::hint::black_box(&v);
    Ok(())
}

fn ask(port: &str) -> std::io::Result<()> {
    let mut c = TcpStream::connect(format!("127.0.0.1:{port}"))?;
    c.write_all(b"hello")?;
    let mut said = String::new();
    c.read_to_string(&mut said)?;
    writeln!(std::io::stderr(), "{said}")
}

/// Opens a process with all it takes to run code in it.
#[cfg(windows)]
#[allow(unsafe_code)]
fn take(pid: u32) -> std::io::Result<()> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_CREATE_THREAD, PROCESS_VM_OPERATION, PROCESS_VM_WRITE};
    // SAFETY: it takes no pointers.
    let h = unsafe { OpenProcess(PROCESS_CREATE_THREAD | PROCESS_VM_OPERATION | PROCESS_VM_WRITE, 0, pid) };
    if h.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: h is a new handle, ours.
    drop(unsafe { OwnedHandle::from_raw_handle(h) });
    Ok(())
}

/// Makes a pipe the host opens, and answers what it says.
#[cfg(windows)]
fn serve(name: &str) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        let mut s =
            tokio::net::windows::named_pipe::ServerOptions::new().first_pipe_instance(true).create(format!(r"\\.\pipe\LOCAL\{name}"))?;
        writeln!(std::io::stderr(), "ready")?;
        s.connect().await?;
        let mut b = [0; 5];
        s.read_exact(&mut b).await?;
        s.write_all(&b).await?;
        s.flush().await?;
        std::future::pending().await
    })
}
