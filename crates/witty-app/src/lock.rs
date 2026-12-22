// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One app at a time over one folder of data. The first holds a lock for as long as it runs, which the
//! system lets go of however it ends. The next hands what it was asked to open to the first, and ends.

use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

/// The header the secret of the hand-over is in.
pub const HEADER: &str = "x-witty-app";

/// The lock of the app that runs.
#[derive(Debug)]
pub struct Lock {
    /// Held open: closing it lets go of the lock.
    _file: File,
    door: PathBuf,
}

/// Why there is no lock.
#[derive(Debug)]
pub enum Refused {
    /// The app runs already.
    Running,
    /// The folder can't be used.
    Io(std::io::Error),
}

/// Where the app that runs takes what the next one was asked to open. It is in a file only the
/// person can read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Door {
    /// `127.0.0.1:1234`
    pub at: String,
    /// What the next one says to be let in.
    pub secret: String,
}

/// What the next one asks of the first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    /// The places in the app to open, or files of this computer. Empty: only show the app.
    pub open: Vec<String>,
}

fn door(data: &Path) -> PathBuf {
    data.join("running.json")
}

impl Lock {
    /// Takes the lock of a folder of data, which is made when it isn't there.
    pub fn take(data: &Path) -> Result<Self, Refused> {
        std::fs::create_dir_all(data).map_err(Refused::Io)?;
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(data.join("running.lock")).map_err(Refused::Io)?;
        match file.try_lock() {
            Ok(()) => {
                // What one that crashed left behind leads nowhere.
                let _ = std::fs::remove_file(door(data));
                Ok(Self { _file: file, door: door(data) })
            }
            Err(TryLockError::WouldBlock) => Err(Refused::Running),
            Err(TryLockError::Error(e)) => Err(Refused::Io(e)),
        }
    }

    /// Says where the next one can hand over what it was asked to open.
    pub fn tell(&self, d: &Door) -> std::io::Result<()> {
        let new = self.door.with_extension("new");
        let _ = std::fs::remove_file(&new);
        let mut o = OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        o.open(&new)?.write_all(&serde_json::to_vec(d)?)?;
        std::fs::rename(&new, &self.door)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.door);
    }
}

/// Hands what this one was asked to open to the one that runs, waiting a little for one that is still
/// starting.
pub fn hand_over(data: &Path, ask: &Ask) -> Result<(), String> {
    let mut last = String::from("it hasn't said where it can be reached");
    for _ in 0..20 {
        let there = std::fs::read(door(data)).ok().and_then(|b| serde_json::from_slice::<Door>(&b).ok());
        match there.map(|d| send(&d, ask)) {
            Some(Ok(())) => return Ok(()),
            Some(Err(e)) => last = e,
            None => {}
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!("The app is running already, and it didn't answer: {last}"))
}

fn send(d: &Door, ask: &Ask) -> Result<(), String> {
    // Only ever this computer, whatever the file says.
    let at: SocketAddr = d.at.parse().map_err(|_| "its address can't be read".to_owned())?;
    if !at.ip().is_loopback() || d.secret.bytes().any(|b| b.is_ascii_control()) {
        return Err("its address isn't this computer's".into());
    }
    let say = |e: std::io::Error| e.to_string();
    let mut s = TcpStream::connect_timeout(&at, Duration::from_secs(2)).map_err(say)?;
    s.set_read_timeout(Some(Duration::from_secs(5))).map_err(say)?;
    s.set_write_timeout(Some(Duration::from_secs(5))).map_err(say)?;
    let body = serde_json::to_string(ask).map_err(|e| e.to_string())?;
    let head = format!(
        "POST /app/ask HTTP/1.1\r\nHost: {}\r\n{HEADER}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        d.at,
        d.secret,
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|()| s.write_all(body.as_bytes())).map_err(say)?;
    let mut answer = Vec::new();
    s.take(4096).read_to_end(&mut answer).map_err(say)?;
    let status = String::from_utf8_lossy(&answer).split_whitespace().nth(1).unwrap_or_default().to_owned();
    if status.starts_with('2') { Ok(()) } else { Err(format!("it answered {status}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_app_has_a_folder_and_the_next_can_when_it_ends() {
        let d = tempfile::tempdir().unwrap();
        let first = Lock::take(d.path()).unwrap();
        assert!(matches!(Lock::take(d.path()), Err(Refused::Running)));
        first.tell(&Door { at: "127.0.0.1:1".into(), secret: "s".into() }).unwrap();
        assert!(door(d.path()).is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(door(d.path())).unwrap().permissions().mode() & 0o777, 0o600, "nobody else reads the secret");
        }
        drop(first);
        assert!(!door(d.path()).exists(), "what it said goes with it");
        assert!(Lock::take(d.path()).is_ok());
    }

    #[test]
    fn another_folder_is_another_app() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let _one = Lock::take(a.path()).unwrap();
        assert!(Lock::take(b.path()).is_ok());
    }

    #[test]
    fn nothing_is_handed_to_another_computer() {
        let d = Door { at: "192.0.2.1:80".into(), secret: "s".into() };
        assert!(send(&d, &Ask::default()).unwrap_err().contains("this computer"));
        let d = Door { at: "127.0.0.1:1".into(), secret: "s\r\nx: y".into() };
        assert!(send(&d, &Ask::default()).is_err());
    }
}
