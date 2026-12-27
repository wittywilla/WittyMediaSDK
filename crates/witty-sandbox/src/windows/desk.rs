// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A desktop for each room, apart from the one that shows.
//!
//! The system's window library, which many programs load without ever making a window, needs one, and a
//! program without one ends before it begins. Where somebody is signed in, the system lets every
//! AppContainer use the one that shows, and see what is on it. So no room is ever there: the host makes
//! a desktop for each, which only that room's sandbox may open and which nothing else is on. It is on a
//! window station that doesn't show. A service is on such a one already; a host that somebody signed in
//! started makes one, once. The screen and the clipboard belong to the station that shows, which a
//! sandbox can't open.

use super::{Sid, code, last, wide};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io,
    ptr::null_mut,
    sync::{Mutex, PoisonError},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, LocalFree},
    Security::{
        ACL,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, EXPLICIT_ACCESS_W, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, REVOKE_ACCESS,
            SDDL_REVISION_1, SE_WINDOW_OBJECT, SET_ACCESS, SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP,
            TRUSTEE_W,
        },
        DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    },
    System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW, HDESK, HWINSTA,
        SetProcessWindowStation, UOI_FLAGS, UOI_NAME, USEROBJECTFLAGS,
    },
    UI::WindowsAndMessaging::{WINSTA_ACCESSGLOBALATOMS, WINSTA_READATTRIBUTES, WSF_VISIBLE},
};

const GENERIC_ALL: u32 = 0x1000_0000;
const READ_CONTROL: u32 = 0x2_0000;

/// The window station rooms are on, and whether the host itself is on another.
#[derive(Debug, Clone, Copy)]
struct Station {
    handle: HWINSTA,
    apart: bool,
}

// SAFETY: a window station's handle belongs to the process, not to a thread, and this one is never closed.
unsafe impl Send for Station {}

/// The host's own where that doesn't show, else one made for rooms. Held while the host is on the other one.
static STATION: Mutex<Option<Station>> = Mutex::new(None);

/// Makes a window station or a desktop's security: all for the system and the host, and for `who` besides.
fn guarded<T>(who: Option<&str>, make: impl FnOnce(&SECURITY_ATTRIBUTES) -> T) -> io::Result<T> {
    let who = who.map(|w| format!("(A;;GA;;;{w})")).unwrap_or_default();
    // A sandbox runs at low integrity, so what it may use is labelled low.
    let sddl = wide(OsStr::new(&format!("D:P(A;;GA;;;SY)(A;;GA;;;OW){who}S:(ML;;NW;;;LW)")));
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: sddl is NUL-terminated; sd receives a LocalAlloc'd descriptor, freed below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) } == 0 {
        return Err(last("making its desktop's security"));
    }
    let made = make(&SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd, bInheritHandle: 0 });
    // SAFETY: sd was LocalAlloc'd, and is freed once, after its last use.
    unsafe { LocalFree(sd) };
    Ok(made)
}

impl Station {
    /// The one for rooms, found or made once.
    fn get(kept: &mut Option<Self>) -> io::Result<Self> {
        if let Some(s) = *kept {
            return Ok(s);
        }
        // SAFETY: it takes nothing; the handle is the process's own and isn't closed.
        let own = unsafe { GetProcessWindowStation() };
        if own.is_null() {
            return Err(last("finding its window station"));
        }
        let mut flags = USEROBJECTFLAGS { fInherit: 0, fReserved: 0, dwFlags: 0 };
        // SAFETY: flags has the size given.
        let ok =
            unsafe { GetUserObjectInformationW(own, UOI_FLAGS, (&raw mut flags).cast(), size_of::<USEROBJECTFLAGS>() as u32, null_mut()) };
        if ok == 0 {
            return Err(last("reading its window station"));
        }
        let shows = flags.dwFlags & WSF_VISIBLE as u32 != 0;
        let handle = if shows {
            // SAFETY: no name, as only an administrator may give one; attrs is valid for the call.
            let made = guarded(None, |attrs| unsafe { CreateWindowStationW(null_mut(), 0, GENERIC_ALL, attrs) })?;
            if made.is_null() {
                return Err(last("making a window station"));
            }
            made
        } else {
            own
        };
        Ok(*kept.insert(Self { handle, apart: shows }))
    }

    /// Runs `make` with the host on this station, as a desktop is only ever made on the station of the one who
    /// makes it, and takes the host back.
    fn on<T>(self, make: impl FnOnce() -> T) -> io::Result<T> {
        if !self.apart {
            return Ok(make());
        }
        // SAFETY: both handles stay open for the life of the process.
        unsafe {
            let home = GetProcessWindowStation();
            if home.is_null() || SetProcessWindowStation(self.handle) == 0 {
                return Err(last("going to its window station"));
            }
            let made = make();
            if SetProcessWindowStation(home) == 0 {
                return Err(last("coming back from its window station"));
            }
            Ok(made)
        }
    }
}

/// A desktop only one sandbox may open. It goes when this is dropped and the last program on it ended.
#[derive(Debug)]
pub(super) struct Desk {
    desktop: HDESK,
    /// `station\desktop`, as a program is told of it.
    pub(super) name: Vec<u16>,
    _station: OnStation,
}

// SAFETY: a desktop's handle belongs to the process, not to a thread.
unsafe impl Send for Desk {}
// SAFETY: as above; nothing is changed through it.
unsafe impl Sync for Desk {}

impl Desk {
    /// One for this sandbox.
    pub(super) fn new(sid: Sid) -> io::Result<Self> {
        let who = sid.string()?;
        let mut kept = STATION.lock().unwrap_or_else(PoisonError::into_inner);
        let station = Station::get(&mut kept)?;
        let mut called = [0_u16; 256];
        // SAFETY: called has the size given, and stays NUL-terminated.
        let ok = unsafe { GetUserObjectInformationW(station.handle, UOI_NAME, called.as_mut_ptr().cast(), 510, null_mut()) };
        if ok == 0 {
            return Err(last("reading its window station's name"));
        }
        let called = String::from_utf16_lossy(&called[..called.iter().position(|c| *c == 0).unwrap_or(0)]);
        let on_station = OnStation::new(station, sid, &who)?;

        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let own = format!("witty-{}-{n}", std::process::id());
        let w = wide(OsStr::new(&own));
        // The error is read before anything else is asked of the system.
        let desktop = guarded(Some(&who), |attrs| {
            station.on(|| {
                // SAFETY: w is NUL-terminated and attrs valid, for the call; the unused pointers are null as asked.
                let d = unsafe { CreateDesktopW(w.as_ptr(), null_mut(), null_mut(), 0, GENERIC_ALL, attrs) };
                if d.is_null() { Err(last("making its desktop")) } else { Ok(d) }
            })
        })???;
        drop(kept);
        Ok(Self { desktop, name: wide(OsStr::new(&format!(r"{called}\{own}"))), _station: on_station })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // SAFETY: the handle is ours, and closed once.
        unsafe { CloseDesktop(self.desktop) };
    }
}

/// How many desktops of each sandbox there are. Held while the station's permissions change: they are read and
/// written back, so two changes at once would undo one of them.
static ON_STATION: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// A sandbox may use the host's window station. The last of its own takes that back, so that a host that has
/// made many rooms doesn't end with a list too long to add to.
#[derive(Debug)]
struct OnStation {
    station: Station,
    sid: Sid,
    who: String,
}

impl OnStation {
    fn new(station: Station, sid: Sid, who: &str) -> io::Result<Self> {
        let mut all = ON_STATION.lock().unwrap_or_else(PoisonError::into_inner);
        if !all.contains_key(who) {
            open_to(station, &sid, SET_ACCESS)?;
        }
        *all.entry(who.to_owned()).or_default() += 1;
        Ok(Self { station, sid, who: who.to_owned() })
    }
}

impl Drop for OnStation {
    fn drop(&mut self) {
        let mut all = ON_STATION.lock().unwrap_or_else(PoisonError::into_inner);
        let left = all.get(&self.who).map_or(0, |n| n - 1);
        if left > 0 {
            all.insert(self.who.clone(), left);
        } else {
            all.remove(&self.who);
            // It opens nothing any more: the desktop has gone, and no program of the sandbox runs.
            let _ = open_to(self.station, &self.sid, REVOKE_ACCESS);
        }
    }
}

/// Lets a sandbox find its desktop on the rooms' window station, and use its own names of messages there.
/// Not the clipboard, the other desktops or anything else on it. With `REVOKE_ACCESS` it takes that back.
fn open_to(station: Station, sid: &Sid, mode: i32) -> io::Result<()> {
    let station: HANDLE = station.handle;
    let mut old: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: the station is open; old points into sd, which is LocalAlloc'd and freed below.
    let e = unsafe {
        GetSecurityInfo(station, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut old, null_mut(), &mut sd)
    };
    if e != 0 {
        return Err(code("reading its window station's permissions", e as i32));
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: (WINSTA_READATTRIBUTES | WINSTA_ACCESSGLOBALATOMS) as u32 | READ_CONTROL,
        grfAccessMode: mode,
        grfInheritance: 0,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
            ptstrName: sid.0.cast(),
        },
    };
    let mut new: *mut ACL = null_mut();
    // SAFETY: one entry; old is the station's list (or null); new receives a LocalAlloc'd list.
    let mut e = unsafe { SetEntriesInAclW(1, &entry, old, &mut new) };
    if e == 0 {
        // SAFETY: new is a valid list; only the DACL is set. It is freed once.
        unsafe {
            e = SetSecurityInfo(station, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), new, null_mut());
            LocalFree(new.cast());
        }
    }
    // SAFETY: sd was LocalAlloc'd, and is freed once, after old's last use.
    unsafe { LocalFree(sd) };
    if e != 0 { Err(code("opening its window station to it", e as i32)) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station() -> Station {
        Station::get(&mut STATION.lock().unwrap()).unwrap()
    }

    /// The names of those the station's list lets in.
    fn let_in() -> usize {
        let mut list: *mut ACL = null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the station is the process's own; list points into sd, which is freed once, after its last use.
        unsafe {
            let e = GetSecurityInfo(
                station().handle,
                SE_WINDOW_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut list,
                null_mut(),
                &mut sd,
            );
            assert_eq!(e, 0);
            let n = if list.is_null() { 0 } else { usize::from((*list).AceCount) };
            LocalFree(sd);
            n
        }
    }

    #[test]
    fn many_at_once_are_all_let_in_and_none_stays() {
        let before = let_in();
        let one = |n: usize| {
            let sid = Sid::derive(&format!("witty-test-desk-{n}")).unwrap();
            let who = sid.string().unwrap();
            OnStation::new(station(), sid, &who).unwrap()
        };
        let all: Vec<_> = std::thread::scope(|s| {
            let started: Vec<_> = (0..32).map(|n| s.spawn(move || one(n))).collect();
            started.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(let_in(), before + 32);
        let again = one(0);
        drop(all);
        assert_eq!(let_in(), before + 1, "one is still used");
        drop(again);
        assert_eq!(let_in(), before);
    }
}
