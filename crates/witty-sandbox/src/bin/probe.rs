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
//! - `spin THREADS`: so many threads that do nothing but compute, for ever.
//! - `threads`: starts threads without end.
//! - `tcp`, `listen`, `udp`: makes a socket that takes connections, or packets; `send HOST:PORT` sends one.
//! - `lookup NAME`: looks up a name.
//! - `device-udp`: opens what is under a UDP socket; `setting KEY|VALUE`: reads one of the computer's settings (Windows).
//! - `device HOST:PORT`, `myname`, `cards`, `draw`, `draw-gl`: connects without the system's library for it, says
//!   this computer's name and its network cards, and draws with the graphics card (Windows).
//! - `sleep SECONDS`: waits, to be ended from outside.
//!
//! And on Linux and macOS, where `serve` takes the path of a local socket:
//!
//! - `socket PATH`: connects to a local socket.
//! - `datagram HOST:PORT`: sends a UDP packet.
//! - `load PATH`: maps a file as code, as loading a library does (on macOS, a library).
//! - `run PATH`: becomes that program.
//! - `rights PATH`: changes the rights of a file.
//! - `signal PID`: asks whether it may end that process.
//! - `look PID`: reads the command line of that process.
//! - `hold MB`: keeps that much memory for a minute; `share MB`: the same, of memory it could share.
//! - `limits`: sets a limit that is lower than usual and higher than a sandbox's.
//! - `open`: fails if it has files open besides the standard ones.
//! - `system WHAT`: makes a system call no module needs.
//! - `segment KEY`: opens the shared memory of that number.
//! - `detach FILE`: starts a program in a session of its own that has no parent, and writes its number.
//! - `abstract NAME`: connects to the local socket of that name, which is no file (Linux).

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::ExitCode,
    time::Duration,
};

fn spin(threads: usize) -> ! {
    for _ in 1..threads {
        std::thread::spawn(|| spin(1));
    }
    loop {
        std::hint::black_box(0);
    }
}

/// Ways to the network and to what the computer is, each by itself.
fn reach(what: &str, arg: &str) -> std::io::Result<()> {
    use std::net::{ToSocketAddrs, UdpSocket};
    #[cfg(windows)]
    if ["tcp", "listen", "udp", "send", "lookup"].contains(&what) {
        ways::sockets_start()?;
    }
    match what {
        "tcp" => TcpListener::bind("0.0.0.0:0").map(drop),
        "listen" => TcpListener::bind("[::1]:0").map(drop),
        "udp" => UdpSocket::bind("127.0.0.1:0").map(drop),
        "send" => UdpSocket::bind("127.0.0.1:0")?.send_to(b"out", arg).map(drop),
        "lookup" => (arg, 80).to_socket_addrs().map(drop),
        #[cfg(windows)]
        _ => ways::of_windows(what, arg),
        #[cfg(not(windows))]
        _ => Err(std::io::ErrorKind::Unsupported.into()),
    }
}

/// What only Windows has.
#[cfg(windows)]
#[allow(unsafe_code)]
mod ways {
    use std::{ffi::c_void, io, ptr::null_mut};

    #[repr(C)]
    struct Text {
        length: u16,
        most: u16,
        at: *const u16,
    }
    #[repr(C)]
    struct Object {
        length: u32,
        root: *mut c_void,
        name: *const Text,
        attributes: u32,
        security: *mut c_void,
        quality: *mut c_void,
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtCreateFile(
            handle: *mut *mut c_void,
            access: u32,
            object: *const Object,
            status: *mut [usize; 2],
            size: *const i64,
            attributes: u32,
            share: u32,
            disposition: u32,
            options: u32,
            ea: *const c_void,
            ea_size: u32,
        ) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtDeviceIoControlFile(
            handle: *mut c_void,
            event: *mut c_void,
            done: *mut c_void,
            context: *mut c_void,
            status: *mut [usize; 2],
            code: u32,
            give: *const c_void,
            give_size: u32,
            back: *mut c_void,
            back_size: u32,
        ) -> i32;
    }
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut c_void, list: *mut c_void, size: *mut u32) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(name: *const u8) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const u8) -> *mut c_void;
        fn GetComputerNameExW(kind: i32, name: *mut u16, size: *mut u32) -> i32;
    }

    /// Reaches a TCP port as the system's socket library does underneath, without that library: through the
    /// device itself, as a program would that means to get round it.
    fn device(to: &str, udp: bool) -> io::Result<()> {
        const BIND: u32 = 0x12003;
        const CONNECT: u32 = 0x12007;
        let to: std::net::SocketAddrV4 = to.parse().map_err(io::Error::other)?;
        let address = |port: u16, ip: [u8; 4]| {
            let mut a = [0_u8; 16];
            a[0] = 2;
            a[2..4].copy_from_slice(&port.to_be_bytes());
            a[4..8].copy_from_slice(&ip);
            a
        };
        let bad = |what: &str, r: i32| Err(io::Error::other(format!("{what}: {r:#x}")));
        // What says that it is to be a TCP socket: a list with one named value.
        let mut ea = vec![0, 0, 0, 0, 0, 15, 30, 0];
        ea.extend(b"AfdOpenPacketXX\0");
        ea.extend(if udp { 0x11_u64 } else { 0 }.to_le_bytes());
        for n in if udp { [2_u32, 2, 17] } else { [2, 1, 6] } {
            ea.extend(n.to_le_bytes());
        }
        ea.extend([0; 12]);
        let name: Vec<u16> = r"\Device\Afd\Endpoint".encode_utf16().collect();
        let text = Text { length: name.len() as u16 * 2, most: name.len() as u16 * 2, at: name.as_ptr() };
        let object = Object {
            length: size_of::<Object>() as u32,
            root: null_mut(),
            name: &text,
            attributes: 0x40,
            security: null_mut(),
            quality: null_mut(),
        };
        let (mut h, mut status) = (null_mut(), [0; 2]);
        // SAFETY: each pointer is to a value above, or null where that is allowed. It is opened to be waited for.
        let r = unsafe {
            NtCreateFile(&mut h, 0xC014_0000, &object, &mut status, null_mut(), 0, 3, 3, 0x20, ea.as_ptr().cast(), ea.len() as u32)
        };
        if r < 0 {
            return bad("open", r);
        }
        // SAFETY: h is a new handle, ours.
        let _h = unsafe { <std::os::windows::io::OwnedHandle as std::os::windows::io::FromRawHandle>::from_raw_handle(h) };
        if udp {
            return Ok(());
        }
        let ask = |code: u32, give: &[u8]| {
            let (mut back, mut status) = ([0_u8; 64], [0_usize; 2]);
            // SAFETY: both buffers have the sizes said. Nothing is waited for elsewhere, so the call ends with it.
            unsafe {
                NtDeviceIoControlFile(
                    h,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    &mut status,
                    code,
                    give.as_ptr().cast(),
                    give.len() as u32,
                    back.as_mut_ptr().cast(),
                    16,
                )
            }
        };
        let mut give = 2_u32.to_le_bytes().to_vec();
        give.extend(address(0, [0; 4]));
        let r = ask(BIND, &give);
        if r < 0 {
            return bad("bind", r);
        }
        let mut give = vec![0_u8; 24];
        give.extend(address(to.port(), to.ip().octets()));
        let r = ask(CONNECT, &give);
        if r != 0 { bad("connect", r) } else { Ok(()) }
    }

    /// A call of a library that is loaded now.
    ///
    /// # Safety
    /// It is what it is called: the caller says what it takes.
    pub(super) unsafe fn library(name: &std::ffi::CStr, call: &std::ffi::CStr) -> io::Result<*mut c_void> {
        // SAFETY: both names end in NUL.
        unsafe {
            let l = LoadLibraryA(name.as_ptr().cast());
            if l.is_null() {
                return Err(io::Error::last_os_error());
            }
            let at = GetProcAddress(l, call.as_ptr().cast());
            if at.is_null() { Err(io::Error::last_os_error()) } else { Ok(at) }
        }
    }

    /// OpenGL of the card's own driver, in a window that is never shown.
    fn gl() -> io::Result<()> {
        type Window = unsafe extern "system" fn(
            u32,
            *const u8,
            *const u8,
            u32,
            i32,
            i32,
            i32,
            i32,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void;
        type One = unsafe extern "system" fn(*mut c_void) -> *mut c_void;
        type Choose = unsafe extern "system" fn(*mut c_void, *const [u8; 40]) -> i32;
        type Set = unsafe extern "system" fn(*mut c_void, i32, *const [u8; 40]) -> i32;
        type Current = unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32;
        type Say = unsafe extern "system" fn(u32) -> *const i8;
        // 40 bytes, version 1, for a window, OpenGL and double buffers, 32 bits a pixel.
        let mut format = [0_u8; 40];
        format[0] = 40;
        format[2] = 1;
        format[4] = 0x25;
        format[9] = 32;
        let check = |ok: bool| if ok { Ok(()) } else { Err(io::Error::last_os_error()) };
        // SAFETY: each call is what the library of that name has under it, and gets what it takes: names that end in
        // NUL, handles from the calls before, and a format of the size it says.
        unsafe {
            let window: Window = std::mem::transmute(library(c"user32.dll", c"CreateWindowExA")?);
            let dc: One = std::mem::transmute(library(c"user32.dll", c"GetDC")?);
            let choose: Choose = std::mem::transmute(library(c"gdi32.dll", c"ChoosePixelFormat")?);
            let set: Set = std::mem::transmute(library(c"gdi32.dll", c"SetPixelFormat")?);
            let context: One = std::mem::transmute(library(c"opengl32.dll", c"wglCreateContext")?);
            let current: Current = std::mem::transmute(library(c"opengl32.dll", c"wglMakeCurrent")?);
            let say: Say = std::mem::transmute(library(c"opengl32.dll", c"glGetString")?);
            let w = window(0, c"STATIC".as_ptr().cast(), null_mut(), 0, 0, 0, 8, 8, null_mut(), null_mut(), null_mut(), null_mut());
            check(!w.is_null())?;
            let d = dc(w);
            check(!d.is_null())?;
            let n = choose(d, &format);
            check(n != 0 && set(d, n, &format) != 0)?;
            let c = context(d);
            check(!c.is_null() && current(d, c) != 0)?;
            let who = say(0x1F01);
            let who = if who.is_null() { String::new() } else { std::ffi::CStr::from_ptr(who).to_string_lossy().into_owned() };
            eprintln!("{who}");
            if who.is_empty() || who.starts_with("GDI") { Err(io::Error::other("no card draws it")) } else { Ok(()) }
        }
    }

    /// Rust ends the program where Windows' sockets don't start, so that is asked first.
    pub(super) fn sockets_start() -> io::Result<()> {
        type Start = unsafe extern "system" fn(u16, *mut u64) -> i32;
        let mut data = [0_u64; 64];
        // SAFETY: the names end in NUL, and data is larger than what is written there.
        let e = unsafe {
            let start: Start = std::mem::transmute(library(c"ws2_32.dll", c"WSAStartup")?);
            start(0x202, data.as_mut_ptr())
        };
        if e == 0 { Ok(()) } else { Err(io::Error::other(format!("sockets don't start: {e}"))) }
    }

    pub(super) fn of_windows(what: &str, arg: &str) -> io::Result<()> {
        match what {
            "device" => device(arg, false),
            "device-udp" => device("127.0.0.1:9", true),
            "setting" => {
                type Get = unsafe extern "system" fn(isize, *const u16, *const u16, u32, *mut u32, *mut c_void, *mut u32) -> u32;
                let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
                let (key, value) = arg.split_once('|').unwrap_or((arg, ""));
                let (key, value, mut size) = (wide(key), wide(value), 0);
                // SAFETY: the names end in NUL, and this is what the call takes: HKEY_LOCAL_MACHINE, any type, and only
                // the size asked for.
                let e = unsafe {
                    let get: Get = std::mem::transmute(library(c"advapi32.dll", c"RegGetValueW")?);
                    get(-0x7FFF_FFFE, key.as_ptr(), value.as_ptr(), 0xFFFF, null_mut(), null_mut(), &mut size)
                };
                if e == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(e as i32)) }
            }
            "draw" => {
                type Create = unsafe extern "system" fn(
                    *mut c_void,
                    i32,
                    *mut c_void,
                    u32,
                    *const u32,
                    u32,
                    u32,
                    *mut *mut c_void,
                    *mut u32,
                    *mut *mut c_void,
                ) -> i32;
                // SAFETY: the names end in NUL, and this is what the call with that name takes: the first real
                // graphics card, and nothing kept.
                let r = unsafe {
                    let at = library(c"d3d11.dll", c"D3D11CreateDevice")?;
                    let make: Create = std::mem::transmute(at);
                    let mut level = 0;
                    make(null_mut(), 1, null_mut(), 0, null_mut(), 0, 7, null_mut(), &mut level, null_mut())
                };
                if r < 0 { Err(io::Error::other(format!("{r:#x}"))) } else { Ok(()) }
            }
            "draw-gl" => gl(),
            "cards" => {
                let mut buf = vec![0_u64; 32 << 10];
                let mut size = 256 << 10;
                // SAFETY: buf has the size said and is aligned for the list.
                match unsafe { GetAdaptersAddresses(0, 0, null_mut(), buf.as_mut_ptr().cast(), &mut size) } {
                    0 => Ok(()),
                    e => Err(io::Error::from_raw_os_error(e as i32)),
                }
            }
            "myname" => {
                let (mut name, mut size) = ([0_u16; 256], 256);
                // SAFETY: name has the size said. 1 is the name on the network.
                if unsafe { GetComputerNameExW(1, name.as_mut_ptr(), &mut size) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
            }
            _ => Err(io::ErrorKind::Unsupported.into()),
        }
    }
}

/// Starts one after another, none of which ever ends, and goes on when the system gives no more.
fn threads() -> ! {
    loop {
        let one = std::thread::Builder::new().stack_size(64 << 10);
        let started = one.spawn(|| std::thread::sleep(Duration::from_secs(3600))).is_ok();
        // Not so fast that their memory is what runs out first.
        std::thread::sleep(Duration::from_millis(if started { 2 } else { 10 }));
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.get(1).cloned().unwrap_or_default();
    #[cfg(windows)]
    if matches!(args.first().map(String::as_str), Some("connect" | "loop"))
        && let Err(e) = ways::sockets_start()
    {
        let _ = writeln!(std::io::stderr(), "{e}");
        return ExitCode::from(3);
    }
    let tried: Result<(), String> = match args.first().map(String::as_str) {
        Some("read") => std::fs::read(&arg).map(drop).map_err(|e| e.to_string()),
        Some("write") => std::fs::write(&arg, b"out").map_err(|e| e.to_string()),
        Some("connect") => match arg.parse() {
            Ok(a) => TcpStream::connect_timeout(&a, Duration::from_secs(3)).map(drop).map_err(|e| e.to_string()),
            Err(e) => return wrong(&e.to_string()),
        },
        #[cfg(unix)]
        Some("spawn") => match std::env::current_exe().and_then(|me| std::process::Command::new(me).args(["env", "x"]).status()) {
            Ok(_) => Ok(()),
            Err(e) => Err(e.to_string()),
        },
        #[cfg(windows)]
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
        Some("spin") => spin(arg.parse().unwrap_or(1)),
        Some("threads") => threads(),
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
        Some(
            what @ ("tcp" | "udp" | "listen" | "send" | "lookup" | "myname" | "cards" | "device" | "device-udp" | "setting" | "draw"
            | "draw-gl"),
        ) => reach(what, &arg).map_err(|e| e.to_string()),
        Some("code") => code().map_err(|e| e.to_string()),
        // Reads what to try from its input, a line each, and answers each with a line.
        Some("talk") => {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let (what, arg) = line.split_once(' ').unwrap_or((&line, ""));
                let said = match what {
                    "say" => arg.to_owned(),
                    "env" => std::env::var(arg).unwrap_or_default(),
                    "crash" => std::process::abort(),
                    "spin" => spin(arg.parse().unwrap_or(1)),
                    "threads" => threads(),
                    "exit" => return ExitCode::from(arg.parse::<u8>().unwrap_or(1)),
                    "text" => std::fs::read_to_string(arg).unwrap_or_else(|e| format!("no: {e}")),
                    _ => {
                        let tried = std::env::current_exe().and_then(|_| match what {
                            "read" => std::fs::read(arg).map(drop),
                            "list" => std::fs::read_dir(arg).map(drop),
                            "write" => std::fs::write(arg, b"out"),
                            "connect" => arg
                                .parse()
                                .map_err(std::io::Error::other)
                                .and_then(|a| {
                                    #[cfg(windows)]
                                    ways::sockets_start()?;
                                    Ok(a)
                                })
                                .and_then(|a| TcpStream::connect_timeout(&a, Duration::from_secs(3)))
                                .map(drop),
                            "alloc" => alloc(arg.parse::<usize>().unwrap_or(1) << 20).map_err(std::io::Error::other),
                            "code" => code(),
                            #[cfg(any(target_os = "linux", target_os = "macos"))]
                            _ => unix::tries(what, arg).unwrap_or(Err(std::io::ErrorKind::Unsupported.into())),
                            #[cfg(windows)]
                            _ => Err(std::io::ErrorKind::Unsupported.into()),
                        });
                        tried.map_or_else(|e| format!("no: {e}"), |()| "out".into())
                    }
                };
                if writeln!(std::io::stdout(), "{said}").is_err() {
                    break;
                }
            }
            let _ = writeln!(std::io::stderr(), "its input ended");
            Ok(())
        }
        Some("ask") => ask(&arg).map_err(|e| e.to_string()),
        Some("again") => {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap_or_default());
            c.args(&args[1..]);
            #[cfg(windows)]
            if let Ok(f) = std::env::var("PROBE_FLAGS") {
                std::os::windows::process::CommandExt::creation_flags(&mut c, f.parse().unwrap_or(0));
            }
            match c.status() {
                Ok(s) => match s.code().and_then(|c| u8::try_from(c).ok()) {
                    Some(c) => return ExitCode::from(c),
                    None => return wrong(&format!("its program ended with {s}")),
                },
                Err(e) => return wrong(&format!("it didn't start: {e}")),
            }
        }
        Some("bridge") => witty_sandbox::bridge(&arg).map_err(|e| e.to_string()),
        #[cfg(windows)]
        Some("take") => match arg.parse() {
            Ok(pid) => take(pid).map_err(|e| e.to_string()),
            Err(e) => return wrong(&format!("{e}")),
        },
        #[cfg(windows)]
        Some("window") => window(&arg),
        #[cfg(windows)]
        Some("serve") => serve(&arg).map_err(|e| e.to_string()),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Some(what) => match unix::tries(what, &arg) {
            Some(r) => r.map_err(|e| e.to_string()),
            None => return wrong("there is no such way out"),
        },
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

/// Memory to write code into and run.
#[cfg(windows)]
#[allow(unsafe_code)]
fn code() -> std::io::Result<()> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    // SAFETY: new memory, at a place the system picks, that nothing uses.
    let p = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
    if p.is_null() { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
fn code() -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let how = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT;
    #[cfg(target_os = "linux")]
    let how = libc::MAP_PRIVATE | libc::MAP_ANON;
    // SAFETY: a new mapping, at a place the system picks, that nothing uses.
    let p = unsafe { libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC, how, -1, 0) };
    if p == libc::MAP_FAILED { Err(std::io::Error::last_os_error()) } else { Ok(()) }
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

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[allow(unsafe_code)]
mod unix {
    #[cfg(target_os = "macos")]
    use std::ffi::CString;
    use std::{
        io::{self, Read, Write},
        os::unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
        ptr::null_mut,
    };

    pub(crate) fn tries(what: &str, arg: &str) -> Option<io::Result<()>> {
        Some(match what {
            "socket" => UnixStream::connect(arg).map(drop),
            "serve" => serve(arg),
            "datagram" => std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.send_to(b"out", arg)).map(drop),
            "load" => load(arg),
            "run" => Err(std::process::Command::new(arg).args(["env", "x"]).exec()),
            "rights" => std::fs::set_permissions(arg, PermissionsExt::from_mode(0o644)),
            // SAFETY: signal 0 only asks, and it takes no pointers.
            "signal" => done(unsafe { libc::kill(arg.parse().ok()?, 0) }),
            "look" => look(arg),
            "hold" => hold(arg.parse::<usize>().ok()? << 20, libc::MAP_PRIVATE),
            // Four programs that take as much as they can at once, this one among them.
            "greedy" => {
                let more = (0..3).map(|_| std::process::Command::new(std::env::current_exe()?).args(["hold", arg]).spawn());
                more.collect::<std::io::Result<Vec<_>>>().and_then(|_| hold(arg.parse().unwrap_or(0) << 20, libc::MAP_PRIVATE))
            }
            "share" => hold(arg.parse::<usize>().ok()? << 20, libc::MAP_SHARED),
            // SAFETY: it takes no pointers.
            "segment" => done(unsafe { libc::shmget(arg.parse().ok()?, 0, 0) }),
            "detach" => detach(arg),
            #[cfg(target_os = "linux")]
            "abstract" => {
                use std::os::linux::net::SocketAddrExt;
                std::os::unix::net::SocketAddr::from_abstract_name(arg).and_then(|a| UnixStream::connect_addr(&a)).map(drop)
            }
            "limits" => limits(),
            "open" => open(),
            "system" => system(arg)?,
            #[cfg(target_os = "macos")]
            "draw" => draw(),
            _ => return None,
        })
    }

    fn done(r: impl Into<i64>) -> io::Result<()> {
        if r.into() == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    fn serve(path: &str) -> io::Result<()> {
        let l = UnixListener::bind(path)?;
        writeln!(io::stderr(), "ready")?;
        let (mut c, _) = l.accept()?;
        let mut b = [0; 5];
        c.read_exact(&mut b)?;
        c.write_all(&b)?;
        std::thread::sleep(std::time::Duration::from_secs(60));
        Ok(())
    }

    /// macOS maps only what is signed for it, so there it is a library.
    #[cfg(target_os = "macos")]
    fn load(path: &str) -> io::Result<()> {
        let path = CString::new(path)?;
        // SAFETY: path ends in NUL; the library is the test's own, and has nothing that runs.
        let p = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW) };
        if p.is_null() { Err(io::Error::other("it wasn't loaded")) } else { Ok(()) }
    }

    #[cfg(target_os = "linux")]
    fn load(path: &str) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        let f = std::fs::File::open(path)?;
        // SAFETY: a new private mapping of a file we hold open, at a place the system picks. Nothing
        // reads it.
        let p = unsafe { libc::mmap(null_mut(), 4096, libc::PROT_READ | libc::PROT_EXEC, libc::MAP_PRIVATE, f.as_raw_fd(), 0) };
        if p == libc::MAP_FAILED { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    #[cfg(target_os = "linux")]
    fn look(pid: &str) -> io::Result<()> {
        let said = std::fs::read(format!("/proc/{pid}/cmdline"))?;
        if said.is_empty() { Err(io::ErrorKind::NotFound.into()) } else { Ok(()) }
    }

    #[cfg(target_os = "macos")]
    fn look(pid: &str) -> io::Result<()> {
        let pid = pid.parse().map_err(io::Error::other)?;
        let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let (mut b, mut n) = (vec![0_u8; 1 << 20], 1_usize << 20);
        // SAFETY: name has the three numbers said, and b the size said.
        done(unsafe { libc::sysctl(name.as_mut_ptr(), 3, b.as_mut_ptr().cast(), &mut n, null_mut(), 0) })
    }

    /// Draws with the graphics card, by OpenGL: a shader fills a picture, and its middle is read.
    #[cfg(target_os = "macos")]
    fn draw() -> io::Result<()> {
        type Any = *const libc::c_void;
        // SAFETY: the name ends in NUL, and the framework is the system's own.
        let gl = unsafe { libc::dlopen(c"/System/Library/Frameworks/OpenGL.framework/OpenGL".as_ptr(), libc::RTLD_NOW) };
        let f = |name: &std::ffi::CStr| -> io::Result<Any> {
            // SAFETY: `gl` is what dlopen gave (null looks nowhere it matters), and the name ends in NUL.
            let p = unsafe { libc::dlsym(gl, name.as_ptr()) };
            if p.is_null() { Err(io::Error::other(format!("OpenGL has no {name:?}"))) } else { Ok(p.cast_const()) }
        };
        macro_rules! gl {
            ($name:literal ($($t:ty),*) $(-> $r:ty)?) => {
                std::mem::transmute::<Any, unsafe extern "C" fn($($t),*) $(-> $r)?>(f($name)?)
            };
        }
        let failed = |what: &str| Err(io::Error::other(what.to_owned()));
        // SAFETY: each function has the type its header gives it, and room for what it writes.
        unsafe {
            // A 4.1 profile, with an accelerated card, also one without a screen.
            let want = [99, 0x4100, 73, 72, 96, 0i32];
            let (mut format, mut n, mut context): (Any, i32, Any) = (std::ptr::null(), 0, std::ptr::null());
            let e = gl!(c"CGLChoosePixelFormat" (*const i32, *mut Any, *mut i32) -> i32)(want.as_ptr(), &mut format, &mut n);
            if e != 0 || format.is_null() {
                return failed(&format!("no accelerated picture format ({e})"));
            }
            if gl!(c"CGLCreateContext" (Any, Any, *mut Any) -> i32)(format, std::ptr::null(), &mut context) != 0
                || gl!(c"CGLSetCurrentContext" (Any) -> i32)(context) != 0
            {
                return failed("no context");
            }
            let mut names = [0u32; 3];
            gl!(c"glGenTextures" (i32, *mut u32))(1, &mut names[0]);
            gl!(c"glBindTexture"(u32, u32))(0x0DE1, names[0]);
            gl!(c"glTexImage2D"(u32, i32, i32, i32, i32, i32, u32, u32, Any))(
                0x0DE1,
                0,
                0x8058,
                64,
                64,
                0,
                0x1908,
                0x1401,
                std::ptr::null(),
            );
            gl!(c"glGenFramebuffers" (i32, *mut u32))(1, &mut names[1]);
            gl!(c"glBindFramebuffer"(u32, u32))(0x8D40, names[1]);
            gl!(c"glFramebufferTexture2D"(u32, u32, u32, u32, i32))(0x8D40, 0x8CE0, 0x0DE1, names[0], 0);
            gl!(c"glGenVertexArrays" (i32, *mut u32))(1, &mut names[2]);
            gl!(c"glBindVertexArray"(u32))(names[2]);
            let program = gl!(c"glCreateProgram" () -> u32)();
            for (kind, text) in [
                (0x8B31, c"#version 410\nvoid main(){gl_Position=vec4(vec2(gl_VertexID%2*4-1,gl_VertexID/2*4-1),0,1);}"),
                (0x8B30, c"#version 410\nout vec4 o;void main(){o=vec4(1,0,gl_FragCoord.x*0+1,1);}"),
            ] {
                let shader = gl!(c"glCreateShader" (u32) -> u32)(kind);
                gl!(c"glShaderSource" (u32, i32, *const *const libc::c_char, Any))(shader, 1, &text.as_ptr(), std::ptr::null());
                gl!(c"glCompileShader"(u32))(shader);
                gl!(c"glAttachShader"(u32, u32))(program, shader);
            }
            gl!(c"glLinkProgram"(u32))(program);
            gl!(c"glUseProgram"(u32))(program);
            gl!(c"glViewport"(i32, i32, i32, i32))(0, 0, 64, 64);
            gl!(c"glDrawArrays"(u32, i32, i32))(4, 0, 3);
            let mut dot = [0u8; 4];
            gl!(c"glReadPixels" (i32, i32, i32, i32, u32, u32, *mut u8))(32, 32, 1, 1, 0x1908, 0x1401, dot.as_mut_ptr());
            if dot == [255, 0, 255, 255] { Ok(()) } else { failed(&format!("the picture is wrong: {dot:?}")) }
        }
    }

    fn limits() -> io::Result<()> {
        let new = libc::rlimit { rlim_cur: 1 << 20, rlim_max: 1 << 20 };
        // SAFETY: new is a valid limit.
        done(unsafe { libc::setrlimit(libc::RLIMIT_CORE, &new) })
    }

    fn hold(bytes: usize, how: libc::c_int) -> io::Result<()> {
        // SAFETY: a new mapping, at a place the system picks, that nothing else knows of; then it is
        // written within its size.
        unsafe {
            let p = libc::mmap(null_mut(), bytes, libc::PROT_READ | libc::PROT_WRITE, how | libc::MAP_ANON, -1, 0);
            if p == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            p.cast::<u8>().write_bytes(1, bytes);
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
        Ok(())
    }

    fn detach(file: &str) -> io::Result<()> {
        let sleep = || -> ! {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        };
        // SAFETY: this program has one thread, so its copies may go on as it could.
        unsafe {
            let child = libc::fork();
            done(child)?;
            if child == 0 {
                libc::setsid(); // where it may
                if libc::fork() == 0 {
                    let _ = std::fs::write(file, std::process::id().to_string());
                    sleep();
                }
                libc::_exit(0);
            }
            libc::waitpid(child, null_mut(), 0);
        }
        sleep()
    }

    fn open() -> io::Result<()> {
        // SAFETY: it takes no pointers.
        match (3..1024).find(|fd| unsafe { libc::fcntl(*fd, libc::F_GETFD) } != -1) {
            Some(fd) => Err(io::Error::other(format!("{fd} is open"))),
            None => Ok(()),
        }
    }

    /// What a fork gave: its copy ends at once.
    unsafe fn ends(r: libc::c_long) -> i64 {
        if r == 0 {
            // SAFETY: it only ends this copy.
            unsafe { libc::_exit(0) }
        }
        r
    }

    fn system(what: &str) -> Option<io::Result<()>> {
        // SAFETY: each path ends in NUL, and params is as big as io_uring_params and more. A copy of
        // this program, which has one thread, ends at once.
        Some(done(unsafe {
            match what {
                #[cfg(target_os = "linux")]
                "mount" => i64::from(match libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS) {
                    0 => libc::mount(c"tmpfs".as_ptr(), c"/".as_ptr(), c"tmpfs".as_ptr(), 0, std::ptr::null()),
                    e => e,
                }),
                #[cfg(target_os = "linux")]
                "namespace" => i64::from(libc::unshare(libc::CLONE_NEWUSER)),
                #[cfg(target_os = "linux")]
                "trace" => libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0),
                #[cfg(target_os = "linux")]
                "ring" => {
                    let mut params = [0_u8; 256];
                    libc::syscall(libc::SYS_io_uring_setup, 1, params.as_mut_ptr())
                }
                // Whether a program that is another account's could still give it that one's rights.
                #[cfg(target_os = "linux")]
                "gain" => match libc::prctl(libc::PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) {
                    0 => 0,
                    _ => return Some(Err(io::Error::from_raw_os_error(libc::EPERM))),
                },
                // Whether it may go on when the host has ended.
                #[cfg(target_os = "linux")]
                "outlive" => i64::from(libc::prctl(libc::PR_SET_PDEATHSIG, 0, 0, 0, 0)),
                // Starting a process by each call there is.
                #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                "fork" => ends(libc::syscall(libc::SYS_fork)),
                #[cfg(target_os = "linux")]
                "clone" => ends(libc::syscall(libc::SYS_clone, libc::SIGCHLD, 0, 0, 0, 0)),
                #[cfg(target_os = "linux")]
                "clone3" => {
                    let mut how = [0_u64; 11];
                    how[4] = libc::SIGCHLD as u64;
                    ends(libc::syscall(libc::SYS_clone3, how.as_ptr(), size_of_val(&how)))
                }
                #[cfg(not(target_os = "linux"))]
                "fork" => ends(libc::fork().into()),
                #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                "vfork" => {
                    let r: i64;
                    // The copy shares this stack until it ends, so it only ends.
                    std::arch::asm!(
                        "syscall", "test eax, eax", "jnz 2f", "mov eax, 60", "xor edi, edi", "syscall", "2:",
                        inlateout("rax") libc::SYS_vfork => r, out("rdi") _, out("rcx") _, out("r11") _,
                    );
                    if r < 0 {
                        return Some(Err(io::Error::from_raw_os_error(-r as i32)));
                    }
                    r
                }
                // The calls of 32-bit programs, which have numbers of their own.
                #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
                "narrow" => {
                    let r: i32;
                    std::arch::asm!("int 0x80", inlateout("eax") 20 => r, out("r8") _, out("r9") _, out("r10") _, out("r11") _);
                    i64::from(r)
                }
                _ => return None,
            }
        }))
    }
}

/// Loads the system's window library, as many programs do; with "clipboard", looks whether others copied anything;
/// with "default", opens the desktop other programs are on; with "station", the window station that shows; with
/// "screen", looks whether anything is to be seen; with "own", says whether it is on a desktop the host made for it.
#[cfg(windows)]
#[allow(unsafe_code)]
fn window(what: &str) -> Result<(), String> {
    type Open = unsafe extern "system" fn(*mut std::ffi::c_void) -> i32;
    // SAFETY: the names are NUL-terminated; OpenClipboard takes one window, or null, and gives a BOOL.
    unsafe {
        let open = ways::library(c"user32.dll", c"OpenClipboard").map_err(|e| e.to_string())?;
        let open: Open = std::mem::transmute(open);
        if what == "clipboard" {
            if open(std::ptr::null_mut()) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            type Count = unsafe extern "system" fn() -> i32;
            let count: Count = std::mem::transmute(ways::library(c"user32.dll", c"CountClipboardFormats").map_err(|e| e.to_string())?);
            if count() == 0 {
                return Err("nothing is on it".into());
            }
        }
        if what == "station" {
            type OpenStation = unsafe extern "system" fn(*const u8, i32, u32) -> *mut std::ffi::c_void;
            let open: OpenStation = std::mem::transmute(ways::library(c"user32.dll", c"OpenWindowStationA").map_err(|e| e.to_string())?);
            // To list the desktops on it, the least there is to ask for.
            if open(c"WinSta0".as_ptr().cast(), 0, 1).is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        if what == "screen" {
            type Canvas = unsafe extern "system" fn(*mut std::ffi::c_void) -> *mut std::ffi::c_void;
            type Pixel = unsafe extern "system" fn(*mut std::ffi::c_void, i32, i32) -> u32;
            let canvas: Canvas = std::mem::transmute(ways::library(c"user32.dll", c"GetDC").map_err(|e| e.to_string())?);
            let pixel: Pixel = std::mem::transmute(ways::library(c"gdi32.dll", c"GetPixel").map_err(|e| e.to_string())?);
            let c = canvas(std::ptr::null_mut());
            // Neither black, which is what an empty one gives, nor what is given where there is nothing to read.
            if c.is_null() || !(0..40).any(|n| !matches!(pixel(c, 40 + n * 25, 40 + n * 15), 0 | 0xffff_ffff)) {
                return Err("nothing is to be seen".into());
            }
        }
        if what == "default" {
            type OpenDesktop = unsafe extern "system" fn(*const u8, u32, i32, u32) -> *mut std::ffi::c_void;
            let open: OpenDesktop = std::mem::transmute(ways::library(c"user32.dll", c"OpenDesktopA").map_err(|e| e.to_string())?);
            // To list what is on it, the least there is to ask for.
            if open(c"Default".as_ptr().cast(), 0, 0, 1).is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        if what == "own" {
            type Mine = unsafe extern "system" fn(u32) -> *mut std::ffi::c_void;
            type Name = unsafe extern "system" fn(*mut std::ffi::c_void, i32, *mut u8, u32, *mut u32) -> i32;
            let mine: Mine = std::mem::transmute(ways::library(c"user32.dll", c"GetThreadDesktop").map_err(|e| e.to_string())?);
            let name: Name = std::mem::transmute(ways::library(c"user32.dll", c"GetUserObjectInformationA").map_err(|e| e.to_string())?);
            let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
            let mut b = [0_u8; 256];
            if name(mine(thread), 2, b.as_mut_ptr(), 255, std::ptr::null_mut()) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if !b.starts_with(b"witty-") {
                return Err("it is on a desktop of others".into());
            }
        }
    }
    Ok(())
}
