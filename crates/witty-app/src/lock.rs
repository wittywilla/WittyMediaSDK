// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! One app at a time over one folder of data. The first holds a [`Lock`] for as long as it runs, which
//! the system lets go of however it ends. The next one hands what it was asked to open to the first
//! ([`hand_over`]), and ends.
//!
//! The first listens on a free port of this computer only, and takes one line from whoever has the
//! secret, which is in a file only the person can read.

use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use subtle::ConstantTimeEq;

/// The longest line that is read.
const MOST: u64 = 1 << 20;
/// How long either side waits for the other.
const WAITS: Duration = Duration::from_secs(5);

/// The lock of the app that runs.
#[derive(Debug)]
pub struct Lock {
    /// Held open: closing it lets go of the lock.
    _file: File,
    door: PathBuf,
    listens: Option<(SocketAddr, Arc<AtomicBool>)>,
}

/// Why there is no lock.
#[derive(Debug)]
pub enum Refused {
    /// The app runs already.
    Running,
    /// The folder can't be used.
    Io(std::io::Error),
}

/// Where the app that runs is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Door {
    /// `127.0.0.1:1234`
    at: String,
    /// What the next one says to be let in.
    secret: String,
}

/// What the next one says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ask {
    secret: String,
    /// The places in the app to open, or files of this computer. Empty: only show the app.
    open: Vec<String>,
}

fn door(data: &Path) -> PathBuf {
    data.join("running.json")
}

fn write(file: &Path, d: &Door) -> std::io::Result<()> {
    let new = file.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut o = OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&new)?.write_all(&serde_json::to_vec(d)?)?;
    std::fs::rename(&new, file)
}

/// What one that connected asks to open, when it knows the secret.
fn heard(s: &TcpStream, secret: &str) -> Option<Vec<String>> {
    s.set_read_timeout(Some(WAITS)).ok()?;
    let mut line = String::new();
    BufReader::new(s.take(MOST)).read_line(&mut line).ok()?;
    // A browser that was sent here says it speaks HTTP, which is no line of this.
    let a: Ask = serde_json::from_str(&line).ok()?;
    bool::from(a.secret.as_bytes().ct_eq(secret.as_bytes())).then_some(a.open)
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
                Ok(Self { _file: file, door: door(data), listens: None })
            }
            Err(TryLockError::WouldBlock) => Err(Refused::Running),
            Err(TryLockError::Error(e)) => Err(Refused::Io(e)),
        }
    }

    /// Calls `asked` with what each next start of the app was asked to open: bring the app to the front,
    /// and give it to [`App::hand`](crate::App::hand). It is called on a thread of its own, which waits
    /// until then.
    pub fn listen(&mut self, asked: impl Fn(Vec<String>) + Send + 'static) -> std::io::Result<()> {
        // Never another address than the computer's own.
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let (at, secret, over) = (l.local_addr()?, witty_hostkit::secret(), Arc::new(AtomicBool::new(false)));
        write(&self.door, &Door { at: at.to_string(), secret: secret.clone() })?;
        let done = over.clone();
        std::thread::Builder::new().name("witty-app-lock".into()).spawn(move || {
            for s in l.incoming() {
                if done.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(mut s) = s else { continue };
                let said = heard(&s, &secret);
                let _ = s.set_write_timeout(Some(WAITS));
                let _ = s.write_all(if said.is_some() { b"ok\n" } else { b"no\n" });
                if let Some(open) = said {
                    asked(open);
                }
            }
        })?;
        self.listens = Some((at, over));
        Ok(())
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.door);
        if let Some((at, over)) = self.listens.take() {
            over.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect_timeout(&at, WAITS); // wakes the thread, which then ends
        }
    }
}

/// Hands what this one was asked to open to the one that runs over the same data, waiting a little for
/// one that is still starting. What went wrong is said in words for the person.
pub fn hand_over(data: &Path, open: &[String]) -> Result<(), String> {
    let mut last = String::from("it hasn't said where it can be reached");
    for _ in 0..20 {
        let there = std::fs::read(door(data)).ok().and_then(|b| serde_json::from_slice::<Door>(&b).ok());
        match there.map(|d| send(&d, open)) {
            Some(Ok(())) => return Ok(()),
            Some(Err(e)) => last = e,
            None => {}
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err(format!("The app is running already, and it didn't answer: {last}"))
}

fn send(d: &Door, open: &[String]) -> Result<(), String> {
    // Only ever this computer, whatever the file says.
    let at: SocketAddr = d.at.parse().map_err(|_| "its address can't be read".to_owned())?;
    if !at.ip().is_loopback() {
        return Err("its address isn't this computer's".into());
    }
    let say = |e: std::io::Error| e.to_string();
    let mut s = TcpStream::connect_timeout(&at, WAITS).map_err(say)?;
    s.set_read_timeout(Some(WAITS)).map_err(say)?;
    s.set_write_timeout(Some(WAITS)).map_err(say)?;
    let mut line = serde_json::to_string(&Ask { secret: d.secret.clone(), open: open.to_vec() }).map_err(|e| e.to_string())?;
    line.push('\n');
    s.write_all(line.as_bytes()).map_err(say)?;
    let mut answer = String::new();
    s.take(16).read_to_string(&mut answer).map_err(say)?;
    if answer.trim() == "ok" { Ok(()) } else { Err("it refused".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn there(data: &Path) -> Door {
        serde_json::from_slice(&std::fs::read(door(data)).unwrap()).unwrap()
    }

    #[test]
    fn only_one_app_has_a_folder_and_the_next_can_when_it_ends() {
        let d = tempfile::tempdir().unwrap();
        let mut first = Lock::take(d.path()).unwrap();
        assert!(matches!(Lock::take(d.path()), Err(Refused::Running)));
        first.listen(|_| ()).unwrap();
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
    fn the_next_one_hands_over_only_with_the_secret() {
        let d = tempfile::tempdir().unwrap();
        let (tell, told) = mpsc::channel();
        let mut lock = Lock::take(d.path()).unwrap();
        lock.listen(move |open| tell.send(open).unwrap()).unwrap();
        let real = there(d.path());
        for secret in ["", "guess", &real.secret[1..]] {
            assert!(send(&Door { secret: secret.into(), ..real.clone() }, &["/x".into()]).is_err(), "{secret:?}");
        }
        assert!(told.try_recv().is_err(), "nothing was opened for them");
        hand_over(d.path(), &["/settings".into()]).unwrap();
        assert_eq!(told.recv().unwrap(), ["/settings"]);
    }

    #[test]
    fn a_page_of_a_browser_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let (tell, told) = mpsc::channel();
        let mut lock = Lock::take(d.path()).unwrap();
        lock.listen(move |open| tell.send(open).unwrap()).unwrap();
        let real = there(d.path());
        let mut s = TcpStream::connect(&real.at).unwrap();
        let post = format!("POST / HTTP/1.1\r\nHost: {}\r\n\r\n{{\"secret\":\"{}\",\"open\":[]}}\n", real.at, real.secret);
        // It hangs up at the first line, which may be before the rest is sent.
        let _ = s.write_all(post.as_bytes());
        let mut answer = String::new();
        let _ = s.read_to_string(&mut answer);
        assert!(!answer.contains("ok") && told.try_recv().is_err());
    }

    #[test]
    fn it_listens_on_this_computer_only_and_asks_no_other() {
        let d = tempfile::tempdir().unwrap();
        let mut lock = Lock::take(d.path()).unwrap();
        lock.listen(|_| ()).unwrap();
        assert!(there(d.path()).at.parse::<SocketAddr>().unwrap().ip().is_loopback());
        let far = Door { at: "192.0.2.1:80".into(), secret: "s".into() };
        assert!(send(&far, &[]).unwrap_err().contains("this computer"));
    }
}
